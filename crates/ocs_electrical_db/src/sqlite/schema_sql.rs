//! Passos do esquema SQLite, uma lista por tipo de banco de dados.
//!
//! Cada passo leva o esquema de `to_version - 1` para `to_version` dentro
//! da transação de migração. Os passos nunca mexem na própria transação
//! (sem `BEGIN`/`COMMIT`); o executor detecta um passo que faz isso e restaura
//! o banco de dados a partir do seu backup.

use rusqlite::Connection;

use super::migrate::Migration;

fn logical_v1(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE project (
            singleton  INTEGER PRIMARY KEY CHECK (singleton = 1),
            project_id TEXT NOT NULL
        ) STRICT;

        CREATE TABLE project_property (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        ) STRICT;

        CREATE TABLE device (
            guid          TEXT PRIMARY KEY,
            refdes        TEXT NOT NULL,
            main_function TEXT,
            properties    TEXT NOT NULL DEFAULT '{}'
        ) STRICT;

        CREATE TABLE device_function (
            guid                  TEXT PRIMARY KEY,
            device_guid           TEXT REFERENCES device (guid) ON DELETE RESTRICT,
            definition            TEXT NOT NULL,
            role                  TEXT NOT NULL CHECK (role IN ('main', 'aux', 'standalone')),
            placed_sheet          TEXT,
            placed_representation TEXT,
            properties            TEXT NOT NULL DEFAULT '{}',
            CHECK ((placed_sheet IS NULL) = (placed_representation IS NULL))
        ) STRICT;
        CREATE INDEX device_function_by_device ON device_function (device_guid);

        CREATE TABLE part_assignment (
            device_guid TEXT NOT NULL REFERENCES device (guid) ON DELETE CASCADE,
            position    INTEGER NOT NULL,
            catalog_id  TEXT NOT NULL,
            part_id     TEXT NOT NULL,
            quantity    INTEGER NOT NULL CHECK (quantity > 0),
            PRIMARY KEY (device_guid, position)
        ) STRICT;

        CREATE TABLE pending_task (
            op_id              TEXT PRIMARY KEY,
            kind               TEXT NOT NULL,
            state              TEXT NOT NULL
                               CHECK (state IN ('pending', 'drawing_applied', 'done', 'failed')),
            objects            TEXT NOT NULL DEFAULT '[]',
            expected_revisions TEXT NOT NULL DEFAULT '{}',
            payload            TEXT NOT NULL DEFAULT ''
        ) STRICT;

        CREATE TABLE message_decision (
            code          TEXT NOT NULL,
            object_guid   TEXT NOT NULL,
            state         TEXT NOT NULL CHECK (state IN ('accepted', 'deferred')),
            justification TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (code, object_guid)
        ) STRICT;
        ",
    )
}

fn catalog_v1(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE catalog (
            singleton  INTEGER PRIMARY KEY CHECK (singleton = 1),
            catalog_id TEXT NOT NULL,
            name       TEXT NOT NULL,
            revision   INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0)
        ) STRICT;

        CREATE TABLE part (
            guid          TEXT PRIMARY KEY,
            family        TEXT NOT NULL,
            manufacturer  TEXT NOT NULL,
            catalog       TEXT NOT NULL,
            assembly_code TEXT NOT NULL,
            description   TEXT NOT NULL,
            attributes    TEXT NOT NULL DEFAULT '{}',
            UNIQUE (manufacturer, catalog, assembly_code)
        ) STRICT;
        CREATE INDEX part_by_family ON part (family);
        ",
    )
}

fn index_v1(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE index_state (
            singleton    INTEGER PRIMARY KEY CHECK (singleton = 1),
            project_id   TEXT NOT NULL,
            state        TEXT NOT NULL CHECK (state IN ('empty', 'fresh', 'stale')),
            stale_reason TEXT
        ) STRICT;

        CREATE TABLE sheet_source (
            sheet_guid   TEXT PRIMARY KEY,
            content_hash TEXT NOT NULL,
            mtime_ms     INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE indexed_object (
            guid          TEXT PRIMARY KEY,
            sheet_guid    TEXT NOT NULL REFERENCES sheet_source (sheet_guid) ON DELETE CASCADE,
            function_guid TEXT,
            kind          TEXT NOT NULL,
            tag           TEXT NOT NULL,
            attributes    TEXT NOT NULL DEFAULT '{}'
        ) STRICT;
        CREATE INDEX indexed_object_by_sheet ON indexed_object (sheet_guid);
        CREATE INDEX indexed_object_by_function ON indexed_object (function_guid);
        CREATE INDEX indexed_object_by_tag ON indexed_object (tag);
        ",
    )
}

/// Passos do banco de dados lógico; o último é [`crate::schema::LOGICAL_SCHEMA_VERSION`].
pub(crate) const LOGICAL_MIGRATIONS: &[Migration] = &[Migration {
    to_version: 1,
    description: "initial logical project schema",
    apply: logical_v1,
}];

/// Passos do catálogo; o último é [`crate::schema::CATALOG_SCHEMA_VERSION`].
pub(crate) const CATALOG_MIGRATIONS: &[Migration] = &[Migration {
    to_version: 1,
    description: "initial catalog schema",
    apply: catalog_v1,
}];

/// Passos do índice; o último é [`crate::schema::INDEX_SCHEMA_VERSION`].
/// O índice nunca migra no lugar: um índice mais antigo é zerado e reconstruído.
pub(crate) const INDEX_MIGRATIONS: &[Migration] = &[Migration {
    to_version: 1,
    description: "initial index schema",
    apply: index_v1,
}];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::DbKind;

    #[test]
    fn step_lists_end_at_the_current_versions() {
        for (kind, steps) in [
            (DbKind::Logical, LOGICAL_MIGRATIONS),
            (DbKind::Catalog, CATALOG_MIGRATIONS),
            (DbKind::Index, INDEX_MIGRATIONS),
        ] {
            let versions: Vec<u32> = steps.iter().map(|step| step.to_version).collect();
            let expected: Vec<u32> = (1..=kind.current_schema_version()).collect();
            assert_eq!(
                versions, expected,
                "{kind} steps must be 1..=current, contiguous"
            );
        }
    }
}
