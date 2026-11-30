//! A bandeja do sistema no Linux (StatusNotifierItem): o ícone, o menu
//! Show / Play-Pause / Next / Previous / Quit, e o fechar-esconde.
//!
//! O protocolo é falado direto com o zbus (D-Bus puro Rust, sem libdbus e sem
//! crate de bandeja): `org.kde.StatusNotifierItem` para o ícone e
//! `com.canonical.dbusmenu` para o menu, registrados no
//! `org.kde.StatusNotifierWatcher`. Escolha: a `ksni` traria o mesmo zbus mas
//! também o pânico de bus morta no exit (ksni 0.3) que a referência contorna
//! com `mem::forget`; escrevendo as duas interfaces aqui não há destrutor de
//! terceiros para blindar.
//!
//! O servidor mora numa thread própria, fora da thread do GPUI (como o MPRIS):
//!
//! - **app → bandeja**: o observador do [`Player`] guarda "está tocando" num
//!   átomo e acorda a thread, que emite a troca do rótulo Play/Pause;
//! - **bandeja → app**: o clique vira um [`Request`] num canal; uma tarefa do
//!   primeiro plano o drena e o [`resolve`] decide o que fazer — as mesmas
//!   [`Action`]s do MPRIS (`Raise` é o mesmo foco do `Show` do handoff, `Quit`
//!   o `cx.quit()` que grava a sessão de fila e manda o play report).
//!
//! "A bandeja está à vista" só vale com o watcher ACEITANDO o registro e um
//! host presente (`IsStatusNotifierHostRegistered`): é isso que autoriza o
//! fechar-esconde. A thread reconfere a cada [`RECHECK`] (watcher que
//! reinicia, host que aparece depois) e se registra de novo.
//!
//! Exit: a thread nunca bloqueia o app (nada espera por ela; é solta sem
//! `join`), e uma bus morta só faz as chamadas dela falharem — o zbus não
//! entra em pânico no destrutor da conexão, então a defesa do `tray_exit` da
//! referência (esquecer o handle) não tem o que blindar aqui.
//!
//! O GPUI não sabe esconder uma janela (só minimizar), então "esconder" é
//! minimizar: o app segue no painel de tarefas, e a bandeja o traz de volta.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use gpui_kit::{App, Entity, Subscription, Task, Window};
use zbus::zvariant::{ObjectPath, OwnedValue, Structure, Value};

use crate::i18n;
use crate::messages;
use crate::mpris::{Action, perform};
use crate::player::{Player, PlayerState};
use crate::shell::WindowSlot;

const BUS_PREFIX: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const MENU_IFACE: &str = "com.canonical.dbusmenu";
const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
/// De quanto em quanto a thread confere se o watcher ainda nos tem.
const RECHECK: Duration = Duration::from_secs(5);
/// O lado do ícone desenhado (px); o host escala.
const ICON_SIZE: i32 = 48;

/// O id do separador antes do "Quit" no dbusmenu (a raiz é 0).
pub(crate) const SEPARATOR_ID: i32 = 6;

// --- a camada pura ----------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Show,
    PlayPause,
    Next,
    Previous,
    Quit,
}

impl Item {
    /// O id do item no dbusmenu (a raiz é 0; o separador, [`SEPARATOR_ID`]).
    pub(crate) fn id(self) -> i32 {
        match self {
            Item::Show => 1,
            Item::PlayPause => 2,
            Item::Next => 3,
            Item::Previous => 4,
            Item::Quit => 5,
        }
    }

    pub(crate) fn from_id(id: i32) -> Option<Item> {
        [
            Item::Show,
            Item::PlayPause,
            Item::Next,
            Item::Previous,
            Item::Quit,
        ]
        .into_iter()
        .find(|item| item.id() == id)
    }

