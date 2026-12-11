use super::{MechanicalDocument, MechanicalError};
use document::objects::{ObjectType, XRecord, XRecordEntry, XRecordValue};
use document::{Document, Handle};

pub const DICTIONARY: &str = "OCS_MECHANICAL";
const STATE: &str = "STATE";
const MAX_PAYLOAD: usize = 4 * 1024 * 1024;

/// Esquemas desconhecidos são mantidos literalmente. Nenhuma operação pode interpretá-los ou reescrevê-los.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadedDocument {
    Absent,
    Known(MechanicalDocument),
    Unknown {
        schema_version: u64,
        payload: String,
    },
}

fn unique_entry(
    doc: &Document,
    owner: Handle,
    key: &str,
) -> Result<Option<Handle>, MechanicalError> {
    let Some(ObjectType::Dictionary(dict)) = doc.objects.get(&owner) else {
        return Err(MechanicalError::message(
            "Mechanical dictionary is missing or has the wrong type",
        ));
    };
    let mut entries = dict
        .entries
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(key));
    let first = entries.next().map(|(_, handle)| *handle);
    if entries.next().is_some() {
        return Err(MechanicalError::message(
            "Duplicate mechanical dictionary key",
        ));
    }
    Ok(first)
}

pub(crate) fn record_handle(doc: &Document) -> Result<Option<Handle>, MechanicalError> {
    if doc.named_objects_dictionary().is_none() {
        // Uma raiz completamente ausente só é válida num desenho novo.
        if doc.header.named_objects_dict_handle.is_null() {
            return Ok(None);
        }
        return Err(MechanicalError::message(
            "Named objects dictionary is corrupt",
        ));
    }
    let Some(dict) = unique_entry(doc, doc.header.named_objects_dict_handle, DICTIONARY)? else {
        return Ok(None);
    };
    let state = unique_entry(doc, dict, STATE)?;
    if state.is_none() {
        return Err(MechanicalError::message(
            "OCS_MECHANICAL has no STATE record",
        ));
    }
    Ok(state)
}

// Só a estrutura de campos/elementos é comparada. Valores numéricos
// propositalmente não são comparados: grafias JSON válidas de f64 como 2 e 2.0
// são equivalentes para o serde, e a leitura não deve rejeitar nem normalizar
// seus bytes originais.
fn uninterpreted_field(input: &serde_json::Value, model: &serde_json::Value, path: &str) -> Option<String> {
    match (input, model) {
        (serde_json::Value::Object(input), serde_json::Value::Object(model)) => {
            for (key,value) in input {
                let child=format!("{path}/{}",key.replace('~',"~0").replace('/',"~1"));
                let Some(known)=model.get(key) else {return Some(child);};
                if let Some(extra)=uninterpreted_field(value,known,&child) {return Some(extra);}
            }
            None
        }
        (serde_json::Value::Array(input), serde_json::Value::Array(model)) => {
            for (index,value) in input.iter().enumerate() {
                let child=format!("{path}/{index}");
                let Some(known)=model.get(index) else {return Some(child);};
                if let Some(extra)=uninterpreted_field(value,known,&child) {return Some(extra);}
            }
            None
        }
        (serde_json::Value::Object(_)|serde_json::Value::Array(_),_) => Some(path.into()),
        _ => None,
    }
}

