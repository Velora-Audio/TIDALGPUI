//! Cliente da API TIDAL.

pub mod account;
pub mod activity;
pub mod api;
pub mod auth;
pub mod catalog;
pub mod collection;
pub mod config;
pub mod download;
mod dto;
pub mod error;
pub mod events;
pub mod feed;
pub mod http;
pub mod lyrics;
pub mod pages;
pub mod playback;
pub mod playlist_edit;
pub mod save_later;
pub mod search;
#[cfg(any(test, feature = "test-support"))]
pub mod test_server;
pub mod tokens;
pub mod upload;
