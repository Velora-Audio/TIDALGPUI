/// Falhas da biblioteca local. A mensagem cita no máximo o nome do arquivo
/// do banco (hex do id da conta), nunca o caminho nem dados do usuário.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("não foi possível acessar o banco {file}: {reason}")]
    Io { file: String, reason: String },
    #[error("erro do SQLite em {file}: {reason}")]
    Sqlite { file: String, reason: String },
    #[error(
        "o banco {file} é de uma versão mais nova (esquema {found}; este app entende até {supported})"
    )]
    NewerSchema {
        file: String,
        found: u32,
        supported: u32,
    },
    #[error("a thread do banco foi encerrada")]
    Closed,
}
