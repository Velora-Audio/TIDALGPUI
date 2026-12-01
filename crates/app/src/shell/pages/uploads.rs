//! A página Uploads (d-conta §50): o botão de envio (ou arrastar um arquivo
//! para cá), a fila com o avanço de cada arquivo e os lançamentos da conta.
//! A fila e os lançamentos são do [`Uploads`].

use gpui_kit::base::{Disableable, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Context, Entity, ExternalPaths, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, PathPromptOptions, Render, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Window, div, img, px,
};
use tidalgpui_library::{UploadFault, UploadJob, UploadState};
use tidalgpui_model as model;
use tidalgpui_tidal::upload::UploadRelease;

use super::explore::{HEADING_GAP, HEADLINE};
use crate::messages;
use crate::router::{Route, Router};
use crate::shell::skeleton;
use crate::shell::{icon, offline, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use crate::theme::tracked_caps;
use crate::uploads::{UploadStatus, Uploads};

/// Teto da coluna da página.
const PAGE_CAP: f32 = 1500.0;
/// A altura da linha do título.
const HEADING_ROW: f32 = 40.0;
const PILL: f32 = 40.0;
const ROW: f32 = 52.0;
const CARD: f32 = 180.0;
const CARD_GAP: f32 = 24.0;
/// O disco no meio da capa que não veio.
const DISC: f32 = 72.0;
const SKELETON_CARDS: usize = 5;

const TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

const BODY: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};

const SMALL: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 16.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};

const META: typography::TextStyle = typography::TextStyle {
    size: 10.0,
    line_height: 16.0,
    weight: 600,
    uppercase: true,
    letter_spacing: 1.5,
};

/// O texto de uma falha.
fn fault_text(fault: Option<UploadFault>) -> &'static str {
    match fault {
        Some(UploadFault::Unsupported) => messages::UPLOAD_UNSUPPORTED,
        Some(UploadFault::Empty) => messages::UPLOAD_EMPTY_FILE,
        Some(UploadFault::TooLarge) => messages::UPLOAD_TOO_LARGE,
        Some(UploadFault::Unreadable) => messages::UPLOAD_UNREADABLE,
        Some(UploadFault::Changed) => messages::UPLOAD_CHANGED,
        Some(UploadFault::NoArtist) => messages::UPLOAD_NO_ARTIST,
        Some(UploadFault::Network) => messages::ERROR_NETWORK,
        Some(UploadFault::RateLimited) => messages::ERROR_RATE_LIMITED,
        Some(UploadFault::SignedOut) => messages::ERROR_SIGN_IN_EXPIRED,
        Some(UploadFault::Storage) => messages::UPLOAD_STORAGE,
        Some(UploadFault::Refused) | None => messages::UPLOAD_REFUSED,
    }
    .text()
}

fn status_text(status: UploadStatus) -> String {
    match status {
        UploadStatus::Waiting => messages::UPLOAD_WAITING.text().into(),
        UploadStatus::Preparing => messages::UPLOAD_PREPARING.text().into(),
        UploadStatus::Uploading(percent) => messages::UPLOAD_SENDING.fill(&[("percent", &percent)]),
        UploadStatus::Paused => messages::UPLOAD_PAUSED.text().into(),
        UploadStatus::Failed(fault) => {
            messages::UPLOAD_FAILED.fill(&[("reason", &fault_text(fault))])
        }
        UploadStatus::Done => messages::UPLOAD_DONE.text().into(),
    }
}

/// Um card da grade.
struct Card {
    release: String,
    title: String,
    artist: String,
    cover: Option<String>,
    meta: String,
    uploading: bool,
}

/// Os cards: os lançamentos do TIDAL e, antes deles, os concluídos que ele
/// ainda não lista.
fn cards(jobs: &[UploadJob], releases: &[UploadRelease]) -> Vec<Card> {
    let unlisted = jobs.iter().rev().filter_map(|job| {
        let release = job.remote.release_id.clone()?;
        (job.state == UploadState::Done && releases.iter().all(|known| known.id != release)).then(
            || Card {
                release,
                title: job.title.clone(),
                artist: String::new(),
                cover: None,
                meta: messages::UPLOAD_DONE.text().into(),
                uploading: false,
            },
        )
    });
    let listed = releases.iter().map(|release| {
        let uploading = jobs.iter().any(|job| {
            job.state != UploadState::Done && job.remote.release_id.as_ref() == Some(&release.id)
        });
        let count = u64::from(release.tracks);
        let meta = if uploading {
            messages::UPLOAD_UPLOADING.text().into()
        } else if release.public {
            messages::UPLOAD_PUBLIC_TRACKS.fill(count, &[])
        } else {
            messages::UPLOAD_LINK_TRACKS.fill(count, &[])
        };
        Card {
            release: release.id.clone(),
            title: release.title.clone(),
            artist: release.artist_name.clone(),
            cover: release.cover.clone(),
            meta,
            uploading,
        }
    });
    unlisted.chain(listed).collect()
}

