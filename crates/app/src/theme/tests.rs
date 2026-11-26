//! Testes do tema TIDAL escuro, da fonte empacotada e dos helpers de cor.
//!
//! Importações explícitas (sem glob de `gpui_kit::*`) para não sombrear o
//! `#[test]` padrão do Rust, conforme `website/docs/test.md`.

use gpui_kit::TestAppContext;
use gpui_kit::component::ActiveTheme;

use super::tokens::color;
use super::{hex, hsla, init};

#[test]
fn hex_is_rrggbbaa() {
    assert_eq!(hex(color::TEXT_20), "#ffffff8c");
    assert_eq!(hex(color::ACCENT), "#33ffeeff");
}

// Ignorado: a plataforma de teste usa `NoopTextSystem` (gpui-pre
// `platform/test/platform.rs`), cujo `all_font_names()` sempre retorna
// vazio e cujo `add_fonts` é um no-op — a fonte não pode ser reportada
// nesse backend, embora `init` a registre sem erro. Ver relatório da task.
#[gpui_kit::test]
#[ignore]
fn registers_hanken_grotesk(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
    });
    let families = cx.text_system().all_font_names();
    assert!(
        families.iter().any(|family| family == "Hanken Grotesk"),
        "Hanken Grotesk não registrada; famílias: {families:?}"
    );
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
        assert_eq!(theme.background, hsla(color::WINDOW_BG));
        assert!(theme.mode.is_dark());
    });
}
