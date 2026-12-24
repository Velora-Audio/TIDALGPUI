//! Configurações do app em `config/settings.json`.
//!
//! O arquivo pode faltar ou estar inválido: nos dois casos o app usa os
//! padrões e segue. O aviso de arquivo inválido nunca inclui o conteúdo
//! dele — `settings.json` tem o secret do cliente TIDAL.
//!
//! `Debug` manual: o secret aparece só como `"<set>"`/`"<unset>"`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::PathBuf;

use audio_out::OutputOptions;
use desktop_platform::fs::write_private;
use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::{SecretError, SecretStore};
use serde::{Deserialize, Serialize};
use tidalgpui_engine::EqSettings;
use tidalgpui_engine::cache::AudioCache;
use tidalgpui_engine::video::VideoQuality;
use tidalgpui_model::AudioQuality;
use tidalgpui_tidal::config::ClientIds;
use tidalgpui_tidal::http::{HttpConfig, ProxyConfig};

use crate::i18n::{self, Locale};
use crate::library::LibraryPrefs;

/// Estratégia de proxy do cliente HTTP, como o usuário a vê.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// Sem proxy, nem o do sistema.
    Off,
    /// O proxy do ambiente (padrão).
    #[default]
    System,
    /// Proxy HTTP manual.
    Http,
    /// Proxy SOCKS5 manual (resolução de nome dentro do proxy).
    Socks,
}

/// O fundo do now playing: a capa desfocada girando (o padrão do TIDAL) ou
/// uma cor chapada tirada dela. `#[serde(default)]` = `Blur` para arquivos
/// antigos, sem o campo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlayerBackground {
    /// A capa 256 px desfocada, girando enquanto toca.
    #[default]
    Blur,
    /// A cor média da capa, clareada mantendo o matiz.
    Color,
}

/// A aparência escolhida na tela de ajustes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// O escuro do TIDAL (padrão).
    #[default]
    Dark,
    /// A paleta clara.
    Light,
}

/// Configurações do usuário, persistidas em `config/settings.json`.
///
/// Campos novos ganham valor padrão; campos desconhecidos são ignorados,
/// para uma versão mais nova do app nunca invalidar o arquivo inteiro.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Versão do formato do arquivo.
    pub version: u32,
    /// Client id do fluxo device code (os embutidos quando vazio).
    pub tidal_client_id: Option<String>,
    /// Secret do fluxo device code, SÓ em memória: ele mora no cofre do
    /// sistema ([`CLIENT_SECRET_VAULT_KEY`]) e nunca é escrito no
    /// `settings.json`. Arquivos antigos ainda o leem (migração: vale até
    /// o próximo `save`, que o omite). Nunca em log nem `Debug`.
    #[serde(default, skip_serializing)]
    pub tidal_client_secret: Option<String>,
    /// Client id do fluxo PKCE (os embutidos quando vazio).
    pub tidal_pkce_client_id: Option<String>,
    /// Qualidade pedida ao TIDAL (minúscula no arquivo).
    #[serde(with = "quality_json")]
    pub tidal_quality: AudioQuality,
    /// Política de proxy.
    pub proxy_mode: ProxyMode,
    /// Endereço do proxy manual.
    pub proxy_host: Option<String>,
    /// Porta do proxy manual.
    pub proxy_port: Option<u16>,
    /// Usuário do proxy manual.
    pub proxy_username: Option<String>,
    /// A sidebar começa recolhida (o Ctrl+B da shell alterna e persiste
    /// aqui). Arquivos antigos, sem o campo, carregam com `false`.
    pub sidebar_collapsed: bool,
    /// O "Hide Uploads tab" do TIDAL: escondida, a linha Upload sai da
    /// sidebar e a aba Uploads some da Início. Padrão DESLIGADO;
    /// arquivos antigos, sem o campo, carregam com `false`.
    #[serde(default)]
    pub hide_uploads_tab: bool,
    /// Reportar o que tocou ao TIDAL (play report para o `ec.tidal.com`).
    /// Padrão LIGADO; arquivos antigos, sem o campo, carregam com `true`.
    #[serde(default = "default_true")]
    pub report_plays: bool,
    /// Scrobble para o last.fm: registrar o que tocou na conta do
    /// usuário. Padrão DESLIGADO; arquivos antigos, sem o campo,
    /// carregam com `false`. O segredo da API e a sessão moram só no
    /// cofre do sistema, nunca neste arquivo.
    #[serde(default)]
    pub lastfm_enabled: bool,
    /// A chave pública da API do last.fm (colada pelo usuário nos
    /// Ajustes); vazia, não há scrobble. O segredo fica no cofre.
    #[serde(default)]
    pub lastfm_key: String,
    /// (regra 14) Tocar conteúdo explícito. Padrão LIGADO, como o TIDAL
    /// começa; desligado, as faixas E ficam cinzas nas listas e fora do
    /// play/add-to-queue/shuffle.
    #[serde(default = "default_true")]
    pub allow_explicit: bool,
    /// (regra 14) Tocar conteúdo rotulado como feito com IA. Padrão
    /// LIGADO; desligado, vale o mesmo que o filtro de explícito.
    #[serde(default = "default_true")]
    pub allow_ai: bool,
    /// Crossfade entre faixas, em segundos. Padrão DESLIGADO (`0`); o
    /// motor segura em [`MAX_CROSSFADE_SECS`], e o modo bit-perfect
    /// (volume `1.0`) o desliga de qualquer jeito. Passo de 0,5 s nos
    /// Ajustes.
    #[serde(default)]
    pub crossfade_secs: f32,
    /// Streaming adaptável: ligado, o motor sugere degraus de qualidade
    /// pela saúde da rede (até o teto da qualidade pedida); desligado, a
    /// qualidade pedida vale para toda faixa. Padrão LIGADO.
    #[serde(default = "default_true")]
    pub adaptive_streaming: bool,
    /// Normalizar volume: ligado, o limitador do motor segura o teto de
    /// pico em toda faixa. Sem metadados de loudness no pipeline, faixa
    /// baixa segue como está. Padrão DESLIGADO.
    #[serde(default)]
    pub normalize_volume: bool,
    /// Autoplay: ligado, a fila exausta pede uma rádio da última faixa e
    /// continua sozinha; desligado, a fila para no fim. Padrão LIGADO.
    #[serde(default = "default_true")]
    pub autoplay: bool,
    /// Gapless: ligado, a próxima faixa é pré-carregada e o álbum emenda
    /// sem pausas; desligado, ela só resolve quando a atual termina.
    /// Padrão LIGADO.
    #[serde(default = "default_true")]
    pub gapless: bool,
    /// A qualidade de vídeo dos Ajustes (o teto do que o vídeo escolhe);
    /// `Auto` = a melhor que cabe. Gravada em minúscula.
    #[serde(default)]
    pub video_quality: VideoQuality,
    /// O fundo do now playing (`Blur`, o padrão do TIDAL, ou `Color`).
    #[serde(default)]
    pub player_background: PlayerBackground,
    /// Iniciar com o sistema (autostart XDG). Padrão DESLIGADO; arquivos
    /// antigos, sem o campo, carregam com `false`. Aplicado a cada início:
    /// ligada, a entrada é atualizada (segue o executável); desligada, uma
    /// entrada órfã é removida. O interruptor mora nos Ajustes.
    #[serde(default)]
    pub autostart: bool,
    /// O dispositivo de saída escolhido no seletor (id de `devices()`, ex.:
    /// `hw:0,0`); `None` = o padrão compartilhado do sistema.
    #[serde(default)]
    pub audio_device: Option<String>,
    /// Buffer da saída em ms (padrão 100, `AUDIO_BUFFER_MS_RANGE`; valor
    /// fora da faixa é ajustado ao carregar). Vale ao montar o player, para
    /// a saída compartilhada e a exclusiva.
    #[serde(default = "default_buffer_ms")]
    pub audio_buffer_ms: u32,
    /// Bit-perfect pedido: com um `hw:` escolhido, toca exclusivo (reserva
    /// de dispositivo). Padrão DESLIGADO; o seletor o liga ao escolher um
    /// dispositivo exclusivo e o desliga ao voltar ao compartilhado.
    #[serde(default)]
    pub bit_perfect: bool,
    /// Soltar a placa exclusiva ao pausar. Padrão LIGADO; desligado, a saída
    /// exclusiva drena e segura a placa e a reserva até o stop. Vale ao
    /// montar o player.
    #[serde(default = "default_true")]
    pub release_on_pause: bool,
    /// O volume guardado ao mutar (`None` = não mutado): fechar com o mudo
    /// ligado volta mutado em vez de cair no padrão de 50%.
    #[serde(default)]
    pub volume_before_mute: Option<f32>,
    /// O modo compacto (mini-player) está ligado: a janela abre nele. Arquivos
    /// antigos, sem o campo, carregam com `false`.
    #[serde(default)]
    pub compact: bool,
    /// O tamanho lógico da janela compacta na última saída; `None` = o padrão.
    #[serde(default)]
    pub compact_size: Option<[f32; 2]>,
    /// A arrumação da biblioteca de cada conta (chave: o id do usuário).
    #[serde(default)]
    pub library: BTreeMap<String, LibraryPrefs>,
    /// O equalizador de cada conta (chave: o id do usuário): bandas,
    /// preamp e liga/desliga. Sem nada gravado, flat desligado.
    #[serde(default)]
    pub equalizer: BTreeMap<String, EqSettings>,
    /// A qualidade dos downloads (minúscula no arquivo); `None` = a mesma
    /// do streaming.
    #[serde(default, with = "optional_quality_json")]
    pub download_quality: Option<AudioQuality>,
    /// Quantas faixas baixam ao mesmo tempo (padrão 2; vale de 1 a 6, ver
    /// [`Settings::downloads_at_once`]).
    #[serde(default = "default_download_concurrency")]
    pub download_concurrency: u32,
    /// Baixar em conexão limitada: ligado, o fundo espera — a sincronização
    /// das coleções não pede faixa nova e a fila só parte o pedido manual;
    /// desligado, tudo segue. Padrão DESLIGADO. Arquivos antigos, sem o
    /// campo, carregam com `false`.
    #[serde(default)]
    pub download_metered: bool,
    /// Modo offline manual: ligado, a sessão não faz nenhuma requisição ao
    /// TIDAL e resolve do que está guardado. Arquivos antigos, sem
    /// o campo, carregam com `false`.
    #[serde(default)]
    pub offline_mode: bool,
    /// O tema do app. Arquivos antigos, sem o campo, carregam o escuro.
    #[serde(default)]
    pub theme: ThemeChoice,
    /// A etiqueta do idioma escolhido (`pt-BR`, `en`); `None` = o do
    /// sistema. Etiqueta desconhecida também segue o sistema.
    #[serde(default)]
    pub language: Option<String>,
    /// A última versão cujas novidades (What's New) esta máquina viu; o
    /// diálogo abre uma vez quando a versão que roda é outra. `None` =
    /// instalação nova: grava a versão sem abrir.
    #[serde(default)]
    pub whats_new_seen: Option<String>,
    /// O endereço da checagem manual de update (o `releases/latest` de um
    /// repositório no formato da API do GitHub); `None` = o padrão
    /// `RELEASES_URL` da checagem.
    #[serde(default)]
    pub update_url: Option<String>,
    /// O zoom da interface (1.0 = 100%): multiplica o `rem` das janelas.
    /// Arquivos antigos, sem o campo, carregam com `1.0`.
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    /// A barra de título própria (a do TidalGPUI) em vez da do sistema.
    /// Padrão LIGADO; arquivos antigos, sem o campo, carregam com `true`.
    /// Vale na abertura da janela.
    #[serde(default = "default_true")]
    pub custom_titlebar: bool,
    /// As capas giram no fundo do now playing. Padrão LIGADO; arquivos
    /// antigos, sem o campo, carregam com `true`.
    #[serde(default = "default_true")]
    pub animated_covers: bool,
    /// Os metadados (o artista sob o título) na barra do player. Padrão
    /// LIGADO; arquivos antigos, sem o campo, carregam com `true`.
    #[serde(default = "default_true")]
    pub show_metadata: bool,
    /// A Coleção aparece na sidebar. Padrão LIGADO; arquivos antigos, sem
    /// o campo, carregam com `true`.
    #[serde(default = "default_true")]
    pub show_collection: bool,
    /// Fechar esconde a janela em vez de sair, e a música continua.
    /// Padrão LIGADO; arquivos antigos, sem o campo, carregam com `true`.
    #[serde(default = "default_true")]
    pub close_keeps_playing: bool,
    /// Abrir com a janela minimizada. Padrão DESLIGADO; arquivos antigos,
    /// sem o campo, carregam com `false`.
    #[serde(default)]
    pub start_minimized: bool,
    /// Guardar o áudio tocado em disco: ligado, a 2.ª reprodução
    /// não paga rede. Padrão LIGADO; arquivos antigos, sem o campo,
    /// carregam com `true`.
    #[serde(default = "default_true")]
    pub audio_cache_enabled: bool,
    /// O teto do cache de áudio em bytes (um de [`AUDIO_CACHE_SIZES`]
    /// pelos Ajustes). Padrão 4 GiB; arquivos antigos, sem o campo,
    /// carregam com ele.
    #[serde(default = "default_audio_cache_max_bytes")]
    pub audio_cache_max_bytes: u64,
    /// O teto do cache de capas em bytes (um de
    /// [`crate::image_cache::COVER_CACHE_SIZES`] pelos Ajustes). Padrão
    /// 1 GiB; arquivos antigos, sem o campo, carregam com ele.
    #[serde(default = "default_cover_cache_max_bytes")]
    pub cover_cache_max_bytes: u64,
    /// Preferir a GPU dedicada (discreta): ligada, o app a pede antes de
    /// abrir a janela (no Linux, `DRI_PRIME=1`, salvo o do usuário) e a
    /// ordem do wgpu já a tenta antes da integrada. Vale no próximo
    /// início. Padrão LIGADO; arquivos antigos, sem o campo, carregam
    /// com `true`.
    #[serde(default = "default_true")]
    pub prefer_discrete_gpu: bool,
}

