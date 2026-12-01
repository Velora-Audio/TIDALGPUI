//! A seção Vídeo dos Ajustes: a qualidade de vídeo, gravada nas
//! configurações e no player (o teto do que o vídeo escolhe).

use gpui_kit::component::radio::Radio;
use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, px};
use tidalgpui_engine::video::VideoQuality;

use crate::messages;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::label;

impl SettingsView {
    /// A qualidade de vídeo: grava a escolha e a leva ao player.
    pub(super) fn set_video_quality(&mut self, quality: VideoQuality, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_video_quality(quality, dirs.as_ref()) {
                log::warn!("não foi possível gravar a qualidade de vídeo: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_video_quality(quality, cx));
    }

    /// A qualidade de vídeo: um rádio por opção, gravado ao clicar (o
    /// Auto é traduzido; o resto é número e não muda de idioma).
    pub(super) fn video(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).video_quality;
        let options = VideoQuality::ALL.map(|quality| {
            let name = if quality == VideoQuality::Auto {
                messages::VIDEO_QUALITY_AUTO.text().to_string()
            } else {
                quality.label().to_string()
            };
            Radio::new(format!("settings-video-{}", quality.label().to_lowercase()))
                .label(name)
                .checked(quality == current)
                .on_click(cx.listener(move |this, _, _, cx| this.set_video_quality(quality, cx)))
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
