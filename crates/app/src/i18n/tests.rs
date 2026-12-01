//! Os catálogos (cobertura e coerência), o idioma em uso e a varredura que
//! recusa texto de interface escrito direto no código.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use super::{Entry, Locale, OFFERED, detect, parse};
use crate::messages;

/// Os `{nomes}` de um texto.
fn placeholders(text: &str) -> BTreeSet<&str> {
    text.match_indices('{')
        .filter_map(|(at, _)| {
            let rest = &text[at + 1..];
            rest.find('}').map(|end| &rest[..end])
        })
        .collect()
}

/// Chave → (inglês singular, inglês plural) do que o código declara.
fn declared() -> HashMap<&'static str, (&'static str, Option<&'static str>)> {
    let singles = messages::ALL.iter().map(|m| (m.key, (m.en, None)));
    let plurals = messages::PLURALS
        .iter()
        .map(|p| (p.key, (p.one, Some(p.other))));
    let all: HashMap<_, _> = singles.chain(plurals).collect();
    assert_eq!(
        all.len(),
        messages::ALL.len() + messages::PLURALS.len(),
        "chaves repetidas"
    );
    all
}

fn catalog(locale: Locale) -> HashMap<String, Entry> {
    let entries =
        parse(locale.source()).unwrap_or_else(|error| panic!("{}.po: {error}", locale.tag()));
    let count = entries.len();
    let map: HashMap<String, Entry> = entries
        .into_iter()
        .map(|entry| (entry.key.clone(), entry))
        .collect();
    assert_eq!(map.len(), count, "{}.po: chaves repetidas", locale.tag());
    map
}

/// O que impede o catálogo completo de um idioma.
fn gaps(locale: Locale) -> Vec<String> {
    let catalog = catalog(locale);
    let mut problems = Vec::new();
    for (key, (en, plural)) in declared() {
        let Some(entry) = catalog.get(key) else {
            problems.push(format!("falta {key}"));
            continue;
        };
        if entry.id != en || entry.id_plural.as_deref() != plural {
            problems.push(format!("{key}: msgid diverge do código"));
        }
        let forms = if plural.is_some() { 2 } else { 1 };
        if entry.texts.len() != forms || entry.texts.iter().any(String::is_empty) {
            problems.push(format!("{key}: sem tradução"));
            continue;
        }
        for (index, text) in entry.texts.iter().enumerate() {
            let source = if index == 0 { en } else { plural.unwrap_or(en) };
            if placeholders(text) != placeholders(source) {
                problems.push(format!("{key}: os {{nomes}} divergem em {text:?}"));
            }
        }
    }
    problems.sort();
    problems
}

#[test]
fn pt_br_catalog_covers_keys() {
    let declared = declared();
    assert!(
        declared.len() > 300,
        "só {} textos com chave",
        declared.len()
    );
    for locale in OFFERED {
        let problems = gaps(*locale);
        assert!(
            problems.is_empty(),
            "{}.po, {} problemas:\n{}",
            locale.tag(),
            problems.len(),
            problems.join("\n")
        );
    }
    // O inglês é o próprio original.
    for (key, entry) in catalog(Locale::English) {
        assert_eq!(entry.texts[0], entry.id, "en.po: {key}");
        if let Some(plural) = &entry.id_plural {
            assert_eq!(&entry.texts[1], plural, "en.po: {key}");
        }
    }
    // Os outros catálogos não guardam chave que o código largou, e o que
    // alguém já traduziu mantém os {nomes}.
    assert_eq!(Locale::ALL.len(), 16);
    for locale in Locale::ALL {
        for (key, entry) in catalog(*locale) {
            let Some((en, plural)) = declared.get(key.as_str()) else {
                panic!("{}.po: chave morta {key}", locale.tag());
            };
            assert_eq!(entry.id, *en, "{}.po: {key}", locale.tag());
            for text in entry.texts.iter().filter(|text| !text.is_empty()) {
                let source = plural.unwrap_or(en);
                assert!(
                    placeholders(text).is_subset(&placeholders(source)),
                    "{}.po: {key}: {text:?}",
                    locale.tag()
                );
            }
        }
    }
}

