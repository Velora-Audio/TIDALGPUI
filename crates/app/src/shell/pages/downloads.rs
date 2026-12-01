//! A página Downloads (d-conta §36–§37 e §21–§22; b-paginas §8): o espaço
//! usado e o livre, o modo offline, "Remove all downloads", a fila com o
//! avanço de cada faixa, as coleções mantidas e as faixas guardadas.
//!
//! O modo offline e o "remover tudo" moram aqui até a tela de ajustes.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Window, div, img, px, relative,
};
use tidalgpui_library::{
    CollectionKind, CollectionRef, DownloadEntry, DownloadJob, JobError, JobState, PauseReason,
};
use tidalgpui_model as model;

use super::cards::{self, CardExtra, CollectionCard};
use super::header;
use super::page_list::page_list;
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::downloads::{self, Downloads, Stored, format_bytes};
use crate::messages;
use crate::pages::store::Pages;
use crate::player::{PlayContext, Player};
use crate::router::{Route, Router};
use crate::shell::dialogs::{self, Confirm, Request};
use crate::shell::offline::{self, OfflineSwitch};
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// A linha da fila e a capa dela.
const QUEUE_ROW: f32 = 56.0;
const QUEUE_COVER: f32 = 40.0;
/// Quantas linhas da fila aparecem antes de ela rolar sozinha.
const QUEUE_ROWS: usize = 6;
/// As zonas do estado e dos controles de uma linha da fila.
const STATUS_WIDTH: f32 = 180.0;
const CONTROLS_WIDTH: f32 = 96.0;

