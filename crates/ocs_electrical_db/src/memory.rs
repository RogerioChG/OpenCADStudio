//! Armazenamentos em memória: testes, sessões temporárias e a compilação web.
//!
//! Eles impõem as mesmas regras dos armazenamentos SQLite (os testes de
//! contrato rodam a mesma bateria contra ambos) e informam
//! [`Durability::Session`]. Um lote é aplicado a uma cópia dos dados e só
//! entra no lugar quando todas as operações deram certo, o que dá o mesmo
//! comportamento de tudo-ou-nada de uma transação SQLite.
//!
//! Persistir um armazenamento em memória é explícito:
//! [`MemoryLogicalStore::to_snapshot`] (e os equivalentes de catálogo/índice)
//! produzem um envelope JSON versionado que `from_snapshot` lê de volta,
//! recusando outros tipos e versões mais novas. A implementação web legada guarda esses
//! instantâneos no armazenamento do navegador (`crate::web`, fora da compilação atual);
//! [`MemoryLogicalStore::generation`] avisa o hospedeiro quando é hora de gravar.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::error::{Result, StoreError};
use crate::guid::Guid;
use crate::model::{
    CatalogInfo, CatalogOp, Device, Function, IndexState, IndexStatus, IndexedObject, LogicalOp,
    MessageDecision, Part, PartQuery, PartRef, PendingTask, SheetIndex, SheetSource,
};
use crate::schema::{
    contains_ascii_ci, main_function_conflict, validate_full_build, validate_part_refs,
    validate_sheet_index,
};
use crate::store::{CatalogStore, DbKind, Durability, IndexStore, LogicalStore, Store};

/// Campo `format` de todo envelope de instantâneo.
pub const SNAPSHOT_FORMAT: &str = "ocs-electrical-snapshot";

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    format: String,
    kind: String,
    schema_version: u32,
    data: T,
}

fn encode<T: Serialize>(kind: DbKind, data: &T) -> Vec<u8> {
    let envelope = Envelope {
        format: SNAPSHOT_FORMAT.to_owned(),
        kind: kind.as_str().to_owned(),
        schema_version: kind.current_schema_version(),
        data,
    };
    // Serializar mapas simples, strings e números não pode falhar.
    serde_json::to_vec(&envelope).unwrap_or_default()
}

fn decode<T: DeserializeOwned>(kind: DbKind, bytes: &[u8]) -> Result<T> {
    let envelope: Envelope<serde_json::Value> = serde_json::from_slice(bytes)?;
    if envelope.format != SNAPSHOT_FORMAT {
        return Err(StoreError::Corrupt(format!(
            "unknown snapshot format {:?}",
            envelope.format
        )));
    }
    if envelope.kind != kind.as_str() {
        let found = [DbKind::Logical, DbKind::Catalog, DbKind::Index]
            .into_iter()
            .find(|candidate| candidate.as_str() == envelope.kind);
        return Err(StoreError::WrongKind {
            expected: kind,
            found,
        });
    }
    let supported = kind.current_schema_version();
    if envelope.schema_version > supported {
        return Err(StoreError::NewerSchema {
            kind,
            found: envelope.schema_version,
            supported,
        });
    }
    // A versão 1 é a única até agora; versões mais antigas são convertidas aqui.
    Ok(serde_json::from_value(envelope.data)?)
}

/// `(kind, schema_version)` registrados num envelope de instantâneo, lidos sem
/// decodificar os dados (para fazer backup de um instantâneo antigo antes de convertê-lo).
pub fn snapshot_header(bytes: &[u8]) -> Result<(String, u32)> {
    let envelope: Envelope<serde::de::IgnoredAny> = serde_json::from_slice(bytes)?;
    if envelope.format != SNAPSHOT_FORMAT {
        return Err(StoreError::Corrupt(format!(
            "unknown snapshot format {:?}",
            envelope.format
        )));
    }
    Ok((envelope.kind, envelope.schema_version))
}

fn decision_key(code: &str, object: &Guid) -> String {
    format!("{code}\u{1f}{object}")
}

