//! Testes do tema TIDAL escuro, da fonte empacotada e dos helpers de cor.
//!
//! Importações explícitas (sem glob de `gpui_kit::*`) para não sombrear o
//! `#[test]` padrão do Rust, conforme `website/docs/test.md`.

use gpui_kit::TestAppContext;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{AssetSource, SharedString};

use super::tokens::color;
use super::{ActiveTidalTheme, AppAssets, hex, hsla, init};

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

/// A fonte embutida precisa ter a mesma família declarada em
/// `tokens::typography::FAMILY`, senão o tema carrega uma fonte que não
/// existe. Lê a tabela `name` (ID 1) direto do TTF, sem depender do sistema
/// de texto da plataforma de teste.
#[test]
fn embedded_font_family_matches_token() {
    let face = ttf_parser::Face::parse(include_bytes!("../../assets/fonts/HankenGrotesk.ttf"), 0)
        .expect("HankenGrotesk.ttf não é uma fonte válida");
    let family = face
        .names()
        .into_iter()
        .find(|name| name.name_id == ttf_parser::name_id::FAMILY)
        .and_then(|name| name.to_string())
        .expect("a fonte não tem name ID 1 (Family)");
    assert_eq!(family, super::tokens::typography::FAMILY);
}

#[gpui_kit::test]
fn applies_tidal_dark(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
    });
    cx.update(|cx| {
        let theme = cx.theme();
        assert_eq!(&*theme.font_family, "Hanken Grotesk");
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
