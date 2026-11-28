//! Os avisos (toasts) do TIDAL: cartões escuros centrados acima da player
//! bar, o mais novo embaixo. É o retorno das ações do usuário (os erros de
//! reprodução continuam na linha de aviso da barra).
//!
//! Quem age chama [`Toasts::info`] ou [`Toasts::error`]; um botão no cartão
//! vem de [`Toast::action`] com [`Toasts::show`]. A mesma mensagem de novo
//! não empilha (o relógio recomeça e a contagem sobe), no máximo
//! [`MAX_TOASTS`] aparecem e o ponteiro em cima para o relógio.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::TestSupportExt;
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, BoxShadow, Context, Entity, FontWeight, Global, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task, Window, div,
    point, px,
};

use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::layout;

#[cfg(test)]
mod tests;

/// Quanto um aviso fica, os fades incluídos. O erro fica mais: é lido, não só
/// visto.
const INFO_LIFE: Duration = Duration::from_millis(5500);
const ERROR_LIFE: Duration = Duration::from_millis(8000);
/// A entrada (fade + deslize) e a saída (`fadeOut .5s ease`).
const FADE_IN: Duration = Duration::from_millis(180);
const FADE_OUT: Duration = Duration::from_millis(500);
/// De quanto o cartão sobe ao entrar.
const SLIDE: f32 = 12.0;
const MAX_TOASTS: usize = 3;

const GAP: f32 = 8.0;
/// Distância até a player bar.
const BOTTOM_GAP: f32 = 16.0;
const MARGIN_X: f32 = 16.0;
const MARGIN_Y: f32 = 11.0;
const ICON_SIZE: f32 = 16.0;
const SPACE: f32 = 8.0;
const RADIUS: f32 = 16.0;
const TEXT_MAX_WIDTH: f32 = 340.0;
const TEXT_SIZE: f32 = 13.5;
const COUNT_SIZE: f32 = 12.0;
const LINE_HEIGHT: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

impl ToastKind {
    fn life(self) -> Duration {
        match self {
            ToastKind::Info => INFO_LIFE,
            ToastKind::Error => ERROR_LIFE,
        }
    }
}

type Handler = Rc<dyn Fn(&mut App)>;

/// Um aviso a mostrar.
pub struct Toast {
    message: SharedString,
    kind: ToastKind,
    /// O botão do cartão: o rótulo e o que ele faz.
    action: Option<(SharedString, Handler)>,
}

impl Toast {
    pub fn info(message: impl Into<SharedString>) -> Self {
        Self::new(ToastKind::Info, message.into())
    }

    pub fn error(message: impl Into<SharedString>) -> Self {
        Self::new(ToastKind::Error, message.into())
    }

    fn new(kind: ToastKind, message: SharedString) -> Self {
        Self {
            message,
            kind,
            action: None,
        }
    }

    /// Um botão no cartão: o clique roda `handler` e tira o aviso.
    #[allow(dead_code)] // os avisos com "desfazer"/"abrir" das ações
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(handler)));
        self
    }
}

struct Shown {
    id: u64,
    toast: Toast,
    /// Quantas vezes a mesma mensagem chegou enquanto aparecia.
    count: u32,
    created: Instant,
    /// O tempo sob o ponteiro, que não conta.
    held: Duration,
    hover_since: Option<Instant>,
}

impl Shown {
    fn age(&self, now: Instant) -> Duration {
        let hovering = self
            .hover_since
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        now.saturating_duration_since(self.created)
            .saturating_sub(self.held + hovering)
    }
}

/// A opacidade e o deslize de um cartão com `age` de `life`; com menos
/// movimento ele só aparece e some.
fn appearance(age: Duration, life: Duration, reduced: bool) -> (f32, f32) {
    if reduced {
        return (1.0, 0.0);
    }
    let ease = cubic_bezier(0.25, 0.1, 0.25, 1.0);
    if age < FADE_IN {
        let in_ = ease(age.as_secs_f32() / FADE_IN.as_secs_f32());
        return (in_, (1.0 - in_) * SLIDE);
    }
    let fading = age.saturating_sub(life.saturating_sub(FADE_OUT));
    (
        1.0 - ease(fading.as_secs_f32() / FADE_OUT.as_secs_f32()),
        0.0,
    )
}

/// A pilha publicada para quem age fora da shell (os itens de menu).
struct Shared(Entity<Toasts>);

impl Global for Shared {}

/// Publica a pilha da shell para [`info`] e [`error`].
pub fn install(toasts: &Entity<Toasts>, cx: &mut App) {
    cx.set_global(Shared(toasts.clone()));
}

/// Confirma uma ação na pilha publicada; sem shell, não faz nada.
pub fn info(message: impl Into<SharedString>, cx: &mut App) {
    if let Some(shared) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) {
        shared.update(cx, |toasts, cx| toasts.info(message, cx));
    }
}

/// Conta uma falha na pilha publicada; sem shell, não faz nada.
pub fn error(message: impl Into<SharedString>, cx: &mut App) {
    if let Some(shared) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) {
        shared.update(cx, |toasts, cx| toasts.error(message, cx));
    }
}

/// A pilha de avisos: uma entidade da shell, desenhada por cima de tudo.
#[derive(Default)]
pub struct Toasts {
    /// Do mais velho ao mais novo.
    shown: Vec<Shown>,
    next_id: u64,
    /// O despertar da próxima mudança (começo de um fade de saída ou fim).
    wake: Option<Task<()>>,
}

impl Toasts {
    /// Confirma uma ação.
    pub fn info(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show(Toast::info(message), cx);
    }

