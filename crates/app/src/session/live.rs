//! Diagnóstico ao vivo das páginas de álbum, contra o TIDAL de verdade e a
//! sessão guardada no cofre. Ignorado por padrão:
//!
//! ```text
//! cargo test -p tidalgpui -- --ignored --nocapture album_pages_live
//! ```
//!
//! Só lê: as configurações do app e o grant do cofre, nunca grava nem
//! renova o token (o endpoint de token aponta para um endereço morto). Com o
//! token vencido, abra o app para renová-lo e rode de novo.
//!
//! A saída traz apenas o resultado de cada chamada (status ou variante do
//! [`ApiError`]) e dados de catálogo (título e, na busca, o id do álbum).

use std::time::{SystemTime, UNIX_EPOCH};

use desktop_platform::secrets::KeyringStore;

use super::*;

/// "Random Access Memories" na fixture do `tidal`.
const FIXTURE_ALBUM: u64 = 77_646_164;

/// O resultado de uma chamada, sem mensagem de erro, corpo ou URL.
fn outcome<T>(result: &Result<T, ApiError>, title: impl FnOnce(&T) -> String) -> String {
    match result {
        Ok(value) => format!("200 \"{}\"", title(value)),
        Err(ApiError::Status {
            status, sub_status, ..
        }) => format!("ApiError::Status {status} subStatus={sub_status:?}"),
        Err(ApiError::NotSignedIn) => "ApiError::NotSignedIn".into(),
        Err(ApiError::SignInExpired) => "ApiError::SignInExpired".into(),
        Err(ApiError::RateLimited(_)) => "ApiError::RateLimited".into(),
        Err(ApiError::Network(_)) => "ApiError::Network".into(),
        Err(ApiError::Offline) => "ApiError::Offline".into(),
        Err(ApiError::Decode(_)) => "ApiError::Decode".into(),
        Err(ApiError::StreamProtected) => "ApiError::StreamProtected".into(),
    }
}

/// As duas chamadas da página de álbum.
async fn album_page(api: &TidalApi, label: &str, id: model::AlbumId) {
    let album = api.album(id).await;
    println!(
        "album({label}): {}",
        outcome(&album, |album| album.title.clone())
    );
    let tracks = api.album_tracks(id, 0, 100).await;
    println!(
        "album_tracks({label}): {}",
        outcome(&tracks, |page| format!("{} faixas", page.items.len()))
    );
}

#[test]
#[ignore = "fala com o TIDAL com a sessão do cofre"]
fn album_pages_live() {
    let dirs = desktop_platform::paths::AppDirs::for_app("com", "tidalgpui", "TidalGPUI")
        .expect("diretórios do usuário");
    let settings = Settings::load(&dirs);
    let json = KeyringStore::new("tidalgpui")
        .load(VAULT_KEY)
        .expect("cofre do sistema acessível")
        .expect("há um login guardado");
    // Sem a mensagem do serde: ela pode ecoar um valor do grant.
    let Ok(stored) = serde_json::from_str::<StoredGrant>(&json) else {
        panic!("o login guardado não é legível");
    };
    assert_eq!(stored.version, STORE_VERSION, "versão do envelope");
    let grant = stored.grant;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs();
    assert!(
        !grant.needs_refresh(now),
        "o token está vencido; abra o app para renová-lo"
    );
    let http = build_client(&settings.http_config(crate::USER_AGENT)).expect("cliente HTTP");
    let endpoints = Endpoints {
        auth: "http://127.0.0.1:9/sem-renovacao".into(),
        ..Endpoints::default()
    };
    let persist: PersistGrant = Arc::new(|_| {});
    let tokens = Tokens::new(grant, http.clone(), endpoints.clone(), persist);
    println!("país da conta: {}", tokens.country_code());
    let api = TidalApi::new(http, endpoints, tokens);

    crate::runtime::runtime().block_on(async {
        album_page(&api, "77646164", model::AlbumId(FIXTURE_ALBUM)).await;
        let favorites = api.favorite_albums(0, 50).await;
        println!(
            "favorite_albums(0): {}",
            outcome(&favorites, |page| format!("{} álbuns", page.items.len()))
        );
        match favorites
            .ok()
            .and_then(|page| page.items.into_iter().next())
        {
            Some(album) => {
                println!("primeiro favorito: \"{}\"", album.title);
                album_page(&api, "primeiro favorito", album.id).await;
            }
            None => println!("a conta não devolveu álbum favorito"),
        }
        // Um id que o catálogo da conta oferece para o mesmo disco.
        let query = "Daft Punk Random Access Memories";
        let search = api.search_v2(query, 10).await;
        println!(
            "search: {}",
            outcome(&search, |results| format!(
                "{} álbuns",
                results.albums.items.len()
            ))
        );
        let found = search.ok().and_then(|results| {
            results
                .albums
                .items
                .into_iter()
                .find(|album| album.title.starts_with("Random Access Memories"))
        });
        if let Some(album) = found {
            println!("na busca: id {} \"{}\"", album.id.0, album.title);
            album_page(&api, "da busca", album.id).await;
        }
    });
}
