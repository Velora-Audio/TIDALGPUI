//! Instância única e canal de controle remoto.
//!
//! Uma segunda instância duplicaria o MPRIS e o ícone da bandeja; por isso a
//! segunda execução entrega o pedido (focar a janela, abrir um link, um verbo
//! de controle) à que já roda e termina.
//!
//! O papel de instância em execução é um lock exclusivo num arquivo dentro de
//! um diretório privado por usuário e por perfil. O sistema libera o lock
//! quando o processo termina, mesmo depois de um crash, então nada deixado
//! para trás bloqueia uma execução futura. No Unix o canal é um socket nesse
//! mesmo diretório, aberto só para o dono (`0700`/`0600`). Os clientes mandam
//! uma linha `tidalgpui:<verbo>` e recebem `ok` ou `now <snapshot>`.
//!
//! A thread do listener só enfileira comandos e acorda o app; ela nunca toca
//! o estado da aplicação. Leituras de status usam um snapshot publicado pelo
//! app. Verbos desconhecidos ou inválidos fecham a conexão sem resposta, para
//! o cliente ver uma conexão encerrada em vez de um comando que nunca enviou
//! ser obedecido.
//!
//! O lock e o socket usam só a biblioteca padrão. O Windows (porta de loopback
//! com token, como na referência TidalFast) fica como roteiro: fora do Unix a
//! execução roda sem guarda, sem duplicar a API.

#[cfg(unix)]
use std::fs::{File, OpenOptions};
use std::io;
#[cfg(unix)]
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::mpsc::Sender;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::time::{Duration, Instant};

/// Snapshot informado quando nada está tocando.
pub const NOTHING_PLAYING: &str = "stopped";

/// Prefixo de todo pedido e resposta.
#[cfg(unix)]
const PREFIX: &str = "tidalgpui:";
/// Resposta a um comando aceito.
const OK_REPLY: &str = "ok";
/// Prefixo da resposta de status, antes do snapshot.
const NOW_REPLY: &str = "now ";
/// Nome do arquivo que guarda o lock da instância.
#[cfg(unix)]
const LOCK_FILE: &str = "instance.lock";
/// Nome do socket do canal de controle.
#[cfg(unix)]
const SOCKET_FILE: &str = "instance.sock";
/// Maior linha de pedido aceita; cabe um link de busca percent-encoded.
#[cfg(unix)]
const REQUEST_LIMIT: usize = 16 * 1024;
/// Tempo para um cliente enviar o pedido inteiro.
#[cfg(unix)]
const REQUEST_TIME: Duration = Duration::from_secs(1);
/// Tempo que um cliente espera pela resposta.
#[cfg(unix)]
const REPLY_TIME: Duration = Duration::from_secs(5);
/// Quanto uma segunda execução espera a instância em execução responder,
/// enquanto ela ainda pode estar iniciando.
#[cfg(unix)]
const ANSWER_WAIT: Duration = Duration::from_secs(3);

/// O que um cliente de controle pediu à instância em execução.
#[derive(Clone, PartialEq)]
pub enum ControlCommand {
    /// Traga a janela para a frente, criando-a se preciso.
    Show,
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    /// Milissegundos; valores negativos voltam.
    SeekBy(f64),
    /// Pontos percentuais; valores negativos baixam o volume.
    VolumeBy(f64),
    /// Percentual absoluto.
    SetVolume(f64),
    ToggleMute,
    ToggleShuffle,
    CycleRepeat,
    /// Define o shuffle explicitamente, evitando alternâncias perdidas.
    SetShuffle(bool),
    /// Define a repetição diretamente: `off`, `context` ou `track`.
    SetRepeat(String),
    /// Posição absoluta, em milissegundos.
    SeekTo(f64),
    /// Salva a faixa tocando na biblioteca, ou tira de lá.
    ToggleSaved,
    /// Toca uma URI `tidal:`: faixa, álbum, playlist, artista ou mix.
    PlayUri(String),
    /// Toca uma lista de faixas, na ordem (o `--play a,b` de outra
    /// execução): `play-tracks <id,id,…>`.
    PlayTracks(Vec<u64>),
    /// Busca na TIDAL e toca o melhor resultado: `<tipo> <palavras>`, com
    /// tipo `track`, `album`, `artist` ou `playlist`.
    PlaySearch(String),
    /// Abre a página de um link TIDAL (ou `tidaluna://` de plugin) recebido
    /// de fora e traz a janela para a frente.
    OpenLink(String),
}

