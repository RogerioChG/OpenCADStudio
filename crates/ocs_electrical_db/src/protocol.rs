//! Requisições tipadas ao worker, executadas sobre os mesmos armazenamentos SQL nos dois alvos.
//! Cada requisição tem no máximo uma conexão por arquivo e a fecha antes de responder.

use crate::{
    CatalogOp, CatalogStore, DbKind, Guid, IndexStore, LogicalOp, LogicalStore, PartQuery, Result,
    SheetIndex, SqliteCatalogStore, SqliteIndexStore, SqliteLogicalStore, StoreError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Exists {path:PathBuf},
    /// Remove só uma imagem de captura SQL privada, nomeada por GUID, e seus arquivos auxiliares.
    RemoveCapture {path:PathBuf},
    Reidentify {path:PathBuf,expected:Guid,owner:Guid},
    CreateLogical {
        path: PathBuf,
        owner: Guid,
    },
    CreateCatalog {
        path: PathBuf,
        owner: Guid,
        name: String,
    },
    Logical {
        path: PathBuf,
        command: LogicalCommand,
    },
    Catalog {
        path: PathBuf,
        command: CatalogCommand,
    },
    Index {
        path: PathBuf,
        owner: Guid,
        command: IndexCommand,
    },
    Backup {
        path: PathBuf,
        kind: DbKind,
        dest: PathBuf,
    },
    Export {
        path: PathBuf,
        kind: DbKind,
    },
    Import {
        path: PathBuf,
        kind: DbKind,
        bytes: Vec<u8>,
    },
    DiscardIndex {
        path: PathBuf,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum LogicalCommand {
    AdvanceTask {guid:Guid,payload:String,complete:bool},
    ProjectId,
    Apply { ops: Vec<LogicalOp> },
    Property { key: String },
    Properties,
    Device { guid: Guid },
    Devices,
    Function { guid: Guid },
    Functions,
    FunctionsOfDevice { guid: Guid },
    PartAssignments { guid: Guid },
    Task { guid: Guid },
    Tasks,
    Decisions,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CatalogCommand {
    Info,
    Apply { ops: Vec<CatalogOp> },
    Part { guid: Guid },
    FindParts { query: PartQuery },
    PartCount,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IndexCommand {
    Status,
    MarkStale { reason: String },
    ReplaceAll { sheets: Vec<SheetIndex> },
    ReplaceSheet { sheet: SheetIndex },
    RemoveSheet { guid: Guid },
    Clear,
    SheetSource { guid: Guid },
    Sheets,
    Object { guid: Guid },
    ObjectsOnSheet { guid: Guid },
    ObjectsOfFunction { guid: Guid },
    ObjectsWithTag { tag: String },
}

/// Rejeita apelidos e nomes de arquivo mágicos do SQLite na fronteira do worker. Os nomes
/// de arquivo são componentes únicos nos dois alvos (sem travessia, URIs nem bancos em RAM).
fn validate_path(path: &Path) -> Result<()> {
    let name = path
        .to_str()
        .ok_or_else(|| StoreError::Invalid("filename is not UTF-8".into()))?;
    if name.is_empty()
        || name == "."
        || name.contains("..")
        || name.contains(['/', '\\', ':', '\0'])
        || name.len() > 400
    {
        return Err(StoreError::Invalid(
            "expected a database filename of at most 400 UTF-8 bytes".into(),
        ));
    }
    if !(name.ends_with(".db") || name.ends_with(".bak")) {
        return Err(StoreError::Invalid(
            "expected a .db database or .bak backup filename".into(),
        ));
    }
    crate::sqlite::files::validate_database_path(path)?;
    Ok(())
}

impl Request {
    fn validate_paths(&self) -> Result<()> {
        let path = match self {
            Self::RemoveCapture {path} | Self::Exists {path} | Self::Reidentify {path,..} | Self::CreateLogical { path, .. }
            | Self::CreateCatalog { path, .. }
            | Self::Logical { path, .. }
            | Self::Catalog { path, .. }
            | Self::Index { path, .. }
            | Self::Backup { path, .. }
            | Self::Export { path, .. }
            | Self::Import { path, .. }
            | Self::DiscardIndex { path } => path,
        };
        validate_path(path)?;
        if let Self::Backup { dest, .. } = self {
            validate_path(dest)?;
        }
        Ok(())
    }
}

fn value(value: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(value)?)
}

pub fn execute(request: Request) -> Result<Value> {
    request.validate_paths()?;
    execute_validated(request)
}

/// Adaptador nativo de projeto: valida nomes de arquivo no estilo do worker antes de resolvê-los
/// dentro de uma pasta de projeto de quem chama. Nunca muda o cwd do processo.
#[cfg(not(target_arch = "wasm32"))]
pub fn execute_at(root: &Path, mut request: Request) -> Result<Value> {
    request.validate_paths()?;
    let path = match &mut request {
        Request::RemoveCapture {path} | Request::Exists {path} | Request::Reidentify {path,..} | Request::CreateLogical { path, .. } | Request::CreateCatalog { path, .. } |
        Request::Logical { path, .. } | Request::Catalog { path, .. } | Request::Index { path, .. } |
        Request::Backup { path, .. } | Request::Export { path, .. } | Request::Import { path, .. } |
        Request::DiscardIndex { path } => path,
    };
    *path = root.join(&*path);
    if let Request::Backup { dest, .. } = &mut request { *dest = root.join(&*dest); }
    execute_validated(request)
}

fn execute_validated(request: Request) -> Result<Value> {
    match request {
        Request::RemoveCapture {path} => {
            let name=path.file_name().and_then(|n|n.to_str()).unwrap_or("");
            // Nomes de arquivo do navegador têm o prefixo de namespace de 32 hex do projeto.
            let (prefix,tail)=name.rsplit_once("ocs-capture-").ok_or_else(||StoreError::Invalid("Not a private capture image".into()))?;
            let valid_prefix=prefix.is_empty()||prefix.as_bytes().strip_suffix(b"-").is_some_and(|p|p.len()==32&&p.iter().all(u8::is_ascii_hexdigit));
            let id=tail.strip_suffix(".bak").ok_or_else(||StoreError::Invalid("Not a private capture image".into()))?;
            if !valid_prefix||Guid::parse(id).is_err()||id.len()!=36 {
                return Err(StoreError::Invalid("Not a private capture image".into()));
            }
            crate::sqlite::files::remove(&path)?;
            for suffix in ["-journal","-wal","-shm"] {
                let mut sidecar=path.as_os_str().to_owned();sidecar.push(suffix);
                crate::sqlite::files::remove(Path::new(&sidecar))?;
            }
            Ok(Value::Null)
        }
        Request::Exists {path}=>value(crate::sqlite::files::exists(&path)?),
        Request::Reidentify {path,expected,owner} => {
            let mut store=SqliteLogicalStore::open(path)?;
            store.reidentify(&expected,&owner)?;store.close()?;Ok(Value::Null)
        }
        Request::CreateLogical { path, owner } => {
            SqliteLogicalStore::create(path, &owner)?.close()?;
            Ok(Value::Null)
        }
        Request::CreateCatalog { path, owner, name } => {
            SqliteCatalogStore::create(path, &owner, &name)?.close()?;
            Ok(Value::Null)
        }
        Request::Logical { path, command } => {
            let mut store = SqliteLogicalStore::open(path)?;
            let result = (|| match command {
                LogicalCommand::ProjectId => value(store.project_id()?),
                LogicalCommand::AdvanceTask {guid,payload,complete}=>value(store.advance_task(&guid,&payload,complete)?),
                LogicalCommand::Apply { ops } => value(store.apply(&ops)?),
                LogicalCommand::Property { key } => value(store.property(&key)?),
                LogicalCommand::Properties => value(store.properties()?),
                LogicalCommand::Device { guid } => value(store.device(&guid)?),
                LogicalCommand::Devices => value(store.devices()?),
                LogicalCommand::Function { guid } => value(store.function(&guid)?),
                LogicalCommand::Functions => value(store.functions()?),
                LogicalCommand::FunctionsOfDevice { guid } => {
                    value(store.functions_of_device(&guid)?)
                }
                LogicalCommand::PartAssignments { guid } => value(store.part_assignments(&guid)?),
                LogicalCommand::Task { guid } => value(store.task(&guid)?),
                LogicalCommand::Tasks => value(store.tasks()?),
                LogicalCommand::Decisions => value(store.decisions()?),
            })();
            let close = store.close();
            result.and_then(|value| {
                close?;
                Ok(value)
            })
        }
        Request::Catalog { path, command } => {
            let mut store = SqliteCatalogStore::open(path)?;
            let result = (|| match command {
                CatalogCommand::Info => value(store.catalog_info()?),
                CatalogCommand::Apply { ops } => value(store.apply(&ops)?),
                CatalogCommand::Part { guid } => value(store.part(&guid)?),
                CatalogCommand::FindParts { query } => value(store.find_parts(&query)?),
                CatalogCommand::PartCount => value(store.part_count()?),
            })();
            let close = store.close();
            result.and_then(|value| {
                close?;
                Ok(value)
            })
        }
        Request::Index {
            path,
            owner,
            command,
        } => {
            let mut store = SqliteIndexStore::open(path, &owner)?;
            let result = (|| match command {
                IndexCommand::Status => value(store.index_status()?),
                IndexCommand::MarkStale { reason } => value(store.mark_stale(&reason)?),
                IndexCommand::ReplaceAll { sheets } => value(store.replace_all(&sheets)?),
                IndexCommand::ReplaceSheet { sheet } => value(store.replace_sheet(&sheet)?),
                IndexCommand::RemoveSheet { guid } => value(store.remove_sheet(&guid)?),
                IndexCommand::Clear => value(store.clear()?),
                IndexCommand::SheetSource { guid } => value(store.sheet_source(&guid)?),
                IndexCommand::Sheets => value(store.sheets()?),
                IndexCommand::Object { guid } => value(store.object(&guid)?),
                IndexCommand::ObjectsOnSheet { guid } => value(store.objects_on_sheet(&guid)?),
                IndexCommand::ObjectsOfFunction { guid } => {
                    value(store.objects_of_function(&guid)?)
                }
                IndexCommand::ObjectsWithTag { tag } => value(store.objects_with_tag(&tag)?),
            })();
            let close = store.close();
            result.and_then(|value| {
                close?;
                Ok(value)
            })
        }
        Request::Backup { path, kind, dest } => {
            match kind {
                DbKind::Logical => {
                    let store = SqliteLogicalStore::open(path)?;
                    store.backup_to(dest)?;
                    store.close()?;
                }
                DbKind::Catalog => {
                    let store = SqliteCatalogStore::open(path)?;
                    store.backup_to(dest)?;
                    store.close()?;
                }
                DbKind::Index => {
                    return Err(StoreError::Invalid(
                        "back up permanent sources; rebuild the derived index".into(),
                    ))
                }
            }
            Ok(Value::Null)
        }
        Request::Export { path, kind } => {
            value(crate::sqlite::migrate::export_image(&path,kind)?)
        }
        Request::Import { path, kind, bytes } => {
            if crate::sqlite::files::exists(&path)? {
                return Err(StoreError::AlreadyExists(path));
            }
            // Rejeita entrada vazia/estranha antes de publicar um arquivo. O quick_check
            // completo do SQLite e as checagens de aplicação/esquema vêm depois da transferência.
            if bytes.len() < 512 || !bytes.starts_with(b"SQLite format 3\0") {
                return Err(StoreError::Corrupt("invalid SQLite image".into()));
            }
            let raw_size = u16::from_be_bytes([bytes[16], bytes[17]]);
            let page_size = if raw_size == 1 {
                65536
            } else {
                usize::from(raw_size)
            };
            if !(512..=65536).contains(&page_size)
                || !page_size.is_power_of_two()
                || bytes.len() % page_size != 0
            {
                return Err(StoreError::Corrupt(
                    "invalid SQLite page size or image alignment".into(),
                ));
            }
            crate::sqlite::files::import(&path, &bytes)?;
            if let Err(error) = crate::sqlite::migrate::verify_image(&path, kind) {
                crate::sqlite::files::remove(&path)?;
                return Err(error);
            }
            Ok(Value::Null)
        }
        Request::DiscardIndex { path } => {
            SqliteIndexStore::discard(path)?;
            Ok(Value::Null)
        }
    }
}

pub fn error_code(error: &StoreError) -> &'static str {
    match error {
        StoreError::Missing(_) => "missing",
        StoreError::AlreadyExists(_) => "already_exists",
        StoreError::WrongKind { .. } => "wrong_kind",
        StoreError::Corrupt(_) => "corrupt",
        StoreError::NewerSchema { .. } => "newer_schema",
        StoreError::ProjectMismatch { .. } => "project_mismatch",
        StoreError::Migration { .. } => "migration",
        StoreError::Recovery { .. } => "recovery_required",
        StoreError::NotFound { .. } => "not_found",
        StoreError::Conflict(_) => "conflict",
        StoreError::Invalid(_) | StoreError::InvalidGuid(_) => "invalid",
        StoreError::Io(_) => "io",
        StoreError::Backend(_) => "backend",
    }
}

pub fn response(result: Result<Value>) -> Value {
    match result {
        Ok(value) => json!({"ok": true, "value": value}),
        Err(error) => {
            let mut detail = json!({"code": error_code(&error), "message": error.to_string()});
            if let StoreError::Recovery { path, backup, .. } = &error {
                detail["path"] = json!(path);
                detail["backup"] = json!(backup);
            }
            json!({"ok": false, "error": detail})
        }
    }
}
