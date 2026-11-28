//! A biblioteca local da conta que está na sessão: abre o banco dela
//! (`state/library/<hex>.sqlite`), traz o `listens.jsonl` de antes e o
//! deixa de lado. Quem decide quando abrir e fechar é o [`crate::player`],
//! que observa a sessão.

use std::path::Path;

use tidalgpui_library::{LibraryError, LibraryHandle};

/// A pasta dos bancos, dentro do dir de state.
pub const LIBRARY_DIR: &str = "library";
/// Onde o log antigo fica depois de importado.
const IMPORTED_FILE: &str = "listens.jsonl.imported";

/// Abre a biblioteca da conta `user` e importa o log local antigo.
///
/// O `listens.jsonl` nunca teve conta: vira da primeira conta que abrir a
/// biblioteca (na prática, a única que o usou) e é renomeado em seguida,
/// para que outra conta não o importe de novo. O marcador no banco
/// (por conta) garante que a mesma conta também não importe duas vezes.
pub async fn open(state_dir: &Path, user: u64) -> Result<LibraryHandle, LibraryError> {
    let dir = state_dir.join(LIBRARY_DIR);
    let account = user.to_string();
    let library =
        tokio::task::spawn_blocking(move || tidalgpui_library::Library::open(&dir, &account))
            .await
            .map_err(|_| LibraryError::Closed)??;
    let log = state_dir.join(crate::play_report::LISTENS_FILE);
    match library.import_listens_jsonl(&log).await {
        Ok(Some(count)) => {
            if count > 0 {
                log::info!("{count} escutas do log antigo importadas para a biblioteca");
            }
            if let Err(error) = std::fs::rename(&log, state_dir.join(IMPORTED_FILE))
                && error.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("não foi possível pôr o log antigo de lado: {error}");
            }
        }
        Ok(None) => {}
        // A biblioteca abriu; só o log antigo não saiu. Tenta de novo no próximo login.
        Err(error) => log::warn!("não foi possível importar o log antigo de escutas: {error}"),
    }
    Ok(library)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_791_763_200_000;

    #[tokio::test]
    async fn the_old_log_goes_to_the_first_account_and_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join(crate::play_report::LISTENS_FILE);
        let line = |t: i64, tr: u32| {
            format!(r#"{{"t":{t},"l":120000,"d":200000,"c":false,"s":true,"tr":"{tr}"}}"#)
        };
        std::fs::write(
            &log,
            format!("{}\n{}\n{{\"t\"", line(T0, 1), line(T0 + 1000, 2)),
        )
        .unwrap();

        let first = open(dir.path(), 42).await.unwrap();
        assert_eq!(first.history(None, 10).await.unwrap().items.len(), 2);
        assert!(!log.exists(), "o log antigo foi posto de lado");
        assert!(dir.path().join(IMPORTED_FILE).exists());
        assert!(dir.path().join(LIBRARY_DIR).join("2a.sqlite").exists());

        // Outra conta não herda o log.
        let second = open(dir.path(), 43).await.unwrap();
        assert!(second.history(None, 10).await.unwrap().items.is_empty());
        // Reabrir a primeira não duplica.
        drop(first);
        let again = open(dir.path(), 42).await.unwrap();
        assert_eq!(again.history(None, 10).await.unwrap().items.len(), 2);
    }
}
