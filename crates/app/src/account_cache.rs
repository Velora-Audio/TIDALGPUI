//! O cache em disco de UMA conta TIDAL: snapshots do que o usuário viu
//! por último, para o app abrir mostrando a Home (e a coleção) na hora
//! enquanto a resposta viva vem por trás — e para sobreviver offline.
//!
//! Cada snapshot é um envelope [`Cache`] `{version, account_id, data}` em
//! `cache/home|library/<hex(id da conta)>.json`, gravado de forma atômica
//! ([`desktop_platform::fs::write_atomic`]) no runtime tokio
//! ([`crate::runtime`]) — fora da thread da UI. A leitura confere o
//! envelope: o arquivo de outra conta (ou de outro formato) é ignorado —
//! uma conta nunca vê o que a outra guardou. O logout purga os arquivos
//! da conta ([`AccountCache::purge`]), chamado por quem observa a
//! sessão (o armazenamento de páginas, T8).
//!
//! A coleção (playlists do usuário) chega com os endpoints dela (T6);
//! gravar e ler já existem — quem chama vem com a sidebar.

use std::io;
use std::path::{Path, PathBuf};

use desktop_platform::fs::write_atomic;
use desktop_platform::paths::AppDirs;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tidalgpui_model as model;

/// Versão do envelope dos snapshots em disco.
pub const VERSION: u32 = 1;

/// O envelope de todo snapshot de conta em disco: só a versão corrente E
/// a conta dona são lidos — o arquivo de outra conta (ou de outro
/// formato) é ignorado, e os dados são buscados como se não houvesse
/// cache.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cache<T> {
    pub version: u32,
    pub account_id: String,
    pub data: T,
}

impl<T> Cache<T> {
    /// O envelope da versão corrente com a conta dona.
    pub fn new(account_id: impl Into<String>, data: T) -> Self {
        Self {
            version: VERSION,
            account_id: account_id.into(),
            data,
        }
    }
}

/// O snapshot da Home de uma conta: as shelves da última resposta viva
/// que o usuário viu. Renderiza offline enquanto a resposta viva não
/// chega — e a resposta viva, quando chega, substitui.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HomeSnapshot {
    pub shelves: Vec<model::Shelf>,
}

/// O Feed lido por último de uma conta e o estado do badge: `feed.unseen`
/// é o número mostrado (0 = a conta já viu).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FeedSnapshot {
    pub feed: model::Feed,
    /// As linhas já vieram alguma vez (`false`: só a contagem é conhecida).
    pub loaded: bool,
    /// O TIDAL ainda não soube que a conta viu o Feed.
    pub owes_seen: bool,
}

/// O cache em disco de UMA conta TIDAL: o snapshot da Home
/// (`cache/home/`) e o da coleção de playlists (`cache/library/`), cada
/// um no seu arquivo `<hex(id da conta)>.json` dentro do diretório de
/// cache.
pub struct AccountCache {
    root: PathBuf,
    account_id: String,
}

impl AccountCache {
    /// O cache da conta `account_id` (o id do usuário TIDAL) sob os
    /// diretórios do app.
    pub fn new(dirs: &AppDirs, account_id: &str) -> Self {
        Self {
            root: dirs.cache.clone(),
            account_id: account_id.to_string(),
        }
    }

    /// A conta dona do cache (para conferir troca de conta).
    pub fn account_id(&self) -> &str {
        &self.account_id
    }

    /// O arquivo do snapshot de Home da conta (`cache/home/<hex>.json`).
    ///
    /// O desenho do layout em disco (os testes gravam snapshots por
    /// aqui); o caminho de produção vem do `AccountCache::new` + leitura
    /// no runtime — por isso o allow pontual em vez do do módulo.
    #[allow(dead_code)]
    pub fn home_dir(dirs: &AppDirs, account_id: &str) -> PathBuf {
        snapshot_path(&dirs.cache, "home", account_id)
    }

    /// O arquivo do snapshot da coleção da conta
    /// (`cache/library/<hex>.json`) — o mesmo desenho do de Home.
    #[allow(dead_code)]
    pub fn library_dir(dirs: &AppDirs, account_id: &str) -> PathBuf {
        snapshot_path(&dirs.cache, "library", account_id)
    }

    /// O snapshot da Home gravado — se for da versão corrente E desta
    /// conta; ausente, ilegível ou de outra conta é `None` (busca como se
    /// não houvesse cache).
    pub fn load_home(&self) -> Option<HomeSnapshot> {
        read_snapshot(&self.snapshot_path("home"), &self.account_id)
    }

    /// Grava o snapshot da Home desta conta, atomicamente, no runtime
    /// (fora da thread da UI); uma falha deixa o anterior legível.
    pub fn save_home(&self, home: &HomeSnapshot) {
        Self::launch_write(
            self.snapshot_path("home"),
            self.account_id.clone(),
            home.clone(),
        );
    }