    /// O rótulo; só o play/pause muda com o player.
    pub(crate) fn label(self, playing: bool) -> &'static str {
        match self {
            Item::Show => messages::SHOW_APP.text(),
            Item::PlayPause if playing => messages::PAUSE.text(),
            Item::PlayPause => messages::PLAY.text(),
            Item::Next => messages::NEXT.text(),
            Item::Previous => messages::PREVIOUS.text(),
            Item::Quit => messages::QUIT.text(),
        }
    }

    /// O que o item pede: as mesmas ações do MPRIS.
    pub(crate) fn action(self) -> Action {
        match self {
            Item::Show => Action::Raise,
            Item::PlayPause => Action::Toggle,
            Item::Next => Action::Next,
            Item::Previous => Action::Previous,
            Item::Quit => Action::Quit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Item(Item),
    Separator,
}

/// O menu, de cima para baixo.
pub(crate) fn entries() -> Vec<Entry> {
    vec![
        Entry::Item(Item::Show),
        Entry::Item(Item::PlayPause),
        Entry::Item(Item::Next),
        Entry::Item(Item::Previous),
        Entry::Separator,
        Entry::Item(Item::Quit),
    ]
}

/// O que a bandeja pediu ao app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Menu(Item),
    /// O clique no ícone: alterna a janela.
    Activate,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Do {
    Act(Action),
    /// Esconde a janela (minimiza).
    Hide,
}

/// Decide o que fazer com `request`; `window_active` é a janela em foco
/// agora (clicar no ícone com ela à frente a esconde, senão a traz).
pub(crate) fn resolve(request: Request, window_active: bool) -> Do {
    match request {
        Request::Menu(item) => Do::Act(item.action()),
        Request::Activate if window_active => Do::Hide,
        Request::Activate => Do::Act(Action::Raise),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Close {
    Hide,
    Quit,
}

/// O que fechar a janela faz: esconde se a bandeja está de fato à vista ou
/// o usuário pediu que fechar continue tocando, senão sai (esconder sem
/// bandeja e sem o pedido deixaria o app invisível e sem volta).
pub(crate) fn on_close(tray_shown: bool, keep_playing: bool) -> Close {
    if tray_shown || keep_playing {
        Close::Hide
    } else {
        Close::Quit
    }
}

/// O ícone ARGB32 (bytes A,R,G,B, ordem de rede do SNI): um disco ciano com
/// o triângulo de play preto. Desenhado aqui — o app não embarca um ícone.
fn icon_pixmap(size: i32) -> (i32, i32, Vec<u8>) {
    let n = size as f32;
    let centre = (n - 1.0) / 2.0;
    let radius = n / 2.0 - 0.5;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32, y as f32);
            let (dx, dy) = (px - centre, py - centre);
            let pixel = if dx * dx + dy * dy > radius * radius {
                [0, 0, 0, 0]
            } else if px >= 0.38 * n && (py - 0.5 * n).abs() <= (0.74 * n - px) * 0.61 {
                [255, 0, 0, 0]
            } else {
                [255, 0, 255, 255]
            };
            data.extend_from_slice(&pixel);
        }
    }
    (size, size, data)
}

// --- o servidor D-Bus -------------------------------------------------------

/// O que a thread do servidor e as interfaces compartilham.
struct Live {
    playing: AtomicBool,
    /// Sobe a cada troca de rótulo (a revisão do layout do dbusmenu).
    revision: AtomicU32,
}

#[derive(Clone)]
struct Inbox {
    live: Arc<Live>,
    requests: async_channel::Sender<Request>,
}

impl Inbox {
    fn push(&self, request: Request) {
        if self.requests.try_send(request).is_err() {
            log::debug!("tray: fila de pedidos cheia ou fechada");
        }
    }
}

type Pixmap = (i32, i32, Vec<u8>);
type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn owned<'a, T: Into<Value<'a>>>(value: T) -> OwnedValue {
    OwnedValue::try_from(value.into()).expect("valor sem fd")
}

struct StatusNotifier(Inbox);

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl StatusNotifier {
    fn activate(&self, _x: i32, _y: i32) {
        self.0.push(Request::Activate);
    }

    /// O clique do meio: play/pause.
    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.0.push(Request::Menu(Item::PlayPause));
    }

    /// O menu vem do dbusmenu (`Menu`); o host o abre sozinho.
    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: String) {}

    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".to_owned()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        "tidalgpui".to_owned()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        "TidalGPUI".to_owned()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "Active".to_owned()
    }

    #[zbus(property)]
    fn window_id(&self) -> u32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        vec![icon_pixmap(ICON_SIZE)]
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (
            String::new(),
            Vec::new(),
            "TidalGPUI".to_owned(),
            String::new(),
        )
    }

    /// `false`: o clique esquerdo é `Activate` (alterna a janela) e só o
    /// direito abre o menu.
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::try_from(MENU_PATH).expect("object path fixo")
    }
}

