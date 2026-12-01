//! Testes do tema TIDAL escuro, da fonte empacotada e dos helpers de cor.
//!
//! Importações explícitas (sem glob de `gpui_kit::*`) para não sombrear o
//! `#[test]` padrão do Rust, conforme `website/docs/test.md`.

use gpui_kit::TestAppContext;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AssetSource, SharedString};

use super::tokens::color;
use super::tokens::typography;
use super::{ActiveTidalTheme, AppAssets, Palette, apply, hex, hsla, init, tracked_caps};
use crate::settings::ThemeChoice;

#[test]
fn hex_is_rrggbbaa() {
    assert_eq!(hex(color::dark::TEXT_20), "#ffffff8c");
    assert_eq!(hex(color::dark::ACCENT), "#33ffeeff");
}

#[test]
fn app_assets_serve_own_and_component_icons() {
    let assets = AppAssets;

    // Ícone próprio, servido sob o prefixo `tidal/` para não sombrear o
    // ícone de mesmo nome do GPUI-KIT.
    let own = assets.load("tidal/icons/player-play.svg").unwrap();
    assert!(
        own.is_some(),
        "ícone próprio não servido: tidal/icons/player-play.svg"
    );

    // `icons/calendar.svg` existe nos dois fontes; sem o prefixo próprio o
    // asset do app sombrearia o do kit — aqui deve ser o do kit.
    let component = assets.load("icons/calendar.svg").unwrap().unwrap();
    let kit = gpui_kit::assets::Assets
        .load("icons/calendar.svg")
        .unwrap()
        .unwrap();
    assert_eq!(
        component.as_ref(),
        kit.as_ref(),
        "icons/calendar.svg deveria ser servido pelo GPUI-KIT, não pelo app"
    );

    // Ícone padrão dos componentes, delegado ao `gpui_kit::assets::Assets`.
    let component = assets.load("icons/inbox.svg").unwrap();
    assert!(
        component.is_some(),
        "ícone de componente não servido: icons/inbox.svg"
    );

    let listed = assets.list("tidal/icons/").unwrap();
    assert!(
        listed
            .iter()
            .any(|path: &SharedString| &**path == "tidal/icons/player-play.svg"),
        "listagem não contém tidal/icons/player-play.svg: {listed:?}"
    );
}

/// As fontes embutidas (Geist estática: o GPUI 0.3.14 não interpola o eixo
/// `wght` de uma fonte variável — escolhe uma face por família e desenha
/// no peso dela) precisam ter a família de `tokens::typography::FAMILY` e
/// um arquivo por peso que a interface pede (400/500/600/700). Lê as
/// tabelas `name` (ID 16, senão ID 1) e `OS/2` direto do TTF.
#[test]
fn embedded_font_family_matches_token() {
    let mut weights = Vec::new();
    for bytes in super::EMBEDDED_FONTS {
        let face = ttf_parser::Face::parse(bytes, 0).expect("fonte embutida inválida");
        let name = |id| {
            face.names()
                .into_iter()
                .find(|name| name.name_id == id && name.is_unicode())
                .and_then(|name| name.to_string())
        };
        let family = name(ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
            .or_else(|| name(ttf_parser::name_id::FAMILY))
            .expect("a fonte não tem nome de família");
        assert_eq!(family, super::tokens::typography::FAMILY);
        assert!(!face.is_variable(), "o GPUI não interpola fontes variáveis");
        weights.push(face.weight().to_number());
    }
    weights.sort_unstable();
    assert_eq!(weights, [400, 500, 600, 700]);
}

#[gpui_kit::test]
fn applies_tidal_dark(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
    });
    cx.update(|cx| {
        let theme = cx.theme();
        assert_eq!(&*theme.font_family, "Geist");
        assert_eq!(theme.background, hsla(color::dark::WINDOW_BG));
        assert!(theme.mode.is_dark());
    });
}

#[gpui_kit::test]
fn palette_follows_init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
    });
    cx.update(|cx| {
        assert_eq!(cx.tidal().window_bg, hsla(color::dark::WINDOW_BG));
        assert_eq!(cx.tidal().accent, hsla(color::dark::ACCENT));
    });
}

/// O espaçamento das maiúsculas cresce com o tamanho do estilo (o desenho
/// do TIDAL): o miúdo corrido (`HEADING_5`) respira menos que o kicker
/// (`CAPITAL_DEMI`), e o título grande aperta (`PAGE_TITLE` negativo).
#[test]
fn caps_tracking_orders_with_size() {
    let demi = typography::CAPITAL_DEMI.letter_spacing;
    let head = typography::HEADING_5.letter_spacing;
    let title = typography::PAGE_TITLE.letter_spacing;
    assert_eq!(demi, 1.5);
    assert_eq!(head, 0.8);
    assert!(demi > head);
    assert!(head > 0.0);
    assert!(title < 0.0);
}

