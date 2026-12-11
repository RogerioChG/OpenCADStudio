//! Cópia semântica explícita para o modelo mecânico plano inicial.
//!
//! Copia uma ocorrência folha, suas vistas adicionais, os balões anexados e as
//! projeções de lista de peças do desenho. As listas são atualizadas contra a BOM
//! do destino. Só translação no espaço do modelo em milímetros é suportada. Um
//! destino vazio pode adotar o perfil métrico padrão da origem e seus padrões;
//! outros documentos já precisam declarar coordenadas em milímetros. Expansão de
//! montagens, definições de bloco arbitrárias e esquemas mecânicos estrangeiros
//! precisam de adaptadores próprios; recusá-los é preferível a copiar só a geometria em silêncio.
use super::{MechanicalDocument, MechanicalError};
use crate::clipboard::kernel::{copy_to_clipboard_kernel, paste_entities_kernel, PasteSpace};
use crate::Session;
use document::objects::{ObjectType, XRecordValue};
use document::{Document, EntityType, Handle};
use ocs_mechanical::{
    BalloonId, DefinitionId, OccurrenceId, PartDefinition, PartOccurrence, PartsListId, ViewId,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OccurrenceCopy {
    pub occurrence_id: String,
    /// Mapeamento explícito de origem para destino; identificadores numéricos da origem
    /// nunca podem ser interpretados como associações do destino sem consultar este mapa.
    pub handle_map: BTreeMap<Handle, Handle>,
}

fn fresh(ids: impl Iterator<Item = u64>) -> Result<u64, MechanicalError> {
    ids.max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| MechanicalError::message("Mechanical copy identity exhausted"))
}

/// Uma cópia semântica cria uma ocorrência física; vistas extras nunca somam na BOM.
pub fn copy_occurrence(
    session: &mut Session,
    occurrence_id: &str,
    offset: [f64; 3],
) -> Result<OccurrenceCopy, MechanicalError> {
    ensure_clean(session)?;
    let source = session.document.clone();
    copy_document(&source, session, occurrence_id, offset, true)
}

/// Importa uma ocorrência folha usando igualdade de conteúdo para reaproveitar
/// a definição. Códigos idênticos sozinhos não estabelecem identidade. As
/// entidades existentes do destino e suas associações continuam valendo mesmo
/// quando seus identificadores numéricos locais coincidem com identificadores da origem.
pub fn copy_occurrence_between(
    source: &Session,
    target: &mut Session,
    occurrence_id: &str,
    offset: [f64; 3],
) -> Result<OccurrenceCopy, MechanicalError> {
    ensure_clean(source)?;
    ensure_clean(target)?;
    copy_document(&source.document, target, occurrence_id, offset, false)
}

fn ensure_clean(session: &Session) -> Result<(), MechanicalError> {
    let diagnostics = super::audit(session)?;
    if let Some(issue) = diagnostics.first() {
        return Err(MechanicalError::message(format!(
            "Mechanical copy requires an audited document: {}: {}",
            issue.code, issue.message
        )));
    }
    if let Some(handle) = super::storage::record_handle(&session.document)? {
        let Some(ObjectType::XRecord(record)) = session.document.objects.get(&handle) else {
            return Err(MechanicalError::message(
                "Mechanical STATE is not an XRecord",
            ));
        };
        let payload: String = record
            .entries
            .iter()
            .filter_map(|entry| entry.value.as_string())
            .collect();
        let original: serde_json::Value =
            serde_json::from_str(&payload).map_err(MechanicalError::from_error)?;
        let known = serde_json::to_value(super::storage::known(&session.document)?)
            .map_err(MechanicalError::from_error)?;
        if has_unknown_fields(&original, &known) {
            return Err(MechanicalError::message(
                "Mechanical STATE has unknown fields; original preserved",
            ));
        }
    }
    for entity in session.document.entities() {
        let Some(marker) = session
            .document
            .xrecord(entity.common().handle, super::storage::DICTIONARY)
        else {
            continue;
        };
        let role = marker
            .entries
            .first()
            .and_then(|entry| entry.value.as_string())
            .unwrap_or("");
        let length = if role == "balloon" { 5 } else { 3 };
        let valid = marker.entries_complete
            && marker.entries.len() == length
            && marker.entries[0].code == 1
            && marker.entries[1].code == 160
            && marker.entries[2].code == 2
            && (role != "balloon"
                || [340, 341].iter().all(|code| {
                    marker.entries[3..]
                        .iter()
                        .filter(|entry| {
                            entry.code == *code && matches!(entry.value, XRecordValue::Handle(_))
                        })
                        .count()
                        == 1
                }));
        if !valid {
            return Err(MechanicalError::message(
                "Mechanical marker has unknown or corrupt entries; original preserved",
            ));
        }
    }
    Ok(())
}

