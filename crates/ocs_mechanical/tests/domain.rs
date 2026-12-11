use std::collections::BTreeSet;

use ocs_mechanical::*;

fn part(code: &str) -> PartProperties {
    PartProperties {
        code: code.into(),
        revision: "A".into(),
        description: format!("Part {code}"),
        material: "steel".into(),
        variant: "10mm".into(),
    }
}

fn has(document: &MechanicalDocument, code: DiagnosticCode) -> bool {
    document.audit().iter().any(|d| d.code == code)
}

#[test]
fn two_views_of_one_physical_occurrence_count_once() {
    let mut document = MechanicalDocument::default();
    let (_, occurrence) = document.create_part(part("P1"), vec![10, 10, 11]).unwrap();
    let first = document.add_view(occurrence, vec![20]).unwrap();
    let second = document.add_view(occurrence, vec![30]).unwrap();
    assert_ne!(first, second);
    assert_eq!(document.occurrences[0].entity_ids, [10, 11]);
    assert_eq!(document.try_bom().unwrap()[0].quantity, 1);
    assert!(document.audit().is_empty());
}

#[test]
fn two_physical_occurrences_and_equal_definitions_group() {
    let mut document = MechanicalDocument::default();
    let (definition, one) = document.create_part(part("P1"), vec![1]).unwrap();
    let two = document.add_occurrence(definition, vec![2]).unwrap();
    let (_, three) = document.create_part(part("P1"), vec![3]).unwrap();
    let rows = document.try_bom().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].quantity, 3);
    assert_eq!(rows[0].occurrence_ids, [one, two, three]);
}

#[test]
fn revision_variant_material_and_code_are_exact_group_dimensions() {
    let mut document = MechanicalDocument::default();
    document.create_part(part("P1"), vec![1]).unwrap();
    let mut revised = part("P1");
    revised.revision = "B".into();
    let mut variant = part("P1");
    variant.variant = "20mm".into();
    let mut material = part("P1");
    material.material = "aluminum".into();
    document.create_part(revised, vec![2]).unwrap();
    document.create_part(variant, vec![3]).unwrap();
    document.create_part(material, vec![4]).unwrap();
    document.create_part(part("P2"), vec![5]).unwrap();
    assert_eq!(document.try_bom().unwrap().len(), 5);
    assert!(document
        .try_bom()
        .unwrap()
        .iter()
        .all(|row| row.quantity == 1));
    // Um delimitador numa propriedade não pode se passar por outra chave estruturada.
    let mut first = part("A|B");
    first.revision = "C".into();
    let mut second = part("A");
    second.revision = "B|C".into();
    assert_ne!(BomKey::from(&first), BomKey::from(&second));
}

#[test]
fn numbers_survive_roundtrip_new_items_and_description_edits() {
    let mut document = MechanicalDocument::default();
    let (definition, _) = document.create_part(part("Z"), vec![1]).unwrap();
    let key = document.try_bom().unwrap()[0].key.clone();
    let number = document.try_bom().unwrap()[0].item_number;
    document.create_part(part("A"), vec![2]).unwrap();
    let mut edited = part("Z");
    edited.description = "changed".into();
    document.edit_part(definition, edited).unwrap();
    assert_eq!(
        document
            .try_bom()
            .unwrap()
            .iter()
            .find(|r| r.key == key)
            .unwrap()
            .item_number,
        number
    );
    let encoded = serde_json::to_string(&document).unwrap();
    let mut decoded: MechanicalDocument = serde_json::from_str(&encoded).unwrap();
    decoded.refresh_bom().unwrap();
    assert_eq!(decoded, document);
}

#[test]
fn list_snapshots_stay_stale_until_explicit_refresh() {
    let mut document = MechanicalDocument::default();
    let (definition, _) = document.create_part(part("P1"), vec![1]).unwrap();
    document.create_parts_list(100).unwrap();
    assert!(!has(&document, DiagnosticCode::StalePartsList));
    document.add_occurrence(definition, vec![2]).unwrap();
    assert!(has(&document, DiagnosticCode::StalePartsList));
    assert_eq!(document.parts_lists[0].rows[0].quantity, 1);
    document.update_parts_lists().unwrap();
    assert_eq!(document.parts_lists[0].rows[0].quantity, 2);
    assert!(!has(&document, DiagnosticCode::StalePartsList));
}

