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

/// Tamanho máximo de um container MP4 carregado em memória para decodificar.
///
/// Faixas AAC do TIDAL ficam em poucos MB; o teto só existe para recusar
/// entradas absurdas em vez de consumir toda a RAM.
const MAX_MP4_BYTES: u64 = 256 * 1024 * 1024;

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
    /// O MP4 excede o teto de memória de [`MAX_MP4_BYTES`].
    #[error("arquivo MP4 grande demais para decodificar em memória")]
    Mp4TooLarge,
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
                let bytes = decoder.decode(&packet, self.output_bits, self.valid_bits)?;
                let Some(bytes) = bytes else {
                    continue;
                };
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
/// MP4 é carregado em memória na abertura, porque os packets pedem offsets
/// seekable. O `R` precisa ser `'static` porque a faixa (e o leitor dentro
/// dela) viaja com o `DecodedStream` para a thread que decodifica.
pub fn decode<R: Read + Send + 'static>(
    input: R,
    container: Container,
) -> Result<DecodedStream, DecodeError> {
    match container {
        Container::Flac => open_symphonia(Box::new(StreamSource::new(input)), "flac"),
        Container::Mp4 => {
            let mut bytes = Vec::new();
            input
                .take(MAX_MP4_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(DecodeError::Io)?;
            if bytes.len() as u64 > MAX_MP4_BYTES {
                return Err(DecodeError::Mp4TooLarge);
            }
            open_symphonia(Box::new(io::Cursor::new(bytes)), "mp4")
        }
        Container::Adts => open_adts(input),
    }
}

/// Abre FLAC/MP4 no symphonia.
fn open_symphonia(
    source: Box<dyn MediaSource>,
    extension: &str,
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
        },
        output_bits,
        valid_bits,
        pending: Vec::new(),
        pending_frames: 0,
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
