//! Saída ALSA exclusiva: o `hw:` da placa, com reserva de dispositivo.
//!
//! O caminho compartilhado passa pelo servidor de som (PipeWire/PulseAudio,
//! via o `default` do ALSA), que mistura e reamostra. Isto abre o `hw:` da
//! placa direto, na taxa da faixa e num formato que a placa toma como é,
//! com a reamostragem e a conversão do ALSA desligadas. Um servidor segurando
//! a placa é convidado a largar antes, pelo protocolo de reserva de
//! dispositivo ([`super::reserve`]) — e a retoma quando largamos.
//!
//! Blueprint TidalFast (`exclusive/alsa.rs`), ADAPTADO ao nosso contrato
//! [`crate::Output`] (push síncrono): sem thread de render — o `write`
//! entrega os bytes ao dispositivo em loop `writei` como o backend
//! compartilhado —, com contador `played_frames` próprio em software que
//! nunca zera; `pause` drena, fecha e SOLTA a reserva; `resume` re-reserva e
//! reabre sem zerar os frames; `stop` iguala o pause e esquece os params.

use std::ffi::CString;
use std::time::Duration;

use alsa::mixer::{MilliBel, Mixer, SelemChannelId, SelemId};
use alsa::pcm::{Access, Format, HwParams, PCM};
use alsa::{Direction, Round, ValueOr};

use super::reserve::{self, Outcome};
use super::{DeviceFormat, PROBED_RATES, Want, candidates, encode, relative_db};
use crate::output::{FallbackReason, Output, OutputError, PcmBuffer, PcmFormat, StreamParams};

/// O buffer próprio da placa. A fila do motor na frente segura o resto.
const DEVICE_BUFFER_US: u32 = 100_000;
/// Períodos do buffer próprio da placa.
const PERIODS: u32 = 4;
/// Quantas tentativas quando o dispositivo está em uso: o motor que o nosso
/// substituiu pode ainda estar largando.
const IN_USE_TRIES: u32 = 4;
/// Espera entre as tentativas de um dispositivo em uso.
const IN_USE_WAIT: Duration = Duration::from_millis(150);

/// Um formato ALSA de hardware para um formato de dispositivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HwFormat {
    /// 16 bits little-endian.
    S16,
    /// 24 bits em 3 bytes.
    S243,
    /// 32 bits little-endian.
    S32,
    /// 24 bits nos bytes BAIXOS de 32 (o `encode` escreve no alto).
    S24Low,
    /// Float de 32 bits.
    Float,
}

fn alsa_format(format: HwFormat) -> Format {
    match format {
        HwFormat::S16 => Format::s16(),
        HwFormat::S243 => Format::S243LE,
        HwFormat::S32 => Format::s32(),
        HwFormat::S24Low => Format::s24(),
        HwFormat::Float => Format::float(),
    }
}

/// Um formato ALSA de hardware para um formato de dispositivo, e se amostras
/// de 24 bits moram nos bytes baixos das palavras de 32 (`S24_LE`) em vez
/// dos altos, como o [`encode`] as escreve.
fn alsa_formats(format: &DeviceFormat) -> &'static [(HwFormat, bool)] {
    match (format.float, format.container_bits, format.valid_bits) {
        (true, 32, _) => &[(HwFormat::Float, false)],
        (false, 16, 16) => &[(HwFormat::S16, false)],
        (false, 24, 24) => &[(HwFormat::S243, false)],
        // 24 bits no alto de 32 são uma palavra de 32 cujo byte baixo é zero.
        (false, 32, 24) => &[(HwFormat::S32, false), (HwFormat::S24Low, true)],
        (false, 32, 32) => &[(HwFormat::S32, false)],
        _ => &[],
    }
}

/// Uma placa de reprodução, como `hw:CARD,DEV` a endereça.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub card: i32,
    pub device: u32,
    /// O nome que as pessoas conhecem, ex. "HDA Intel PCH, ALC1220 Analog".
    pub label: String,
}

impl Target {
    fn pcm(&self) -> String {
        format!("hw:{},{}", self.card, self.device)
    }
}

/// A placa e o dispositivo que um nome da configuração de saída quer dizer.
/// `None` (ou um nome de servidor de som, como `default` ou `pipewire`) quer
/// dizer a placa padrão do ALSA.
fn resolve(name: Option<&str>) -> Result<Target, OutputError> {
    let wanted = name.map(str::trim).filter(|name| !name.is_empty());
    if let Some(wanted) = wanted {
        if let Some((card, device)) = card_and_device(wanted) {
            return target(&card, device);
        }
        // A configuração guarda o nome que a saída compartilhada listou, que
        // é a primeira linha da descrição de um hint do ALSA.
        if let Ok(hints) = alsa::device_name::HintIter::new_str(None, "pcm") {
            for hint in hints {
                let (Some(id), Some(desc)) = (hint.name, hint.desc) else {
                    continue;
                };
                if desc.lines().next().map(str::trim) == Some(wanted)
                    && let Some((card, device)) = card_and_device(&id)
                {
                    return target(&card, device);
                }
            }
        }
        log::info!("bit-perfect: {wanted:?} não nomeia placa de som; usando a padrão");
    }
    default_target()
}

/// O `CARD` e o `DEV` de um nome de dispositivo ALSA de uma placa, como
/// `hw:CARD=PCH,DEV=0`, `plughw:1,0`, `front:CARD=DAC,DEV=0` ou
/// `sysdefault:CARD=PCH`. `None` para nomes que não são de uma placa, como
/// `default`, `pipewire`, `pulse` ou `dmix`.
fn card_and_device(name: &str) -> Option<(String, u32)> {
    let (_, args) = name.split_once(':')?;
    let mut card = None;
    let mut device = 0;
    for (index, part) in args.split(',').enumerate() {
        let (key, value) = match part.split_once('=') {
            Some((key, value)) => (key.trim(), value.trim()),
            None if index == 0 => ("CARD", part.trim()),
            None if index == 1 => ("DEV", part.trim()),
            None => continue,
        };
        match key {
            "CARD" if !value.is_empty() => card = Some(value.to_string()),
            "DEV" => device = value.parse().ok()?,
            _ => {}
        }
    }
    card.map(|card| (card, device))
}