/// A faixa válida do buffer da saída, em ms.
pub const AUDIO_BUFFER_MS_RANGE: std::ops::RangeInclusive<u32> = 20..=500;

/// A faixa válida de downloads simultâneos.
pub const DOWNLOAD_CONCURRENCY_RANGE: std::ops::RangeInclusive<u32> = 1..=6;

/// O dir do áudio guardado, dentro do cache do app.
pub const AUDIO_CACHE_DIR: &str = "audio";

/// O teto padrão do cache de áudio: 4 GiB.
pub const AUDIO_CACHE_DEFAULT_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Os tetos que os Ajustes oferecem para o cache de áudio: 4 GiB,
/// 1 GiB e 512 MiB.
pub const AUDIO_CACHE_SIZES: [u64; 3] = [
    4 * 1024 * 1024 * 1024,
    1024 * 1024 * 1024,
    512 * 1024 * 1024,
];

/// A faixa válida do zoom da interface (75% a 150%).
pub const UI_SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.75..=1.5;

/// O passo do zoom nos Ajustes: dez pontos por clique.
pub const UI_SCALE_STEP: f32 = 0.1;

/// A chave do segredo do cliente TIDAL no cofre do sistema.
pub const CLIENT_SECRET_VAULT_KEY: &str = "tidal-client-secret";

/// O zoom padrão da interface (100%).
fn default_ui_scale() -> f32 {
    1.0
}

fn default_download_concurrency() -> u32 {
    2
}

/// O buffer padrão da saída, em ms.
fn default_buffer_ms() -> u32 {
    100
}

/// Teto do crossfade em segundos (`MAX_CROSSFADE_MS`/1000 do motor): o
/// valor gravado acima dele é segurado no motor (os Ajustes usam este
/// teto no passo do controle).
pub const MAX_CROSSFADE_SECS: f32 = tidalgpui_engine::MAX_CROSSFADE_MS as f32 / 1000.0;

/// O passo do crossfade nos Ajustes: meio segundo.
pub const CROSSFADE_STEP_SECS: f32 = 0.5;

/// Padrão de `true` para os campos `bool` que nascem ligados.
fn default_true() -> bool {
    true
}

/// O teto padrão do cache de áudio: 4 GiB.
fn default_audio_cache_max_bytes() -> u64 {
    AUDIO_CACHE_DEFAULT_BYTES
}

