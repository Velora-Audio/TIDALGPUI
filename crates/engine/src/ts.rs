//! Demux mínimo de MPEG-TS para o vídeo HLS.
//!
//! O segmento lista PAT (onde está a PMT), PMT (os PIDs do H.264 e do AAC
//! em ADTS) e pacotes PES com PTS em 90 kHz. Nada aqui decodifica imagem:
//! o H.264 sai como amostras com tempo e o AAC sai como fluxo ADTS, que o
//! [`decode`](crate::decode::decode) do motor já toca.

/// Os relógios do TS marcam em 90 kHz.
pub const TS_CLOCK: u64 = 90_000;

/// O tipo de fluxo do H.264 na PMT.
const STREAM_H264: u8 = 0x1b;
/// O tipo de fluxo do AAC em ADTS na PMT.
const STREAM_ADTS: u8 = 0x0f;

/// Um pacote PES remontado: uma amostra de vídeo (H.264) ou um trecho de
/// som (um ou mais quadros ADTS).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pes {
    /// O instante de apresentação, em 90 kHz.
    pub pts: Option<u64>,
    pub data: Vec<u8>,
}

/// Um segmento fatiado nos seus dois fluxos, na ordem do fio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Demuxed {
    pub video: Vec<Pes>,
    pub audio: Vec<Pes>,
}

impl Demuxed {
    /// O primeiro quadro a mostrar (o menor PTS do vídeo).
    pub fn first_video_pts(&self) -> Option<u64> {
        self.video.iter().filter_map(|pes| pes.pts).min()
    }

    /// O primeiro som ouvido.
    pub fn first_audio_pts(&self) -> Option<u64> {
        self.audio.iter().find_map(|pes| pes.pts)
    }

    /// Os quadros por segundo, pelo intervalo mais comum entre PTS.
    pub fn frame_rate(&self) -> Option<f64> {
        let mut tempos: Vec<u64> = self.video.iter().filter_map(|pes| pes.pts).collect();
        tempos.sort_unstable();
        let mut vao: Vec<u64> = tempos
            .windows(2)
            .map(|par| par[1] - par[0])
            .filter(|vao| *vao > 0)
            .collect();
        if vao.is_empty() {
            return None;
        }
        vao.sort_unstable();
        Some(TS_CLOCK as f64 / vao[vao.len() / 2] as f64)
    }
}

/// Fatia o segmento nos PES de vídeo e de som. Pacotes fora de sincronia
/// são pulados até o próximo byte de sincronia.
pub fn demux(bytes: &[u8]) -> Demuxed {
    const PACOTE: usize = super::video::TS_PACKET;
    const SYNC: u8 = super::video::TS_SYNC;

    let mut saida = Demuxed::default();
    let mut pmt: Option<u16> = None;
    let mut video_pid: Option<u16> = None;
    let mut audio_pid: Option<u16> = None;
    let mut video: Option<Vec<u8>> = None;
    let mut audio: Option<Vec<u8>> = None;
    let mut at = 0;
    while at + PACOTE <= bytes.len() {
        if bytes[at] != SYNC {
            at += 1;
            continue;
        }
        let pacote = &bytes[at..at + PACOTE];
        at += PACOTE;
        let comeco = pacote[1] & 0x40 != 0;
        let pid = (u16::from(pacote[1] & 0x1f) << 8) | u16::from(pacote[2]);
        let controle = (pacote[3] >> 4) & 0x3;
        let mut desloc = 4;
        if controle & 0x2 != 0 {
            desloc += 1 + usize::from(pacote[4]);
        }
        if controle & 0x1 == 0 || desloc >= PACOTE {
            continue;
        }
        let carga = &pacote[desloc..];
        if pid == 0 {
            if comeco && let Some(pmt_pid) = pat_pid(carga) {
                pmt = Some(pmt_pid);
            }
        } else if Some(pid) == pmt {
            if comeco && let Some((video, som)) = pmt_pids(carga) {
                video_pid = video.or(video_pid);
                audio_pid = som.or(audio_pid);
            }
        } else if Some(pid) == video_pid {
            junta(&mut video, &mut saida.video, comeco, carga);
        } else if Some(pid) == audio_pid {
            junta(&mut audio, &mut saida.audio, comeco, carga);
        }
    }
    for (pendente, lista) in [(video, &mut saida.video), (audio, &mut saida.audio)] {
        if let Some(pes) = pendente.and_then(|bytes| parse_pes(&bytes)) {
            lista.push(pes);
        }
    }
    saida
}

