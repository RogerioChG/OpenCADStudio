//! Comportamento em nível de arquivo dos armazenamentos SQLite: criação, reabertura,
//! arquivos errados ou danificados, o esquema inicial e o reset do índice derivado.
#![cfg(not(target_arch = "wasm32"))]

#[test]
fn sqlite_sidecar_names_cannot_be_databases_or_backups() {
    use ocs_electrical_db::{
        Guid, LogicalOp, LogicalStore, SqliteCatalogStore, SqliteLogicalStore, StoreError,
    };
    let dir = tempfile::tempdir().unwrap();
    let owner = Guid::from_u128(700);
    for suffix in ["-journal", "-wal", "-shm", "-mj0123456789", "-JOURNAL"] {
        let source = dir.path().join(format!("source{suffix}.db"));
        let sidecar = std::path::PathBuf::from(format!("{}{suffix}", source.display()));
        // As duas ordens: um arquivo auxiliar não pode ser criado antes nem depois da sua fonte.
        assert!(matches!(
            SqliteCatalogStore::create(&sidecar, &owner, "keep"),
            Err(StoreError::Invalid(_))
        ));
        // O marcador de super-journal é reservado em qualquer parte de um nome de arquivo.
        if suffix.starts_with("-mj") {
            continue;
        }
        let mut store = SqliteLogicalStore::create(&source, &owner).unwrap();
        assert!(matches!(
            store.backup_to(&sidecar),
            Err(StoreError::Invalid(_))
        ));
        assert!(matches!(
            SqliteCatalogStore::create(&sidecar, &owner, "keep"),
            Err(StoreError::Invalid(_))
        ));
        store
            .apply(&[LogicalOp::SetProperty {
                key: "safe".into(),
                value: Some("yes".into()),
            }])
            .unwrap();
        assert_eq!(store.property("safe").unwrap().as_deref(), Some("yes"));
        store.close().unwrap();
        assert!(!sidecar.exists());
    }
}

use ocs_electrical_db::*;

fn g(n: u128) -> Guid {
    Guid::from_u128(n)
}

fn header(path: &std::path::Path) -> (i32, u32) {
    let conn = rusqlite::Connection::open(path).unwrap();
    let application_id = conn
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .unwrap();
    let version = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    (application_id, version)
}

#[test]
fn initial_schema_is_stamped_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let logical = dir.path().join("p.ocep.data.db");
    let catalog = dir.path().join("catalogo.db");
    let index = dir.path().join("p.ocep.db");

    SqliteLogicalStore::create(&logical, &g(1))
        .unwrap()
        .close()
        .unwrap();
    SqliteCatalogStore::create(&catalog, &g(2), "Generic")
        .unwrap()
        .close()
        .unwrap();
    SqliteIndexStore::open(&index, &g(1))
        .unwrap()
        .close()
        .unwrap();

    assert_eq!(header(&logical), (DbKind::Logical.application_id(), 1));
    assert_eq!(header(&catalog), (DbKind::Catalog.application_id(), 1));
    assert_eq!(header(&index), (DbKind::Index.application_id(), 1));

    let store = SqliteLogicalStore::open(&logical).unwrap();
    assert!(store.last_migration().is_none());
    assert_eq!(store.project_id().unwrap(), g(1));
    store.close().unwrap();
    let store = SqliteCatalogStore::open(&catalog).unwrap();
    assert_eq!(store.catalog_info().unwrap().catalog_id, g(2));
    store.close().unwrap();

    // Um banco de dados fechado é um único arquivo: nenhum journal fica para trás.
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with("-journal") || name.ends_with("-wal"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn permanent_databases_are_never_created_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("missing.ocep.data.db");
    assert!(matches!(
        SqliteLogicalStore::open(&path),
        Err(StoreError::Missing(_))
    ));
    assert!(matches!(
        SqliteCatalogStore::open(&path),
        Err(StoreError::Missing(_))
    ));
    assert!(!path.exists());

    SqliteLogicalStore::create(&path, &g(1))
        .unwrap()
        .close()
        .unwrap();
    assert!(matches!(
        SqliteLogicalStore::create(&path, &g(1)),
        Err(StoreError::AlreadyExists(_))
    ));
}

#[test]
fn wrong_kind_and_damaged_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let logical = dir.path().join("p.ocep.data.db");
    SqliteLogicalStore::create(&logical, &g(1))
        .unwrap()
        .close()
        .unwrap();

    assert!(matches!(
        SqliteCatalogStore::open(&logical),
        Err(StoreError::WrongKind {
            expected: DbKind::Catalog,
            found: Some(DbKind::Logical)
        })
    ));
    assert!(matches!(
        SqliteIndexStore::open(&logical, &g(1)),
        Err(StoreError::WrongKind {
            found: Some(DbKind::Logical),
            ..
        })
    ));
    // O descarte do índice nunca remove um banco de dados permanente.
    assert!(SqliteIndexStore::discard(&logical).is_err());
    assert!(logical.exists());
    SqliteLogicalStore::open(&logical).unwrap().close().unwrap();

    let garbage = dir.path().join("garbage.db");
    std::fs::write(&garbage, vec![0x5a; 4096]).unwrap();
    assert!(matches!(
        SqliteLogicalStore::open(&garbage),
        Err(StoreError::Corrupt(_))
    ));

    let empty = dir.path().join("empty.db");
    std::fs::write(&empty, b"").unwrap();
    assert!(matches!(
        SqliteLogicalStore::open(&empty),
        Err(StoreError::Corrupt(_))
    ));

    let foreign = dir.path().join("foreign.db");
    rusqlite::Connection::open(&foreign)
        .unwrap()
        .execute_batch("CREATE TABLE t (x);")
        .unwrap();
    assert!(matches!(
        SqliteLogicalStore::open(&foreign),
        Err(StoreError::WrongKind { found: None, .. })
    ));
}