    /// O snapshot da coleção (playlists do usuário) gravado, com a mesma
    /// conferência do envelope.
    pub fn load_library(&self) -> Option<Vec<model::Playlist>> {
        read_snapshot(&self.snapshot_path("library"), &self.account_id)
    }

    /// Grava o snapshot da coleção desta conta — a chamada chega com a
    /// lista de playlists do usuário (T6), quando ela inteira carrega.
    pub fn save_library(&self, library: &[model::Playlist]) {
        Self::launch_write(
            self.snapshot_path("library"),
            self.account_id.clone(),
            library.to_vec(),
        );
    }

    /// O Feed gravado, com a mesma conferência do envelope.
    pub fn load_feed(&self) -> Option<FeedSnapshot> {
        read_snapshot(&self.snapshot_path("feed"), &self.account_id)
    }

    /// Grava o Feed desta conta; o futuro termina com o arquivo no disco,
    /// para quem grava em sequência manter a ordem.
    pub fn save_feed(&self, feed: &FeedSnapshot) -> impl Future<Output = ()> + use<> {
        let write = crate::runtime::spawn(write_snapshot(
            self.snapshot_path("feed"),
            self.account_id.clone(),
            feed.clone(),
        ));
        async move {
            match write.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => log::warn!("o Feed da conta não gravou: {error}"),
                Err(error) => log::warn!("a gravação do Feed caiu: {error}"),
            }
        }
    }

    /// Apaga os snapshots desta conta (saída da conta): quem entrar
    /// depois não vê nada dela — e o que é de outra conta fica no lugar.
    pub fn purge(&self) {
        let paths = ["home", "library", "feed"].map(|kind| self.snapshot_path(kind));
        crate::runtime::spawn(async move {
            tokio::task::spawn_blocking(move || {
                for path in &paths {
                    match std::fs::remove_file(path) {
                        Ok(()) => {}
                        // Já não existia: o logout fez o seu trabalho.
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => {
                            log::warn!("o snapshot {} não apagou ao sair: {error}", path.display())
                        }
                    }
                }
            })
            .await
        });
    }

    /// O arquivo do snapshot desta conta, do tipo dado.
    fn snapshot_path(&self, kind: &str) -> PathBuf {
        snapshot_path(&self.root, kind, &self.account_id)
    }

    /// Grava o snapshot (o que vier) no runtime, atomicamente — o app
    /// não espera: o cache é esforço melhor, a tela segue viva.
    fn launch_write<T: Serialize + Send + 'static>(path: PathBuf, account_id: String, data: T) {
        crate::runtime::spawn(async move {
            if let Err(error) = write_snapshot(path, account_id, data).await {
                log::warn!("o snapshot de conta não gravou: {error}");
            }
        });
    }
}

/// Grava o envelope no disco, atomicamente, no runtime: a serialização e
/// a gravação ficam fora da thread da UI (a ponte de
/// `GPUI-KIT/website/docs/task.md`, como na sessão).
async fn write_snapshot<T: Serialize + Send>(
    path: PathBuf,
    account_id: String,
    data: T,
) -> io::Result<()> {
    let bytes = serde_json::to_vec(&Cache::new(account_id, data)).map_err(io::Error::other)?;
    tokio::task::spawn_blocking(move || write_atomic(&path, &bytes))
        .await
        .map_err(io::Error::other)?
}

/// Lê o envelope e devolve os dados SE a versão for a corrente e a conta
/// for a dona; ausente, ilegível, de outra conta ou de outro formato é
/// `None`.
fn read_snapshot<T: DeserializeOwned>(path: &Path, account_id: &str) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    let cache: Cache<T> = serde_json::from_slice(&bytes).ok()?;
    (cache.version == VERSION && cache.account_id == account_id).then_some(cache.data)
}

/// O caminho do arquivo de snapshot: `cache/<kind>/<hex>.json`.
fn snapshot_path(cache: &Path, kind: &str, account_id: &str) -> PathBuf {
    cache
        .join(kind)
        .join(format!("{}.json", hex_account_id(account_id)))
}