/// Um alvo para a placa `card` (seu índice ou id) e o dispositivo `device`.
fn target(card: &str, device: u32) -> Result<Target, OutputError> {
    let id = CString::new(card).map_err(|_| OutputError::NoDevice("placa sem nome".to_string()))?;
    let index = alsa::Card::from_str(&id)
        .map_err(|_| OutputError::NoDevice(format!("a placa de som {card} não está conectada")))?
        .get_index();
    Ok(Target {
        card: index,
        device,
        label: label(index, device),
    })
}

/// A placa padrão do ALSA (`defaults.pcm.card`, ou `ALSA_CARD`), no seu
/// primeiro dispositivo de reprodução.
fn default_target() -> Result<Target, OutputError> {
    let no_card = || OutputError::NoDevice("nenhuma placa de som".to_string());
    let control = alsa::Ctl::new("hw", false).map_err(|_| no_card())?;
    let card = control.card_info().map_err(|_| no_card())?.get_card();
    let index = card.get_index();
    let device = alsa::ctl::DeviceIter::new(&control)
        .find(|&device| {
            u32::try_from(device)
                .is_ok_and(|device| control.pcm_info(device, 0, Direction::Playback).is_ok())
        })
        .and_then(|device| u32::try_from(device).ok())
        .ok_or_else(no_card)?;
    Ok(Target {
        card: index,
        device,
        label: label(index, device),
    })
}

/// "Placa, Dispositivo", como a lista de dispositivos do ALSA descreve um
/// dispositivo de hardware.
fn label(card: i32, device: u32) -> String {
    let card_name = alsa::Card::new(card)
        .get_name()
        .unwrap_or_else(|_| format!("Placa de som {card}"));
    let device_name = alsa::Ctl::new(&format!("hw:{card}"), false)
        .ok()
        .and_then(|control| {
            let info = control.pcm_info(device, 0, Direction::Playback).ok()?;
            info.get_name().ok().map(str::to_string)
        })
        .filter(|name| !name.is_empty());
    match device_name {
        Some(device_name) => format!("{card_name}, {device_name}"),
        None => card_name,
    }
}

/// O que o negociador pergunta ao hardware: o teste injeta um dublê que
/// registra a ordem das tentativas.
pub(crate) trait Takes {
    /// Se a placa toma `format` na taxa e canais da música, sem converter.
    fn takes(&mut self, format: HwFormat, rate: u32, channels: u16) -> bool;
}

/// A ordem de formatos provada em cada taxa: do mais barato ao mais largo.
const PROBE_FORMATS: [(HwFormat, u16, bool); 5] = [
    (HwFormat::S16, 16, false),
    (HwFormat::S243, 24, false),
    (HwFormat::S32, 32, false),
    (HwFormat::S24Low, 24, false),
    (HwFormat::Float, 32, true),
];

/// Prova as 8 [`PROBED_RATES`] em ordem e devolve o que a placa toma: as
/// capacidades para o seletor de dispositivo. Cada taxa fica com o primeiro
/// formato que toma (na ordem de preferência); taxas que nada tomam ficam de
/// fora.
pub(crate) fn probe_capabilities(takes: &mut impl Takes, channels: u16) -> super::Capabilities {
    let mut capabilities = super::Capabilities::default();
    for rate in PROBED_RATES {
        for &(format, valid, float) in &PROBE_FORMATS {
            if takes.takes(format, rate, channels) {
                capabilities.rates.push(rate);
                if !capabilities.bits.contains(&valid) {
                    capabilities.bits.push(valid);
                }
                capabilities.float |= float;
                break;
            }
        }
    }
    capabilities.bits.sort_unstable();
    capabilities
}

/// O formato para abrir a placa para `want`: o primeiro candidato que a placa
/// toma na taxa e canais da música, sem converter. `Err(())` = a placa não
/// toma o formato da música de jeito nenhum.
fn negotiate(takes: &mut impl Takes, want: Want) -> Result<(DeviceFormat, HwFormat, bool), ()> {
    for format in candidates(want) {
        for &(hw, low_aligned) in alsa_formats(&format) {
            if takes.takes(hw, want.sample_rate, want.channels) {
                return Ok((format, hw, low_aligned));
            }
        }
    }
    Err(())
}

/// Guarda de reserva injetável: soltar é largar a placa.
pub(crate) trait ReservationHandle: Send {
    /// Larga a placa (o servidor de som a retoma).
    fn release(&mut self);
}

impl ReservationHandle for Option<reserve::Reservation> {
    fn release(&mut self) {
        drop(self.take());
    }
}

/// O que a tentativa de reserva rendeu.
pub(crate) enum ReserveOutcome<R> {
    /// Seguramos a placa.
    Held(R),
    /// Outro programa segurou e (quando `Some`) se nomeou; `None` = sem
    /// barramento ou sem protocolo (abre-se mesmo assim).
    Refused(Option<String>),
}

/// Por que um open falhou, com o errno para o mapa de recusas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpenFail {
    /// Recusado pelo SO, com o errno (`EBUSY`, `EACCES`, `ENOENT`…); `holder`
    /// é quem a reserva nomeou como detentor, quando houve.
    Denied { errno: i32, holder: Option<String> },
    /// A placa não toma o formato da música.
    Unsupported(String),
    /// Falha de configuração do dispositivo.
    Failed(String),
}

/// Um stream exclusivo aberto, real ou dublê.
pub(crate) trait StreamHandle: Send {
    /// O formato negociado do dispositivo.
    fn format(&self) -> DeviceFormat;
    /// Amostras de 24 bits nos bytes baixos (`S24_LE`).
    fn low_aligned(&self) -> bool;
    /// Escreve bytes no formato do dispositivo; devolve os frames aceitos
    /// ou o errno.
    fn write_bytes(&mut self, bytes: &[u8]) -> Result<usize, i32>;
    /// Recupera um underrun/suspend (`EPIPE`/`ESTRPIPE`).
    fn recover(&mut self, errno: i32) -> bool;
    /// Espera o buffer próprio da placa esvaziar (tolerante a underrun).
    fn drain(&mut self);
    /// Se a placa tem controle próprio de volume (hardware).
    fn has_volume(&self) -> bool;
    /// Move o controle próprio para `gain` (0 mudo … 1 topo).
    fn set_volume(&mut self, gain: f64);
}