#[test]
fn po_parser_reads_escapes_continuations_and_plurals() {
    let source = concat!(
        "# nota\n",
        "msgid \"\"\n",
        "msgstr \"Language: xx\\n\"\n",
        "\n",
        "msgctxt \"a.b\"\n",
        "msgid \"\"\n",
        "\"Say \\\"hi\\\" \"\n",
        "\"twice\"\n",
        "msgstr \"Diga \\\"oi\\\"\\n\"\n",
        "\n",
        "#. comentário\n",
        "msgctxt \"c\"\n",
        "msgid \"{count} track\"\n",
        "msgid_plural \"{count} tracks\"\n",
        "msgstr[0] \"{count} faixa\"\n",
        "msgstr[1] \"{count} faixas\"\n",
    );
    let entries = parse(source).unwrap();
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0].key, "a.b");
    assert_eq!(entries[0].id, "Say \"hi\" twice");
    assert_eq!(entries[0].texts, ["Diga \"oi\"\n"]);
    assert_eq!(entries[1].id_plural.as_deref(), Some("{count} tracks"));
    assert_eq!(entries[1].texts, ["{count} faixa", "{count} faixas"]);
    assert!(parse("msgctxt \"a\"\nmsgid sem aspas\n").is_err());
}

#[test]
fn system_language_picks_the_first_offered_one() {
    let with = |pairs: &'static [(&str, &str)]| {
        detect(move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        })
    };
    assert_eq!(with(&[("LANG", "pt_BR.UTF-8")]), Locale::PortugueseBrazil);
    assert_eq!(with(&[("LANG", "pt")]), Locale::PortugueseBrazil);
    // Sem catálogo completo para ele, o europeu fica no inglês.
    assert_eq!(with(&[("LANG", "pt_PT.UTF-8")]), Locale::English);
    assert_eq!(with(&[("LANG", "de_DE.UTF-8")]), Locale::English);
    assert_eq!(
        with(&[("LANGUAGE", "de:pt_BR:en"), ("LANG", "de_DE.UTF-8")]),
        Locale::PortugueseBrazil
    );
    assert_eq!(
        with(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "pt_BR.UTF-8")]),
        Locale::PortugueseBrazil
    );
    assert_eq!(
        with(&[("LC_ALL", "en_GB.UTF-8"), ("LANG", "pt_BR.UTF-8")]),
        Locale::English
    );
    // O locale C desliga também a lista de LANGUAGE.
    assert_eq!(
        with(&[("LC_ALL", "C"), ("LANGUAGE", "pt_BR")]),
        Locale::English
    );
    assert_eq!(with(&[]), Locale::English);
}

#[test]
fn tidal_tags_use_the_tidal_format() {
    assert_eq!(Locale::English.tidal_tag(), "en_US");
    assert_eq!(Locale::PortugueseBrazil.tidal_tag(), "pt_BR");
    // Sem tradução, a interface mostra inglês — e os pedidos seguem nela.
    assert_eq!(Locale::German.tidal_tag(), "en_US");
}

#[test]
fn locale_tags_round_trip() {
    for locale in Locale::ALL {
        assert_eq!(Locale::from_tag(locale.tag()), Some(*locale));
        assert!(!locale.native_name().is_empty());
    }
    assert_eq!(Locale::from_tag("klingon"), None);
}

#[test]
fn plural_forms_follow_the_language_shown() {
    let before = super::current();
    super::set_current(Locale::PortugueseBrazil);
    let tracks = |count| messages::TRACKS.fill(count, &[]);
    assert_eq!(
        [tracks(0), tracks(1), tracks(2)],
        ["0 música", "1 música", "2 músicas"]
    );
    super::set_current(Locale::German);
    assert_eq!([tracks(0), tracks(1)], ["0 Songs", "1 Song"]);
    // Uma chave sem tradução segue vazia no alemão.
    let removed = |count| messages::REMOVED_TRACKS.fill(count, &[]);
    assert_eq!(
        [removed(0), removed(1)],
        [
            "Removed 0 tracks from playlist",
            "Removed 1 track from playlist"
        ],
        "sem tradução, a regra é a do inglês mostrado"
    );
    // O valor substituído não é relido como marcador.
    super::set_current(Locale::English);
    assert_eq!(
        messages::ADDED_TO.fill(&[("name", &"{count}")]),
        "Added to {count}"
    );
    super::set_current(before);
}

