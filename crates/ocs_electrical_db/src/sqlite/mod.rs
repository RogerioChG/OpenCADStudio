//! Armazenamentos SQLite: arquivos nativos no desktop, arquivos OPFS no WebAssembly.
//!
//! - [`SqliteLogicalStore`] e [`SqliteCatalogStore`] são permanentes: `open`
//!   nunca cria um arquivo, as migrações fazem cópia de segurança antes e
//!   revertem em caso de falha (veja o módulo interno `migrate`).
//! - [`SqliteIndexStore`] é derivado: `open` o cria quando ausente e o
//!   reinicia quando sua versão de esquema difere; ele informa
//!   [`crate::IndexState::Empty`] até ser reconstruído.
//!
//! Os arquivos usam o journal de rollback padrão do SQLite, então um banco
//! fechado é um único arquivo autocontido. Cópias para backups e ZIPs de
//! projeto passam por `backup_to` (`VACUUM INTO`), nunca pela cópia de um arquivo em uso.

mod catalog;
pub(crate) mod files;
mod index;
mod logical;
pub(crate) mod migrate;
pub(crate) mod schema_sql;

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, Type, ValueRef};
use rusqlite::{Row, ToSql};
use serde::de::DeserializeOwned;
use serde::Serialize;

pub use catalog::SqliteCatalogStore;
pub use index::SqliteIndexStore;
pub use logical::SqliteLogicalStore;
pub use migrate::MigrationReport;

use crate::guid::Guid;

impl ToSql for Guid {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str()))
    }
}

impl FromSql for Guid {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        Guid::parse(value.as_str()?).map_err(|error| FromSqlError::Other(Box::new(error)))
    }
}

/// Lê uma coluna de texto JSON.
pub(crate) fn json_column<T: DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

/// Lê uma coluna de texto por meio de um analisador de um conjunto fechado de valores.
pub(crate) fn enum_column<T>(
    row: &Row<'_>,
    index: usize,
    parse: fn(&str) -> Option<T>,
) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    parse(&text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            Type::Text,
            format!("unexpected value {text:?}").into(),
        )
    })
}

/// Serializa um valor para uma coluna de texto JSON.
pub(crate) fn to_json<T: Serialize>(value: &T) -> String {
    // Mapas de strings e listas de GUIDs sempre serializam.
    serde_json::to_string(value).unwrap_or_default()
}
