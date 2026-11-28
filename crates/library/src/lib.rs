//! Persistência local (SQLite): um banco por conta, aberto numa thread
//! dedicada; quem chama só espera uma resposta assíncrona.

mod db;
mod downloads;
mod error;
mod favorites;
mod listens;
mod queue;
mod recent_searches;
mod stats;
#[cfg(test)]
mod testing;
mod uploads;

pub use db::{Library, LibraryHandle};
pub use downloads::{
    CollectionKind, CollectionRef, CollectionSlot, Container, DownloadEntry, DownloadMeta,
    DownloadStore, NewDownload, PartFile,
};
pub use error::LibraryError;
pub use favorites::{FavoriteRow, FavoritesState, FavoritesSync};
pub use jiff::tz::TimeZone;
pub use listens::{
    HistoryCursor, HistoryPage, Listen, ListenOrigin, ListenOutcome, ListenSource, NewListen,
    SAME_PLAY_MS, STREAM_AFTER_MS, is_stream,
};
pub use queue::{DownloadJob, JobError, JobState, KeptCollection, PauseReason};
pub use recent_searches::{RECENT_SEARCHES_CAP, RecentKind, RecentSearch};
pub use rusqlite::Connection;
pub use stats::{
    Granularity, PeriodTotals, StatsQuery, StatsRange, StatsReport, TopEntry, Totals, report,
};
pub use uploads::{NewUpload, UploadFault, UploadJob, UploadRemote, UploadState, UploadStore};