/// O `Debug` nunca mostra o payload dos verbos: eles carregam texto digitado
/// pelo usuário (buscas e links), que não deve parar em log.
impl std::fmt::Debug for ControlCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Show => f.write_str("Show"),
            Self::PlayPause => f.write_str("PlayPause"),
            Self::Play => f.write_str("Play"),
            Self::Pause => f.write_str("Pause"),
            Self::Next => f.write_str("Next"),
            Self::Previous => f.write_str("Previous"),
            Self::SeekBy(ms) => write!(f, "SeekBy({ms})"),
            Self::VolumeBy(points) => write!(f, "VolumeBy({points})"),
            Self::SetVolume(points) => write!(f, "SetVolume({points})"),
            Self::ToggleMute => f.write_str("ToggleMute"),
            Self::ToggleShuffle => f.write_str("ToggleShuffle"),
            Self::CycleRepeat => f.write_str("CycleRepeat"),
            Self::SetShuffle(on) => write!(f, "SetShuffle({on})"),
            Self::SetRepeat(mode) => write!(f, "SetRepeat({mode})"),
            Self::SeekTo(ms) => write!(f, "SeekTo({ms})"),
            Self::ToggleSaved => f.write_str("ToggleSaved"),
            Self::PlayUri(_) => f.write_str("PlayUri(..)"),
            Self::PlayTracks(_) => f.write_str("PlayTracks(..)"),
            Self::PlaySearch(_) => f.write_str("PlaySearch(..)"),
            Self::OpenLink(_) => f.write_str("OpenLink(..)"),
        }
    }
}

/// O que a instância em execução respondeu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// O comando foi aceito.
    Ok,
    /// O snapshot de `nowplaying`.
    NowPlaying(String),
}

/// Um callback que acorda o laço de eventos do app.
type WakeFn = Arc<dyn Fn() + Send + Sync>;

/// Acorda o laço de eventos do app, de qualquer thread.
#[derive(Clone, Default)]
struct Waker {
    #[cfg_attr(not(unix), allow(dead_code))]
    callback: Arc<Mutex<Option<WakeFn>>>,
}

impl Waker {
    fn set(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self
            .callback
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(wake));
    }

    #[cfg(unix)]
    fn wake(&self) {
        let callback = self
            .callback
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(callback) = callback {
            callback();
        }
    }
}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Waker").finish_non_exhaustive()
    }
}

/// Marca este processo como a instância em execução até ser descartado.
#[derive(Debug)]
pub struct Guard {
    /// Fila preenchida pelos clientes de controle e drenada pelo app.
    pub commands: Receiver<ControlCommand>,
    /// Snapshot que responde aos pedidos de status.
    now: Arc<Mutex<String>>,
    /// Acorda o app quando um comando entra na fila.
    wake: Waker,
    /// O lock do slot; `None` quando a execução roda sem guarda.
    _lock: Option<std::fs::File>,
}

impl Guard {
    fn unguarded() -> Self {
        // O transmissor cai no fim da função: a fila fica vazia e desconectada.
        let (_tx, rx) = mpsc::channel();
        Self {
            commands: rx,
            now: Arc::new(Mutex::new(NOTHING_PLAYING.to_owned())),
            wake: Waker::default(),
            _lock: None,
        }
    }

    /// Atualiza o snapshot devolvido aos pedidos de status.
    pub fn now_playing(&self, snapshot: &str) {
        *self
            .now
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = snapshot.to_owned();
    }

    /// Registra o callback que acorda o laço de eventos do app.
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.wake.set(wake);
    }
}

/// Assume a instância única de `app` no perfil `profile`, ou entrega o pedido
/// de foco à instância que já roda e devolve `None`.
///
/// Perfis diferentes (`tidalgpui` e `tidalgpui-<profile>`) têm slots próprios
/// e coexistem. Segunda execução alguma cria listener: quem responde é a
/// primeira.
pub fn claim(app: &str, profile: &str) -> Option<Guard> {
    claim_in(&slot_dir(app, profile), app)
}

