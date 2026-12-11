//! Abertura, criação e migração de arquivos de banco de dados SQLite.
//!
//! Bancos de dados permanentes (lógico, catálogo) migram assim:
//!
//! 1. **Cópia de segurança primeiro.** `VACUUM INTO` grava uma cópia consistente ao lado do
//!    banco (`<file>.v<from>.bak`), que é reaberta e conferida
//!    (`quick_check`, tipo, versão) antes de qualquer mudança.
//! 2. **Uma transação.** Cada etapa pendente roda dentro de uma única
//!    transação `BEGIN IMMEDIATE`, junto com o incremento de `user_version` e
//!    uma checagem de chaves estrangeiras; qualquer falha descarta a transação,
//!    o que a reverte.
//! 3. **Verificar, senão restaurar.** Depois de uma falha, o banco ainda precisa estar na
//!    versão antiga com o esquema antigo, e a etapa não pode ter encerrado
//!    a transação por conta própria. Se algo disso não se confirmar, a
//!    conexão é fechada, os arquivos de journal restantes são removidos e a
//!    cópia de segurança é copiada de volta sobre o banco.
//!
//! A cópia de segurança é mantida nos dois desfechos; o [`MigrationReport`] ou o
//! erro [`StoreError::Migration`] indica qual é.
//!
//! Bancos de dados derivados (o índice) pulam tudo isso: um índice em outra
//! versão é esvaziado e recriado, e depois reconstruído a partir das fontes.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};

use super::files;
use crate::error::{Result, StoreError};
use crate::store::DbKind;

/// Uma etapa de esquema.
#[derive(Clone, Copy)]
pub(crate) struct Migration {
    pub to_version: u32,
    #[allow(dead_code)] // documentação para quem lê as listas de etapas
    pub description: &'static str,
    pub apply: fn(&Connection) -> rusqlite::Result<()>,
}

/// O que uma migração bem-sucedida de um banco de dados permanente fez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub kind: DbKind,
    pub from: u32,
    pub to: u32,
    /// Cópia consistente do banco de dados tirada antes da migração.
    pub backup: PathBuf,
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        match &error {
            rusqlite::Error::SqliteFailure(failure, _)
                if matches!(
                    failure.code,
                    ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt
                ) =>
            {
                StoreError::Corrupt(error.to_string())
            }
            rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::InvalidColumnType(..) => StoreError::Corrupt(error.to_string()),
            _ => StoreError::Backend(error.to_string()),
        }
    }
}

fn configure(conn: &Connection) -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    conn.busy_timeout(Duration::from_secs(5))?;
    #[cfg(target_arch = "wasm32")]
    conn.busy_timeout(Duration::ZERO)?;
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(())
}

fn connect(path: &Path, create: bool) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if create {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let conn = connection(path, flags)?;
    configure(&conn)?;
    Ok(conn)
}

fn connection(path: &Path, flags: OpenFlags) -> Result<Connection> {
    files::validate_database_path(path)?;
    #[cfg(not(target_arch = "wasm32"))]
    let conn = Connection::open_with_flags(path, flags)?;
    #[cfg(target_arch = "wasm32")]
    let conn = {
        crate::web::ensure_ready()?;
        Connection::open_with_flags_and_vfs(path, flags, crate::web::VFS_NAME)?
    };
    Ok(conn)
}

/// `(application_id, user_version)` de um banco de dados aberto.
fn header(conn: &Connection) -> Result<(i32, u32)> {
    let application_id: i32 = conn.query_row("PRAGMA application_id", [], |row| row.get(0))?;
    let user_version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok((application_id, user_version))
}

fn journal_files(path: &Path) -> [PathBuf; 3] {
    let with_suffix = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    };
    [
        with_suffix("-journal"),
        with_suffix("-wal"),
        with_suffix("-shm"),
    ]
}

fn remove_journal_files(path: &Path) -> Result<()> {
    for file in journal_files(path) {
        files::remove(&file)?;
    }
    Ok(())
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| StoreError::Invalid(format!("path is not valid UTF-8: {}", path.display())))
}

/// Grava uma cópia consistente do banco de dados aberto em `dest` (`VACUUM INTO`).
pub(crate) fn backup_into(conn: &Connection, dest: &Path) -> Result<()> {
    files::validate_database_path(dest)?;
    if files::exists(dest)? {
        return Err(StoreError::AlreadyExists(dest.to_owned()));
    }
    conn.execute("VACUUM INTO ?1", [path_text(dest)?])?;
    Ok(())
}