/// O hardware por trás da saída exclusiva: o ALSA de verdade, ou um dublê
/// que roteiriza reserva/open e conta tudo (os testes).
pub(crate) trait Backend: Send {
    /// Guarda de reserva deste backend.
    type Reservation: ReservationHandle;
    /// Stream aberto deste backend.
    type Stream: StreamHandle;
    /// Reserva a placa; `Refused` carrega quem segurou (ou nada).
    fn reservation(&mut self, card: i32, label: &str) -> ReserveOutcome<Self::Reservation>;
    /// Resolve o nome da configuração na placa alvo.
    fn resolve(&mut self, name: Option<&str>) -> Result<Target, OutputError>;
    /// Abre o stream na placa para `want`; `holder` é o detentor nomeado.
    fn open(
        &mut self,
        target: &Target,
        want: Want,
        holder: Option<&str>,
    ) -> Result<Self::Stream, OpenFail>;
    /// Dorme entre tentativas (o dublê só registra, para o teste ser rápido).
    fn sleep(&mut self, duration: Duration);
}

/// Por que a placa não abriu, em palavras claras.
pub(crate) fn open_refusal(errno: i32, target: &Target, holder: Option<&str>) -> OutputError {
    let name = &target.label;
    match errno {
        libc::EBUSY => OutputError::InUse(match holder {
            Some(holder) => format!(
                "{name} está em uso por {holder}, que não largou. Feche-o, ou impeça-o de usar a placa, para tocar bit-perfect"
            ),
            None => format!(
                "{name} está em uso por outro app ou pelo servidor de som. Feche o outro app, ou deixe o servidor largar a placa, para tocar bit-perfect"
            ),
        }),
        libc::EACCES | libc::EPERM => OutputError::NotAllowed(format!(
            "o TidalGPUI não pode abrir {name} diretamente. Adicione seu usuário ao grupo audio, ou libere o acesso ao dispositivo no sandbox"
        )),
        libc::ENOENT | libc::ENODEV | libc::ENXIO => {
            OutputError::NoDevice(format!("{name} não está mais disponível"))
        }
        _ => OutputError::Failed(format!(
            "{name} não abriu direto: {}",
            std::io::Error::from_raw_os_error(errno)
        )),
    }
}

/// Os elementos de mixer que são o volume geral de reprodução de uma placa,
/// do melhor para o pior. Uma placa `hw:` não tem volume de software, então
/// cada um move o controle próprio de hardware da placa (o amplificador de
/// um codec ou o atenuador de um DAC).
const VOLUME_ELEMENTS: [&str; 6] = [
    "Master",
    "PCM",
    "Digital",
    "Headphone",
    "Speaker",
    "Line Out",
];

const CHANNELS: [SelemChannelId; 2] = [SelemChannelId::FrontLeft, SelemChannelId::FrontRight];

/// O controle próprio de volume de reprodução de uma placa, quando ela tem um
/// em hardware: a saída exclusiva pula o volume do servidor de som, então o
/// controle do jogador tem que mover o hardware. O nível em que estava é
/// reposto quando a placa é largada, para os outros apps a encontrarem como
/// deixaram.
///
/// Sem `Mixer` guardado (que prenderia o fio à_thread e ao `Send` do ALSA):
/// cada operação abre o mixer, aplica e fecha; o `open` só fotografa.
struct HwVolume {
    card: i32,
    name: &'static str,
    min_db: i64,
    max_db: i64,
    min: i64,
    max: i64,
    original: Vec<(SelemChannelId, i64)>,
    /// O nível em que estava, em milibéis, quando há escala em dB.
    original_db: Option<i64>,
    original_switch: Option<i32>,
}

impl HwVolume {
    /// Fotografa o controle da placa do `target`, quando há um em hardware.
    fn open(target: &Target) -> Option<Self> {
        let mixer = Mixer::new(&format!("hw:{}", target.card), false).ok()?;
        let name = VOLUME_ELEMENTS.iter().find(|name| {
            let id = SelemId::new(name, 0);
            let Some(selem) = mixer.find_selem(&id) else {
                return false;
            };
            selem.has_playback_volume() && selem.get_playback_volume_range().1 > 0
        })?;
        let selem = mixer.find_selem(&SelemId::new(name, 0))?;
        let (min, max) = selem.get_playback_volume_range();
        let (MilliBel(min_db), MilliBel(max_db)) = selem.get_playback_db_range();
        let original: Vec<_> = CHANNELS
            .iter()
            .filter(|&&channel| selem.has_playback_channel(channel))
            .filter_map(|&channel| Some((channel, selem.get_playback_volume(channel).ok()?)))
            .collect();
        if original.is_empty() {
            return None;
        }
        let original_db = selem
            .get_playback_vol_db(original[0].0)
            .ok()
            .map(|MilliBel(db)| db);
        let original_switch = selem
            .has_playback_switch()
            .then(|| selem.get_playback_switch(SelemChannelId::FrontLeft).ok())
            .flatten();
        Some(Self {
            card: target.card,
            name,
            min_db,
            max_db,
            min,
            max,
            original,
            original_db,
            original_switch,
        })
    }

    /// Move o controle para `gain`: decibéis dentro da escala quando ela há,
    /// senão uma fração dos passos. Zero muta.
    fn set(&self, gain: f64) {
        let Some(mixer) = Mixer::new(&format!("hw:{}", self.card), false).ok() else {
            return;
        };
        let Some(selem) = mixer.find_selem(&SelemId::new(self.name, 0)) else {
            return;
        };
        if gain <= 0.0 {
            if selem.has_playback_switch() {
                let _ = selem.set_playback_switch_all(0);
            } else {
                let _ = selem.set_playback_volume_all(self.min);
            }
            return;
        }
        if selem.has_playback_switch() {
            let _ = selem.set_playback_switch_all(1);
        }
        // Desce do nível em que o servidor deixou, nunca além dele, como o
        // volume da saída compartilhada multiplica o do sistema.
        match self.original_db {
            Some(original) if self.max_db > self.min_db => {
                let db = relative_db(
                    original as f32 / 100.0,
                    gain,
                    self.min_db as f32 / 100.0,
                    self.max_db as f32 / 100.0,
                )
                .map_or(self.min_db, |db| (f64::from(db) * 100.0).round() as i64);
                let _ = selem.set_playback_db_all(MilliBel(db), Round::Floor);
            }
            _ => {
                let top = self.original.first().map_or(self.max, |&(_, value)| value);
                let span = (top - self.min).max(0) as f64;
                let _ =
                    selem.set_playback_volume_all(self.min + (span * gain.min(1.0)).round() as i64);
            }
        }
    }

