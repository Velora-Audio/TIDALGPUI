//! Registro de um esquema de link (`tidal://`) no desktop Linux.
//!
//! O desktop entrega o link ao programa que o `.desktop` declara para
//! `x-scheme-handler/<esquema>`, com a URL no lugar de `%u`. O arquivo mora no
//! diretório de aplicativos do usuário e é refeito a cada início: se o
//! executável mudou de lugar (AppImage novo, `cargo install` em outro prefixo),
//! o link continua chegando ao programa certo. macOS (`CFBundleURLTypes`) e
//! Windows (chave `HKCU\Software\Classes`) ficam como roteiro.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// O que registrar.
#[derive(Debug, Clone, Copy)]
pub struct SchemeHandler<'a> {
    /// Nome do arquivo sem `.desktop` (`tidalgpui`).
    pub file_stem: &'a str,
    /// Nome mostrado nos menus.
    pub name: &'a str,
    /// O esquema, sem `:` (`tidal`).
    pub scheme: &'a str,
}

/// Registra o esquema para o executável atual, no diretório de aplicativos do
/// usuário (`$XDG_DATA_HOME/applications`).
///
/// Só escreve se o conteúdo mudou; quando escreveu, atualiza em segundo plano
/// o banco de MIME do desktop. Falhas são só registradas: um link que não
/// abre o app não pode impedir o app de abrir. Sob Flatpak o pacote já exporta
/// o próprio `.desktop`, então nada é feito.
pub fn register(handler: &SchemeHandler<'_>) {
    if std::env::var_os("FLATPAK_ID").is_some() {
        return;
    }
    let Some(base) = directories::BaseDirs::new() else {
        log::warn!("sem diretório de dados do usuário; o esquema não foi registrado");
        return;
    };
    let applications = base.data_dir().join("applications");
    let Some(program) = program() else {
        log::warn!("sem caminho do executável; o esquema não foi registrado");
        return;
    };
    match register_in(&applications, handler, &program) {
        Ok(true) => refresh_desktop_caches(applications, handler),
        Ok(false) => {}
        Err(error) => log::warn!("não foi possível registrar o esquema: {error}"),
    }
}

/// `$APPIMAGE` (o executável de dentro do AppImage some ao sair) ou o
/// executável atual — trocando o binário embrulhado do Nix pelo wrapper.
pub(crate) fn program() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .map(|exe| unwrap_nix_wrapper(&exe))
        })
}

/// O `wrapProgram` do nixpkgs move o binário para `.<nome>-wrapped` e põe no
/// lugar um script que monta o ambiente (bibliotecas, Vulkan, ALSA). O
/// `current_exe` aponta para o embrulhado; o `.desktop` precisa do wrapper
/// irmão, senão o app abre sem esse ambiente. Compartilhado com o autostart
/// (a entrada de login segue o mesmo executável).
pub(crate) fn unwrap_nix_wrapper(exe: &Path) -> PathBuf {
    let wrapper = exe
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix('.'))
        .and_then(|name| name.strip_suffix("-wrapped"))
        .filter(|name| !name.is_empty())
        .map(|name| exe.with_file_name(name));
    match wrapper {
        Some(path) if path.is_file() => path,
        _ => exe.to_path_buf(),
    }
}

/// Escreve `<applications>/<stem>.desktop` se o texto mudou; `true` quando
/// escreveu.
fn register_in(
    applications: &Path,
    handler: &SchemeHandler<'_>,
    program: &Path,
) -> io::Result<bool> {
    let path = applications.join(format!("{}.desktop", handler.file_stem));
    let entry = desktop_entry(handler, program);
    if std::fs::read_to_string(&path).is_ok_and(|current| current == entry) {
        return Ok(false);
    }
    crate::fs::write_atomic(&path, entry.as_bytes())?;
    Ok(true)
}

fn desktop_entry(handler: &SchemeHandler<'_>, program: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={name}\n\
         GenericName=Music Player\n\
         Comment=A native TIDAL client\n\
         Exec={exec} %u\n\
         Terminal=false\n\
         Categories=AudioVideo;Audio;Player;Music;\n\
         MimeType=x-scheme-handler/{scheme};\n",
        name = handler.name,
        exec = exec_quote(program),
        scheme = handler.scheme,
    )
}

