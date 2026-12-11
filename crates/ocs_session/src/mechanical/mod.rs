//! Adaptador do documento mecânico. O dicionário nomeado do documento é a autoridade.
//! Chame as mutações dentro do escopo de histórico de instantâneo completo do hospedeiro
//! (entidades E estrutura). Cada operação prepara as mudanças e depois reaplica as imagens
//! das entidades pelas APIs de Document, para que o registrador de primeiro toque do hospedeiro as veja.

mod balloon;
mod copy;
mod storage;
use crate::Session;
pub use balloon::{balloon_text_bounds, BALLOON_TEXT_MARGIN_FACTOR};
pub use copy::{copy_occurrence, copy_occurrence_between, OccurrenceCopy};
use document::entities::{
    CellStyle, CellStylePropertyFlags, Circle, Leader, Table, TableRow, Text,
};
use document::objects::{ObjectType, XRecordEntry, XRecordValue};
use document::types::Vector3;
use document::{Document, EntityType, Handle};
pub use ocs_mechanical::PartProperties as PartInput;
pub use ocs_mechanical::{
    Balloon, BalloonId, BomDefinition, BomId, BomItemNumber, BomKey, DefinitionId, LayerRole,
    LengthUnit, MechanicalDocument, MechanicalProfile, OccurrenceId, PartDefinition,
    PartOccurrence, PartProperties, PartView, PartsList, PartsListId, ViewId,
};
pub use ocs_mechanical::{BomRow as DomainBomRow, Diagnostic as DomainDiagnostic};
use std::collections::{BTreeMap, BTreeSet};
pub use storage::{load_document, store_document, LoadedDocument};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MechanicalError(String);
impl MechanicalError {
    pub fn message(message: impl Into<String>) -> Self {
        Self(message.into())
    }
    pub fn from_error(error: impl std::fmt::Display) -> Self {
        Self(error.to_string())
    }
}
impl std::fmt::Display for MechanicalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for MechanicalError {}
impl From<ocs_mechanical::MechanicalError> for MechanicalError {
    fn from(error: ocs_mechanical::MechanicalError) -> Self {
        Self::from_error(error)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BomRow {
    pub item_number: u32,
    pub code: String,
    pub description: String,
    pub material: String,
    pub revision: String,
    pub variant: String,
    pub quantity: u64,
    pub occurrence_ids: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub message: String,
    pub handles: Vec<Handle>,
}

/// Reaplica pelo documento ao vivo: substituir o documento inteiro contornaria
/// o registrador do hospedeiro e perderia as entidades recém-adicionadas no desfazer.
pub(crate) fn commit_document(session: &mut Session, mut staged: Document) {
    let removed: Vec<_> = session
        .document
        .entities()
        .map(|e| e.common().handle)
        .filter(|h| staged.get_entity(*h).is_none())
        .collect();
    for handle in removed {
        session.record_undo_before(handle, session.document.get_entity_arc(handle));
        session.document.remove_entity_arc(handle);
    }
    for entity in staged.entities() {
        let handle = entity.common().handle;
        if session.document.get_entity(handle) == Some(entity) {
            continue;
        }
        let before = session.document.get_entity_arc(handle);
        session.record_undo_before(handle, before.clone());
        let image = staged.get_entity_arc(handle).expect("staged entity exists");
        if before.is_some() {
            session.document.replace_entity_arc(handle, image);
        } else {
            session.document.restore_entity_arc(image);
        }
    }
    let structure = staged.snapshot_structure();
    let structure_changed = session.document.snapshot_structure() != structure;
    session.document.swap_structure(structure);
    if structure_changed {
        session.poison_undo_recording();
    }
    session.layer_table_dirty = true;
}

fn transaction<T>(
    session: &mut Session,
    f: impl FnOnce(&mut Document, &mut MechanicalDocument, &str) -> Result<T, MechanicalError>,
) -> Result<T, MechanicalError> {
    let mut model = storage::known(&session.document)?;
    storage::validate(&model)?;
    let mut staged = session.document.clone();
    let result = f(&mut staged, &mut model, &session.current_layout)?;
    store_document(&mut staged, &model)?;
    commit_document(session, staged);
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RepresentationPolicy { Legacy, Authoring, ExplicitUpdate }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepresentationReport {
    pub domain_changed: bool,
    pub rebuilt: Vec<Handle>,
    pub proof_renewed: Vec<Handle>,
    pub not_applicable: Vec<(Handle, String)>,
}

fn transaction_with_policy<T>(
    session:&mut Session, policy:RepresentationPolicy,
    f:impl FnOnce(&mut Document,&mut MechanicalDocument,&str)->Result<T,MechanicalError>,
)->Result<T,MechanicalError> {
    if policy==RepresentationPolicy::Legacy {return transaction(session,f);}
    captured_transaction(session,policy,f).map(|(value,_)|value)
}

/// Toda geração/renovação é concluída neste único candidato antes da
/// publicação. O hospedeiro já precisa ter uma captura de histórico de entidades+estrutura.
fn captured_transaction<T>(
    session:&mut Session,policy:RepresentationPolicy,
    f:impl FnOnce(&mut Document,&mut MechanicalDocument,&str)->Result<T,MechanicalError>,
)->Result<(T,RepresentationReport),MechanicalError> {
    let before_model=storage::known(&session.document)?;
    storage::validate(&before_model)?;
    let mut model=before_model.clone();
    let tables_before:BTreeMap<Handle,Table>=before_model.parts_lists.iter().filter_map(|list|{
        let h=Handle::new(list.entity_id);
        match session.document.get_entity(h){Some(EntityType::Table(t))=>Some((h,(**t).clone())),_=>None}
    }).collect();
    let mut staged=session.document.clone();
    let work=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{
        let value=f(&mut staged,&mut model,&session.current_layout)?;
        let report=finish_captured_representations(&mut staged,&model,&tables_before,policy)?;
        // Um reparo só de representação não pode normalizar bytes de STATE ou dos fragmentos de texto (chunks).
        let domain_changed=model!=before_model;
        if domain_changed {store_document(&mut staged,&model)?;}
        Ok::<_,MechanicalError>((value,RepresentationReport{domain_changed,..report}))
    }));
    let (value,report)=work.map_err(|_|MechanicalError::message("Mechanical candidate generation unwound; live drawing and history preserved"))??;
    // No-op/NotApplicable nunca toca o registrador ao vivo nem os sinalizadores de estado modificado (dirty) da Session.
    if staged!=session.document {commit_document(session,staged);}
    Ok((value,report))
}

fn finish_captured_representations(
    doc:&mut Document,model:&MechanicalDocument,before:&BTreeMap<Handle,Table>,policy:RepresentationPolicy,
)->Result<RepresentationReport,MechanicalError> {
    use ocs_model::entities::table::picture::{refresh_table_picture_in_candidate as refresh,CapturedTableChange as Change,CapturedTableIntent as Intent};
    let mut report=RepresentationReport::default();
    for list in &model.parts_lists {
        let h=Handle::new(list.entity_id);
        let Some(EntityType::Table(table))=doc.get_entity(h) else {continue;};
        let authored=before.get(&h).is_none_or(|old|old!=&**table);
        if !authored && policy!=RepresentationPolicy::ExplicitUpdate {continue;}
        let preserve_cells=table.block_record_handle.is_none();
        let intent=if authored {Intent::GenerateAuthored} else {Intent::RepairKnownBackground};
        match refresh(doc,h,preserve_cells,intent).map_err(MechanicalError::from_error)? {
            Change::Unchanged=>{},
            Change::Rebuilt=>report.rebuilt.push(h),
            Change::ProofRenewed=>report.proof_renewed.push(h),
            Change::NotApplicable(reason)=>{
                if authored {return Err(MechanicalError::message(format!("TABLE {h}: required authored representation is unavailable: {reason}")));}
                report.not_applicable.push((h,reason));
            }
        }
    }
    Ok(report)
}

/// Rota pública explícita de APPLY. Absent continua Absent; a API de atualização original
/// continua inalterada. Só uma diferença real do candidato pode chegar ao commit.
pub fn update_captured(session:&mut Session)->Result<RepresentationReport,MechanicalError> {
    if matches!(load_document(&session.document)?,LoadedDocument::Absent) {
        return Ok(RepresentationReport::default());
    }
    captured_transaction(session,RepresentationPolicy::ExplicitUpdate,|doc,model,_|sync_derived(doc,model)).map(|(_,report)|report)
}

fn parse_occurrence(id: &str) -> Result<OccurrenceId, MechanicalError> {
    id.parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .map(OccurrenceId)
        .ok_or_else(|| MechanicalError::message("Invalid occurrence ID"))
}
fn vec3(point: [f64; 3]) -> Result<Vector3, MechanicalError> {
    if !point.iter().all(|n| n.is_finite()) {
        return Err(MechanicalError::message("Point must be finite"));
    }
    Ok(Vector3::new(point[0], point[1], point[2]))
}
fn require_metric_graphics(
    doc: &Document,
    model: &MechanicalDocument,
) -> Result<(), MechanicalError> {
    if model.profile.as_ref() != Some(&MechanicalProfile::metric()) {
        return Err(MechanicalError::message("Apply the supported metric profile with OCMSETUP before inserting a parts list or balloon; existing profile revisions require explicit migration"));
    }
    if doc.header.insertion_units != 4 || doc.header.measurement != 1 {
        return Err(MechanicalError::message("Drawing units differ from the persisted metric profile; restore millimeter units explicitly before creating mechanical annotations"));
    }
    if !doc.text_styles.contains("OCM_METRIC_1")
        || !doc.dim_styles.contains("OCM_METRIC_1")
        || !doc.layers.contains("OCM_PARTSLIST")
        || !doc.layers.contains("OCM_BALLOON")
    {
        return Err(MechanicalError::message(
            "Mechanical profile resources are missing; run OCMSETUP before inserting annotations",
        ));
    }
    Ok(())
}
fn properties(
    model: &MechanicalDocument,
    occurrence: OccurrenceId,
) -> Result<&PartProperties, MechanicalError> {
    let found = model
        .occurrences
        .iter()
        .find(|o| o.id == occurrence)
        .and_then(|o| model.definitions.iter().find(|d| d.id == o.definition_id));
    found
        .map(|d| &d.properties)
        .ok_or_else(|| MechanicalError::message("Occurrence or definition is missing"))
}
fn checked_handles(
    doc: &Document,
    model: &MechanicalDocument,
    handles: &[Handle],
) -> Result<Vec<u64>, MechanicalError> {
    if handles.is_empty() {
        return Err(MechanicalError::message("Select existing geometry"));
    }
    let mut ids = BTreeSet::new();
    for handle in handles {
        if doc.get_entity(*handle).is_none() {
            return Err(MechanicalError::message(format!("Missing entity {handle}")));
        }
        if model
            .occurrences
            .iter()
            .any(|o| o.entity_ids.contains(&handle.value()))
            || model
                .views
                .iter()
                .any(|v| v.entity_ids.contains(&handle.value()))
            || doc.xrecord(*handle, storage::DICTIONARY).is_some()
        {
            return Err(MechanicalError::message("Geometry already carries mechanical semantics; use its existing occurrence or an explicit semantic copy"));
        }
        ids.insert(handle.value());
    }
    Ok(ids.into_iter().collect())
}

/// Um pequeno marcador de entidade viaja com os grafos de extensão comuns de COPY/área
/// de transferência. Seu ID permanece estável de propósito: cópias não registradas são
/// auditadas em vez de contadas em silêncio como ocorrências físicas.
pub(crate) fn stamp(
    doc: &mut Document,
    handle: Handle,
    role: &str,
    id: u64,
) -> Result<(), MechanicalError> {
    let id =
        i64::try_from(id).map_err(|_| MechanicalError::message("Mechanical marker ID overflow"))?;
    if doc.get_entity(handle).is_none() {
        return Err(MechanicalError::message("Cannot mark missing entity"));
    }
    let record = doc.ensure_xrecord(handle, storage::DICTIONARY);
    let Some(ObjectType::XRecord(record)) = doc.objects.get_mut(&record) else {
        return Err(MechanicalError::message("Invalid mechanical marker"));
    };
    let components: Vec<_> = if role == "balloon" {
        record
            .entries
            .iter()
            .filter(|e| matches!(e.code, 340 | 341))
            .cloned()
            .collect()
    } else {
        vec![]
    };
    record.entries = vec![
        XRecordEntry::string(1, role),
        XRecordEntry::new(160, XRecordValue::Int64(id)),
        XRecordEntry::string(2, handle.value().to_string()),
    ];
    record.entries.extend(components);
    Ok(())
}

fn marker_matches(doc: &Document, handle: Handle, role: &str, id: u64) -> bool {
    doc.xrecord(handle, storage::DICTIONARY).is_some_and(|record| {
        record.entries_complete
            && record.entries.first().and_then(|e| e.value.as_string()) == Some(role)
            && record.entries.get(1).is_some_and(|e| matches!(e.value, XRecordValue::Int64(n) if u64::try_from(n).ok() == Some(id)))
            && record.entries.get(2).and_then(|e| e.value.as_string()) == Some(handle.value().to_string().as_str())
    })
}

pub fn apply_metric_profile(session: &mut Session) -> Result<bool, MechanicalError> {
    apply_metric_profile_impl(RepresentationPolicy::Legacy, session)
}
pub fn apply_metric_profile_captured(session: &mut Session) -> Result<bool, MechanicalError> {
    apply_metric_profile_impl(RepresentationPolicy::Authoring, session)
}
fn apply_metric_profile_impl(policy: RepresentationPolicy,session: &mut Session) -> Result<bool, MechanicalError> {
    let before = session.document.snapshot_structure();
    transaction_with_policy(session, policy, |doc, model, _| {
        let profile = MechanicalProfile::metric();
        if let Some(existing) = &model.profile {
            if existing != &profile {
                return Err(MechanicalError::message("Existing mechanical profile/revision is preserved; explicit migration required"));
            }
            if doc.header.insertion_units != 4 || doc.header.measurement != 1 {
                return Err(MechanicalError::message(
                    "Drawing units diverge from persisted metric profile",
                ));
            }
        } else {
            if !matches!(doc.header.insertion_units, 0 | 4) {
                return Err(MechanicalError::message(
                    "Drawing has other units; convert explicitly before applying metric profile",
                ));
            }
            model.apply_metric_profile();
            doc.header.insertion_units = 4;
            doc.header.measurement = 1;
        }
        for spec in &profile.layers {
            if doc.layers.contains(&spec.name) {
                continue;
            }
            let mut layer = document::tables::Layer::new(&spec.name);
            layer.handle = doc.allocate_handle();
            layer.color = document::Color::from_index(i16::from(spec.color_index));
            layer.line_weight =
                document::LineWeight::from_value((spec.lineweight_mm * 100.0).round() as i16);
            doc.layers.add(layer).map_err(MechanicalError::from_error)?;
        }
        if !doc.text_styles.contains("OCM_METRIC_1") {
            let mut style = document::tables::TextStyle::new("OCM_METRIC_1");
            style.handle = doc.allocate_handle();
            style.last_height = profile.text_height;
            doc.text_styles
                .add(style)
                .map_err(MechanicalError::from_error)?;
        }
        if !doc.dim_styles.contains("OCM_METRIC_1") {
            let mut style = document::tables::DimStyle::new("OCM_METRIC_1");
            style.handle = doc.allocate_handle();
            style.dimtxt = profile.text_height;
            style.dimasz = profile.arrow_size;
            doc.dim_styles
                .add(style)
                .map_err(MechanicalError::from_error)?;
        }
        Ok(())
    })?;
    Ok(before != session.document.snapshot_structure())
}

pub fn reference_part(
    session: &mut Session,
    handles: &[Handle],
    input: PartInput,
) -> Result<String, MechanicalError> {
    reference_part_impl(RepresentationPolicy::Legacy, session, handles, input)
}
pub fn reference_part_captured(
    session: &mut Session,
    handles: &[Handle],
    input: PartInput,
) -> Result<String, MechanicalError> {
    reference_part_impl(RepresentationPolicy::Authoring, session, handles, input)
}
fn reference_part_impl(policy: RepresentationPolicy,
    session: &mut Session,
    handles: &[Handle],
    input: PartInput,
) -> Result<String, MechanicalError> {
    transaction_with_policy(session, policy, |doc, model, _| {
        let ids = checked_handles(doc, model, handles)?;
        let (_, occurrence) = model.create_part(input, ids)?;
        for handle in handles {
            stamp(doc, *handle, "occurrence", occurrence.0)?;
        }
        Ok(occurrence.0.to_string())
    })
}
pub fn occurrence_for_handle(session: &Session, handle: Handle) -> Result<String, MechanicalError> {
    let model = storage::known(&session.document)?;
    storage::validate(&model)?;
    let mut found: BTreeSet<_> = model
        .occurrences
        .iter()
        .filter(|o| o.entity_ids.contains(&handle.value()))
        .map(|o| o.id)
        .collect();
    found.extend(
        model
            .views
            .iter()
            .filter(|v| v.entity_ids.contains(&handle.value()))
            .map(|v| v.occurrence_id),
    );
    if found.len() != 1 {
        return Err(MechanicalError::message(
            "Handle has no unique mechanical occurrence",
        ));
    }
    Ok(found.iter().next().expect("one occurrence").0.to_string())
}
pub fn part_inputs_by_handle(
    session: &Session,
) -> Result<Vec<(Handle, PartInput)>, MechanicalError> {
    let model = storage::known(&session.document)?;
    storage::validate(&model)?;
    let mut result = BTreeMap::new();
    for occurrence in &model.occurrences {
        let input = properties(&model, occurrence.id)?.clone();
        let ids = occurrence.entity_ids.iter().chain(
            model
                .views
                .iter()
                .filter(|v| v.occurrence_id == occurrence.id)
                .flat_map(|v| v.entity_ids.iter()),
        );
        for id in ids {
            result.insert(Handle::new(*id), input.clone());
        }
    }
    Ok(result.into_iter().collect())
}
pub fn part_input_for_handle(
    session: &Session,
    handle: Handle,
) -> Result<PartInput, MechanicalError> {
    let occurrence = parse_occurrence(&occurrence_for_handle(session, handle)?)?;
    Ok(properties(&storage::known(&session.document)?, occurrence)?.clone())
}
pub fn edit_part(
    session: &mut Session,
    occurrence_id: &str,
    input: PartInput,
) -> Result<(), MechanicalError> {
    edit_part_impl(RepresentationPolicy::Legacy, session, occurrence_id, input)
}
pub fn edit_part_captured(
    session: &mut Session,
    occurrence_id: &str,
    input: PartInput,
) -> Result<(), MechanicalError> {
    edit_part_impl(RepresentationPolicy::Authoring, session, occurrence_id, input)
}
fn edit_part_impl(policy: RepresentationPolicy,
    session: &mut Session,
    occurrence_id: &str,
    input: PartInput,
) -> Result<(), MechanicalError> {
    let id = parse_occurrence(occurrence_id)?;
    transaction_with_policy(session, policy, |doc, model, _| {
        let definition = model
            .occurrences
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.definition_id)
            .ok_or_else(|| MechanicalError::message("Occurrence is missing"))?;
        model.edit_part(definition, input)?;
        sync_derived(doc, model)
    })
}
pub fn add_view(
    session: &mut Session,
    occurrence_id: &str,
    handles: &[Handle],
) -> Result<String, MechanicalError> {
    add_view_impl(RepresentationPolicy::Legacy, session, occurrence_id, handles)
}
pub fn add_view_captured(
    session: &mut Session,
    occurrence_id: &str,
    handles: &[Handle],
) -> Result<String, MechanicalError> {
    add_view_impl(RepresentationPolicy::Authoring, session, occurrence_id, handles)
}
fn add_view_impl(policy: RepresentationPolicy,
    session: &mut Session,
    occurrence_id: &str,
    handles: &[Handle],
) -> Result<String, MechanicalError> {
    let id = parse_occurrence(occurrence_id)?;
    transaction_with_policy(session, policy, |doc, model, _| {
        let entities = checked_handles(doc, model, handles)?;
        let view = model.add_view(id, entities)?;
        for handle in handles {
            stamp(doc, *handle, "view", view.0)?;
        }
        Ok(view.0.to_string())
    })
}
pub fn bom(session: &Session) -> Result<Vec<BomRow>, MechanicalError> {
    let model = storage::known(&session.document)?;
    storage::validate(&model)?;
    Ok(model
        .try_bom()?
        .into_iter()
        .map(|row| BomRow {
            item_number: row.item_number,
            code: row.properties.code,
            description: row.properties.description,
            material: row.properties.material,
            revision: row.properties.revision,
            variant: row.properties.variant,
            quantity: row.quantity,
            occurrence_ids: row
                .occurrence_ids
                .iter()
                .map(|id| id.0.to_string())
                .collect(),
        })
        .collect())
}