/// Envia um verbo (`show`, `next`, `nowplaying`, …) à instância em execução e
/// lê a resposta. `NotFound`/`ConnectionRefused` significam que nenhuma roda;
/// verbo desconhecido ou inválido vira `InvalidData` (o canal fecha sem
/// responder).
pub fn send(app: &str, profile: &str, request: &str) -> io::Result<Reply> {
    send_in(&slot_dir(app, profile), request)
}

/// Diretório do slot: `$XDG_RUNTIME_DIR/tidalgpui[-<perfil>]` no Linux. No
/// macOS usa o diretório temporário privado do usuário: um caminho em
/// Application Support sob um nome de usuário longo pode passar dos 104 bytes
/// que um socket Unix aceita. Sem runtime, cai no temporário.
fn slot_dir(app: &str, profile: &str) -> PathBuf {
    let name = slot_name(app, profile);

    #[cfg(target_os = "macos")]
    {
        std::env::temp_dir().join(name)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let project = directories::ProjectDirs::from("", "", &name);
        // O Flatpak dá a cada sandbox um runtime privado e compartilha só
        // este diretório entre as instâncias do app.
        #[cfg(target_os = "linux")]
        if let (Some(runtime), Some(id)) = (
            project
                .as_ref()
                .and_then(|project| project.runtime_dir())
                .and_then(Path::parent),
            std::env::var_os("FLATPAK_ID"),
        ) {
            return runtime.join("app").join(id);
        }
        match project.and_then(|project| project.runtime_dir().map(Path::to_path_buf)) {
            Some(dir) => dir,
            None => std::env::temp_dir().join(format!("{name}-instance")),
        }
    }
}

/// `tidalgpui` no perfil padrão, `tidalgpui-<profile>` num perfil nomeado.
fn slot_name(app: &str, profile: &str) -> String {
    let app = file_name_safe(app);
    let profile = profile.trim();
    if profile.is_empty() {
        app
    } else {
        format!("{app}-{}", file_name_safe(profile))
    }
}

/// Mantém letras ASCII, dígitos, `-`, `_` e `.`; o resto vira `_`. Também
/// impede que app/perfil escapem do diretório do slot.
fn file_name_safe(text: &str) -> String {
    let safe: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim_start_matches('.');
    if safe.is_empty() {
        "tidalgpui".to_owned()
    } else {
        safe.to_owned()
    }
}

/// Como [`claim`], num slot em `dir`: os testes de quem usa o crate isolam o
/// canal do runtime do usuário por aqui.
#[cfg(unix)]
pub fn claim_in(dir: &Path, app: &str) -> Option<Guard> {
    let lock = match lock(dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            hand_over(dir);
            return None;
        }
        Err(error) => {
            log::warn!("{app}: não foi possível travar a instância; rodando sem guarda: {error}");
            return Some(Guard::unguarded());
        }
    };

    let (tx, rx) = mpsc::channel();
    let now = Arc::new(Mutex::new(NOTHING_PLAYING.to_owned()));
    let wake = Waker::default();
    if let Err(error) = listen(dir, tx, Arc::clone(&now), wake.clone()) {
        // Sem listener, segurar o lock deixaria toda execução futura
        // esperando uma resposta que não vem: solta o lock e roda sem guarda.
        log::warn!("{app}: não foi possível escutar outras execuções; rodando sem guarda: {error}");
        return Some(Guard::unguarded());
    }

    Some(Guard {
        commands: rx,
        now,
        wake,
        _lock: Some(lock),
    })
}

/// Fora do Unix ainda não há canal (o Windows da referência usa porta de
/// loopback com token). A execução roda sem guarda em vez de duplicar uma API
/// sem transporte.
#[cfg(not(unix))]
pub fn claim_in(_dir: &Path, app: &str) -> Option<Guard> {
    log::warn!("{app}: instância única só está implementada no Unix; rodando sem guarda");
    Some(Guard::unguarded())
}

/// Toma o lock exclusivo do slot, ou devolve `None` quando outra execução o
/// tem. O diretório é `0700` e o arquivo do lock `0600` no Unix.
#[cfg(unix)]
fn lock(dir: &Path) -> io::Result<Option<File>> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join(LOCK_FILE))?;

    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Pede à instância em execução que venha para a frente, esperando enquanto
