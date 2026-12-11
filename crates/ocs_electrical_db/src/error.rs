//! O único tipo de erro que todo armazenamento retorna.

use std::fmt;
use std::path::PathBuf;

use crate::store::DbKind;

/// Alias de resultado usado em todo o crate.
pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Por que uma operação de armazenamento falhou.
///
/// As variantes fazem parte do contrato: quem chama distingue "o arquivo não
/// está lá" ([`StoreError::Missing`]) de "o arquivo está danificado"
/// ([`StoreError::Corrupt`]) porque o plano proíbe recriar em silêncio um
/// banco permanente ausente ou danificado (§5.3.2).
#[derive(Debug)]
pub enum StoreError {
    /// Abrir um banco que não existe. Bancos permanentes nunca são criados
    /// implicitamente ao abrir.
    Missing(PathBuf),
    /// Criar um banco por cima de um arquivo existente.
    AlreadyExists(PathBuf),
    /// O arquivo é um banco de outro tipo (ou nem é um dos nossos).
    /// `found` é `None` quando ele não carrega nenhum id de aplicação do OpenCAD Studio.
    WrongKind {
        expected: DbKind,
        found: Option<DbKind>,
    },
    /// O arquivo não é um banco SQLite legível, ou um instantâneo está malformado.
    Corrupt(String),
    /// O banco foi gravado por um esquema mais novo do que esta compilação conhece.
    NewerSchema {
        kind: DbKind,
        found: u32,
        supported: u32,
    },
    /// O índice derivado pertence a outro projeto.
    ProjectMismatch { expected: String, found: String },
    /// Uma migração de esquema falhou. O banco foi revertido (e, quando só a
    /// transação não podia garantir isso, restaurado a partir de `backup`);
    /// ele continua na versão `from`.
    Migration {
        kind: DbKind,
        from: u32,
        to: u32,
        message: String,
        backup: Option<PathBuf>,
        restored_from_backup: bool,
    },
    /// Uma migração quebrou sua transação e a restauração automática falhou.
    /// O arquivo permanente pode estar ausente/danificado; mantenha o backup
    /// verificado e exija recuperação explícita, nunca crie um substituto vazio.
    Recovery {
        path: PathBuf,
        backup: PathBuf,
        message: String,
    },
    /// Um registro citado por uma operação não existe.
    NotFound { what: &'static str, key: String },
    /// Uma operação quebraria um invariante (referência pendente, um registro
    /// dependente, uma chave única duplicada). Nada foi gravado.
    Conflict(String),
    /// Uma operação carrega um valor inválido. Nada foi gravado.
    Invalid(String),
    /// Um texto que deveria ser um GUID não é.
    InvalidGuid(String),
    /// Falha do sistema de arquivos em torno do banco (backups, restaurações).
    Io(std::io::Error),
    /// Qualquer outra falha do backend.
    Backend(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(path) => write!(f, "database not found: {}", path.display()),
            Self::AlreadyExists(path) => write!(f, "database already exists: {}", path.display()),
            Self::WrongKind { expected, found } => match found {
                Some(found) => write!(f, "expected a {expected} database, found a {found} database"),
                None => write!(f, "expected a {expected} database, found a file of another application"),
            },
            Self::Corrupt(message) => write!(f, "database is damaged: {message}"),
            Self::NewerSchema {
                kind,
                found,
                supported,
            } => write!(
                f,
                "{kind} database schema version {found} is newer than the supported version {supported}"
            ),
            Self::ProjectMismatch { expected, found } => {
                write!(f, "index belongs to project {found}, expected {expected}")
            }
            Self::Migration {
                kind,
                from,
                to,
                message,
                backup,
                restored_from_backup,
            } => {
                write!(f, "{kind} database migration {from} -> {to} failed: {message}")?;
                if *restored_from_backup {
                    write!(f, " (restored from backup)")?;
                }
                if let Some(backup) = backup {
                    write!(f, "; backup kept at {}", backup.display())?;
                }
                Ok(())
            }
            Self::NotFound { what, key } => write!(f, "{what} not found: {key}"),
            Self::Recovery { path, backup, message } => write!(f,
                "database {} requires recovery from {}: {message}", path.display(), backup.display()),
            Self::Conflict(message) => write!(f, "conflict: {message}"),
            Self::Invalid(message) => write!(f, "invalid value: {message}"),
            Self::InvalidGuid(text) => write!(f, "invalid GUID: {text:?}"),
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::Backend(message) => write!(f, "storage backend error: {message}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Corrupt(error.to_string())
    }
}
