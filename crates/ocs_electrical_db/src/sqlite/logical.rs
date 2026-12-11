//! O banco de dados lógico permanente do projeto em SQLite.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};

use super::migrate::{self, MigrationReport};
use super::schema_sql::LOGICAL_MIGRATIONS;
use super::{enum_column, json_column, to_json};
use crate::error::{Result, StoreError};
use crate::guid::Guid;
use crate::model::{
    DecisionState, Device, Function, FunctionRole, LogicalOp, MessageDecision, PartRef,
    PendingTask, Placement, TaskState,
};
use crate::schema::{main_function_conflict, validate_part_refs};
use crate::store::{DbKind, Durability, LogicalStore, Store};

const DEVICE_COLUMNS: &str = "guid, refdes, main_function, properties";
const FUNCTION_COLUMNS: &str =
    "guid, device_guid, definition, role, placed_sheet, placed_representation, properties";
const TASK_COLUMNS: &str = "op_id, kind, state, objects, expected_revisions, payload";

fn device_row(row: &Row<'_>) -> rusqlite::Result<Device> {
    Ok(Device {
        guid: row.get(0)?,
        refdes: row.get(1)?,
        main_function: row.get(2)?,
        properties: json_column(row, 3)?,
    })
}

fn function_row(row: &Row<'_>) -> rusqlite::Result<Function> {
    let sheet: Option<Guid> = row.get(4)?;
    let representation: Option<Guid> = row.get(5)?;
    let placement = match (sheet, representation) {
        (Some(sheet), Some(representation)) => Placement::Placed {
            sheet,
            representation,
        },
        _ => Placement::Unplaced,
    };
    Ok(Function {
        guid: row.get(0)?,
        device: row.get(1)?,
        definition: row.get(2)?,
        role: enum_column(row, 3, FunctionRole::parse)?,
        placement,
        properties: json_column(row, 6)?,
    })
}

fn task_row(row: &Row<'_>) -> rusqlite::Result<PendingTask> {
    Ok(PendingTask {
        op_id: row.get(0)?,
        kind: row.get(1)?,
        state: enum_column(row, 2, TaskState::parse)?,
        objects: json_column(row, 3)?,
        expected_revisions: json_column(row, 4)?,
        payload: row.get(5)?,
    })
}

fn exists(tx: &Transaction<'_>, sql: &str, key: &Guid) -> Result<bool> {
    Ok(tx.prepare_cached(sql)?.exists([key])?)
}