/// Abre um banco de dados existente de `kind` e o devolve com a versão do
/// esquema. Nunca cria o arquivo.
fn open_existing(path: &Path, kind: DbKind) -> Result<(Connection, u32)> {
    if !files::exists(path)? {
        return Err(StoreError::Missing(path.to_owned()));
    }
    #[cfg(not(target_arch = "wasm32"))]
    if files::len(path)? == 0 {
        return Err(StoreError::Corrupt(format!("{} is empty", path.display())));
    }
    let conn = connect(path, false)?;
    let (application_id, version) = header(&conn)?;
    if application_id != kind.application_id() {
        return Err(StoreError::WrongKind {
            expected: kind,
            found: DbKind::from_application_id(application_id),
        });
    }
    Ok((conn, version))
}

/// Valida uma imagem importada/exportada fechada, recuperando os journals do SQLite
/// pelo VFS antes de uma transferência de bytes. Nunca cria um banco de dados ausente.
pub(crate) fn verify_image(path: &Path, kind: DbKind) -> Result<()> {
    let (conn, version) = open_existing(path, kind)?;
    let check: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    if check != "ok" {
        return Err(StoreError::Corrupt(check));
    }
    if version > kind.current_schema_version() {
        return Err(StoreError::NewerSchema {
            kind,
            found: version,
            supported: kind.current_schema_version(),
        });
    }
    conn.close().map_err(|(_, error)| StoreError::from(error))
}

/// A exportação nativa do arquivo bruto mantém uma transação de leitura do SQLite, para que
/// escritores em modo rollback não substituam páginas durante a leitura. Um arquivo
/// principal WAL sozinho não é um instantâneo: exija uma cópia via VACUUM em vez de omitir
/// commits em silêncio.
#[cfg(not(target_arch="wasm32"))]
pub(crate) fn export_image(path:&Path,kind:DbKind)->Result<Vec<u8>> {
    verify_image(path,kind)?;
    let (mut conn,_)=open_existing(path,kind)?;
    let tx=conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
    let check:String=tx.query_row("PRAGMA quick_check",[],|row|row.get(0))?;
    if check!="ok"{return Err(StoreError::Corrupt(check));}
    let (application_id,version)=header(&tx)?;
    if application_id!=kind.application_id(){return Err(StoreError::WrongKind {expected:kind,found:DbKind::from_application_id(application_id)});}
    if version>kind.current_schema_version(){return Err(StoreError::NewerSchema {kind,found:version,supported:kind.current_schema_version()});}
    let mode:String=tx.query_row("PRAGMA journal_mode",[],|row|row.get(0))?;
    if mode.eq_ignore_ascii_case("wal"){return Err(StoreError::Backend("Direct export of a WAL database is refused; create a consistent VACUUM backup and export that snapshot".into()));}
    let bytes=files::export(path)?;
    tx.commit()?;conn.close().map_err(|(_,error)|StoreError::from(error))?;Ok(bytes)
}

#[cfg(target_arch="wasm32")]
pub(crate) fn export_image(path:&Path,kind:DbKind)->Result<Vec<u8>> {
    // O worker dedicado serializa as requisições; o pool recusa exportar
    // arquivos abertos e arquivos com journal/WAL auxiliares que precisam de recuperação.
    verify_image(path,kind)?;
    let (conn,_)=open_existing(path,kind)?;
    let mode:std::result::Result<String,_>=conn.query_row("PRAGMA journal_mode",[],|row|row.get(0));
    conn.close().map_err(|(_,error)|StoreError::from(error))?;
    if mode?.eq_ignore_ascii_case("wal"){return Err(StoreError::Backend("Direct export of a WAL database is refused; create a consistent VACUUM backup and export that snapshot".into()));}
    files::export(path)
}