/// ela ainda pode estar iniciando.
#[cfg(unix)]
fn hand_over(dir: &Path) {
    let deadline = Instant::now() + ANSWER_WAIT;
    loop {
        match send_in(dir, "show") {
            Ok(_) => return,
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => return,
            Err(_) if Instant::now() >= deadline => {
                log::warn!("a instância em execução não respondeu ao pedido de foco");
                return;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

/// Escuta o socket do slot numa thread própria. Só o dono do lock chega
/// aqui, então um socket que já existe foi deixado por uma execução que
/// terminou: ele é substituído.
#[cfg(unix)]
fn listen(
    dir: &Path,
    commands: Sender<ControlCommand>,
    now: Arc<Mutex<String>>,
    wake: Waker,
) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join(SOCKET_FILE);
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }

    let listener = std::os::unix::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;

    std::thread::Builder::new()
        .name("desktop-platform-instance".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &commands, &now, &wake);
            }
        })
        .map(drop)
}

/// Atende um pedido por conexão até o listener fechar.
#[cfg(unix)]
fn serve(
    mut stream: std::os::unix::net::UnixStream,
    commands: &Sender<ControlCommand>,
    now: &Arc<Mutex<String>>,
    wake: &Waker,
) {
    // Cliente sem o prefixo não recebe nada.
    let Some(request) = receive(&mut stream) else {
        return;
    };
    if let Some(reply) = handle(&request, commands, now, wake) {
        let reply = reply.replace('\n', " ");
        let _ = stream.write_all(format!("{PREFIX}{reply}\n").as_bytes());
    }
}

/// Lê uma linha `tidalgpui:<verbo>`, com limites de tamanho e de tempo.
#[cfg(unix)]
fn receive(stream: &mut std::os::unix::net::UnixStream) -> Option<String> {
    stream.set_read_timeout(Some(REQUEST_TIME)).ok()?;

    let mut buffer = Vec::with_capacity(256);
    let mut reader = BufReader::new(stream.take(REQUEST_LIMIT as u64));
    reader.read_until(b'\n', &mut buffer).ok()?;
    if buffer.is_empty() || (buffer.len() >= REQUEST_LIMIT && !buffer.ends_with(b"\n")) {
        return None;
    }

    let line = std::str::from_utf8(&buffer).ok()?;
    line.trim_end_matches(['\r', '\n'])
        .strip_prefix(PREFIX)
        .map(str::to_owned)
}

/// Enfileira comandos para o app e acorda o laço de eventos; status é lido
/// do snapshot, então a thread do listener nunca toca o estado da aplicação.
#[cfg(unix)]
fn handle(
    request: &str,
    commands: &Sender<ControlCommand>,
    now: &Arc<Mutex<String>>,
    wake: &Waker,
) -> Option<String> {
    match parse(request)? {
        Request::Command(command) => {
            // Só o verbo: o endereço de um link nunca entra no log.
            let verb = request.split_whitespace().next().unwrap_or_default();
            log::info!("outra execução ou um comando de controle pediu {verb}");
            commands.send(command).ok()?;
            wake.wake();
            Some(OK_REPLY.to_owned())
        }
        Request::NowPlaying => {
            let snapshot = now
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            Some(format!("{NOW_REPLY}{snapshot}"))
        }
    }
}

/// Um pedido lido: um comando para o app, ou leitura que o listener responde
/// sozinho.
#[cfg(unix)]
enum Request {
    Command(ControlCommand),
    NowPlaying,
}

