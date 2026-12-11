use crate::*;
use std::collections::{BTreeMap, BTreeSet};

impl MechanicalDocument {
    pub fn audit(&self) -> Vec<Diagnostic> {
        self.audit_impl(None)
    }

    pub fn audit_with_entities(&self, existing: &BTreeSet<EntityId>) -> Vec<Diagnostic> {
        self.audit_impl(Some(existing))
    }

    fn audit_impl(&self, existing: Option<&BTreeSet<EntityId>>) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        let mut push = |code, object_id, entity_ids: Vec<EntityId>, message: String| {
            diagnostics.push(Diagnostic {
                code,
                severity: match code {
                    DiagnosticCode::MissingCode
                    | DiagnosticCode::StalePartsList
                    | DiagnosticCode::StaleBalloon => Severity::Warning,
                    _ => Severity::Error,
                },
                object_id,
                entity_ids,
                message,
            });
        };
        if self.schema_version != SCHEMA_VERSION {
            push(
                DiagnosticCode::UnsupportedSchema,
                None,
                vec![],
                format!(
                    "unsupported mechanical schema version: {}",
                    self.schema_version
                ),
            );
        }
        if let Some(profile) = &self.profile {
            if !profile.text_height.is_finite()
                || profile.text_height <= 0.0
                || !profile.arrow_size.is_finite()
                || profile.arrow_size <= 0.0
                || profile
                    .layers
                    .iter()
                    .any(|l| !l.lineweight_mm.is_finite() || l.lineweight_mm < 0.0)
            {
                push(
                    DiagnosticCode::InvalidUnits,
                    None,
                    vec![],
                    "profile has invalid lengths".into(),
                );
            }
        }
        // Os IDs têm escopo por tipo; DefinitionId(1) e OccurrenceId(1) são válidos.
        let groups: [(&str, Vec<(u64, Vec<EntityId>)>); 5] = [
            (
                "definition",
                self.definitions.iter().map(|v| (v.id.0, vec![])).collect(),
            ),
            (
                "occurrence",
                self.occurrences
                    .iter()
                    .map(|v| (v.id.0, v.entity_ids.clone()))
                    .collect(),
            ),
            (
                "view",
                self.views
                    .iter()
                    .map(|v| (v.id.0, v.entity_ids.clone()))
                    .collect(),
            ),
            (
                "parts list",
                self.parts_lists
                    .iter()
                    .map(|v| (v.id.0, vec![v.entity_id]))
                    .collect(),
            ),
            (
                "balloon",
                self.balloons
                    .iter()
                    .map(|v| (v.id.0, vec![v.entity_id]))
                    .collect(),
            ),
        ];
        // Uma entidade de CAD tem exatamente um dono mecânico. Mantém o primeiro dono
        // na ordem do documento, para que todo conflito posterior aponte para ele. Os
        // índices de registro distinguem registros corrompidos com ID duplicado; identificadores
        // duplicados dentro de um único registro não representam donos distintos.
        let mut bindings = BTreeMap::<EntityId, (&str, u64, usize)>::new();
        for (kind, entries) in groups {
            let mut seen = BTreeSet::new();
            for (record_index, (id, handles)) in entries.into_iter().enumerate() {
                if !seen.insert(id) {
                    push(
                        DiagnosticCode::DuplicateId,
                        Some(id),
                        handles.clone(),
                        format!("duplicate {kind} ID {id}"),
                    );
                }
                for handle in handles.into_iter().collect::<BTreeSet<_>>() {
                    match bindings.entry(handle) {
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            entry.insert((kind, id, record_index));
                        }
                        std::collections::btree_map::Entry::Occupied(entry) => {
                            let (first_kind, first_id, first_index) = entry.get();
                            push(
                                DiagnosticCode::ConflictingEntityBinding,
                                Some(id),
                                vec![handle],
                                format!(
                                    "entity {handle} has conflicting mechanical owners: first {first_kind} {first_id} (record {first_index}), then {kind} {id} (record {record_index})"
                                ),
                            );
                        }
                    }
                    if let Some(existing) = existing {
                        if !existing.contains(&handle) {
                            push(
                                DiagnosticCode::OrphanReference,
                                Some(id),
                                vec![handle],
                                format!("{kind} {id} refers to missing entity {handle}"),
                            );
                        }
                    }
                }
            }
        }
        let mut definitions = BTreeMap::new();
        for definition in &self.definitions {
            definitions.entry(definition.id).or_insert(definition);
            if definition.properties.code.trim().is_empty() {
                let handles = self
                    .occurrences
                    .iter()
                    .filter(|o| o.definition_id == definition.id)
                    .flat_map(|o| o.entity_ids.iter().copied())
                    .collect();
                push(
                    DiagnosticCode::MissingCode,
                    Some(definition.id.0),
                    handles,
                    "part definition has no code".into(),
                );
            }
        }
        let mut occurrences = BTreeMap::new();
        for occurrence in &self.occurrences {
            occurrences.entry(occurrence.id).or_insert(occurrence);
        }
        for occurrence in &self.occurrences {
            if !definitions.contains_key(&occurrence.definition_id) {
                push(
                    DiagnosticCode::OrphanReference,
                    Some(occurrence.id.0),
                    occurrence.entity_ids.clone(),
                    format!("missing part definition {}", occurrence.definition_id.0),
                );
            }
            let mut seen = BTreeSet::from([occurrence.id]);
            let mut parent = occurrence.parent_id;
            while let Some(id) = parent {
                if !seen.insert(id) {
                    push(
                        DiagnosticCode::OccurrenceCycle,
                        Some(occurrence.id.0),
                        occurrence.entity_ids.clone(),
                        "physical occurrence parent cycle".into(),
                    );
                    break;
                }
                if let Some(next) = occurrences.get(&id) {
                    parent = next.parent_id;
                } else {
                    push(
                        DiagnosticCode::OrphanReference,
                        Some(occurrence.id.0),
                        occurrence.entity_ids.clone(),
                        format!("missing parent occurrence {}", id.0),
                    );
                    break;
                }
            }
        }
        for view in &self.views {
            if !occurrences.contains_key(&view.occurrence_id) {
                push(
                    DiagnosticCode::OrphanReference,
                    Some(view.id.0),
                    view.entity_ids.clone(),
                    format!("view refers to missing occurrence {}", view.occurrence_id.0),
                );
            }
        }
        let mut numbers = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for binding in &self.bom.item_numbers {
            if binding.item_number == 0
                || !numbers.insert(binding.item_number)
                || !keys.insert(&binding.key)
            {
                push(
                    DiagnosticCode::InvalidItemNumber,
                    Some(self.bom.id.0),
                    vec![],
                    "BOM item number or key is zero/duplicated".into(),
                );
            }
        }
        let rows = self.try_bom();
        if let Err(error) = &rows {
            push(
                DiagnosticCode::InvalidItemNumber,
                Some(self.bom.id.0),
                vec![],
                format!("cannot compute authoritative BOM: {error}"),
            );
        }
        for list in &self.parts_lists {
            if list.bom_id != self.bom.id {
                push(
                    DiagnosticCode::OrphanReference,
                    Some(list.id.0),
                    vec![list.entity_id],
                    "parts list refers to missing BOM".into(),
                );
            } else if rows.as_ref().map_or(true, |rows| list.rows != *rows) {
                push(
                    DiagnosticCode::StalePartsList,
                    Some(list.id.0),
                    vec![list.entity_id],
                    match &rows {
                        Ok(_) => "parts list differs from current BOM".into(),
                        Err(error) => {
                            format!("parts list pending: cannot compute authoritative BOM: {error}")
                        }
                    },
                );
            }
        }
        for balloon in &self.balloons {
            if balloon.bom_id != self.bom.id || !occurrences.contains_key(&balloon.occurrence_id) {
                push(
                    DiagnosticCode::OrphanReference,
                    Some(balloon.id.0),
                    vec![balloon.entity_id],
                    "balloon refers to missing BOM or occurrence".into(),
                );
                continue;
            }
            let Ok(rows) = &rows else {
                push(
                    DiagnosticCode::StaleBalloon,
                    Some(balloon.id.0),
                    vec![balloon.entity_id],
                    "balloon pending: cannot compute authoritative BOM".into(),
                );
                continue;
            };
            let row = rows
                .iter()
                .find(|r| r.occurrence_ids.contains(&balloon.occurrence_id));
            if row.is_none() {
                push(
                    DiagnosticCode::OrphanReference,
                    Some(balloon.id.0),
                    vec![balloon.entity_id],
                    "balloon refers to occurrence without a valid BOM item".into(),
                );
            } else if row
                .is_some_and(|r| r.key != balloon.item_key || r.item_number != balloon.item_number)
            {
                push(
                    DiagnosticCode::StaleBalloon,
                    Some(balloon.id.0),
                    vec![balloon.entity_id],
                    "balloon differs from anchored BOM item".into(),
                );
            }
        }
        diagnostics.sort_by(|a, b| {
            (&a.code, a.object_id, &a.entity_ids, &a.message).cmp(&(
                &b.code,
                b.object_id,
                &b.entity_ids,
                &b.message,
            ))
        });
        diagnostics
    }
}