fn row_values(row: &DomainBomRow) -> [String; 7] {
    [
        row.item_number.to_string(),
        row.properties.code.clone(),
        row.properties.description.clone(),
        row.properties.material.clone(),
        row.properties.revision.clone(),
        row.properties.variant.clone(),
        row.quantity.to_string(),
    ]
}
const HEADERS: [&str; 7] = [
    "Item",
    "Code",
    "Description",
    "Material",
    "Revision",
    "Variant",
    "Quantity",
];
/// Devolve os índices das linhas de dados recém-alocadas, cuja altura inicial pode
/// ser ajustada ao conteúdo. Linhas herdadas de uma ocorrência mantêm a sua.
struct TableProjection {
    fresh: Vec<usize>,
    // Linha de destino -> linha de origem do contribuinte físico, incluindo a identidade do cabeçalho.
    origins: Vec<Option<usize>>,
}
fn write_table(table: &mut Table, rows: &[DomainBomRow], previous: &[DomainBomRow]) -> TableProjection {
    // A apresentação segue a identidade física, mesmo quando uma chave de agrupamento muda.
    // Uma divisão mantém a linha antiga no grupo que contém o menor ID de ocorrência
    // sobrevivente. Uma fusão usa a linha do menor contribuinte. Cada linha antiga
    // é atribuída no máximo uma vez; grupos realmente novos recebem uma linha nova.
    let old = table.rows.clone();
    let mut fresh = Vec::new();
    let mut origins = vec![(!old.is_empty()).then_some(0)];
    let mut new_rows = vec![old.first().cloned().unwrap_or_else(|| TableRow::new(7))];
    let owners: Vec<_> = previous
        .iter()
        .map(|old_row| {
            rows.iter()
                .enumerate()
                .flat_map(|(index, row)| {
                    old_row
                        .occurrence_ids
                        .iter()
                        .filter(move |id| row.occurrence_ids.contains(id))
                        .map(move |id| (*id, index))
                })
                .min()
        })
        .collect();
    for index in 0..rows.len() {
        let source_index = owners
            .iter()
            .enumerate()
            .filter_map(|(old_index, owner)| {
                owner
                    .filter(|(_, target)| *target == index)
                    .map(|(id, _)| (id, old_index))
            })
            .min()
            .map(|(_, old_index)| old_index);
        let source = source_index.and_then(|i| old.get(i + 1));
        origins.push(source_index.map(|i| i + 1).filter(|i| old.get(*i).is_some()));
        new_rows.push(source.cloned().unwrap_or_else(|| {
            fresh.push(index + 1);
            let mut row = TableRow::new(7);
            row.height = 6.0;
            row
        }));
    }
    table.rows = new_rows;
    for (index, row) in rows.iter().enumerate() {
        for (column, value) in row_values(row).iter().enumerate() {
            if table.cell_text(index + 1, column) != Some(value.as_str()) {
                table.set_cell_text(index + 1, column, value);
            }
        }
    }
    // Imagens importadas e metadados de célula continuam com autoridade quando a projeção
    // da BOM não mudou. Regenerar uma tabela inalterada pode escolher um
    // resolvedor de estilo diferente e não pode ser efeito colateral do OCMUPDATE.
    if table.rows != old {
        table.common.raw_record = None;
        table.block_record_handle = None;
        table.block_name.clear();
    }
    TableProjection { fresh, origins }
}