/// Lê um pedido já sem o prefixo do canal.
#[cfg(unix)]
fn parse(line: &str) -> Option<Request> {
    let line = line.trim_end();
    let (verb, argument) = match line.split_once(' ') {
        Some((verb, argument)) => (verb, Some(argument.trim())),
        None => (line, None),
    };

    let command = match (verb, argument) {
        ("show", None) => ControlCommand::Show,
        ("playpause", None) => ControlCommand::PlayPause,
        ("play", None) => ControlCommand::Play,
        ("pause", None) => ControlCommand::Pause,
        ("next", None) => ControlCommand::Next,
        ("previous", None) => ControlCommand::Previous,
        ("seek-by", Some(ms)) => ControlCommand::SeekBy(number(ms)?),
        ("seek-to", Some(ms)) => {
            let ms = number(ms)?;
            if ms < 0.0 {
                return None;
            }
            ControlCommand::SeekTo(ms)
        }
        ("volume-by", Some(delta)) => {
            let delta = number(delta)?;
            if !(-100.0..=100.0).contains(&delta) {
                return None;
            }
            ControlCommand::VolumeBy(delta)
        }
        ("volume-set", Some(volume)) => {
            let volume = number(volume)?;
            if !(0.0..=100.0).contains(&volume) {
                return None;
            }
            ControlCommand::SetVolume(volume)
        }
        ("mute", None) => ControlCommand::ToggleMute,
        ("shuffle", None) => ControlCommand::ToggleShuffle,
        ("shuffle-set", Some("on")) => ControlCommand::SetShuffle(true),
        ("shuffle-set", Some("off")) => ControlCommand::SetShuffle(false),
        ("repeat", None) => ControlCommand::CycleRepeat,
        // O modo é conferido explicitamente: um valor desconhecido não pode
        // virar `off` por acidente.
        ("repeat-set", Some("off")) => ControlCommand::SetRepeat("off".to_owned()),
        ("repeat-set", Some("context")) => ControlCommand::SetRepeat("context".to_owned()),
        ("repeat-set", Some("track")) => ControlCommand::SetRepeat("track".to_owned()),
        ("save-toggle", None) => ControlCommand::ToggleSaved,
        ("play-uri", Some(uri)) => ControlCommand::PlayUri(tidal_uri(uri)?),
        ("play-tracks", Some(ids)) => ControlCommand::PlayTracks(
            ids.split(',')
                .map(|id| id.parse().ok())
                .collect::<Option<Vec<u64>>>()?,
        ),
        ("play-search", Some(argument)) => {
            let (kind, query) = argument.split_once(' ')?;
            if !matches!(kind, "track" | "album" | "artist" | "playlist") {
                return None;
            }
            ControlCommand::PlaySearch(format!("{kind} {}", search_text(query)?))
        }
        ("open-link", Some(link)) => ControlCommand::OpenLink(open_link(link)?),
        ("nowplaying", None) => return Some(Request::NowPlaying),
        _ => return None,
    };
    Some(Request::Command(command))
}

#[cfg(unix)]
fn number(text: &str) -> Option<f64> {
    let value: f64 = text.parse().ok()?;
    value.is_finite().then_some(value)
}

/// Valida esquema, tamanho e caracteres de uma URI TIDAL canônica recebida
/// pelo canal. Ids de recurso têm no máximo 64 caracteres `[A-Za-z0-9-]`;
/// buscas carregam texto percent-encoded e só obedecem ao limite total.
#[cfg(unix)]
fn tidal_uri(text: &str) -> Option<String> {
    let shaped = text.starts_with("tidal:")
        && text.len() <= 128
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.' | '%' | '+'));
    if !shaped {
        return None;
    }

    let (kind, id) = text.strip_prefix("tidal:")?.split_once(':')?;
    let kind_shaped =
        !kind.is_empty() && kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !kind_shaped || id.is_empty() {
        return None;
    }
    if kind.eq_ignore_ascii_case("search") {
        return Some(text.to_owned());
    }

    let id_shaped = id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    id_shaped.then(|| text.to_owned())
}

/// Palavras de busca: não vazias, até 200 caracteres, sem controles.
#[cfg(unix)]
fn search_text(text: &str) -> Option<String> {
    let text = text.trim();
    let shaped =
        !text.is_empty() && text.chars().count() <= 200 && !text.chars().any(char::is_control);
    shaped.then(|| text.to_owned())
}

/// Link vindo de fora (TIDAL ou `tidaluna://` de plugin): não vazio, até 2048
/// bytes, sem espaços nem caracteres de controle. A canonicalização TIDAL é do
/// app; este crate só protege a fronteira.
#[cfg(unix)]
fn open_link(text: &str) -> Option<String> {
    let text = text.trim();
    let shaped = !text.is_empty()
        && text.len() <= 2048
        && !text.chars().any(|c| c.is_control() || c.is_whitespace());
    shaped.then(|| text.to_owned())
}