/// A aba da Início chama-se "Seleções dos Editores" em português e
/// segue "Staff Picks" em inglês.
#[test]
fn home_tab_labels_pt_br() {
    let before = super::current();
    super::set_current(Locale::PortugueseBrazil);
    assert_eq!(messages::STAFF_PICKS.text(), "Seleções dos Editores");
    super::set_current(Locale::PortuguesePortugal);
    assert_eq!(messages::STAFF_PICKS.text(), "Seleções dos Editores");
    super::set_current(Locale::English);
    assert_eq!(messages::STAFF_PICKS.text(), "Staff Picks");
    super::set_current(before);
}

/// A aba Info chama-se Informação em português e segue Info em inglês.
#[test]
fn album_info_tab_is_informacao_em_pt_br() {
    let before = super::current();
    super::set_current(Locale::PortugueseBrazil);
    assert_eq!(messages::ALBUM_INFO_TAB.text(), "Informação");
    super::set_current(Locale::PortuguesePortugal);
    assert_eq!(messages::ALBUM_INFO_TAB.text(), "Informação");
    super::set_current(Locale::English);
    assert_eq!(messages::ALBUM_INFO_TAB.text(), "Info");
    super::set_current(before);
}

// --- a varredura ------------------------------------------------------------

/// Os arquivos cujo texto aparece na interface (além de tudo em `shell/`).
const UI_MODULES: [&str; 14] = [
    "activity.rs",
    "blocks.rs",
    "downloads.rs",
    "error_text.rs",
    "favorites.rs",
    "library.rs",
    "lyrics.rs",
    "pages/store.rs",
    "player.rs",
    "playlists.rs",
    "save_later.rs",
    "session.rs",
    "tray.rs",
    "uploads.rs",
];

/// Literais com cara de texto que não são cópia de interface.
const ALLOWED: &[&str] = &[
    // Marca e nomes próprios.
    "TIDAL",
    "TidalGPUI",
    "TidalGPUI/0.1",
    "TidalGPUI {}",
    "LRCLIB",
    // Os selos de qualidade do TIDAL.
    "MAX",
    "LOSSLESS",
    "HIGH",
    "LOW",
    // Contextos de teclado do GPUI.
    "Shell",
    "Shell && !Input && !Dialog",
    "Dialog",
    "TrackList",
    "Picked",
    // Cabeçalhos HTTP e o protocolo da bandeja (D-Bus).
    "Accept",
    "ApplicationStatus",
    "Active",
    "RegisteredStatusNotifierItems",
    "RegisterStatusNotifierItem",
    "IsStatusNotifierHostRegistered",
    "ItemsPropertiesUpdated",
    "LayoutUpdated",
    // Sufixos de título que a busca de letras reconhece.
    "radio edit",
    "single version",
    "album version",
    // Como as teclas são escritas no cartão de atalhos ("or" é traduzido ao
    // desenhar).
    "Shift+←  /  Shift+→",
    "Shift+↑  /  Shift+↓",
    "Alt+←  /  Alt+→",
    "Ctrl+←  /  Ctrl+→",
    "Cmd+←  /  Cmd+→",
    "Ctrl+↑  /  Ctrl+↓",
    "Cmd+↑  /  Cmd+↓",
    "Ctrl+A",
    "Cmd+A",
    "Ctrl+F  or  /",
    "Cmd+F  or  /",
    "Ctrl+B",
    "Cmd+B",
    "Ctrl+H",
    "Cmd+Shift+H",
    "Ctrl+L",
    "Cmd+L",
    "Ctrl+/ or ?",
    "Cmd+/ or ?",
    "Ctrl+,",
    "Cmd+,",
    "Ctrl+W",
    "Cmd+W",
    "Ctrl+Q",
    "Cmd+Q",
    "Esc",
    "Delete",
    // Fontes de arquivo e unidades.
    "{:.1} GB",
    "{} MB",
    "{} kHz",
    "{} Hz",
    "0.0 dB",
    "{gain:+.1} dB",
    "{}-bit / {rate} kHz",
    // Marcas em português que `audio-out` e `tidal` mandam e a tela troca.
    "Placa de som",
    "TIDAL respondeu",
    "o stream respondeu",
    "o upload respondeu",
    // A assinatura de um PNG.
    r"\x89PNG\r\n\x1a\n",
    // O HTML do embed (vai para a área de transferência, não para a tela).
    r#"<iframe src=\"https://embed.tidal.com/tracks/{}\" width=\"500\" height=\"96\" allow=\"encrypted-media; fullscreen; clipboard-write https://embed.tidal.com; web-share\" sandbox=\"allow-same-origin allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox\" style=\"color-scheme: light dark\" title=\"TIDAL Embed Player\" />"#,
    // Os nomes do protocolo da bandeja (StatusNotifierItem).
    "org.kde.StatusNotifierItem",
    "/StatusNotifierItem",
    "/MenuBar",
    "org.kde.StatusNotifierWatcher",
    "/StatusNotifierWatcher",
];