    /// Repõe o nível em que estava (chamado no drop do stream).
    fn restore(&self) {
        let Some(mixer) = Mixer::new(&format!("hw:{}", self.card), false).ok() else {
            return;
        };
        let Some(selem) = mixer.find_selem(&SelemId::new(self.name, 0)) else {
            return;
        };
        for &(channel, value) in &self.original {
            let _ = selem.set_playback_volume(channel, value);
        }
        if let Some(switch) = self.original_switch {
            let _ = selem.set_playback_switch_all(switch);
        }
    }
}

/// Um `hw:` aberto de verdade, num formato negociado.
pub(crate) struct RealStream {
    pcm: PCM,
    label: String,
    format: DeviceFormat,
    low_aligned: bool,
    volume: Option<HwVolume>,
}

impl RealStream {
    /// Abre a placa do `target` para `want`: negocia o formato, configura o
    /// hardware (reamostragem desligada, buffer de 100 ms × 4 períodos),
    /// fotografa o volume de hardware.
    fn open(target: &Target, want: Want, _holder: Option<&str>) -> Result<Self, OpenFail> {
        let pcm_name = target.pcm();
        let pcm =
            PCM::new(&pcm_name, Direction::Playback, false).map_err(|error| OpenFail::Denied {
                errno: error.errno(),
                holder: None,
            })?;
        let mut takes = RealTakes { pcm: &pcm };
        let (format, hw_format, low_aligned) = negotiate(&mut takes, want).map_err(|()| {
            OpenFail::Unsupported(format!(
                "{} não toca a música {} diretamente",
                target.label,
                describe_want(&want),
            ))
        })?;
        let failed = |error: alsa::Error| OpenFail::Failed(format!("{}: {error}", target.label));
        let (period_frames, buffer_frames) = {
            let hw = HwParams::any(&pcm).map_err(failed)?;
            hw.set_rate_resample(false).map_err(failed)?;
            hw.set_access(Access::RWInterleaved).map_err(failed)?;
            hw.set_format(alsa_format(hw_format)).map_err(failed)?;
            hw.set_channels(u32::from(want.channels)).map_err(failed)?;
            hw.set_rate(want.sample_rate, ValueOr::Nearest)
                .map_err(failed)?;
            hw.set_buffer_time_near(DEVICE_BUFFER_US, ValueOr::Nearest)
                .map_err(failed)?;
            hw.set_period_time_near(DEVICE_BUFFER_US / PERIODS, ValueOr::Nearest)
                .map_err(failed)?;
            pcm.hw_params(&hw).map_err(failed)?;
            let rate = hw.get_rate().map_err(failed)?;
            if rate != want.sample_rate {
                return Err(OpenFail::Unsupported(format!(
                    "{} toca {rate} Hz, não os {} Hz da música",
                    target.label, want.sample_rate
                )));
            }
            (
                hw.get_period_size().map_err(failed)?,
                hw.get_buffer_size().map_err(failed)?,
            )
        };
        {
            let sw = pcm.sw_params_current().map_err(failed)?;
            // Começa com o buffer da placa quase cheio, e acorda com espaço
            // para um período.
            sw.set_start_threshold((buffer_frames - period_frames).max(period_frames))
                .map_err(failed)?;
            sw.set_avail_min(period_frames).map_err(failed)?;
            pcm.sw_params(&sw).map_err(failed)?;
        }
        pcm.prepare().map_err(failed)?;
        let capabilities = probe_capabilities(&mut RealTakes { pcm: &pcm }, want.channels);
        log::info!(
            "exclusivo: {} a {:?} (toma {})",
            target.label,
            format,
            capabilities.describe()
        );
        Ok(Self {
            pcm,
            label: target.label.clone(),
            format,
            low_aligned,
            volume: HwVolume::open(target),
        })
    }
}

impl StreamHandle for RealStream {
    fn format(&self) -> DeviceFormat {
        self.format
    }

    fn low_aligned(&self) -> bool {
        self.low_aligned
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<usize, i32> {
        match self.pcm.io_bytes().writei(bytes) {
            Ok(frames) => Ok(frames),
            Err(error) => Err(error.errno()),
        }
    }

    fn recover(&mut self, errno: i32) -> bool {
        // Underrun ou suspend: começa de novo.
        (errno == libc::EPIPE || errno == libc::ESTRPIPE) && self.pcm.prepare().is_ok()
    }

    fn drain(&mut self) {
        if let Err(error) = self.pcm.drain()
            && error.errno() != libc::EPIPE
            && error.errno() != libc::ESTRPIPE
        {
            // O pause solta de todo jeito; só registra.
            log::warn!("exclusivo: drain de {}: {error}", self.label);
        }
    }

    fn has_volume(&self) -> bool {
        self.volume.is_some()
    }

    fn set_volume(&mut self, gain: f64) {
        if let Some(volume) = &self.volume {
            volume.set(gain);
        }
    }
}

impl Drop for RealStream {
    fn drop(&mut self) {
        // Repõe o volume de hardware: os outros apps encontram a placa como
        // deixaram.
        if let Some(volume) = &self.volume {
            volume.restore();
        }
    }
}

/// O `Takes` real: pergunta ao hardware via `HwParams`, sem aplicar nada.
struct RealTakes<'a> {
    pcm: &'a PCM,
}

impl Takes for RealTakes<'_> {
    fn takes(&mut self, format: HwFormat, rate: u32, channels: u16) -> bool {
        let Ok(hw) = HwParams::any(self.pcm) else {
            return false;
        };
        hw.set_rate_resample(false).is_ok()
            && hw.set_access(Access::RWInterleaved).is_ok()
            && hw.test_format(alsa_format(format)).is_ok()
            && hw.set_format(alsa_format(format)).is_ok()
            && hw.test_channels(u32::from(channels)).is_ok()
            && hw.set_channels(u32::from(channels)).is_ok()
            && hw.test_rate(rate).is_ok()
    }
}