struct DbusMenu(Inbox);

impl DbusMenu {
    fn playing(&self) -> bool {
        self.0.live.playing.load(Ordering::Relaxed)
    }

    fn props(&self, id: i32) -> Option<HashMap<String, OwnedValue>> {
        item_props(id, self.playing())
    }

    fn node(&self, id: i32) -> Option<Layout> {
        let props = self.props(id)?;
        let children = if id == 0 {
            entries()
                .into_iter()
                .map(|entry| {
                    let child = entry_id(entry);
                    let props = self.props(child).expect("entrada do menu");
                    owned(Structure::from((child, props, Vec::<OwnedValue>::new())))
                })
                .collect()
        } else {
            Vec::new()
        };
        Some((id, props, children))
    }
}

fn entry_id(entry: Entry) -> i32 {
    match entry {
        Entry::Item(item) => item.id(),
        Entry::Separator => SEPARATOR_ID,
    }
}

/// As propriedades dbusmenu do nó `id` (0 = a raiz).
fn item_props(id: i32, playing: bool) -> Option<HashMap<String, OwnedValue>> {
    let mut props = HashMap::new();
    if id == 0 {
        props.insert("children-display".to_owned(), owned("submenu"));
    } else if id == SEPARATOR_ID {
        props.insert("type".to_owned(), owned("separator"));
    } else {
        let item = Item::from_id(id)?;
        props.insert("label".to_owned(), owned(item.label(playing)));
        props.insert("enabled".to_owned(), owned(true));
        props.insert("visible".to_owned(), owned(true));
    }
    Some(props)
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    fn get_layout(
        &self,
        parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> zbus::fdo::Result<(u32, Layout)> {
        let node = self
            .node(parent_id)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("item desconhecido".into()))?;
        Ok((self.0.live.revision.load(Ordering::Relaxed), node))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        let ids = if ids.is_empty() {
            std::iter::once(0)
                .chain(entries().into_iter().map(entry_id))
                .collect()
        } else {
            ids
        };
        ids.into_iter()
            .filter_map(|id| self.props(id).map(|props| (id, props)))
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        self.props(id)
            .and_then(|mut props| props.remove(&name))
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("propriedade desconhecida".into()))
    }

    fn event(&self, id: i32, event_id: String, _data: Value<'_>, _timestamp: u32) {
        if event_id == "clicked"
            && let Some(item) = Item::from_id(id)
        {
            self.0.push(Request::Menu(item));
        }
    }

    fn event_group(&self, events: Vec<(i32, String, Value<'_>, u32)>) -> Vec<i32> {
        let mut unknown = Vec::new();
        for (id, event_id, _data, _timestamp) in events {
            if id != 0 && id != SEPARATOR_ID && Item::from_id(id).is_none() {
                unknown.push(id);
            } else if event_id == "clicked"
                && let Some(item) = Item::from_id(id)
            {
                self.0.push(Request::Menu(item));
            }
        }
        unknown
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> String {
        "ltr".to_owned()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "normal".to_owned()
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Registra o item no watcher e diz se a bandeja está à vista: o watcher nos
/// lista e há um host. `false` sem watcher (GNOME sem extensão, CI).
fn sync(connection: &zbus::blocking::Connection, service: &str) -> bool {
    let Ok(watcher) =
        zbus::blocking::Proxy::new(connection, WATCHER_NAME, WATCHER_PATH, WATCHER_NAME)
    else {
        return false;
    };
    let listed = watcher
        .get_property::<Vec<String>>("RegisteredStatusNotifierItems")
        .map(|items| items.iter().any(|item| item.starts_with(service)));
    match listed {
        Err(_) => return false,
        Ok(true) => {}
        Ok(false) => {
            if let Err(error) = watcher.call_method("RegisterStatusNotifierItem", &(service,)) {
                log::info!("tray: o watcher recusou o registro: {error}");
                return false;
            }
        }
    }
    watcher
        .get_property::<bool>("IsStatusNotifierHostRegistered")
        .unwrap_or(false)
}

/// Emite a troca de rótulos do menu (propriedades dos itens + revisão do
/// layout): o play/pause ou, na troca de idioma, todos.
fn emit_menu_changed(
    connection: &zbus::blocking::Connection,
    playing: bool,
    revision: u32,
) -> zbus::Result<()> {
    let updated: Vec<(i32, HashMap<&str, Value<'_>>)> = entries()
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::Item(item) => {
                let label = owned(item.label(playing));
                Some((item.id(), HashMap::from([("label", Value::from(label))])))
            }
            Entry::Separator => None,
        })
        .collect();
    let removed: Vec<(i32, Vec<&str>)> = Vec::new();
    connection.emit_signal(
        None::<&str>,
        MENU_PATH,
        MENU_IFACE,
        "ItemsPropertiesUpdated",
        &(updated, removed),
    )?;
    connection.emit_signal(
        None::<&str>,
        MENU_PATH,
        MENU_IFACE,
        "LayoutUpdated",
        &(revision, 0_i32),
    )
}

/// Sobe o servidor numa thread própria. `shown` reflete a última conferência
/// com o watcher; `wake` acorda a thread quando o player muda o rótulo; a
/// thread termina quando o lado do app solta o canal. Sem barramento de
/// sessão, só registra no log e o app segue (sem bandeja: fechar sai).
fn spawn_service(
    inbox: Inbox,
    shown: Arc<AtomicBool>,
    wake: mpsc::Receiver<()>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("tray".to_owned())
        .spawn(move || {
            let service = format!("{BUS_PREFIX}-{}-1", std::process::id());
            let live = Arc::clone(&inbox.live);
            let connection = match zbus::blocking::connection::Builder::session()
                .and_then(|builder| builder.name(service.as_str()))
                .and_then(|builder| builder.serve_at(ITEM_PATH, StatusNotifier(inbox.clone())))
                .and_then(|builder| builder.serve_at(MENU_PATH, DbusMenu(inbox)))
                .and_then(|builder| builder.build())
            {
                Ok(connection) => connection,
                Err(error) => {
                    log::info!("sem bandeja: {error}");
                    return;
                }
            };
            shown.store(sync(&connection, &service), Ordering::Relaxed);
            let mut last = (live.playing.load(Ordering::Relaxed), i18n::current());
            loop {
                match wake.recv_timeout(RECHECK) {
                    Ok(()) => {
                        let playing = live.playing.load(Ordering::Relaxed);
                        let now = (playing, i18n::current());
                        if now != last {
                            last = now;
                            let revision = live.revision.fetch_add(1, Ordering::Relaxed) + 1;
                            if let Err(error) = emit_menu_changed(&connection, playing, revision) {
                                log::debug!("tray: não consegui emitir: {error}");
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        shown.store(sync(&connection, &service), Ordering::Relaxed);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .map(|_| ())
}

// --- a ponte com o app ------------------------------------------------------

type Effect = Rc<dyn Fn(Close, &mut Window, &mut App)>;

/// Esconde (minimiza) ou sai.
fn apply(decision: Close, window: &mut Window, cx: &mut App) {
    match decision {
        Close::Hide => window.minimize_window(),
        Close::Quit => cx.quit(),
    }
}

/// Mantém vivos o observador do player, a tarefa que drena os pedidos e o
/// canal de acorde (soltar o `Handle` encerra a thread do servidor).
pub(crate) struct Handle {
    /// A bandeja está de fato à vista (decide o que fechar faz).
    shown: Arc<AtomicBool>,
    /// O que a decisão faz na janela (os testes a registram: a janela de
    /// teste não minimiza e o sair dela não faz nada).
    effect: Effect,
    /// Acorda a thread do servidor para refazer os rótulos.
    wake: mpsc::Sender<()>,
    _observe: Subscription,
    _drain: Task<()>,
}

impl Handle {
    /// O idioma mudou: o menu é emitido de novo.
    pub(crate) fn relabel(&self) {
        let _ = self.wake.send(());
    }

    /// Fechar `window` pelo gerenciador de janelas segue [`Handle::close`].
    /// Vale por janela: cada uma que abre precisa ser ligada. O pedido de
    /// "fechar continua" é lido na hora (o usuário pode mudar nos Ajustes).
    pub(crate) fn guard_close(
        &self,
        window: &Window,
        settings: &Entity<crate::settings::Settings>,
        cx: &App,
    ) {
        let shown = Arc::clone(&self.shown);
        let effect = Rc::clone(&self.effect);
        let settings = settings.clone();
        window.on_window_should_close(cx, move |window, cx| {
            let keep = settings.read(cx).close_keeps_playing;
            close(&shown, &effect, keep, window, cx)
        });
    }

    /// O fechar pedido de dentro do app: o mesmo do gerenciador de janelas.
    pub(crate) fn close(&self, window: &mut Window, keep_playing: bool, cx: &mut App) {
        close(&self.shown, &self.effect, keep_playing, window, cx);
    }

    /// Uma bandeja sem barramento: `shown` diz se está à vista e `effect`
    /// recebe a decisão no lugar da janela.
    #[cfg(test)]
    pub(crate) fn for_test(
        shown: Arc<AtomicBool>,
        effect: impl Fn(Close, &mut Window, &mut App) + 'static,
    ) -> Handle {
        Handle {
            shown,
            effect: Rc::new(effect),
            wake: mpsc::channel().0,
            _observe: Subscription::new(|| {}),
            _drain: Task::ready(()),
        }
    }
}

/// Esconde a janela ou sai ([`on_close`]); `true` deixa o fechar seguir.
fn close(
    shown: &AtomicBool,
    effect: &Effect,
    keep_playing: bool,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let decision = on_close(shown.load(Ordering::Relaxed), keep_playing);
    effect(decision, window, cx);
    decision == Close::Quit
}

fn is_playing(player: &Player) -> bool {
    matches!(player.state(), PlayerState::Playing { paused: false, .. })
}

/// Liga a bandeja ao app: o servidor sobe numa thread, o player a alimenta,
/// os cliques voltam como ações no player e na janela aberta. O
/// fechar-esconde é ligado por janela ([`Handle::guard_close`]).
pub(crate) fn attach(cx: &mut App, player: &Entity<Player>, window: WindowSlot) -> Handle {
    let shown = Arc::new(AtomicBool::new(false));
    let live = Arc::new(Live {
        playing: AtomicBool::new(is_playing(player.read(cx))),
        revision: AtomicU32::new(1),
    });
    let (request_tx, request_rx) = async_channel::bounded::<Request>(16);
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    let inbox = Inbox {
        live: Arc::clone(&live),
        requests: request_tx,
    };
    if let Err(error) = spawn_service(inbox, Arc::clone(&shown), wake_rx) {
        log::warn!("tray: não consegui criar a thread: {error}");
    }

    let relabel = wake_tx.clone();
    let observe = cx.observe(player, move |player, cx| {
        let playing = is_playing(player.read(cx));
        if live.playing.swap(playing, Ordering::Relaxed) != playing {
            let _ = wake_tx.send(());
        }
    });

    let player = player.clone();
    let drain = cx.spawn(async move |cx| {
        while let Ok(request) = request_rx.recv().await {
            cx.update(|cx| {
                let handle = window.get();
                let active = handle
                    .update(cx, |_, window, _| window.is_window_active())
                    .unwrap_or(false);
                match resolve(request, active) {
                    Do::Act(action) => perform(action, &player, handle, cx),
                    Do::Hide => {
                        let _ = handle.update(cx, |_, window, _| window.minimize_window());
                    }
                }
            });
        }
    });
    Handle {
        shown,
        effect: Rc::new(apply),
        wake: relabel,
        _observe: observe,
        _drain: drain,
    }
}

#[cfg(test)]
mod tests;
