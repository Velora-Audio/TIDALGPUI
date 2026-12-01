//! Decodificação de faixas de áudio.
//!
//! FLAC sai do symphonia direto; MP4 também, com o corte gapless lido do
//! `moov` (`elst`/`iTunSMPB`, porta do Talune) aplicado por descarte de
//! amostras. O AAC (de MP4, pelo `AudioSpecificConfig`, ou em ADTS, pelo
//! cabeçalho do quadro) sai do rusty_aac, que reconstrói a banda SBR do
//! HE-AAC — o AAC-LC é o que o symphonia faria, mas só o rusty_aac devolve
//! HE-AAC na taxa certa. O contrato de saída é o [`audio_out`]: PCM
//! intercalado little-endian, S16 para fontes de até 16 bits e S32 para
//! hi-res, em chunks de ~100 ms.
//!
//! Erros nunca carregam bytes de áudio: só o que falhou.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Mutex;

use audio_out::{PcmBuffer, PcmFormat, StreamParams};
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;

/// Container de origem dos bytes entregues a [`decode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// MP4/M4A (AAC-LC ou HE-AAC; corte gapless por `elst`/`iTunSMPB`).
    Mp4,
    /// FLAC (16 bits fica S16Le; hi-res de 24 bits vira S32Le).
    Flac,
    /// AAC em ADTS (elementar, `.aac`).
    Adts,
}