fn apply_op(tx: &Transaction<'_>, op: &LogicalOp) -> Result<()> {
    match op {
        LogicalOp::SetProperty { key, value } => match value {
            Some(value) => {
                tx.prepare_cached(
                    "INSERT INTO project_property (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                )?
                .execute(params![key, value])?;
            }
            None => {
                tx.prepare_cached("DELETE FROM project_property WHERE key = ?1")?
                    .execute([key])?;
            }
        },
        LogicalOp::PutDevice(device) => {
            tx.prepare_cached(
                "INSERT INTO device (guid, refdes, main_function, properties) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (guid) DO UPDATE SET refdes = excluded.refdes,
                     main_function = excluded.main_function, properties = excluded.properties",
            )?
            .execute(params![
                device.guid,
                device.refdes,
                device.main_function,
                to_json(&device.properties)
            ])?;
        }
        LogicalOp::DeleteDevice(guid) => {
            if !exists(tx, "SELECT 1 FROM device WHERE guid = ?1", guid)? {
                return Err(not_found("device", guid));
            }
            let dependent: Option<Guid> = tx
                .prepare_cached(
                    "SELECT guid FROM device_function WHERE device_guid = ?1 ORDER BY guid LIMIT 1",
                )?
                .query_row([guid], |row| row.get(0))
                .optional()?;
            if let Some(function) = dependent {
                return Err(StoreError::Conflict(format!(
                    "device {guid} still has function {function}"
                )));
            }
            tx.prepare_cached("DELETE FROM device WHERE guid = ?1")?
                .execute([guid])?;
        }
        LogicalOp::PutFunction(function) => {
            if let Some(device) = &function.device {
                if !exists(tx, "SELECT 1 FROM device WHERE guid = ?1", device)? {
                    return Err(StoreError::Conflict(format!(
                        "function {} names missing device {device}",
                        function.guid
                    )));
                }
            }
            let (sheet, representation) = match &function.placement {
                Placement::Unplaced => (None, None),
                Placement::Placed {
                    sheet,
                    representation,
                } => (Some(sheet), Some(representation)),
            };
            tx.prepare_cached(
                "INSERT INTO device_function
                     (guid, device_guid, definition, role, placed_sheet, placed_representation, properties)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (guid) DO UPDATE SET device_guid = excluded.device_guid,
                     definition = excluded.definition, role = excluded.role,
                     placed_sheet = excluded.placed_sheet,
                     placed_representation = excluded.placed_representation,
                     properties = excluded.properties",
            )?
            .execute(params![
                function.guid,
                function.device,
                function.definition,
                function.role.as_str(),
                sheet,
                representation,
                to_json(&function.properties)
            ])?;
        }
        LogicalOp::DeleteFunction(guid) => {
            let removed = tx
                .prepare_cached("DELETE FROM device_function WHERE guid = ?1")?
                .execute([guid])?;
            if removed == 0 {
                return Err(not_found("function", guid));
            }
        }
        LogicalOp::SetPartAssignments { device, parts } => {
            if !exists(tx, "SELECT 1 FROM device WHERE guid = ?1", device)? {
                return Err(not_found("device", device));
            }
            validate_part_refs(parts)?;
            tx.prepare_cached("DELETE FROM part_assignment WHERE device_guid = ?1")?
                .execute([device])?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO part_assignment (device_guid, position, catalog_id, part_id, quantity)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (position, part) in parts.iter().enumerate() {
                insert.execute(params![
                    device,
                    position as i64,
                    part.catalog_id,
                    part.part_id,
                    part.quantity
                ])?;
            }
        }
        LogicalOp::PutTask(task) => {
            tx.prepare_cached(
                "INSERT INTO pending_task (op_id, kind, state, objects, expected_revisions, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (op_id) DO UPDATE SET kind = excluded.kind, state = excluded.state,
                     objects = excluded.objects, expected_revisions = excluded.expected_revisions,
                     payload = excluded.payload",
            )?
            .execute(params![
                task.op_id,
                task.kind,
                task.state.as_str(),
                to_json(&task.objects),
                to_json(&task.expected_revisions),
                task.payload
            ])?;
        }
        LogicalOp::DeleteTask(op_id) => {
            let removed = tx
                .prepare_cached("DELETE FROM pending_task WHERE op_id = ?1")?
                .execute([op_id])?;
            if removed == 0 {
                return Err(not_found("task", op_id));
            }
        }
        LogicalOp::PutDecision(decision) => {
            tx.prepare_cached(
                "INSERT INTO message_decision (code, object_guid, state, justification)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (code, object_guid) DO UPDATE SET state = excluded.state,
                     justification = excluded.justification",
            )?
            .execute(params![
                decision.code,
                decision.object,
                decision.state.as_str(),
                decision.justification
            ])?;
        }
        LogicalOp::DeleteDecision { code, object } => {
            let removed = tx
                .prepare_cached(
                    "DELETE FROM message_decision WHERE code = ?1 AND object_guid = ?2",
                )?
                .execute(params![code, object])?;
            if removed == 0 {
                return Err(StoreError::NotFound {
                    what: "message decision",
                    key: format!("{code}/{object}"),
                });
            }
        }
    }
    Ok(())
}

/// Invariante de fechamento do lote, igual ao do armazenamento em memória: a
/// função principal de todo dispositivo existe e pertence a esse dispositivo.
fn check_integrity(tx: &Transaction<'_>) -> Result<()> {
    let broken: Option<(Guid, Guid)> = tx
        .prepare_cached(
            "SELECT d.guid, d.main_function FROM device AS d
             LEFT JOIN device_function AS f ON f.guid = d.main_function
             WHERE d.main_function IS NOT NULL AND (f.guid IS NULL OR f.device_guid IS NOT d.guid)
             ORDER BY d.guid LIMIT 1",
        )?
        .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    match broken {
        Some((device, main)) => Err(main_function_conflict(&device, &main)),
        None => Ok(()),
    }
}

fn not_found(what: &'static str, guid: &Guid) -> StoreError {
    StoreError::NotFound {
        what,
        key: guid.to_string(),
    }
}

/// Banco de dados lógico permanente do projeto (`<project>.ocep.data.db`).
pub struct SqliteLogicalStore {
    conn: Connection,
    path: PathBuf,
    last_migration: Option<MigrationReport>,
}

impl SqliteLogicalStore {
    /// Compara o estado durável da tarefa e confirma seus efeitos lógicos sob
    /// uma única transação de escrita do SQLite. Uma sessão desatualizada não
    /// pode fazer Done regredir nem reaplicar efeitos sobre uma edição mais nova do autor.
    pub fn advance_task(&mut self,id:&Guid,payload:&str,complete:bool)->Result<bool>{
        let tx=self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut task=tx.query_row(&format!("SELECT {TASK_COLUMNS} FROM pending_task WHERE op_id=?1"),[id],task_row).optional()?.ok_or_else(||not_found("task",id))?;
        if task.payload!=payload{return Err(StoreError::Conflict("Project task payload changed".into()));}
        if task.state==TaskState::Done{tx.commit()?;return Ok(false);}
        let ops:Vec<LogicalOp>=if complete{let value:serde_json::Value=serde_json::from_str(&task.payload)?;serde_json::from_value(value.get("forward").cloned().ok_or_else(||StoreError::Invalid("Task has no logical effect plan".into()))?)?}else{vec![]};
        if ops.iter().any(|op|matches!(op,LogicalOp::PutTask(t) if &t.op_id==id)||matches!(op,LogicalOp::DeleteTask(t) if t==id)){return Err(StoreError::Invalid("Task effects cannot replace their own state".into()));}
        for op in &ops{apply_op(&tx,op)?;}
        task.state=if complete{TaskState::Done}else{TaskState::DrawingApplied};apply_op(&tx,&LogicalOp::PutTask(task))?;check_integrity(&tx)?;tx.commit()?;Ok(true)
    }
    /// Cópias independentes mudam o projeto dono, mantendo os GUIDs internos.
    pub fn reidentify(&mut self,expected:&Guid,owner:&Guid)->Result<()> {
        if self.project_id()?!=*expected{return Err(crate::StoreError::ProjectMismatch {expected:expected.to_string(),found:self.project_id()?.to_string()});}
        // Cópias de projeto mantêm os GUIDs internos e as operações pendentes.
        // Só o projeto dono muda; os payloads opacos das tarefas ficam intactos.
        let tx=self.conn.transaction()?;
        tx.execute("UPDATE project SET project_id=?1 WHERE singleton=1",[owner])?;
        tx.commit()?;Ok(())
    }
    /// Cria um banco lógico vazio para `project_id`. Falha quando o arquivo
    /// já existe.
    pub fn create(path: impl AsRef<Path>, project_id: &Guid) -> Result<Self> {
        let path = path.as_ref();
        let conn = migrate::create_new(path, DbKind::Logical, LOGICAL_MIGRATIONS, |conn| {
            conn.execute(
                "INSERT INTO project (singleton, project_id) VALUES (1, ?1)",
                [project_id],
            )?;
            Ok(())
        })?;
        Ok(Self {
            conn,
            path: path.to_owned(),
            last_migration: None,
        })
    }

    /// Abre um banco lógico existente, migrando-o quando é mais antigo.
    /// Um arquivo ausente ou danificado é erro; nada é criado no lugar dele.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let (conn, last_migration) =
            migrate::open_permanent(path, DbKind::Logical, LOGICAL_MIGRATIONS)?;
        Ok(Self {
            conn,
            path: path.to_owned(),
            last_migration,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A migração que `open` executou, se houver.
    pub fn last_migration(&self) -> Option<&MigrationReport> {
        self.last_migration.as_ref()
    }

    /// Cópia consistente do banco num arquivo novo (`VACUUM INTO`).
    pub fn backup_to(&self, dest: impl AsRef<Path>) -> Result<()> {
        migrate::backup_into(&self.conn, dest.as_ref())
    }

    /// Fecha a conexão, relatando uma falha em vez de ignorá-la.
    pub fn close(self) -> Result<()> {
        self.conn.close().map_err(|(_, error)| error.into())
    }

    fn query_all<T>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
        map: fn(&Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>> {
        let mut statement = self.conn.prepare_cached(sql)?;
        let rows = statement.query_map(params, map)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

impl Store for SqliteLogicalStore {
    fn kind(&self) -> DbKind {
        DbKind::Logical
    }

    fn durability(&self) -> Durability {
        Durability::Durable
    }
}

impl LogicalStore for SqliteLogicalStore {
    fn project_id(&self) -> Result<Guid> {
        Ok(self.conn.query_row(
            "SELECT project_id FROM project WHERE singleton = 1",
            [],
            |row| row.get(0),
        )?)
    }

    fn apply(&mut self, ops: &[LogicalOp]) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        for op in ops {
            apply_op(&tx, op)?;
        }
        check_integrity(&tx)?;
        tx.commit()?;
        Ok(())
    }

    fn property(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT value FROM project_property WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()?)
    }

    fn properties(&self) -> Result<Vec<(String, String)>> {
        self.query_all(
            "SELECT key, value FROM project_property ORDER BY key",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
    }

    fn device(&self, guid: &Guid) -> Result<Option<Device>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {DEVICE_COLUMNS} FROM device WHERE guid = ?1"
            ))?
            .query_row([guid], device_row)
            .optional()?)
    }

    fn devices(&self) -> Result<Vec<Device>> {
        self.query_all(
            &format!("SELECT {DEVICE_COLUMNS} FROM device ORDER BY guid"),
            [],
            device_row,
        )
    }

    fn function(&self, guid: &Guid) -> Result<Option<Function>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {FUNCTION_COLUMNS} FROM device_function WHERE guid = ?1"
            ))?
            .query_row([guid], function_row)
            .optional()?)
    }

    fn functions(&self) -> Result<Vec<Function>> {
        self.query_all(
            &format!("SELECT {FUNCTION_COLUMNS} FROM device_function ORDER BY guid"),
            [],
            function_row,
        )
    }

    fn functions_of_device(&self, device: &Guid) -> Result<Vec<Function>> {
        self.query_all(
            &format!("SELECT {FUNCTION_COLUMNS} FROM device_function WHERE device_guid = ?1 ORDER BY guid"),
            [device],
            function_row,
        )
    }

    fn part_assignments(&self, device: &Guid) -> Result<Vec<PartRef>> {
        self.query_all(
            "SELECT catalog_id, part_id, quantity FROM part_assignment
             WHERE device_guid = ?1 ORDER BY position",
            [device],
            |row| {
                Ok(PartRef {
                    catalog_id: row.get(0)?,
                    part_id: row.get(1)?,
                    quantity: row.get(2)?,
                })
            },
        )
    }

    fn task(&self, op_id: &Guid) -> Result<Option<PendingTask>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT {TASK_COLUMNS} FROM pending_task WHERE op_id = ?1"
            ))?
            .query_row([op_id], task_row)
            .optional()?)
    }

    fn tasks(&self) -> Result<Vec<PendingTask>> {
        self.query_all(
            &format!("SELECT {TASK_COLUMNS} FROM pending_task ORDER BY op_id"),
            [],
            task_row,
        )
    }

    fn decisions(&self) -> Result<Vec<MessageDecision>> {
        self.query_all(
            "SELECT code, object_guid, state, justification FROM message_decision
             ORDER BY code, object_guid",
            [],
            |row| {
                Ok(MessageDecision {
                    code: row.get(0)?,
                    object: row.get(1)?,
                    state: enum_column(row, 2, DecisionState::parse)?,
                    justification: row.get(3)?,
                })
            },
        )
    }
}