pub struct DownloadsView {
    router: Entity<Router>,
    player: Entity<Player>,
    offline: OfflineSwitch,
    downloads: Option<Entity<Downloads>>,
    /// As faixas guardadas.
    table: Entity<TrackTable>,
    /// As faixas que a tabela mostra (para não perder a seleção à toa).
    shown: Vec<u64>,
    stored: Option<Rc<Stored>>,
    free: Option<u64>,
    /// A revisão dos downloads da última leitura pedida.
    seen: Option<u64>,
    /// Cada leitura é outra geração.
    era: u64,
    queue_scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl DownloadsView {
    pub(crate) fn new(
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        offline: OfflineSwitch,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = cx.new(|cx| {
            TrackTable::new(
                pages,
                player.clone(),
                router.clone(),
                TableSource::Owned,
                TableConfig {
                    prefix: "downloads",
                    layout: TableLayout::Virtual,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        table.update(cx, |table, _| {
            table.set_context(PlayContext::Downloads, messages::DOWNLOADS.text());
            table.enable_sorting();
            table.enable_filter(messages::FILTER_TRACKS);
        });
        let downloads = downloads::shared(cx);
        let mut subscriptions = vec![
            cx.observe(&router, |this, _, cx| {
                // Cada visita relê (e confere o espaço livre).
                this.seen = None;
                this.refresh(cx);
            }),
            cx.observe(&table, |_, _, cx| cx.notify()),
            cx.observe(&offline.settings, |_, _, cx| cx.notify()),
            cx.observe(&offline.session, |_, _, cx| cx.notify()),
        ];
        if let Some(downloads) = &downloads {
            subscriptions.push(cx.observe(downloads, |this, _, cx| {
                this.refresh(cx);
                cx.notify();
            }));
        }
        Self {
            router,
            player,
            offline,
            downloads,
            table,
            shown: Vec::new(),
            stored: None,
            free: None,
            seen: None,
            era: 0,
            queue_scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Com a página aberta, relê o que a loja guarda quando ele pode ter
    /// mudado. Sem loja (a conta saiu ou trocou), o que se mostrava é
    /// esquecido na hora, aberta ou não.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(downloads) = &self.downloads else {
            return;
        };
        let downloads = downloads.read(cx);
        let revision = downloads.revision();
        if self.seen == Some(revision) {
            return;
        }
        let open = *self.router.read(cx).current() == Route::Downloads;
        let read = downloads.stored();
        if read.is_some() && !open {
            return;
        }
        let free = downloads.free_space();
        self.seen = Some(revision);
        self.free = free;
        self.era = self.era.wrapping_add(1);
        let Some(read) = read else {
            self.show(None, cx);
            return;
        };
        let era = self.era;
        let read = crate::runtime::spawn(read);
        cx.spawn(async move |this, cx| {
            let stored = read.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if this.era == era {
                    this.show(stored, cx);
                }
            });
        })
        .detach();
    }

    fn show(&mut self, stored: Option<Stored>, cx: &mut Context<Self>) {
        let tracks: Vec<model::Track> = stored
            .iter()
            .flat_map(|stored| &stored.entries)
            .filter_map(track_of)
            .collect();
        let ids: Vec<u64> = tracks.iter().map(|track| track.id.0).collect();
        if ids != self.shown {
            self.shown = ids;
            self.table
                .update(cx, |table, cx| table.set_owned(tracks, cx));
        }
        self.stored = stored.map(Rc::new);
        cx.notify();
    }

    fn act(&self, cx: &mut App, act: impl FnOnce(&mut Downloads, &mut Context<Downloads>)) {
        if let Some(downloads) = &self.downloads {
            downloads.update(cx, act);
        }
    }

    /// "12 tracks · 480 MB".
    fn usage(&self) -> String {
        let entries = self.stored.as_ref().map(|stored| &stored.entries);
        let count = entries.map_or(0, Vec::len);
        let bytes = entries.map_or(0, |entries| entries.iter().map(|entry| entry.size).sum());
        messages::TRACKS_DURATION.fill(count as u64, &[("duration", &format_bytes(bytes))])
    }

    /// O interruptor do modo offline e o "remover tudo".
    fn controls(&self, anything: bool, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let offline = self.offline.clone();
        let manual = offline.manual(cx);
        let view = cx.entity();
        let setting = |title: &'static str, body: String, control: AnyElement| {
            h_flex()
                .w_full()
                .items_center()
                .gap(px(space::SCALE[4]))
                .py(px(space::SCALE[2]))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            with_text_style(div().child(title), typography::BODY)
                                .text_color(tidal.text_10),
                        )
                        .child(
                            with_text_style(div().child(body), typography::PARAGRAPH_10)
                                .text_color(tidal.text_30),
                        ),
                )
                .child(control)
        };
        v_flex()
            .w_full()
            .child(setting(
                messages::OFFLINE_MODE.text(),
                messages::OFFLINE_MODE_HELP.text().into(),
                div()
                    .id("downloads-offline-mode")
                    .test_support()
                    .child(
                        Switch::new("downloads-offline-switch")
                            .checked(manual)
                            .accessibility_label(messages::OFFLINE_MODE.text())
                            .on_click(move |on: &bool, _, cx| offline.set(*on, cx)),
                    )
                    .into_any_element(),
            ))
            .when(anything, |column| {
                column.child(setting(
                    messages::REMOVE_ALL_DOWNLOADS.text(),
                    self.usage(),
                    div()
                        .id("downloads-remove-all")
                        .test_support()
                        .child(
                            Button::new("downloads-remove-all-button")
                                .rounded(px(radius::PILL))
                                .label(messages::REMOVE_ALL.text())
                                .on_click(move |_, window, cx| {
                                    Self::ask_to_remove_all(view.clone(), window, cx)
                                }),
                        )
                        .into_any_element(),
                ))
            })
            .into_any_element()
    }

    fn ask_to_remove_all(view: Entity<Self>, window: &mut Window, cx: &mut App) {
        let confirm = Confirm {
            title: messages::REMOVE_ALL_TITLE.text(),
            body: messages::REMOVE_ALL_BODY.text(),
            action: messages::REMOVE_ALL.text(),
            run: Rc::new(move |cx| {
                view.update(cx, |view, cx| {
                    view.act(cx, |downloads, cx| downloads.remove_all(cx))
                })
            }),
        };
        dialogs::show(Request::Confirm(confirm), window, cx);
    }

    // ------------------------------------------------------------- a fila --