fn fit_new_table_rows(table: &mut Table, doc: &Document, indices: &[usize]) -> bool {
    let needed = ocs_model::entities::table::minimum_row_heights(table, doc);
    let mut changed = false;
    for &index in indices {
        if let (Some(row), Some(&height)) = (table.rows.get_mut(index), needed.get(index)) {
            if height > row.height {
                row.height = height;
                changed = true;
            }
        }
    }
    changed
}
pub fn create_parts_list(
    session: &mut Session,
    position: [f64; 3],
) -> Result<Handle, MechanicalError> {
    create_parts_list_with_headers(session, position, HEADERS.map(str::to_owned))
}
/// O hospedeiro fornece os rótulos traduzidos uma vez; as atualizações seguintes mantêm os
/// cabeçalhos do desenho, inclusive edições intencionais do usuário.
pub fn create_parts_list_with_headers(
    session: &mut Session,
    position: [f64; 3],
    headers: [String; 7],
) -> Result<Handle, MechanicalError> {
    create_parts_list_with_headers_impl(RepresentationPolicy::Legacy, session, position, headers)
}
pub fn create_parts_list_with_headers_captured(
    session: &mut Session,
    position: [f64; 3],
    headers: [String; 7],
) -> Result<Handle, MechanicalError> {
    create_parts_list_with_headers_impl(RepresentationPolicy::Authoring, session, position, headers)
}
fn create_parts_list_with_headers_impl(policy: RepresentationPolicy,
    session: &mut Session,
    position: [f64; 3],
    headers: [String; 7],
) -> Result<Handle, MechanicalError> {
    let point = vec3(position)?;
    transaction_with_policy(session, policy, |doc, model, layout| {
        require_metric_graphics(doc, model)?;
        let rows = model.try_bom()?;
        let mut table = Table::new(point, rows.len() + 1, 7);
        for (column, header) in headers.iter().enumerate() {
            table.set_cell_text(0, column, header);
        }
        let mut style = CellStyle::new();
        style.property_flags =
            CellStylePropertyFlags::TEXT_HEIGHT | CellStylePropertyFlags::TEXT_STYLE;
        style.text_height = model.profile.as_ref().map_or(2.5, |p| p.text_height);
        style.text_style_name = "OCM_METRIC_1".into();
        style.text_style_handle = doc.text_styles.get("OCM_METRIC_1").map(|s| s.handle);
        table.base_style = Some(style);
        table.common.layer = "OCM_PARTSLIST".into();
        table.set_uniform_column_width(25.0);
        table.set_uniform_row_height(6.0);
        write_table(&mut table, &rows, &[]);
        let fresh: Vec<_> = (0..table.rows.len()).collect();
        fit_new_table_rows(&mut table, doc, &fresh);
        let handle = doc
            .add_entity_to_layout(EntityType::Table(Box::new(table)), layout)
            .map_err(MechanicalError::from_error)?;
        ocs_model::entities::table::picture::register_table_placement_target(doc, handle)
            .map_err(MechanicalError::from_error)?;
        let id = model.create_parts_list(handle.value())?;
        stamp(doc, handle, "parts_list", id.0)?;
        Ok(handle)
    })
}
pub fn create_balloon(
    session: &mut Session,
    occurrence_id: &str,
    anchor: [f64; 3],
    position: [f64; 3],
) -> Result<Handle, MechanicalError> {
    create_balloon_impl(RepresentationPolicy::Legacy, session, occurrence_id, anchor, position)
}
pub fn create_balloon_captured(
    session: &mut Session,
    occurrence_id: &str,
    anchor: [f64; 3],
    position: [f64; 3],
) -> Result<Handle, MechanicalError> {
    create_balloon_impl(RepresentationPolicy::Authoring, session, occurrence_id, anchor, position)
}
fn create_balloon_impl(policy: RepresentationPolicy,
    session: &mut Session,
    occurrence_id: &str,
    anchor: [f64; 3],
    position: [f64; 3],
) -> Result<Handle, MechanicalError> {
    let occurrence = parse_occurrence(occurrence_id)?;
    let anchor = vec3(anchor)?;
    let position = vec3(position)?;
    transaction_with_policy(session, policy, |doc, model, layout| {
        require_metric_graphics(doc, model)?;
        let rows = model.try_bom()?;
        let row = rows
            .iter()
            .find(|r| r.occurrence_ids.contains(&occurrence))
            .ok_or_else(|| MechanicalError::message("Occurrence has no BOM item"))?;
        let height = model.profile.as_ref().map_or(2.5, |p| p.text_height);
        let mut text = Text::new();
        text.value = row.item_number.to_string();
        text.insertion_point = position;
        text.height = height;
        text.style = "OCM_METRIC_1".into();
        text.common.layer = "OCM_BALLOON".into();
        let mut circle = Circle::from_center_radius(position, height * 1.5);
        circle.common.layer = "OCM_BALLOON".into();
        balloon::fit_label(doc, &mut text, &mut circle)?;
        let endpoint = balloon::border_point(anchor, &circle)?;
        let handle = doc
            .add_entity_to_layout(EntityType::Text(text), layout)
            .map_err(MechanicalError::from_error)?;
        let id = model.create_balloon_for_occurrence(occurrence, handle.value())?;
        stamp(doc, handle, "balloon", id.0)?;
        let circle = doc
            .add_entity_to_layout(EntityType::Circle(circle), layout)
            .map_err(MechanicalError::from_error)?;
        stamp(doc, circle, "balloon_component", id.0)?;
        let mut leader = Leader::two_point(anchor, endpoint);
        leader.common.layer = "OCM_BALLOON".into();
        leader.annotation_handle = handle;
        leader.dimension_style = "OCM_METRIC_1".into();
        leader.text_height = height;
        let leader = doc
            .add_entity_to_layout(EntityType::Leader(leader), layout)
            .map_err(MechanicalError::from_error)?;
        stamp(doc, leader, "balloon_component", id.0)?;
        let record = doc
            .xrecord_mut(handle, storage::DICTIONARY)
            .ok_or_else(|| MechanicalError::message("Balloon marker is missing"))?;
        record.entries.extend([
            XRecordEntry::new(340, XRecordValue::Handle(circle)),
            XRecordEntry::new(341, XRecordValue::Handle(leader)),
        ]);
        Ok(handle)
    })
}
pub(crate) fn sync_derived(
    doc: &mut Document,
    model: &mut MechanicalDocument,
) -> Result<(), MechanicalError> {
    model.refresh_bom()?;
    let rows = model.try_bom()?;
    for list in &model.parts_lists {
        let handle = Handle::new(list.entity_id);
        match doc.get_entity(handle) {
            Some(EntityType::Table(table)) if table.column_count() == 7 => {
                let before = (**table).clone();
                let mut next = table.clone();
                let projection = write_table(&mut next, &rows, &list.rows);
                if !projection.fresh.is_empty() && fit_new_table_rows(&mut next, doc, &projection.fresh) {
                    next.common.raw_record = None;
                    next.block_record_handle = None;
                    next.block_name.clear();
                }
                if next != *table {
                    // Todos os caminhos de falha ainda estão dentro da preparação da transação/cópia.
                    // O registrador ao vivo/histórico não vê nada até commit_document.
                    ocs_model::entities::table::picture::stage_table_placement(
                        doc, &before, &next, &projection.origins,
                    ).map_err(MechanicalError::from_error)?;
                    if let Some(EntityType::Table(target)) = doc.get_entity_mut(handle) {
                        *target = next;
                    }
                }
            }
            None => continue, // preserva a evidência órfã para auditoria; nunca inventa um identificador substituto
            _ => {
                return Err(MechanicalError::message(
                    "Mechanical parts list has incompatible CAD type/columns",
                ))
            }
        }
    }
    for balloon in &model.balloons {
        balloon::refresh(doc, balloon)?;
    }
    model.update_parts_lists()?;
    Ok(())
}
pub fn update(session: &mut Session) -> Result<(), MechanicalError> {
    transaction(session, |doc, model, _| sync_derived(doc, model))
}
pub fn renumber(session: &mut Session) -> Result<(), MechanicalError> {
    renumber_impl(RepresentationPolicy::Legacy, session)
}
pub fn renumber_captured(session: &mut Session) -> Result<(), MechanicalError> {
    renumber_impl(RepresentationPolicy::Authoring, session)
}
fn renumber_impl(policy: RepresentationPolicy,session: &mut Session) -> Result<(), MechanicalError> {
    transaction_with_policy(session, policy, |doc, model, _| {
        let previous = model.parts_lists.clone();
        model.renumber(1)?;
        for (list, old) in model.parts_lists.iter_mut().zip(previous) {
            list.rows = old.rows;
        }
        sync_derived(doc, model)
    })
}
pub fn set_item_number(
    session: &mut Session,
    occurrence_id: &str,
    number: Option<u32>,
) -> Result<(), MechanicalError> {
    set_item_number_impl(RepresentationPolicy::Legacy, session, occurrence_id, number)
}
pub fn set_item_number_captured(
    session: &mut Session,
    occurrence_id: &str,
    number: Option<u32>,
) -> Result<(), MechanicalError> {
    set_item_number_impl(RepresentationPolicy::Authoring, session, occurrence_id, number)
}
fn set_item_number_impl(policy: RepresentationPolicy,
    session: &mut Session,
    occurrence_id: &str,
    number: Option<u32>,
) -> Result<(), MechanicalError> {
    let occurrence = parse_occurrence(occurrence_id)?;
    transaction_with_policy(session, policy, |doc, model, _| {
        let row = model
            .try_bom()?
            .into_iter()
            .find(|row| row.occurrence_ids.contains(&occurrence))
            .ok_or_else(|| MechanicalError::message("Occurrence has no BOM row"))?;
        let previous = model.parts_lists.clone();
        model.set_item_number(row.key, number.unwrap_or(row.item_number), number.is_some())?;
        for (list, old) in model.parts_lists.iter_mut().zip(previous) {
            list.rows = old.rows;
        }
        sync_derived(doc, model)
    })
}

