//! "Iniciar com o sistema" (autostart XDG) e a flag `--minimized`.
//!
//! O Linux lê `~/.config/autostart/*.desktop` no início da sessão: escrever
//! lá um `.desktop` que aponta para o executável atual faz o app abrir no
//! login. O arquivo é reescrito a cada início com a preferência ligada —
//! se o executável mudou de lugar (AppImage novo, `cargo install` em outro
//! prefixo), a entrada segue o novo lugar; com a preferência desligada, uma
//! entrada órfã é removida. A entrada carrega [`MINIMIZED_FLAG`]: um início
//! por login abre minimizado, nunca um início que a pessoa fez.
//!
//! macOS não tem item de login aqui e o Flatpak não escreve fora do sandbox,
//! então o módulo inteiro é `#[cfg(target_os = "linux")]` (o Windows, com o
//! valor `Run` do registro, e o macOS ficam como roteiro). Um perfil
//! alternativo também nunca registra nada: é cópia de teste, e uma entrada
//! para ele iniciaria em todo login. Os testes apontam o registro para
//! outro lugar com [`OVERRIDE_ENV`].

use std::path::{Path, PathBuf};

/// A flag que um início por login carrega.
pub const MINIMIZED_FLAG: &str = "--minimized";

/// Onde os testes registram em vez do lugar real: uma pasta qualquer.
pub const OVERRIDE_ENV: &str = "TIDALGPUI_AUTOSTART_TEST";

/// O nome do arquivo `.desktop` (o mesmo da instância única).
const FILE_NAME: &str = "tidalgpui.desktop";

/// Se esta plataforma pode iniciar o app no login: fora do Flatpak (que não
/// escreve fora do sandbox) e sem a sobreposição de teste.
pub fn supported() -> bool {
    if std::env::var_os(OVERRIDE_ENV).is_some() {
        return true;
    }
    std::env::var_os("FLATPAK_ID").is_none()
}

/// Uma entrada XDG autostart que roda `program`.
///
/// O caminho vai entre aspas, com `"`, `` ` ``, `$` e `\` escapados e `%`
/// dobrado (regra de `Exec`; um `%u` no caminho viraria a URL), e a flag
/// [`MINIMIZED_FLAG`] entra quando `minimized`.
pub fn desktop_entry(program: &Path, minimized: bool) -> String {
    let mut exec = crate::scheme::exec_quote(program);
    if minimized {
        exec.push(' ');
        exec.push_str(MINIMIZED_FLAG);
    }
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=TidalGPUI\n\
         GenericName=Music Player\n\
         Comment=A native TIDAL client\n\
         Exec={exec}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

/// A pasta da entrada: `$XDG_CONFIG_HOME/autostart` (ou
/// `$HOME/.config/autostart`) — o lugar que a especificação XDG autostart
/// manda, não o diretório do app —, ou a pasta do [`OVERRIDE_ENV`].
fn folder() -> Result<PathBuf, String> {
    if let Some(folder) = std::env::var_os(OVERRIDE_ENV) {
        return Ok(PathBuf::from(folder));
    }
    let base = directories::BaseDirs::new().ok_or("sem diretório de configuração do usuário")?;
    Ok(base.config_dir().join("autostart"))
}

/// O programa que o login deve rodar: o AppImage (`$APPIMAGE` sobrevive ao
/// fim do processo) ou o executável atual — trocando o binário embrulhado
/// do Nix pelo wrapper, como o `.desktop` do esquema faz.
fn program() -> Option<PathBuf> {
    if let Some(appimage) = std::env::var_os("APPIMAGE").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(appimage));
    }
    std::env::current_exe()
        .ok()
        .map(|exe| crate::scheme::unwrap_nix_wrapper(&exe))
}

/// Aplica a preferência no início do app: liga (e atualiza) a entrada quando
/// `enabled`, remove quando não. Um perfil alternativo (`profile` não vazio)
/// nunca registra nada.
pub fn sync(enabled: bool, minimized: bool, profile: &str) -> Result<(), String> {
    if !profile.trim().is_empty() {
        return Ok(());
    }
    apply(enabled, minimized)
}

/// Liga o autostart (reescreve a entrada, seguindo o executável atual).
pub fn enable(minimized: bool) -> Result<(), String> {
    apply(true, minimized)
}

/// Desliga o autostart (remove a entrada; ausente já está feito).
pub fn disable() -> Result<(), String> {
    apply(false, false)
}

