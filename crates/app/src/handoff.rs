//! A ponte entre a instância única (`desktop-platform`) e o app: o que uma
//! segunda execução, um link `tidal://` ou um cliente de controle pediram
//! chega ao [`Player`] e ao [`Router`], e o que o player toca volta como
//! snapshot para o verbo `nowplaying`.
//!
//! A thread do listener só enfileira (nunca toca o estado do app). Aqui, uma
//! tarefa do primeiro plano drena a fila: o listener acorda a tarefa por um
//! canal de capacidade 1 (acordes seguidos coalescem), então o verbo é
//! aplicado no mesmo instante, sem relógio a rodar à toa. A tarefa drena uma
//! vez antes de dormir, para o que entrou na fila antes de o acordador existir.
//!
//! Payloads de verbos (links, buscas) são texto do usuário: nada deles vai
//! para o log, só o nome do verbo.

use std::rc::Rc;

use desktop_platform::instance::{ControlCommand, Guard, NOTHING_PLAYING};
use desktop_platform::paths::AppDirs;
use gpui_kit::{AnyWindowHandle, App, Entity, Subscription, Task};
use tidalgpui_engine::RepeatMode;
use tidalgpui_model::TrackId;

use crate::player::{PlayContext, Player, PlayerState};
use crate::router::{Route, Router, parse_tidal_uri};
use crate::settings::Settings;
use crate::shell::WindowSlot;

/// Mantém viva a tarefa que drena a fila e o observador do snapshot; soltar
/// o `Handoff` solta também o lock da instância única.
pub struct Handoff {
    _drain: Task<()>,
    _publish: Subscription,
}

/// Tudo o que um verbo pode alcançar.
struct Remote {
    guard: Guard,
    player: Entity<Player>,
    settings: Entity<Settings>,
    dirs: Option<AppDirs>,
    router: Entity<Router>,
    window: WindowSlot,
}

/// O que o handoff precisa além da guarda: entidade e dirs viajam juntos
/// para a assinatura não crescer a cada fio novo.
pub struct HandoffDeps {
    pub player: Entity<Player>,
    pub settings: Entity<Settings>,
    pub dirs: Option<AppDirs>,
    pub router: Entity<Router>,
    pub window: WindowSlot,
}

/// Liga a instância única ao app: drena os verbos para `player`/`router` e
/// publica o snapshot do player. `startup_link` é o link recebido na própria
/// linha de comando da primeira execução (abre a página, como um segundo
/// `open-link` faria).
pub fn attach(
    guard: Guard,
    deps: HandoffDeps,
    startup_link: Option<String>,
    cx: &mut App,
) -> Handoff {
    let (wake_tx, wake_rx) = async_channel::bounded::<()>(1);
    guard.set_waker(move || {
        let _ = wake_tx.try_send(());
    });
    let remote = Rc::new(Remote {
        guard,
        player: deps.player.clone(),
        settings: deps.settings,
        dirs: deps.dirs,
        router: deps.router,
        window: deps.window,
    });

    remote.publish(cx);
    let publisher = Rc::clone(&remote);
    let observe_player = Rc::clone(&remote).player.clone();
    let publish = cx.observe(&observe_player, move |_, cx| publisher.publish(cx));

    if let Some(link) = startup_link {
        remote.open_link(&link, cx);
    }
    let drain = cx.spawn(async move |cx| {
        loop {
            while let Ok(command) = remote.guard.commands.try_recv() {
                remote.apply(command, cx);
            }
            if wake_rx.recv().await.is_err() {
                break;
            }
        }
    });
    Handoff {
        _drain: drain,
        _publish: publish,
    }
}

impl Remote {
    fn publish(&self, cx: &App) {
        self.guard.now_playing(&snapshot(self.player.read(cx)));
    }

    fn apply(&self, command: ControlCommand, cx: &mut gpui_kit::AsyncApp) {
        cx.update(|cx| self.apply_now(command, cx));
    }