/// Guarda o pedaço no PES em montagem; no recomeço, fecha o anterior.
fn junta(pendente: &mut Option<Vec<u8>>, lista: &mut Vec<Pes>, comeco: bool, carga: &[u8]) {
    if comeco {
        if let Some(pes) = pendente.take().and_then(|bytes| parse_pes(&bytes)) {
            lista.push(pes);
        }
        *pendente = Some(carga.to_vec());
    } else if let Some(bytes) = pendente {
        bytes.extend_from_slice(carga);
    }
}

/// O PID da PMT na PAT (o primeiro programa listado).
fn pat_pid(carga: &[u8]) -> Option<u16> {
    let secao = secao(carga)?;
    let entradas = secao.get(8..secao.len().checked_sub(4)?)?;
    entradas.as_chunks::<4>().0.iter().find_map(|entrada| {
        let programa = u16::from_be_bytes([entrada[0], entrada[1]]);
        (programa != 0).then(|| (u16::from(entrada[2] & 0x1f) << 8) | u16::from(entrada[3]))
    })
}

/// Os PIDs do H.264 e do ADTS na PMT.
fn pmt_pids(carga: &[u8]) -> Option<(Option<u16>, Option<u16>)> {
    let secao = secao(carga)?;
    let info = usize::from(u16::from_be_bytes([*secao.get(10)?, *secao.get(11)?]) & 0x0fff);
    let mut at = 12 + info;
    let fim = secao.len().checked_sub(4)?;
    let (mut video, mut som) = (None, None);
    while at + 5 <= fim {
        let tipo = secao[at];
        let pid = (u16::from(secao[at + 1] & 0x1f) << 8) | u16::from(secao[at + 2]);
        let extra = usize::from(u16::from_be_bytes([secao[at + 3], secao[at + 4]]) & 0x0fff);
        match tipo {
            STREAM_H264 if video.is_none() => video = Some(pid),
            STREAM_ADTS if som.is_none() => som = Some(pid),
            _ => {}
        }
        at += 5 + extra;
    }
    Some((video, som))
}

/// A seção PSI depois do campo de ponteiro, cortada no seu tamanho.
fn secao(carga: &[u8]) -> Option<&[u8]> {
    let ponteiro = usize::from(*carga.first()?);
    let secao = carga.get(1 + ponteiro..)?;
    let tamanho = usize::from(u16::from_be_bytes([*secao.get(1)?, *secao.get(2)?]) & 0x0fff);
    secao.get(..3 + tamanho)
}

/// Um PES remontado, com o PTS se o cabeçalho trouxer um.
fn parse_pes(bytes: &[u8]) -> Option<Pes> {
    if bytes.len() < 9 || bytes[..3] != [0, 0, 1] {
        return None;
    }
    let pts = (bytes[7] & 0x80 != 0)
        .then(|| bytes.get(9..14).map(pts_de))
        .flatten();
    let cabecalho = usize::from(bytes[8]);
    let data = bytes.get(9 + cabecalho..)?.to_vec();
    Some(Pes { pts, data })
}

/// Os 5 bytes do PTS em um instante de 90 kHz.
fn pts_de(bytes: &[u8]) -> u64 {
    (u64::from(bytes[0] & 0x0e) << 29)
        | (u64::from(bytes[1]) << 22)
        | (u64::from(bytes[2] & 0xfe) << 14)
        | (u64::from(bytes[3]) << 7)
        | (u64::from(bytes[4]) >> 1)
}

/// Um quadro ADTS: o ajuste e o AAC cru.
#[derive(Clone, Debug, PartialEq)]
pub struct AdtsFrame<'a> {
    /// O tipo de áudio (2 para AAC LC).
    pub object_type: u8,
    pub rate_index: u8,
    pub channels: u8,
    pub payload: &'a [u8],
}

/// A tabela de taxas do ADTS.
pub const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

impl AdtsFrame<'_> {
    /// A taxa de amostragem do quadro.
    pub fn sample_rate(&self) -> Option<u32> {
        RATES.get(usize::from(self.rate_index)).copied()
    }

    /// Os dois bytes de `AudioSpecificConfig` para armar o decodificador.
    pub fn audio_specific_config(&self) -> [u8; 2] {
        [
            (self.object_type << 3) | (self.rate_index >> 1),
            ((self.rate_index & 1) << 7) | (self.channels << 3),
        ]
    }
}