pub fn audit(session: &Session) -> Result<Vec<Diagnostic>, MechanicalError> {
    let model = match load_document(&session.document)? {
        LoadedDocument::Absent => MechanicalDocument::default(),
        LoadedDocument::Known(model) => model,
        LoadedDocument::Unknown { schema_version, .. } => {
            return Ok(vec![Diagnostic {
                code: "MEC_UNSUPPORTED_SCHEMA".into(),
                message: format!("Unknown schema {schema_version}; payload preserved"),
                handles: vec![],
            }])
        }
    };
    let doc = &session.document;
    let existing = doc.entities().map(|e| e.common().handle.value()).collect();
    let mut result: Vec<_> = model
        .audit_with_entities(&existing)
        .into_iter()
        .map(|issue| {
            let mut handles: Vec<_> = issue.entity_ids.into_iter().map(Handle::new).collect();
            if handles.is_empty() && issue.code == ocs_mechanical::DiagnosticCode::DuplicateId {
                if let Some(id) = issue.object_id {
                    handles.extend(
                        model
                            .occurrences
                            .iter()
                            .filter(|o| o.definition_id.0 == id)
                            .flat_map(|o| o.entity_ids.iter().copied())
                            .map(Handle::new),
                    );
                }
            }
            handles.sort();
            handles.dedup();
            Diagnostic {
                code: issue.code.as_str().into(),
                message: issue.message,
                handles,
            }
        })
        .collect();
    if model
        .profile
        .as_ref()
        .is_some_and(|p| p.length_unit == LengthUnit::Millimeter)
        && (doc.header.insertion_units != 4 || doc.header.measurement != 1)
    {
        result.push(Diagnostic {
            code: "MEC_INVALID_UNITS".into(),
            message: "Drawing units diverge from the persisted metric profile".into(),
            handles: vec![],
        });
    }
    let mut bindings = BTreeMap::<u64, (&str, u64)>::new();
    for occurrence in &model.occurrences {
        for handle in &occurrence.entity_ids {
            bindings
                .entry(*handle)
                .or_insert(("occurrence", occurrence.id.0));
        }
    }
    for view in &model.views {
        for handle in &view.entity_ids {
            bindings.entry(*handle).or_insert(("view", view.id.0));
        }
    }
    for list in &model.parts_lists {
        bindings
            .entry(list.entity_id)
            .or_insert(("parts_list", list.id.0));
    }
    for balloon in &model.balloons {
        bindings
            .entry(balloon.entity_id)
            .or_insert(("balloon", balloon.id.0));
    }
    for (handle, (role, id)) in bindings {
        let handle = Handle::new(handle);
        if doc.get_entity(handle).is_none() {
            continue;
        } // já diagnosticado pela auditoria do domínio
        let valid = marker_matches(doc, handle, role, id);
        if !valid {
            result.push(Diagnostic { code: "MEC_ORPHAN_REFERENCE".into(), message: "Mechanical entity marker is missing or differs from its authoritative record; explicit reassociation required".into(), handles: vec![handle] });
        }
    }
    let rows = model.try_bom().ok();
    for list in &model.parts_lists {
        let handle = Handle::new(list.entity_id);
        let valid = match (doc.get_entity(handle), rows.as_ref()) {
            (Some(EntityType::Table(table)), Some(rows)) => {
                table.row_count() == rows.len() + 1
                    && table.column_count() == 7
                    && rows.iter().enumerate().all(|(i, row)| {
                        row_values(row)
                            .iter()
                            .enumerate()
                            .all(|(c, value)| table.cell_text(i + 1, c) == Some(value.as_str()))
                    })
            }
            _ => false,
        };
        if !valid {
            result.push(Diagnostic {
                code: "MEC_STALE_PARTS_LIST".into(),
                message: "CAD parts list differs from authoritative BOM".into(),
                handles: vec![handle],
            });
        }
    }
    for balloon in &model.balloons {
        let handle = Handle::new(balloon.entity_id);
        if !matches!(doc.get_entity(handle), Some(EntityType::Text(t)) if t.value == balloon.item_number.to_string())
        {
            result.push(Diagnostic {
                code: "MEC_STALE_BALLOON".into(),
                message: "CAD balloon differs from its BOM item".into(),
                handles: vec![handle],
            });
        }
        let expected: Vec<_> = doc
            .xrecord(handle, storage::DICTIONARY)
            .map(|r| {
                r.entries
                    .iter()
                    .filter(|entry| matches!(entry.code, 340 | 341))
                    .collect()
            })
            .unwrap_or_default();
        let circle = expected
            .iter()
            .find(|entry| entry.code == 340)
            .and_then(|e| e.value.as_handle());
        let leader = expected
            .iter()
            .find(|entry| entry.code == 341)
            .and_then(|e| e.value.as_handle());
        let valid_circle = circle.is_some_and(|h| marker_matches(doc, h, "balloon_component", balloon.id.0)
            && matches!(doc.get_entity(h), Some(EntityType::Circle(c)) if c.radius.is_finite() && c.radius > 0.0));
        let valid_leader = leader.is_some_and(|h| marker_matches(doc, h, "balloon_component", balloon.id.0)
            && matches!(doc.get_entity(h), Some(EntityType::Leader(l)) if l.annotation_handle == handle && l.vertices.len() >= 2));
        if expected.len() != 2 || !valid_circle || !valid_leader {
            let mut handles = vec![handle];
            handles.extend([circle, leader].into_iter().flatten());
            handles.sort();
            handles.dedup();
            result.push(Diagnostic { code: "MEC_ORPHAN_REFERENCE".into(), message: "Balloon circle/leader is missing, invalid, or detached from its text; last representation preserved".into(), handles });
        }
    }
    for entity in doc.entities() {
        let handle = entity.common().handle;
        let Some(record) = doc.xrecord(handle, storage::DICTIONARY) else {
            continue;
        };
        let role = record
            .entries
            .first()
            .and_then(|e| e.value.as_string())
            .unwrap_or("");
        let id = record.entries.get(1).and_then(|e| match e.value {
            XRecordValue::Int64(n) => u64::try_from(n).ok(),
            _ => None,
        });
        let original = record
            .entries
            .get(2)
            .and_then(|e| e.value.as_string())
            .and_then(|s| s.parse::<u64>().ok());
        let registered = original == Some(handle.value())
            && id.is_some_and(|id| match role {
                "occurrence" => model
                    .occurrences
                    .iter()
                    .any(|o| o.id.0 == id && o.entity_ids.contains(&handle.value())),
                "view" => model
                    .views
                    .iter()
                    .any(|v| v.id.0 == id && v.entity_ids.contains(&handle.value())),
                "parts_list" => model
                    .parts_lists
                    .iter()
                    .any(|l| l.id.0 == id && l.entity_id == handle.value()),
                "balloon" => model
                    .balloons
                    .iter()
                    .any(|b| b.id.0 == id && b.entity_id == handle.value()),
                "balloon_component" => model.balloons.iter().filter(|b| b.id.0 == id).any(|b| {
                    doc.xrecord(Handle::new(b.entity_id), storage::DICTIONARY)
                        .is_some_and(|r| {
                            r.entries.iter().any(|e| {
                                matches!(e.code, 340 | 341) && e.value.as_handle() == Some(handle)
                            })
                        })
                }),
                _ => false,
            });
        if !registered {
            result.push(Diagnostic { code: "MEC_UNSUPPORTED_COPY".into(), message: "Unregistered/copied mechanical marker; generic COPY/PASTE does not create a physical occurrence; use semantic copy or reassociate explicitly".into(), handles: vec![handle] });
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
