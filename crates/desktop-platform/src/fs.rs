//! Gravação de arquivos atômica e com permissões restritas.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Grava `bytes` em `path` de forma atômica: cria o diretório pai, grava num
/// temporário no mesmo diretório, sincroniza e renomeia sobre o destino.
///
/// No Unix, também sincroniza o diretório pai depois do rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_inner(path, bytes, None)
}

/// Igual a [`write_atomic`], mas no Unix o arquivo fica com permissão `0o600`
/// (só o dono lê e escreve) antes do rename.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_inner(path, bytes, Some(0o600))
}

fn write_inner(path: &Path, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let Some(file_name) = path.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "o caminho não termina em um arquivo",
        ));
    };
    fs::create_dir_all(&dir)?;

    let (temp_path, temp) = open_temp(&dir, file_name)?;
    match write_via_temp(&temp_path, &dir, path, temp, bytes, mode) {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fs::remove_file(&temp_path);
            Err(err)
        }
    }
}

fn write_via_temp(
    temp_path: &Path,
    dir: &Path,
    dest: &Path,
    mut temp: File,
    bytes: &[u8],
    mode: Option<u32>,
) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;

        temp.set_permissions(fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;

    temp.write_all(bytes)?;
    temp.sync_all()?;
    drop(temp);
    fs::rename(temp_path, dest)?;

    #[cfg(unix)]
    if let Ok(dir_file) = fs::File::open(dir) {
        let _ = dir_file.sync_all();
    }
    Ok(())
}

/// Abre com exclusividade um temporário no mesmo diretório do destino, para o
/// rename acontecer dentro do mesmo sistema de arquivos.
fn open_temp(dir: &Path, file_name: &OsStr) -> io::Result<(PathBuf, File)> {
    let base = format!(".{}.tmp", file_name.to_string_lossy());
    let mut attempt = 0u64;
    loop {
        let candidate = dir.join(if attempt == 0 {
            base.clone()
        } else {
            format!("{base}.{attempt}")
        });
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn write_atomic_creates_parent_and_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b/f.json");
        write_atomic(&path, b"x").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"x");
    }

    #[test]
    fn write_atomic_replaces_existing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.json");
        write_atomic(&path, b"1").unwrap();
        write_atomic(&path, b"2").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"2");
    }

    #[test]
    fn write_atomic_leaves_no_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.json");
        write_atomic(&path, b"x").unwrap();
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["f.json".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn write_private_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.json");
        write_private(&path, b"v").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