/// A entrada está no lugar, apontando para este programa (com ou sem a
/// flag [`MINIMIZED_FLAG`])?
pub fn is_enabled() -> bool {
    let Ok(file) = file() else {
        return false;
    };
    let Some(program) = program() else {
        return false;
    };
    std::fs::read_to_string(&file)
        .is_ok_and(|text| text.contains(&format!("Exec={}", crate::scheme::exec_quote(&program))))
}

fn file() -> Result<PathBuf, String> {
    Ok(folder()?.join(FILE_NAME))
}

fn apply(enabled: bool, minimized: bool) -> Result<(), String> {
    let file = file()?;
    if !enabled {
        return match std::fs::remove_file(&file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        };
    }
    let program = program().ok_or("não achei o programa para o login iniciar")?;
    let entry = desktop_entry(&program, minimized);
    // Igual ao que já está lá: nada a fazer — o arquivo não é reescrito a
    // cada início (o mtime fica, e um diretório só de leitura não vira erro).
    if std::fs::read_to_string(&file).is_ok_and(|current| current == entry) {
        return Ok(());
    }
    crate::fs::write_atomic(&file, entry.as_bytes()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// Os testes deste módulo mexem em variáveis de ambiente (globais ao
    /// processo, que o cargo roda em paralelo): o mutex serializa os que
    /// mexem, e cada um limpa ao sair.
    fn env_lock() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn autostart_entry_written_atomically_and_idempotent() {
        let _guard = env_lock();
        let folder = tempfile::tempdir().expect("diretório temporário");
        // SAFETY: os testes deste módulo (serializados pelo mutex) são os
        // únicos a ler a variável nesta prova.
        unsafe { std::env::set_var(OVERRIDE_ENV, folder.path()) };

        // A primeira escrita: a entrada no lugar, com a flag do login.
        sync(true, true, "").expect("escreve a entrada");
        let file = folder.path().join(FILE_NAME);
        let text = std::fs::read_to_string(&file).expect("arquivo gravado");
        assert!(text.starts_with("[Desktop Entry]\n"), "{text}");
        assert!(
            text.contains(&format!("Exec=\"{}\" --minimized\n", exe_for_test())),
            "{text}"
        );
        assert!(text.contains("X-GNOME-Autostart-enabled=true\n"), "{text}");
        // Atômica: gravação tmp+rename não deixa temporário para trás.
        let names: Vec<_> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [file.file_name().unwrap()], "sem temporários");

        // Idempotente: com o diretório só para leitura, o segundo sync com
        // o mesmo conteúdo NÃO tenta escrever (compare-before-write) — se
        // tentasse, o temporário falharia por falta de permissão.
        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o500))
            .expect("diretório só de leitura");
        sync(true, true, "").expect("conteúdo igual não reescreve");

        // De volta à escrita: tirar a flag refaz o arquivo.
        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o700))
            .expect("diretório gravável");
        sync(true, false, "").expect("refaz sem a flag");
        let text = std::fs::read_to_string(&file).expect("arquivo");
        assert!(!text.contains(MINIMIZED_FLAG), "{text}");
        assert!(is_enabled(), "a entrada aponta para este programa");

        // Desligar remove; remover de novo já está feito; perfil nunca registra.
        disable().expect("remove");
        assert!(!file.exists(), "desligar remove a entrada");
        assert!(!is_enabled());
        disable().expect("ausente já está feito");
        sync(true, true, "dev").expect("perfil não registra");
        assert!(!file.exists(), "perfil alternativo não escreve");

        // SAFETY: fim da prova; ninguém mais lê a variável.
        unsafe { std::env::remove_var(OVERRIDE_ENV) };
    }

    #[test]
    fn autostart_unsupported_on_flatpak() {
        let _guard = env_lock();
        // SAFETY: os testes deste módulo (serializados pelo mutex) são os
        // únicos a ler as variáveis nesta prova.
        unsafe { std::env::remove_var(OVERRIDE_ENV) };
        unsafe { std::env::set_var("FLATPAK_ID", "com.tidalgpui.TidalGPUI") };
        assert!(!supported(), "Flatpak não escreve fora do sandbox");
        unsafe { std::env::remove_var("FLATPAK_ID") };
        assert!(supported(), "Linux sem Flatpak: suportado");
    }

    /// O caminho do executável que o teste espera no `Exec`: o `current_exe`
    /// real (o teste roda no binário de teste, com caminho que pode conter
    /// espaços — as aspas/escapes servem para isso).
    fn exe_for_test() -> String {
        std::env::current_exe()
            .map(|exe| exe.to_string_lossy().into_owned())
            .expect("executável do teste")
    }
}