/// O teto padrão do cache de capas: 1 GiB.
fn default_cover_cache_max_bytes() -> u64 {
    crate::image_cache::COVER_CACHE_DEFAULT_BYTES
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            tidal_client_id: None,
            tidal_client_secret: None,
            tidal_pkce_client_id: None,
            tidal_quality: AudioQuality::Lossless,
            proxy_mode: ProxyMode::System,
            proxy_host: None,
            proxy_port: None,
            proxy_username: None,
            sidebar_collapsed: false,
            hide_uploads_tab: false,
            report_plays: true,
            lastfm_enabled: false,
            lastfm_key: String::new(),
            allow_explicit: true,
            allow_ai: true,
            crossfade_secs: 0.0,
            adaptive_streaming: true,
            normalize_volume: false,
            autoplay: true,
            gapless: true,
            video_quality: VideoQuality::default(),
            player_background: PlayerBackground::Blur,
            autostart: false,
            audio_device: None,
            audio_buffer_ms: default_buffer_ms(),
            bit_perfect: false,
            release_on_pause: true,
            volume_before_mute: None,
            compact: false,
            compact_size: None,
            library: BTreeMap::new(),
            equalizer: BTreeMap::new(),
            download_quality: None,
            download_concurrency: default_download_concurrency(),
            download_metered: false,
            offline_mode: false,
            theme: ThemeChoice::Dark,
            language: None,
            whats_new_seen: None,
            update_url: None,
            ui_scale: default_ui_scale(),
            custom_titlebar: true,
            animated_covers: true,
            show_metadata: true,
            show_collection: true,
            close_keeps_playing: true,
            start_minimized: false,
            audio_cache_enabled: true,
            audio_cache_max_bytes: AUDIO_CACHE_DEFAULT_BYTES,
            cover_cache_max_bytes: crate::image_cache::COVER_CACHE_DEFAULT_BYTES,
            prefer_discrete_gpu: true,
        }
    }
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        /// Como uma credencial aparece: só se está configurada.
        fn shown(value: &Option<String>) -> &'static str {
            if value
                .as_deref()
                .map(str::trim)
                .is_some_and(|text| !text.is_empty())
            {
                "<set>"
            } else {
                "<unset>"
            }
        }
        f.debug_struct("Settings")
            .field("version", &self.version)
            .field("tidal_client_id", &shown(&self.tidal_client_id))
            .field("tidal_client_secret", &shown(&self.tidal_client_secret))
            .field("tidal_pkce_client_id", &shown(&self.tidal_pkce_client_id))
            .field("tidal_quality", &self.tidal_quality)
            .field("proxy_mode", &self.proxy_mode)
            .field("proxy_host", &self.proxy_host)
            .field("proxy_port", &self.proxy_port)
            .field("proxy_username", &self.proxy_username)
            .field("sidebar_collapsed", &self.sidebar_collapsed)
            .field("hide_uploads_tab", &self.hide_uploads_tab)
            .field("report_plays", &self.report_plays)
            .field("lastfm_enabled", &self.lastfm_enabled)
            .field("lastfm_key", &shown(&Some(self.lastfm_key.clone())))
            .field("allow_explicit", &self.allow_explicit)
            .field("allow_ai", &self.allow_ai)
            .field("crossfade_secs", &self.crossfade_secs)
            .field("adaptive_streaming", &self.adaptive_streaming)
            .field("normalize_volume", &self.normalize_volume)
            .field("autoplay", &self.autoplay)
            .field("gapless", &self.gapless)
            .field("video_quality", &self.video_quality)
            .field("player_background", &self.player_background)
            .field("autostart", &self.autostart)
            .field("audio_device", &self.audio_device)
            .field("audio_buffer_ms", &self.audio_buffer_ms)
            .field("bit_perfect", &self.bit_perfect)
            .field("release_on_pause", &self.release_on_pause)
            .field("volume_before_mute", &self.volume_before_mute)
            .field("compact", &self.compact)
            .field("compact_size", &self.compact_size)
            .field("library_accounts", &self.library.len())
            .field("equalizer_accounts", &self.equalizer.len())
            .field("download_quality", &self.download_quality)
            .field("download_concurrency", &self.download_concurrency)
            .field("download_metered", &self.download_metered)
            .field("offline_mode", &self.offline_mode)
            .field("theme", &self.theme)
            .field("language", &self.language)
            .field("ui_scale", &self.ui_scale)
            .field("custom_titlebar", &self.custom_titlebar)
            .field("animated_covers", &self.animated_covers)
            .field("show_metadata", &self.show_metadata)
            .field("show_collection", &self.show_collection)
            .field("close_keeps_playing", &self.close_keeps_playing)
            .field("start_minimized", &self.start_minimized)
            .field("audio_cache_enabled", &self.audio_cache_enabled)
            .field("audio_cache_max_bytes", &self.audio_cache_max_bytes)
            .field("cover_cache_max_bytes", &self.cover_cache_max_bytes)
            .field("prefer_discrete_gpu", &self.prefer_discrete_gpu)
            .finish()
    }
}

impl Settings {
    /// `config/settings.json` dentro dos diretórios do app.
    fn path(dirs: &AppDirs) -> PathBuf {
        dirs.config.join("settings.json")
    }

    /// O que a saída de áudio recebe destas configurações, com o buffer na
    /// faixa válida.
    pub fn output_options(&self) -> OutputOptions {
        OutputOptions {
            buffer_ms: self
                .audio_buffer_ms
                .clamp(*AUDIO_BUFFER_MS_RANGE.start(), *AUDIO_BUFFER_MS_RANGE.end()),
            release_on_pause: self.release_on_pause,
        }
    }