/// O programa como argumento de `Exec`: entre aspas, com `"`, `` ` ``, `$` e
/// `\` escapados e `%` dobrado (senão um `%u` no caminho viraria a URL).
/// Compartilhado com o autostart (a entrada de login usa a mesma regra).
pub(crate) fn exec_quote(program: &Path) -> String {
    let mut quoted = String::from("\"");
    for c in program.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// `update-desktop-database` e `xdg-mime default`, numa thread: o início do
/// app não espera ferramentas externas, e a ausência delas não é erro.
fn refresh_desktop_caches(applications: PathBuf, handler: &SchemeHandler<'_>) {
    let desktop_file = format!("{}.desktop", handler.file_stem);
    let mime = format!("x-scheme-handler/{}", handler.scheme);
    let spawned = std::thread::Builder::new()
        .name("desktop-platform-scheme".to_owned())
        .spawn(move || {
            run_best_effort("update-desktop-database", [applications.into_os_string()]);
            run_best_effort(
                "xdg-mime",
                ["default".into(), desktop_file.into(), mime.into()],
            );
        });
    if let Err(error) = spawned {
        log::warn!("não foi possível atualizar o banco de MIME: {error}");
    }
}

fn run_best_effort<const N: usize>(tool: &str, args: [OsString; N]) {
    match Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => log::warn!("{tool} terminou com {status}"),
        Err(error) => log::warn!("{tool} indisponível: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANDLER: SchemeHandler<'static> = SchemeHandler {
        file_stem: "tidalgpui",
        name: "TidalGPUI",
        scheme: "tidal",
    };

    /// O binário embrulhado do Nix cede ao wrapper irmão; sem wrapper (ou
    /// nome comum), o próprio executável fica.
    #[test]
    fn nix_wrapped_exe_points_at_wrapper() {
        // #given
        let temp = tempfile::tempdir().expect("diretório temporário");
        let wrapped = temp.path().join(".tidalgpui-wrapped");
        let wrapper = temp.path().join("tidalgpui");
        std::fs::write(&wrapped, b"").expect("binário");

        // #when / #then: sem o wrapper ao lado, nada muda
        assert_eq!(unwrap_nix_wrapper(&wrapped), wrapped);

        std::fs::write(&wrapper, b"").expect("wrapper");
        assert_eq!(unwrap_nix_wrapper(&wrapped), wrapper);
        assert_eq!(unwrap_nix_wrapper(&wrapper), wrapper);
    }

    /// O `.desktop` declara o esquema e recebe a URL em `%u`; refeito só
    /// quando o conteúdo muda.
    #[test]
    fn desktop_entry_registered_with_mimetype() {
        // #given
        let temp = tempfile::tempdir().expect("diretório temporário");
        let applications = temp.path().join("applications");
        let program = Path::new("/opt/tidal gpui/bin/tidalgpui");

        // #when
        let first = register_in(&applications, &HANDLER, program).expect("grava");
        let second = register_in(&applications, &HANDLER, program).expect("confere");
        let moved =
            register_in(&applications, &HANDLER, Path::new("/usr/bin/tidalgpui")).expect("refaz");

        // #then
        assert!(first, "a primeira execução escreve");
        assert!(!second, "conteúdo igual não reescreve");
        assert!(moved, "o executável mudou de lugar: refaz");
        let text = std::fs::read_to_string(applications.join("tidalgpui.desktop"))
            .expect("arquivo gravado");
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("\nMimeType=x-scheme-handler/tidal;\n"));
        assert!(text.contains("\nExec=\"/usr/bin/tidalgpui\" %u\n"));
        let names: Vec<_> = std::fs::read_dir(&applications)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["tidalgpui.desktop"], "sem temporários sobrando");
    }

    #[test]
    fn exec_path_is_quoted_and_escaped() {
        assert_eq!(
            exec_quote(Path::new("/opt/a b/$x`y\"z\\w%u")),
            r#""/opt/a b/\$x\`y\"z\\w%%u""#
        );
    }
}
