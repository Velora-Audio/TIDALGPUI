//! O seletor de saída de áudio: o dispositivo (o compartilhado do sistema
//! primeiro, depois cada `hw:` exclusivo), a linha de status que diz o que
//! realmente acontece (bit-perfect, fallback com motivo, razões de não ser
//! bit-perfect) e o popover da player bar que os mostra.
//!
//! Referência: `labs/TidalFast/src/ui/audio_output.rs` (builder do status
//! e controles). No Linux o formato do dispositivo só é conhecido depois
//! que ele toca (não há sondagem sem abrir o `hw:`), então o status o
//! mostra só então. A mesma lista ([`device_list`]) aparece num popover ao
//! lado do volume e nos Ajustes. Trocar o dispositivo grava as
//! configurações e reinicia o motor com a fila preservada
//! ([`Player::set_output_device`]).

use std::fmt::Display;

use audio_out::{FallbackReason, StreamParams};
use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::v_flex;
use gpui_kit::{
    App, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, Render, Styled,
    Window, div, px,
};

use crate::messages;
use crate::player::{OutputState, Player};
use crate::settings::Settings;
use crate::theme::ActiveTidalTheme;
use crate::theme::tokens::{space, typography};

use super::with_text_style;

/// O id do compartilhado do sistema.
pub(crate) const DEFAULT_ID: &str = "default";

/// O texto do status: 12/18 no tom secundário.
const STATUS_TEXT: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 18.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Uma linha do seletor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    /// O id para as configurações (`default` ou `hw:0,0`).
    pub id: String,
    /// O nome humano.
    pub name: String,
    /// Toca exclusivo (com reserva de dispositivo).
    pub exclusive: bool,
}

/// Os dispositivos do sistema, o compartilhado primeiro.
pub fn list_devices() -> Vec<DeviceRow> {
    #[cfg(target_os = "linux")]
    {
        audio_out::devices()
            .into_iter()
            .map(|device| DeviceRow {
                id: device.id,
                name: device.name,
                exclusive: device.exclusive,
            })
            .collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        vec![DeviceRow {
            id: DEFAULT_ID.to_string(),
            name: messages::SYSTEM_DEFAULT_OUTPUT.text().to_string(),
            exclusive: false,
        }]
    }
}

/// O nome mostrado: o padrão do sistema e a placa sem nome chegam do
/// `audio-out` em português.
fn device_name(row: &DeviceRow) -> String {
    if row.id == DEFAULT_ID {
        messages::SYSTEM_DEFAULT_OUTPUT.text().to_string()
    } else {
        row.name
            .replacen("Placa de som", messages::SOUND_CARD.text(), 1)
    }
}

/// A lista do seletor e o dispositivo marcado.
#[derive(Debug, Clone)]
pub struct Picker {
    rows: Vec<DeviceRow>,
    selected: String,
}

impl Picker {
    /// `selected` é o `audio_device` das configurações (`None` = padrão).
    /// O compartilhado vai sempre primeiro, mesmo que a lista venha
    /// desordenada ou sem ele.
    pub fn new(mut rows: Vec<DeviceRow>, selected: Option<&str>) -> Self {
        rows.sort_by_key(|row| row.id != DEFAULT_ID); // estável: o resto fica na ordem
        if rows.first().is_none_or(|row| row.id != DEFAULT_ID) {
            rows.insert(
                0,
                DeviceRow {
                    id: DEFAULT_ID.to_string(),
                    name: messages::SYSTEM_DEFAULT_OUTPUT.text().to_string(),
                    exclusive: false,
                },
            );
        }
        for row in &mut rows {
            row.name = device_name(row);
        }
        Self {
            rows,
            selected: selected.unwrap_or(DEFAULT_ID).to_string(),
        }
    }

    pub fn rows(&self) -> &[DeviceRow] {
        &self.rows
    }

    /// O dispositivo marcado (mesmo que a placa tenha sumido da lista).
    pub fn is_selected(&self, id: &str) -> bool {
        self.selected == id
    }

    /// O nome humano de um id; sem linha na lista, o próprio id.
    pub fn name_of(&self, id: &str) -> String {
        self.rows
            .iter()
            .find(|row| row.id == id)
            .map_or_else(|| id.to_string(), |row| row.name.clone())
    }

    /// Escolhe o dispositivo `id` e grava a escolha nas configurações:
    /// um `hw:` liga o bit-perfect (toca exclusivo); o compartilhado o
    /// desliga. `false` quando nada mudou (id desconhecido ou o mesmo já
    /// marcado) — quem chama só reinicia o motor quando muda.
    pub fn select(&mut self, id: &str, settings: &mut Settings) -> bool {
        let Some(row) = self.rows.iter().find(|row| row.id == id) else {
            return false;
        };
        if self.selected == id {
            return false;
        }
        settings.audio_device = row.exclusive.then(|| row.id.clone());
        settings.bit_perfect = row.exclusive;
        self.selected = id.to_string();
        true
    }
}