/// O GPUI não expõe tracking: o substituto intercala o hair space (U+200A)
/// entre letras vizinhas (nunca ao redor de espaços) e já sai em maiúsculas.
#[test]
fn tracked_caps_inserts_hair_space_between_letters() {
    assert_eq!(tracked_caps("ab"), "A\u{200a}B");
    assert_eq!(tracked_caps("a b"), "A B");
    assert_eq!(
        tracked_caps("fresh picks"),
        "F\u{200a}R\u{200a}E\u{200a}S\u{200a}H P\u{200a}I\u{200a}C\u{200a}K\u{200a}S"
    );
    assert_eq!(tracked_caps(""), "");
    assert_eq!(tracked_caps("x"), "X");
}

/// A cor `top` composta sobre `base` (opaca), em RGB linear de 0 a 1.
fn over(top: gpui_kit::Hsla, base: [f32; 3]) -> [f32; 3] {
    let top = gpui_kit::Rgba::from(top);
    [top.r, top.g, top.b]
        .into_iter()
        .zip(base)
        .map(|(top_channel, base)| top_channel * top.a + base * (1.0 - top.a))
        .collect::<Vec<_>>()
        .try_into()
        .expect("três canais")
}

/// A razão de contraste do WCAG entre o texto e o fundo dele.
fn contrast(text: gpui_kit::Hsla, background: gpui_kit::Hsla) -> f32 {
    let background = over(background, [0.0; 3]);
    let text = over(text, background);
    let luminance = |rgb: [f32; 3]| {
        let [r, g, b] = rgb.map(|c| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(text), luminance(background));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Os `.rs` de produção das telas (sem os testes).
fn screen_sources(dir: &std::path::Path, found: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("pasta das telas") {
        let path = entry.expect("entrada").path();
        let name = path.display().to_string();
        if path.is_dir() {
            screen_sources(&path, found);
        } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
            let source = std::fs::read_to_string(&path).expect("fonte");
            let production = source
                .split("\n#[cfg(test)]\nmod tests {")
                .next()
                .unwrap_or_default()
                .to_string();
            found.push((name, production));
        }
    }
}

/// Uma cor escrita na própria tela: um construtor do GPUI, um token de um
/// tema só ou um hexadecimal `0x00RRGGBB`/`0xRRGGBBAA`.
fn literal_color(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or_default();
    let constructor = [
        "rgb(",
        "rgba(",
        "hsla(",
        "white()",
        "black()",
        "color::dark",
        "color::light",
    ]
    .iter()
    .any(|call| {
        code.match_indices(call).any(|(at, _)| {
            // Um nome maior não é o construtor, e o `media::` é o token.
            let before = &code[..at];
            !before.ends_with("media::")
                && !before
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    });
    let hex = code.match_indices("0x").any(|(at, _)| {
        let digits = code[at + 2..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit() || *c == '_')
            .filter(|c| *c != '_')
            .count();
        digits >= 6
    });
    constructor || hex
}

/// O tema claro é uma paleta de tokens ao lado da escura: aplicá-lo troca o
/// tema do kit e a paleta, o texto segue legível nas duas e nenhuma tela
/// escreve cor própria.
#[gpui_kit::test]
fn light_theme_uses_tokens_not_literals(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
        apply(ThemeChoice::Light, cx);
    });
    cx.update(|cx| {
        let theme = cx.theme();
        assert!(!theme.mode.is_dark(), "o kit segue no escuro");
        let tidal = cx.tidal();
        assert_eq!(theme.background, tidal.window_bg);
        assert_eq!(theme.foreground, tidal.text_10);
        assert_ne!(tidal.window_bg, Palette::dark().window_bg);
        assert_eq!(tidal.window_bg, Palette::light().window_bg);
        assert_eq!(&*theme.font_family, "Geist");
    });
    for (name, palette) in [("escuro", Palette::dark()), ("claro", Palette::light())] {
        for background in [
            palette.window_bg,
            palette.surface_10,
            palette.queue_panel,
            palette.overlay,
        ] {
            let primary = contrast(palette.text_10, background);
            assert!(primary >= 7.0, "texto no {name}: {primary}");
            let secondary = contrast(palette.text_20, background);
            assert!(secondary >= 4.5, "texto secundário no {name}: {secondary}");
            let accent = contrast(palette.accent, background);
            assert!(accent >= 3.0, "destaque no {name}: {accent}");
        }
    }

    cx.update(|cx| apply(ThemeChoice::Dark, cx));
    cx.update(|cx| {
        assert!(cx.theme().mode.is_dark(), "volta ao escuro");
        assert_eq!(cx.tidal().window_bg, hsla(color::dark::WINDOW_BG));
        assert_eq!(cx.theme().background, hsla(color::dark::WINDOW_BG));
    });

    let mut sources = Vec::new();
    let shell = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shell");
    screen_sources(&shell, &mut sources);
    assert!(sources.len() > 20, "a varredura achou as telas");
    let literals: Vec<String> = sources
        .iter()
        .flat_map(|(name, source)| {
            source
                .lines()
                .enumerate()
                .filter(|(_, line)| literal_color(line))
                .map(move |(index, line)| format!("{name}:{}: {}", index + 1, line.trim()))
        })
        .collect();
    assert!(
        literals.is_empty(),
        "cores literais:\n{}",
        literals.join("\n")
    );
}