// ---------------------------------------------------------------------------
// Lógico
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LogicalData {
    project_id: Guid,
    properties: BTreeMap<String, String>,
    devices: BTreeMap<Guid, Device>,
    functions: BTreeMap<Guid, Function>,
    part_assignments: BTreeMap<Guid, Vec<PartRef>>,
    tasks: BTreeMap<Guid, PendingTask>,
    /// Indexado por `code \x1f object`, que ordena como `(code, object)`.
    decisions: BTreeMap<String, MessageDecision>,
}

impl LogicalData {
    /// Invariante de fechamento do lote: a função principal de todo
    /// dispositivo existe e pertence a esse dispositivo. Verificado uma vez
    /// por lote, então um dispositivo e sua função principal podem ser criados
    /// (ou uma nova principal eleita) em qualquer ordem dentro de um lote.
    fn check_integrity(&self) -> Result<()> {
        for device in self.devices.values() {
            if let Some(main) = &device.main_function {
                let owned = self
                    .functions
                    .get(main)
                    .is_some_and(|function| function.device.as_ref() == Some(&device.guid));
                if !owned {
                    return Err(main_function_conflict(&device.guid, main));
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, op: &LogicalOp) -> Result<()> {
        match op {
            LogicalOp::SetProperty { key, value } => {
                match value {
                    Some(value) => self.properties.insert(key.clone(), value.clone()),
                    None => self.properties.remove(key),
                };
            }
            LogicalOp::PutDevice(device) => {
                self.devices.insert(device.guid.clone(), device.clone());
            }
            LogicalOp::DeleteDevice(guid) => {
                if !self.devices.contains_key(guid) {
                    return Err(not_found("device", guid));
                }
                if let Some(function) = self
                    .functions
                    .values()
                    .find(|f| f.device.as_ref() == Some(guid))
                {
                    return Err(StoreError::Conflict(format!(
                        "device {guid} still has function {}",
                        function.guid
                    )));
                }
                self.devices.remove(guid);
                self.part_assignments.remove(guid);
            }
            LogicalOp::PutFunction(function) => {
                if let Some(device) = &function.device {
                    if !self.devices.contains_key(device) {
                        return Err(StoreError::Conflict(format!(
                            "function {} names missing device {device}",
                            function.guid
                        )));
                    }
                }
                self.functions
                    .insert(function.guid.clone(), function.clone());
            }
            LogicalOp::DeleteFunction(guid) => {
                if self.functions.remove(guid).is_none() {
                    return Err(not_found("function", guid));
                }
            }
            LogicalOp::SetPartAssignments { device, parts } => {
                if !self.devices.contains_key(device) {
                    return Err(not_found("device", device));
                }
                validate_part_refs(parts)?;
                if parts.is_empty() {
                    self.part_assignments.remove(device);
                } else {
                    self.part_assignments.insert(device.clone(), parts.clone());
                }
            }
            LogicalOp::PutTask(task) => {
                self.tasks.insert(task.op_id.clone(), task.clone());
            }
            LogicalOp::DeleteTask(op_id) => {
                if self.tasks.remove(op_id).is_none() {
                    return Err(not_found("task", op_id));
                }
            }
            LogicalOp::PutDecision(decision) => {
                self.decisions.insert(
                    decision_key(&decision.code, &decision.object),
                    decision.clone(),
                );
            }
            LogicalOp::DeleteDecision { code, object } => {
                if self.decisions.remove(&decision_key(code, object)).is_none() {
                    return Err(StoreError::NotFound {
                        what: "message decision",
                        key: format!("{code}/{object}"),
                    });
                }
            }
        }
        Ok(())
    }
}

fn not_found(what: &'static str, guid: &Guid) -> StoreError {
    StoreError::NotFound {
        what,
        key: guid.to_string(),
    }
}

/// Banco de dados lógico do projeto mantido em memória.
#[derive(Debug, Clone)]
pub struct MemoryLogicalStore {
    data: LogicalData,
    generation: u64,
}

impl MemoryLogicalStore {
    /// Um banco lógico vazio para `project_id`.
    pub fn new(project_id: Guid) -> Self {
        Self {
            data: LogicalData {
                project_id,
                properties: BTreeMap::new(),
                devices: BTreeMap::new(),
                functions: BTreeMap::new(),
                part_assignments: BTreeMap::new(),
                tasks: BTreeMap::new(),
                decisions: BTreeMap::new(),
            },
            generation: 0,
        }
    }

    /// Número de lotes de gravação confirmados desde que este valor foi criado
    /// ou carregado. Uma camada de persistência grava quando ele muda.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Instantâneo versionado do banco inteiro.
    pub fn to_snapshot(&self) -> Vec<u8> {
        encode(DbKind::Logical, &self.data)
    }

    /// Lê um instantâneo gravado por [`MemoryLogicalStore::to_snapshot`].
    pub fn from_snapshot(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            data: decode(DbKind::Logical, bytes)?,
            generation: 0,
        })
    }
}

impl Store for MemoryLogicalStore {
    fn kind(&self) -> DbKind {
        DbKind::Logical
    }