#[test]
fn renumber_updates_all_balloons_and_list_without_changing_identity_or_quantity() {
    let mut document = MechanicalDocument::default();
    let (_, one) = document.create_part(part("P1"), vec![1]).unwrap();
    let (_, two) = document.create_part(part("P2"), vec![2]).unwrap();
    document.create_parts_list(100).unwrap();
    let first = document.create_balloon_for_occurrence(one, 101).unwrap();
    let second = document.create_balloon_for_occurrence(one, 102).unwrap();
    let third = document.create_balloon_for_occurrence(two, 103).unwrap();
    let before = document.occurrences.clone();
    document.renumber(20).unwrap();
    assert_eq!(document.occurrences, before);
    assert_eq!(
        document.balloons.iter().map(|b| b.id).collect::<Vec<_>>(),
        [first, second, third]
    );
    assert_eq!(
        document
            .balloons
            .iter()
            .map(|b| b.item_number)
            .collect::<Vec<_>>(),
        [20, 20, 21]
    );
    assert_eq!(document.parts_lists[0].rows, document.try_bom().unwrap());
    assert_eq!(
        document
            .try_bom()
            .unwrap()
            .iter()
            .map(|r| r.quantity)
            .sum::<u64>(),
        2
    );
    assert!(document.audit().is_empty());
    assert!(document.remove_balloon(first));
    assert!(!document.remove_balloon(first));
    assert_eq!(
        document
            .try_bom()
            .unwrap()
            .iter()
            .map(|r| r.quantity)
            .sum::<u64>(),
        2
    );
    assert_eq!(document.occurrences, before);
}

#[test]
fn balloon_anchor_survives_group_split_and_merge_on_part_edit() {
    let mut document = MechanicalDocument::default();
    let (_, first) = document.create_part(part("P1"), vec![1]).unwrap();
    let (definition, second) = document.create_part(part("P1"), vec![2]).unwrap();
    document.create_balloon_for_occurrence(first, 101).unwrap();
    document.create_balloon_for_occurrence(second, 102).unwrap();
    let initial_key = document.try_bom().unwrap()[0].key.clone();
    let mut edited = part("P2");
    edited.material = "aluminum".into();
    document.edit_part(definition, edited).unwrap();
    assert_eq!(document.try_bom().unwrap().len(), 2);
    assert_eq!(document.balloons[0].item_key, initial_key);
    assert_eq!(document.balloons[1].item_key.code, "P2");
    assert_eq!(document.balloons[1].occurrence_id, second);
    assert_ne!(
        document.balloons[0].item_number,
        document.balloons[1].item_number
    );
    document.edit_part(definition, part("P1")).unwrap();
    assert_eq!(document.try_bom().unwrap().len(), 1);
    assert_eq!(document.try_bom().unwrap()[0].quantity, 2);
    assert_eq!(document.balloons[0].item_key, document.balloons[1].item_key);
    assert_eq!(
        document.balloons[0].item_number,
        document.balloons[1].item_number
    );
    assert!(document.audit().is_empty());
}

#[test]
fn audit_orphan_handles_and_domain_links_with_stable_codes_and_locations() {
    let mut document = MechanicalDocument::default();
    let (_, occurrence) = document.create_part(part("P1"), vec![10]).unwrap();
    document.add_view(occurrence, vec![11]).unwrap();
    document.create_parts_list(12).unwrap();
    document
        .create_balloon_for_occurrence(occurrence, 13)
        .unwrap();
    document.occurrences[0].definition_id = DefinitionId(999);
    document.views[0].occurrence_id = OccurrenceId(999);
    document.parts_lists[0].bom_id = BomId(999);
    document.balloons[0].occurrence_id = OccurrenceId(999);
    let diagnostics = document.audit_with_entities(&BTreeSet::from([10, 12, 13]));
    assert!(diagnostics
        .iter()
        .any(|d| d.code.as_str() == "MEC_ORPHAN_REFERENCE" && d.entity_ids == [11]));
    assert!(diagnostics
        .iter()
        .any(|d| d.code == DiagnosticCode::OrphanReference && d.entity_ids == [10]));
    assert!(diagnostics
        .iter()
        .any(|d| d.code == DiagnosticCode::OrphanReference && d.entity_ids == [12]));
    assert!(diagnostics
        .iter()
        .any(|d| d.code == DiagnosticCode::OrphanReference && d.entity_ids == [13]));
    assert_eq!(
        diagnostics,
        document.audit_with_entities(&BTreeSet::from([10, 12, 13]))
    );
    assert!(document.try_bom().unwrap().is_empty());
}