/// Chamadas cujos argumentos nunca chegam à tela: log, asserções, `Debug` e
/// os erros internos que a interface troca por um texto do catálogo.
const SILENT_CALLS: [&str; 17] = [
    "log::error!",
    "log::warn!",
    "log::info!",
    "log::debug!",
    "log::trace!",
    "assert!",
    "assert_eq!",
    "assert_ne!",
    "debug_assert!",
    "panic!",
    "unreachable!",
    ".expect",
    ".debug_struct",
    ".field",
    "ApiError::Decode",
    "InvalidArgs",
    "include_str!",
];

/// Os literais de texto de um fonte Rust fora de comentários, atributos,
/// itens `#[cfg(test)]` e [`SILENT_CALLS`], com a linha de cada um.
fn literals(source: &str) -> Vec<(usize, String)> {
    let bytes = source.as_bytes();
    let line_of = |at: usize| source[..at].matches('\n').count() + 1;
    // O fim (exclusivo) de um literal que começa em `at`, e o conteúdo.
    let literal = |at: usize| -> Option<(usize, &str)> {
        let rest = &source[at..];
        let after_prefix = rest.strip_prefix('b').unwrap_or(rest);
        if let Some(raw) = after_prefix.strip_prefix('r') {
            let hashes = raw.len() - raw.trim_start_matches('#').len();
            let body = raw[hashes..].strip_prefix('"')?;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = body.find(&close)?;
            let start = source.len() - body.len();
            return Some((start + end + close.len(), &source[start..start + end]));
        }
        let body = after_prefix.strip_prefix('"')?;
        let start = source.len() - body.len();
        let mut chars = body.char_indices();
        while let Some((index, c)) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => return Some((start + index + 1, &source[start..start + index])),
                _ => {}
            }
        }
        None
    };
    let mut found = Vec::new();
    let mut at = 0;
    // Profundidade de (), [] e {} e onde um trecho calado começou.
    let mut depth = 0usize;
    let mut silent: Option<usize> = None;
    // Um `#[cfg(test)]` cala o item seguinte: até o `;` ou o fim do bloco.
    let mut test_item: Option<usize> = None;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest.starts_with(b"//") {
            at += source[at..].find('\n').unwrap_or(source.len() - at);
            continue;
        }
        if rest.starts_with(b"/*") {
            at += source[at..]
                .find("*/")
                .map_or(source.len() - at, |end| end + 2);
            continue;
        }
        let word_before =
            at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        if (rest[0] == b'"' || (!word_before && matches!(rest[0], b'r' | b'b')))
            && let Some((end, text)) = literal(at)
        {
            if silent.is_none() && test_item.is_none() {
                found.push((line_of(at), text.to_string()));
            }
            at = end;
            continue;
        }
        if rest[0] == b'\'' {
            // Um char ('x', '\n', '"'); uma lifetime segue adiante.
            let body = &source[at + 1..];
            let mut chars = body.chars();
            match chars.next() {
                Some('\\') => {
                    at += 3 + body[2..].find('\'').unwrap_or(0) + 1;
                    continue;
                }
                Some(c) if chars.next() == Some('\'') => {
                    at += c.len_utf8() + 2;
                    continue;
                }
                _ => {}
            }
        }
        if rest.starts_with(b"#[") || rest.starts_with(b"#![") {
            let mut level = 0;
            let mut end = at;
            while end < bytes.len() {
                if let Some((after, _)) = (bytes[end] == b'"').then(|| literal(end)).flatten() {
                    end = after;
                    continue;
                }
                match bytes[end] {
                    b'[' => level += 1,
                    b']' => {
                        level -= 1;
                        if level == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            let attribute = &source[at..end];
            if test_item.is_none()
                && (attribute.starts_with("#[cfg(test)") || attribute.starts_with("#[cfg(all(test"))
            {
                test_item = Some(depth);
            }
            at = end + 1;
            continue;
        }
        if silent.is_none()
            && SILENT_CALLS.iter().any(|call| {
                rest.starts_with(call.as_bytes())
                    && (call.starts_with('.') || !word_before)
                    && matches!(rest.get(call.len()), Some(b'(' | b'['))
            })
        {
            silent = Some(depth);
        }
        match rest[0] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                if silent == Some(depth) {
                    silent = None;
                }
                // Fechou o bloco do item, ou o bloco que o continha.
                if test_item
                    .is_some_and(|level| (rest[0] == b'}' && depth == level) || depth < level)
                {
                    test_item = None;
                }
            }
            b';' | b',' if test_item == Some(depth) => test_item = None,
            _ => {}
        }
        at += 1;
    }
    found
}