/// O que a UI diz de um motivo de fallback.
fn fallback_text(reason: FallbackReason) -> &'static str {
    match reason {
        FallbackReason::InUse => messages::FALLBACK_IN_USE.text(),
        FallbackReason::NotAllowed => messages::FALLBACK_NOT_ALLOWED.text(),
        FallbackReason::NoDevice => messages::FALLBACK_NO_DEVICE.text(),
        FallbackReason::Unsupported => messages::FALLBACK_UNSUPPORTED.text(),
    }
}

/// `24-bit / 96 kHz` (a taxa com uma casa só quando não é inteira).
fn format_text(params: &StreamParams) -> String {
    let rate = f64::from(params.sample_rate) / 1000.0;
    let rate = if rate.fract() == 0.0 {
        format!("{rate:.0}")
    } else {
        format!("{rate:.1}")
    };
    format!("{}-bit / {rate} kHz", params.valid_bits)
}

/// A linha de status da saída. Nunca afirma bit-perfect sem estar: o
/// exclusivo precisa estar tocando, o volume em 100% (ou no controle do
/// próprio dispositivo), sem crossfade e com fonte sem perda. Fallback e
/// razões vêm sempre à vista.
///
/// Com volume de hardware o motor PULA a mistura (o `software_volume` fica
/// em 1.0 e o `maybe_crossfade` não engata, para não tocar nas amostras):
/// o crossfade pedido aparece então como indisponível, não como "on" —
/// dizer "on" sugeriria uma mistura que não acontece.
pub fn status_line(device: &str, state: &OutputState) -> String {
    let mut blockers: Vec<&str> = Vec::new();
    if !state.report.hardware_volume && (state.volume - 1.0).abs() > f32::EPSILON {
        blockers.push(messages::BLOCKER_VOLUME.text());
    }
    if state.crossfade_secs > 0.0 {
        blockers.push(if state.report.hardware_volume {
            messages::BLOCKER_CROSSFADE_HW.text()
        } else {
            messages::BLOCKER_CROSSFADE.text()
        });
    }
    if state.lossy {
        blockers.push(messages::BLOCKER_LOSSY.text());
    }
    let format = state.report.params.as_ref().map(format_text);
    let reasons = blockers.join(", ");
    if !state.requested_exclusive {
        let shared = messages::BLOCKER_SHARED.text();
        let reasons = if reasons.is_empty() {
            shared.to_string()
        } else {
            format!("{shared}, {reasons}")
        };
        return messages::OUTPUT_SHARED.fill(&[("device", &device), ("reasons", &reasons)]);
    }
    if let Some(reason) = state.report.fallback {
        return messages::OUTPUT_FELL_BACK.fill(&[("reasons", &fallback_text(reason))]);
    }
    let Some(format) = format.filter(|_| state.report.exclusive) else {
        return messages::OUTPUT_WAITING.fill(&[("device", &device)]);
    };
    let args: [(&str, &dyn Display); 3] = [
        ("format", &format),
        ("device", &device),
        ("reasons", &reasons),
    ];
    if blockers.is_empty() {
        messages::OUTPUT_BIT_PERFECT.fill(&args)
    } else {
        messages::OUTPUT_EXCLUSIVE.fill(&args)
    }
}

/// O popover do seletor: a lista, a escolha e o status. Entidade para
/// guardar a lista (enumerar o ALSA a cada quadro seria caro).
pub struct AudioOutputMenu {
    player: Entity<Player>,
    settings: Entity<Settings>,
    dirs: Option<AppDirs>,
    rows: Vec<DeviceRow>,
}

impl AudioOutputMenu {
    pub fn new(player: Entity<Player>, settings: Entity<Settings>, dirs: Option<AppDirs>) -> Self {
        Self {
            player,
            settings,
            dirs,
            rows: list_devices(),
        }
    }