#[test]
fn duplicate_ids_are_preserved_for_audit_and_cannot_inflate_quantity() {
    let mut document = MechanicalDocument::default();
    document
        .create_part(PartProperties::default(), vec![1])
        .unwrap();
    document.definitions.push(document.definitions[0].clone());
    document.occurrences.push(document.occurrences[0].clone());
    document.views.push(PartView {
        id: ViewId(1),
        occurrence_id: OccurrenceId(1),
        entity_ids: vec![2],
    });
    document.views.push(document.views[0].clone());
    document.create_parts_list(3).unwrap();
    document.parts_lists.push(document.parts_lists[0].clone());
    document
        .create_balloon_for_occurrence(OccurrenceId(1), 4)
        .unwrap();
    document.balloons.push(document.balloons[0].clone());
    assert_eq!(document.try_bom().unwrap()[0].quantity, 1);
    assert_eq!(
        document
            .audit()
            .iter()
            .filter(|d| d.code == DiagnosticCode::DuplicateId)
            .count(),
        5
    );
    assert!(has(&document, DiagnosticCode::MissingCode));
    let encoded = serde_json::to_string(&document).unwrap();
    let decoded: MechanicalDocument = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.occurrences.len(), 2);
    assert_eq!(document.audit(), decoded.audit());
}

#[test]
fn unknown_schema_and_corruption_are_rejected_without_lossy_migration() {
    let document = MechanicalDocument::default();
    let mut value = serde_json::to_value(&document).unwrap();
    value["schema_version"] = 999.into();
    let error = serde_json::from_value::<MechanicalDocument>(value).unwrap_err();
    assert!(error
        .to_string()
        .contains("unsupported mechanical schema version: 999"));
    assert!(serde_json::from_str::<MechanicalDocument>("{}").is_err());
    assert!(serde_json::from_str::<MechanicalDocument>("{\"schema_version\":1").is_err());
    assert_eq!(document, MechanicalDocument::default());
}

#[test]
fn cycles_are_rejected_atomically_and_imported_cycles_do_not_recurse() {
    let mut document = MechanicalDocument::default();
    let (definition, first) = document.create_part(part("P1"), vec![1]).unwrap();
    let second = document.add_occurrence(definition, vec![2]).unwrap();
    document.set_parent(second, Some(first)).unwrap();
    let before = document.clone();
    assert_eq!(
        document.set_parent(first, Some(second)),
        Err(MechanicalError::Cycle)
    );
    assert_eq!(document, before);
    document.occurrences[0].parent_id = Some(second); // árvore importada corrompida
    assert!(has(&document, DiagnosticCode::OccurrenceCycle));
    assert_eq!(document.try_bom().unwrap()[0].quantity, 2); // a BOM plana não tem expansão recursiva
    document.occurrences[0].parent_id = Some(OccurrenceId(999));
    assert!(has(&document, DiagnosticCode::OrphanReference));
}

#[test]
fn invalid_mutations_and_id_exhaustion_are_atomic() {
    let mut document = MechanicalDocument::default();
    document.create_part(part("P1"), vec![1]).unwrap();
    let before = document.clone();
    assert!(document.add_view(OccurrenceId(999), vec![2]).is_err());
    assert!(document.add_occurrence(DefinitionId(999), vec![2]).is_err());
    assert!(document.edit_part(DefinitionId(999), part("P2")).is_err());
    assert_eq!(document, before);
    document.occurrences[0].id = OccurrenceId(u64::MAX);
    let before = document.clone();
    assert_eq!(
        document.create_part(part("P2"), vec![2]),
        Err(MechanicalError::IdExhausted)
    );
    assert_eq!(document, before);
}