pub fn load_document(doc: &Document) -> Result<LoadedDocument, MechanicalError> {
    let Some(handle) = record_handle(doc)? else {
        return Ok(LoadedDocument::Absent);
    };
    let Some(ObjectType::XRecord(record)) = doc.objects.get(&handle) else {
        return Err(MechanicalError::message(
            "Mechanical STATE is not an XRecord",
        ));
    };
    if !record.entries_complete {
        return Err(MechanicalError::message("Incomplete mechanical XRecord"));
    }
    let mut payload = String::new();
    for entry in &record.entries {
        match (&entry.value, entry.code) {
            (XRecordValue::String(chunk), 1) => payload.push_str(chunk),
            _ => return Err(MechanicalError::message("Invalid mechanical STATE entry")),
        }
        if payload.len() > MAX_PAYLOAD {
            return Err(MechanicalError::message("Mechanical STATE exceeds 4 MiB"));
        }
    }
    let value: serde_json::Value =
        serde_json::from_str(&payload).map_err(MechanicalError::from_error)?;
    let version = value
        .get("schema_version")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| MechanicalError::message("Missing or invalid mechanical schema_version"))?;
    if version != u64::from(ocs_mechanical::SCHEMA_VERSION) {
        return Ok(LoadedDocument::Unknown {
            schema_version: version,
            payload,
        });
    }
    let model: MechanicalDocument = serde_json::from_str(&payload).map_err(MechanicalError::from_error)?;
    let interpreted=serde_json::to_value(&model).map_err(MechanicalError::from_error)?;
    if let Some(path)=uninterpreted_field(&value,&interpreted,"") {
        return Err(MechanicalError::message(format!("Uninterpreted mechanical STATE field at {path}; original payload preserved, semantic editing disabled")));
    }
    Ok(LoadedDocument::Known(model))
}

pub(crate) fn known(doc: &Document) -> Result<MechanicalDocument, MechanicalError> {
    match load_document(doc)? {
        LoadedDocument::Absent => Ok(MechanicalDocument::default()),
        LoadedDocument::Known(model) => Ok(model),
        LoadedDocument::Unknown { schema_version, .. } => Err(MechanicalError::message(format!(
            "Mechanical schema {schema_version} is unknown; payload preserved, semantic editing disabled"))),
    }
}

pub(crate) fn validate(model: &MechanicalDocument) -> Result<(), MechanicalError> {
    if model.schema_version != ocs_mechanical::SCHEMA_VERSION {
        return Err(MechanicalError::message(
            "Cannot write an unsupported mechanical schema",
        ));
    }
    for issue in model.audit() {
        use ocs_mechanical::DiagnosticCode::*;
        if matches!(
            issue.code,
            ConflictingEntityBinding
                | DuplicateId
                | OrphanReference
                | OccurrenceCycle
                | InvalidUnits
                | InvalidItemNumber
                | UnsupportedSchema
        ) {
            return Err(MechanicalError::message(format!(
                "{}: {}",
                issue.code.as_str(),
                issue.message
            )));
        }
    }
    Ok(())
}

/// Valida o payload antigo e o novo antes de alterar qualquer objeto persistente.
pub fn store_document(
    doc: &mut Document,
    model: &MechanicalDocument,
) -> Result<(), MechanicalError> {
    validate(&known(doc)?)?;
    validate(model)?;
    let payload = serde_json::to_string(model).map_err(MechanicalError::from_error)?;
    if payload.len() > MAX_PAYLOAD {
        return Err(MechanicalError::message("Mechanical STATE exceeds 4 MiB"));
    }
    let mut entries = Vec::new();
    let mut chunk = String::new();
    for ch in payload.chars() {
        if chunk.len() + ch.len_utf8() > 200 {
            entries.push(XRecordEntry::string(1, std::mem::take(&mut chunk)));
        }
        chunk.push(ch);
    }
    if !chunk.is_empty() {
        entries.push(XRecordEntry::string(1, chunk));
    }
    if let Some(handle) = record_handle(doc)? {
        if let Some(ObjectType::XRecord(record)) = doc.objects.get_mut(&handle) {
            record.entries = entries;
        }
    } else {
        let dict = doc.ensure_subdictionary(DICTIONARY);
        let handle = doc.allocate_handle();
        let mut record = XRecord::named(STATE);
        record.handle = handle;
        record.owner = dict;
        record.entries = entries;
        doc.objects.insert(handle, ObjectType::XRecord(record));
        if let Some(ObjectType::Dictionary(dictionary)) = doc.objects.get_mut(&dict) {
            dictionary.hard_owner = true;
            dictionary.insert(STATE, handle);
        }
    }
    Ok(())
}
