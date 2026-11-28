//! Persistência local (SQLite): um banco por conta, aberto numa thread
//! dedicada; quem chama só espera uma resposta assíncrona.

mod db;
mod error;

pub use db::{Library, LibraryHandle};
pub use error::LibraryError;
pub use rusqlite::Connection;
