//! Espaço livre em disco.

use std::path::{Path, PathBuf};

/// A pasta mais próxima de `path` que existe (ela mesma, ou o ancestral).
pub fn nearest_existing(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.is_dir())
        .map(Path::to_path_buf)
}

/// Bytes que um usuário comum ainda pode gravar no volume de `path`. A pasta
/// pode nem existir ainda: a resposta vem do ancestral mais próximo que
/// existe. `None` quando o sistema não responde.
pub fn available_space(path: &Path) -> Option<u64> {
    let dir = nearest_existing(path)?;
    free_bytes(&dir)
}

#[cfg(unix)]
fn free_bytes(dir: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::mem::MaybeUninit;
    use std::os::unix::ffi::OsStrExt;

    let c_path = CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `c_path` é uma string C válida e `stat` é gravado pelo `statvfs`
    // inteiro quando ele devolve 0; só então é lido.
    let stat = unsafe {
        if libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return None;
        }
        stat.assume_init()
    };
    #[allow(clippy::unnecessary_cast)] // os tipos variam por plataforma
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

/// Windows ainda não responde (`GetDiskFreeSpaceExW` fica para quando o
/// portar): quem chama trata `None` como "desconhecido".
#[cfg(not(unix))]
fn free_bytes(_dir: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_is_answered_through_the_nearest_existing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("offline/42/ainda/nao/existe");
        assert_eq!(nearest_existing(&missing).as_deref(), Some(dir.path()));
        assert_eq!(nearest_existing(dir.path()).as_deref(), Some(dir.path()));

        let through_missing = available_space(&missing).expect("o volume responde");
        let direct = available_space(dir.path()).expect("o volume responde");
        assert!(through_missing > 0);
        // O mesmo volume: as duas leituras só diferem pelo que outros processos gravam.
        assert!(through_missing.abs_diff(direct) < 64 * 1024 * 1024);
    }
}