fn has_unknown_fields(original: &serde_json::Value, known: &serde_json::Value) -> bool {
    match (original, known) {
        (serde_json::Value::Object(original), serde_json::Value::Object(known)) => {
            original.iter().any(|(key, value)| {
                known
                    .get(key)
                    .is_none_or(|expected| has_unknown_fields(value, expected))
            })
        }
        (serde_json::Value::Array(original), serde_json::Value::Array(known)) => original
            .iter()
            .zip(known)
            .any(|(value, expected)| has_unknown_fields(value, expected)),
        _ => false,
    }
}

fn supported(entity: &EntityType) -> bool {
    matches!(
        entity,
        EntityType::Line(_)
            | EntityType::Circle(_)
            | EntityType::Arc(_)
            | EntityType::LwPolyline(_)
            | EntityType::Point(_)
            | EntityType::Ellipse(_)
            | EntityType::Text(_)
            | EntityType::MText(_)
            | EntityType::Leader(_)
            | EntityType::Table(_)
    )
}

fn copy_document(
    source: &Document,
    target: &mut Session,
    occurrence_id: &str,
    offset: [f64; 3],
    within: bool,
) -> Result<OccurrenceCopy, MechanicalError> {
    if !offset.iter().all(|value| value.is_finite()) {
        return Err(MechanicalError::message(
            "Mechanical copy translation must be finite",
        ));
    }
    if target.current_layout != "Model" || target.active_viewport.is_some() {
        return Err(MechanicalError::message(
            "Mechanical occurrence copy supports model space only",
        ));
    }
    let source_model = super::storage::known(source)?;
    super::storage::validate(&source_model)?;
    let mut model = super::storage::known(&target.document)?;
    super::storage::validate(&model)?;
    // F1 não tem adaptador de conversão de unidades. Um perfil é metadado e não
    // pode servir de evidência de que coordenadas CAD sem perfil estão em milímetros.
    if source.header.insertion_units != 4 {
        return Err(MechanicalError::message(
            "Mechanical copy requires explicit millimeter source CAD units; convert the drawing first",
        ));
    }
    let adopts_metric_units = !within
        && target.document.header.insertion_units == 0
        && target.document.entities().next().is_none()
        && model == MechanicalDocument::default()
        && source_model.profile.is_some();
    if target.document.header.insertion_units != 4 && !adopts_metric_units {
        return Err(MechanicalError::message(
            "Mechanical copy requires millimeter destination CAD units; undefined units are accepted only for an empty destination adopting the metric profile",
        ));
    }
    if (source_model.profile.is_some() && source.header.measurement != 1)
        || (model.profile.is_some() && target.document.header.measurement != 1)
        || source_model
            .profile
            .as_ref()
            .is_some_and(|profile| profile.length_unit != ocs_mechanical::LengthUnit::Millimeter)
        || model
            .profile
            .as_ref()
            .is_some_and(|profile| profile.length_unit != ocs_mechanical::LengthUnit::Millimeter)
    {
        return Err(MechanicalError::message(
            "Mechanical metric profile diverges from CAD measurement settings",
        ));
    }
    let id = OccurrenceId(occurrence_id.parse().map_err(MechanicalError::from_error)?);
    if id.0 == 0 {
        return Err(MechanicalError::message("Invalid occurrence ID"));
    }
    let occurrence = source_model
        .occurrences
        .iter()
        .find(|item| item.id == id)
        .ok_or_else(|| MechanicalError::message("Mechanical source occurrence does not exist"))?;
    if occurrence.parent_id.is_some()
        || source_model
            .occurrences
            .iter()
            .any(|item| item.parent_id == Some(id))
    {
        return Err(MechanicalError::message(
            "Mechanical assembly copy is not supported; source must be an independent leaf",
        ));
    }
    let definition = source_model
        .definitions
        .iter()
        .find(|item| item.id == occurrence.definition_id)
        .ok_or_else(|| MechanicalError::message("Mechanical source definition is missing"))?;
    if !within
        && model.profile.is_some()
        && source_model.profile.is_some()
        && model.profile != source_model.profile
    {
        return Err(MechanicalError::message(
            "Mechanical copy requires matching profile content",
        ));
    }
    if model.profile.is_none()
        && source_model
            .profile
            .as_ref()
            .is_some_and(|profile| profile != &ocs_mechanical::MechanicalProfile::metric())
    {
        return Err(MechanicalError::message(
            "Mechanical copy requires explicit setup for a non-default source profile",
        ));
    }
    let views: Vec<_> = source_model
        .views
        .iter()
        .filter(|view| view.occurrence_id == id)
        .cloned()
        .collect();
    let balloons: Vec<_> = source_model
        .balloons
        .iter()
        .filter(|balloon| balloon.occurrence_id == id)
        .cloned()
        .collect();
    let lists = source_model.parts_lists.clone();
    let mut components = Vec::new();
    for entity in source.entities() {
        let handle = entity.common().handle;
        let Some(marker) = source.xrecord(handle, super::storage::DICTIONARY) else {
            continue;
        };
        if marker
            .entries
            .first()
            .and_then(|entry| entry.value.as_string())
            != Some("balloon_component")
        {
            continue;
        }
        let balloon_id = marker.entries.get(1).and_then(|entry| match entry.value {
            XRecordValue::Int64(id) => u64::try_from(id).ok(),
            _ => None,
        });
        if let Some(id) = balloon_id.filter(|id| balloons.iter().any(|balloon| balloon.id.0 == *id))
        {
            components.push((handle, BalloonId(id)));
        }
    }
    for balloon in &balloons {
        let parts: Vec<_> = components
            .iter()
            .filter(|(_, id)| *id == balloon.id)
            .collect();
        if parts.len() != 2
            || parts.iter().filter(|(handle, _)| matches!(source.get_entity(*handle), Some(EntityType::Circle(_)))).count() != 1
            || parts.iter().filter(|(handle, _)| matches!(source.get_entity(*handle), Some(EntityType::Leader(leader)) if leader.annotation_handle == Handle::new(balloon.entity_id))).count() != 1 {
            return Err(MechanicalError::message("Mechanical balloon must have exactly one linked leader and one circle"));
        }
    }
    let mut handles: BTreeSet<_> = occurrence
        .entity_ids
        .iter()
        .copied()
        .map(Handle::new)
        .collect();
    handles.extend(
        views
            .iter()
            .flat_map(|view| &view.entity_ids)
            .copied()
            .map(Handle::new),
    );
    handles.extend(
        balloons
            .iter()
            .map(|balloon| Handle::new(balloon.entity_id)),
    );
    handles.extend(lists.iter().map(|list| Handle::new(list.entity_id)));
    handles.extend(components.iter().map(|(handle, _)| *handle));
    if occurrence.entity_ids.is_empty() {
        return Err(MechanicalError::message(
            "Mechanical occurrence has no reference geometry",
        ));
    }
    for handle in &handles {
        let entity = source
            .get_entity(*handle)
            .ok_or_else(|| MechanicalError::message("Mechanical copy source entity is missing"))?;
        if !supported(entity)
            || entity.common().owner_handle != source.header.model_space_block_handle
            || (matches!(entity, EntityType::Table(_))
                && !lists.iter().any(|list| list.entity_id == handle.value()))
            || (matches!(entity, EntityType::Leader(_))
                && !components.iter().any(|(component, _)| component == handle))
        {
            return Err(MechanicalError::message(
                "Mechanical copy source type or space is unsupported",
            ));
        }
    }
    let handles: Vec<_> = handles.into_iter().collect();
    let (entities, dependencies) = copy_to_clipboard_kernel(source, &handles);
    if entities.len() != handles.len() {
        return Err(MechanicalError::message(
            "Mechanical copy did not capture every source entity",
        ));
    }
    let mut staged = target.document.clone();
    if model.profile.is_none() && source_model.profile.is_some() {
        // Instala todos os padrões de autoria além do perfil persistido.
        // Copiar só o JSON do perfil deixaria um destino vazio sem os
        // estilos/camadas de que sua próxima operação de anotação precisa.
        let mut prepared = Session::new();
        prepared.document = staged;
        super::apply_metric_profile(&mut prepared)?;
        staged = prepared.document;
    }
    // Identificadores numéricos disjuntos tornam observável a reutilização acidental de
    // identificadores da origem, mesmo quando o destino estava vazio no início. A alocação é O(1).
    let source_floor = source
        .entities()
        .map(|entity| entity.common().handle.value())
        .chain(source.objects.keys().map(|handle| handle.value()))
        .chain(std::iter::once(source.header.handle_seed))
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| MechanicalError::message("Mechanical copy source handles exhausted"))?;
    let target_floor = staged.next_handle().max(staged.header.handle_seed);
    if source_floor.max(target_floor) > u64::MAX - 1_000_000 {
        return Err(MechanicalError::message(
            "Mechanical copy has insufficient handle capacity",
        ));
    }
    staged.header.handle_seed = source_floor.max(target_floor);
    let transform =
        ocs_model::entities::transform::EntityTransform::Translate(glam::DVec3::from_array(offset));
    let (pasted, raw_map) = paste_entities_kernel(
        &mut staged,
        &entities,
        &dependencies,
        Some(&transform),
        PasteSpace::Model,
    );
    let handle_map: BTreeMap<_, _> = raw_map.into_iter().collect();
    if pasted.len() != handles.len()
        || handles.iter().any(|handle| {
            handle_map
                .get(handle)
                .is_none_or(|mapped| mapped.is_null() || staged.get_entity(*mapped).is_none())
        })
    {
        return Err(MechanicalError::message(
            "Mechanical copy could not recreate every entity",
        ));
    }
    // Só as TABLEs novas mapeadas perdem o posicionamento derivado local da origem.
    // Não interprete IDs numéricos da origem como associações do destino nem apague
    // nenhum sidecar existente do destino, mesmo numa colisão de identidade.
    for list in &lists {
        let old = Handle::new(list.entity_id);
        let new = handle_map[&old];
        if new == old || target.document.get_entity(new).is_some() {
            return Err(MechanicalError::message("Copied TABLE identity is not newly allocated"));
        }
        ocs_model::entities::table::picture::prepare_copied_table(&mut staged, new)
            .map_err(MechanicalError::from_error)?;
    }
    let map = |entity: u64| -> Result<u64, MechanicalError> {
        handle_map
            .get(&Handle::new(entity))
            .map(|handle| handle.value())
            .ok_or_else(|| MechanicalError::message("Mechanical copy has an incomplete handle map"))
    };
    let definition_id = if within {
        definition.id
    } else if let Some(existing) = model
        .definitions
        .iter()
        .find(|item| item.properties == definition.properties)
    {
        existing.id
    } else {
        let id = DefinitionId(fresh(
            model
                .definitions
                .iter()
                .chain(&source_model.definitions)
                .map(|item| item.id.0),
        )?);
        model.definitions.push(PartDefinition {
            id,
            properties: definition.properties.clone(),
        });
        id
    };
    let new_id = OccurrenceId(fresh(
        model
            .occurrences
            .iter()
            .chain(&source_model.occurrences)
            .map(|item| item.id.0),
    )?);
    model.occurrences.push(PartOccurrence {
        id: new_id,
        definition_id,
        entity_ids: occurrence
            .entity_ids
            .iter()
            .map(|entity| map(*entity))
            .collect::<Result<_, _>>()?,
        parent_id: None,
    });
    for mut view in views {
        view.id = ViewId(fresh(
            model
                .views
                .iter()
                .chain(&source_model.views)
                .map(|item| item.id.0),
        )?);
        view.occurrence_id = new_id;
        view.entity_ids = view
            .entity_ids
            .iter()
            .map(|entity| map(*entity))
            .collect::<Result<_, _>>()?;
        model.views.push(view);
    }
    let mut balloon_ids = BTreeMap::new();
    for mut balloon in balloons {
        let source_id = balloon.id;
        let source_entity = Handle::new(balloon.entity_id);
        balloon.id = BalloonId(fresh(
            model
                .balloons
                .iter()
                .chain(&source_model.balloons)
                .map(|item| item.id.0),
        )?);
        balloon_ids.insert(source_id, balloon.id);
        balloon.bom_id = model.bom.id;
        balloon.occurrence_id = new_id;
        balloon.entity_id = map(balloon.entity_id)?;
        remap_balloon_links(
            source,
            &mut staged,
            source_entity,
            Handle::new(balloon.entity_id),
            &handle_map,
        )?;
        model.balloons.push(balloon);
    }
    for mut list in lists {
        list.id = PartsListId(fresh(
            model
                .parts_lists
                .iter()
                .chain(&source_model.parts_lists)
                .map(|item| item.id.0),
        )?);
        list.bom_id = model.bom.id;
        list.entity_id = map(list.entity_id)?;
        // A apresentação das linhas é indexada pela identidade da ocorrência
        // física. Um instantâneo copiado não pode reter IDs locais da origem que
        // por acaso identifiquem outra peça no destino.
        for row in &mut list.rows {
            if !within {
                row.occurrence_ids.retain(|occurrence| *occurrence == id);
            }
            for occurrence in &mut row.occurrence_ids {
                if *occurrence == id {
                    *occurrence = new_id;
                }
            }
        }
        model.parts_lists.push(list);
    }
    if model.profile.is_none() && source_model.profile.is_some() {
        model.profile = source_model.profile.clone();
        staged.header.insertion_units = source.header.insertion_units;
        staged.header.measurement = source.header.measurement;
    }
    model.refresh_bom().map_err(MechanicalError::from_error)?;
    // A atualização derivada dos balões valida IDs do destino e identificadores próprios.
    // Carimba todo marcador copiado antes de atualizar; todas as edições continuam preparadas.
    stamp_model(&mut staged, &model)?;
    for (handle, source_id) in components {
        super::stamp(
            &mut staged,
            handle_map[&handle],
            "balloon_component",
            balloon_ids[&source_id].0,
        )?;
    }
    super::sync_derived(&mut staged, &mut model)?;
    let table_images:BTreeMap<_,_>=target.document.entities().filter_map(|e|match e {
        EntityType::Table(t)=>Some((t.common.handle,(**t).clone())),_=>None,
    }).collect();
    super::finish_captured_representations(&mut staged,&model,&table_images,super::RepresentationPolicy::Authoring)?;
    super::store_document(&mut staged, &model)?;
    super::commit_document(target, staged);
    Ok(OccurrenceCopy {
        occurrence_id: new_id.0.to_string(),
        handle_map,
    })
}

