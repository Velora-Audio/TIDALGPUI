//! Cliente da API TIDAL.

pub mod auth;
pub mod config;
#[cfg(any(test, feature = "test-support"))]
pub mod test_server;
