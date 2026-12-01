//! O idioma da interface: os catálogos `.po` de `assets/i18n` embutidos no
//! binário e o idioma em uso no processo.
//!
//! O inglês é o original (`msgid`) e a reserva: `msgstr` vazio, chave
//! ausente ou idioma sem tradução mostram o inglês. A chave de cada texto é
//! o `msgctxt` (ver [`crate::messages`]). Hoje `en` e `pt-BR` estão
//! completos; os outros catálogos listam as chaves com `msgstr` vazio, à
//! espera de tradução.
//!
//! A troca vale na hora: os textos são lidos a cada desenho
//! ([`crate::messages::Message::text`]), e quem guarda texto (campos de
//! busca e a bandeja) o refaz quando o idioma muda.
//!
//! **Plural:** só as regras de `en` (n ≠ 1) e `pt-BR` (n > 1). Um idioma
//! novo com mais formas precisa da regra dele em [`Locale::plural_index`].

use std::collections::HashMap;
use std::sync::OnceLock;
#[cfg(not(test))]
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(test)]
pub(crate) mod tests;

macro_rules! locales {
    ($($variant:ident = $tag:literal, $name:literal;)*) => {
        /// Os idiomas com catálogo, na ordem dos nomes das etiquetas.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum Locale {
            #[default]
            English,
            $($variant,)*
        }

        impl Locale {
            /// Todos, o inglês primeiro.
            pub const ALL: &[Locale] = &[Locale::English, $(Locale::$variant),*];

            /// A etiqueta no `settings.json` e no nome do arquivo.
            pub fn tag(self) -> &'static str {
                match self {
                    Self::English => "en",
                    $(Self::$variant => $tag,)*
                }
            }

            /// O nome do idioma nele mesmo: nunca é traduzido.
            pub fn native_name(self) -> &'static str {
                match self {
                    Self::English => "English",
                    $(Self::$variant => $name,)*
                }
            }

            /// O `.po` do idioma.
            fn source(self) -> &'static str {
                match self {
                    Self::English => include_str!("../assets/i18n/en.po"),
                    $(Self::$variant => include_str!(concat!("../assets/i18n/", $tag, ".po")),)*
                }
            }
        }
    };
}

locales! {
    German = "de-DE", "Deutsch";
    Spanish = "es", "Español";
    French = "fr", "Français";
    Italian = "it", "Italiano";
    Japanese = "ja", "日本語";
    Dutch = "nl", "Nederlands";
    Polish = "pl", "Polski";
    PortugueseBrazil = "pt-BR", "Português (Brasil)";
    PortuguesePortugal = "pt-PT", "Português (Portugal)";
    Russian = "ru", "Русский";
    Swedish = "sv", "Svenska";
    Turkish = "tr", "Türkçe";
    Ukrainian = "uk", "Українська";
    ChineseSimplified = "zh-Hans", "简体中文";
    ChineseTraditional = "zh-Hant", "繁體中文";
}

/// Os idiomas com tradução completa: os que o seletor oferece e os que o
/// idioma do sistema pode escolher.
pub const OFFERED: &[Locale] = &[Locale::English, Locale::PortugueseBrazil];

impl Locale {
    /// O idioma que a etiqueta de [`Locale::tag`] nomeia.
    pub fn from_tag(tag: &str) -> Option<Locale> {
        Self::ALL.iter().copied().find(|locale| locale.tag() == tag)
    }

    /// O separador de milhar do idioma (o `format_followers` da página do
    /// artista agrupa por ele): ponto em português e nos idiomas que usam
    /// ponto, vírgula no inglês e nos demais.
    pub fn thousands_separator(self) -> char {
        match self {
            Self::PortugueseBrazil
            | Self::PortuguesePortugal
            | Self::German
            | Self::Spanish
            | Self::Italian
            | Self::Dutch
            | Self::Polish
            | Self::Russian
            | Self::Turkish
            | Self::Ukrainian => '.',
            _ => ',',
        }
    }

    /// A etiqueta de idioma que o TIDAL espera no parâmetro `locale`
    /// (`ll_CC`): o inglês e o português do Brasil, os dois idiomas com
    /// tradução; qualquer outro cai no inglês, que é o que a interface
    /// mostra sem tradução.
    pub fn tidal_tag(self) -> &'static str {
        match self {
            Self::PortugueseBrazil => "pt_BR",
            _ => "en_US",
        }
    }

    /// A forma de plural de `count`: 0 = singular, 1 = plural.
    pub fn plural_index(self, count: u64) -> usize {
        usize::from(match self {
            Self::PortugueseBrazil => count > 1,
            _ => count != 1,
        })
    }

    /// O idioma oferecido que atende a etiqueta de um locale do sistema
    /// (`pt_BR.UTF-8`, `en-GB`). Um `pt` sem região é o do Brasil; o das
    /// outras regiões é o `pt-PT`, ainda sem tradução.
    fn from_system_tag(tag: &str) -> Option<Locale> {
        let tag = tag.split(['.', '@']).next().unwrap_or_default();
        let mut parts = tag.split(['_', '-']);
        let language = parts.next().unwrap_or_default().to_ascii_lowercase();
        let region = parts.next().map(str::to_ascii_uppercase);
        let locale = match language.as_str() {
            "en" => Self::English,
            "pt" if region.as_deref().is_none_or(|region| region == "BR") => Self::PortugueseBrazil,
            _ => return None,
        };
        OFFERED.contains(&locale).then_some(locale)
    }
}