/// A página Uploads, despachada em `Route::Uploads`.
pub struct UploadsView {
    uploads: Option<Entity<Uploads>>,
    router: Entity<Router>,
    _uploads: Option<Subscription>,
}

impl UploadsView {
    pub(crate) fn new(
        uploads: Option<Entity<Uploads>>,
        router: Entity<Router>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _uploads = uploads
            .as_ref()
            .map(|uploads| cx.observe(uploads, |_, _, cx| cx.notify()));
        Self {
            uploads,
            router,
            _uploads,
        }
    }

    fn act(&self, cx: &mut App, act: impl FnOnce(&mut Uploads, &mut Context<Uploads>)) {
        if let Some(uploads) = &self.uploads {
            uploads.update(cx, act);
        }
    }

    /// Pede os arquivos ao sistema e os põe na fila.
    fn pick(&mut self, cx: &mut Context<Self>) {
        let Some(uploads) = self.uploads.clone() else {
            return;
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(messages::CHOOSE.text().into()),
        });
        cx.spawn(async move |_, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                uploads.update(cx, |uploads, cx| uploads.add_files(paths, cx));
            }
            Ok(Err(error)) => log::warn!("o seletor de arquivos falhou: {error}"),
            Ok(Ok(None)) | Err(_) => {}
        })
        .detach();
    }

    fn pill(&self, ready: bool, cx: &mut Context<Self>) -> AnyElement {
        Button::new("uploads-add")
            .primary()
            .h(px(PILL))
            .px(px(18.0))
            .rounded_full()
            .disabled(!ready)
            .icon(Icon::new(IconName::Plus).with_size(px(16.0)))
            .label(messages::NAV_UPLOAD.text())
            .on_click(cx.listener(|this, _, _, cx| this.pick(cx)))
            .into_any_element()
    }

    fn row(
        &self,
        job: &UploadJob,
        status: UploadStatus,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = job.id;
        let row = format!("upload-row-{id}");
        let text = status_text(status);
        let failed = matches!(status, UploadStatus::Failed(_));
        let button =
            |name: &str, label: &'static str, act: fn(&mut Uploads, i64, &mut Context<Uploads>)| {
                Button::new(format!("upload-{id}-{name}"))
                    .rounded(px(radius::PILL))
                    .ghost()
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act(cx, |uploads, cx| act(uploads, id, cx))
                    }))
            };
        let first = match job.state {
            UploadState::Waiting => Some(button("pause", messages::PAUSE.text(), Uploads::pause)),
            UploadState::Paused => Some(button(
                "resume",
                messages::UPLOAD_RESUME.text(),
                Uploads::resume,
            )),
            UploadState::Failed => Some(button(
                "retry",
                messages::UPLOAD_RETRY.text(),
                Uploads::retry,
            )),
            UploadState::Done | UploadState::Cancelled => None,
        };
        let cancel = button("cancel", messages::CANCEL.text(), Uploads::cancel);
        h_flex()
            .id(row.clone())
            .aria_label(job.title.clone())
            .w_full()
            .h(px(ROW))
            .flex_shrink_0()
            .items_center()
            .gap(px(space::SCALE[4]))
            .child(icon("arrow-up", 16.0).text_color(tidal.text_secondary))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        with_text_style(div().child(job.title.clone()), TITLE)
                            .truncate()
                            .text_color(tidal.text_10),
                    )
                    .child(
                        with_text_style(div().child(text.clone()), SMALL)
                            .id(format!("{row}-status"))
                            .aria_label(text)
                            .truncate()
                            .text_color(if failed {
                                tidal.job_failed
                            } else {
                                tidal.text_secondary
                            })
                            .test_support(),
                    ),
            )
            .children(first)
            .child(cancel)
            .test_support()
            .into_any_element()
    }

    fn card(&self, card: Card, tidal: &Palette) -> AnyElement {
        let id = format!("upload-card-{}", card.release);
        let art: AnyElement = match card.cover {
            Some(url) => img(url)
                .size(px(CARD))
                .rounded(px(radius::SMALL))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .flex()
                .size(px(CARD))
                .items_center()
                .justify_center()
                .rounded(px(radius::SMALL))
                .bg(tidal.image_placeholder)
                .child(
                    div()
                        .flex()
                        .size(px(DISC))
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(tidal.surface_10)
                        .child(icon("arrow-up", 24.0).text_color(tidal.text_secondary)),
                )
                .into_any_element(),
        };
        // As caixas altas são o desenho do TIDAL (o texto do catálogo não é).
        let meta = tracked_caps(&card.meta);
        let router = self.router.clone();
        let album = card.release.parse().ok().map(model::AlbumId);
        v_flex()
            .id(id.clone())
            .aria_label(card.title.clone())
            .w(px(CARD))
            .flex_shrink_0()
            .child(div().relative().child(art).when(card.uploading, |art| {
                art.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(radius::SMALL))
                        .bg(tidal.backdrop),
                )
            }))
            .child(
                with_text_style(div().child(card.title), TITLE)
                    .mt(px(space::SCALE[3]))
                    .truncate()
                    .text_color(tidal.text_10),
            )
            .child(
                with_text_style(div().child(card.artist), BODY)
                    .truncate()
                    .text_color(tidal.text_secondary),
            )
            .child(
                with_text_style(div().child(meta.clone()), META)
                    .id(format!("{id}-meta"))
                    .aria_label(meta)
                    .truncate()
                    .text_color(tidal.text_secondary)
                    .test_support(),
            )
            .when_some(album, |card, album| {
                card.cursor_pointer().on_click(move |_, _, cx| {
                    router.update(cx, |router, cx| router.open(Route::Album(album), cx))
                })
            })
            .test_support()
            .into_any_element()
    }
}