#[test]
fn profile_idempotency_preserves_parts_and_units_reject_non_finite_values() {
    let mut document = MechanicalDocument::default();
    document.create_part(part("P1"), vec![1]).unwrap();
    let parts = document.occurrences.clone();
    document.apply_metric_profile();
    let once = document.clone();
    document.apply_metric_profile();
    assert_eq!(document, once);
    assert_eq!(document.occurrences, parts);
    let profile = document.profile.as_ref().unwrap();
    assert_eq!(profile.length_unit, LengthUnit::Millimeter);
    assert_eq!(
        profile
            .layers
            .iter()
            .map(|l| l.role)
            .collect::<BTreeSet<_>>()
            .len(),
        profile.layers.len()
    );
    assert!(
        (LengthUnit::Inch
            .convert(1.0, LengthUnit::Millimeter)
            .unwrap()
            - 25.4)
            .abs()
            < 1e-10
    );
    assert!(LengthUnit::Meter
        .convert(f64::MAX, LengthUnit::Millimeter)
        .is_err());
    assert!(LengthUnit::Inch
        .convert(f64::NAN, LengthUnit::Meter)
        .is_err());
    document.profile.as_mut().unwrap().text_height = -1.0;
    assert!(has(&document, DiagnosticCode::InvalidUnits));
    // Variantes de enum desconhecidas (incluindo unidades indefinidas) são payloads de esquema inválidos.
    let mut value = serde_json::to_value(&once).unwrap();
    value["profile"]["length_unit"] = "Undefined".into();
    assert!(serde_json::from_value::<MechanicalDocument>(value).is_err());
}

#[test]
fn fixed_numbers_persist_and_renumber_skips_reservations() {
    let mut document = MechanicalDocument::default();
    for (index, code) in ["P1", "P2", "P3"].iter().enumerate() {
        document
            .create_part(part(code), vec![index as u64 + 1])
            .unwrap();
    }
    let fixed_key = document.try_bom().unwrap()[0].key.clone();
    document.pin_item_number(fixed_key.clone(), 10).unwrap();
    document.create_parts_list(100).unwrap();
    document.create_balloon(fixed_key.clone(), 101).unwrap();
    let encoded = serde_json::to_string(&document).unwrap();
    let mut decoded: MechanicalDocument = serde_json::from_str(&encoded).unwrap();
    decoded.renumber(10).unwrap();
    assert_eq!(
        decoded
            .try_bom()
            .unwrap()
            .iter()
            .map(|r| r.item_number)
            .collect::<Vec<_>>(),
        [10, 11, 12]
    );
    assert_eq!(decoded.balloons[0].item_number, 10);
    assert!(
        decoded
            .bom
            .item_numbers
            .iter()
            .find(|b| b.key == fixed_key)
            .unwrap()
            .fixed
    );
    assert_eq!(decoded.parts_lists[0].rows, decoded.try_bom().unwrap());
    assert!(decoded.audit().is_empty());
}

#[test]
fn pin_collisions_zero_and_renumber_overflow_do_not_mutate_any_state() {
    let mut document = MechanicalDocument::default();
    document.create_part(part("P1"), vec![1]).unwrap();
    document.create_part(part("P2"), vec![2]).unwrap();
    document.create_parts_list(100).unwrap();
    document
        .create_balloon_for_occurrence(OccurrenceId(1), 101)
        .unwrap();
    let first_key = document.try_bom().unwrap()[0].key.clone();
    let second_key = document.try_bom().unwrap()[1].key.clone();
    document.pin_item_number(first_key.clone(), 10).unwrap();
    let before = document.clone();
    assert_eq!(
        document.pin_item_number(second_key.clone(), 10),
        Err(MechanicalError::ItemNumberCollision(10))
    );
    assert_eq!(
        document.pin_item_number(second_key, 0),
        Err(MechanicalError::InvalidItemNumber)
    );
    assert_eq!(
        document.renumber(0),
        Err(MechanicalError::InvalidItemNumber)
    );
    assert_eq!(document, before);
    // Dois itens automáticos não podem ser numerados a partir de u32::MAX.
    document.set_item_number(first_key, 10, false).unwrap();
    let before = document.clone();
    assert_eq!(
        document.renumber(u32::MAX),
        Err(MechanicalError::ItemNumberExhausted)
    );
    assert_eq!(document, before);
    // Uma reserva importada corrompida com fixação dupla também é rejeitada atomicamente.
    for binding in &mut document.bom.item_numbers {
        binding.fixed = true;
        binding.item_number = 5;
    }
    let before = document.clone();
    assert_eq!(
        document.renumber(1),
        Err(MechanicalError::ItemNumberCollision(5))
    );
    assert_eq!(document, before);
    assert!(has(&document, DiagnosticCode::InvalidItemNumber));
}

