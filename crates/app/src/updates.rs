//! As novidades da versão que roda (What's New) e a checagem **manual** de
//! update.
//!
//! **What's New:** as notas da versão moram em
//! `assets/release-notes.md` (só em inglês por ora). A versão vista fica
//! nas configurações desta máquina (`whats_new_seen`, não por conta: as
//! notas são do programa instalado). O diálogo abre uma vez por versão,
//! e a versão é gravada no momento em que ele abre, não quando fecha: um
//! fim abrupto não o faz voltar. Instalação nova grava sem abrir.
//!
//! **Update:** só com o clique (Ajustes ou o diálogo); nada roda sozinho,
//! nada é baixado nem instalado — a resposta é um aviso com o link da
//! página da versão. O pedido é um `GET` ao `releases/latest` no formato
//! da API do GitHub (`tag_name`, `html_url`), como o TidalFast faz contra
//! o dele; nenhum dado pessoal vai junto (só o user agent). O endereço vem
//! SÓ do `update_url` das configurações: sem ele não há botão nem pedido.

use std::cmp::Ordering;
use std::time::Duration;

use gpui_kit::{App, AppContext, Context, Entity, Global};
use serde::Deserialize;

/// A versão que roda.
pub const RUNNING: &str = env!("CARGO_PKG_VERSION");

/// As notas da versão que roda.
pub const RELEASE_NOTES: &str = include_str!("../assets/release-notes.md");

const TIMEOUT: Duration = Duration::from_secs(15);

/// O diálogo deve abrir: a máquina já viu outra versão. `None` (instalação
/// nova) não abre.
pub fn whats_new_due(seen: Option<&str>, running: &str) -> bool {
    seen.is_some_and(|seen| seen != running)
}

/// Um bloco das notas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    Paragraph(String),
    Bullet(String),
}

/// O Markdown mínimo das notas: `#` títulos, `- ` itens, o resto parágrafo.
pub fn blocks(notes: &str) -> Vec<Block> {
    notes
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            if let Some(text) = line.strip_prefix('#') {
                Block::Heading(text.trim_start_matches('#').trim().to_string())
            } else if let Some(text) = line.strip_prefix("- ") {
                Block::Bullet(text.trim().to_string())
            } else {
                Block::Paragraph(line.to_string())
            }
        })
        .collect()
}

/// `x.y.z` (com `v` na frente ou sufixo `-pre` aceitos).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    numbers: [u64; 3],
    prerelease: bool,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match text.split_once(['-', '+']) {
            Some((core, rest)) => (core, !rest.is_empty() && text.contains('-')),
            None => (text, false),
        };
        let mut parts = core.split('.');
        let mut numbers = [0u64; 3];
        for slot in &mut numbers {
            *slot = parts.next()?.parse().ok()?;
        }
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            numbers,
            prerelease: pre,
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.numbers
            .cmp(&other.numbers)
            .then(other.prerelease.cmp(&self.prerelease))
    }
}

/// A versão publicada mais recente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// A página da versão (só `http`/`https`).
    pub url: String,
}

#[derive(Deserialize)]
struct LatestDto {
    tag_name: String,
    html_url: String,
}

/// A resposta do `releases/latest`; `None` se não serve.
pub fn parse_latest(body: &[u8]) -> Option<Release> {
    let dto: LatestDto = serde_json::from_slice(body).ok()?;
    let version = Version::parse(&dto.tag_name)?;
    if !(dto.html_url.starts_with("https://") || dto.html_url.starts_with("http://")) {
        return None;
    }
    let [major, minor, patch] = version.numbers;
    Some(Release {
        version: format!("{major}.{minor}.{patch}"),
        url: dto.html_url,
    })
}

/// O resultado da última checagem.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Check {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Failed,
}

/// O que a checagem conclui da versão publicada.
pub fn verdict(latest: &Release, running: &str) -> Check {
    match (Version::parse(&latest.version), Version::parse(running)) {
        (Some(latest_version), Some(running)) if latest_version > running => {
            Check::Available(latest.clone())
        }
        (Some(_), Some(_)) => Check::UpToDate,
        _ => Check::Failed,
    }
}

