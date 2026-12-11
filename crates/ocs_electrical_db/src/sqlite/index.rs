//! Índice derivado do projeto em SQLite.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};

use super::migrate;
use super::schema_sql::INDEX_MIGRATIONS;
use super::{json_column, to_json};
use crate::error::{Result, StoreError};
use crate::guid::Guid;
use crate::model::{IndexState, IndexStatus, IndexedObject, SheetIndex, SheetSource};
use crate::schema::{validate_full_build, validate_sheet_index};
use crate::store::{DbKind, Durability, IndexStore, Store};

const OBJECT_COLUMNS: &str = "guid, sheet_guid, function_guid, kind, tag, attributes";

fn object_row(row: &Row<'_>) -> rusqlite::Result<IndexedObject> {
    Ok(IndexedObject {
        guid: row.get(0)?,
        sheet: row.get(1)?,
        function: row.get(2)?,
        kind: row.get(3)?,
        tag: row.get(4)?,
        attributes: json_column(row, 5)?,
    })
}

fn insert_sheet(tx: &Transaction<'_>, sheet: &SheetIndex) -> Result<()> {
    let source = &sheet.source;
    tx.prepare_cached(
        "INSERT INTO sheet_source (sheet_guid, content_hash, mtime_ms) VALUES (?1, ?2, ?3)",
    )?
    .execute(params![source.sheet, source.content_hash, source.mtime_ms])?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO indexed_object (guid, sheet_guid, function_guid, kind, tag, attributes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for object in &sheet.objects {
        insert.execute(params![
            object.guid,
            object.sheet,
            object.function,
            object.kind,
            object.tag,
            to_json(&object.attributes)
        ])?;
    }
    Ok(())
}

/// Índice de projeto derivado e reconstruível (`<project>.ocep.db`).
pub struct SqliteIndexStore {
    conn: Connection,
    path: PathBuf,
}

impl SqliteIndexStore {
    /// Abre o índice de `project_id`, criando-o quando ausente e
    /// zerando-o quando a versão do esquema difere. Um índice de
    /// outro projeto é recusado com [`StoreError::ProjectMismatch`]; quem
    /// chama pode descartá-lo com [`SqliteIndexStore::discard`] e abrir de novo.
    pub fn open(path: impl AsRef<Path>, project_id: &Guid) -> Result<Self> {
        let path = path.as_ref();
        let init = |conn: &Connection| -> Result<()> {
            conn.execute(
                "INSERT INTO index_state (singleton, project_id, state) VALUES (1, ?1, 'empty')",
                [project_id],
            )?;
            Ok(())
        };
        // Roda antes de qualquer reset: o dono registrado por qualquer versão de esquema que
        // tenha `index_state.project_id` é comparado primeiro. Um arquivo sem um
        // dono legível (um layout antigo desconhecido) não tem dono a proteger e
        // é zerado para este projeto.
        let check_owner = |conn: &Connection| -> Result<()> {
            let recorded: Option<String> = conn
                .query_row(
                    "SELECT project_id FROM index_state WHERE singleton = 1",
                    [],
                    |row| row.get(0),
                )
                .ok();
            match recorded {
                Some(found) if Guid::parse(&found).ok().as_ref() != Some(project_id) => {
                    Err(StoreError::ProjectMismatch {
                        expected: project_id.to_string(),
                        found,
                    })
                }
                _ => Ok(()),
            }
        };
        let (conn, _reset) =
            migrate::open_derived(path, DbKind::Index, INDEX_MIGRATIONS, check_owner, init)?;
        let store = Self {
            conn,
            path: path.to_owned(),
        };
        let found = store.index_status()?.project_id;
        if &found != project_id {
            return Err(StoreError::ProjectMismatch {
                expected: project_id.to_string(),
                found: found.to_string(),
            });
        }
        Ok(store)
    }

    /// Apaga o arquivo de índice em `path` (só dados derivados). Um arquivo que
    /// pertence a um banco de dados permanente é recusado.
    pub fn discard(path: impl AsRef<Path>) -> Result<()> {
        migrate::discard_derived(path.as_ref(), DbKind::Index)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn close(self) -> Result<()> {
        self.conn.close().map_err(|(_, error)| error.into())
    }

    fn objects_where(&self, condition: &str, key: &str) -> Result<Vec<IndexedObject>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT {OBJECT_COLUMNS} FROM indexed_object WHERE {condition} = ?1 ORDER BY guid"
        ))?;
        let rows = statement.query_map([key], object_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

impl Store for SqliteIndexStore {
    fn kind(&self) -> DbKind {
        DbKind::Index
    }

    fn durability(&self) -> Durability {
        Durability::Durable
    }
}

impl IndexStore for SqliteIndexStore {
    fn index_status(&self) -> Result<IndexStatus> {
        let (project_id, state, reason): (Guid, String, Option<String>) = self.conn.query_row(
            "SELECT project_id, state, stale_reason FROM index_state WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let state = match state.as_str() {
            "empty" => IndexState::Empty,
            "fresh" => IndexState::Fresh,
            _ => IndexState::Stale {
                reason: reason.unwrap_or_default(),
            },
        };
        let sheet_count: i64 =
            self.conn
                .query_row("SELECT count(*) FROM sheet_source", [], |row| row.get(0))?;
        let sheet_count = usize::try_from(sheet_count)
            .map_err(|_| StoreError::Corrupt(format!("sheet count out of range: {sheet_count}")))?;
        Ok(IndexStatus {
            project_id,
            state,
            sheet_count,
        })
    }

    fn mark_stale(&mut self, reason: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE index_state SET state = 'stale', stale_reason = ?1 WHERE singleton = 1",
            [reason],
        )?;
        Ok(())
    }

    fn replace_all(&mut self, sheets: &[SheetIndex]) -> Result<()> {
        validate_full_build(sheets)?;
        let tx = self.conn.transaction()?;
        tx.execute_batch("DELETE FROM indexed_object; DELETE FROM sheet_source;")?;
        for sheet in sheets {
            insert_sheet(&tx, sheet)?;
        }
        tx.execute(
            "UPDATE index_state SET state = 'fresh', stale_reason = NULL WHERE singleton = 1",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn replace_sheet(&mut self, sheet: &SheetIndex) -> Result<()> {
        validate_sheet_index(sheet)?;
        let id = &sheet.source.sheet;
        let tx = self.conn.transaction()?;
        {
            let mut elsewhere = tx.prepare_cached(
                "SELECT sheet_guid FROM indexed_object WHERE guid = ?1 AND sheet_guid <> ?2",
            )?;
            for object in &sheet.objects {
                let other: Option<Guid> = elsewhere
                    .query_row(params![object.guid, id], |row| row.get(0))
                    .optional()?;
                if let Some(other) = other {
                    return Err(StoreError::Conflict(format!(
                        "object {} is already indexed on sheet {other}",
                        object.guid
                    )));
                }
            }
        }
        tx.execute("DELETE FROM sheet_source WHERE sheet_guid = ?1", [id])?;
        insert_sheet(&tx, sheet)?;
        tx.commit()?;
        Ok(())
    }

    fn remove_sheet(&mut self, sheet: &Guid) -> Result<()> {
        self.conn
            .execute("DELETE FROM sheet_source WHERE sheet_guid = ?1", [sheet])?;
        Ok(())
    }

    fn clear(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute_batch(
            "DELETE FROM indexed_object; DELETE FROM sheet_source;
             UPDATE index_state SET state = 'empty', stale_reason = NULL WHERE singleton = 1;",
        )?;
        tx.commit()?;
        Ok(())
    }

    fn sheet_source(&self, sheet: &Guid) -> Result<Option<SheetSource>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT sheet_guid, content_hash, mtime_ms FROM sheet_source WHERE sheet_guid = ?1",
            )?
            .query_row([sheet], |row| {
                Ok(SheetSource {
                    sheet: row.get(0)?,
                    content_hash: row.get(1)?,
                    mtime_ms: row.get(2)?,
                })
            })
            .optional()?)
    }

    fn sheets(&self) -> Result<Vec<SheetSource>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT sheet_guid, content_hash, mtime_ms FROM sheet_source ORDER BY sheet_guid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(SheetSource {
                sheet: row.get(0)?,
                content_hash: row.get(1)?,
                mtime_ms: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn object(&self, guid: &Guid) -> Result<Option<IndexedObject>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {OBJECT_COLUMNS} FROM indexed_object WHERE guid = ?1"
            ))?
            .query_row([guid], object_row)
            .optional()?)
    }

    fn objects_on_sheet(&self, sheet: &Guid) -> Result<Vec<IndexedObject>> {
        self.objects_where("sheet_guid", sheet.as_str())
    }

    fn objects_of_function(&self, function: &Guid) -> Result<Vec<IndexedObject>> {
        self.objects_where("function_guid", function.as_str())
    }

    fn objects_with_tag(&self, tag: &str) -> Result<Vec<IndexedObject>> {
        self.objects_where("tag", tag)
    }
}