#[test]
fn backup_to_writes_a_consistent_openable_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.ocep.data.db");
    let copy = dir.path().join("copy.ocep.data.db");
    let mut store = SqliteLogicalStore::create(&path, &g(1)).unwrap();
    store
        .apply(&[LogicalOp::SetProperty {
            key: "title".into(),
            value: Some("Plant".into()),
        }])
        .unwrap();
    store.backup_to(&copy).unwrap();
    assert!(matches!(
        store.backup_to(&copy),
        Err(StoreError::AlreadyExists(_))
    ));
    store.close().unwrap();

    let restored = SqliteLogicalStore::open(&copy).unwrap();
    assert_eq!(restored.project_id().unwrap(), g(1));
    assert_eq!(
        restored.property("title").unwrap().as_deref(),
        Some("Plant")
    );
}

#[test]
fn index_of_another_version_is_reset_and_another_project_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.ocep.db");
    let mut index = SqliteIndexStore::open(&path, &g(1)).unwrap();
    index
        .replace_all(&[SheetIndex {
            source: SheetSource {
                sheet: g(10),
                content_hash: "h".into(),
                mtime_ms: 1,
            },
            objects: vec![],
        }])
        .unwrap();
    index.close().unwrap();

    // Finge que uma versão mais antiga o gravou: ele é esvaziado, não migrado.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA user_version = 0;")
        .unwrap();
    let index = SqliteIndexStore::open(&path, &g(1)).unwrap();
    let status = index.index_status().unwrap();
    assert_eq!((status.state, status.sheet_count), (IndexState::Empty, 0));
    index.close().unwrap();
    assert_eq!(header(&path).1, 1);

    assert!(matches!(
        SqliteIndexStore::open(&path, &g(2)),
        Err(StoreError::ProjectMismatch { .. })
    ));
    SqliteIndexStore::discard(&path).unwrap();
    assert!(!path.exists());
    let index = SqliteIndexStore::open(&path, &g(2)).unwrap();
    assert_eq!(index.index_status().unwrap().project_id, g(2));

    // Um arquivo de índice danificado pode ser descartado e reconstruído.
    index.close().unwrap();
    std::fs::write(&path, vec![0x5a; 4096]).unwrap();
    assert!(matches!(
        SqliteIndexStore::open(&path, &g(2)),
        Err(StoreError::Corrupt(_))
    ));
    SqliteIndexStore::discard(&path).unwrap();
    SqliteIndexStore::open(&path, &g(2)).unwrap();
}

#[test]
fn negative_catalog_revision_is_reported_as_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalogo.db");
    SqliteCatalogStore::create(&path, &g(2), "Generic")
        .unwrap()
        .close()
        .unwrap();

    // Simula um arquivo danificado: contorna o CHECK do esquema (revision >= 0).
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "PRAGMA ignore_check_constraints = ON;
         UPDATE catalog SET revision = -1 WHERE singleton = 1;",
    )
    .unwrap();
    conn.close().unwrap();

    let store = SqliteCatalogStore::open(&path).unwrap();
    let error = store.catalog_info().unwrap_err();
    assert!(
        matches!(&error, StoreError::Corrupt(message) if message.contains("-1")),
        "{error:?}"
    );
    store.close().unwrap();
}

/// Revisor P3: um índice mais antigo de outro projeto precisa ser recusado antes
/// do reset de versão, deixando o arquivo e seu dono intactos.
#[test]
fn older_index_of_another_project_is_refused_before_any_reset() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.ocep.db");
    let mut index = SqliteIndexStore::open(&path, &g(1)).unwrap();
    index
        .replace_all(&[SheetIndex {
            source: SheetSource {
                sheet: g(10),
                content_hash: "h".into(),
                mtime_ms: 1,
            },
            objects: vec![],
        }])
        .unwrap();
    index.close().unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA user_version = 0;")
        .unwrap();
    let bytes_before = std::fs::read(&path).unwrap();

    let result = SqliteIndexStore::open(&path, &g(2));
    assert!(
        matches!(result, Err(StoreError::ProjectMismatch { .. })),
        "another project's index must be refused even when its schema is old"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes_before,
        "the refused file must stay unchanged"
    );
    let conn = rusqlite::Connection::open(&path).unwrap();
    let owner: String = conn
        .query_row("SELECT project_id FROM index_state", [], |row| row.get(0))
        .unwrap();
    assert_eq!(owner, g(1).to_string());
    drop(conn);

    // O próprio projeto ainda o abre, e a versão antiga é zerada.
    let index = SqliteIndexStore::open(&path, &g(1)).unwrap();
    assert_eq!(index.index_status().unwrap().state, IndexState::Empty);
}

#[test]
fn authority_table_answers_for_every_record() {
    assert_eq!(
        authority_of("device", "refdes"),
        Some(Authority::DrawingWhenPlaced)
    );
    assert_eq!(
        authority_of("pending_task", "payload"),
        Some(Authority::LogicalStore)
    );
    assert_eq!(
        authority_of("part", "description"),
        Some(Authority::Catalog)
    );
    assert_eq!(
        authority_of("indexed_object", "tag"),
        Some(Authority::Drawing)
    );
    assert_eq!(authority_of("nothing", "x"), None);
}