/// Os quadros ADTS na carga de um PES de som.
pub fn adts_frames(mut data: &[u8]) -> Vec<AdtsFrame<'_>> {
    let mut quadros = Vec::new();
    while data.len() >= 7 {
        if data[0] != 0xff || data[1] & 0xf0 != 0xf0 {
            data = &data[1..];
            continue;
        }
        let sem_crc = data[1] & 0x01 != 0;
        let object_type = ((data[2] >> 6) & 0x3) + 1;
        let rate_index = (data[2] >> 2) & 0xf;
        let channels = ((data[2] & 0x1) << 2) | (data[3] >> 6);
        let tamanho = (usize::from(data[3] & 0x3) << 11)
            | (usize::from(data[4]) << 3)
            | (usize::from(data[5]) >> 5);
        let cabecalho = if sem_crc { 7 } else { 9 };
        if tamanho < cabecalho || tamanho > data.len() {
            break;
        }
        quadros.push(AdtsFrame {
            object_type,
            rate_index,
            channels,
            payload: &data[cabecalho..tamanho],
        });
        data = &data[tamanho..];
    }
    quadros
}

/// Construtores de TS de mentira, para os testes daqui e do vídeo.
#[cfg(test)]
pub(crate) mod fixture {
    use super::super::video::{TS_PACKET, TS_SYNC};

    pub const PMT_PID: u16 = 0x1000;
    pub const VIDEO_PID: u16 = 0x100;
    pub const AUDIO_PID: u16 = 0x101;