/// Um literal que parece cópia de interface: uma palavra com maiúscula
/// inicial, ou palavras separadas por espaço.
fn looks_like_copy(text: &str) -> bool {
    let mut plain = String::new();
    let mut braces = 0;
    for c in text.replace("\\n", " ").chars() {
        match c {
            '{' => braces += 1,
            '}' if braces > 0 => braces -= 1,
            _ if braces == 0 => plain.push(c),
            _ => {}
        }
    }
    let words: Vec<&str> = plain
        .split(|c: char| !c.is_alphabetic())
        .filter(|word| word.chars().count() >= 2)
        .collect();
    let capitalized = words.iter().any(|word| {
        let mut chars = word.chars();
        chars.next().is_some_and(char::is_uppercase) && chars.any(char::is_lowercase)
    });
    capitalized || (!words.is_empty() && plain.contains(' '))
}

fn rust_sources(dir: &Path, root: &Path, found: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("pasta das telas") {
        let path = entry.expect("entrada").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if name != "tests" {
                rust_sources(&path, root, found);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            let relative = path.strip_prefix(root).expect("dentro de src");
            found.push((
                relative.display().to_string(),
                std::fs::read_to_string(&path).expect("fonte"),
            ));
        }
    }
}

#[test]
fn no_hardcoded_ui_strings_in_new_screens() {
    // A varredura pega o que deve e ignora o resto.
    let sample = r##"
        //! "Comment Words"
        #[serde(rename = "Not Copy")]
        fn screen() {
            log::warn!("two words {}", "More Words");
            let a = map.expect("some reason");
            let quote = '"';
            div().child("Hardcoded Label");
            format!("{count} songs left");
            div().id("some-id");
        }
        #[cfg(test)]
        mod tests { const X: &str = "Test Only"; }
        const AFTER: &str = r#"Raw Copy"#;
    "##;
    let caught: Vec<String> = literals(sample)
        .into_iter()
        .map(|(_, text)| text)
        .filter(|text| looks_like_copy(text))
        .collect();
    assert_eq!(
        caught,
        ["Hardcoded Label", "{count} songs left", "Raw Copy"]
    );

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = Vec::new();
    rust_sources(&root.join("shell"), &root, &mut sources);
    assert!(sources.len() > 30, "a varredura achou as telas");
    for module in UI_MODULES {
        let source = std::fs::read_to_string(root.join(module)).expect(module);
        sources.push((module.to_string(), source));
    }
    sources.sort();
    let hardcoded: Vec<String> = sources
        .iter()
        .flat_map(|(name, source)| {
            literals(source)
                .into_iter()
                .filter(|(_, text)| looks_like_copy(text) && !ALLOWED.contains(&text.as_str()))
                .map(move |(line, text)| format!("{name}:{line}: {text:?}"))
        })
        .collect();
    assert!(
        hardcoded.is_empty(),
        "{} textos escritos na tela (use crate::messages):\n{}",
        hardcoded.len(),
        hardcoded.join("\n")
    );
}
