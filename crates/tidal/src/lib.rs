//! Cliente da API TIDAL.

pub mod account;
pub mod api;
pub mod auth;
pub mod catalog;
pub mod config;
mod dto;
pub mod error;
pub mod http;
#[cfg(any(test, feature = "test-support"))]
pub mod test_server;
pub mod tokens;