/// O nome do arquivo da conta em hexadecimal — ids do TIDAL são
/// numéricos (`format!("{:x}")`); um id fora do padrão não derruba o
/// cache (hex dos bytes, sempre seguro para o sistema de arquivos).
pub(crate) fn hex_account_id(account_id: &str) -> String {
    match account_id.parse::<u64>() {
        Ok(id) => format!("{id:x}"),
        Err(_) => account_id
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use desktop_platform::paths::AppDirs;

    use super::*;

    /// Diretórios de teste isolados por teste (o cache de conta mora
    /// neles).
    fn test_dirs() -> (tempfile::TempDir, AppDirs) {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let dirs = AppDirs::under(dir.path());
        (dir, dirs)
    }

    /// Uma shelf mínima com título (o conteúdo não importa aqui).
    fn shelf(title: &str) -> model::Shelf {
        model::Shelf {
            title: Some(title.into()),
            layout: model::ShelfLayout::Cards,
            items: Vec::new(),
            more: None,
            header_title: None,
            header_cover: None,
        }
    }

    /// Uma playlist mínima.
    fn playlist(id: &str) -> model::Playlist {
        model::Playlist {
            id: model::PlaylistId(id.into()),
            title: format!("Playlist {id}"),
            description: None,
            creator_name: None,
            image: None,
            square_image: None,
            number_of_tracks: 1,
            duration_secs: 200,
            last_updated: None,
            public: None,
            followers: None,
        }
    }

    /// Espera (tempo real) a condição: as gravações e o purge do cache
    /// correm no runtime do app, fora da thread do teste.
    fn wait_for(mut ready: impl FnMut() -> bool) {
        for _ in 0..3000 {
            if ready() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("a condição do cache não chegou");
    }

    /// O cache de conta não vaza entre contas (Review Focus 3): o
    /// envelope confere o dono, cada conta tem o seu arquivo, e o purge
    /// de uma não toca o da outra.
    #[test]
    fn cache_is_scoped_to_account() {
        let (_dir, dirs) = test_dirs();
        let a = AccountCache::new(&dirs, "12345678");
        let b = AccountCache::new(&dirs, "87654321");

        // Login A: a Home e a coleção são gravadas.
        let home_a = HomeSnapshot {
            shelves: vec![shelf("Da conta A")],
        };
        a.save_home(&home_a);
        a.save_library(&[playlist("11111111-aaaa-4bbb-8ccc-000000000003")]);
        crate::runtime::runtime().block_on(a.save_feed(&FeedSnapshot::default()));
        wait_for(|| a.load_home().is_some() && a.load_library().is_some());
        assert_eq!(b.load_feed(), None, "B não lê o Feed de A");
        assert_eq!(a.load_feed(), Some(FeedSnapshot::default()));

        // Login B: o envelope confere o dono — B não vê o que A gravou.
        assert_eq!(b.load_home(), None, "B não lê a Home de A");
        assert_eq!(b.load_library(), None, "B não lê a coleção de A");
        // …e a conta dona lê o seu.
        assert_eq!(a.load_home(), Some(home_a.clone()));
        assert_eq!(a.load_library().map(|list| list.len()), Some(1));

        // Cada conta tem o seu arquivo: B grava sem tocar no de A.
        let home_b = HomeSnapshot {
            shelves: vec![shelf("Da conta B")],
        };
        b.save_home(&home_b);
        wait_for(|| b.load_home().is_some());
        assert_eq!(a.load_home(), Some(home_a), "o arquivo de A segue intacto");

        // Logout de A: o purge apaga o cache de A — e só o de A.
        a.purge();
        wait_for(|| {
            a.load_home().is_none() && a.load_library().is_none() && a.load_feed().is_none()
        });
        assert_eq!(
            b.load_home(),
            Some(home_b),
            "o cache de B sobrevive ao logout de A"
        );
    }

    /// Snapshots ausentes, corrompidos ou de outro formato são ignorados
    /// — como se não houvesse cache.
    #[test]
    fn foreign_or_broken_snapshots_are_ignored() {
        let (_dir, dirs) = test_dirs();
        let a = AccountCache::new(&dirs, "12345678");

        // Ausente: sem cache.
        assert_eq!(a.load_home(), None);

        // Gravado, depois corrompido por cima: ilegível é o mesmo que
        // ausente.
        crate::runtime::runtime()
            .block_on(write_snapshot(
                a.snapshot_path("home"),
                "12345678".into(),
                HomeSnapshot {
                    shelves: vec![shelf("Boa")],
                },
            ))
            .expect("grava o snapshot de teste");
        assert_eq!(
            a.load_home().map(|home| home.shelves.len()),
            Some(1),
            "o snapshot gravado lê de volta"
        );
        std::fs::write(
            a.snapshot_path("home"),
            b"{\"version\":1,\"account_id\":\"12345678\",",
        )
        .expect("corrompe o snapshot");
        assert_eq!(a.load_home(), None, "ilegível é ignorado");

        // De outro formato (versão no futuro): ignorado.
        std::fs::write(
            a.snapshot_path("home"),
            br#"{"version":99,"account_id":"12345678","data":{"shelves":[]}}"#,
        )
        .expect("escreve versão desconhecida");
        assert_eq!(a.load_home(), None, "versão desconhecida é ignorada");
    }

    /// O arquivo de cada conta é o id em hexadecimal, no diretório do
    /// tipo do snapshot.
    #[test]
    fn hex_file_names_per_account() {
        let (_dir, dirs) = test_dirs();
        // 12345678 = 0xbc614e; 42 = 0x2a.
        assert_eq!(
            AccountCache::home_dir(&dirs, "12345678"),
            dirs.cache.join("home").join("bc614e.json")
        );
        assert_eq!(
            AccountCache::library_dir(&dirs, "42"),
            dirs.cache.join("library").join("2a.json")
        );
    }
}