/// O idioma do sistema pelas variáveis de ambiente, na ordem do gettext
/// (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`); sem um dos oferecidos, o
/// inglês.
pub fn detect(var: impl Fn(&str) -> Option<String>) -> Locale {
    let set = |name: &str| var(name).filter(|value| !value.is_empty());
    let Some(main) = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(set) else {
        return Locale::English;
    };
    // O locale C desliga também a lista de preferências.
    if matches!(main.split('.').next(), Some("C" | "POSIX")) {
        return Locale::English;
    }
    set("LANGUAGE")
        .iter()
        .flat_map(|list| list.split(':'))
        .chain([main.as_str()])
        .find_map(Locale::from_system_tag)
        .unwrap_or_default()
}

/// O idioma do sistema. Os testes são sempre em inglês, qualquer que seja a
/// máquina; quem testa outro idioma o escolhe.
pub fn system() -> Locale {
    if cfg!(test) {
        return Locale::English;
    }
    detect(|name| std::env::var(name).ok())
}

/// O idioma em uso no processo (posição em [`Locale::ALL`]): lido
/// também pelas threads da rede e da bandeja.
#[cfg(not(test))]
static CURRENT: AtomicUsize = AtomicUsize::new(0);

// Nos testes, um por thread: um teste em português não muda o texto que os
// outros, em paralelo, esperam.
#[cfg(test)]
thread_local! {
    static CURRENT: std::cell::Cell<Locale> = const { std::cell::Cell::new(Locale::English) };
}

/// Troca o idioma do processo.
pub fn set_current(locale: Locale) {
    #[cfg(not(test))]
    CURRENT.store(locale as usize, Ordering::Relaxed);
    #[cfg(test)]
    CURRENT.set(locale);
}

/// O idioma em uso.
pub fn current() -> Locale {
    #[cfg(not(test))]
    return Locale::ALL[CURRENT.load(Ordering::Relaxed)];
    #[cfg(test)]
    return CURRENT.get();
}

/// Uma entrada de um `.po`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Entry {
    pub key: String,
    pub id: String,
    pub id_plural: Option<String>,
    /// `msgstr` (um) ou `msgstr[n]` (plural), na ordem.
    pub texts: Vec<String>,
}

/// O conteúdo de uma string de `.po` (`"…"`, com os escapes do C).
fn unquote(text: &str) -> Option<String> {
    let body = text.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            'n' => '\n',
            't' => '\t',
            other => other,
        });
    }
    Some(out)
}

/// Lê um `.po`: as entradas com `msgctxt` (o cabeçalho fica de fora). Basta
/// ao que os nossos catálogos usam: comentários, strings continuadas e
/// plurais.
pub fn parse(source: &str) -> Result<Vec<Entry>, String> {
    /// Onde a próxima linha `"…"` continua.
    enum Field {
        Key,
        Id,
        Plural,
        Text,
    }
    let mut entries = Vec::new();
    let mut entry = Entry::default();
    let mut field = None;
    // A linha vazia a mais fecha a última entrada.
    for (index, line) in source.lines().chain([""]).enumerate() {
        let line = line.trim();
        let bad = || format!("linha {}: {line:?}", index + 1);
        if line.is_empty() {
            let done = std::mem::take(&mut entry);
            if !done.key.is_empty() {
                entries.push(done);
            }
            field = None;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let (target, value) = if line.starts_with('"') {
            (field.take().ok_or_else(bad)?, line)
        } else {
            let (word, value) = line.split_once(' ').ok_or_else(bad)?;
            let target = match word {
                "msgctxt" => Field::Key,
                "msgid" => Field::Id,
                "msgid_plural" => {
                    entry.id_plural = Some(String::new());
                    Field::Plural
                }
                _ if word == "msgstr" || word == format!("msgstr[{}]", entry.texts.len()) => {
                    entry.texts.push(String::new());
                    Field::Text
                }
                _ => return Err(bad()),
            };
            (target, value)
        };
        let text = unquote(value).ok_or_else(bad)?;
        match target {
            Field::Key => entry.key.push_str(&text),
            Field::Id => entry.id.push_str(&text),
            Field::Plural => entry.id_plural.get_or_insert_default().push_str(&text),
            Field::Text => entry.texts.last_mut().ok_or_else(bad)?.push_str(&text),
        }
        field = Some(target);
    }
    Ok(entries)
}

/// A tradução da forma `index` da chave no idioma, se houver.
pub fn lookup(locale: Locale, key: &str, index: usize) -> Option<&'static str> {
    static CATALOGS: [OnceLock<HashMap<String, Vec<String>>>; Locale::ALL.len()] =
        [const { OnceLock::new() }; Locale::ALL.len()];
    CATALOGS[locale as usize]
        .get_or_init(|| {
            parse(locale.source())
                .unwrap_or_else(|error| {
                    log::error!("catálogo {} inválido: {error}", locale.tag());
                    Vec::new()
                })
                .into_iter()
                .map(|entry| (entry.key, entry.texts))
                .collect()
        })
        .get(key)?
        .get(index)
        .map(String::as_str)
        .filter(|text| !text.is_empty())
}