/// Roda cada etapa acima de `from` numa só transação. O erro informa
/// se a garantia transacional se perdeu (uma etapa a encerrou).
fn run_steps(conn: &mut Connection, from: u32, steps: &[Migration]) -> Result<(), (String, bool)> {
    let fail = |error: rusqlite::Error| (error.to_string(), false);
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(fail)?;
    for step in steps.iter().filter(|step| step.to_version > from) {
        let outcome = (step.apply)(&tx);
        if tx.is_autocommit() {
            return Err((
                format!(
                    "step to version {} ended the migration transaction",
                    step.to_version
                ),
                true,
            ));
        }
        outcome.map_err(|error| {
            (
                format!("step to version {}: {error}", step.to_version),
                false,
            )
        })?;
        tx.pragma_update(None, "user_version", step.to_version)
            .map_err(fail)?;
    }
    let violations: i64 = tx
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .map_err(fail)?;
    if violations > 0 {
        return Err((
            format!("{violations} foreign-key violations after migration"),
            false,
        ));
    }
    tx.commit().map_err(fail)
}

/// Texto de cada objeto do esquema, para saber se uma migração revertida deixou
/// algo para trás.
fn schema_fingerprint(conn: &Connection) -> Result<String> {
    Ok(conn.query_row(
        "SELECT coalesce(group_concat(entry, char(10)), '') FROM (
             SELECT type || ' ' || name || ' ' || coalesce(sql, '') AS entry
             FROM sqlite_master ORDER BY type, name)",
        [],
        |row| row.get(0),
    )?)
}

fn backup_path(path: &Path, from: u32) -> Result<PathBuf> {
    let mut attempt = 0u32;
    loop {
        let suffix = if attempt == 0 {
            format!(".v{from}.bak")
        } else {
            format!(".v{from}.{attempt}.bak")
        };
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let candidate = PathBuf::from(name);
        if !files::exists(&candidate)? {
            return Ok(candidate);
        }
        attempt += 1;
    }
}

fn verify_backup(backup: &Path, kind: DbKind, version: u32) -> Result<()> {
    let conn = connection(
        backup,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let check: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    let (application_id, found) = header(&conn)?;
    if check != "ok" || application_id != kind.application_id() || found != version {
        return Err(StoreError::Corrupt(format!(
            "backup {} failed verification ({check}, version {found})",
            backup.display()
        )));
    }
    Ok(())
}

/// Abre um banco de dados permanente existente e o migra até a última etapa
/// de `steps` (cópia de segurança, transação, reversão/restauração; veja a documentação do módulo).
pub(crate) fn open_permanent(
    path: &Path,
    kind: DbKind,
    steps: &[Migration],
) -> Result<(Connection, Option<MigrationReport>)> {
    let (mut conn, from) = open_existing(path, kind)?;
    let to = steps.last().map_or(0, |step| step.to_version);
    if from == to {
        return Ok((conn, None));
    }
    if from > to {
        return Err(StoreError::NewerSchema {
            kind,
            found: from,
            supported: to,
        });
    }

    let backup = backup_path(path, from)?;
    backup_into(&conn, &backup)?;
    verify_backup(&backup, kind, from)?;
    let schema_before = schema_fingerprint(&conn)?;

    let (message, broken) = match run_steps(&mut conn, from, steps) {
        Ok(()) => {
            return Ok((
                conn,
                Some(MigrationReport {
                    kind,
                    from,
                    to,
                    backup,
                }),
            ))
        }
        Err(failure) => failure,
    };

    let intact = !broken
        && header(&conn).map(|(_, version)| version).ok() == Some(from)
        && schema_fingerprint(&conn).ok().as_deref() == Some(schema_before.as_str());
    let restored = !intact;
    if restored {
        drop(conn.close());
        let restore = (|| {
            remove_journal_files(path)?;
            files::restore(&backup, path)?;
            let (_, version) = open_existing(path, kind)?;
            if version != from {
                return Err(StoreError::Corrupt(
                    "restored schema version differs from backup".into(),
                ));
            }
            Ok(())
        })();
        restore.map_err(|error: StoreError| StoreError::Recovery {
            path: path.to_owned(),
            backup: backup.clone(),
            message: error.to_string(),
        })?;
    }
    Err(StoreError::Migration {
        kind,
        from,
        to,
        message,
        backup: Some(backup),
        restored_from_backup: restored,
    })
}

/// Cria um banco de dados novo de `kind` na última etapa de `steps`, gravando
/// o application id e rodando `init` (linhas de identidade) na mesma
/// transação. Uma falha remove o arquivo criado pela metade.
pub(crate) fn create_new(
    path: &Path,
    kind: DbKind,
    steps: &[Migration],
    init: impl FnOnce(&Connection) -> Result<()>,
) -> Result<Connection> {
    files::validate_database_path(path)?;
    if files::exists(path)? {
        return Err(StoreError::AlreadyExists(path.to_owned()));
    }
    let mut conn = connect(path, true)?;
    let result = (|| -> Result<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Exclusive)?;
        tx.pragma_update(None, "application_id", kind.application_id())?;
        for step in steps {
            (step.apply)(&tx)?;
            tx.pragma_update(None, "user_version", step.to_version)?;
        }
        init(&tx)?;
        tx.commit()?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(conn),
        Err(error) => {
            drop(conn.close());
            drop(files::remove(path));
            drop(remove_journal_files(path));
            Err(error)
        }
    }
}