/// Erro de decodificação. Nunca carrega bytes de PCM — só o que falhou.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// O container não pôde ser aberto ou reconhecido.
    #[error("o container não pôde ser aberto: {0}")]
    Probe(#[source] SymphoniaError),
    /// Nenhuma faixa de áudio utilizável no container.
    #[error("nenhuma faixa de áudio no container")]
    NoAudioTrack,
    /// A faixa existe, mas não diz sua taxa de amostragem.
    #[error("parâmetros de áudio ausentes: taxa de amostragem")]
    MissingRate,
    /// Falha do demuxer ou do decodificador durante a leitura.
    #[error("falha na decodificação: {0}")]
    Decode(#[source] SymphoniaError),
    /// Falha lendo os bytes de entrada.
    #[error("falha de leitura: {0}")]
    Io(#[source] io::Error),
    /// O stream ADTS não começa com um cabeçalho válido.
    #[error("cabeçalho ADTS inválido")]
    MalformedAdts,
    /// O stream ADTS acabou antes de decodificar qualquer áudio.
    #[error("o stream ADTS não tem quadros de áudio")]
    EmptyAdts,
    /// AAC que o rusty_aac não consegue decodificar.
    #[error("AAC não suportado: {0}")]
    Aac(#[source] rusty_aac::Error),
}

/// Faixa decodificando: entrega PCM em chunks de ~100 ms.
pub struct DecodedStream {
    inner: Inner,
    /// Formato do PCM entregue (fixo na abertura).
    params: StreamParams,
    /// Largura de armazenamento e válida das amostras (16/24→32).
    output_bits: u16,
    valid_bits: u16,
    /// Amostras acumuladas do próximo chunk.
    pending: Vec<u8>,
    pending_frames: u64,
    /// Amostras descartadas no início (priming do corte gapless).
    skip_frames: u64,
    /// Amostras restantes até o fim do corte gapless.
    remaining_frames: Option<u64>,
    /// O fluxo acabou; só resta esvaziar `pending`.
    ended: bool,
}

/// Motor de decodificação ativo: symphonia (FLAC/AAC de MP4) ou rusty_aac.
enum Inner {
    Symphonia {
        format: Box<dyn FormatReader>,
        decoder: Decoder,
        track_id: u32,
    },
    Adts {
        reader: Box<dyn Read + Send>,
        decoder: Box<rusty_aac::AacDecoder>,
    },
}

impl DecodedStream {
    /// Formato do PCM que [`Self::next_pcm`] entrega.
    pub fn params(&self) -> StreamParams {
        self.params
    }

    /// Seek para `secs` pelo formato (Accurate, com Coarse de reserva):
    /// devolve `(descartar, pouso)` — o que descartar por PCM até o alvo
    /// e onde o formato pousou, em quadros (`(0, 0)` já está nele). Só
    /// para seeks que valem a pena (acima de 1 s); abaixo disso, ou sem
    /// seek no formato (ADTS), devolve `None` e o chamador descarta tudo
    /// decodificando. O formato pousa no pacote (antes do alvo): o resto
    /// sai no descarte fino. O priming do gapless cai (já passou) e o
    /// fim do corte desconta o alvo, no arredondamento do pacote.
    pub fn try_seek_secs(&mut self, secs: f64) -> Option<(u64, u64)> {
        if secs <= 0.0 {
            return Some((0, 0));
        }
        if secs <= 1.0 {
            return None;
        }
        let Inner::Symphonia {
            format,
            decoder,
            track_id,
        } = &mut self.inner
        else {
            return None;
        };
        let inteiros = secs.floor().max(0.0) as i64;
        let nanos = ((secs - secs.floor()) * 1_000_000_000.0) as u32;
        let tempo = symphonia::core::units::Time::try_new(inteiros, nanos.min(999_999_999))?;
        let track_id = *track_id;
        let taxa = f64::from(self.params.sample_rate);
        let mut busca = |modo| {
            format.seek(
                modo,
                symphonia::core::formats::SeekTo::Time {
                    time: tempo,
                    track_id: Some(track_id),
                },
            )
        };
        let pouso = match busca(symphonia::core::formats::SeekMode::Accurate)
            .or_else(|_| busca(symphonia::core::formats::SeekMode::Coarse))
        {
            Ok(pouso) => pouso,
            Err(_) => return None,
        };
        decoder.reset();
        self.pending.clear();
        self.pending_frames = 0;
        self.skip_frames = 0;
        let alvo = (secs.max(0.0) * taxa).round() as u64;
        self.remaining_frames = self
            .remaining_frames
            .map(|restam| restam.saturating_sub(alvo));
        // O pouso vem na base de tempo da faixa: o descarte fino cobre
        // do pouso ao alvo (travado no alvo, por segurança).
        let base = format
            .tracks()
            .iter()
            .find(|faixa| faixa.id == track_id)
            .and_then(|faixa| faixa.time_base);
        let pouso_quadros = base.map(|base| {
            (pouso.actual_ts.get() as f64 * f64::from(base.numer.get())
                / f64::from(base.denom.get())
                * taxa)
                .round()
                .max(0.0) as u64
        });
        let pouso_quadros = pouso_quadros.unwrap_or(alvo);
        let fino = alvo.saturating_sub(pouso_quadros).min(alvo);
        Some((fino, pouso_quadros))
    }

    /// Próximo bloco de PCM (~100 ms), `None` no fim da faixa.
    pub fn next_pcm(&mut self) -> Result<Option<PcmBuffer>, DecodeError> {
        let target = u64::from(self.params.sample_rate / 10).max(1);
        while !self.ended && self.pending_frames < target {
            self.pull()?;
        }
        if self.pending.is_empty() {
            return Ok(None);
        }
        let bytes = std::mem::take(&mut self.pending);
        self.pending_frames = 0;
        Ok(Some(PcmBuffer {
            params: self.params,
            bytes,
        }))
    }

    /// Decodifica um pacote (symphonia) ou um quadro (ADTS) para `pending`.
    fn pull(&mut self) -> Result<(), DecodeError> {
        let frame_size = self.params.frame_size().max(1);
        match &mut self.inner {
            Inner::Symphonia {
                format,
                decoder,
                track_id,
            } => loop {
                if self.remaining_frames == Some(0) {
                    self.ended = true;
                    return Ok(());
                }
                let packet = match format.next_packet() {
                    Ok(Some(packet)) => packet,
                    Ok(None) => {
                        self.ended = true;
                        return Ok(());
                    }
                    Err(SymphoniaError::IoError(error))
                        if error.kind() == io::ErrorKind::UnexpectedEof =>
                    {
                        self.ended = true;
                        return Ok(());
                    }
                    Err(SymphoniaError::ResetRequired) => {
                        decoder.reset();
                        continue;
                    }
                    Err(error) => return Err(DecodeError::Decode(error)),
                };
                if packet.track_id != *track_id {
                    continue;
                }
                let Some(mut bytes) = decoder.decode(&packet, self.output_bits, self.valid_bits)?
                else {
                    continue;
                };
                let frames = bytes.len() / frame_size;
                // Corte gapless: o priming sai da frente, o limite corta o fim.
                if self.skip_frames > 0 {
                    let drop = self.skip_frames.min(frames as u64) as usize;
                    bytes.drain(..drop * frame_size);
                    self.skip_frames -= drop as u64;
                    if bytes.is_empty() {
                        continue;
                    }
                }
                if let Some(remaining) = self.remaining_frames {
                    let frames = (bytes.len() / frame_size) as u64;
                    if frames > remaining {
                        bytes.truncate(remaining as usize * frame_size);
                    }
                    self.remaining_frames = Some(remaining.saturating_sub(frames.min(remaining)));
                }
                self.pending.extend_from_slice(&bytes);
                self.pending_frames += (bytes.len() / frame_size) as u64;
                return Ok(());
            },
            Inner::Adts { reader, decoder } => loop {
                let frame = match read_adts_frame(reader)? {
                    Some(frame) => frame,
                    None => {
                        self.ended = true;
                        return Ok(());
                    }
                };
                match decoder.decode(&frame, None) {
                    Ok(audio) if audio.frames() > 0 => {
                        let bytes = float_pcm(&audio.samples, self.output_bits, self.valid_bits);
                        self.pending_frames += audio.frames() as u64;
                        self.pending.extend_from_slice(&bytes);
                        return Ok(());
                    }
                    Ok(_) | Err(rusty_aac::Error::Again | rusty_aac::Error::Eof) => continue,
                    Err(rusty_aac::Error::InvalidData(_)) => continue,
                    Err(error) => return Err(DecodeError::Aac(error)),
                }
            },
        }
    }
}

/// Decodifica `input` como o `container` dado.
///
/// FLAC e ADTS decodificam em fluxo (o leitor só é lido conforme precisa);
/// MP4 também: o corte gapless sai do prefixo (`moov`) e os packets são
/// lidos por offsets seekable direto da fonte, sem carregar a faixa
/// inteira. O `R` precisa ser `'static` porque a faixa (e o leitor dentro
/// dela) viaja com o `DecodedStream` para a thread que decodifica.
pub fn decode<R: Read + Seek + Send + Sync + 'static>(
    input: R,
    container: Container,
) -> Result<DecodedStream, DecodeError> {
    match container {
        Container::Flac => open_symphonia(Box::new(StreamSource::new(input)), "flac", None),
        Container::Mp4 => {
            let mut fonte = input;
            // O corte gapless sai do prefixo (`moov`): só essas janelas
            // viajam na abertura.
            let trim = mp4::trim_from_reader(&mut fonte);
            // O demuxer pede offsets absolutos: volta ao começo e informa
            // o total, quando a fonte o conhece.
            fonte.seek(SeekFrom::Start(0)).map_err(DecodeError::Io)?;
            let total = fonte.seek(SeekFrom::End(0)).ok();
            fonte.seek(SeekFrom::Start(0)).map_err(DecodeError::Io)?;
            open_symphonia(Box::new(SeekSource::new(fonte, total)), "mp4", trim)
        }
        Container::Adts => open_adts(input),
    }
}

/// Abre FLAC/MP4 no symphonia, com o corte gapless do MP4 (se houver).
fn open_symphonia(
    source: Box<dyn MediaSource>,
    extension: &str,
    trim: Option<mp4::Trim>,
) -> Result<DecodedStream, DecodeError> {
    let stream = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(DecodeError::Probe)?;

    let track = format
        .tracks()
        .iter()
        .find(|track| {
            track
                .codec_params
                .as_ref()
                .is_some_and(|params| params.is_audio())
        })
        .cloned()
        .ok_or(DecodeError::NoAudioTrack)?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or(DecodeError::NoAudioTrack)?
        .clone();
    let coded_rate = params.sample_rate.ok_or(DecodeError::MissingRate)?;
    let channels = params
        .channels
        .as_ref()
        .map(|channels| channels.count() as u16)
        .unwrap_or(2);
    // 16 bits ficam em S16; mais que isso (FLAC hi-res de 24) vira S32 com
    // os bits válidos no topo, como o Talune escreve na saída.
    let source_bits = params.bits_per_sample.unwrap_or(16).min(32) as u16;
    let output_bits = if source_bits <= 16 { 16 } else { 32 };
    let valid_bits = source_bits.min(output_bits);
    let (decoder, output_rate) = Decoder::new(&params)?;
    let sample_rate = output_rate.unwrap_or(coded_rate);
    let pcm_format = if output_bits == 16 {
        PcmFormat::S16Le
    } else {
        PcmFormat::S32Le
    };

    // O corte vira descarte no início (priming) e limite no fim.
    let frames = trim.map(|trim| trim.frames(sample_rate));
    let skip_frames = frames.map_or(0, |frames| frames.offset);
    let remaining_frames = frames.and_then(|frames| frames.length);

    Ok(DecodedStream {
        inner: Inner::Symphonia {
            format,
            decoder,
            track_id: track.id,
        },
        params: StreamParams {
            sample_rate,
            channels,
            format: pcm_format,
            // A profundidade da música viaja no params: a saída exclusiva
            // (F5) abre o `hw:` nela (bit-perfect); a compartilhada ignora.
            bits: output_bits as u8,
            valid_bits: valid_bits as u8,
        },
        output_bits,
        valid_bits,
        pending: Vec::new(),
        pending_frames: 0,
        skip_frames,
        remaining_frames,
        ended: false,
    })
}

/// Abre um stream ADTS no rusty_aac: o primeiro quadro define os params.
fn open_adts<R: Read + Send + 'static>(mut reader: R) -> Result<DecodedStream, DecodeError> {
    let mut decoder = rusty_aac::AacDecoder::new();
    let audio = loop {
        let frame = read_adts_frame(&mut reader)?.ok_or(DecodeError::EmptyAdts)?;
        match decoder.decode(&frame, None) {
            Ok(audio) if audio.frames() > 0 => break audio,
            Ok(_) | Err(rusty_aac::Error::Again | rusty_aac::Error::Eof) => continue,
            Err(rusty_aac::Error::InvalidData(_)) => continue,
            Err(error) => return Err(DecodeError::Aac(error)),
        }
    };
    if audio.sample_rate == 0 {
        return Err(DecodeError::MissingRate);
    }
    let params = StreamParams {
        sample_rate: audio.sample_rate,
        channels: audio.channels,
        format: PcmFormat::S16Le,
        // AAC é lossy e sai em S16: 16/16 (sem profundidade a preservar).
        bits: 16,
        valid_bits: 16,
    };
    let pending = float_pcm(&audio.samples, 16, 16);
    let pending_frames = audio.frames() as u64;
    Ok(DecodedStream {
        inner: Inner::Adts {
            reader: Box::new(reader),
            decoder: Box::new(decoder),
        },
        params,
        output_bits: 16,
        valid_bits: 16,
        pending,
        pending_frames,
        skip_frames: 0,
        remaining_frames: None,
        ended: false,
    })
}

/// Decodificador de pacotes: rusty_aac para AAC (SBR/PS), symphonia pro resto.
enum Decoder {
    Symphonia(Box<dyn AudioDecoder>),
    Aac {
        decoder: Box<rusty_aac::AacDecoder>,
        /// O `AudioSpecificConfig` do MP4, para recomeçar após um reset.
        config: Box<[u8]>,
    },
}

impl Decoder {
    /// Escolhe o decodificador e devolve a taxa de saída quando difere da
    /// codificada (HE-AAC com SBR dobra).
    fn new(params: &AudioCodecParameters) -> Result<(Self, Option<u32>), DecodeError> {
        if params.codec == CODEC_ID_AAC
            && let Some(config) = params.extra_data.as_deref()
            && let Ok(decoder) = rusty_aac::AacDecoder::with_config_bytes(config)
        {
            let rate = decoder.output_sample_rate();
            return Ok((
                Self::Aac {
                    decoder: Box::new(decoder),
                    config: config.into(),
                },
                rate,
            ));
        }
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(DecodeError::Decode)?;
        Ok((Self::Symphonia(decoder), params.sample_rate))
    }

    fn reset(&mut self) {
        match self {
            Self::Symphonia(decoder) => decoder.reset(),
            Self::Aac { decoder, config } => {
                if let Ok(fresh) = rusty_aac::AacDecoder::with_config_bytes(config) {
                    **decoder = fresh;
                }
            }
        }
    }

    /// PCM intercalado little-endian de um pacote; `None` pula o pacote.
    fn decode(
        &mut self,
        packet: &Packet,
        output_bits: u16,
        valid_bits: u16,
    ) -> Result<Option<Vec<u8>>, DecodeError> {
        match self {
            Self::Symphonia(decoder) => {
                let decoded = match decoder.decode(packet) {
                    Ok(decoded) => decoded,
                    Err(SymphoniaError::DecodeError(_)) => return Ok(None),
                    Err(error) => return Err(DecodeError::Decode(error)),
                };
                let samples = decoded.samples_interleaved();
                if samples == 0 {
                    return Ok(None);
                }
                let mut bytes = Vec::with_capacity(samples * usize::from(output_bits / 8));
                if output_bits == 16 {
                    let mut pcm = vec![0i16; samples];
                    decoded.copy_to_slice_interleaved::<i16, _>(&mut pcm);
                    for sample in pcm {
                        bytes.extend_from_slice(&sample.to_le_bytes());
                    }
                } else {
                    let mut pcm = vec![0i32; samples];
                    decoded.copy_to_slice_interleaved::<i32, _>(&mut pcm);
                    for sample in pcm {
                        bytes.extend_from_slice(&sample.to_le_bytes());
                    }
                }
                Ok(Some(bytes))
            }
            Self::Aac { decoder, .. } => match decoder.decode(&packet.data, None) {
                Ok(audio) if audio.frames() > 0 => {
                    Ok(Some(float_pcm(&audio.samples, output_bits, valid_bits)))
                }
                Ok(_) | Err(rusty_aac::Error::Again | rusty_aac::Error::Eof) => Ok(None),
                Err(rusty_aac::Error::InvalidData(_)) => Ok(None),
                Err(error) => Err(DecodeError::Aac(error)),
            },
        }
    }
}

/// F32 intercalado → PCM little-endian com a largura dada.
fn float_pcm(samples: &[f32], output_bits: u16, valid_bits: u16) -> Vec<u8> {
    if output_bits == 16 {
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            let value = (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        return bytes;
    }
    let bits = valid_bits.clamp(1, 32);
    let scale = (1u64 << (bits - 1)) as f32;
    let min = -(1i64 << (bits - 1)) as f32;
    let max = ((1i64 << (bits - 1)) - 1) as f32;
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for sample in samples {
        let value = (sample * scale).round().clamp(min, max) as i32;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Lê um quadro ADTS inteiro (cabeçalho incluso); `None` no fim limpo.
fn read_adts_frame(reader: &mut impl Read) -> Result<Option<Vec<u8>>, DecodeError> {
    let mut header = [0u8; 7];
    match reader.read_exact(&mut header) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(DecodeError::Io(error)),
    }
    let parsed = rusty_aac::parse_adts(&header).map_err(|_| DecodeError::MalformedAdts)?;
    if parsed.frame_length < parsed.header_len || parsed.frame_length > 16 * 1024 {
        return Err(DecodeError::MalformedAdts);
    }
    let mut frame = header.to_vec();
    if parsed.header_len > 7 {
        let mut crc = [0u8; 2];
        reader.read_exact(&mut crc).map_err(DecodeError::Io)?;
        frame.extend_from_slice(&crc);
    }
    let mut payload = vec![0u8; parsed.frame_length - parsed.header_len];
    reader.read_exact(&mut payload).map_err(DecodeError::Io)?;
    frame.extend_from_slice(&payload);
    Ok(Some(frame))
}

/// Leitor `Read` vestido de [`MediaSource`] não seekable, para FLAC em fluxo.
struct StreamSource<R> {
    reader: Mutex<R>,
}

impl<R: Read> StreamSource<R> {
    fn new(reader: R) -> Self {
        Self {
            reader: Mutex::new(reader),
        }
    }
}

impl<R: Read> Read for StreamSource<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .read(buf)
    }
}

impl<R: Read> Seek for StreamSource<R> {
    fn seek(&mut self, _position: SeekFrom) -> io::Result<u64> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "stream não é seekable",
        ))
    }
}