    fn durability(&self) -> Durability {
        Durability::Session
    }
}

impl LogicalStore for MemoryLogicalStore {
    fn project_id(&self) -> Result<Guid> {
        Ok(self.data.project_id.clone())
    }

    fn apply(&mut self, ops: &[LogicalOp]) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let mut next = self.data.clone();
        for op in ops {
            next.apply(op)?;
        }
        next.check_integrity()?;
        self.data = next;
        self.generation += 1;
        Ok(())
    }

    fn property(&self, key: &str) -> Result<Option<String>> {
        Ok(self.data.properties.get(key).cloned())
    }

    fn properties(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .data
            .properties
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect())
    }

    fn device(&self, guid: &Guid) -> Result<Option<Device>> {
        Ok(self.data.devices.get(guid).cloned())
    }

    fn devices(&self) -> Result<Vec<Device>> {
        Ok(self.data.devices.values().cloned().collect())
    }

    fn function(&self, guid: &Guid) -> Result<Option<Function>> {
        Ok(self.data.functions.get(guid).cloned())
    }

    fn functions(&self) -> Result<Vec<Function>> {
        Ok(self.data.functions.values().cloned().collect())
    }

    fn functions_of_device(&self, device: &Guid) -> Result<Vec<Function>> {
        Ok(self
            .data
            .functions
            .values()
            .filter(|function| function.device.as_ref() == Some(device))
            .cloned()
            .collect())
    }

    fn part_assignments(&self, device: &Guid) -> Result<Vec<PartRef>> {
        Ok(self
            .data
            .part_assignments
            .get(device)
            .cloned()
            .unwrap_or_default())
    }

    fn task(&self, op_id: &Guid) -> Result<Option<PendingTask>> {
        Ok(self.data.tasks.get(op_id).cloned())
    }

    fn tasks(&self) -> Result<Vec<PendingTask>> {
        Ok(self.data.tasks.values().cloned().collect())
    }

    fn decisions(&self) -> Result<Vec<MessageDecision>> {
        Ok(self.data.decisions.values().cloned().collect())
    }
}

// ---------------------------------------------------------------------------
// Catálogo
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CatalogData {
    info: CatalogInfo,
    parts: BTreeMap<Guid, Part>,
}

impl CatalogData {
    fn apply(&mut self, op: &CatalogOp) -> Result<()> {
        match op {
            CatalogOp::PutPart(part) => {
                if let Some(other) = self.parts.values().find(|other| {
                    other.guid != part.guid
                        && other.manufacturer == part.manufacturer
                        && other.catalog == part.catalog
                        && other.assembly_code == part.assembly_code
                }) {
                    return Err(duplicate_part(part, &other.guid));
                }
                self.parts.insert(part.guid.clone(), part.clone());
            }
            CatalogOp::DeletePart(guid) => {
                if self.parts.remove(guid).is_none() {
                    return Err(not_found("part", guid));
                }
            }
            CatalogOp::SetName(name) => self.info.name = name.clone(),
        }
        Ok(())
    }
}

pub(crate) fn duplicate_part(part: &Part, other: &Guid) -> StoreError {
    StoreError::Conflict(format!(
        "part {} duplicates {other} ({} / {} / {:?})",
        part.guid, part.manufacturer, part.catalog, part.assembly_code
    ))
}

pub(crate) fn part_matches(part: &Part, query: &PartQuery) -> bool {
    query
        .family
        .as_ref()
        .is_none_or(|family| part.family.eq_ignore_ascii_case(family))
        && query
            .manufacturer
            .as_ref()
            .is_none_or(|manufacturer| part.manufacturer.eq_ignore_ascii_case(manufacturer))
        && query.text.as_ref().is_none_or(|text| {
            contains_ascii_ci(&part.catalog, text)
                || contains_ascii_ci(&part.manufacturer, text)
                || contains_ascii_ci(&part.description, text)
        })
}