#[test]
fn inactive_fixed_number_remains_reserved_after_group_edit() {
    let mut document = MechanicalDocument::default();
    let (definition, _) = document.create_part(part("P1"), vec![1]).unwrap();
    let key = document.try_bom().unwrap()[0].key.clone();
    document.pin_item_number(key.clone(), 2).unwrap();
    document.edit_part(definition, part("P2")).unwrap();
    document.renumber(2).unwrap();
    assert_eq!(document.try_bom().unwrap()[0].item_number, 3);
    document.edit_part(definition, part("P1")).unwrap();
    assert_eq!(document.try_bom().unwrap()[0].item_number, 2);
    assert!(document
        .bom
        .item_numbers
        .iter()
        .any(|b| b.key == key && b.fixed));
}

#[test]
fn schema_one_without_fixed_flag_remains_readable() {
    let mut document = MechanicalDocument::default();
    document.create_part(part("P1"), vec![1]).unwrap();
    let mut value = serde_json::to_value(&document).unwrap();
    value["bom"]["item_numbers"][0]
        .as_object_mut()
        .unwrap()
        .remove("fixed");
    let decoded: MechanicalDocument = serde_json::from_value(value).unwrap();
    assert!(!decoded.bom.item_numbers[0].fixed);
    assert_eq!(decoded.try_bom().unwrap(), document.try_bom().unwrap());
}

#[test]
fn invalid_numbering_must_not_overwrite_last_valid_list_snapshot() {
    let mut document = MechanicalDocument::default();
    let (_, occurrence) = document.create_part(part("A"), vec![10]).unwrap();
    document.create_part(part("B"), vec![20]).unwrap();
    document.create_parts_list(30).unwrap();
    document
        .create_balloon_for_occurrence(occurrence, 40)
        .unwrap();
    let key = document.try_bom().unwrap()[0].key.clone();
    document.pin_item_number(key, 7).unwrap();
    let valid_rows = document.parts_lists[0].rows.clone();
    for binding in &mut document.bom.item_numbers {
        binding.fixed = true;
        binding.item_number = 7;
    }
    let before = document.clone();
    let error = MechanicalError::ItemNumberCollision(7);
    assert_eq!(document.bom(), Err(error.clone()));
    assert_eq!(document.try_bom(), Err(error.clone()));
    assert_eq!(document.update_parts_lists(), Err(error));
    assert_eq!(document, before);
    assert_eq!(document.parts_lists[0].rows, valid_rows);
    assert!(document.parts_lists[0]
        .rows
        .iter()
        .all(|row| row.item_number > 0));
    let diagnostics = document.audit();
    for code in [
        DiagnosticCode::InvalidItemNumber,
        DiagnosticCode::StalePartsList,
        DiagnosticCode::StaleBalloon,
    ] {
        assert!(diagnostics.iter().any(|d| d.code == code));
    }
    assert!(!diagnostics
        .iter()
        .any(|d| d.code == DiagnosticCode::OrphanReference));
}

#[test]
fn invalid_automatic_numbers_and_duplicate_keys_are_fallible_and_leave_empty_list_pending() {
    let mut document = MechanicalDocument::default();
    document.create_parts_list(30).unwrap();
    let key = BomKey::from(&part("inactive"));
    document.bom.item_numbers.push(BomItemNumber {
        key: key.clone(),
        item_number: 0,
        fixed: false,
    });
    let before = document.clone();
    assert_eq!(document.try_bom(), Err(MechanicalError::InvalidItemNumber));
    assert_eq!(
        document.update_parts_lists(),
        Err(MechanicalError::InvalidItemNumber)
    );
    assert_eq!(document, before);
    assert!(has(&document, DiagnosticCode::StalePartsList));
    document.bom.item_numbers[0].item_number = 1;
    document.bom.item_numbers.push(BomItemNumber {
        key,
        item_number: 2,
        fixed: false,
    });
    let before = document.clone();
    assert_eq!(document.try_bom(), Err(MechanicalError::InvalidItemNumber));
    assert_eq!(
        document.update_parts_lists(),
        Err(MechanicalError::InvalidItemNumber)
    );
    assert_eq!(document, before);
    assert!(has(&document, DiagnosticCode::StalePartsList));
}