/// O backend real: reserva via D-Bus, abre via ALSA, dorme de verdade.
pub(crate) struct AlsaBackend;

impl Backend for AlsaBackend {
    type Reservation = Option<reserve::Reservation>;
    type Stream = RealStream;

    fn reservation(&mut self, card: i32, label: &str) -> ReserveOutcome<Self::Reservation> {
        match reserve::acquire(card, label) {
            Outcome::Held(reservation) => ReserveOutcome::Held(Some(reservation)),
            Outcome::Refused(holder) => ReserveOutcome::Refused(Some(holder)),
            Outcome::Unavailable => ReserveOutcome::Refused(None),
        }
    }

    fn resolve(&mut self, name: Option<&str>) -> Result<Target, OutputError> {
        resolve(name)
    }

    fn open(
        &mut self,
        target: &Target,
        want: Want,
        holder: Option<&str>,
    ) -> Result<Self::Stream, OpenFail> {
        RealStream::open(target, want, holder)
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// "24-bit / 96 kHz" para as mensagens de recusa.
fn describe_want(want: &Want) -> String {
    match want.bits {
        Some(bits) => format!("{bits}-bit / {} Hz", want.sample_rate),
        None => format!("{} Hz", want.sample_rate),
    }
}

/// Move amostras de 24 bits dos três bytes altos de cada palavra de 32
/// little-endian para os três baixos, com extensão de sinal, como o `S24_LE`
/// as quer. O byte baixo que o [`encode`] escreveu é zero — nada se perde.
fn to_low_aligned(words: &mut [u8]) {
    for word in words.as_chunks_mut::<4>().0 {
        *word = (i32::from_le_bytes(*word) >> 8).to_le_bytes();
    }
}

/// Amostras intercaladas little-endian → `±1.0` em fundo de escala.
fn to_f64(bytes: &[u8], format: PcmFormat) -> Vec<f64> {
    match format {
        PcmFormat::S16Le => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|word| f64::from(i16::from_le_bytes(*word)) / 32_768.0)
            .collect(),
        PcmFormat::S32Le => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| f64::from(i32::from_le_bytes(*word)) / 2_147_483_648.0)
            .collect(),
    }
}

/// Se dá para copiar os bytes do fluxo direto ao dispositivo: mesmo container
/// inteiro, mesmos bits válidos, sem alinhamento baixo.
fn same_layout(params: &StreamParams, device: &DeviceFormat, low_aligned: bool) -> bool {
    !low_aligned
        && !device.float
        && device.container_bits as usize == params.format.bytes_per_sample() * 8
        && device.valid_bits == u16::from(params.valid_bits)
}

/// Converte o bloco do fluxo para o formato negociado do dispositivo.
fn convert(
    bytes: &[u8],
    params: &StreamParams,
    device: &DeviceFormat,
    low_aligned: bool,
) -> Vec<u8> {
    let samples = to_f64(bytes, params.format);
    let mut out =
        Vec::with_capacity(samples.len() * device.block_align() / device.channels as usize);
    encode(&samples, device, &mut out);
    if low_aligned {
        to_low_aligned(&mut out);
    }
    out
}

/// A saída exclusiva: segura a reserva e o `hw:` enquanto o fluxo vive.
pub(crate) struct ExclusiveAlsaOutput<B: Backend = AlsaBackend> {
    backend: B,
    /// O nome da configuração (`None` = placa padrão).
    setting: Option<String>,
    reservation: Option<B::Reservation>,
    stream: Option<B::Stream>,
    params: Option<StreamParams>,
    /// Frames aceitos por `write` (contador em software; nunca zera).
    played: u64,
    /// O ganho do jogador, aplicado ao controle de hardware ao abrir.
    gain: Option<f64>,
}

impl<B: Backend> ExclusiveAlsaOutput<B> {
    /// Uma saída exclusiva para a placa do `setting`, sobre este backend.
    pub(crate) fn new(setting: Option<String>, backend: B) -> Self {
        Self {
            backend,
            setting,
            reservation: None,
            stream: None,
            params: None,
            played: 0,
            gain: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn backend(&self) -> &B {
        &self.backend
    }

    /// Move o controle próprio de hardware da placa, quando há um.
    /// Decisão da Task 6: NÃO fiado. O volume do jogador segue em software
    /// no motor, então volume < 100% sai da faixa do bit-perfect e o status
    /// diz isso (um volume de hardware manteria o fluxo intacto, mas mexe no
    /// mixer do usuário e pede um método novo no contrato `Output` e no
    /// motor — fica para a F7 com a UI de volume por dispositivo).
    #[allow(dead_code)]
    pub(crate) fn set_volume(&mut self, gain: f64) {
        self.gain = Some(gain);
        if let Some(stream) = self.stream.as_mut()
            && stream.has_volume()
        {
            stream.set_volume(gain);
        }
    }

    /// Drena o que está no buffer, fecha o dispositivo e SOLTA a reserva.
    fn close_locked(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            stream.drain();
            drop(stream); // snd_pcm_close + restore do volume: libera o `hw:`
        }
        if let Some(mut reservation) = self.reservation.take() {
            reservation.release(); // o servidor de som retoma a placa
        }
    }

    /// Reserva e abre a placa para os params ativos, insistindo no ocupado.
    fn open_locked(&mut self) -> Result<(), OutputError> {
        let params = self
            .params
            .ok_or_else(|| OutputError::Failed("open sem fluxo ativo".to_string()))?;
        let target = self.backend.resolve(self.setting.as_deref())?;
        let want = Want::from(&params);
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut holder = None;
            let mut reservation = match self.backend.reservation(target.card, &target.label) {
                ReserveOutcome::Held(reservation) => Some(reservation),
                ReserveOutcome::Refused(refused) => {
                    holder = refused;
                    None
                }
            };
            match self.backend.open(&target, want, holder.as_deref()) {
                Ok(mut stream) => {
                    // O controle de hardware segue o ganho do jogador.
                    if let Some(gain) = self.gain
                        && stream.has_volume()
                    {
                        stream.set_volume(gain);
                    }
                    self.stream = Some(stream);
                    self.reservation = reservation.take();
                    return Ok(());
                }
                Err(fail) => {
                    // A tentativa falhou: solta a reserva antes de insistir.
                    drop(reservation);
                    match fail {
                        OpenFail::Denied { errno, holder } if errno == libc::EBUSY => {
                            if attempt < IN_USE_TRIES {
                                // O servidor pode estar largando agora.
                                self.backend.sleep(IN_USE_WAIT);
                                continue;
                            }
                            let message =
                                open_refusal(errno, &target, holder.as_deref()).to_string();
                            return Err(OutputError::Fallback {
                                reason: FallbackReason::InUse,
                                message,
                            });
                        }
                        OpenFail::Denied { errno, holder } => {
                            return Err(open_refusal(errno, &target, holder.as_deref()));
                        }
                        OpenFail::Unsupported(message) => {
                            return Err(OutputError::Unsupported(message));
                        }
                        OpenFail::Failed(message) => return Err(OutputError::Failed(message)),
                    }
                }
            }
        }
    }
}

