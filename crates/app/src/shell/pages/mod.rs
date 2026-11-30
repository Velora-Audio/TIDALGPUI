//! As telas da coluna principal, por rota (T10–T12): a Home mora em
//! [`home`], o álbum em [`album`] e a playlist em [`playlist`] (T11); a
//! tabela de faixas compartilhada é a [`track_table`] e os cards
//! compartilhados são a [`cards`] (T12). Artista, mix, shelf, coleção e
//! busca chegam em T12 e o dispatch delas é o `content_area` da shell.

pub mod activity;
pub mod album;
pub mod album_credits;
pub mod artist;
pub mod artist_section;
pub mod blocked;
pub mod cards;
pub mod collection;
pub mod cover_backdrop;
pub mod downloads;
pub mod equalizer;
pub mod explore;
pub mod feed;
mod grid;
pub mod header;
pub mod hero;
pub mod history;
pub mod home;
pub mod mix;
mod page_list;
pub mod playlist;
pub mod profile;
pub mod radio;
pub mod save_later;
pub mod search;
pub mod selection;
pub mod settings;
pub mod shelf;
pub mod track_table;
pub mod uploads;
pub mod video;