#[test]
fn imported_occurrences_sharing_geometry_report_owners_without_changing_bom() {
    let mut document = MechanicalDocument::default();
    let (definition, first) = document.create_part(part("A"), vec![10]).unwrap();
    let second = document.add_occurrence(definition, vec![20]).unwrap();
    let mut payload = serde_json::to_value(&document).unwrap();
    payload["occurrences"][1]["entity_ids"] = serde_json::json!([10, 10]);
    let imported: MechanicalDocument = serde_json::from_value(payload).unwrap();
    let before = imported.clone();
    let bom_before = imported.try_bom().unwrap();
    let diagnostics = imported.audit_with_entities(&BTreeSet::from([10]));
    let conflicts: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == DiagnosticCode::ConflictingEntityBinding)
        .collect();
    assert_eq!(conflicts.len(), 1);
    let diagnostic = conflicts[0];
    assert_eq!(diagnostic.code.as_str(), "MEC_CONFLICTING_ENTITY_BINDING");
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(diagnostic.entity_ids, [10]);
    assert_eq!(diagnostic.object_id, Some(second.0));
    assert!(diagnostic
        .message
        .contains(&format!("first occurrence {} (record 0)", first.0)));
    assert!(diagnostic
        .message
        .contains(&format!("then occurrence {} (record 1)", second.0)));
    assert_eq!(imported, before);
    assert_eq!(imported.try_bom().unwrap(), bom_before);
    assert_eq!(bom_before[0].quantity, 2); // a corrupção é diagnosticada, nunca reparada em silêncio
    assert_eq!(
        diagnostics,
        imported.audit_with_entities(&BTreeSet::from([10]))
    );
    assert!(!diagnostics
        .iter()
        .any(|d| d.code == DiagnosticCode::OrphanReference));
}

#[test]
fn imported_occurrence_view_and_representation_conflicts_keep_first_owner() {
    let mut document = MechanicalDocument::default();
    let (_, occurrence) = document.create_part(part("A"), vec![10]).unwrap();
    let first_view = document.add_view(occurrence, vec![20]).unwrap();
    let second_view = document.add_view(occurrence, vec![21]).unwrap();
    let list = document.create_parts_list(30).unwrap();
    let balloon = document
        .create_balloon_for_occurrence(occurrence, 40)
        .unwrap();
    let mut payload = serde_json::to_value(&document).unwrap();
    payload["views"][0]["entity_ids"] = serde_json::json!([10, 10]);
    payload["views"][1]["entity_ids"] = serde_json::json!([10]);
    payload["parts_lists"][0]["entity_id"] = serde_json::json!(10);
    payload["balloons"][0]["entity_id"] = serde_json::json!(10);
    let imported: MechanicalDocument = serde_json::from_value(payload).unwrap();
    let before = imported.clone();
    let diagnostics = imported.audit();
    let conflicts: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == DiagnosticCode::ConflictingEntityBinding)
        .collect();
    assert_eq!(conflicts.len(), 4);
    for (kind, id) in [
        ("view", first_view.0),
        ("view", second_view.0),
        ("parts list", list.0),
        ("balloon", balloon.0),
    ] {
        let diagnostic = conflicts
            .iter()
            .find(|d| d.message.contains(&format!("then {kind} {id} (record")))
            .unwrap();
        assert_eq!(diagnostic.entity_ids, [10]);
        assert_eq!(diagnostic.object_id, Some(id));
        assert!(diagnostic
            .message
            .contains(&format!("first occurrence {} (record 0)", occurrence.0)));
    }
    assert_eq!(imported, before);
    assert_eq!(imported.try_bom().unwrap()[0].quantity, 1);
}