struct Shared(Entity<Updates>);

impl Global for Shared {}

/// A checagem manual de update.
pub struct Updates {
    /// `None` enquanto o autor não configurar o repositório: sem URL não
    /// há controle na interface e nenhum pedido sai do app.
    url: Option<String>,
    check: Check,
    /// A checagem no ar: a resposta de uma anterior é descartada.
    era: u64,
}

/// Cria a checagem. Sem repositório configurado ela NÃO é publicada:
/// Ajustes e What's New escondem o botão (não há para onde apontar).
pub fn install(url: Option<String>, cx: &mut App) -> Entity<Updates> {
    let updates = cx.new(|_| Updates {
        url,
        check: Check::Idle,
        era: 0,
    });
    if updates.read(cx).url.is_some() {
        cx.set_global(Shared(updates.clone()));
    }
    updates
}

/// A checagem publicada; `None` fora da shell.
pub fn shared(cx: &App) -> Option<Entity<Updates>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

impl Updates {
    pub fn check_state(&self) -> &Check {
        &self.check
    }

    /// Pergunta a versão publicada mais recente. Sem URL configurada não
    /// sai nenhum pedido (nem mesmo de um botão que tenha sobrevivido).
    pub fn check(&mut self, cx: &mut Context<Self>) {
        let Some(url) = self.url.clone() else {
            return;
        };
        if self.check == Check::Checking {
            return;
        }
        self.era += 1;
        let era = self.era;
        self.check = Check::Checking;
        let read = crate::runtime::spawn(async move { latest(&url).await });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.check = match result {
                    Ok(Some(release)) => verdict(&release, RUNNING),
                    Ok(None) => Check::Failed,
                    Err(error) => {
                        log::warn!("a checagem de update caiu: {error}");
                        Check::Failed
                    }
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

async fn latest(url: &str) -> Option<Release> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("TidalGPUI/", env!("CARGO_PKG_VERSION")))
        .timeout(TIMEOUT)
        .build()
        .ok()?;
    let response = client
        .get(url)
        .header("accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|error| log::debug!("a checagem de update não saiu: {error}"))
        .ok()?;
    if !response.status().is_success() {
        log::debug!("a checagem de update respondeu {}", response.status());
        return None;
    }
    let body = response.bytes().await.ok()?;
    parse_latest(&body)
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    /// Sem repositório configurado o controle de update não é publicado
    /// (Ajustes e What's New escondem o botão) e nada dispara rede.
    #[gpui_kit::test]
    async fn update_check_hidden_without_url(cx: &mut TestAppContext) {
        let no_url = cx.update(|cx| {
            let updates = install(None, cx);
            assert!(shared(cx).is_none(), "sem URL não há botão de update");
            updates
        });
        no_url.update(cx, |updates, cx| updates.check(cx));
        assert_eq!(
            no_url.read_with(cx, |updates, _| updates.check_state().clone()),
            Check::Idle,
            "sem URL a checagem não sai do lugar"
        );

        cx.update(|cx| {
            let _configured = install(Some("https://example.invalid/latest".into()), cx);
            assert!(shared(cx).is_some(), "com URL o botão volta");
        });
    }

    #[test]
    fn versions_compare_numerically() {
        let v = |text| Version::parse(text).expect(text);
        assert!(v("v0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("1.0.0-beta.1"));
        assert_eq!(Version::parse("1.0"), None);
    }

    #[test]
    fn whats_new_is_due_only_after_another_version() {
        assert!(whats_new_due(Some("0.0.1"), "0.1.0"));
        assert!(!whats_new_due(Some("0.1.0"), "0.1.0"));
        assert!(!whats_new_due(None, "0.1.0"));
    }

    #[test]
    fn latest_refuses_odd_links() {
        assert_eq!(
            parse_latest(br#"{"tag_name":"v1.2.3","html_url":"file:///etc"}"#),
            None
        );
        assert_eq!(
            parse_latest(br#"{"tag_name":"v1.2.3","html_url":"https://x/r"}"#),
            Some(Release {
                version: "1.2.3".into(),
                url: "https://x/r".into()
            })
        );
    }
}