    /// A lista de novo (uma placa USB pode ter entrado desde a última vez).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.rows = list_devices();
        cx.notify();
    }

    fn picker(&self, cx: &gpui_kit::App) -> Picker {
        let settings = self.settings.read(cx);
        Picker::new(self.rows.clone(), settings.audio_device.as_deref())
    }

    /// O primeiro dispositivo exclusivo da lista (`None` = só há o
    /// compartilhado): o interruptor bit-perfect dos Ajustes usa.
    pub fn first_exclusive_id(&self) -> Option<String> {
        self.rows
            .iter()
            .find(|row| row.exclusive)
            .map(|row| row.id.clone())
    }

    /// A linha de status de agora.
    pub fn status(&self, cx: &gpui_kit::App) -> String {
        let player = self.player.read(cx);
        let picker = self.picker(cx);
        let device = match player.audio_device() {
            Some(id) => picker.name_of(id),
            None => picker.name_of(DEFAULT_ID),
        };
        status_line(&device, &player.output_state())
    }

    /// O clique numa linha: grava a escolha e, se mudou, reinicia o motor
    /// (fila preservada, pausado na posição).
    pub fn choose(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut picker = self.picker(cx);
        let mut next = self.settings.read(cx).clone();
        if !picker.select(id, &mut next) {
            return;
        }
        let device = next.exclusive_device().map(str::to_owned);
        if let Some(dirs) = &self.dirs
            && let Err(error) = next.save(dirs)
        {
            log::warn!("não foi possível gravar o dispositivo de saída: {error}");
        }
        self.settings.update(cx, |settings, cx| {
            *settings = next;
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_output_device(device, cx));
        cx.notify();
    }
}

impl Render for AudioOutputMenu {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// O botão da player bar com o popover do seletor.
pub fn output_button(menu: Entity<AudioOutputMenu>, trigger: Button) -> impl IntoElement {
    let on_open = menu.clone();
    Popover::new("output-popover")
        .trigger(trigger)
        // Uma placa que entrou desde a última vez aparece ao abrir.
        .on_open_change(move |open, _, cx| {
            if *open {
                on_open.update(cx, |menu, cx| menu.refresh(cx));
            }
        })
        .content(move |_, _, cx| device_list(&menu, "output", cx).w(px(280.0)))
}

/// A lista de dispositivos com a escolha marcada e o status embaixo: o
/// popover da player bar e os Ajustes mostram a mesma. `prefix` separa os
/// ids das duas.
pub fn device_list(menu: &Entity<AudioOutputMenu>, prefix: &str, cx: &App) -> Div {
    let tidal = cx.tidal().clone();
    let (rows, selected, status) = {
        let menu = menu.read(cx);
        let picker = menu.picker(cx);
        let selected: Vec<bool> = picker
            .rows()
            .iter()
            .map(|row| picker.is_selected(&row.id))
            .collect();
        (picker.rows().to_vec(), selected, menu.status(cx))
    };
    let mut list = v_flex().gap(px(space::SCALE[1]));
    for (row, selected) in rows.into_iter().zip(selected) {
        let menu = menu.clone();
        let id = row.id.clone();
        let label = if selected {
            format!("✓ {}", row.name)
        } else {
            row.name.clone()
        };
        list = list.child(
            Button::new(format!("{prefix}-{}", row.id))
                .ghost()
                .label(label)
                .w_full()
                .on_click(move |_, _, cx| {
                    menu.update(cx, |menu, cx| menu.choose(&id, cx));
                }),
        );
    }
    list.child(
        with_text_style(
            div()
                .id(format!("{prefix}-status"))
                .test_support()
                .child(status),
            STATUS_TEXT,
        )
        .text_color(tidal.text_20)
        .px(px(space::SCALE[2]))
        .pt(px(space::SCALE[2])),
    )
}

#[cfg(test)]
mod tests {
    use audio_out::{FallbackReason, OutputReport, PcmFormat, StreamParams};

    use super::*;
    use crate::player::OutputState;
    use crate::settings::Settings;

    fn rows() -> Vec<DeviceRow> {
        vec![
            DeviceRow {
                id: "hw:1,0".into(),
                name: "USB DAC".into(),
                exclusive: true,
            },
            DeviceRow {
                id: "default".into(),
                name: "System default (shared)".into(),
                exclusive: false,
            },
        ]
    }

    fn hires() -> StreamParams {
        StreamParams {
            sample_rate: 96_000,
            channels: 2,
            format: PcmFormat::S32Le,
            bits: 32,
            valid_bits: 24,
        }
    }

    fn exclusive_playing() -> OutputState {
        OutputState {
            requested_exclusive: true,
            report: OutputReport {
                exclusive: true,
                fallback: None,
                params: Some(hires()),
                hardware_volume: false,
            },
            volume: 1.0,
            crossfade_secs: 0.0,
            lossy: false,
        }
    }

    #[test]
    fn picker_lists_devices_and_selects() {
        let mut picker = Picker::new(rows(), None);
        let ids: Vec<&str> = picker.rows().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["default", "hw:1,0"], "o compartilhado vem primeiro");
        assert!(picker.is_selected("default"));

        let mut settings = Settings::default();
        assert!(picker.select("hw:1,0", &mut settings));
        assert_eq!(settings.audio_device.as_deref(), Some("hw:1,0"));
        assert!(settings.bit_perfect, "escolher um hw: pede bit-perfect");
        assert!(picker.is_selected("hw:1,0"));

