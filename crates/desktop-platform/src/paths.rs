//! Diretórios de aplicação independentes de plataforma.

use std::path::{Path, PathBuf};

/// Diretórios de dados do aplicativo: configuração, estado e cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    /// Configurações do usuário (podem ser sincronizadas pelo SO).
    pub config: PathBuf,
    /// Estado que persiste entre execuções, mas não é configuração.
    pub state: PathBuf,
    /// Dados descartáveis (cache).
    pub cache: PathBuf,
}

impl AppDirs {
    /// Diretórios padrão do SO para um aplicativo identificado por
    /// `qualifier`/`organization`/`application`; `None` se o SO não os define.
    ///
    /// No Linux (XDG): `config_dir`, `cache_dir` e `state_dir`; sem `state_dir`
    /// (ou em outros sistemas), usa `data_local_dir` como estado.
    pub fn for_app(qualifier: &str, organization: &str, application: &str) -> Option<AppDirs> {
        let dirs = directories::ProjectDirs::from(qualifier, organization, application)?;
        Some(AppDirs {
            config: dirs.config_dir().to_path_buf(),
            state: dirs
                .state_dir()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| dirs.data_local_dir().to_path_buf()),
            cache: dirs.cache_dir().to_path_buf(),
        })
    }

    /// Diretórios enraizados em `root` (`root/config`, `root/state`, `root/cache`).
    ///
    /// Para testes e perfis alternativos.
    pub fn under(root: &Path) -> AppDirs {
        AppDirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_builds_three_dirs() {
        let dirs = AppDirs::under(Path::new("/r"));
        assert_eq!(dirs.config, PathBuf::from("/r/config"));
        assert_eq!(dirs.state, PathBuf::from("/r/state"));
        assert_eq!(dirs.cache, PathBuf::from("/r/cache"));
    }
}
