//! A seção Vídeo dos Ajustes: a qualidade de vídeo, só leitura (o player
//! escolhe a que cabe na janela; não há ajuste para gravar).

use gpui_kit::component::radio::Radio;
use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, IntoElement, ParentElement, Styled, px};
use tidalgpui_engine::video::VideoQuality;

use crate::messages;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::label;

impl SettingsView {
    /// A qualidade de vídeo: as opções do motor, só leitura (o player
    /// escolhe a que cabe na janela; não há ajuste para gravar).
    pub(super) fn video(&self, tidal: &Palette) -> AnyElement {
        let options = VideoQuality::ALL.map(|quality| {
            Radio::new(format!("settings-video-{}", quality.label().to_lowercase()))
                .label(quality.label())
                .checked(quality == VideoQuality::default())
                .disabled(true)
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::VIDEO_QUALITY.text(),
                Some(messages::VIDEO_QUALITY_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }
}