/// Abre (ou cria) um banco de dados derivado. Quando está em outra versão de
/// esquema, ele é esvaziado e recriado via `init`; o booleano informa
/// se isso aconteceu. Arquivos de outros tipos e arquivos ilegíveis são
/// recusados, nunca sobrescritos. `check_owner` roda num arquivo existente antes
/// de qualquer mudança, seja qual for a versão, para que um arquivo que pertence
/// a outro seja recusado intacto em vez de ser zerado.
pub(crate) fn open_derived(
    path: &Path,
    kind: DbKind,
    steps: &[Migration],
    check_owner: impl Fn(&Connection) -> Result<()>,
    init: impl Fn(&Connection) -> Result<()>,
) -> Result<(Connection, bool)> {
    if !files::exists(path)? {
        return Ok((create_new(path, kind, steps, init)?, true));
    }
    let (mut conn, version) = open_existing(path, kind)?;
    check_owner(&conn)?;
    let to = steps.last().map_or(0, |step| step.to_version);
    if version == to {
        return Ok((conn, false));
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Exclusive)?;
    let objects: Vec<(String, String)> = {
        let mut statement = tx.prepare(
            "SELECT type, name FROM sqlite_master
             WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    tx.execute_batch("PRAGMA defer_foreign_keys = ON;")?;
    for (object_type, name) in objects {
        let keyword = if object_type == "view" {
            "VIEW"
        } else {
            "TABLE"
        };
        tx.execute_batch(&format!(
            "DROP {keyword} IF EXISTS \"{}\";",
            name.replace('"', "\"\"")
        ))?;
    }
    for step in steps {
        (step.apply)(&tx)?;
        tx.pragma_update(None, "user_version", step.to_version)?;
    }
    init(&tx)?;
    tx.commit()?;
    Ok((conn, true))
}

/// Apaga um arquivo de banco de dados derivado e seus journals. Recusa um arquivo que
/// tenha o application id de outro tipo, para que um banco permanente passado por
/// engano nunca seja removido; um arquivo ilegível no caminho do índice é removido.
pub(crate) fn discard_derived(path: &Path, kind: DbKind) -> Result<()> {
    files::validate_database_path(path)?;
    match open_existing(path, kind) {
        Ok((conn, _)) => drop(conn.close()),
        Err(StoreError::Missing(_)) => return Ok(()),
        Err(error @ StoreError::WrongKind { found: Some(_), .. }) => return Err(error),
        Err(StoreError::Corrupt(_) | StoreError::WrongKind { found: None, .. }) => {}
        Err(error) => return Err(error),
    }
    files::remove(path)?;
    remove_journal_files(path)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::sqlite::schema_sql::LOGICAL_MIGRATIONS;

    fn init_project(conn: &Connection) -> Result<()> {
        conn.execute(
            "INSERT INTO project (singleton, project_id) VALUES (1, '00000000-0000-0000-0000-000000000001')",
            [],
        )?;
        conn.execute(
            "INSERT INTO project_property (key, value) VALUES ('title', 'Plant A')",
            [],
        )?;
        Ok(())
    }

    fn v2_ok(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "ALTER TABLE device ADD COLUMN location TEXT NOT NULL DEFAULT '';
             INSERT INTO project_property (key, value) VALUES ('migrated', 'yes');",
        )
    }

    /// Grava e depois falha: a transação precisa desfazer as gravações.
    fn v2_fails(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "CREATE TABLE half_done (x INTEGER);
             UPDATE project_property SET value = 'clobbered';
             DELETE FROM project;",
        )?;
        conn.execute_batch("SELECT * FROM no_such_table;")
    }

    /// Faz commit pelas costas do executor e depois falha: só a cópia de segurança em
    /// arquivo pode desfazer isso.
    fn v2_commits_then_fails(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute_batch(
            "CREATE TABLE half_done (x INTEGER);
             UPDATE project_property SET value = 'clobbered';
             COMMIT;",
        )?;
        conn.execute_batch("SELECT * FROM no_such_table;")
    }

    fn steps_with(v2: fn(&Connection) -> rusqlite::Result<()>) -> Vec<Migration> {
        let mut steps = LOGICAL_MIGRATIONS.to_vec();
        steps.push(Migration {
            to_version: 2,
            description: "test step",
            apply: v2,
        });
        steps
    }

    fn create_v1(dir: &Path) -> PathBuf {
        let path = dir.join("p.ocep.data.db");
        let conn = create_new(&path, DbKind::Logical, LOGICAL_MIGRATIONS, init_project).unwrap();
        conn.close().unwrap();
        path
    }

    fn assert_intact_v1(path: &Path) {
        // Reabre pelo caminho de produção, na versão de produção.
        let (conn, report) = open_permanent(path, DbKind::Logical, LOGICAL_MIGRATIONS).unwrap();
        assert!(report.is_none());
        assert_eq!(
            header(&conn).unwrap(),
            (DbKind::Logical.application_id(), 1)
        );
        let title: String = conn
            .query_row(
                "SELECT value FROM project_property WHERE key = 'title'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(title, "Plant A");
        let projects: i64 = conn
            .query_row("SELECT count(*) FROM project", [], |row| row.get(0))
            .unwrap();
        assert_eq!(projects, 1);
        let leftovers: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'half_done'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(leftovers, 0);
        let check: String = conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(check, "ok");
    }

    #[test]
    fn successful_migration_keeps_data_and_a_verified_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = create_v1(dir.path());

        let steps = steps_with(v2_ok);
        let (conn, report) = open_permanent(&path, DbKind::Logical, &steps).unwrap();
        let report = report.expect("migration expected");
        assert_eq!((report.from, report.to), (1, 2));
        assert!(report.backup.exists());
        verify_backup(&report.backup, DbKind::Logical, 1).unwrap();
        conn.close().unwrap();

        let (conn, report) = open_permanent(&path, DbKind::Logical, &steps).unwrap();
        assert!(report.is_none(), "already migrated");
        assert_eq!(header(&conn).unwrap().1, 2);
        let migrated: String = conn
            .query_row(
                "SELECT value FROM project_property WHERE key = 'migrated'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(migrated, "yes");
        let title: String = conn
            .query_row(
                "SELECT value FROM project_property WHERE key = 'title'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(title, "Plant A");
    }

    #[test]
    fn failed_migration_rolls_back_and_the_database_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = create_v1(dir.path());

        let error = open_permanent(&path, DbKind::Logical, &steps_with(v2_fails)).unwrap_err();
        match error {
            StoreError::Migration {
                from: 1,
                to: 2,
                backup: Some(backup),
                restored_from_backup: false,
                ..
            } => assert!(backup.exists()),
            other => panic!("unexpected error: {other:?}"),
        }
        assert_intact_v1(&path);
    }

    #[test]
    fn step_that_breaks_the_transaction_is_restored_from_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = create_v1(dir.path());

        let error =
            open_permanent(&path, DbKind::Logical, &steps_with(v2_commits_then_fails)).unwrap_err();
        assert!(
            matches!(
                error,
                StoreError::Migration {
                    restored_from_backup: true,
                    ..
                }
            ),
            "unexpected error: {error:?}"
        );
        assert_intact_v1(&path);
    }

    #[test]
    fn repeated_migrations_do_not_overwrite_earlier_backups() {
        let dir = tempfile::tempdir().unwrap();
        let path = create_v1(dir.path());
        for _ in 0..2 {
            let _ = open_permanent(&path, DbKind::Logical, &steps_with(v2_fails));
        }
        assert!(dir.path().join("p.ocep.data.db.v1.bak").exists());
        assert!(dir.path().join("p.ocep.data.db.v1.1.bak").exists());
    }

    #[test]
    fn newer_schema_is_refused_without_touching_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = create_v1(dir.path());
        let (conn, _) = open_permanent(&path, DbKind::Logical, &steps_with(v2_ok)).unwrap();
        conn.close().unwrap();
        let error = open_permanent(&path, DbKind::Logical, LOGICAL_MIGRATIONS).unwrap_err();
        assert!(matches!(
            error,
            StoreError::NewerSchema {
                found: 2,
                supported: 1,
                ..
            }
        ));
    }
}