fn remap_balloon_links(
    source: &Document,
    staged: &mut Document,
    source_text: Handle,
    copied_text: Handle,
    handles: &BTreeMap<Handle, Handle>,
) -> Result<(), MechanicalError> {
    let marker = source
        .xrecord(source_text, super::storage::DICTIONARY)
        .ok_or_else(|| MechanicalError::message("Mechanical balloon inventory is missing"))?;
    let mut links = Vec::new();
    for code in [340, 341] {
        let entries: Vec<_> = marker
            .entries
            .iter()
            .filter(|entry| entry.code == code)
            .collect();
        if entries.len() != 1 {
            return Err(MechanicalError::message(
                "Mechanical balloon inventory is incomplete or ambiguous",
            ));
        }
        let mut entry = (*entries[0]).clone();
        let XRecordValue::Handle(old) = entry.value else {
            return Err(MechanicalError::message(
                "Mechanical balloon inventory is not a typed handle",
            ));
        };
        entry.value = XRecordValue::Handle(*handles.get(&old).ok_or_else(|| {
            MechanicalError::message("Mechanical balloon component is outside the copy")
        })?);
        links.push(entry);
    }
    let marker = staged.ensure_xrecord(copied_text, super::storage::DICTIONARY);
    let Some(ObjectType::XRecord(record)) = staged.objects.get_mut(&marker) else {
        return Err(MechanicalError::message(
            "Copied balloon inventory is invalid",
        ));
    };
    record
        .entries
        .retain(|entry| !matches!(entry.code, 340 | 341));
    record.entries.extend(links);
    Ok(())
}

fn stamp_model(doc: &mut Document, model: &MechanicalDocument) -> Result<(), MechanicalError> {
    for occurrence in &model.occurrences {
        for entity in &occurrence.entity_ids {
            super::stamp(doc, Handle::new(*entity), "occurrence", occurrence.id.0)?;
        }
    }
    for view in &model.views {
        for entity in &view.entity_ids {
            super::stamp(doc, Handle::new(*entity), "view", view.id.0)?;
        }
    }
    for list in &model.parts_lists {
        super::stamp(doc, Handle::new(list.entity_id), "parts_list", list.id.0)?;
    }
    for balloon in &model.balloons {
        super::stamp(doc, Handle::new(balloon.entity_id), "balloon", balloon.id.0)?;
    }
    Ok(())
}