#[test]
fn imported_views_of_same_occurrence_cannot_share_geometry_or_representation_handles() {
    let mut document = MechanicalDocument::default();
    let (_, occurrence) = document.create_part(part("A"), vec![10]).unwrap();
    let first_view = document.add_view(occurrence, vec![20]).unwrap();
    document.add_view(occurrence, vec![21]).unwrap();
    document.create_parts_list(30).unwrap();
    document
        .create_balloon_for_occurrence(occurrence, 40)
        .unwrap();
    let mut payload = serde_json::to_value(&document).unwrap();
    payload["views"][1]["entity_ids"] = serde_json::json!([20]);
    payload["parts_lists"][0]["entity_id"] = serde_json::json!(20);
    payload["balloons"][0]["entity_id"] = serde_json::json!(20);
    let imported: MechanicalDocument = serde_json::from_value(payload).unwrap();
    let before = imported.clone();
    let conflicts: Vec<_> = imported
        .audit_with_entities(&BTreeSet::from([10, 20]))
        .into_iter()
        .filter(|d| d.code == DiagnosticCode::ConflictingEntityBinding)
        .collect();
    assert_eq!(conflicts.len(), 3);
    assert!(conflicts.iter().all(|d| d.entity_ids == [20]
        && d.message
            .contains(&format!("first view {} (record 0)", first_view.0))));
    assert_eq!(imported, before);
}

#[test]
fn imported_annotations_cannot_share_cad_entity_with_other_annotations() {
    let mut document = MechanicalDocument::default();
    let (_, occurrence) = document.create_part(part("A"), vec![10]).unwrap();
    document.create_parts_list(30).unwrap();
    document.create_parts_list(31).unwrap();
    document
        .create_balloon_for_occurrence(occurrence, 40)
        .unwrap();
    document
        .create_balloon_for_occurrence(occurrence, 41)
        .unwrap();
    let mut payload = serde_json::to_value(&document).unwrap();
    payload["parts_lists"][1]["entity_id"] = serde_json::json!(30);
    payload["balloons"][0]["entity_id"] = serde_json::json!(30);
    payload["balloons"][1]["entity_id"] = serde_json::json!(30);
    let imported: MechanicalDocument = serde_json::from_value(payload).unwrap();
    let before = imported.clone();
    let conflicts: Vec<_> = imported
        .audit()
        .into_iter()
        .filter(|d| d.code == DiagnosticCode::ConflictingEntityBinding)
        .collect();
    assert_eq!(conflicts.len(), 3);
    assert!(conflicts
        .iter()
        .all(|d| d.entity_ids == [30] && d.message.contains("first parts list 1 (record 0)")));
    assert_eq!(imported, before);
    let mut balloons_only = document;
    balloons_only.balloons[1].entity_id = balloons_only.balloons[0].entity_id;
    let conflicts: Vec<_> = balloons_only
        .audit()
        .into_iter()
        .filter(|d| d.code == DiagnosticCode::ConflictingEntityBinding)
        .collect();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].entity_ids, [40]);
    assert!(conflicts[0]
        .message
        .contains("first balloon 1 (record 0), then balloon 2 (record 1)"));
}

#[test]
fn repeated_handle_inside_one_owner_is_not_a_conflicting_binding() {
    let mut document = MechanicalDocument::default();
    let (_, occurrence) = document.create_part(part("A"), vec![10]).unwrap();
    document.add_view(occurrence, vec![20]).unwrap();
    let mut payload = serde_json::to_value(&document).unwrap();
    payload["occurrences"][0]["entity_ids"] = serde_json::json!([10, 10, 10]);
    payload["views"][0]["entity_ids"] = serde_json::json!([20, 20]);
    let imported: MechanicalDocument = serde_json::from_value(payload).unwrap();
    let before = imported.clone();
    assert!(imported
        .audit_with_entities(&BTreeSet::from([10, 20]))
        .is_empty());
    assert_eq!(imported, before);
    assert_eq!(imported.try_bom().unwrap()[0].quantity, 1);
    // Um segundo registro é um dono distinto mesmo que seu ID importado esteja duplicado.
    let mut duplicated_record = imported;
    duplicated_record
        .occurrences
        .push(duplicated_record.occurrences[0].clone());
    let diagnostics = duplicated_record.audit();
    assert!(diagnostics
        .iter()
        .any(|d| d.code == DiagnosticCode::DuplicateId));
    let conflicts: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == DiagnosticCode::ConflictingEntityBinding)
        .collect();
    assert_eq!(conflicts.len(), 1);
    assert!(conflicts[0]
        .message
        .contains("first occurrence 1 (record 0), then occurrence 1 (record 1)"));
}
