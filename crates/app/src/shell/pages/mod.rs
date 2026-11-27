//! As telas da coluna principal, por rota (T10–T12): a Home mora em
//! [`home`] e o álbum em [`album`] (T11); a tabela de faixas
//! compartilhada é a [`track_table`]. Playlist (T11), artista, mix,
//! shelf, coleção e busca chegam depois e o dispatch delas é o
//! `content_area` da shell.

pub mod album;
pub mod home;
pub mod track_table;