    fn apply_now(&self, command: ControlCommand, cx: &mut App) {
        // Só o nome do verbo vai ao log; `Debug` já esconde os payloads.
        log::debug!("verbo de controle: {command:?}");
        match command {
            ControlCommand::Show => self.show(cx),
            ControlCommand::PlayPause => self.player.update(cx, |p, cx| p.toggle(cx)),
            ControlCommand::Play => self.player.update(cx, |p, cx| p.resume(cx)),
            ControlCommand::Pause => self.player.update(cx, |p, cx| p.pause(cx)),
            ControlCommand::Next => self.player.update(cx, |p, cx| p.next(cx)),
            ControlCommand::Previous => self.player.update(cx, |p, cx| p.prev(cx)),
            ControlCommand::SeekBy(ms) => self.player.update(cx, |p, cx| {
                if matches!(p.state(), PlayerState::Playing { .. }) {
                    p.seek((p.position_secs() + ms / 1000.0).max(0.0), cx);
                }
            }),
            ControlCommand::SeekTo(ms) => self.player.update(cx, |p, cx| {
                if matches!(p.state(), PlayerState::Playing { .. }) {
                    p.seek((ms / 1000.0).max(0.0), cx);
                }
            }),
            ControlCommand::VolumeBy(points) => self.player.update(cx, |p, cx| {
                p.volume(p.volume_level() + (points / 100.0) as f32, cx);
            }),
            ControlCommand::SetVolume(points) => {
                self.player
                    .update(cx, |p, cx| p.volume((points / 100.0) as f32, cx));
            }
            ControlCommand::ToggleMute => self.toggle_mute(cx),
            ControlCommand::ToggleShuffle => self.player.update(cx, |p, cx| {
                p.set_shuffle(!p.shuffle(), cx);
            }),
            ControlCommand::SetShuffle(on) => self.player.update(cx, |p, cx| p.set_shuffle(on, cx)),
            ControlCommand::CycleRepeat => self.player.update(cx, |p, cx| {
                let next = match p.repeat() {
                    RepeatMode::Off => RepeatMode::Context,
                    RepeatMode::Context => RepeatMode::Track,
                    RepeatMode::Track => RepeatMode::Off,
                };
                p.set_repeat(next, cx);
            }),
            ControlCommand::SetRepeat(mode) => {
                let repeat = match mode.as_str() {
                    "off" => RepeatMode::Off,
                    "context" => RepeatMode::Context,
                    "track" => RepeatMode::Track,
                    _ => return,
                };
                self.player.update(cx, |p, cx| p.set_repeat(repeat, cx));
            }
            // Salvar na biblioteca ainda não existe no app (F6): o verbo é
            // aceito pelo canal e nada acontece.
            ControlCommand::ToggleSaved => {}
            ControlCommand::PlayUri(uri) => self.play_uri(&uri, cx),
            ControlCommand::PlayTracks(ids) => {
                let ids: Vec<TrackId> = ids.into_iter().map(TrackId).collect();
                self.player.update(cx, |p, cx| p.play_ids(&ids, cx));
            }
            ControlCommand::PlaySearch(argument) => self.play_search(&argument, cx),
            ControlCommand::OpenLink(link) => self.open_link(&link, cx),
        }
    }

    /// Traz a janela para a frente. Num compositor Wayland o pedido de
    /// ativação pode virar só um aviso de atenção: a decisão é dele.
    fn show(&self, cx: &mut App) {
        raise(self.window.get(), cx);
    }

    /// O mesmo mudo da barra: um caminho só, que lembra o volume de antes.
    fn toggle_mute(&self, cx: &mut App) {
        self.player.update(cx, |player, cx| player.toggle_mute(cx));
        // Igual à barra e aos atalhos: o mudo persiste para reabrir mutado.
        let before = self.player.read(cx).volume_before_mute();
        let dirs = self.dirs.clone();
        self.settings.update(cx, |settings, _| {
            let _ = settings.set_volume_before_mute(before, dirs.as_ref());
        });
    }

    /// `tidal:<tipo>:<id>` canônico: faixa toca; álbum/playlist/artista/mix
    /// tocam o contexto inteiro; busca abre a rota.
    fn play_uri(&self, uri: &str, cx: &mut App) {
        if let Some(id) = uri.strip_prefix("tidal:track:") {
            if let Ok(id) = id.parse::<u64>() {
                self.player
                    .update(cx, |p, cx| p.play_ids(&[TrackId(id)], cx));
            }
            return;
        }
        let context = match parse_tidal_uri(uri) {
            Some(Route::Album(id)) => PlayContext::Album(id),
            Some(Route::Playlist(id)) => PlayContext::Playlist(id),
            Some(Route::Artist(id)) => PlayContext::Artist(id),
            Some(Route::Mix(id)) => PlayContext::Mix(id),
            Some(route @ Route::Search { .. }) => {
                self.router.update(cx, |router, cx| router.open(route, cx));
                self.show(cx);
                return;
            }
            _ => {
                log::warn!("play-uri: a URI não é tocável");
                return;
            }
        };
        self.player
            .update(cx, |p, cx| p.play_page_context(context, cx));
    }

    /// `"<tipo> <palavras>"`: abre a busca com as palavras. O tipo já foi
    /// validado na fronteira; a página de busca mostra todos os tipos.
    fn play_search(&self, argument: &str, cx: &mut App) {
        let Some((_kind, query)) = argument.split_once(' ') else {
            return;
        };
        let query = query.trim();
        if query.is_empty() {
            return;
        }
        let route = Route::Search {
            query: query.to_owned(),
        };
        self.router.update(cx, |router, cx| router.open(route, cx));
        self.show(cx);
    }