/// Catálogo de peças mantido em memória.
#[derive(Debug, Clone)]
pub struct MemoryCatalogStore {
    data: CatalogData,
    generation: u64,
}

impl MemoryCatalogStore {
    /// Um catálogo vazio na revisão 0.
    pub fn new(catalog_id: Guid, name: &str) -> Self {
        Self {
            data: CatalogData {
                info: CatalogInfo {
                    catalog_id,
                    name: name.to_owned(),
                    revision: 0,
                },
                parts: BTreeMap::new(),
            },
            generation: 0,
        }
    }

    /// Lotes de gravação confirmados desde a criação ou o carregamento.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn to_snapshot(&self) -> Vec<u8> {
        encode(DbKind::Catalog, &self.data)
    }

    pub fn from_snapshot(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            data: decode(DbKind::Catalog, bytes)?,
            generation: 0,
        })
    }
}

impl Store for MemoryCatalogStore {
    fn kind(&self) -> DbKind {
        DbKind::Catalog
    }

    fn durability(&self) -> Durability {
        Durability::Session
    }
}

impl CatalogStore for MemoryCatalogStore {
    fn catalog_info(&self) -> Result<CatalogInfo> {
        Ok(self.data.info.clone())
    }

    fn apply(&mut self, ops: &[CatalogOp]) -> Result<()> {
        if ops.is_empty() {
            return Ok(());
        }
        let mut next = self.data.clone();
        for op in ops {
            next.apply(op)?;
        }
        next.info.revision += 1;
        self.data = next;
        self.generation += 1;
        Ok(())
    }

    fn part(&self, guid: &Guid) -> Result<Option<Part>> {
        Ok(self.data.parts.get(guid).cloned())
    }

    fn find_parts(&self, query: &PartQuery) -> Result<Vec<Part>> {
        let mut parts: Vec<Part> = self
            .data
            .parts
            .values()
            .filter(|part| part_matches(part, query))
            .cloned()
            .collect();
        parts.sort_by(|a, b| {
            (&a.manufacturer, &a.catalog, &a.assembly_code, &a.guid).cmp(&(
                &b.manufacturer,
                &b.catalog,
                &b.assembly_code,
                &b.guid,
            ))
        });
        if let Some(limit) = query.limit {
            parts.truncate(limit);
        }
        Ok(parts)
    }

    fn part_count(&self) -> Result<usize> {
        Ok(self.data.parts.len())
    }
}

// ---------------------------------------------------------------------------
// Índice
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexData {
    project_id: Guid,
    state: IndexState,
    sheets: BTreeMap<Guid, SheetIndex>,
}

/// Índice derivado do projeto mantido em memória.
#[derive(Debug, Clone)]
pub struct MemoryIndexStore {
    data: IndexData,
    generation: u64,
}

impl MemoryIndexStore {
    /// Um índice vazio para `project_id`.
    pub fn new(project_id: Guid) -> Self {
        Self {
            data: IndexData {
                project_id,
                state: IndexState::Empty,
                sheets: BTreeMap::new(),
            },
            generation: 0,
        }
    }

    /// Alterações confirmadas desde a criação ou o carregamento.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn to_snapshot(&self) -> Vec<u8> {
        encode(DbKind::Index, &self.data)
    }

    pub fn from_snapshot(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            data: decode(DbKind::Index, bytes)?,
            generation: 0,
        })
    }

    fn all_objects(&self) -> impl Iterator<Item = &IndexedObject> {
        self.data
            .sheets
            .values()
            .flat_map(|sheet| sheet.objects.iter())
    }

    fn collect_sorted(&self, keep: impl Fn(&IndexedObject) -> bool) -> Vec<IndexedObject> {
        let mut objects: Vec<IndexedObject> =
            self.all_objects().filter(|o| keep(o)).cloned().collect();
        objects.sort_by(|a, b| a.guid.cmp(&b.guid));
        objects
    }
}

impl Store for MemoryIndexStore {
    fn kind(&self) -> DbKind {
        DbKind::Index
    }