    fn queue_panel(&self, tidal: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let downloads = self.downloads.as_ref()?.clone();
        let (count, failed, paused, cooling) = {
            let downloads = downloads.read(cx);
            (
                downloads.queue().len(),
                downloads
                    .queue()
                    .iter()
                    .any(|job| job.state == JobState::Failed),
                downloads.paused(),
                downloads.cooldown().is_some(),
            )
        };
        if count == 0 {
            return None;
        }
        let button = |id: &'static str,
                      label: &'static str,
                      act: fn(&mut Downloads, &mut Context<Downloads>)| {
            let downloads = downloads.clone();
            div().id(id).test_support().child(
                Button::new(format!("{id}-button"))
                    .rounded(px(radius::PILL))
                    .ghost()
                    .label(label)
                    .on_click(move |_, _, cx| downloads.update(cx, act)),
            )
        };
        let heading = h_flex()
            .w_full()
            .items_center()
            .gap(px(space::SCALE[2]))
            .child(
                section_title(messages::DOWNLOAD_QUEUE.fill(&[("count", &count)]), tidal)
                    .flex_1()
                    .min_w_0(),
            )
            .child(if paused.is_some() {
                button(
                    "downloads-resume-all",
                    messages::RESUME_ALL.text(),
                    |downloads, cx| downloads.resume_all(cx),
                )
            } else {
                button(
                    "downloads-pause-all",
                    messages::PAUSE_ALL.text(),
                    |downloads, cx| downloads.pause_all(cx),
                )
            })
            .when(failed, |row| {
                row.child(button(
                    "downloads-retry-failed",
                    messages::RETRY_FAILED.text(),
                    |downloads, cx| downloads.retry_failed(cx),
                ))
            })
            .child(button(
                "downloads-cancel-all",
                messages::CANCEL_ALL.text(),
                |downloads, cx| downloads.cancel_all(cx),
            ));
        let subtle = |text: &'static str| {
            with_text_style(div().child(text), typography::PARAGRAPH_10).text_color(tidal.text_30)
        };
        let view = cx.entity();
        let rows_tidal = tidal.clone();
        let height = QUEUE_ROW * count.min(QUEUE_ROWS) as f32;
        Some(
            v_flex()
                .id("downloads-queue")
                .test_support()
                .w_full()
                .mt(px(32.0))
                .child(heading)
                .when(paused == Some(PauseReason::DiskFull), |column| {
                    column.child(subtle(messages::DISK_FULL_HELP.text()))
                })
                .when(cooling, |column| {
                    column.child(subtle(messages::DOWNLOADS_SLOWED.text()))
                })
                .children(self.collection_progress(tidal, cx))
                .child(
                    div()
                        .id("downloads-queue-scroll")
                        .w_full()
                        .mt(px(8.0))
                        .h(px(height))
                        .overflow_y_scroll()
                        .track_scroll(&self.queue_scroll)
                        .child(page_list(
                            "downloads-queue-list",
                            count,
                            px(QUEUE_ROW),
                            move |range, _, cx| {
                                view.update(cx, |this, cx| {
                                    range
                                        .map(|index| this.queue_row(index, &rows_tidal, cx))
                                        .collect()
                                })
                            },
                        )),
                )
                .into_any_element(),
        )
    }

    /// Uma linha para cada coleção ainda baixando: quanto falta e o X.
    fn collection_progress(&self, tidal: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (Some(downloads), Some(stored)) = (&self.downloads, &self.stored) else {
            return Vec::new();
        };
        let queue = downloads.read(cx).queue();
        stored
            .kept
            .iter()
            .enumerate()
            .filter_map(|(index, (kept, held))| {
                let (done, total) = counts(&kept.collection, held, queue);
                if done >= total {
                    return None;
                }
                let collection = kept.collection.clone();
                let downloads = downloads.clone();
                Some(
                    v_flex()
                        .id(format!("downloads-progress-{index}"))
                        .test_support()
                        .w_full()
                        .mt(px(6.0))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .gap(px(space::SCALE[3]))
                                .child(
                                    with_text_style(
                                        div().child(kept.title.clone()),
                                        typography::BODY,
                                    )
                                    .text_color(tidal.text_10),
                                )
                                .child(
                                    with_text_style(
                                        div().child(progress_label(done, total)),
                                        typography::PARAGRAPH_10,
                                    )
                                    .flex_1()
                                    .text_color(tidal.text_30),
                                )
                                .child(control(
                                    format!("downloads-progress-cancel-{index}"),
                                    Icon::new(IconName::Close),
                                    messages::CANCEL_DOWNLOAD.text(),
                                    move |cx| {
                                        let collection = collection.clone();
                                        downloads.update(cx, |downloads, cx| {
                                            downloads.remove_collection(collection, cx)
                                        });
                                    },
                                )),
                        )
                        .child(bar(done as f32 / total.max(1) as f32, tidal))
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn queue_row(&self, index: usize, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some(downloads) = &self.downloads else {
            return div().into_any_element();
        };
        let state = downloads.read(cx);
        let Some(job) = state.queue().get(index).cloned() else {
            return div().into_any_element();
        };
        let Ok(track) = job.track_id.parse::<u64>() else {
            return div().into_any_element();
        };
        let progress = state.progress(track);
        let cover = job
            .meta
            .cover
            .clone()
            .map(|cover| model::Image(cover).url(80, 80));
        let cover = match cover {
            Some(url) => img(url)
                .size(px(QUEUE_COVER))
                .rounded(px(2.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size(px(QUEUE_COVER))
                .rounded(px(2.0))
                .bg(tidal.image_placeholder)
                .into_any_element(),
        };
        let status = status(index, &job, progress, tidal);
        let cancel = downloads.clone();
        let toggle = downloads.clone();
        let (glyph, hint) = match job.state {
            JobState::Waiting | JobState::Active => {
                ("pause-filled", messages::PAUSE_DOWNLOAD.text())
            }
            JobState::Paused => ("play-filled", messages::RESUME_DOWNLOAD.text()),
            JobState::Failed => ("repeat", messages::TRY_AGAIN.text()),
        };
        let glyph = icon(glyph, 16.0);
        let running = matches!(job.state, JobState::Waiting | JobState::Active);
        h_flex()
            .id(format!("downloads-queue-row-{index}"))
            .test_support()
            .w_full()
            .h(px(QUEUE_ROW))
            .items_center()
            .px(px(8.0))
            .gap(px(space::SCALE[3]))
            .rounded(px(radius::EXTRA_SMALL))
            .hover(|style| style.bg(tidal.fill_30))
            .child(cover)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        with_text_style(div().child(job.meta.title.clone()), typography::BODY)
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_color(tidal.text_10),
                    )
                    .child(
                        with_text_style(
                            div().child(job.meta.artists.join(", ")),
                            typography::PARAGRAPH_10,
                        )
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(tidal.text_30),
                    ),
            )
            .child(status)
            .child(
                h_flex()
                    .w(px(CONTROLS_WIDTH))
                    .flex_shrink_0()
                    .justify_end()
                    .gap(px(space::SCALE[2]))
                    .child(control(
                        format!("downloads-queue-cancel-{index}"),
                        Icon::new(IconName::Close),
                        messages::CANCEL_DOWNLOAD.text(),
                        move |cx| {
                            cancel.update(cx, |downloads, cx| downloads.cancel(track, cx));
                        },
                    ))
                    .child(control(
                        format!("downloads-queue-toggle-{index}"),
                        glyph,
                        hint,
                        move |cx| {
                            toggle.update(cx, |downloads, cx| {
                                if running {
                                    downloads.pause(track, cx);
                                } else {
                                    downloads.resume(track, cx);
                                }
                            });
                        },
                    )),
            )
            .into_any_element()
    }

    // ------------------------------------------------- coleções mantidas --

    /// Um grupo de cards para cada tipo de coleção mantida.
    fn kept_shelves(&self, tidal: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (Some(downloads), Some(stored)) = (&self.downloads, &self.stored) else {
            return Vec::new();
        };
        let queue = downloads.read(cx).queue();
        [
            (
                CollectionKind::Album,
                "albums",
                messages::ALBUMS_TITLE.text(),
            ),
            (
                CollectionKind::Playlist,
                "playlists",
                messages::PLAYLISTS_TITLE.text(),
            ),
            (CollectionKind::Mix, "mixes", messages::MIXES_TITLE.text()),
        ]
        .into_iter()
        .filter_map(|(kind, slug, title)| {
            let cards: Vec<CollectionCard> = stored
                .kept
                .iter()
                .filter(|(kept, _)| kept.collection.kind == kind)
                .filter_map(|(kept, held)| {
                    let (done, total) = counts(&kept.collection, held, queue);
                    let subtitle = if done < total {
                        progress_label(done, total)
                    } else {
                        messages::TRACKS.fill(total as u64, &[])
                    };
                    let cover = stored
                        .entries
                        .iter()
                        .filter(|entry| held.contains(&entry.track_id))
                        .find_map(|entry| entry.meta.cover.clone())
                        .or_else(|| {
                            queue
                                .iter()
                                .filter(|job| {
                                    job.contexts
                                        .iter()
                                        .any(|slot| slot.collection == kept.collection)
                                })
                                .find_map(|job| job.meta.cover.clone())
                        });
                    card(&kept.collection, &kept.title, subtitle, cover)
                })
                .collect();
            if cards.is_empty() {
                return None;
            }
            Some(
                v_flex()
                    .w_full()
                    .mt(px(32.0))
                    .gap(px(space::SCALE[3]))
                    .child(section_title(title.to_string(), tidal))
                    .child(cards::collection_grid(
                        &format!("downloads-kept-{slug}"),
                        cards,
                        cards::COLLECTION_CARD_WIDTH,
                        &self.router,
                        &self.player,
                        tidal,
                    ))
                    .into_any_element(),
            )
        })
        .collect()
    }
}

/// O card de uma coleção mantida.
fn card(
    collection: &CollectionRef,
    title: &str,
    subtitle: String,
    cover: Option<String>,
) -> Option<CollectionCard> {
    let id = collection.id.clone();
    let (route, play) = match collection.kind {
        CollectionKind::Album => {
            let id = model::AlbumId(id.parse().ok()?);
            (Route::Album(id), PlayContext::Album(id))
        }
        CollectionKind::Playlist => (
            Route::Playlist(model::PlaylistId(id.clone())),
            PlayContext::Playlist(model::PlaylistId(id)),
        ),
        CollectionKind::Mix => (
            Route::Mix(model::MixId(id.clone())),
            PlayContext::Mix(model::MixId(id)),
        ),
        CollectionKind::Track => return None,
    };
    Some(CollectionCard {
        cover: cover.map(|cover| cards::cover_url(&model::Image(cover))),
        round: false,
        wide: false,
        title: title.to_string(),
        subtitle,
        subtitle_lines: 1,
        meta: String::new(),
        explicit: false,
        text_height: 74.0,
        route,
        play,
        subject: None,
        extra: Some(CardExtra::Download(collection.clone())),
    })
}

/// Quantas faixas da coleção já estão no disco e quantas ela tem (as do
/// disco e as da fila).
fn counts(collection: &CollectionRef, held: &[String], queue: &[DownloadJob]) -> (usize, usize) {
    let held: HashSet<&str> = held.iter().map(String::as_str).collect();
    let waiting = queue
        .iter()
        .filter(|job| {
            job.contexts
                .iter()
                .any(|slot| slot.collection == *collection)
                && !held.contains(job.track_id.as_str())
        })
        .count();
    (held.len(), held.len() + waiting)
}

fn progress_label(done: usize, total: usize) -> String {
    messages::DOWNLOADING.fill(&[("done", &done), ("total", &total)])
}

/// A faixa guardada como a tabela a mostra: os nomes dos artistas sem os ids
/// (a loja não os tem).
fn track_of(entry: &DownloadEntry) -> Option<model::Track> {
    Some(model::Track {
        id: model::TrackId(entry.track_id.parse().ok()?),
        title: entry.meta.title.clone(),
        version: None,
        duration_secs: u32::try_from(entry.meta.duration_ms / 1000).unwrap_or(u32::MAX),
        track_number: 0,
        volume_number: 0,
        explicit: entry.meta.explicit,
        ai: entry.meta.ai,
        artists: entry
            .meta
            .artists
            .iter()
            .map(|name| model::ArtistRef {
                id: model::ArtistId(0),
                name: name.clone(),
                picture: None,
            })
            .collect(),
        album: entry.meta.album_id.parse().ok().map(|id| model::AlbumRef {
            id: model::AlbumId(id),
            title: entry.meta.album_title.clone(),
            cover: entry.meta.cover.clone().map(model::Image),
        }),
        quality: Some(entry.quality),
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    })
}

/// Por que o download falhou (a dica da linha).
fn failure(error: Option<JobError>) -> &'static str {
    match error {
        Some(JobError::DiskFull) => messages::FAILURE_DISK_FULL.text(),
        Some(JobError::Unavailable) => messages::FAILURE_UNAVAILABLE.text(),
        Some(JobError::Protected) => messages::FAILURE_PROTECTED.text(),
        Some(JobError::RateLimited) => messages::FAILURE_RATE_LIMITED.text(),
        Some(JobError::SignedOut) => messages::FAILURE_SIGNED_OUT.text(),
        Some(JobError::Lossy) => messages::FAILURE_LOSSY.text(),
        Some(JobError::Expired | JobError::Network) | None => messages::FAILURE_NETWORK.text(),
    }
}

/// A zona do estado: "Waiting", a porcentagem com a barra (ou o que já
/// chegou, sem total), "Paused" ou "Failed".
fn status(
    index: usize,
    job: &DownloadJob,
    progress: Option<(u64, Option<u64>)>,
    tidal: &Palette,
) -> AnyElement {
    let line = |text: String| {
        with_text_style(div().child(text), typography::PARAGRAPH_10).text_color(tidal.text_30)
    };
    let zone = v_flex()
        .id(format!("downloads-queue-status-{index}"))
        .w(px(STATUS_WIDTH))
        .flex_shrink_0()
        .gap(px(4.0));
    match (job.state, progress) {
        (JobState::Active, Some((written, Some(total)))) => {
            let done = (written as f32 / total.max(1) as f32).min(1.0);
            zone.child(line(format!("{:.0} %", done * 100.0)))
                .child(bar(done, tidal))
                .into_any_element()
        }
        (JobState::Active, Some((written, None))) if written > 0 => {
            zone.child(line(format_bytes(written))).into_any_element()
        }
        (JobState::Waiting | JobState::Active, _) => zone
            .child(line(messages::JOB_WAITING.text().into()))
            .into_any_element(),
        (JobState::Paused, _) => zone
            .child(line(messages::JOB_PAUSED.text().into()))
            .into_any_element(),
        (JobState::Failed, _) => {
            let why = failure(job.error);
            zone.child(line(messages::JOB_FAILED.text().into()).text_color(tidal.job_failed))
                .tooltip(move |window, cx| Tooltip::new(why).build(window, cx))
                .into_any_element()
        }
    }
}

/// A barra de 4 de altura.
fn bar(done: f32, tidal: &Palette) -> AnyElement {
    div()
        .w_full()
        .h(px(4.0))
        .rounded(px(2.0))
        .bg(tidal.progress_track)
        .child(
            div()
                .h_full()
                .w(relative(done.clamp(0.0, 1.0)))
                .rounded(px(2.0))
                .bg(tidal.accent),
        )
        .into_any_element()
}

/// Um botão de ícone da fila.
fn control(
    id: String,
    glyph: Icon,
    hint: &'static str,
    act: impl Fn(&mut App) + 'static,
) -> AnyElement {
    div()
        .id(id.clone())
        .aria_label(hint)
        .test_support()
        .child(
            Button::new(format!("{id}-button"))
                .rounded(px(radius::PILL))
                .ghost()
                .tooltip(hint)
                .icon(glyph.with_size(px(16.0)))
                .on_click(move |_, _, cx| act(cx)),
        )
        .into_any_element()
}

fn section_title(text: String, tidal: &Palette) -> gpui_kit::Div {
    with_text_style(div().child(text), typography::HEADING_20).text_color(tidal.text_10)
}

impl Render for DownloadsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let entries = self.stored.as_ref().map_or(0, |s| s.entries.len());
        let queue = self.queue_panel(&tidal, cx);
        let shelves = self.kept_shelves(&tidal, cx);
        let extras = queue.is_some() || !shelves.is_empty();
        let ready = self.stored.is_some();
        let mut usage = self.usage();
        if let Some(free) = self.free {
            usage = messages::DOWNLOADS_USAGE_FREE
                .fill(&[("usage", &usage), ("free", &format_bytes(free))]);
        }
        let controls = self.controls(entries > 0 || extras, &tidal, cx);
        v_flex()
            .id("downloads-page")
            .test_support()
            .w_full()
            .pt(px(space::SCALE[6]))
            .gap(px(space::SCALE[2]))
            .child(
                with_text_style(
                    div().child(messages::DOWNLOADED_TITLE.text()),
                    typography::PAGE_TITLE,
                )
                .text_color(tidal.text_10),
            )
            .when(ready, |column| {
                column.child(
                    with_text_style(
                        div()
                            .id("downloads-usage")
                            .aria_label(usage.clone())
                            .test_support()
                            .child(usage.clone()),
                        typography::BODY,
                    )
                    .text_color(tidal.text_30),
                )
            })
            .child(controls)
            .children(queue)
            .children(shelves)
            .when(entries > 0, |column| {
                column.child(
                    v_flex()
                        .w_full()
                        .mt(px(if extras { 32.0 } else { 8.0 }))
                        .gap(px(space::SCALE[3]))
                        .when(extras, |tracks| {
                            tracks
                                .child(section_title(messages::TRACKS_TITLE.text().into(), &tidal))
                        })
                        .child(
                            h_flex()
                                .gap(px(space::SCALE[3]))
                                .child(header::play_button("downloads-play", &self.table, cx))
                                .child(header::shuffle_button(
                                    "downloads-shuffle",
                                    &self.table,
                                    cx,
                                )),
                        )
                        .child(self.table.clone()),
                )
            })
            .when(ready && entries == 0 && !extras, |column| {
                column.child(offline::empty_state(
                    "downloads-empty",
                    "arrow-down-to-line",
                    messages::NO_DOWNLOADS.text(),
                    messages::NO_DOWNLOADS_HELP.text(),
                    None,
                    &tidal,
                ))
            })
    }
}