impl Render for UploadsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let (ready, queue, jobs, releases, failure) = match &self.uploads {
            Some(uploads) => {
                let uploads = uploads.read(cx);
                let jobs: Vec<UploadJob> = uploads.jobs().cloned().collect();
                let queue: Vec<(UploadJob, UploadStatus)> = jobs
                    .iter()
                    .filter(|job| job.state != UploadState::Done)
                    .map(|job| (job.clone(), uploads.status(job)))
                    .collect();
                (
                    uploads.ready(),
                    queue,
                    jobs,
                    uploads.releases(),
                    uploads.failure().map(str::to_string),
                )
            }
            None => (false, Vec::new(), Vec::new(), None, None),
        };
        let loading = releases.is_none() && failure.is_none();
        let cards = cards(&jobs, releases.as_deref().unwrap_or_default());
        let empty = queue.is_empty() && cards.is_empty() && releases.is_some() && failure.is_none();
        let heading = h_flex()
            .w_full()
            .h(px(HEADING_ROW))
            .items_center()
            .justify_between()
            .child(
                with_text_style(div().child(messages::NAV_UPLOAD.text()), HEADLINE)
                    .id("uploads-title")
                    .aria_label(messages::NAV_UPLOAD.text())
                    .text_color(tidal.text_10)
                    .test_support(),
            )
            .when(!empty, |row| row.child(self.pill(ready, cx)));
        let rows: Vec<AnyElement> = queue
            .iter()
            .map(|(job, status)| self.row(job, *status, &tidal, cx))
            .collect();
        let grid: Vec<AnyElement> = cards
            .into_iter()
            .map(|card| self.card(card, &tidal))
            .collect();
        v_flex()
            .id("uploads-page")
            .w_full()
            .min_h_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .gap(px(HEADING_GAP))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                let files = paths.paths().to_vec();
                this.act(cx, |uploads, cx| uploads.add_files(files, cx));
            }))
            .child(heading)
            .when(!rows.is_empty(), |page| {
                page.child(v_flex().id("uploads-queue").w_full().children(rows))
            })
            .when_some(failure, |page, notice| {
                page.child(
                    v_flex()
                        .id("uploads-failed")
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .py(px(space::SCALE[6]))
                        .child(
                            with_text_style(div().child(messages::UPLOAD_LOAD_FAILED.text()), BODY)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            with_text_style(div().child(notice), SMALL)
                                .text_color(tidal.text_secondary),
                        )
                        .child(
                            Button::new("uploads-reload")
                                .rounded(px(radius::PILL))
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.act(cx, |uploads, cx| uploads.load(cx))
                                })),
                        )
                        .test_support(),
                )
            })
            .when(!grid.is_empty(), |page| {
                page.child(
                    h_flex()
                        .id("uploads-grid")
                        .w_full()
                        .flex_wrap()
                        .items_start()
                        .gap(px(CARD_GAP))
                        .children(grid),
                )
            })
            .when(loading && jobs.is_empty(), |page| {
                page.child(skeleton(&tidal))
            })
            .when(empty, |page| {
                page.child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .child(
                            div()
                                .id("uploads-empty")
                                .aria_label(messages::UPLOAD_EMPTY_TITLE.text())
                                .w_full()
                                .child(offline::empty_state(
                                    "uploads-empty-state",
                                    "arrow-up",
                                    messages::UPLOAD_EMPTY_TITLE.text(),
                                    messages::UPLOAD_EMPTY_BODY.text(),
                                    Some(self.pill(ready, cx)),
                                    &tidal,
                                ))
                                .test_support(),
                        )
                        .child(
                            with_text_style(div().child(messages::UPLOAD_DROP_HINT.text()), SMALL)
                                .text_color(tidal.text_dim),
                        ),
                )
            })
            .test_support()
    }
}

/// Os cards enquanto a lista vem.
fn skeleton(tidal: &Palette) -> AnyElement {
    h_flex()
        .id("uploads-skeleton")
        .w_full()
        .flex_wrap()
        .gap(px(CARD_GAP))
        .children((0..SKELETON_CARDS).map(|_| {
            skeleton::block(tidal)
                .size(px(CARD))
                .rounded(px(radius::SMALL))
        }))
        .into_any_element()
}