impl<B: Backend> Output for ExclusiveAlsaOutput<B> {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        if params.sample_rate == 0 || params.channels == 0 {
            return Err(OutputError::Failed(format!(
                "parâmetros de fluxo inválidos: {} Hz, {} canais",
                params.sample_rate, params.channels
            )));
        }
        // Um novo start troca o formato em execução: drena, solta e reabre.
        self.close_locked();
        self.params = Some(*params);
        self.open_locked()
    }

    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        let ativos = self
            .params
            .ok_or_else(|| OutputError::Failed("write antes de start".to_string()))?;
        if ativos != buf.params {
            return Err(OutputError::Failed(format!(
                "params do buffer divergem do fluxo: {:?} != {:?}",
                buf.params, ativos
            )));
        }
        let stream = self.stream.as_mut().ok_or_else(|| {
            OutputError::Failed("write sem dispositivo (pausado ou parado)".to_string())
        })?;
        let device = stream.format();
        let frame_size = ativos.frame_size();
        if !buf.bytes.len().is_multiple_of(frame_size) {
            return Err(OutputError::Failed(format!(
                "tamanho do buffer ({}) não é múltiplo do frame ({})",
                buf.bytes.len(),
                frame_size
            )));
        }
        let owned;
        let bytes = if same_layout(&ativos, &device, stream.low_aligned()) {
            &buf.bytes
        } else {
            owned = convert(&buf.bytes, &ativos, &device, stream.low_aligned());
            &owned
        };
        let block = device.block_align();
        // `snd_pcm_writei` em loop; underrun (EPIPE) → prepare + reescreve.
        let mut offset = 0;
        while offset < bytes.len() {
            match stream.write_bytes(&bytes[offset..]) {
                Ok(0) => return Err(OutputError::Failed("writei devolveu 0 frames".to_string())),
                Ok(frames) => {
                    offset += frames * block;
                    self.played += frames as u64;
                }
                Err(errno) if stream.recover(errno) => {}
                Err(errno) => {
                    return Err(OutputError::Failed(format!(
                        "write no dispositivo exclusivo: {}",
                        std::io::Error::from_raw_os_error(errno)
                    )));
                }
            }
        }
        Ok(())
    }

    fn pause(&mut self) -> Result<(), OutputError> {
        // Drena, fecha e SOLTA a reserva: o relógio para e a placa fica livre
        // para outro app. `played_frames` congela até o `resume`.
        self.close_locked();
        Ok(())
    }

    fn resume(&mut self) -> Result<(), OutputError> {
        if self.stream.is_some() {
            return Ok(()); // já aberto: idempotente
        }
        if self.params.is_none() {
            return Err(OutputError::Failed("resume sem fluxo ativo".to_string()));
        }
        // Re-reserva e reabre com os mesmos parâmetros, sem zerar played.
        self.open_locked()
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.close_locked();
        self.params = None;
        Ok(())
    }

    fn played_frames(&self) -> u64 {
        self.played
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::super::{DeviceFormat, PROBED_RATES, Want};
    use super::{
        Backend, ExclusiveAlsaOutput, HwFormat, OpenFail, ReserveOutcome, StreamHandle, Takes,
        Target, open_refusal, probe_capabilities,
    };
    use crate::output::{FallbackReason, Output, OutputError, PcmBuffer, PcmFormat, StreamParams};

    /// Um `Takes` dublê: registra cada tentativa e responde pelo roteiro.
    struct FakeTakes {
        attempts: Vec<(HwFormat, u32, u16)>,
        take: Box<dyn FnMut(HwFormat, u32, u16) -> bool + Send>,
    }

    impl FakeTakes {
        fn refusing() -> Self {
            Self {
                attempts: Vec::new(),
                take: Box::new(|_, _, _| false),
            }
        }

        fn taking_rate(rate: u32) -> Self {
            Self {
                attempts: Vec::new(),
                take: Box::new(move |_, probe, _| probe == rate),
            }
        }
    }

    impl Takes for FakeTakes {
        fn takes(&mut self, format: HwFormat, rate: u32, channels: u16) -> bool {
            self.attempts.push((format, rate, channels));
            (self.take)(format, rate, channels)
        }
    }

    /// Guarda de reserva dublê: o `release` soma no contador.
    struct FakeReservation {
        released: Arc<Mutex<usize>>,
    }

    impl super::ReservationHandle for FakeReservation {
        fn release(&mut self) {
            *self.released.lock().unwrap() += 1;
        }
    }

    /// Resultado roteirizado de um `open` do dublê.
    enum OpenScript {
        Stream(DeviceFormat),
        Fail(OpenFail),
    }

    /// Stream dublê: registra writes, drains, volumes e o restore no drop.
    struct FakeStream {
        format: DeviceFormat,
        low_aligned: bool,
        volume_writes: Arc<Mutex<Vec<f64>>>,
        written_frames: u64,
        drained: usize,
        restored: Arc<Mutex<usize>>,
    }

    impl StreamHandle for FakeStream {
        fn format(&self) -> DeviceFormat {
            self.format
        }

        fn low_aligned(&self) -> bool {
            self.low_aligned
        }

        fn has_volume(&self) -> bool {
            true
        }

        fn write_bytes(&mut self, bytes: &[u8]) -> Result<usize, i32> {
            let frames = bytes.len() / self.format.block_align();
            self.written_frames += frames as u64;
            Ok(frames)
        }

        fn recover(&mut self, _errno: i32) -> bool {
            true
        }

        fn drain(&mut self) {
            self.drained += 1;
        }

        fn set_volume(&mut self, gain: f64) {
            self.volume_writes.lock().unwrap().push(gain);
        }
    }

    impl Drop for FakeStream {
        fn drop(&mut self) {
            *self.restored.lock().unwrap() += 1;
        }
    }

    /// Backend dublê: reserva e open roteirizados, com contadores.
    struct FakeBackend {
        target: Target,
        opens: VecDeque<OpenScript>,
        opened: usize,
        reserved: usize,
        released: Arc<Mutex<usize>>,
        restored: Arc<Mutex<usize>>,
        volumes: Arc<Mutex<Vec<f64>>>,
        sleeps: Vec<Duration>,
        refused: Option<String>,
    }

    impl FakeBackend {
        fn succeeding(format: DeviceFormat) -> Self {
            Self {
                target: Target {
                    card: 0,
                    device: 0,
                    label: "Placa dublê, Saída".to_string(),
                },
                opens: vec![OpenScript::Stream(format)].into(),
                opened: 0,
                reserved: 0,
                released: Arc::new(Mutex::new(0)),
                restored: Arc::new(Mutex::new(0)),
                volumes: Arc::new(Mutex::new(Vec::new())),
                sleeps: Vec::new(),
                refused: None,
            }
        }

        fn failing(fails: Vec<OpenFail>) -> Self {
            let mut backend = Self::succeeding(DeviceFormat {
                sample_rate: 44_100,
                channels: 2,
                container_bits: 16,
                valid_bits: 16,
                float: false,
            });
            backend.opens = fails.into_iter().map(OpenScript::Fail).collect();
            backend
        }
    }

    impl Backend for FakeBackend {
        type Reservation = FakeReservation;
        type Stream = FakeStream;

        fn reservation(&mut self, _card: i32, _label: &str) -> ReserveOutcome<Self::Reservation> {
            self.reserved += 1;
            match self.refused.clone() {
                Some(holder) => ReserveOutcome::Refused(Some(holder)),
                None => ReserveOutcome::Held(FakeReservation {
                    released: Arc::clone(&self.released),
                }),
            }
        }

        fn resolve(&mut self, _name: Option<&str>) -> Result<Target, OutputError> {
            Ok(self.target.clone())
        }

        fn open(
            &mut self,
            _target: &Target,
            want: Want,
            _holder: Option<&str>,
        ) -> Result<Self::Stream, OpenFail> {
            self.opened += 1;
            match self
                .opens
                .pop_front()
                .unwrap_or(OpenScript::Stream(DeviceFormat {
                    sample_rate: want.sample_rate,
                    channels: want.channels,
                    container_bits: 16,
                    valid_bits: 16,
                    float: false,
                })) {
                OpenScript::Stream(mut format) => {
                    format.sample_rate = want.sample_rate;
                    format.channels = want.channels;
                    Ok(FakeStream {
                        format,
                        low_aligned: false,
                        volume_writes: Arc::clone(&self.volumes),
                        written_frames: 0,
                        drained: 0,
                        restored: Arc::clone(&self.restored),
                    })
                }
                OpenScript::Fail(fail) => Err(fail),
            }
        }

        fn sleep(&mut self, duration: Duration) {
            self.sleeps.push(duration);
        }
    }

    fn params_44100_s16() -> StreamParams {
        StreamParams {
            sample_rate: 44_100,
            channels: 2,
            format: PcmFormat::S16Le,
            bits: 16,
            valid_bits: 16,
        }
    }

    fn buffer_with(params: StreamParams, frames: usize) -> PcmBuffer {
        PcmBuffer {
            params,
            bytes: vec![0; frames * params.frame_size()],
        }
    }

    #[test]
    fn hw_open_probes_rates_in_order() {
        // Nada toma: as tentativas saem na ordem das PROBED_RATES, cada taxa
        // com os formatos na ordem de preferência.
        let mut takes = FakeTakes::refusing();
        let capabilities = probe_capabilities(&mut takes, 2);
        assert!(capabilities.rates.is_empty());
        let mut rates: Vec<u32> = takes.attempts.iter().map(|&(_, rate, _)| rate).collect();
        rates.dedup();
        assert_eq!(rates, PROBED_RATES);
        assert_eq!(takes.attempts.len(), PROBED_RATES.len() * 5);
        assert!(takes.attempts.iter().all(|&(_, _, ch)| ch == 2));

        // Só 96 kHz toma: as capacidades o dizem, e a ordem se mantém.
        let mut takes = FakeTakes::taking_rate(96_000);
        let capabilities = probe_capabilities(&mut takes, 2);
        assert_eq!(capabilities.rates, vec![96_000]);
        assert_eq!(capabilities.bits, vec![16]);
        assert!(!capabilities.float);
    }

    #[test]
    fn ebusy_is_inuse_with_retry_then_fallback_reason() {
        use libc::EBUSY;

        // Ocupado para sempre: 4 tentativas com 150 ms entre elas, depois o
        // fallback tipado (a compartilhada assume com o motivo).
        let backend = FakeBackend::failing(vec![
            OpenFail::Denied {
                errno: EBUSY,
                holder: None,
            };
            4
        ]);
        let mut out = ExclusiveAlsaOutput::new(None, backend);
        let error = out.start(&params_44100_s16()).unwrap_err();
        let message = match error {
            OutputError::Fallback {
                reason: FallbackReason::InUse,
                message,
            } => message,
            other => panic!("ocupado persistente vira fallback com motivo: {other:?}"),
        };
        assert!(!message.is_empty(), "o fallback carrega o motivo em texto");
        assert_eq!(out.backend().opened, 4, "4 tentativas no ocupado");
        assert_eq!(
            out.backend().sleeps,
            [Duration::from_millis(150); 3],
            "150 ms entre as tentativas"
        );

        // Ocupado transitório (o servidor largando): a 3ª tenta e abre.
        let backend = FakeBackend::failing(vec![
            OpenFail::Denied {
                errno: EBUSY,
                holder: None,
            };
            2
        ]);
        let mut out = ExclusiveAlsaOutput::new(None, backend);
        out.start(&params_44100_s16()).unwrap();
        assert_eq!(out.backend().opened, 3, "duas recusas e um open");
        assert_eq!(out.backend().sleeps.len(), 2);
    }

    #[test]
    fn eaccess_names_audio_group() {
        let target = Target {
            card: 0,
            device: 0,
            label: "Placa dublê".to_string(),
        };
        let error = open_refusal(libc::EACCES, &target, None);
        assert!(
            matches!(error, OutputError::NotAllowed(_)),
            "EACCES é recusa de permissão: {error:?}"
        );
        assert!(
            error.to_string().contains("audio"),
            "a mensagem nomeia o grupo de áudio: {error}"
        );
        let error = open_refusal(libc::ENOENT, &target, None);
        assert!(
            matches!(error, OutputError::NoDevice(_)),
            "ENOENT é dispositivo ausente: {error:?}"
        );
    }

    #[test]
    fn hw_setting_names_parse_to_card_and_device() {
        use super::card_and_device;

        let cases = [
            ("hw:CARD=PCH,DEV=0", Some(("PCH", 0))),
            ("plughw:CARD=DAC,DEV=1", Some(("DAC", 1))),
            ("hw:1,0", Some(("1", 0))),
            ("plughw:2", Some(("2", 0))),
            ("front:CARD=PCH,DEV=0", Some(("PCH", 0))),
            ("sysdefault:CARD=Audio", Some(("Audio", 0))),
            ("iec958:CARD=PCH,DEV=0", Some(("PCH", 0))),
            ("default", None),
            ("pipewire", None),
            ("pulse", None),
            ("hw:CARD=PCH,DEV=x", None),
        ];
        for (name, expected) in cases {
            let got = card_and_device(name);
            assert_eq!(
                got.as_ref().map(|(card, device)| (card.as_str(), *device)),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn hw_volume_forwards_gain_and_restores_on_drop() {
        let backend = FakeBackend::succeeding(DeviceFormat {
            sample_rate: 48_000,
            channels: 2,
            container_bits: 32,
            valid_bits: 24,
            float: false,
        });
        let volumes = Arc::clone(&backend.volumes);
        let restored = Arc::clone(&backend.restored);
        let mut out = ExclusiveAlsaOutput::new(Some("hw:0,0".to_string()), backend);
        let params = StreamParams {
            sample_rate: 48_000,
            channels: 2,
            format: PcmFormat::S32Le,
            bits: 32,
            valid_bits: 24,
        };
        out.start(&params).unwrap();
        // O ganho do jogador chega ao controle de hardware, sem tocar nas
        // amostras: o stream de 24-em-32 copia os bytes do fluxo direto.
        out.set_volume(0.5);
        out.set_volume(0.25);
        assert_eq!(*volumes.lock().unwrap(), vec![0.5, 0.25]);
        // Fechar repõe o nível (o drop do stream restaura).
        out.stop().unwrap();
        assert_eq!(*restored.lock().unwrap(), 1);
    }

    /// Abre o `hw:` real com reserva e toca um pingo de silêncio. Precisa de
    /// placa livre: `TIDALGPUI_TEST_HW=hw:0,0 cargo test -p audio-out -- --ignored`.
    /// Na máquina do autor (sof-hda-dsp como `hw:0,0`, PipeWire segurando o
    /// `Audio0`), o caminho é: reserva com prioridade 10 → WirePlumber larga
    /// → open exclusivo → no drop/pause, o WirePlumber retoma.
    #[test]
    #[ignore = "abre o hw: real com reserva; rode com --ignored"]
    fn live_hw_exclusive_open_holds_reservation() {
        use super::AlsaBackend;

        let setting = std::env::var("TIDALGPUI_TEST_HW").ok();
        let mut out = ExclusiveAlsaOutput::new(setting, AlsaBackend);
        // O `hw:` raramente toma 44,1 kHz (o HDA costuma ser 48 kHz): tenta
        // as taxas comuns e fica com a primeira que a placa toma.
        let mut opened = None;
        for rate in [48_000, 44_100, 96_000] {
            let params = StreamParams {
                sample_rate: rate,
                channels: 2,
                format: PcmFormat::S16Le,
                bits: 16,
                valid_bits: 16,
            };
            match out.start(&params) {
                Ok(()) => {
                    opened = Some(params);
                    break;
                }
                Err(OutputError::Unsupported(_)) => continue,
                Err(other) => panic!("abrir o hw: exclusivo: {other:?}"),
            }
        }
        let params = opened.expect("a placa não toma 48/44,1/96 kHz no hw:");
        let silence = buffer_with(params, params.sample_rate as usize / 10);
        out.write(&silence).expect("silêncio no hw:");
        assert!(out.played_frames() > 0);
        out.pause().expect("o pause solta a reserva");
        out.resume().expect("o resume retoma a reserva");
        out.stop().expect("stop");
    }

    #[test]
    fn pause_releases_and_resume_keeps_frames() {
        let backend = FakeBackend::succeeding(DeviceFormat {
            sample_rate: 44_100,
            channels: 2,
            container_bits: 16,
            valid_bits: 16,
            float: false,
        });
        let released = Arc::clone(&backend.released);
        let restored = Arc::clone(&backend.restored);
        let mut out = ExclusiveAlsaOutput::new(None, backend);
        let params = params_44100_s16();
        out.start(&params).unwrap();
        out.write(&buffer_with(params, 100)).unwrap();
        assert_eq!(out.played_frames(), 100);

        // Pause: drena, fecha e SOLTA a reserva; o relógio congela.
        out.pause().unwrap();
        assert_eq!(out.played_frames(), 100);
        assert_eq!(*released.lock().unwrap(), 1, "o pause solta a reserva");
        assert_eq!(*restored.lock().unwrap(), 1, "o pause fecha o stream");

        // Resume: re-reserva e reabre com os mesmos params, sem zerar.
        out.resume().unwrap();
        out.write(&buffer_with(params, 50)).unwrap();
        assert_eq!(out.played_frames(), 150);
        assert_eq!(out.backend().reserved, 2, "o resume re-reserva");
        out.stop().unwrap();
        assert_eq!(*released.lock().unwrap(), 2, "o stop também solta");
    }
}