/// Como [`send`], para o slot em `dir`.
pub fn send_in(dir: &Path, request: &str) -> io::Result<Reply> {
    if request.contains('\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "um pedido é uma linha",
        ));
    }
    reply(&exchange(dir, request)?)
}

/// Converte a linha de resposta, já sem o prefixo do canal.
fn reply(line: &str) -> io::Result<Reply> {
    if line == OK_REPLY {
        Ok(Reply::Ok)
    } else if let Some(snapshot) = line.strip_prefix(NOW_REPLY) {
        Ok(Reply::NowPlaying(snapshot.to_owned()))
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a instância em execução respondeu algo inesperado",
        ))
    }
}

/// Conecta ao socket do slot e troca um pedido por uma resposta.
#[cfg(unix)]
fn exchange(dir: &Path, request: &str) -> io::Result<String> {
    let mut stream = std::os::unix::net::UnixStream::connect(dir.join(SOCKET_FILE))?;
    stream.set_read_timeout(Some(REPLY_TIME))?;
    stream.set_write_timeout(Some(REPLY_TIME))?;
    stream.write_all(format!("{PREFIX}{request}\n").as_bytes())?;

    // A resposta é uma linha, então a conexão fecha.
    let mut buffer = String::new();
    stream
        .take(REQUEST_LIMIT as u64)
        .read_to_string(&mut buffer)?;
    let line = buffer.lines().next().unwrap_or_default();
    match line.strip_prefix(PREFIX) {
        Some(reply) => Ok(reply.to_owned()),
        None => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "o canal não é do TidalGPUI",
        )),
    }
}