    /// O CRC da seção (o MPEG soma o resto da divisão por este polinômio).
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in data {
            crc ^= u32::from(byte) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04c1_1db7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    /// Uma seção PSI num pacote só (PAT ou PMT cabem num pacote).
    fn psi(pid: u16, tabela: &[u8]) -> Vec<u8> {
        let mut secao = tabela.to_vec();
        secao.extend_from_slice(&crc32(&secao).to_be_bytes());
        let mut pacote = vec![TS_SYNC, 0x40 | (pid >> 8) as u8, pid as u8, 0x10, 0];
        pacote.extend_from_slice(&secao);
        pacote.resize(TS_PACKET, 0xff);
        pacote
    }

    /// A PAT com um programa só, apontando para a PMT.
    pub fn pat() -> Vec<u8> {
        let mut tabela = vec![0x00, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1];
        tabela.extend_from_slice(&[0xe0 | (PMT_PID >> 8) as u8, PMT_PID as u8]);
        psi(0, &tabela)
    }

    /// A PMT com o H.264 no vídeo e o ADTS no som.
    pub fn pmt() -> Vec<u8> {
        let mut tabela = vec![
            0x02,
            0xb0,
            23,
            0,
            1,
            0xc1,
            0,
            0,
            0xe0 | (VIDEO_PID >> 8) as u8,
            VIDEO_PID as u8,
            0xf0,
            0,
        ];
        for (tipo, pid) in [(0x1b, VIDEO_PID), (0x0f, AUDIO_PID)] {
            tabela.extend_from_slice(&[tipo, 0xe0 | (pid >> 8) as u8, pid as u8, 0xf0, 0]);
        }
        psi(PMT_PID, &tabela)
    }

    /// Os 5 bytes do PTS.
    fn pts_bytes(pts: u64) -> [u8; 5] {
        [
            0x21 | (((pts >> 30) & 0x7) << 1) as u8,
            (pts >> 22) as u8,
            0x01 | ((pts >> 14) & 0xfe) as u8,
            (pts >> 7) as u8,
            0x01 | ((pts << 1) & 0xfe) as u8,
        ]
    }

    /// Um PES fatiado em pacotes de 188 bytes; o que falta no pacote vai
    /// de enchimento na adaptação (que o demux pula), como no fio.
    pub fn pes(pid: u16, stream_id: u8, pts: u64, data: &[u8]) -> Vec<u8> {
        let mut pes = vec![0, 0, 1, stream_id, 0, 0, 0x80, 0x80, 5];
        pes.extend_from_slice(&pts_bytes(pts));
        pes.extend_from_slice(data);
        let mut saida = Vec::new();
        let mut resto = &pes[..];
        let mut primeiro = true;
        while !resto.is_empty() {
            let cabe = if primeiro { 0x40 } else { 0 } | (pid >> 8) as u8;
            let toma = resto.len().min(TS_PACKET - 4);
            let (pedaco, depois) = resto.split_at(toma);
            resto = depois;
            let mut pacote = vec![TS_SYNC, cabe, pid as u8, 0x10];
            if pedaco.len() == TS_PACKET - 4 {
                pacote.extend_from_slice(pedaco);
            } else {
                let enche = TS_PACKET - 4 - 1 - pedaco.len();
                pacote[3] |= 0x20;
                pacote.push(enche as u8);
                pacote.extend(std::iter::repeat_n(0xff, enche));
                pacote.extend_from_slice(pedaco);
            }
            debug_assert_eq!(pacote.len(), TS_PACKET);
            saida.extend(pacote);
            primeiro = false;
        }
        saida
    }

    /// Um quadro ADTS (AAC LC, 44,1 kHz, estéreo) em volta da carga.
    pub fn adts(payload: &[u8]) -> Vec<u8> {
        let tamanho = payload.len() + 7;
        let mut quadro = vec![
            0xff,
            0xf1,
            (1 << 6) | (4 << 2),
            (2 << 6) | ((tamanho >> 11) & 0x3) as u8,
            (tamanho >> 3) as u8,
            ((tamanho & 0x7) << 5) as u8 | 0x1f,
            0xfc,
        ];
        quadro.extend_from_slice(payload);
        quadro
    }

    /// Um quadro AAC LC de silêncio: dois canais sem bandas, e o fim.
    pub fn silent_aac() -> Vec<u8> {
        let canal = "01100100".to_string() + "00000000000" + "000";
        let bits = "00100000".to_string() + &canal + &canal + "111";
        let mut bytes = Vec::new();
        for pedaco in bits.as_bytes().chunks(8) {
            let mut byte = 0u8;
            for (em, bit) in pedaco.iter().enumerate() {
                byte |= (bit - b'0') << (7 - em);
            }
            bytes.push(byte);
        }
        bytes
    }

    /// Um segmento com `frames` quadros a 25 fps e um PES de som por
    /// quadro (a carga é enchimento: vale para o demux, não para ouvir).
    pub fn segment(start_pts: u64, frames: u64) -> Vec<u8> {
        let mut saida = pat();
        saida.extend(pmt());
        for quadro in 0..frames {
            let pts = start_pts + quadro * 3600;
            let unidade = [0, 0, 0, 1, 0x65, quadro as u8, 0xaa, 0xbb];
            saida.extend(pes(VIDEO_PID, 0xe0, pts, &unidade));
            saida.extend(pes(AUDIO_PID, 0xc0, pts, &adts(&[quadro as u8; 300])));
        }
        saida
    }

    /// Como [`segment`](self::segment), mas com som de verdade: silêncio
    /// AAC que o decodificador do motor toca.
    pub fn playable_segment(start_pts: u64, frames: u64) -> Vec<u8> {
        let mut saida = pat();
        saida.extend(pmt());
        for quadro in 0..frames {
            let pts = start_pts + quadro * 3600;
            let unidade = [0, 0, 0, 1, 0x65, quadro as u8, 0xaa, 0xbb];
            saida.extend(pes(VIDEO_PID, 0xe0, pts, &unidade));
            saida.extend(pes(AUDIO_PID, 0xc0, pts, &adts(&silent_aac())));
        }
        saida
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmento_separa_video_e_som_com_seus_tempos() {
        let bytes = fixture::segment(900_000, 6);
        let demuxed = demux(&bytes);
        assert_eq!(demuxed.video.len(), 6);
        assert_eq!(demuxed.audio.len(), 6);
        assert_eq!(demuxed.video[0].pts, Some(900_000));
        assert_eq!(demuxed.video[5].pts, Some(900_000 + 5 * 3600));
        assert_eq!(demuxed.video[2].data, [0, 0, 0, 1, 0x65, 2, 0xaa, 0xbb]);
        assert_eq!(demuxed.first_video_pts(), Some(900_000));
        assert_eq!(demuxed.first_audio_pts(), Some(900_000));
        assert_eq!(demuxed.frame_rate(), Some(25.0));
        // Um PES maior que um pacote volta inteiro (321 bytes em 2).
        let quadros = adts_frames(&demuxed.audio[3].data);
        assert_eq!(quadros.len(), 1);
        assert_eq!(quadros[0].payload, &[3u8; 300][..]);
        assert_eq!(quadros[0].object_type, 2);
        assert_eq!(quadros[0].sample_rate(), Some(44_100));
        assert_eq!(quadros[0].channels, 2);
    }

    #[test]
    fn lixo_antes_da_sincronia_nao_quebra_o_demux() {
        let mut bytes = vec![0x00u8; 500];
        bytes.extend_from_slice(&fixture::segment(0, 2));
        let demuxed = demux(&bytes);
        assert_eq!(demuxed.video.len(), 2);
        assert_eq!(demuxed.audio.len(), 2);
    }

    #[test]
    fn sem_pat_o_demux_nao_acha_os_fluxos() {
        // Só pacotes de sincronia com PID desconhecido: nada sai.
        let pacote = vec![super::super::video::TS_SYNC; 188];
        let demuxed = demux(&pacote);
        assert!(demuxed.video.is_empty());
        assert!(demuxed.audio.is_empty());
    }
}