    /// Lê as configurações; arquivo ausente ou inválido devolve os padrões.
    ///
    /// O arquivo inválido é mantido: o aviso no log nunca traz o conteúdo
    /// dele (tem segredos) e o app não sobrescreve o que o usuário tem.
    pub fn load(dirs: &AppDirs) -> Settings {
        let path = Self::path(dirs);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Settings::default(),
            Err(error) => {
                log::warn!("não foi possível ler {}: {error}", path.display());
                return Settings::default();
            }
        };
        match serde_json::from_slice::<Settings>(&bytes) {
            Ok(mut settings) => {
                settings.audio_buffer_ms = settings
                    .audio_buffer_ms
                    .clamp(*AUDIO_BUFFER_MS_RANGE.start(), *AUDIO_BUFFER_MS_RANGE.end());
                settings
            }
            Err(error) => {
                // A classe do erro basta: o conteúdo do arquivo tem segredos
                // e a mensagem do serde pode ecoar um valor do arquivo.
                let kind = if error.is_syntax() {
                    "sintaxe"
                } else if error.is_data() {
                    "dados"
                } else {
                    "leitura"
                };
                log::warn!(
                    "{} inválido (erro de {kind}); usando as configurações padrão",
                    path.display()
                );
                Settings::default()
            }
        }
    }

    /// Grava as configurações com indentação, atomicamente e só para o
    /// dono (0600 no Unix): o arquivo pode carregar o secret do cliente
    /// TIDAL.
    pub fn save(&self, dirs: &AppDirs) -> io::Result<()> {
        let mut json = serde_json::to_string_pretty(self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        json.push('\n');
        write_private(&Self::path(dirs), json.as_bytes())
    }

    /// Mostra/esconde o Upload e grava o arquivo (o interruptor dos
    /// Ajustes chama). Sem diretórios, só a memória muda.
    pub fn set_hide_uploads_tab(&mut self, hidden: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.hide_uploads_tab = hidden;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Inverte `sidebar_collapsed` e grava o arquivo (o toggle da sidebar
    /// chama). Sem diretórios do app (`None`), só o estado em memória muda.
    pub fn toggle_sidebar_collapsed(&mut self, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Liga/desliga o modo offline manual e grava o arquivo (a página de
    /// Downloads e o aviso offline chamam). Sem diretórios, só a memória muda.
    pub fn set_offline_mode(&mut self, offline: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.offline_mode = offline;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// A qualidade dos downloads (`None` = a mesma do streaming) e grava o
    /// arquivo. O motor resolve cada faixa nova já nela.
    pub fn set_download_quality(
        &mut self,
        quality: Option<AudioQuality>,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.download_quality = quality;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Quantas faixas baixam ao mesmo tempo, já dentro de 1 a 6, e grava o
    /// arquivo.
    pub fn set_download_concurrency(
        &mut self,
        count: u32,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.download_concurrency = count.clamp(
            *DOWNLOAD_CONCURRENCY_RANGE.start(),
            *DOWNLOAD_CONCURRENCY_RANGE.end(),
        );
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Baixar em conexão limitada e grava o arquivo. (Efeito limitado: sem
    /// sinal da plataforma, a flag segura o fundo — a sincronização das
    /// coleções não pede faixa nova e a fila só parte o pedido manual.)
    pub fn set_download_metered(
        &mut self,
        metered: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.download_metered = metered;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Os filtros de conteúdo (explícito e IA) e grava o arquivo.
    pub fn set_content_filter(
        &mut self,
        allow_explicit: bool,
        allow_ai: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.allow_explicit = allow_explicit;
        self.allow_ai = allow_ai;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Escolhe o tema e grava o arquivo.
    pub fn set_theme(&mut self, theme: ThemeChoice, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.theme = theme;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// A qualidade pedida ao TIDAL e grava o arquivo.
    pub fn set_tidal_quality(
        &mut self,
        quality: AudioQuality,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.tidal_quality = quality;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Os ids de cliente: grava o arquivo (o segredo vai SÓ para a
    /// memória — o cofre o guarda via [`Self::save_client_secret`]).
    pub fn set_client_ids(
        &mut self,
        device_id: Option<String>,
        pkce_id: Option<String>,
        secret: Option<String>,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        fn clean(value: Option<String>) -> Option<String> {
            value
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        }
        self.tidal_client_id = clean(device_id);
        self.tidal_pkce_client_id = clean(pkce_id);
        self.tidal_client_secret = clean(secret);
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O proxy manual ou a política, e grava o arquivo. A senha não é
    /// guardada.
    pub fn set_proxy(
        &mut self,
        mode: ProxyMode,
        host: Option<String>,
        port: Option<u16>,
        username: Option<String>,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.proxy_mode = mode;
        self.proxy_host = host;
        self.proxy_port = port;
        self.proxy_username = username;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Liga/desliga o play report e grava o arquivo (desligar com fila
    /// não enviada só impede os próximos; o descarte é do reporter).
    pub fn set_report_plays(&mut self, enabled: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.report_plays = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Liga/desliga o scrobble do last.fm e grava o arquivo (espelho de
    /// [`Self::set_report_plays`]). O segredo e a sessão ficam no cofre.
    pub fn set_lastfm_enabled(&mut self, enabled: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.lastfm_enabled = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Troca a chave pública da API do last.fm e grava o arquivo.
    pub fn set_lastfm_key(
        &mut self,
        key: impl Into<String>,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.lastfm_key = key.into().trim().to_string();
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O crossfade em segundos (0 = desligado), segurado no teto do motor
    /// e no passo de 0,5 s, e grava o arquivo.
    pub fn set_crossfade_secs(&mut self, secs: f32, dirs: Option<&AppDirs>) -> io::Result<()> {
        let clamped = secs.clamp(0.0, MAX_CROSSFADE_SECS);
        self.crossfade_secs = (clamped / CROSSFADE_STEP_SECS).round() * CROSSFADE_STEP_SECS;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Liga/desliga o streaming adaptável e grava o arquivo.
    pub fn set_adaptive_streaming(
        &mut self,
        enabled: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.adaptive_streaming = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Liga/desliga o normalizar volume e grava o arquivo.
    pub fn set_normalize_volume(
        &mut self,
        enabled: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.normalize_volume = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Liga/desliga o autoplay e grava o arquivo.
    pub fn set_autoplay(&mut self, enabled: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.autoplay = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Liga/desliga o gapless e grava o arquivo.
    pub fn set_gapless(&mut self, enabled: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.gapless = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// A qualidade de vídeo e grava o arquivo.
    pub fn set_video_quality(
        &mut self,
        quality: VideoQuality,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.video_quality = quality;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O fundo do now playing e grava o arquivo.
    pub fn set_player_background(
        &mut self,
        background: PlayerBackground,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.player_background = background;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O zoom da interface, já dentro da faixa válida, e grava o arquivo.
    pub fn set_ui_scale(&mut self, scale: f32, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.ui_scale = scale.clamp(*UI_SCALE_RANGE.start(), *UI_SCALE_RANGE.end());
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// A barra de título própria e grava o arquivo (vale na próxima janela).
    pub fn set_custom_titlebar(&mut self, custom: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.custom_titlebar = custom;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// As capas animadas e grava o arquivo.
    pub fn set_animated_covers(
        &mut self,
        animated: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.animated_covers = animated;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Os metadados na barra do player e grava o arquivo.
    pub fn set_show_metadata(&mut self, show: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.show_metadata = show;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// A Coleção na sidebar e grava o arquivo.
    pub fn set_show_collection(&mut self, show: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.show_collection = show;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Fechar-esconde e grava o arquivo.
    pub fn set_close_keeps_playing(
        &mut self,
        keep: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.close_keeps_playing = keep;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Iniciar minimizado e grava o arquivo.
    pub fn set_start_minimized(
        &mut self,
        minimized: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.start_minimized = minimized;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O dir do áudio guardado dentro do cache do app.
    pub fn audio_cache_dir(dirs: &AppDirs) -> PathBuf {
        dirs.cache.join(AUDIO_CACHE_DIR)
    }

    /// Liga/desliga o cache de áudio e grava o arquivo: desligar
    /// para de guardar (o guardado fica no disco e volta ao religar).
    /// Sem diretórios, só a memória muda.
    pub fn set_audio_cache_enabled(
        &mut self,
        enabled: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.audio_cache_enabled = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O teto do cache de áudio em bytes e grava o arquivo: baixar
    /// o teto apaga o excedente do disco na hora. Sem diretórios, só a
    /// memória muda (sem poda).
    pub fn set_audio_cache_max_bytes(
        &mut self,
        max: u64,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.audio_cache_max_bytes = max;
        if let Some(dirs) = dirs {
            AudioCache::new(Self::audio_cache_dir(dirs), max).prune();
            return self.save(dirs);
        }
        Ok(())
    }

    /// O dir das capas guardadas dentro do cache do app.
    pub fn cover_cache_dir(dirs: &AppDirs) -> PathBuf {
        dirs.cache.join(crate::image_cache::COVER_CACHE_DIR)
    }

    /// O teto do cache de capas em bytes e grava o arquivo: baixar o
    /// teto apaga o excedente do disco na hora (e o global passa a
    /// respeitar o teto novo sem recriar). Sem diretórios, só a memória
    /// muda (sem poda).
    pub fn set_cover_cache_max_bytes(
        &mut self,
        max: u64,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.cover_cache_max_bytes = max;
        if let Some(dirs) = dirs {
            crate::image_cache::ImageCache::new(Self::cover_cache_dir(dirs), max).prune();
            crate::image_cache::apply_budget(max);
            return self.save(dirs);
        }
        Ok(())
    }

    /// Liga/desliga o início com o sistema e grava o arquivo. Quem chama
    /// aplica na entrada XDG (`autostart::sync`).
    pub fn set_autostart(&mut self, enabled: bool, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.autostart = enabled;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O buffer da saída em ms, já dentro da faixa válida, e grava.
    pub fn set_audio_buffer_ms(&mut self, ms: u32, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.audio_buffer_ms =
            ms.clamp(*AUDIO_BUFFER_MS_RANGE.start(), *AUDIO_BUFFER_MS_RANGE.end());
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Preferir a GPU dedicada e grava o arquivo (vale no próximo início,
    /// quando o app aplica o ambiente antes do init do GPUI).
    pub fn set_prefer_discrete_gpu(
        &mut self,
        prefer: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.prefer_discrete_gpu = prefer;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Soltar a placa exclusiva ao pausar e grava o arquivo.
    pub fn set_release_on_pause(
        &mut self,
        release: bool,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.release_on_pause = release;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Guarda/limpa o volume de antes do mudo e grava o arquivo (o mudo
    /// em si continua valendo na hora, no player).
    pub fn set_volume_before_mute(
        &mut self,
        before: Option<f32>,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.volume_before_mute = before;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O idioma da interface: o escolhido ou, sem escolha, o do sistema.
    pub fn locale(&self) -> Locale {
        self.language
            .as_deref()
            .and_then(Locale::from_tag)
            .unwrap_or_else(i18n::system)
    }

    /// Escolhe o idioma (`None` = o do sistema) e grava o arquivo.
    /// A versão cujas novidades esta máquina viu e grava o arquivo.
    pub fn set_whats_new_seen(&mut self, version: &str, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.whats_new_seen = Some(version.to_string());
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    pub fn set_language(
        &mut self,
        language: Option<Locale>,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.language = language.map(|locale| locale.tag().to_string());
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Grava o modo compacto e o tamanho dele (o botão e o atalho da shell
    /// chamam). Sem diretórios, só a memória muda.
    pub fn set_compact_mode(
        &mut self,
        compact: bool,
        size: Option<[f32; 2]>,
        dirs: Option<&AppDirs>,
    ) -> io::Result<()> {
        self.compact = compact;
        self.compact_size = size;
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// Alterna o fundo do now playing (`Blur` ↔ `Color`) e grava o arquivo
    /// — o pill do now playing chama. Sem diretórios, só a memória muda.
    pub fn cycle_player_background(&mut self, dirs: Option<&AppDirs>) -> io::Result<()> {
        self.player_background = match self.player_background {
            PlayerBackground::Blur => PlayerBackground::Color,
            PlayerBackground::Color => PlayerBackground::Blur,
        };
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// A arrumação da biblioteca da conta (a padrão, sem nada gravado).
    pub fn library_of(&self, account: Option<&str>) -> LibraryPrefs {
        account
            .and_then(|account| self.library.get(account))
            .cloned()
            .unwrap_or_default()
    }

    /// Muda a arrumação da biblioteca da conta e grava o arquivo. Sem
    /// diretórios, só a memória muda.
    pub fn edit_library(
        &mut self,
        account: &str,
        dirs: Option<&AppDirs>,
        edit: impl FnOnce(&mut LibraryPrefs),
    ) -> io::Result<()> {
        edit(self.library.entry(account.to_string()).or_default());
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O equalizador da conta (o flat desligado, sem nada gravado).
    pub fn eq_of(&self, account: Option<&str>) -> EqSettings {
        account
            .and_then(|account| self.equalizer.get(account))
            .cloned()
            .unwrap_or_default()
    }

    /// Muda o equalizador da conta e grava o arquivo. Sem diretórios, só
    /// a memória muda.
    pub fn edit_eq(
        &mut self,
        account: &str,
        dirs: Option<&AppDirs>,
        edit: impl FnOnce(&mut EqSettings),
    ) -> io::Result<()> {
        edit(self.equalizer.entry(account.to_string()).or_default());
        match dirs {
            Some(dirs) => self.save(dirs),
            None => Ok(()),
        }
    }

    /// O `hw:` que toca exclusivo: o escolhido, com bit-perfect pedido.
    /// `None` = o compartilhado do sistema (inclusive o `default`).
    pub fn exclusive_device(&self) -> Option<&str> {
        self.audio_device
            .as_deref()
            .filter(|id| self.bit_perfect && *id != "default")
    }

    /// A qualidade em que os downloads são guardados.
    pub fn effective_download_quality(&self) -> AudioQuality {
        self.download_quality.unwrap_or(self.tidal_quality)
    }

    /// Quantas faixas baixam ao mesmo tempo, já dentro da faixa válida.
    pub fn downloads_at_once(&self) -> usize {
        self.download_concurrency.clamp(
            *DOWNLOAD_CONCURRENCY_RANGE.start(),
            *DOWNLOAD_CONCURRENCY_RANGE.end(),
        ) as usize
    }

    /// Os ids de cliente TIDAL das configurações; vazio vira `None`, e aí
    /// o `tidal` usa os ids públicos embutidos. O segredo é o da memória
    /// (do cofre, via [`Self::load_client_secret`]).
    pub fn client_ids(&self) -> ClientIds {
        self.client_ids_with_secret(self.tidal_client_secret.clone())
    }

    /// Os ids de cliente com o segredo dado; vazio vira `None`, e aí o
    /// `tidal` usa os ids públicos embutidos.
    pub fn client_ids_with_secret(&self, secret: Option<String>) -> ClientIds {
        fn provided(value: &Option<String>) -> Option<String> {
            value
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_string)
        }
        ClientIds {
            device_id: provided(&self.tidal_client_id),
            device_secret: provided(&secret),
            pkce_id: provided(&self.tidal_pkce_client_id),
        }
    }

    /// Lê o segredo do cliente no cofre do sistema (`None` = sem segredo
    /// guardado). Erro do cofre só vira aviso: nunca o valor (o
    /// [`SecretError`] não o carrega).
    pub fn load_client_secret(store: &dyn SecretStore) -> Option<String> {
        match store.load(CLIENT_SECRET_VAULT_KEY) {
            Ok(secret) => secret.filter(|secret| !secret.trim().is_empty()),
            Err(error) => {
                log::warn!("não foi possível ler o segredo do cofre: {error}");
                None
            }
        }
    }

    /// Guarda o segredo do cliente no cofre do sistema (`None` ou vazio
    /// apaga). Nunca vai para o `settings.json`, o log ou o `Debug`.
    pub fn save_client_secret(
        store: &dyn SecretStore,
        secret: Option<&str>,
    ) -> Result<(), SecretError> {
        match secret.map(str::trim).filter(|secret| !secret.is_empty()) {
            Some(secret) => store.save(CLIENT_SECRET_VAULT_KEY, secret),
            None => store.delete(CLIENT_SECRET_VAULT_KEY),
        }
    }

    /// A configuração do cliente HTTP: proxy e `user_agent`.
    ///
    /// A senha do proxy fica para F7: sempre `None` nesta fase.
    pub fn http_config(&self, user_agent: &str) -> HttpConfig {
        let proxy = match self.proxy_mode {
            ProxyMode::Off => ProxyConfig::Off,
            ProxyMode::System => ProxyConfig::System,
            // Sem porta definida, a clássica do esquema; sem endereço, o
            // `build_client` devolve erro — nunca conexão direta por engano.
            ProxyMode::Http => ProxyConfig::Http {
                host: self.proxy_host.clone().unwrap_or_default(),
                port: self.proxy_port.unwrap_or(8080),
                username: self.proxy_username.clone(),
                password: None,
            },
            ProxyMode::Socks => ProxyConfig::Socks {
                host: self.proxy_host.clone().unwrap_or_default(),
                port: self.proxy_port.unwrap_or(1080),
                username: self.proxy_username.clone(),
                password: None,
            },
        };
        HttpConfig {
            proxy,
            user_agent: user_agent.to_string(),
        }
    }
}

/// `AudioQuality` como texto minúsculo no arquivo, sem depender do serde
/// derivado do `model` (que usa o nome da variante como está).
mod quality_json {
    use serde::{Deserialize, Deserializer, Serializer};
    use tidalgpui_model::AudioQuality;

    /// Como a qualidade aparece no `settings.json`.
    pub(super) fn as_str(quality: AudioQuality) -> &'static str {
        match quality {
            AudioQuality::Low => "low",
            AudioQuality::High => "high",
            AudioQuality::Lossless => "lossless",
            AudioQuality::HiResLossless => "hireslossless",
        }
    }

    /// Aceita o formato do arquivo (minúsculo) e, por tolerância, o nome da
    /// variante e o da API (`"HI_RES"` incluso).
    pub(super) fn from_str(text: &str) -> Option<AudioQuality> {
        match text.trim().to_ascii_lowercase().as_str() {
            "low" => Some(AudioQuality::Low),
            "high" => Some(AudioQuality::High),
            "lossless" => Some(AudioQuality::Lossless),
            "hireslossless" | "hi_res_lossless" | "hi_res" => Some(AudioQuality::HiResLossless),
            _ => None,
        }
    }

    pub fn serialize<S: Serializer>(
        quality: &AudioQuality,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(as_str(*quality))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<AudioQuality, D::Error> {
        let text = String::deserialize(deserializer)?;
        from_str(&text).ok_or_else(|| serde::de::Error::custom("qualidade de áudio desconhecida"))
    }
}

/// A mesma forma, para uma qualidade opcional (`null` ou ausente = `None`).
mod optional_quality_json {
    use serde::{Deserialize, Deserializer, Serializer};
    use tidalgpui_model::AudioQuality;

    use super::quality_json;

    pub fn serialize<S: Serializer>(
        quality: &Option<AudioQuality>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match quality {
            Some(quality) => serializer.serialize_str(quality_json::as_str(*quality)),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<AudioQuality>, D::Error> {
        match Option::<String>::deserialize(deserializer)? {
            None => Ok(None),
            Some(text) if text.trim().is_empty() => Ok(None),
            Some(text) => quality_json::from_str(&text)
                .map(Some)
                .ok_or_else(|| serde::de::Error::custom("qualidade de áudio desconhecida")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn dirs(root: &Path) -> AppDirs {
        AppDirs::under(root)
    }

    fn settings_with_values() -> Settings {
        Settings {
            tidal_client_id: Some("id-do-cliente".into()),
            tidal_client_secret: Some("segredo-do-cliente".into()),
            tidal_pkce_client_id: Some("id-pkce".into()),
            tidal_quality: AudioQuality::HiResLossless,
            proxy_mode: ProxyMode::Http,
            proxy_host: Some("127.0.0.1".into()),
            proxy_port: Some(3128),
            proxy_username: Some("alicia".into()),
            ..Settings::default()
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert_eq!(Settings::load(&dirs), Settings::default());
    }

    #[test]
    fn download_settings_default_round_trip_and_stay_in_range() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        let mut settings = Settings::default();
        assert_eq!(settings.downloads_at_once(), 2);
        assert_eq!(
            settings.effective_download_quality(),
            settings.tidal_quality
        );
        settings.download_quality = Some(AudioQuality::High);
        settings.download_concurrency = 40;
        settings.save(&dirs).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.effective_download_quality(), AudioQuality::High);
        assert_eq!(loaded.downloads_at_once(), 6);
        settings.download_concurrency = 0;
        assert_eq!(settings.downloads_at_once(), 1);
    }

    #[test]
    fn roundtrip_save_load() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        let settings = settings_with_values();
        settings.save(&dirs).unwrap();

        // O arquivo usa texto minúsculo para a qualidade.
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(
            json.contains("\"tidal_quality\": \"hireslossless\""),
            "{json}"
        );
        // O segredo nunca vai para o arquivo: só a memória o tem.
        assert!(
            !json.contains("segredo-do-cliente"),
            "o segredo vazou para o JSON: {json}"
        );
        assert!(
            !json.contains("tidal_client_secret"),
            "a chave do segredo está no JSON: {json}"
        );
        let mut expected = settings.clone();
        expected.tidal_client_secret = None;
        assert_eq!(Settings::load(&dirs), expected);

        // Só o dono lê: o arquivo pode carregar o secret do cliente TIDAL.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(Settings::path(&dirs))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "settings.json é 0600");
        }
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(
            Settings::path(&dirs),
            r#"{"version":1,"futuro":{"aninhado":true},"tidal_quality":"hireslossless"}"#,
        )
        .unwrap();
        let settings = Settings::load(&dirs);
        assert_eq!(settings.tidal_quality, AudioQuality::HiResLossless);
        assert_eq!(settings.proxy_mode, ProxyMode::System);
        assert_eq!(settings.tidal_client_id, None);
    }

    #[test]
    fn invalid_json_gives_defaults_and_keeps_file() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        let invalid = b"{ incompleto";
        fs::write(Settings::path(&dirs), invalid).unwrap();
        assert_eq!(Settings::load(&dirs), Settings::default());
        assert_eq!(fs::read(Settings::path(&dirs)).unwrap(), invalid);
    }

    #[test]
    fn debug_hides_client_secret() {
        let debug = format!("{:?}", settings_with_values());
        assert!(!debug.contains("segredo-do-cliente"), "{debug}");
        assert!(debug.contains("<set>"), "{debug}");

        let unset = format!("{:?}", Settings::default());
        assert!(!unset.contains("<set>"), "{unset}");
    }

    /// O play report nasce LIGADO, sobrevive a um arquivo antigo
    /// (sem o campo) e desliga de vez no
    /// arquivo quando o usuário tira.
    #[test]
    fn report_plays_defaults_on_and_persists_off() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert!(Settings::default().report_plays, "padrão ligado");
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert!(
            Settings::load(&dirs).report_plays,
            "arquivo antigo (sem o campo) usa o padrão ligado"
        );
        let mut settings = Settings::load(&dirs);
        settings.report_plays = false;
        settings.save(&dirs).unwrap();
        assert!(!Settings::load(&dirs).report_plays, "desligar grava");
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"report_plays\": false"), "{json}");
    }

    /// O scrobble do last.fm nasce DESLIGADO, um arquivo antigo (sem os
    /// campos) usa `false`/vazia, e ligar + colar a chave grava os dois.
    /// O segredo e a sessão nunca entram no arquivo.
    #[test]
    fn lastfm_defaults_off_and_persists() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert!(!Settings::default().lastfm_enabled, "padrão desligado");
        assert!(Settings::default().lastfm_key.is_empty(), "chave vazia");
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        let loaded = Settings::load(&dirs);
        assert!(!loaded.lastfm_enabled, "arquivo antigo (sem o campo)");
        assert!(loaded.lastfm_key.is_empty(), "arquivo antigo (sem o campo)");

        let mut settings = Settings::load(&dirs);
        settings.set_lastfm_enabled(true, Some(&dirs)).unwrap();
        settings
            .set_lastfm_key(" chave-colada ", Some(&dirs))
            .unwrap();
        let loaded = Settings::load(&dirs);
        assert!(loaded.lastfm_enabled, "ligar grava");
        assert_eq!(loaded.lastfm_key, "chave-colada", "colar a chave grava");
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"lastfm_enabled\": true"), "{json}");
        assert!(json.contains("\"lastfm_key\": \"chave-colada\""), "{json}");
        assert!(!json.contains("lastfm_secret"), "{json}");
        assert!(!json.contains("lastfm_session"), "{json}");
    }

    /// (regra 14) Os filtros de conteúdo nascem LIGADOS (o TIDAL começa
    /// permitindo tudo), um arquivo antigo sem os campos usa o padrão e
    /// desligar grava.
    #[test]
    fn content_filters_default_on_and_persist_off() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert!(Settings::default().allow_explicit);
        assert!(Settings::default().allow_ai);
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert!(Settings::load(&dirs).allow_explicit, "arquivo antigo");
        assert!(Settings::load(&dirs).allow_ai, "arquivo antigo");

        let mut settings = Settings::load(&dirs);
        settings.allow_explicit = false;
        settings.allow_ai = false;
        settings.save(&dirs).unwrap();
        let reloaded = Settings::load(&dirs);
        assert!(!reloaded.allow_explicit, "desligado persiste");
        assert!(!reloaded.allow_ai, "desligado persiste");
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"allow_explicit\": false"), "{json}");
        assert!(json.contains("\"allow_ai\": false"), "{json}");
    }

    /// O recolher da sidebar é `false` por padrão, sobrevive a um arquivo
    /// antigo (sem o campo) e grava de volta com o toggle.
    #[test]
    fn sidebar_collapsed_defaults_and_persists() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        // Arquivo de uma versão anterior, sem o campo.
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        let mut settings = Settings::load(&dirs);
        assert!(!settings.sidebar_collapsed, "arquivo antigo usa o padrão");

        settings.toggle_sidebar_collapsed(Some(&dirs)).unwrap();
        assert!(settings.sidebar_collapsed);
        assert!(Settings::load(&dirs).sidebar_collapsed, "o toggle gravou");

        settings.toggle_sidebar_collapsed(Some(&dirs)).unwrap();
        assert!(!Settings::load(&dirs).sidebar_collapsed, "desfez e gravou");

        // Sem diretórios, só o estado em memória muda (sem pânico).
        let mut sem_dirs = Settings::default();
        sem_dirs.toggle_sidebar_collapsed(None).unwrap();
        assert!(sem_dirs.sidebar_collapsed);
    }

    /// O Upload nasce à mostra (as 3 abas da Início): arquivo antigo
    /// sem o campo usa o padrão `false`, e esconder grava `true`.
    #[test]
    fn settings_default_shows_uploads_tab() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert!(
            !Settings::default().hide_uploads_tab,
            "o padrão mostra o Upload"
        );
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert!(
            !Settings::load(&dirs).hide_uploads_tab,
            "arquivo antigo (sem o campo) usa o padrão"
        );
        fs::write(
            Settings::path(&dirs),
            r#"{"version":1,"hide_uploads_tab":true}"#,
        )
        .unwrap();
        assert!(
            Settings::load(&dirs).hide_uploads_tab,
            "o valor gravado volta"
        );
        let mut settings = Settings::load(&dirs);
        settings.set_hide_uploads_tab(false, Some(&dirs)).unwrap();
        assert!(
            !Settings::load(&dirs).hide_uploads_tab,
            "mostrar grava e volta"
        );
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"hide_uploads_tab\": false"), "{json}");
    }

    /// O modo compacto nasce desligado, arquivo antigo carrega com `false` e
    /// o tamanho gravado volta na próxima leitura.
    #[test]
    fn compact_mode_defaults_off_and_persists() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        let mut settings = Settings::load(&dirs);
        assert!(!settings.compact && settings.compact_size.is_none());

        settings
            .set_compact_mode(true, Some([340.0, 330.0]), Some(&dirs))
            .unwrap();
        let loaded = Settings::load(&dirs);
        assert!(loaded.compact);
        assert_eq!(loaded.compact_size, Some([340.0, 330.0]));
    }

    /// O crossfade nasce DESLIGADO (`0`), sobrevive a
    /// um arquivo antigo (sem o campo) e grava o valor pedido — o motor
    /// segura no teto de 12 s ([`MAX_CROSSFADE_SECS`]), no passo de 0,5 s.
    #[test]
    fn crossfade_defaults_off_and_persists() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert_eq!(Settings::default().crossfade_secs, 0.0, "padrão desligado");
        assert_eq!(MAX_CROSSFADE_SECS, 12.0);
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert_eq!(
            Settings::load(&dirs).crossfade_secs,
            0.0,
            "arquivo antigo (sem o campo) usa o padrão desligado"
        );
        // Arquivo antigo com inteiro ainda lê (o passo de 0,5 s veio
        // depois dos segundos inteiros).
        fs::write(Settings::path(&dirs), r#"{"crossfade_secs": 2}"#).unwrap();
        assert_eq!(Settings::load(&dirs).crossfade_secs, 2.0);
        let mut settings = Settings::load(&dirs);
        settings.set_crossfade_secs(2.7, Some(&dirs)).unwrap();
        assert_eq!(
            Settings::load(&dirs).crossfade_secs,
            2.5,
            "o passo de 0,5 s segura"
        );
        settings.set_crossfade_secs(99.0, Some(&dirs)).unwrap();
        assert_eq!(Settings::load(&dirs).crossfade_secs, 12.0, "teto");
    }

    /// Os novos campos de reprodução nascem com os padrões, sobrevivem
    /// a arquivo antigo e gravam a escolha.
    #[test]
    fn playback_fields_default_and_persist() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        let defaults = Settings::default();
        assert!(defaults.adaptive_streaming, "adaptável nasce ligado");
        assert!(!defaults.normalize_volume, "normalizar nasce desligado");
        assert!(defaults.autoplay, "autoplay nasce ligado");
        assert!(defaults.gapless, "gapless nasce ligado");
        assert_eq!(defaults.video_quality, VideoQuality::default());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        let mut settings = Settings::load(&dirs);
        assert!(settings.adaptive_streaming, "arquivo antigo: ligado");
        assert!(settings.autoplay, "arquivo antigo: ligado");
        assert!(settings.gapless, "arquivo antigo: ligado");
        assert!(!settings.normalize_volume, "arquivo antigo: desligado");
        assert_eq!(settings.video_quality, VideoQuality::Auto);
        settings.set_adaptive_streaming(false, Some(&dirs)).unwrap();
        settings.set_normalize_volume(true, Some(&dirs)).unwrap();
        settings.set_autoplay(false, Some(&dirs)).unwrap();
        settings.set_gapless(false, Some(&dirs)).unwrap();
        settings
            .set_video_quality(VideoQuality::P1080, Some(&dirs))
            .unwrap();
        let loaded = Settings::load(&dirs);
        assert!(!loaded.adaptive_streaming, "adaptável grava");
        assert!(loaded.normalize_volume, "normalizar grava");
        assert!(!loaded.autoplay, "autoplay grava");
        assert!(!loaded.gapless, "gapless grava");
        assert_eq!(loaded.video_quality, VideoQuality::P1080, "vídeo grava");
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"video_quality\": \"p1080\""), "{json}");
    }

    /// O modo offline nasce DESLIGADO, arquivo antigo sem o campo carrega
    /// com `false` e ligar grava (a sessão lê na entrada).
    #[test]
    fn offline_mode_defaults_off_and_persists() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert!(!Settings::default().offline_mode, "padrão desligado");
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert!(
            !Settings::load(&dirs).offline_mode,
            "arquivo antigo (sem o campo) usa o padrão desligado"
        );
        let mut settings = Settings::load(&dirs);
        settings.set_offline_mode(true, Some(&dirs)).unwrap();
        assert!(Settings::load(&dirs).offline_mode, "ligar grava");
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"offline_mode\": true"), "{json}");
        settings.set_offline_mode(false, None).unwrap();
        assert!(!settings.offline_mode, "sem diretórios, só a memória muda");
    }

    /// O tema nasce escuro, arquivo antigo sem o campo carrega o escuro e
    /// escolher o claro grava.
    #[test]
    fn theme_defaults_dark_and_persists() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert_eq!(Settings::default().theme, ThemeChoice::Dark);
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        let mut settings = Settings::load(&dirs);
        assert_eq!(settings.theme, ThemeChoice::Dark, "arquivo antigo");
        settings.set_theme(ThemeChoice::Light, Some(&dirs)).unwrap();
        assert_eq!(Settings::load(&dirs).theme, ThemeChoice::Light);
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"theme\": \"light\""), "{json}");
        settings.set_theme(ThemeChoice::Dark, None).unwrap();
        assert_eq!(settings.theme, ThemeChoice::Dark, "só a memória");
    }

    /// O EQ nasce flat desligado por conta, arquivo antigo sem o campo usa
    /// o padrão e a edição de uma conta não toca na outra.
    #[test]
    fn equalizer_defaults_flat_and_persists_per_account() {
        use tidalgpui_engine::EqSettings;

        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert!(!Settings::default().eq_of(Some("123")).enabled());
        assert!(Settings::default().eq_of(Some("123")).is_flat());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert!(!Settings::load(&dirs).eq_of(Some("123")).enabled());

        let mut settings = Settings::load(&dirs);
        settings
            .edit_eq("123", Some(&dirs), |eq| {
                *eq = EqSettings::new().with_enabled(true).with_band(0, 4.0)
            })
            .unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.eq_of(Some("123")).band(0), 4.0);
        assert!(loaded.eq_of(Some("123")).enabled());
        assert!(
            loaded.eq_of(Some("456")).is_flat(),
            "a outra conta segue flat"
        );
        assert!(!loaded.eq_of(Some("456")).enabled());
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"equalizer\""), "{json}");
    }

    /// As fileiras novas dos Ajustes gravam: qualidade, report,
    /// crossfade (segurado no teto), fundo, autostart, buffer (na faixa) e
    /// liberação da placa.
    #[test]
    fn new_rows_persist_and_clamp() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        let mut settings = Settings::default();
        settings
            .set_tidal_quality(AudioQuality::HiResLossless, Some(&dirs))
            .unwrap();
        settings.set_report_plays(false, Some(&dirs)).unwrap();
        settings.set_crossfade_secs(99.0, Some(&dirs)).unwrap();
        settings
            .set_player_background(PlayerBackground::Color, Some(&dirs))
            .unwrap();
        settings.set_autostart(true, Some(&dirs)).unwrap();
        settings.set_audio_buffer_ms(5_000, Some(&dirs)).unwrap();
        settings.set_release_on_pause(false, Some(&dirs)).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.tidal_quality, AudioQuality::HiResLossless);
        assert!(!loaded.report_plays);
        assert_eq!(loaded.crossfade_secs, MAX_CROSSFADE_SECS);
        assert_eq!(loaded.player_background, PlayerBackground::Color);
        assert!(loaded.autostart);
        assert_eq!(loaded.audio_buffer_ms, 500, "fora da faixa: ajustado");
        assert!(!loaded.release_on_pause);
        // Sem diretórios, só a memória muda.
        settings.set_autostart(false, None).unwrap();
        assert!(!settings.autostart);
    }

    /// As preferências novas de Aparência/Janela: os padrões, o
    /// arquivo antigo sem os campos e a gravação com o zoom na faixa.
    #[test]
    fn window_prefs_default_and_persist() {
        let defaults = Settings::default();
        assert_eq!(defaults.ui_scale, 1.0);
        assert!(defaults.custom_titlebar);
        assert!(defaults.animated_covers);
        assert!(defaults.show_metadata);
        assert!(defaults.show_collection);
        assert!(defaults.close_keeps_playing);
        assert!(!defaults.start_minimized);

        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert_eq!(Settings::load(&dirs), defaults, "arquivo antigo");

        let mut settings = Settings::load(&dirs);
        settings.set_ui_scale(9.0, Some(&dirs)).unwrap();
        settings.set_custom_titlebar(false, Some(&dirs)).unwrap();
        settings.set_animated_covers(false, Some(&dirs)).unwrap();
        settings.set_show_metadata(false, Some(&dirs)).unwrap();
        settings.set_show_collection(false, Some(&dirs)).unwrap();
        settings
            .set_close_keeps_playing(false, Some(&dirs))
            .unwrap();
        settings.set_start_minimized(true, Some(&dirs)).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.ui_scale, 1.5, "fora da faixa: ajustado");
        assert!(!loaded.custom_titlebar);
        assert!(!loaded.animated_covers);
        assert!(!loaded.show_metadata);
        assert!(!loaded.show_collection);
        assert!(!loaded.close_keeps_playing);
        assert!(loaded.start_minimized);
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"ui_scale\": 1.5"), "{json}");
        // Sem diretórios, só a memória muda.
        settings.set_start_minimized(false, None).unwrap();
        assert!(!settings.start_minimized);
    }

    /// O segredo do cliente fica fora do JSON: um arquivo antigo
    /// ainda migra para a memória, e o `save` seguinte o omite.
    #[test]
    fn client_secret_migrates_out_of_json() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(
            Settings::path(&dirs),
            r#"{"version":1,"tidal_client_secret":"segredo-antigo"}"#,
        )
        .unwrap();
        let mut settings = Settings::load(&dirs);
        assert_eq!(
            settings.tidal_client_secret.as_deref(),
            Some("segredo-antigo"),
            "o arquivo antigo migra para a memória"
        );
        // O id com o segredo migrado vale (login novo usa); gravou, saiu.
        let ids = settings.client_ids();
        assert_eq!(ids.device_secret.as_deref(), Some("segredo-antigo"));
        settings.save(&dirs).unwrap();
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(!json.contains("segredo-antigo"), "{json}");
        assert_eq!(Settings::load(&dirs).tidal_client_secret, None);
        // O `Debug` nunca traz o valor, nem com o segredo na memória.
        settings.tidal_client_secret = Some("segredo-antigo".into());
        let debug = format!("{settings:?}");
        assert!(!debug.contains("segredo-antigo"), "{debug}");
        assert!(debug.contains("<set>"), "{debug}");
    }

    /// O segredo vai para o cofre: grava, lê e vazio apaga; erro do
    /// cofre não derruba a leitura.
    #[test]
    fn client_secret_vault_roundtrip() {
        use desktop_platform::secrets::MemoryStore;

        let store = MemoryStore::default();
        assert_eq!(Settings::load_client_secret(&store), None);
        Settings::save_client_secret(&store, Some("  segredo-novo  ")).unwrap();
        assert_eq!(
            Settings::load_client_secret(&store).as_deref(),
            Some("segredo-novo"),
            "grava aparado"
        );
        // Vazio apaga em vez de guardar em branco.
        Settings::save_client_secret(&store, Some("   ")).unwrap();
        assert_eq!(Settings::load_client_secret(&store), None);
        Settings::save_client_secret(&store, None).unwrap();
        assert_eq!(Settings::load_client_secret(&store), None);
        // O id com o segredo do cofre vale; sem ele, o embutido.
        let settings = Settings::default();
        let ids = settings.client_ids_with_secret(Settings::load_client_secret(&store));
        assert_eq!(ids.device_secret, None);
        Settings::save_client_secret(&store, Some("segredo-do-cofre")).unwrap();
        let ids = settings.client_ids_with_secret(Settings::load_client_secret(&store));
        assert_eq!(ids.device_secret.as_deref(), Some("segredo-do-cofre"));
    }

    #[test]
    fn client_ids_blank_becomes_none() {
        let settings = Settings {
            tidal_client_id: Some("  id-do-cliente  ".into()),
            tidal_client_secret: Some("   ".into()),
            tidal_pkce_client_id: None,
            ..Settings::default()
        };
        let ids = settings.client_ids();
        assert_eq!(ids.device_id.as_deref(), Some("id-do-cliente"));
        assert_eq!(ids.device_secret, None);
        assert_eq!(ids.pkce_id, None);
    }

    #[test]
    fn http_config_maps_proxy_without_password() {
        let settings = Settings {
            proxy_mode: ProxyMode::Socks,
            proxy_host: Some("proxy.local".into()),
            proxy_port: Some(1080),
            proxy_username: Some("alicia".into()),
            ..Settings::default()
        };
        let cfg = settings.http_config("TidalGPUI/0.1");
        assert_eq!(cfg.user_agent, "TidalGPUI/0.1");
        assert_eq!(
            cfg.proxy,
            ProxyConfig::Socks {
                host: "proxy.local".into(),
                port: 1080,
                username: Some("alicia".into()),
                password: None,
            }
        );
        assert_eq!(
            Settings::default().http_config("ua").proxy,
            ProxyConfig::System
        );
    }

    #[test]
    fn player_background_defaults_to_blur_and_cycles_on_disk() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert_eq!(
            Settings::default().player_background,
            PlayerBackground::Blur
        );

        // Um settings.json da F4 (sem o campo) carrega em Blur.
        fs::create_dir_all(&dirs.config).unwrap();
        let mut json = serde_json::to_value(Settings::default()).unwrap();
        json.as_object_mut().unwrap().remove("player_background");
        fs::write(Settings::path(&dirs), json.to_string()).unwrap();
        let mut settings = Settings::load(&dirs);
        assert_eq!(settings.player_background, PlayerBackground::Blur);

        // O pill do now playing alterna e grava; o próximo load confere.
        settings.cycle_player_background(Some(&dirs)).unwrap();
        assert_eq!(settings.player_background, PlayerBackground::Color);
        assert_eq!(
            Settings::load(&dirs).player_background,
            PlayerBackground::Color
        );
        settings.cycle_player_background(None).unwrap();
        assert_eq!(settings.player_background, PlayerBackground::Blur);
    }

    #[test]
    fn audio_settings_default_and_clamp_the_buffer() {
        let defaults = Settings::default();
        assert_eq!(defaults.audio_device, None);
        assert_eq!(defaults.audio_buffer_ms, 100);
        assert!(!defaults.bit_perfect);
        assert!(defaults.release_on_pause);
        assert_eq!(defaults.exclusive_device(), None);

        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(
            Settings::path(&dirs),
            br#"{"audio_device":"hw:1,0","audio_buffer_ms":5000,"bit_perfect":true}"#,
        )
        .unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.audio_buffer_ms, 500, "fora da faixa: ajustado");
        assert_eq!(loaded.exclusive_device(), Some("hw:1,0"));
        assert!(loaded.release_on_pause, "campo ausente: padrão ligado");

        let off = Settings {
            bit_perfect: false,
            ..loaded
        };
        assert_eq!(
            off.exclusive_device(),
            None,
            "sem bit-perfect, compartilhado"
        );
    }

    /// O cache de áudio nasce ligado com 4 GiB, e baixar o teto
    /// apaga o excedente do disco na hora.
    #[test]
    fn audio_cache_defaults_and_lowering_the_ceiling_prunes() {
        use tidalgpui_engine::cache::{AudioCache, CacheMeta};
        use tidalgpui_engine::decode::Container;

        let defaults = Settings::default();
        assert!(defaults.audio_cache_enabled, "o cache nasce ligado");
        assert_eq!(
            defaults.audio_cache_max_bytes, AUDIO_CACHE_DEFAULT_BYTES,
            "o teto nasce em 4 GiB"
        );
        // Arquivos antigos, sem os campos, carregam o padrão.
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), br#"{"audio_buffer_ms":100}"#).unwrap();
        let loaded = Settings::load(&dirs);
        assert!(loaded.audio_cache_enabled);
        assert_eq!(loaded.audio_cache_max_bytes, AUDIO_CACHE_DEFAULT_BYTES);

        // Três áudios de 400 bytes no dir do cache.
        let audio = Settings::audio_cache_dir(&dirs);
        let seed = AudioCache::new(audio.clone(), 4096);
        for id in [1u64, 2, 3] {
            seed.store_meta(
                id,
                &CacheMeta {
                    title: "Faixa".to_string(),
                    artist: "Artista".to_string(),
                    duration_secs: 369,
                    explicit: false,
                    ai: false,
                },
            )
            .unwrap();
            seed.store(id, "HIGH", Container::Mp4, &[7u8; 400]).unwrap();
        }
        assert_eq!(seed.total_bytes(), 1200);

        // Baixar o teto para 800 grava e apaga o excedente na hora.
        let mut settings = Settings::default();
        settings
            .set_audio_cache_max_bytes(800, Some(&dirs))
            .unwrap();
        assert_eq!(Settings::load(&dirs).audio_cache_max_bytes, 800);
        assert!(
            AudioCache::new(audio, 4096).total_bytes() <= 800,
            "o excedente saiu do disco"
        );

        // Desligar grava sem apagar: o guardado volta ao religar.
        settings
            .set_audio_cache_enabled(false, Some(&dirs))
            .unwrap();
        assert!(!Settings::load(&dirs).audio_cache_enabled);
    }

    /// O cache de capas nasce com 1 GiB, e baixar o teto apaga o
    /// excedente do disco na hora (o Limpar dos Ajustes leva o resto).
    #[test]
    fn limpar_cache_nas_configuracoes() {
        use crate::image_cache::{COVER_CACHE_DEFAULT_BYTES, ImageCache};

        let defaults = Settings::default();
        assert_eq!(
            defaults.cover_cache_max_bytes, COVER_CACHE_DEFAULT_BYTES,
            "o teto nasce em 1 GiB"
        );
        // Arquivos antigos, sem o campo, carregam o padrão.
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), br#"{"audio_buffer_ms":100}"#).unwrap();
        let loaded = Settings::load(&dirs);
        assert_eq!(loaded.cover_cache_max_bytes, COVER_CACHE_DEFAULT_BYTES);

        // Três capas de 40 bytes no dir do cache (o teto de 300 cabe
        // duas: o orçamento das fixas é 100).
        let covers = Settings::cover_cache_dir(&dirs);
        let seed = ImageCache::new(covers.clone(), 300);
        for id in ["a", "b", "c"] {
            seed.store(
                &format!("https://resources.tidal.com/images/{id}/{id}/80x80.jpg"),
                &[7u8; 40],
                "image/jpeg",
            )
            .unwrap();
        }

        // Baixar o teto para 300 grava e apaga o excedente na hora.
        let mut settings = Settings::default();
        settings
            .set_cover_cache_max_bytes(300, Some(&dirs))
            .unwrap();
        assert_eq!(Settings::load(&dirs).cover_cache_max_bytes, 300);
        assert!(
            ImageCache::new(covers, 300).usage().still_bytes <= 100,
            "o excedente saiu do disco"
        );
    }

    /// A dedicada nasce LIGADA, um arquivo antigo (sem o campo) usa o
    /// padrão e desligar grava.
    #[test]
    fn gpu_dedicada_ligada_por_padrao() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        assert!(Settings::default().prefer_discrete_gpu, "padrão ligado");
        fs::create_dir_all(&dirs.config).unwrap();
        fs::write(Settings::path(&dirs), r#"{"version":1}"#).unwrap();
        assert!(
            Settings::load(&dirs).prefer_discrete_gpu,
            "arquivo antigo (sem o campo) usa o padrão ligado"
        );
        let mut settings = Settings::load(&dirs);
        settings
            .set_prefer_discrete_gpu(false, Some(&dirs))
            .unwrap();
        assert!(!Settings::load(&dirs).prefer_discrete_gpu, "desligar grava");
        let json = fs::read_to_string(Settings::path(&dirs)).unwrap();
        assert!(json.contains("\"prefer_discrete_gpu\": false"), "{json}");
    }
}