impl<R: Read + Send> MediaSource for StreamSource<R> {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

/// Leitor seekable vestido de [`MediaSource`], para o MP4 em fluxo: o
/// demuxer pede offsets absolutos direto da fonte.
struct SeekSource<R> {
    reader: R,
    len: Option<u64>,
}

impl<R> SeekSource<R> {
    fn new(reader: R, len: Option<u64>) -> Self {
        Self { reader, len }
    }
}

impl<R: Read> Read for SeekSource<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }
}

impl<R: Seek> Seek for SeekSource<R> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.reader.seek(position)
    }
}

impl<R: Read + Seek + Send + Sync> MediaSource for SeekSource<R> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

/// Caixas MP4 para o corte gapless: porta do `stream/mp4.rs` do Talune
/// (mesmo autor), sem a varredura de fragmentos — aqui só o `moov` importa.
mod mp4 {
    use std::io::{Read, Seek, SeekFrom};

    const MAX_MOOV_BYTES: u64 = 16 * 1024 * 1024;
    const MAX_BOXES: usize = 16;

    /// Corte declarado pelo `moov`, na escala do `mdhd`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct Trim {
        pub(super) timescale: u32,
        pub(super) priming: u64,
        pub(super) length: Option<u64>,
    }

    /// O corte convertido para frames na taxa de saída.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct TrimFrames {
        pub(super) offset: u64,
        pub(super) length: Option<u64>,
    }

    impl Trim {
        /// Converte o corte para a taxa de saída (HE-AAC dobra a taxa; o
        /// corte escala junto).
        pub(super) fn frames(&self, sample_rate: u32) -> TrimFrames {
            if self.timescale == 0 || sample_rate == 0 {
                return TrimFrames::default();
            }
            TrimFrames {
                offset: scale(self.priming, sample_rate, self.timescale),
                length: self
                    .length
                    .map(|length| scale(length, sample_rate, self.timescale)),
            }
        }
    }

    fn scale(value: u64, numerator: u32, denominator: u32) -> u64 {
        let scaled = u128::from(value) * u128::from(numerator) + u128::from(denominator / 2);
        (scaled / u128::from(denominator)) as u64
    }

    /// Corte gapless do prefixo de um MP4 em fluxo, se o `moov`
    /// declarar um. Só as janelas do começo viajam — nunca a faixa.
    pub(super) fn trim_from_reader(reader: &mut (impl Read + Seek)) -> Option<Trim> {
        let moov = read_moov(reader)?;
        trim_from_moov(&moov)
    }

    /// Lê o corpo da caixa `moov` do começo do arquivo.
    pub(super) fn read_moov(reader: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
        for index in 0..MAX_BOXES {
            let mut header = [0u8; 8];
            reader.read_exact(&mut header).ok()?;
            let kind = &header[4..8];
            if index == 0 && kind != b"ftyp" {
                return None;
            }
            let size = u64::from(u32::from_be_bytes(header[..4].try_into().ok()?));
            if size < 8 {
                return None;
            }
            let body_len = if size == 1 {
                let mut large = [0u8; 8];
                reader.read_exact(&mut large).ok()?;
                u64::from_be_bytes(large).checked_sub(16)?
            } else {
                size - 8
            };
            if kind == b"moov" {
                if body_len > MAX_MOOV_BYTES {
                    return None;
                }
                let mut body = vec![0u8; body_len as usize];
                reader.read_exact(&mut body).ok()?;
                return Some(body);
            }
            if kind == b"mdat" || kind == b"moof" {
                return None;
            }
            if body_len > MAX_MOOV_BYTES {
                return None;
            }
            reader.seek(SeekFrom::Current(body_len as i64)).ok()?;
        }
        None
    }

    /// Corte do `moov`: `elst` com priming vence; sem ele, `iTunSMPB`;
    /// sem comprimento, `mehd` (MP4 fragmentado).
    pub(super) fn trim_from_moov(moov: &[u8]) -> Option<Trim> {
        let trak = sound_track(moov)?;
        let timescale = mdhd_timescale(trak)?;
        let edit = edit_list(moov, trak, timescale);
        let mut trim = match edit {
            Some(trim) if trim.priming > 0 => Some(trim),
            _ => itunes_trim(moov, timescale).or(edit),
        }?;
        if trim.length.is_none() {
            trim.length = fragment_length(moov, trim.timescale, trim.priming);
        }
        Some(trim)
    }

    fn children(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
        let mut at = 0usize;
        std::iter::from_fn(move || {
            if at + 8 > data.len() {
                return None;
            }
            let mut size = u32::from_be_bytes(data[at..at + 4].try_into().ok()?) as usize;
            let kind: [u8; 4] = data[at + 4..at + 8].try_into().ok()?;
            let mut header = 8usize;
            if size == 1 {
                size = u64::from_be_bytes(data.get(at + 8..at + 16)?.try_into().ok()?) as usize;
                header = 16;
            } else if size == 0 {
                size = data.len().saturating_sub(at);
            }
            if size < header {
                return None;
            }
            let end = at.checked_add(size).filter(|end| *end <= data.len())?;
            let body = &data[at + header..end];
            at = end;
            Some((kind, body))
        })
    }

    fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
        children(data)
            .find(|(found, _)| found == kind)
            .map(|(_, body)| body)
    }

    fn sound_track(moov: &[u8]) -> Option<&[u8]> {
        children(moov)
            .filter(|(kind, _)| kind == b"trak")
            .map(|(_, trak)| trak)
            .find(|trak| {
                child(trak, b"mdia")
                    .and_then(|mdia| child(mdia, b"hdlr"))
                    .and_then(|hdlr| hdlr.get(8..12))
                    .is_none_or(|handler| handler == b"soun")
            })
    }

    fn mdhd_timescale(trak: &[u8]) -> Option<u32> {
        let mdhd = child(child(trak, b"mdia")?, b"mdhd")?;
        let at = if mdhd.first() == Some(&1) { 20 } else { 12 };
        Some(u32::from_be_bytes(mdhd.get(at..at + 4)?.try_into().ok()?))
    }

    fn mvhd_timescale(moov: &[u8]) -> Option<u32> {
        let mvhd = child(moov, b"mvhd")?;
        let at = if mvhd.first() == Some(&1) { 20 } else { 12 };
        Some(u32::from_be_bytes(mvhd.get(at..at + 4)?.try_into().ok()?))
    }

    fn edit_list(moov: &[u8], trak: &[u8], media: u32) -> Option<Trim> {
        let elst = child(child(trak, b"edts")?, b"elst")?;
        let long = elst.first() == Some(&1);
        let count = u32::from_be_bytes(elst.get(4..8)?.try_into().ok()?) as usize;
        let entry_size = if long { 20 } else { 12 };
        let (duration, media_time) = (0..count.min(64))
            .filter_map(|index| {
                let at = 8 + index * entry_size;
                let entry = elst.get(at..at + entry_size)?;
                if long {
                    Some((
                        u64::from_be_bytes(entry[..8].try_into().ok()?),
                        i64::from_be_bytes(entry[8..16].try_into().ok()?),
                    ))
                } else {
                    Some((
                        u64::from(u32::from_be_bytes(entry[..4].try_into().ok()?)),
                        i64::from(i32::from_be_bytes(entry[4..8].try_into().ok()?)),
                    ))
                }
            })
            .find(|(_, media_time): &(u64, i64)| *media_time >= 0)?;
        let movie = u64::from(mvhd_timescale(moov)?);
        let length = (duration > 0 && movie > 0)
            .then(|| (u128::from(duration) * u128::from(media) / u128::from(movie)) as u64);
        Some(Trim {
            timescale: media,
            priming: media_time as u64,
            length,
        })
    }

    fn itunes_trim(moov: &[u8], media: u32) -> Option<Trim> {
        let meta = child(child(moov, b"udta")?, b"meta")?;
        let meta = if meta.get(4..8) == Some(b"hdlr") {
            meta
        } else {
            meta.get(4..)?
        };
        let text = children(child(meta, b"ilst")?)
            .filter(|(kind, _)| kind == b"----")
            .find_map(|(_, entry)| {
                let name = child(entry, b"name")?;
                if name.get(4..) != Some(b"iTunSMPB") {
                    return None;
                }
                std::str::from_utf8(child(entry, b"data")?.get(8..)?).ok()
            })?;
        let mut fields = text
            .split_whitespace()
            .map(|field| u64::from_str_radix(field, 16).ok());
        let _start = fields.next()?;
        let priming = fields.next()??;
        let _padding = fields.next()??;
        let frames = fields.next()??;
        Some(Trim {
            timescale: media,
            priming,
            length: (frames > 0).then_some(frames),
        })
    }

    fn fragment_length(moov: &[u8], media: u32, priming: u64) -> Option<u64> {
        let mehd = child(child(moov, b"mvex")?, b"mehd")?;
        let duration = if mehd.first() == Some(&1) {
            u64::from_be_bytes(mehd.get(4..12)?.try_into().ok()?)
        } else {
            u64::from(u32::from_be_bytes(mehd.get(4..8)?.try_into().ok()?))
        };
        let movie = mvhd_timescale(moov)?;
        if duration == 0 || movie == 0 || media == 0 {
            return None;
        }
        Some(scale(duration, media, movie).saturating_sub(priming))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn mp4_box(kind: &[u8; 4], body: impl AsRef<[u8]>) -> Vec<u8> {
            let body = body.as_ref();
            let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            out.extend_from_slice(kind);
            out.extend_from_slice(body);
            out
        }

        /// Corpo de um `trak` de áudio: `extra` (um `edts`, por exemplo)
        /// seguido do `mdia` com o `mdhd` no timescale dado.
        fn trak_body(timescale: u32, extra: &[u8]) -> Vec<u8> {
            let mut mdhd = vec![0u8; 12];
            mdhd.extend_from_slice(&timescale.to_be_bytes());
            mdhd.extend_from_slice(&[0; 8]);
            let mut hdlr = vec![0u8; 8];
            hdlr.extend_from_slice(b"soun");
            hdlr.extend_from_slice(&[0; 13]);
            let mdia = [mp4_box(b"mdhd", &mdhd), mp4_box(b"hdlr", &hdlr)].concat();
            [extra, &mp4_box(b"mdia", &mdia)].concat()
        }

        fn moov(movie: u32, extra: &[u8], tail: &[u8]) -> Vec<u8> {
            let mut mvhd = vec![0u8; 12];
            mvhd.extend_from_slice(&movie.to_be_bytes());
            mvhd.extend_from_slice(&[0; 84]);
            [
                mp4_box(b"mvhd", &mvhd),
                mp4_box(b"trak", trak_body(44_100, extra)),
                tail.to_vec(),
            ]
            .concat()
        }

        fn elst(version: u8, entries: &[(u64, i64)]) -> Vec<u8> {
            let mut body = vec![version, 0, 0, 0];
            body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
            for &(duration, media_time) in entries {
                if version == 1 {
                    body.extend_from_slice(&duration.to_be_bytes());
                    body.extend_from_slice(&media_time.to_be_bytes());
                } else {
                    body.extend_from_slice(&(duration as u32).to_be_bytes());
                    body.extend_from_slice(&(media_time as i32).to_be_bytes());
                }
                body.extend_from_slice(&[0, 1, 0, 0]);
            }
            mp4_box(b"edts", mp4_box(b"elst", &body))
        }

        #[test]
        fn edit_list_provides_priming_and_length() {
            for version in [0, 1] {
                let moov = moov(1000, &elst(version, &[(1000, 2048)]), &[]);
                assert_eq!(
                    trim_from_moov(&moov),
                    Some(Trim {
                        timescale: 44_100,
                        priming: 2048,
                        length: Some(44_100),
                    })
                );
            }
        }

        #[test]
        fn empty_edit_is_ignored() {
            let moov = moov(44_100, &elst(0, &[(500, -1), (0, 1024)]), &[]);
            assert_eq!(
                trim_from_moov(&moov),
                Some(Trim {
                    timescale: 44_100,
                    priming: 1024,
                    length: None,
                })
            );
        }

        #[test]
        fn itunes_gapless_tag_is_read() {
            let text = b" 00000000 00000840 000001CA 00000000000AC44 00000000";
            let data = mp4_box(b"data", [&[0, 0, 0, 1, 0, 0, 0, 0][..], text].concat());
            let name = mp4_box(b"name", [&[0u8; 4][..], b"iTunSMPB"].concat());
            let mean = mp4_box(b"mean", b"\0\0\0\0com.apple.iTunes");
            let entry = mp4_box(b"----", [mean, name, data].concat());
            let meta = mp4_box(
                b"meta",
                [
                    &[0u8; 4][..],
                    &mp4_box(b"hdlr", [0u8; 25]),
                    &mp4_box(b"ilst", &entry),
                ]
                .concat(),
            );
            let moov = moov(1000, &[], &mp4_box(b"udta", &meta));
            assert_eq!(
                trim_from_moov(&moov),
                Some(Trim {
                    timescale: 44_100,
                    priming: 2112,
                    length: Some(44_100),
                })
            );
        }

        #[test]
        fn fragment_duration_fills_a_missing_edit_length() {
            let mut mehd = vec![0u8, 0, 0, 0];
            mehd.extend_from_slice(&44_100u32.to_be_bytes());
            let tail = mp4_box(b"mvex", mp4_box(b"mehd", &mehd));
            let moov = moov(44_100, &elst(0, &[(0, 2048)]), &tail);
            assert_eq!(
                trim_from_moov(&moov),
                Some(Trim {
                    timescale: 44_100,
                    priming: 2048,
                    length: Some(44_100 - 2048),
                })
            );
        }

        #[test]
        fn edit_length_wins_over_fragment_duration() {
            let mut mehd = vec![0u8, 0, 0, 0];
            mehd.extend_from_slice(&88_200u32.to_be_bytes());
            let tail = mp4_box(b"mvex", mp4_box(b"mehd", &mehd));
            let moov = moov(44_100, &elst(0, &[(44_100, 2048)]), &tail);
            assert_eq!(
                trim_from_moov(&moov),
                Some(Trim {
                    timescale: 44_100,
                    priming: 2048,
                    length: Some(44_100),
                })
            );
        }

        #[test]
        fn frames_scale_to_the_output_rate() {
            let trim = Trim {
                timescale: 22_050,
                priming: 3_042,
                length: Some(44_100),
            };
            assert_eq!(
                trim.frames(44_100),
                TrimFrames {
                    offset: 6_084,
                    length: Some(88_200),
                }
            );
        }
    }
}