        assert!(!picker.select("hw:9,9", &mut settings), "id desconhecido");
        assert_eq!(settings.audio_device.as_deref(), Some("hw:1,0"));

        assert!(picker.select("default", &mut settings));
        assert_eq!(settings.audio_device, None);
        assert!(!settings.bit_perfect);
        assert!(
            !picker.select("default", &mut settings),
            "reescolher o mesmo não é mudança (sem restart à toa)"
        );
    }

    #[test]
    fn picker_marks_the_saved_device_even_when_unplugged() {
        let picker = Picker::new(rows(), Some("hw:7,0"));
        assert!(picker.is_selected("hw:7,0"));
        assert!(!picker.is_selected("default"));
        assert_eq!(picker.name_of("hw:7,0"), "hw:7,0", "sem nome, o id");
        assert_eq!(picker.name_of("hw:1,0"), "USB DAC");
    }

    #[test]
    fn status_names_bit_perfect_and_fallback_reason() {
        let status = status_line("USB DAC", &exclusive_playing());
        assert_eq!(
            status,
            "Bit-perfect · 24-bit / 96 kHz → USB DAC (exclusive)"
        );

        let mut cd = exclusive_playing();
        cd.report.params = Some(StreamParams::new(44_100, 2, PcmFormat::S16Le));
        assert_eq!(
            status_line("USB DAC", &cd),
            "Bit-perfect · 16-bit / 44.1 kHz → USB DAC (exclusive)"
        );

        let mut lossy = exclusive_playing();
        lossy.lossy = true;
        let status = status_line("USB DAC", &lossy);
        assert!(status.contains("not bit-perfect"), "{status}");
        assert!(status.contains("lossy"), "{status}");

        let mut fell = exclusive_playing();
        fell.report = OutputReport {
            exclusive: false,
            fallback: Some(FallbackReason::InUse),
            params: Some(hires()),
            hardware_volume: false,
        };
        let status = status_line("USB DAC", &fell);
        assert!(status.contains("shared"), "{status}");
        assert!(status.contains("in use by another app"), "{status}");
        assert!(!status.starts_with("Bit-perfect"), "{status}");

        for (reason, text) in [
            (FallbackReason::NotAllowed, "audio group"),
            (FallbackReason::NoDevice, "not found"),
            (FallbackReason::Unsupported, "format"),
        ] {
            fell.report.fallback = Some(reason);
            let status = status_line("USB DAC", &fell);
            assert!(status.contains(text), "{status}");
        }

        let mut waiting = exclusive_playing();
        waiting.report = OutputReport::default();
        let status = status_line("USB DAC", &waiting);
        assert!(
            status.contains("format known once the device plays"),
            "{status}"
        );
        assert!(
            !status.contains("Bit-perfect ·"),
            "sem prometer antes de tocar: {status}"
        );

        let shared = OutputState {
            requested_exclusive: false,
            report: OutputReport::default(),
            volume: 1.0,
            crossfade_secs: 0.0,
            lossy: false,
        };
        let status = status_line("System default (shared)", &shared);
        assert!(status.contains("shared mode"), "{status}");
        assert!(status.contains("not bit-perfect"), "{status}");
    }

    #[test]
    fn hardware_volume_keeps_bit_perfect() {
        let mut state = exclusive_playing();
        state.volume = 0.5;
        state.report.hardware_volume = true;
        assert_eq!(
            status_line("USB DAC", &state),
            "Bit-perfect · 24-bit / 96 kHz → USB DAC (exclusive)"
        );
        // Com o mixer do dispositivo o fade não mistura (o motor pula):
        // o status conta a indisponibilidade, não uma mistura.
        state.crossfade_secs = 4.0;
        let status = status_line("USB DAC", &state);
        assert!(
            status.contains("crossfade unavailable with hardware volume"),
            "{status}"
        );
        assert!(!status.contains("crossfade on"), "{status}");
        assert!(!status.contains("volume below 100%"), "{status}");
    }

    #[test]
    fn bit_perfect_off_when_volume_below_100() {
        let mut state = exclusive_playing();
        state.volume = 0.8;
        let status = status_line("USB DAC", &state);
        assert!(status.contains("not bit-perfect"), "{status}");
        assert!(status.contains("volume below 100%"), "{status}");
        assert!(!status.starts_with("Bit-perfect"), "{status}");

        state.volume = 1.0;
        assert!(status_line("USB DAC", &state).starts_with("Bit-perfect"));

        state.crossfade_secs = 4.0;
        let status = status_line("USB DAC", &state);
        assert!(status.contains("crossfade on"), "{status}");
        assert!(!status.starts_with("Bit-perfect"), "{status}");
    }
}