    fn durability(&self) -> Durability {
        Durability::Session
    }
}

impl IndexStore for MemoryIndexStore {
    fn index_status(&self) -> Result<IndexStatus> {
        Ok(IndexStatus {
            project_id: self.data.project_id.clone(),
            state: self.data.state.clone(),
            sheet_count: self.data.sheets.len(),
        })
    }

    fn mark_stale(&mut self, reason: &str) -> Result<()> {
        self.data.state = IndexState::Stale {
            reason: reason.to_owned(),
        };
        self.generation += 1;
        Ok(())
    }

    fn replace_all(&mut self, sheets: &[SheetIndex]) -> Result<()> {
        validate_full_build(sheets)?;
        self.data.sheets = sheets
            .iter()
            .map(|sheet| (sheet.source.sheet.clone(), sheet.clone()))
            .collect();
        self.data.state = IndexState::Fresh;
        self.generation += 1;
        Ok(())
    }

    fn replace_sheet(&mut self, sheet: &SheetIndex) -> Result<()> {
        validate_sheet_index(sheet)?;
        let id = &sheet.source.sheet;
        for object in &sheet.objects {
            if let Some(other) = self
                .data
                .sheets
                .values()
                .filter(|other| &other.source.sheet != id)
                .find(|other| other.objects.iter().any(|o| o.guid == object.guid))
            {
                return Err(StoreError::Conflict(format!(
                    "object {} is already indexed on sheet {}",
                    object.guid, other.source.sheet
                )));
            }
        }
        let mut sorted = sheet.clone();
        sorted.objects.sort_by(|a, b| a.guid.cmp(&b.guid));
        self.data.sheets.insert(id.clone(), sorted);
        self.generation += 1;
        Ok(())
    }

    fn remove_sheet(&mut self, sheet: &Guid) -> Result<()> {
        if self.data.sheets.remove(sheet).is_some() {
            self.generation += 1;
        }
        Ok(())
    }

    fn clear(&mut self) -> Result<()> {
        self.data.sheets.clear();
        self.data.state = IndexState::Empty;
        self.generation += 1;
        Ok(())
    }

    fn sheet_source(&self, sheet: &Guid) -> Result<Option<SheetSource>> {
        Ok(self
            .data
            .sheets
            .get(sheet)
            .map(|sheet| sheet.source.clone()))
    }

    fn sheets(&self) -> Result<Vec<SheetSource>> {
        Ok(self
            .data
            .sheets
            .values()
            .map(|sheet| sheet.source.clone())
            .collect())
    }

    fn object(&self, guid: &Guid) -> Result<Option<IndexedObject>> {
        Ok(self
            .all_objects()
            .find(|object| &object.guid == guid)
            .cloned())
    }

    fn objects_on_sheet(&self, sheet: &Guid) -> Result<Vec<IndexedObject>> {
        Ok(self.collect_sorted(|object| &object.sheet == sheet))
    }

    fn objects_of_function(&self, function: &Guid) -> Result<Vec<IndexedObject>> {
        Ok(self.collect_sorted(|object| object.function.as_ref() == Some(function)))
    }

    fn objects_with_tag(&self, tag: &str) -> Result<Vec<IndexedObject>> {
        Ok(self.collect_sorted(|object| object.tag == tag))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_rejects_other_kind_and_newer_version() {
        let project = Guid::from_u128(1);
        let logical = MemoryLogicalStore::new(project.clone());
        let bytes = logical.to_snapshot();
        assert!(matches!(
            MemoryCatalogStore::from_snapshot(&bytes),
            Err(StoreError::WrongKind {
                expected: DbKind::Catalog,
                found: Some(DbKind::Logical)
            })
        ));

        let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        value["schema_version"] = serde_json::json!(LOGICAL_NEXT);
        let newer = serde_json::to_vec(&value).unwrap();
        assert!(matches!(
            MemoryLogicalStore::from_snapshot(&newer),
            Err(StoreError::NewerSchema { .. })
        ));
        assert!(matches!(
            MemoryLogicalStore::from_snapshot(b"not json"),
            Err(StoreError::Corrupt(_))
        ));
    }

    const LOGICAL_NEXT: u32 = crate::schema::LOGICAL_SCHEMA_VERSION + 1;
}
