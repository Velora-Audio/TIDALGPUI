//! A moldura dos Ajustes como o TIDAL desenha (`ui/settings.rs` e
//! `ui/widgets.rs` do TidalFast): a coluna de 816, o título 16/24 semibold
//! com recuo 16, o cartão de raio 16 e borda #18181b, a linha 14/20 +
//! 12/18, a faixa de controle 260 (desce abaixo de 140 de texto), o
//! interruptor 42x26 e 48 entre as seções. Sem linhas de enfeite: só a
//! borda do cartão separa as linhas.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, div, px,
};

use crate::messages::{self, Message};
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::typography::TextStyle;

/// A largura máxima da coluna (d-conta §10).
pub(crate) const COLUMN_WIDTH: f32 = 816.0;
/// O raio do cartão de cada seção.
pub(crate) const CARD_RADIUS: f32 = 16.0;
/// A faixa que cada linha reserva para o controle.
pub(crate) const CONTROL_WIDTH: f32 = 260.0;
/// Abaixo desta largura de texto, o controle desce para a própria linha.
pub(crate) const TEXT_MIN_WIDTH: f32 = 140.0;
/// A largura mínima do valor (os −/+ não dançam).
pub(crate) const VALUE_MIN_WIDTH: f32 = 72.0;
/// A largura da lista de saídas.
pub(crate) const OUTPUT_LIST_WIDTH: f32 = 360.0;
/// O vão entre uma seção e a seguinte.
pub(crate) const SECTION_GAP: f32 = 48.0;
/// O vão entre o título e o cartão da seção.
const HEADING_GAP: f32 = 17.0;
/// A faixa 42x26 do interruptor do TIDAL.
pub(crate) const SWITCH_SIZE: (f32, f32) = (42.0, 26.0);
/// A miniatura de cada tema.
pub(crate) const PREVIEW_SIZE: (f32, f32) = (144.0, 88.0);
/// A largura da busca, à direita das abas.
pub(crate) const FILTER_WIDTH: f32 = 240.0;

/// O título de cada seção: 16/24 semibold.
pub(crate) const SECTION_HEADING: TextStyle = TextStyle {
    size: 16.0,
    line_height: 24.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};
/// O nome de cada linha: 14/20 semibold.
pub(crate) const ROW_NAME: TextStyle = TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};
/// A ajuda de cada linha: 12/18.
pub(crate) const ROW_HELP: TextStyle = TextStyle {
    size: 12.0,
    line_height: 18.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O trilho do kit na faixa do TIDAL (o trilho é menor e vai centrado
/// na faixa).
pub(crate) fn setting_switch(id: &'static str) -> Switch {
    Switch::new(id)
        .w(px(SWITCH_SIZE.0))
        .h(px(SWITCH_SIZE.1))
        .flex()
        .items_center()
        .justify_center()
}

/// A faixa 42x26 do interruptor do TIDAL: a moldura leva o id (o clique
/// cai no trilho centrado dentro dela) e o trilho leva o id com `-track`.
pub(crate) fn setting_frame(id: &'static str, switch: impl IntoElement) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .w(px(SWITCH_SIZE.0))
        .h(px(SWITCH_SIZE.1))
        .flex()
        .items_center()
        .justify_center()
        .child(switch)
}

/// O nome de um ajuste com a explicação embaixo.
pub(crate) fn label(name: &str, help: Option<Message>, tidal: &Palette) -> AnyElement {
    label_owned(
        name.to_string(),
        help.map(|help| help.text().to_string()),
        tidal,
    )
}

pub(crate) fn label_owned(name: String, help: Option<String>, tidal: &Palette) -> AnyElement {
    v_flex()
        .min_w_0()
        .child(with_text_style(div().child(name), ROW_NAME).text_color(tidal.text_10))
        .children(help.map(|help| note(help, tidal)))
        .into_any_element()
}

pub(crate) fn note(text: impl Into<SharedString>, tidal: &Palette) -> AnyElement {
    with_text_style(div().child(text.into()), ROW_HELP)
        .text_color(tidal.card_description)
        .into_any_element()
}

/// Uma linha: o nome à esquerda na faixa do texto e o controle à direita
/// na faixa 260; sem largura para os dois, o controle desce.
pub(crate) fn setting(
    name: impl Into<String>,
    help: Option<Message>,
    control: impl IntoElement,
    tidal: &Palette,
) -> AnyElement {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            div()
                .flex_1()
                .min_w(px(TEXT_MIN_WIDTH))
                .child(label(&name.into(), help, tidal)),
        )
        .child(
            div()
                .flex_shrink_0()
                .min_w(px(CONTROL_WIDTH))
                .max_w_full()
                .flex()
                .justify_end()
                .child(control),
        )
        .into_any_element()
}

/// Uma seção: o título 16/24 com recuo 16 e o cartão de raio 16 e borda
/// #18181b.
pub(crate) fn section(
    slug: &'static str,
    title: Message,
    body: AnyElement,
    tidal: &Palette,
) -> AnyElement {
    v_flex()
        .id(format!("settings-section-{slug}"))
        .test_support()
        .w_full()
        .gap(px(HEADING_GAP))
        .child(div().pl(px(16.0)).child(
            with_text_style(div().child(title.text()), SECTION_HEADING).text_color(tidal.text_10),
        ))
        .child(
            div()
                .w_full()
                .p(px(16.0))
                .rounded(px(CARD_RADIUS))
                .border_1()
                .border_color(tidal.card_line)
                .child(body),
        )
        .into_any_element()
}

/// Uma linha de leitura: o nome à esquerda e o valor à direita.
pub(crate) fn value_row(
    id: &'static str,
    name: &str,
    help: Option<Message>,
    value: String,
    tidal: &Palette,
) -> AnyElement {
    setting(
        name,
        help,
        div()
            .id(id)
            .test_support()
            .child(with_text_style(div().child(value), ROW_NAME).text_color(tidal.text_10)),
        tidal,
    )
}

/// Os bytes dos arquivos sob `folder` (0 se não existe).
pub(crate) fn folder_bytes(folder: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_bytes(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
            _ => 0,
        })
        .sum()
}

/// Um tamanho em MB com uma casa.
pub(crate) fn megabytes(bytes: u64) -> String {
    let size = format!("{:.1}", bytes as f64 / 1_000_000.0);
    messages::SIZE_MB.fill(&[("size", &size)])
}

/// A miniatura de um tema: o fundo, a barra lateral, duas linhas de texto e
/// o destaque, nas cores dele.
pub(crate) fn preview(colors: &Palette) -> impl IntoElement {
    use crate::theme::tokens::space;

    let line = |width: f32, color: Hsla| div().w(px(width)).h(px(6.0)).rounded_full().bg(color);
    h_flex()
        .w(px(PREVIEW_SIZE.0))
        .h(px(PREVIEW_SIZE.1))
        .items_start()
        .bg(colors.window_bg)
        .child(div().w(px(32.0)).h_full().bg(colors.surface_10))
        .child(
            v_flex()
                .p(px(space::SCALE[3]))
                .gap(px(space::SCALE[2]))
                .child(line(72.0, colors.text_10))
                .child(line(56.0, colors.text_20))
                .child(line(32.0, colors.accent)),
        )
}

/// O texto dobrado para a busca: minúsculo e sem acento, para "explicito"
/// casar "explícito".
pub(crate) fn fold_search(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}
