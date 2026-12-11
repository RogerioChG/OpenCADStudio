//! Catálogo permanente de peças em SQLite.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};

use super::json_column;
use super::migrate::{self, MigrationReport};
use super::schema_sql::CATALOG_MIGRATIONS;
use super::to_json;
use crate::error::{Result, StoreError};
use crate::guid::Guid;
use crate::memory::duplicate_part;
use crate::model::{CatalogInfo, CatalogOp, Part, PartQuery};
use crate::store::{CatalogStore, DbKind, Durability, Store};

const PART_COLUMNS: &str =
    "guid, family, manufacturer, catalog, assembly_code, description, attributes";

fn part_row(row: &Row<'_>) -> rusqlite::Result<Part> {
    Ok(Part {
        guid: row.get(0)?,
        family: row.get(1)?,
        manufacturer: row.get(2)?,
        catalog: row.get(3)?,
        assembly_code: row.get(4)?,
        description: row.get(5)?,
        attributes: json_column(row, 6)?,
    })
}

fn apply_op(tx: &Transaction<'_>, op: &CatalogOp) -> Result<()> {
    match op {
        CatalogOp::PutPart(part) => {
            let duplicate: Option<Guid> = tx
                .prepare_cached(
                    "SELECT guid FROM part
                     WHERE manufacturer = ?1 AND catalog = ?2 AND assembly_code = ?3 AND guid <> ?4",
                )?
                .query_row(
                    params![part.manufacturer, part.catalog, part.assembly_code, part.guid],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(other) = duplicate {
                return Err(duplicate_part(part, &other));
            }
            tx.prepare_cached(
                "INSERT INTO part (guid, family, manufacturer, catalog, assembly_code, description, attributes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (guid) DO UPDATE SET family = excluded.family,
                     manufacturer = excluded.manufacturer, catalog = excluded.catalog,
                     assembly_code = excluded.assembly_code, description = excluded.description,
                     attributes = excluded.attributes",
            )?
            .execute(params![
                part.guid,
                part.family,
                part.manufacturer,
                part.catalog,
                part.assembly_code,
                part.description,
                to_json(&part.attributes)
            ])?;
        }
        CatalogOp::DeletePart(guid) => {
            if tx
                .prepare_cached("DELETE FROM part WHERE guid = ?1")?
                .execute([guid])?
                == 0
            {
                return Err(StoreError::NotFound {
                    what: "part",
                    key: guid.to_string(),
                });
            }
        }
        CatalogOp::SetName(name) => {
            tx.prepare_cached("UPDATE catalog SET name = ?1 WHERE singleton = 1")?
                .execute([name])?;
        }
    }
    Ok(())
}

/// Catálogo permanente de peças (`catalogo.db`, por empresa ou por projeto).
pub struct SqliteCatalogStore {
    conn: Connection,
    path: PathBuf,
    last_migration: Option<MigrationReport>,
}

impl SqliteCatalogStore {
    /// Cria um catálogo vazio na revisão 0. Falha quando o arquivo existe.
    pub fn create(path: impl AsRef<Path>, catalog_id: &Guid, name: &str) -> Result<Self> {
        let path = path.as_ref();
        let conn = migrate::create_new(path, DbKind::Catalog, CATALOG_MIGRATIONS, |conn| {
            conn.execute(
                "INSERT INTO catalog (singleton, catalog_id, name, revision) VALUES (1, ?1, ?2, 0)",
                params![catalog_id, name],
            )?;
            Ok(())
        })?;
        Ok(Self {
            conn,
            path: path.to_owned(),
            last_migration: None,
        })
    }

    /// Abre um catálogo existente, migrando-o quando é mais antigo.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let (conn, last_migration) =
            migrate::open_permanent(path, DbKind::Catalog, CATALOG_MIGRATIONS)?;
        Ok(Self {
            conn,
            path: path.to_owned(),
            last_migration,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn last_migration(&self) -> Option<&MigrationReport> {
        self.last_migration.as_ref()
    }

    /// Cópia consistente do catálogo num arquivo novo (`VACUUM INTO`).
    pub fn backup_to(&self, dest: impl AsRef<Path>) -> Result<()> {
        migrate::backup_into(&self.conn, dest.as_ref())
    }

    pub fn close(self) -> Result<()> {
        self.conn.close().map_err(|(_, error)| error.into())
    }
}

impl Store for SqliteCatalogStore {
    fn kind(&self) -> DbKind {
        DbKind::Catalog
    }

    fn durability(&self) -> Durability {
        Durability::Durable
    }
}

impl CatalogStore for SqliteCatalogStore {
    fn catalog_info(&self) -> Result<CatalogInfo> {
        // O rusqlite não tem `FromSql` para `u64`: lê o INTEGER como `i64` e
        // o valida. O CHECK do esquema proíbe negativos, então um só pode
        // vir de um arquivo danificado ou editado à mão.
        let (catalog_id, name, revision): (Guid, String, i64) = self.conn.query_row(
            "SELECT catalog_id, name, revision FROM catalog WHERE singleton = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let revision = u64::try_from(revision).map_err(|_| {
            StoreError::Corrupt(format!("catalog revision is negative: {revision}"))
        })?;
        Ok(CatalogInfo {
            catalog_id,
            name,
            revision,
        })
    }

    fn apply(&mut self, ops: &[CatalogOp]) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        for op in ops {
            apply_op(&tx, op)?;
        }
        tx.execute(
            "UPDATE catalog SET revision = revision + 1 WHERE singleton = 1",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn part(&self, guid: &Guid) -> Result<Option<Part>> {
        Ok(self
            .conn
            .prepare_cached(&format!("SELECT {PART_COLUMNS} FROM part WHERE guid = ?1"))?
            .query_row([guid], part_row)
            .optional()?)
    }

    fn find_parts(&self, query: &PartQuery) -> Result<Vec<Part>> {
        let limit = query
            .limit
            .map_or(-1, |limit| i64::try_from(limit).unwrap_or(i64::MAX));
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT {PART_COLUMNS} FROM part
             WHERE (?1 IS NULL OR family = ?1 COLLATE NOCASE)
               AND (?2 IS NULL OR manufacturer = ?2 COLLATE NOCASE)
               AND (?3 IS NULL
                    OR instr(lower(catalog), lower(?3)) > 0
                    OR instr(lower(manufacturer), lower(?3)) > 0
                    OR instr(lower(description), lower(?3)) > 0)
             ORDER BY manufacturer, catalog, assembly_code, guid
             LIMIT ?4"
        ))?;
        let rows = statement.query_map(
            params![query.family, query.manufacturer, query.text, limit],
            part_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn part_count(&self) -> Result<usize> {
        let count: i64 = self
            .conn
            .query_row("SELECT count(*) FROM part", [], |row| row.get(0))?;
        usize::try_from(count)
            .map_err(|_| StoreError::Corrupt(format!("part count out of range: {count}")))
    }
}