    /// Link vindo de fora: a página do TIDAL abre e a janela vem para a
    /// frente. Link de faixa não tem página (só traz a janela); `tidaluna://`
    /// é de plugin e o app não os tem.
    fn open_link(&self, link: &str, cx: &mut App) {
        match parse_tidal_uri(link) {
            Some(route) => self.router.update(cx, |router, cx| router.open(route, cx)),
            None => log::info!("link sem página para abrir"),
        }
        self.show(cx);
    }
}

/// Traz a janela para a frente (o `Show` do handoff e o `Raise` do MPRIS).
pub(crate) fn raise(window: AnyWindowHandle, cx: &mut App) {
    cx.activate(true);
    let _ = window.update(cx, |_, window, _| window.activate_window());
}

/// `--play <id[,id...]>`: os ids de faixa para tocar — argumento de
/// desenvolvimento, lido sem clap, sem validação além do parse; o que não
/// parseia é ignorado. A primeira execução e a segunda leem por aqui.
pub fn play_ids_from_args(args: &[String]) -> Vec<TrackId> {
    let mut ids = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let value = if arg == "--play" {
            rest.next().map(String::as_str)
        } else {
            arg.strip_prefix("--play=")
        };
        if let Some(value) = value {
            ids.extend(
                value
                    .split(',')
                    .filter_map(|part| part.trim().parse().ok())
                    .map(TrackId),
            );
        }
    }
    ids
}

/// O pedido que uma segunda execução entrega à primeira, derivado dos
/// argumentos: `--play <ids>` toca as faixas (um verbo só: cada `play-uri`
/// substituiria a anterior); um link `tidal:`, `tidal://`, `tidaluna://` ou do
/// site do TIDAL abre a página. `None` quando só há o pedido de foco, que a
/// própria instância única já enviou.
pub fn request_from_args(args: &[String]) -> Option<String> {
    match play_ids_from_args(args).as_slice() {
        [] => startup_link(args).map(|link| format!("open-link {link}")),
        [id] => Some(format!("play-uri tidal:track:{}", id.0)),
        ids => {
            let ids: Vec<String> = ids.iter().map(|id| id.0.to_string()).collect();
            Some(format!("play-tracks {}", ids.join(",")))
        }
    }
}

/// O primeiro argumento posicional que é um link para o app, para a primeira
/// execução abrir a página.
pub fn startup_link(args: &[String]) -> Option<String> {
    args.iter()
        .find_map(|arg| link_from_arg(arg))
        .map(str::to_owned)
}

fn link_from_arg(arg: &str) -> Option<&str> {
    let lower = arg.to_ascii_lowercase();
    let is_link = lower.starts_with("tidal:")
        || lower.starts_with("tidaluna://")
        || parse_tidal_uri(arg).is_some();
    is_link.then_some(arg)
}

/// A linha do verbo `nowplaying`: tab-separada, na ordem da referência
/// (`estado, título, artistas, álbum, posição_ms, duração_ms, volume, shuffle,
/// repeat, capa, salva, dispositivo`) ou `stopped`. Álbum, capa e dispositivo
/// ainda não existem no player (vão vazios) e `salva` é `unknown` até a
/// biblioteca (F6).
fn snapshot(player: &Player) -> String {
    let Some((title, artists)) = player.now_playing() else {
        return NOTHING_PLAYING.to_owned();
    };
    let (state, duration_secs) = match player.state() {
        PlayerState::Playing {
            paused,
            duration_secs,
            ..
        } => (if *paused { "paused" } else { "playing" }, *duration_secs),
        PlayerState::Loading { .. } => ("playing", 0),
        PlayerState::Idle | PlayerState::Notice(_) => return NOTHING_PLAYING.to_owned(),
    };
    let repeat = match player.repeat() {
        RepeatMode::Off => "off",
        RepeatMode::Context => "context",
        RepeatMode::Track => "track",
    };
    format!(
        "{state}\t{}\t{}\t\t{}\t{}\t{}\t{}\t{repeat}\t\tunknown\t",
        clean(title),
        clean(artists),
        (player.position_secs() * 1000.0) as u64,
        u64::from(duration_secs) * 1000,
        (player.volume_level() * 100.0).round() as u32,
        if player.shuffle() { "on" } else { "off" },
    )
}

/// Tabs separam os campos: um tab dentro de um título deslocaria o resto.
fn clean(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

#[cfg(test)]
mod tests;