    /// Conta uma recusa ou falha de uma ação.
    pub fn error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show(Toast::error(message), cx);
    }

    pub fn show(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let repeated = self.shown.iter().position(|shown| {
            shown.toast.message == toast.message && shown.toast.kind == toast.kind
        });
        let count = repeated.map_or(1, |at| self.shown.remove(at).count.saturating_add(1));
        self.next_id += 1;
        self.shown.push(Shown {
            id: self.next_id,
            toast,
            count,
            created: now,
            held: Duration::ZERO,
            hover_since: None,
        });
        let extra = self.shown.len().saturating_sub(MAX_TOASTS);
        self.shown.drain(..extra);
        self.schedule(cx);
        cx.notify();
    }

    /// O ponteiro entrou (`over`) ou saiu do aviso `id`.
    fn hover(&mut self, id: u64, over: bool, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(shown) = self.shown.iter_mut().find(|shown| shown.id == id) else {
            return;
        };
        match (over, shown.hover_since) {
            (true, None) => shown.hover_since = Some(now),
            (false, Some(since)) => {
                shown.held += now.saturating_duration_since(since);
                shown.hover_since = None;
            }
            _ => return,
        }
        self.schedule(cx);
        cx.notify();
    }

    fn run_action(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(at) = self.shown.iter().position(|shown| shown.id == id) else {
            return;
        };
        let shown = self.shown.remove(at);
        if let Some((_, handler)) = shown.toast.action {
            // Depois do update: a ação pode avisar de novo.
            cx.defer(move |cx| handler(cx));
        }
        self.schedule(cx);
        cx.notify();
    }

    /// Arma o despertar da próxima mudança entre os avisos que correm (os
    /// parados sob o ponteiro esperam a saída dele).
    fn schedule(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let next = self
            .shown
            .iter()
            .filter(|shown| shown.hover_since.is_none())
            .map(|shown| {
                let age = shown.age(now);
                let life = shown.toast.kind.life();
                let fade = life.saturating_sub(FADE_OUT);
                if age < fade {
                    fade - age
                } else {
                    life.saturating_sub(age)
                }
            })
            .min();
        self.wake = next.map(|wait| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| this.expire(cx));
            })
        });
    }

    fn expire(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.shown
            .retain(|shown| shown.age(now) < shown.toast.kind.life());
        self.schedule(cx);
        cx.notify();
    }

    /// As mensagens à vista, da mais velha à mais nova.
    #[cfg(test)]
    pub(crate) fn messages(&self) -> Vec<String> {
        self.shown
            .iter()
            .map(|shown| shown.toast.message.to_string())
            .collect()
    }

    #[cfg(test)]
    fn find(&self, message: &str) -> &Shown {
        self.shown
            .iter()
            .find(|shown| shown.toast.message.as_ref() == message)
            .expect("aviso à vista")
    }

    fn card(
        shown: &Shown,
        tidal: &Palette,
        now: Instant,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = shown.id;
        let (opacity, slide) = appearance(shown.age(now), shown.toast.kind.life(), reduced);
        let (icon, colour) = match shown.toast.kind {
            ToastKind::Info => (LucideIcon::CircleCheck, tidal.accent),
            ToastKind::Error => (LucideIcon::CircleAlert, tidal.danger),
        };
        h_flex()
            .id(format!("toast-{id}"))
            .test_support()
            .occlude()
            .relative()
            .top(px(slide))
            .opacity(opacity)
            .items_start()
            .gap(px(SPACE))
            .px(px(MARGIN_X))
            .py(px(MARGIN_Y))
            .rounded(px(RADIUS))
            .bg(tidal.overlay)
            .border_1()
            .border_color(tidal.outline)
            .shadow(vec![BoxShadow {
                color: tidal.shadow,
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(16.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .text_size(px(TEXT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .font_weight(FontWeight::MEDIUM)
            .text_color(tidal.text_10)
            .on_hover(cx.listener(move |this, over: &bool, _, cx| this.hover(id, *over, cx)))
            .child(
                // Centrado na primeira linha do texto.
                h_flex()
                    .h(px(LINE_HEIGHT))
                    .items_center()
                    .child(Icon::new(icon).with_size(px(ICON_SIZE)).text_color(colour)),
            )
            .child(
                div()
                    .max_w(px(TEXT_MAX_WIDTH))
                    .child(shown.toast.message.clone()),
            )
            .when(shown.count > 1, |card| {
                card.child(
                    div()
                        .text_size(px(COUNT_SIZE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tidal.text_dim)
                        .child(format!("×{}", shown.count)),
                )
            })
            .when_some(shown.toast.action.as_ref(), |card, (label, _)| {
                card.child(
                    div()
                        .id(format!("toast-action-{id}"))
                        .test_support()
                        .ml(px(4.0))
                        .cursor_pointer()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tidal.accent)
                        .on_click(cx.listener(move |this, _, _, cx| this.run_action(id, cx)))
                        .child(label.clone()),
                )
            })
    }
}

impl Render for Toasts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let now = cx.background_executor().now();
        let reduced = cx.reduce_motion();
        let fading = !reduced
            && self.shown.iter().any(|shown| {
                let age = shown.age(now);
                shown.hover_since.is_none()
                    && (age < FADE_IN || age > shown.toast.kind.life().saturating_sub(FADE_OUT))
            });
        if fading {
            window.request_animation_frame();
        }
        let cards: Vec<_> = self
            .shown
            .iter()
            .map(|shown| Self::card(shown, &tidal, now, reduced, cx))
            .collect();
        v_flex()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(layout::PLAYER_BAR_HEIGHT + BOTTOM_GAP))
            .items_center()
            .gap(px(GAP))
            .children(cards)
    }
}
