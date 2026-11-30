//! A seção Janela dos Ajustes: fechar continua tocando, iniciar com o
//! sistema (antes na Reprodução) e iniciar minimizado.

use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, px};

use crate::messages;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::{setting, setting_frame, setting_switch};

impl SettingsView {
    /// Fechar esconde em vez de sair: grava (a bandeja e o X leem na hora
    /// do fechar).
    pub(super) fn set_close_keeps_playing(&mut self, keep: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_close_keeps_playing(keep, dirs.as_ref()) {
                log::warn!("não foi possível gravar o fechar: {error}");
            }
            cx.notify();
        });
    }

    /// O início com o sistema: grava e aplica na entrada XDG (com o
    /// "iniciar minimizado", a entrada carrega o `--minimized`).
    pub(super) fn set_autostart(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_autostart(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o autostart: {error}");
            }
            cx.notify();
        });
        // Nos testes a sincronização é pulada: ela escreveria a entrada
        // real de autostart da máquina (a persistência é o que se testa).
        // Com o "iniciar minimizado", a entrada carrega o `--minimized`.
        #[cfg(not(test))]
        #[cfg(target_os = "linux")]
        if let Err(error) = desktop_platform::autostart::sync(
            enabled,
            self.offline.settings.read(cx).start_minimized,
            "",
        ) {
            log::warn!("não foi possível aplicar o autostart: {error}");
        }
    }

    /// O iniciar minimizado: grava (vale no próximo início e na entrada
    /// de autostart que o [`set_autostart`] acima refaz).
    pub(super) fn set_start_minimized(&mut self, minimized: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_start_minimized(minimized, dirs.as_ref()) {
                log::warn!("não foi possível gravar o minimizado: {error}");
            }
            cx.notify();
        });
    }

    /// A janela: fechar continua, iniciar com o sistema e iniciar
    /// minimizado.
    pub(super) fn window(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let keep = self.offline.settings.read(cx).close_keeps_playing;
        let autostart = self.offline.settings.read(cx).autostart;
        let minimized = self.offline.settings.read(cx).start_minimized;
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                messages::KEEP_PLAYING.text(),
                Some(messages::KEEP_PLAYING_HELP),
                setting_frame(
                    "settings-keep-playing",
                    setting_switch("settings-keep-playing-track")
                        .accessibility_label(messages::KEEP_PLAYING.text())
                        .checked(keep)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.set_close_keeps_playing(*on, cx)
                        })),
                ),
                tidal,
            ))
            .child(setting(
                messages::AUTOSTART.text(),
                Some(messages::AUTOSTART_HELP),
                setting_frame(
                    "settings-autostart",
                    setting_switch("settings-autostart-track")
                        .accessibility_label(messages::AUTOSTART.text())
                        .checked(autostart)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_autostart(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(setting(
                messages::START_MINIMIZED.text(),
                Some(messages::START_MINIMIZED_HELP),
                setting_frame(
                    "settings-start-minimized",
                    setting_switch("settings-start-minimized-track")
                        .accessibility_label(messages::START_MINIMIZED.text())
                        .checked(minimized)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.set_start_minimized(*on, cx)
                        })),
                ),
                tidal,
            ))
            .into_any_element()
    }
}
