//! Cliente da API TIDAL.

pub mod api;
pub mod auth;
pub mod config;
pub mod error;
pub mod http;
#[cfg(any(test, feature = "test-support"))]
pub mod test_server;
pub mod tokens;