#[cfg(not(unix))]
fn exchange(_dir: &Path, _request: &str) -> io::Result<String> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a instância única só está implementada no Unix",
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Duration;

    /// Um slot num diretório descartável, fora do runtime do usuário.
    fn test_slot(name: &str) -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().expect("diretório temporário");
        // Nome curto: um caminho de socket Unix tem ~104 bytes no macOS.
        let dir = temp.path().join(format!("gp-{name}"));
        (temp, dir)
    }

    fn unique_app(tag: &str) -> String {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        format!(
            "tidalgpui-test-{}-{tag}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )
    }

    fn command(line: &str) -> Option<ControlCommand> {
        match parse(line) {
            Some(Request::Command(command)) => Some(command),
            _ => None,
        }
    }

    /// A primeira instância fica com o slot; a segunda entrega o pedido de
    /// foco e não inicia.
    #[test]
    fn second_claim_hands_over_and_show_focusses_first() {
        // #given
        let (_temp, dir) = test_slot("handoff");
        let first = claim_in(&dir, "tidalgpui-test").expect("a primeira assume o slot");

        // #when
        let second = claim_in(&dir, "tidalgpui-test");

        // #then
        assert!(second.is_none(), "a segunda entrega o pedido e não inicia");
        assert_eq!(
            first.commands.recv_timeout(Duration::from_secs(2)),
            Ok(ControlCommand::Show)
        );
    }

    /// Texto livre é validado na fronteira e some sem resposta.
    #[test]
    fn verbs_validate_at_boundary() {
        // #given
        let (_temp, dir) = test_slot("boundary");
        let guard = claim_in(&dir, "tidalgpui-test").expect("slot livre");
        let long_uri = format!("tidal:search:{}", "a".repeat(129 - "tidal:search:".len()));
        let long_search = format!("play-search track {}", "a".repeat(201));
        let bad_id = "play-uri tidal:track:bad*id".to_owned();
        let long_link = format!("open-link {}", "x".repeat(2049));
        let unknown = "frobnicate".to_owned();

        // #when
        for verb in [&long_uri, &long_search, &bad_id, &long_link, &unknown] {
            assert!(
                send_in(&dir, verb).is_err(),
                "o verbo '{}' deveria ser descartado",
                verb.split_whitespace().next().unwrap_or_default()
            );
        }

        // #then: nada entrou na fila; um verbo conhecido ainda funciona.
        assert_eq!(
            guard.commands.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        );
        assert_eq!(send_in(&dir, "next").unwrap(), Reply::Ok);
        assert_eq!(
            guard.commands.recv_timeout(Duration::from_secs(2)).unwrap(),
            ControlCommand::Next
        );
    }

    /// O listener enfileira o comando e acorda o app; status não acorda.
    #[test]
    fn guard_queues_and_wakes() {
        // #given
        let (_temp, dir) = test_slot("wake");
        let guard = claim_in(&dir, "tidalgpui-test").expect("slot livre");
        let wakes = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&wakes);
        guard.set_waker(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });

        // #when
        assert_eq!(send_in(&dir, "playpause").unwrap(), Reply::Ok);
        assert_eq!(send_in(&dir, "seek-by 1500").unwrap(), Reply::Ok);
        let status = send_in(&dir, "nowplaying").unwrap();

        // #then
        assert_eq!(
            guard.commands.recv_timeout(Duration::from_secs(2)).unwrap(),
            ControlCommand::PlayPause
        );
        assert_eq!(
            guard.commands.recv_timeout(Duration::from_secs(2)).unwrap(),
            ControlCommand::SeekBy(1500.0)
        );
        assert_eq!(status, Reply::NowPlaying(NOTHING_PLAYING.to_owned()));
        assert_eq!(wakes.load(Ordering::SeqCst), 2, "cada comando acorda o app");
    }

    /// Perfis diferentes têm nomes de slot diferentes e coexistem.
    #[test]
    fn profile_slot_names() {
        // #given
        let app = unique_app("profiles");

        // #when
        let one = claim(&app, "one").expect("o primeiro perfil assume o slot");
        let two = claim(&app, "two").expect("outro perfil roda ao lado");
        let default = claim(&app, "").expect("o perfil padrão também");

        // #then
        assert!(
            claim(&app, "one").is_none(),
            "o mesmo perfil já está em execução"
        );
        assert_ne!(slot_dir(&app, "one"), slot_dir(&app, "two"));
        assert_eq!(slot_name(&app, "one"), format!("{app}-one"));
        assert_eq!(slot_name(&app, ""), app);
        drop((one, two, default));
        for profile in ["one", "two", ""] {
            let _ = std::fs::remove_dir_all(slot_dir(&app, profile));
        }
    }

    /// `nowplaying` devolve o snapshot publicado, atualizado pelo app.
    #[test]
    fn status_returns_now_snapshot() {
        // #given
        let (_temp, dir) = test_slot("status");
        let guard = claim_in(&dir, "tidalgpui-test").expect("slot livre");
        assert_eq!(
            send_in(&dir, "nowplaying").unwrap(),
            Reply::NowPlaying(NOTHING_PLAYING.to_owned())
        );

        // #when
        guard.now_playing("playing\tGo\tThe Band");

        // #then
        assert_eq!(
            send_in(&dir, "nowplaying").unwrap(),
            Reply::NowPlaying("playing\tGo\tThe Band".to_owned())
        );
    }

    #[test]
    fn parses_every_control_verb() {
        // #given / #when / #then
        assert_eq!(command("show\n"), Some(ControlCommand::Show));
        assert_eq!(command("playpause"), Some(ControlCommand::PlayPause));
        assert_eq!(command("play"), Some(ControlCommand::Play));
        assert_eq!(command("pause"), Some(ControlCommand::Pause));
        assert_eq!(command("next"), Some(ControlCommand::Next));
        assert_eq!(command("previous"), Some(ControlCommand::Previous));
        assert_eq!(
            command("seek-by -10000"),
            Some(ControlCommand::SeekBy(-10_000.0))
        );
        assert_eq!(command("volume-by +5"), Some(ControlCommand::VolumeBy(5.0)));
        assert_eq!(
            command("volume-set 40"),
            Some(ControlCommand::SetVolume(40.0))
        );
        assert_eq!(command("mute"), Some(ControlCommand::ToggleMute));
        assert_eq!(command("shuffle"), Some(ControlCommand::ToggleShuffle));
        assert_eq!(command("repeat"), Some(ControlCommand::CycleRepeat));
        assert_eq!(
            command("shuffle-set on"),
            Some(ControlCommand::SetShuffle(true))
        );
        assert_eq!(
            command("shuffle-set off"),
            Some(ControlCommand::SetShuffle(false))
        );
        assert_eq!(
            command("repeat-set track"),
            Some(ControlCommand::SetRepeat("track".to_owned()))
        );
        assert_eq!(
            command("repeat-set context"),
            Some(ControlCommand::SetRepeat("context".to_owned()))
        );
        assert_eq!(
            command("repeat-set off"),
            Some(ControlCommand::SetRepeat("off".to_owned()))
        );
        assert_eq!(
            command("seek-to 90000"),
            Some(ControlCommand::SeekTo(90_000.0))
        );
        assert_eq!(command("save-toggle"), Some(ControlCommand::ToggleSaved));
        assert_eq!(
            command("play-uri tidal:playlist:0e5f6c2a-1b2c-4d3e-9f40-123456789abc"),
            Some(ControlCommand::PlayUri(
                "tidal:playlist:0e5f6c2a-1b2c-4d3e-9f40-123456789abc".to_owned()
            ))
        );
        assert_eq!(
            command("play-tracks 77646168,1"),
            Some(ControlCommand::PlayTracks(vec![77_646_168, 1]))
        );
        assert_eq!(
            command("play-search track danza rota soda stereo"),
            Some(ControlCommand::PlaySearch(
                "track danza rota soda stereo".to_owned()
            ))
        );
        // O crate não canonicaliza links (não conhece a TIDAL): guarda o
        // texto validado e o app decide o que abrir.
        assert_eq!(
            command("open-link https://tidal.com/browse/album/77646168?u"),
            Some(ControlCommand::OpenLink(
                "https://tidal.com/browse/album/77646168?u".to_owned()
            ))
        );
        assert!(matches!(parse("nowplaying"), Some(Request::NowPlaying)));
        assert!(parse("devices").is_none());
    }

    #[test]
    fn rejects_lines_that_are_not_ours() {
        assert!(parse("GET / HTTP/1.1").is_none());
        assert!(parse("frobnicate").is_none());
        assert!(parse("seek-by soon").is_none());
        assert!(parse("volume-set 999").is_none());
        assert!(parse("next please").is_none());
        assert!(parse("").is_none());
    }

    /// Argumentos de texto livre são validados antes de chegar ao app.
    #[test]
    fn refuses_arguments_that_are_not_shaped_like_tidals_own() {
        // #given / #when / #then
        assert!(command("play-uri http://example.com/pwn").is_none());
        assert!(command("play-uri tidal:track:a b").is_none());
        assert!(command("play-uri other:track:abc").is_none());
        assert!(command("play-uri ../../etc/passwd").is_none());
        assert!(command("play-uri").is_none());
        assert!(command("play-tracks").is_none());
        assert!(command("play-tracks 1,x").is_none());
        assert!(command("play-tracks 1,,2").is_none());
        assert!(command(&format!("play-uri tidal:{}", "x".repeat(200))).is_none());
        assert!(command(&format!("play-uri tidal:track:{}", "x".repeat(65))).is_none());
        assert!(command("play-search track").is_none());
        assert!(command("play-search song danza rota").is_none());
        assert!(command("play-search track \u{7}bell").is_none());
        assert!(command(&format!("play-search track {}", "a".repeat(201))).is_none());
        assert!(command("repeat-set sometimes").is_none());
        assert!(command("shuffle-set maybe").is_none());
        assert!(command("seek-to -1").is_none());
        assert!(command("seek-by NaN").is_none());
        assert!(command("volume-by 999").is_none());
        assert!(command("open-link").is_none());
        assert!(command(&format!("open-link tidal:{}", "x".repeat(2049))).is_none());
        assert!(command("open-link tidal:track:a b").is_none());
    }

    /// `tidaluna://` (o esquema de plugin) usa a regra de link ≤ 2048.
    #[test]
    fn open_link_carries_plugin_links_within_their_limit() {
        let callback = "tidaLuna://login-callback?code=abc&state=xyz";
        assert_eq!(
            command(&format!("open-link {callback}")),
            Some(ControlCommand::OpenLink(callback.to_owned()))
        );
        let long = format!("open-link tidaluna://x?code={}", "a".repeat(4096));
        assert!(command(&long).is_none());
    }
}
