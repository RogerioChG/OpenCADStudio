//! Fixtures MEC-001 criadas pelo autor. Elas exercitam o gravador de mutações
//! real da sessão e do documento; o pequeno auxiliar de reaplicação do histórico é o
//! protocolo de instantâneo do hospedeiro, não uma segunda implementação mecânica.
#[path = "../../../docs/mechanical/fixtures/f0/fixture.rs"]
mod codec_fixture;

use document::{Document, EntityType, Handle};
use ocs_session::{mechanical as mec, Session};
use std::sync::Arc;

struct Step {
    structure: Document,
    entities: Vec<(Handle, Option<Arc<EntityType>>)>,
}

impl Step {
    fn capture<T>(session: &mut Session, operation: impl FnOnce(&mut Session) -> T) -> (T, Self) {
        let structure = session.document.snapshot_structure();
        let recorder = session.document.begin_entity_change_recording();
        let result = operation(session);
        session.document.end_entity_change_recording();
        (
            result,
            Self {
                structure,
                entities: recorder.take_before_images(),
            },
        )
    }

    fn replay(&mut self, session: &mut Session) {
        self.structure = session
            .document
            .swap_structure(std::mem::take(&mut self.structure));
        for (handle, stored) in &mut self.entities {
            let current = session.document.get_entity_arc(*handle);
            match stored.take() {
                Some(entity) if current.is_some() => {
                    session
                        .document
                        .replace_entity_arc(*handle, entity)
                        .unwrap();
                }
                Some(entity) => {
                    session.document.restore_entity_arc(entity).unwrap();
                }
                None => {
                    session.document.remove_entity_arc(*handle);
                }
            }
            *stored = current;
        }
    }
}

fn line(session: &mut Session) -> Handle {
    session
        .document
        .add_entity(EntityType::Line(document::entities::Line::default()))
        .unwrap()
}

fn input() -> mec::PartInput {
    mec::PartInput {
        code: "AUTORAL-F0-PLACA".into(),
        description: "Placa de ensaio autoral".into(),
        material: "Aço de ensaio".into(),
        revision: "A".into(),
        variant: "20x10".into(),
    }
}

fn model(session: &Session) -> mec::MechanicalDocument {
    match mec::load_document(&session.document).unwrap() {
        mec::LoadedDocument::Known(model) => model,
        other => panic!("expected semantic model, got {other:?}"),
    }
}

fn assert_copied_balloon_links(
    source: &Document,
    target: &Document,
    old_text: Handle,
    copy: &mec::OccurrenceCopy,
) {
    use document::objects::XRecordValue;
    let original = source.xrecord(old_text, "OCS_MECHANICAL").unwrap();
    let copied = target
        .xrecord(copy.handle_map[&old_text], "OCS_MECHANICAL")
        .unwrap();
    for code in [340, 341] {
        let old = original
            .entries
            .iter()
            .find_map(|entry| match entry.value {
                XRecordValue::Handle(handle) if entry.code == code => Some(handle),
                _ => None,
            })
            .unwrap();
        let new = copied
            .entries
            .iter()
            .find_map(|entry| match entry.value {
                XRecordValue::Handle(handle) if entry.code == code => Some(handle),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            new, copy.handle_map[&old],
            "typed component reference {code} must use the explicit map"
        );
        assert_ne!(new, old);
    }
}

fn fixture() -> (Session, String, Handle, Handle, Handle, Handle) {
    let mut session = Session::new();
    mec::apply_metric_profile(&mut session).unwrap();
    let reference = line(&mut session);
    let occurrence = mec::reference_part(&mut session, &[reference], input()).unwrap();
    let view = line(&mut session);
    mec::add_view(&mut session, &occurrence, &[view]).unwrap();
    let table = mec::create_parts_list(&mut session, [50.0, 40.0, 0.0]).unwrap();
    let balloon =
        mec::create_balloon(&mut session, &occurrence, [0.0; 3], [10.0, 10.0, 0.0]).unwrap();
    (session, occurrence, reference, view, table, balloon)
}

#[test]
fn reference_metadata_and_geometry_share_one_history_step() {
    let mut session = Session::new();
    let handle = line(&mut session);
    let before = session.document.clone();
    let (occurrence, mut step) = Step::capture(&mut session, |session| {
        mec::reference_part(session, &[handle], input()).unwrap()
    });
    assert!(
        !step.entities.is_empty(),
        "marker edits must reach the real recorder"
    );
    let after = session.document.clone();
    assert_eq!(
        mec::occurrence_for_handle(&session, handle).unwrap(),
        occurrence
    );
    step.replay(&mut session);
    assert_eq!(session.document, before);
    step.replay(&mut session);
    assert_eq!(session.document, after);
    assert_eq!(mec::bom(&session).unwrap()[0].quantity, 1);
}

#[test]
fn table_balloon_and_semantics_undo_redo_as_one_composite_step() {
    let mut session = Session::new();
    let handle = line(&mut session);
    let before = session.document.clone();
    let ((table, balloon), mut step) = Step::capture(&mut session, |session| {
        mec::apply_metric_profile(session).unwrap();
        let occurrence = mec::reference_part(session, &[handle], input()).unwrap();
        let table = mec::create_parts_list(session, [40.0, 30.0, 0.0]).unwrap();
        let balloon =
            mec::create_balloon(session, &occurrence, [0.0; 3], [10.0, 10.0, 0.0]).unwrap();
        (table, balloon)
    });
    assert!(matches!(
        session.document.get_entity(table),
        Some(EntityType::Table(_))
    ));
    assert!(session.document.get_entity(balloon).is_some());
    assert!(step
        .entities
        .iter()
        .any(|(h, old)| *h == table && old.is_none()));
    assert!(step
        .entities
        .iter()
        .any(|(h, old)| *h == balloon && old.is_none()));
    let after = session.document.clone();
    assert_eq!(model(&session).parts_lists.len(), 1);
    assert_eq!(model(&session).balloons.len(), 1);
    step.replay(&mut session);
    assert_eq!(session.document, before);
    step.replay(&mut session);
    assert_eq!(session.document, after);
    assert!(mec::audit(&session).unwrap().is_empty());
}

#[test]
fn second_view_is_one_physical_occurrence_and_can_be_cancelled() {
    let (mut session, occurrence, _, _, _, _) = fixture();
    let view = line(&mut session);
    let before = session.document.clone();
    let (_, mut step) = Step::capture(&mut session, |session| {
        mec::add_view(session, &occurrence, &[view]).unwrap()
    });
    assert_eq!(mec::bom(&session).unwrap()[0].quantity, 1);
    assert_eq!(model(&session).views.len(), 2);
    step.replay(&mut session); // o cancelamento pelo hospedeiro usa o mesmo instantâneo completo
    assert_eq!(session.document, before);
    assert_eq!(model(&session).views.len(), 1);
}

#[test]
fn invalid_reference_and_nonfinite_annotations_leave_no_partial_state() {
    let (mut session, occurrence, _, _, _, _) = fixture();
    let reference = line(&mut session);
    let before = session.document.clone();
    let (result, step) = Step::capture(&mut session, |session| {
        mec::reference_part(session, &[reference, Handle::new(u64::MAX - 1)], input())
    });
    assert!(result.is_err());
    assert_eq!(session.document, before);
    assert!(step.entities.is_empty());
    assert!(mec::create_parts_list(&mut session, [f64::NAN, 0.0, 0.0]).is_err());
    assert!(mec::create_balloon(
        &mut session,
        &occurrence,
        [0.0; 3],
        [f64::INFINITY, 0.0, 0.0]
    )
    .is_err());
    assert_eq!(session.document, before);
}

fn overwrite_payload(session: &mut Session, payload: &str) {
    use document::objects::{ObjectType, XRecordEntry};
    assert!(matches!(mec::load_document(&session.document).unwrap(),mec::LoadedDocument::Known(_)),"fixture must start with known mechanical authority");
    let owner=session.document.get_subdictionary("OCS_MECHANICAL").expect("fixture has nominal mechanical dictionary");
    let Some(ObjectType::Dictionary(dict))=session.document.objects.get(&owner) else {panic!("mechanical namespace type");};
    assert_eq!(dict.handle,owner);assert_eq!(dict.owner,session.document.header.named_objects_dict_handle);
    let states:Vec<_>=dict.entries.iter().filter(|(key,_)|key.eq_ignore_ascii_case("STATE")).map(|(_,h)|*h).collect();
    assert_eq!(states.len(),1,"fixture has exactly one nominal STATE binding");
    let handle=states[0];
    let others:Vec<_>=session.document.objects.iter().filter(|(h,_)|**h!=handle).map(|(h,o)|(*h,o.clone())).collect();
    let Some(ObjectType::XRecord(record))=session.document.objects.get_mut(&handle) else {panic!("fixture STATE is an XRecord");};
    assert_eq!(record.handle,handle);assert_eq!(record.owner,owner);assert!(record.entries_complete);
    record.entries = vec![XRecordEntry::string(1, payload)];
    for (h,object) in others {assert_eq!(session.document.objects.get(&h),Some(&object),"only nominal mechanical STATE may change");}
}

#[test]
fn unknown_or_corrupt_payload_is_never_overwritten_by_session_operations() {
    for payload in [
        r#"{"schema_version":999,"opaque":"author-created future data"}"#,
        "{invalid author-created JSON",
    ] {
        let (mut session, occurrence, _, _, _, _) = fixture();
        overwrite_payload(&mut session, payload);
        let before = session.document.clone();
        assert!(mec::apply_metric_profile(&mut session).is_err());
        assert!(mec::edit_part(&mut session, &occurrence, input()).is_err());
        assert!(mec::create_parts_list(&mut session, [0.0; 3]).is_err());
        assert!(mec::update(&mut session).is_err());
        assert_eq!(session.document, before);
    }
}

#[test]
fn property_edit_updates_bom_table_and_balloon_link_with_one_undo() {
    let (mut session, occurrence, _, _, table, balloon) = fixture();
    let before = session.document.clone();
    let mut changed = input();
    changed.code = "AUTORAL-F0-PLACA-REV-B".into();
    changed.material = "Alumínio de ensaio".into();
    let (_, mut step) = Step::capture(&mut session, |session| {
        mec::edit_part(session, &occurrence, changed).unwrap()
    });
    let after = session.document.clone();
    assert_eq!(
        mec::bom(&session).unwrap()[0].code,
        "AUTORAL-F0-PLACA-REV-B"
    );
    assert_ne!(before.get_entity(table), after.get_entity(table));
    let state = model(&session);
    assert_eq!(state.balloons[0].entity_id, balloon.value());
    assert_eq!(state.balloons[0].item_key.code, "AUTORAL-F0-PLACA-REV-B");
    assert_eq!(state.parts_lists[0].rows, state.bom().unwrap());
    assert!(mec::audit(&session).unwrap().is_empty());
    step.replay(&mut session);
    assert_eq!(session.document, before);
    step.replay(&mut session);
    assert_eq!(session.document, after);
}

#[test]
fn generic_copy_is_diagnosed_and_does_not_invent_a_physical_occurrence() {
    let (mut session, _, reference, _, _, _) = fixture();
    let copies = session.copy_entity_records(
        &[reference],
        &ocs_model::entities::transform::EntityTransform::Translate(glam::DVec3::new(
            30.0, 0.0, 0.0,
        )),
    );
    let copied = copies.handle_map[&reference];
    assert_ne!(copied, reference);
    assert_eq!(mec::bom(&session).unwrap()[0].quantity, 1);
    let diagnostics = mec::audit(&session).unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|issue| issue.handles.contains(&copied)),
        "generic copy must be actionable: {diagnostics:?}"
    );
    assert!(mec::occurrence_for_handle(&session, copied).is_err());
    let before = session.document.clone();
    assert!(mec::reference_part(&mut session, &[copied], input()).is_err());
    assert_eq!(
        session.document, before,
        "generic marker must not be silently promoted to a second occurrence"
    );
}

#[test]
fn generic_balloon_component_copy_is_diagnosed_without_counting() {
    let (mut session, _, _, _, _, _) = fixture();
    let circle = session
        .document
        .entities()
        .find(|entity| matches!(entity, EntityType::Circle(_)))
        .unwrap()
        .common()
        .handle;
    let copies = session.copy_entity_records(
        &[circle],
        &ocs_model::entities::transform::EntityTransform::Translate(glam::DVec3::X),
    );
    let copied = copies.handle_map[&circle];
    assert_eq!(mec::bom(&session).unwrap()[0].quantity, 1);
    assert!(mec::audit(&session)
        .unwrap()
        .iter()
        .any(|issue| issue.code == "MEC_UNSUPPORTED_COPY" && issue.handles.contains(&copied)));
}

#[test]
fn generic_cross_document_paste_diagnoses_marker_instead_of_binding_equal_ids() {
    use ocs_session::clipboard::kernel::{
        copy_to_clipboard_kernel, paste_entities_kernel, PasteSpace,
    };
    let (source, _, reference, _, _, _) = fixture();
    let (mut target, target_occurrence, target_reference, _, _, _) = fixture();
    assert_eq!(
        reference, target_reference,
        "fixture deliberately collides local handle numbers"
    );
    let (entities, dependencies) = copy_to_clipboard_kernel(&source.document, &[reference]);
    let (pasted, _) = paste_entities_kernel(
        &mut target.document,
        &entities,
        &dependencies,
        None,
        PasteSpace::Model,
    );
    assert_eq!(mec::bom(&target).unwrap()[0].quantity, 1);
    assert_eq!(
        mec::occurrence_for_handle(&target, target_reference).unwrap(),
        target_occurrence
    );
    assert!(mec::occurrence_for_handle(&target, pasted[0]).is_err());
    let diagnostics = mec::audit(&target).unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|issue| issue.handles.contains(&pasted[0])),
        "generic paste must be actionable: {diagnostics:?}"
    );
}

#[test]
fn generic_paste_into_document_without_state_still_diagnoses_foreign_marker() {
    use ocs_session::clipboard::kernel::{
        copy_to_clipboard_kernel, paste_entities_kernel, PasteSpace,
    };
    let (source, _, reference, _, _, _) = fixture();
    let mut target = Session::new();
    let (entities, dependencies) = copy_to_clipboard_kernel(&source.document, &[reference]);
    let (pasted, _) = paste_entities_kernel(
        &mut target.document,
        &entities,
        &dependencies,
        None,
        PasteSpace::Model,
    );
    assert!(mec::bom(&target).unwrap().is_empty());
    assert!(mec::audit(&target)
        .unwrap()
        .iter()
        .any(|issue| issue.code == "MEC_UNSUPPORTED_COPY" && issue.handles.contains(&pasted[0])));
}

#[test]
fn semantic_intra_document_copy_remaps_every_projection_and_is_one_history_step() {
    let (mut session, original_id, reference, view, table, balloon) = fixture();
    let before = session.document.clone();
    let original = model(&session);
    let (copied, mut step) = Step::capture(&mut session, |session| {
        mec::copy_occurrence(session, &original_id, [100.0, 20.0, 0.0]).unwrap()
    });
    assert_ne!(copied.occurrence_id, original_id);
    for old in [reference, view, table, balloon] {
        let new = copied.handle_map[&old];
        assert_ne!(new, old);
        assert!(session.document.get_entity(new).is_some());
        assert!(
            step.entities
                .iter()
                .any(|(handle, before)| *handle == new && before.is_none()),
            "new entity {new:?} must be in host history"
        );
    }
    let state = model(&session);
    assert_eq!(state.definitions, original.definitions);
    assert_eq!(state.occurrences.len(), 2);
    assert_eq!(state.views.len(), 2);
    assert_eq!(state.parts_lists.len(), 2);
    assert_eq!(state.balloons.len(), 2);
    assert_eq!(mec::bom(&session).unwrap()[0].quantity, 2);
    let occurrence = state
        .occurrences
        .iter()
        .find(|item| item.id.0.to_string() == copied.occurrence_id)
        .unwrap();
    assert_eq!(
        occurrence.definition_id,
        original.occurrences[0].definition_id
    );
    assert_eq!(
        occurrence.entity_ids,
        vec![copied.handle_map[&reference].value()]
    );
    assert_eq!(
        mec::occurrence_for_handle(&session, copied.handle_map[&reference]).unwrap(),
        copied.occurrence_id
    );
    let copied_view = state
        .views
        .iter()
        .find(|item| item.occurrence_id == occurrence.id)
        .unwrap();
    assert_eq!(
        copied_view.entity_ids,
        vec![copied.handle_map[&view].value()]
    );
    let copied_balloon = state
        .balloons
        .iter()
        .find(|item| item.occurrence_id == occurrence.id)
        .unwrap();
    assert_eq!(
        copied_balloon.entity_id,
        copied.handle_map[&balloon].value()
    );
    assert_ne!(copied_balloon.id, original.balloons[0].id);
    let copied_leaders: Vec<_> = copied
        .handle_map
        .values()
        .filter_map(|handle| match session.document.get_entity(*handle) {
            Some(EntityType::Leader(leader)) => Some(leader),
            _ => None,
        })
        .collect();
    assert_eq!(copied_leaders.len(), 1);
    assert_eq!(
        copied_leaders[0].annotation_handle,
        copied.handle_map[&balloon]
    );
    assert_eq!(
        copied.handle_map.len(),
        6,
        "reference, view, TABLE, balloon Text/Circle/Leader"
    );
    assert_copied_balloon_links(&before, &session.document, balloon, &copied);
    for list in &state.parts_lists {
        assert_eq!(list.rows, state.bom().unwrap());
    }
    match session
        .document
        .get_entity(copied.handle_map[&reference])
        .unwrap()
    {
        EntityType::Line(line) => {
            assert_eq!(line.start.x, 100.0);
            assert_eq!(line.start.y, 20.0);
        }
        other => panic!("expected copied reference line, got {other:?}"),
    }
    assert!(mec::audit(&session).unwrap().is_empty());
    let after = session.document.clone();
    step.replay(&mut session);
    assert_eq!(session.document, before);
    step.replay(&mut session);
    assert_eq!(session.document, after);
    assert!(mec::audit(&session).unwrap().is_empty());
}

/// Uma linha de BOM realmente nova recebe a formatação padrão e altura
/// suficiente para seu conteúdo com quebra de linha. Linhas de autoria preservadas são verificadas à parte abaixo.
fn fresh_copied_row_height(table: &document::entities::Table, doc: &Document, row: usize) -> f64 {
    assert!(table.columns.iter().all(|column| column.width == 25.0));
    assert_eq!(table.base_style.as_ref().unwrap().text_height, 2.5);
    let defaults = document::entities::TableRow::new(7);
    assert_eq!(table.rows[row].style, defaults.style);
    for (cell, default) in table.rows[row].cells.iter().zip(&defaults.cells) {
        assert_eq!(
            cell.style, default.style,
            "new row must not inherit cell formatting by numeric ID collision"
        );
    }
    let height = ocs_model::entities::table::minimum_row_heights(table, doc)[row].max(6.0);
    assert!(height > 6.0, "the unchanged long material needs wrapping");
    assert_ne!(height, 13.0, "new row must not inherit source height");
    assert_ne!(height, 9.0, "new row must not inherit destination height");
    // Inspeciona de forma independente os quads de glifos tesselados (incluindo o
    // espaçamento interno do atlas (padding)), em vez de só o auxiliar de layout. Mantém estilos/larguras efetivos.
    for column in 0..7 {
        let label = table.cell_text(row, column).unwrap_or_default();
        if label.is_empty() {
            continue;
        }
        let mut isolated = table.clone();
        for (ri, item) in isolated.rows.iter_mut().enumerate() {
            for (ci, cell) in item.cells.iter_mut().enumerate() {
                if (ri, ci) != (row, column) {
                    cell.contents.clear();
                }
            }
        }
        let left =
            table.insertion_point.x + table.columns[..column].iter().map(|c| c.width).sum::<f64>();
        let right = left + table.columns[column].width;
        let top = table.insertion_point.y - table.rows[..row].iter().map(|r| r.height).sum::<f64>();
        let bottom = top - table.rows[row].height;
        let wires = ocs_model::entities::table::tessellate_table(
            &isolated, doc, false, [1.; 4], 1., 1., false,
        );
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let mut count = 0;
        for vertex in wires.iter().flat_map(|wire| &wire.text_verts) {
            for axis in 0..2 {
                let coordinate = f64::from(vertex.pos[axis]) + f64::from(vertex.pos_low[axis]);
                low[axis] = low[axis].min(coordinate);
                high[axis] = high[axis].max(coordinate);
            }
            count += 1;
        }
        assert!(count > 0, "no glyph geometry for {label:?}");
        let epsilon = 1e-4;
        assert!(low[0] >= left - epsilon && high[0] <= right + epsilon && low[1] >= bottom - epsilon && high[1] <= top + epsilon,
            "new copied row ({row},{column}) {label:?}: glyphs={low:?}..{high:?}, cell=[{left},{bottom},{right},{top}]");
        println!("F0_COPY_NEW_ROW_GLYPHS row={row} column={column} text={label:?} glyphs={low:?}..{high:?} cell=[{left},{bottom},{right},{top}] text_height=2.5 column_width=25");
    }
    height
}

#[test]
fn cross_document_copy_resolves_content_conflicts_and_equal_numeric_handles() {
    let (mut source, source_id, reference, view, table, balloon) = fixture();
    let (mut target, target_id, target_reference, _, target_table, _) = fixture();
    assert_eq!(reference, target_reference);
    let mut target_input = input();
    target_input.material = "Material diferente com o mesmo código".into();
    mec::edit_part(&mut target, &target_id, target_input).unwrap();
    let Some(EntityType::Table(source_table)) = source.document.get_entity_mut(table) else {
        panic!("source table")
    };
    source_table.rows[1].height = 13.0;
    let Some(EntityType::Table(destination_table)) = target.document.get_entity_mut(target_table)
    else {
        panic!("target table")
    };
    destination_table.rows[1].height = 9.0;
    let target_definition = model(&target).definitions[0].clone();
    let target_reference_before = target.document.get_entity_arc(target_reference).unwrap();
    let source_before = source.document.clone();
    let target_before = target.document.clone();
    let (copied, mut step) = Step::capture(&mut target, |target| {
        mec::copy_occurrence_between(&source, target, &source_id, [200.0, 0.0, 0.0]).unwrap()
    });
    let state = model(&target);
    assert_ne!(copied.occurrence_id, source_id);
    assert_ne!(copied.occurrence_id, target_id);
    assert_eq!(state.definitions.len(), 2);
    assert_eq!(state.definitions[0], target_definition);
    let occurrence = state
        .occurrences
        .iter()
        .find(|item| item.id.0.to_string() == copied.occurrence_id)
        .unwrap();
    assert_ne!(occurrence.definition_id, target_definition.id);
    let definition = state
        .definitions
        .iter()
        .find(|item| item.id == occurrence.definition_id)
        .unwrap();
    assert_eq!(
        definition.properties,
        model(&source).definitions[0].properties
    );
    assert_eq!(
        state
            .views
            .iter()
            .filter(|item| item.occurrence_id == occurrence.id)
            .count(),
        1
    );
    for old in [reference, view, table, balloon] {
        assert_ne!(copied.handle_map[&old], old);
        assert!(target_before.get_entity(copied.handle_map[&old]).is_none());
    }
    assert_eq!(
        target.document.get_entity(target_reference),
        Some(target_reference_before.as_ref())
    );
    assert_eq!(
        mec::occurrence_for_handle(&target, target_reference).unwrap(),
        target_id
    );
    assert_eq!(mec::bom(&target).unwrap().len(), 2);
    assert!(mec::bom(&target)
        .unwrap()
        .iter()
        .all(|row| row.quantity == 1));
    assert_eq!(source.document, source_before);
    assert_copied_balloon_links(&source.document, &target.document, balloon, &copied);
    let Some(EntityType::Table(copied_table)) =
        target.document.get_entity(copied.handle_map[&table])
    else {
        panic!("copied TABLE")
    };
    for row in 1..copied_table.row_count() {
        let list = state
            .parts_lists
            .iter()
            .find(|list| list.entity_id == copied.handle_map[&table].value())
            .unwrap();
        println!(
            "F0_COPY_TABLE_ROW row={row} material={:?} contributors={:?} height={}",
            copied_table.cell_text(row, 3),
            list.rows[row - 1].occurrence_ids,
            copied_table.rows[row].height
        );
        let expected = if copied_table.cell_text(row, 3) == Some(input().material.as_str()) {
            13.0
        } else {
            fresh_copied_row_height(copied_table, &target.document, row)
        };
        assert_eq!(
            copied_table.rows[row].height, expected,
            "copied formatting must follow remapped occurrences, not numeric ID collisions"
        );
    }
    let Some(EntityType::Table(original_table)) = target.document.get_entity(target_table) else {
        panic!("target TABLE")
    };
    let retained_row = (1..original_table.row_count())
        .find(|row| {
            original_table.cell_text(*row, 3)
                == Some(target_definition.properties.material.as_str())
        })
        .unwrap();
    assert_eq!(original_table.rows[retained_row].height, 9.0);
    assert!(mec::audit(&target).unwrap().is_empty());
    let after = target.document.clone();
    step.replay(&mut target);
    assert_eq!(target.document, target_before);
    step.replay(&mut target);
    assert_eq!(target.document, after);
}

#[test]
fn cross_document_equal_definition_content_reuses_target_definition() {
    let (source, occurrence, _, _, _, _) = fixture();
    let (mut target, _, _, _, _, _) = fixture();
    let definition = model(&target).definitions[0].clone();
    mec::copy_occurrence_between(&source, &mut target, &occurrence, [60.0, 0.0, 0.0]).unwrap();
    assert_eq!(model(&target).definitions, vec![definition]);
    assert_eq!(mec::bom(&target).unwrap()[0].quantity, 2);
    assert!(mec::audit(&target).unwrap().is_empty());
}

#[test]
fn cross_document_same_code_with_different_description_is_not_definition_identity() {
    let (source, occurrence, _, _, _, _) = fixture();
    let (mut target, target_id, _, _, _, _) = fixture();
    let mut changed = input();
    changed.description = "Outra definição autoral com mesma chave BOM".into();
    mec::edit_part(&mut target, &target_id, changed).unwrap();
    mec::copy_occurrence_between(&source, &mut target, &occurrence, [60.0, 0.0, 0.0]).unwrap();
    assert_eq!(model(&target).definitions.len(), 2);
    assert_ne!(
        model(&target).occurrences[0].definition_id,
        model(&target).occurrences[1].definition_id
    );
    assert_eq!(mec::bom(&target).unwrap()[0].quantity, 2); // a política de agrupamento é separada da identidade da definição
}

#[test]
fn import_into_empty_document_gives_new_domain_ids_and_can_be_cancelled() {
    let (source, occurrence, reference, _, _, _) = fixture();
    let original = model(&source);
    let mut target = Session::new();
    let before = target.document.clone();
    let (copied, mut step) = Step::capture(&mut target, |target| {
        mec::copy_occurrence_between(&source, target, &occurrence, [0.0; 3]).unwrap()
    });
    let state = model(&target);
    assert_ne!(state.occurrences[0].id, original.occurrences[0].id);
    assert_ne!(state.definitions[0].id, original.definitions[0].id);
    assert_ne!(state.views[0].id, original.views[0].id);
    assert_ne!(state.parts_lists[0].id, original.parts_lists[0].id);
    assert_ne!(state.balloons[0].id, original.balloons[0].id);
    assert_ne!(copied.handle_map[&reference], reference);
    assert_eq!(mec::bom(&target).unwrap()[0].quantity, 1);
    assert_eq!(target.document.header.insertion_units, 4);
    assert!(target.document.text_styles.contains("OCM_METRIC_1"));
    assert!(target.document.dim_styles.contains("OCM_METRIC_1"));
    for layer in &state.profile.as_ref().unwrap().layers {
        assert!(target.document.layers.contains(&layer.name));
    }
    assert!(mec::audit(&target).unwrap().is_empty());
    step.replay(&mut target);
    assert_eq!(target.document, before);
}

#[test]
fn semantic_copy_failures_are_atomic_before_and_after_kernel_preparation() {
    let (source, occurrence, _, _, _, _) = fixture();
    let (mut target, _, _, _, _, _) = fixture();
    let before = target.document.clone();
    let (result, step) = Step::capture(&mut target, |target| {
        mec::copy_occurrence_between(&source, target, "999999", [0.0; 3])
    });
    assert!(result.is_err());
    assert!(step.entities.is_empty());
    assert_eq!(target.document, before);
    assert!(
        mec::copy_occurrence_between(&source, &mut target, &occurrence, [f64::NAN, 0.0, 0.0])
            .is_err()
    );
    assert_eq!(target.document, before);
    target.document.header.handle_seed = u64::MAX;
    let before = target.document.clone();
    assert!(mec::copy_occurrence_between(&source, &mut target, &occurrence, [0.0; 3]).is_err());
    assert_eq!(target.document, before);
}

#[test]
fn semantic_copy_late_marker_failure_discards_staged_geometry_and_metadata() {
    use document::objects::{ObjectType, XRecordValue};
    let (source, source_id, _, _, _, _) = fixture();
    let (mut target, _, reference, _, _, _) = fixture();
    // Um modelo importado válido, criado pelo autor, no maior ID representável
    // pelo marcador. A próxima ocorrência cabe no u64 do domínio, mas não no marcador Int64.
    let huge = mec::OccurrenceId(i64::MAX as u64);
    let mut state = model(&target);
    state.occurrences[0].id = huge;
    for view in &mut state.views {
        view.occurrence_id = huge;
    }
    for balloon in &mut state.balloons {
        balloon.occurrence_id = huge;
    }
    state.refresh_bom().unwrap();
    state.update_parts_lists().unwrap();
    mec::store_document(&mut target.document, &state).unwrap();
    let record = target.document.ensure_xrecord(reference, "OCS_MECHANICAL");
    let Some(ObjectType::XRecord(record)) = target.document.objects.get_mut(&record) else {
        panic!("fixture marker")
    };
    record.entries[1].value = XRecordValue::Int64(i64::MAX);
    assert!(mec::audit(&target).unwrap().is_empty());
    let before = target.document.clone();
    let (result, step) = Step::capture(&mut target, |target| {
        mec::copy_occurrence_between(&source, target, &source_id, [10.0, 0.0, 0.0])
    });
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("marker ID overflow"));
    assert!(
        step.entities.is_empty(),
        "failed staging must never reach the live recorder"
    );
    assert_eq!(target.document, before);
}

#[test]
fn semantic_copy_refuses_unknown_or_corrupt_source_and_destination_without_overwrite() {
    for payload in [
        r#"{"schema_version":999,"opaque":"future author-created model"}"#,
        "{broken author-created model",
    ] {
        let (mut source, occurrence, _, _, _, _) = fixture();
        let (mut target, _, _, _, _, _) = fixture();
        overwrite_payload(&mut target, payload);
        let before = target.document.clone();
        assert!(mec::copy_occurrence_between(&source, &mut target, &occurrence, [0.0; 3]).is_err());
        assert_eq!(target.document, before);
        overwrite_payload(&mut source, payload);
        let source_before = source.document.clone();
        let mut clean_target = Session::new();
        let clean_before = clean_target.document.clone();
        assert!(
            mec::copy_occurrence_between(&source, &mut clean_target, &occurrence, [0.0; 3])
                .is_err()
        );
        assert_eq!(source.document, source_before);
        assert_eq!(clean_target.document, clean_before);
    }
}

#[test]
fn semantic_copy_refuses_assembly_and_paper_space_with_actionable_errors() {
    let (mut source, root, _, _, _, _) = fixture();
    let child = mec::copy_occurrence(&mut source, &root, [30.0, 0.0, 0.0]).unwrap();
    let mut state = model(&source);
    state
        .set_parent(
            mec::OccurrenceId(child.occurrence_id.parse().unwrap()),
            Some(mec::OccurrenceId(root.parse().unwrap())),
        )
        .unwrap();
    mec::store_document(&mut source.document, &state).unwrap();
    let mut target = Session::new();
    let before = target.document.clone();
    let error = mec::copy_occurrence_between(&source, &mut target, &root, [0.0; 3]).unwrap_err();
    assert!(error.to_string().contains("assembly copy is not supported"));
    assert_eq!(target.document, before);
    let (source, occurrence, _, _, _, _) = fixture();
    target.current_layout = "Layout1".into();
    let error =
        mec::copy_occurrence_between(&source, &mut target, &occurrence, [0.0; 3]).unwrap_err();
    assert!(error.to_string().contains("model space only"));
    assert_eq!(target.document, before);
}

#[test]
fn semantic_copy_does_not_repair_or_overwrite_an_unknown_marker() {
    use document::objects::{ObjectType, XRecordValue};
    let (mut session, occurrence, reference, _, _, _) = fixture();
    let record = session.document.ensure_xrecord(reference, "OCS_MECHANICAL");
    let Some(ObjectType::XRecord(record)) = session.document.objects.get_mut(&record) else {
        panic!("fixture marker")
    };
    record.entries[0].value = XRecordValue::String("author-created future role".into());
    let before = session.document.clone();
    assert!(mec::copy_occurrence(&mut session, &occurrence, [0.0; 3]).is_err());
    assert_eq!(session.document, before);
}

#[test]
fn semantic_copy_preserves_unknown_fields_in_an_otherwise_recognized_marker() {
    use document::objects::XRecordEntry;
    let (mut source, occurrence, reference, _, _, _) = fixture();
    source
        .document
        .xrecord_mut(reference, "OCS_MECHANICAL")
        .unwrap()
        .entries
        .push(XRecordEntry::string(
            3,
            "author-created future marker field",
        ));
    let source_before = source.document.clone();
    let (mut target, _, _, _, _, _) = fixture();
    let target_before = target.document.clone();
    assert!(mec::copy_occurrence_between(&source, &mut target, &occurrence, [0.0; 3]).is_err());
    assert_eq!(source.document, source_before);
    assert_eq!(target.document, target_before);
    let (clean_source, occurrence, _, _, _, _) = fixture();
    let before = source.document.clone();
    assert!(
        mec::copy_occurrence_between(&clean_source, &mut source, &occurrence, [0.0; 3]).is_err()
    );
    assert_eq!(source.document, before);
}

#[test]
fn semantic_copy_preserves_unknown_fields_within_current_state_schema() {
    for nested in [false, true] {
        let (mut source, occurrence, _, _, _, _) = fixture();
        let mut payload = serde_json::to_value(model(&source)).unwrap();
        if nested {
            payload["definitions"][0]["properties"]["author_created_future_field"] =
                serde_json::json!({"keep": true});
        } else {
            payload["author_created_future_field"] = serde_json::json!({"keep": true});
        }
        overwrite_payload(&mut source, &payload.to_string());
        let source_before = source.document.clone();
        let mut target = Session::new();
        let target_before = target.document.clone();
        assert!(mec::copy_occurrence_between(&source, &mut target, &occurrence, [0.0; 3]).is_err());
        assert_eq!(source.document, source_before);
        assert_eq!(target.document, target_before);
        let (clean_source, occurrence, _, _, _, _) = fixture();
        assert!(
            mec::copy_occurrence_between(&clean_source, &mut source, &occurrence, [0.0; 3])
                .is_err()
        );
        assert_eq!(source.document, source_before);
    }
}

#[test]
fn broken_balloon_composition_is_diagnosed_and_copy_leaves_both_documents_untouched() {
    for damage in [
        "missing_circle",
        "missing_leader",
        "wrong_circle_type",
        "broken_annotation",
    ] {
        let (mut source, occurrence, _, _, _, balloon) = fixture();
        let circle = source
            .document
            .entities()
            .find(|entity| matches!(entity, EntityType::Circle(_)))
            .unwrap()
            .common()
            .handle;
        let leader = source
            .document
            .entities()
            .find(|entity| matches!(entity, EntityType::Leader(_)))
            .unwrap()
            .common()
            .handle;
        match damage {
            "missing_circle" => {
                source.document.remove_entity(circle);
            }
            "missing_leader" => {
                source.document.remove_entity(leader);
            }
            "wrong_circle_type" => {
                let common = source.document.get_entity(circle).unwrap().common().clone();
                let mut replacement = document::entities::Line::default();
                replacement.common = common;
                source
                    .document
                    .replace_entity_arc(circle, Arc::new(EntityType::Line(replacement)))
                    .unwrap();
            }
            "broken_annotation" => {
                let Some(EntityType::Leader(entity)) = source.document.get_entity_mut(leader)
                else {
                    panic!("fixture leader")
                };
                entity.annotation_handle = Handle::NULL;
            }
            _ => unreachable!(),
        }
        let diagnostics = mec::audit(&source).unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|issue| issue.handles.contains(&balloon)),
            "{damage}: {diagnostics:?}"
        );
        let before_source = source.document.clone();
        let mut target = Session::new();
        let before_target = target.document.clone();
        let (result, step) = Step::capture(&mut target, |target| {
            mec::copy_occurrence_between(&source, target, &occurrence, [0.0; 3])
        });
        assert!(result.is_err(), "{damage}");
        assert!(step.entities.is_empty());
        assert_eq!(source.document, before_source);
        assert_eq!(target.document, before_target);
    }
}

fn unprofiled_fixture(units: i16) -> (Session, String) {
    let mut session = Session::new();
    session.document.header.insertion_units = units;
    let handle = line(&mut session);
    let occurrence = mec::reference_part(&mut session, &[handle], input()).unwrap();
    assert!(model(&session).profile.is_none());
    (session, occurrence)
}

#[test]
fn cross_document_copy_never_infers_source_units_from_missing_profile() {
    for source_units in [0, 1] {
        let (source, occurrence) = unprofiled_fixture(source_units);
        let (mut unprofiled_target, _) = unprofiled_fixture(4);
        let before = unprofiled_target.document.clone();
        assert!(mec::copy_occurrence_between(
            &source,
            &mut unprofiled_target,
            &occurrence,
            [0.0; 3]
        )
        .unwrap_err()
        .to_string()
        .contains("source CAD units"));
        assert_eq!(unprofiled_target.document, before);
        let (mut profiled_target, _, _, _, _, _) = fixture();
        let before = profiled_target.document.clone();
        assert!(
            mec::copy_occurrence_between(&source, &mut profiled_target, &occurrence, [0.0; 3])
                .is_err()
        );
        assert_eq!(profiled_target.document, before);
    }
}

#[test]
fn cross_document_copy_accepts_explicit_mm_without_profiles() {
    let (source, occurrence) = unprofiled_fixture(4);
    let (mut target, _) = unprofiled_fixture(4);
    mec::copy_occurrence_between(&source, &mut target, &occurrence, [10.0, 0.0, 0.0]).unwrap();
    assert!(model(&target).profile.is_none());
    assert_eq!(target.document.header.insertion_units, 4);
    assert_eq!(mec::bom(&target).unwrap()[0].quantity, 2);
}

#[test]
fn undefined_destination_units_are_not_changed_when_geometry_already_exists() {
    let (source, occurrence, _, _, _, _) = fixture();
    let mut target = Session::new();
    target.document.header.insertion_units = 0;
    line(&mut target);
    let before = target.document.clone();
    assert!(
        mec::copy_occurrence_between(&source, &mut target, &occurrence, [0.0; 3])
            .unwrap_err()
            .to_string()
            .contains("destination CAD units")
    );
    assert_eq!(target.document, before);
}

#[test]
fn composed_semantic_copy_undo_redo_then_two_dwg_dxf_ac1032_reopens() {
    use document::objects::XRecordValue;
    use document::{Dwg, Dxf, DxfVersion, Format};
    use std::collections::BTreeSet;

    let (mut session, original_id, reference, view, table, balloon) = fixture();
    session.document.version = DxfVersion::AC1032;
    // Geometria não degenerada criada pelo autor: uma vista frontal de 40 mm e
    // uma lateral de 8 mm representam uma ocorrência física. Nenhum conteúdo CAD comercial é usado.
    for (handle, start, end) in [
        (reference, [0.0, 0.0, 0.0], [40.0, 0.0, 0.0]),
        (view, [60.0, 0.0, 0.0], [60.0, 8.0, 0.0]),
    ] {
        let Some(EntityType::Line(line)) = session.document.get_entity_mut(handle) else {
            panic!("author-created reference/view must be LINE")
        };
        line.start = document::types::Vector3::new(start[0], start[1], start[2]);
        line.end = document::types::Vector3::new(end[0], end[1], end[2]);
    }
    let before = session.document.clone();
    let (copied, mut step) = Step::capture(&mut session, |session| {
        mec::copy_occurrence(session, &original_id, [100.0, 20.0, 0.0]).unwrap()
    });
    assert_ne!(copied.occurrence_id, original_id);
    assert_eq!(
        copied.handle_map.len(),
        6,
        "reference, view, TABLE and Text/Circle/Leader"
    );
    for (source, destination) in &copied.handle_map {
        assert_ne!(source, destination);
        assert!(before.get_entity(*source).is_some());
        assert!(before.get_entity(*destination).is_none());
        assert!(
            step.entities
                .iter()
                .any(|(handle, old)| handle == destination && old.is_none()),
            "the real recorder must capture each added entity"
        );
    }
    let after_copy = session.document.clone();
    step.replay(&mut session);
    assert_eq!(
        session.document, before,
        "one undo restores all CAD and semantic state"
    );
    assert_eq!(mec::bom(&session).unwrap()[0].quantity, 1);
    for destination in copied.handle_map.values() {
        assert!(session.document.get_entity(*destination).is_none());
    }
    step.replay(&mut session);
    assert_eq!(
        session.document, after_copy,
        "one redo restores the exact copied document before IO"
    );

    let expected_model = model(&session);
    let copied_id = mec::OccurrenceId(copied.occurrence_id.parse().unwrap());
    let handles: Vec<_> = copied
        .handle_map
        .keys()
        .chain(copied.handle_map.values())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    assert_eq!(handles.len(), 12);
    let assert_composed = |session: &Session| {
        assert_eq!(
            model(session),
            expected_model,
            "domain IDs, bindings and BOM snapshots must survive"
        );
        let state = model(session);
        assert_eq!(state.definitions.len(), 1);
        assert_eq!(state.occurrences.len(), 2);
        assert_eq!(state.views.len(), 2);
        assert_eq!(state.parts_lists.len(), 2);
        assert_eq!(state.balloons.len(), 2);
        assert!(state
            .occurrences
            .iter()
            .all(|occurrence| occurrence.definition_id == state.definitions[0].id));
        let occurrence = state
            .occurrences
            .iter()
            .find(|occurrence| occurrence.id == copied_id)
            .unwrap();
        assert_eq!(
            occurrence.entity_ids,
            vec![copied.handle_map[&reference].value()]
        );
        assert_eq!(
            state
                .views
                .iter()
                .find(|view| view.occurrence_id == copied_id)
                .unwrap()
                .entity_ids,
            vec![copied.handle_map[&view].value()]
        );
        assert_eq!(
            mec::occurrence_for_handle(session, reference).unwrap(),
            original_id
        );
        assert_eq!(
            mec::occurrence_for_handle(session, view).unwrap(),
            original_id
        );
        for handle in [reference, view] {
            assert_eq!(
                mec::occurrence_for_handle(session, copied.handle_map[&handle]).unwrap(),
                copied.occurrence_id
            );
        }
        let bom = mec::bom(session).unwrap();
        assert_eq!(bom.len(), 1);
        assert_eq!(
            bom[0].quantity, 2,
            "two views per occurrence must not increase physical quantity"
        );
        for (handle, length, start) in [
            (reference, 40.0, [0.0, 0.0]),
            (view, 8.0, [60.0, 0.0]),
            (copied.handle_map[&reference], 40.0, [100.0, 20.0]),
            (copied.handle_map[&view], 8.0, [160.0, 20.0]),
        ] {
            let Some(EntityType::Line(line)) = session.document.get_entity(handle) else {
                panic!("reference/view type lost")
            };
            assert_eq!(line.length(), length);
            assert_eq!([line.start.x, line.start.y], start);
        }
        for handle in [table, copied.handle_map[&table]] {
            let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
                panic!("parts-list TABLE lost")
            };
            assert_eq!(table.cell_text(1, 1), Some(input().code.as_str()));
            assert_eq!(table.cell_text(1, 6), Some("2"));
        }
        assert_copied_balloon_links(&before, &session.document, balloon, &copied);
        for text in [balloon, copied.handle_map[&balloon]] {
            let marker = session.document.xrecord(text, "OCS_MECHANICAL").unwrap();
            let component = |code| {
                let entries: Vec<_> = marker
                    .entries
                    .iter()
                    .filter(|entry| entry.code == code)
                    .collect();
                assert_eq!(entries.len(), 1);
                let XRecordValue::Handle(handle) = entries[0].value else {
                    panic!("component inventory must remain typed")
                };
                handle
            };
            assert!(matches!(
                session.document.get_entity(component(340)),
                Some(EntityType::Circle(_))
            ));
            assert!(
                matches!(session.document.get_entity(component(341)), Some(EntityType::Leader(leader)) if leader.annotation_handle == text)
            );
        }
        assert!(mec::audit(session).unwrap().is_empty());
    };
    assert_composed(&session);
    let expected = codec_fixture::snapshot(&session.document, &handles);
    codec_fixture::retain(
        "composed-ac1032-after-redo-expected.json",
        &serde_json::to_vec_pretty(&expected).unwrap(),
    );
    let identity_map: Vec<_> = copied.handle_map.iter().map(|(source, destination)| serde_json::json!({"source":source.value(), "copy":destination.value()})).collect();
    codec_fixture::retain("composed-ac1032-handle-map.json", &serde_json::to_vec_pretty(&serde_json::json!({"original_occurrence":original_id,"copied_occurrence":copied.occurrence_id,"map":identity_map})).unwrap());

    // Um documento que evolui após o refazer: DWG -> DXF -> DWG -> DXF. Cada
    // codec é gravado e reaberto duas vezes. A invalidação do cache força a codificação real.
    for (name, pass, format) in [
        ("dwg", 1, &Dwg as &dyn Format),
        ("dxf", 1, &Dxf),
        ("dwg", 2, &Dwg),
        ("dxf", 2, &Dxf),
    ] {
        codec_fixture::clear_entity_cache(&mut session.document);
        let (bytes, losses) = format
            .write(&session.document)
            .unwrap_or_else(|error| panic!("composed {name} pass{pass} write: {error}"));
        codec_fixture::retain(&format!("composed-ac1032-{name}-pass{pass}.{name}"), &bytes);
        assert!(
            losses.is_empty(),
            "composed {name} pass{pass} write losses: {losses:?}"
        );
        let (reopened, losses) = format
            .read(&bytes)
            .unwrap_or_else(|error| panic!("composed {name} pass{pass} reopen: {error}"));
        codec_fixture::retain(
            &format!("composed-ac1032-{name}-pass{pass}-decoded.json"),
            &serde_json::to_vec_pretty(&reopened).unwrap(),
        );
        assert!(
            losses.is_empty(),
            "composed {name} pass{pass} read losses: {losses:?}"
        );
        assert_eq!(reopened.version, DxfVersion::AC1032);
        session.document = reopened;
        assert_composed(&session);
        let actual = codec_fixture::snapshot(&session.document, &handles);
        codec_fixture::retain(
            &format!("composed-ac1032-{name}-pass{pass}-semantic.json"),
            &serde_json::to_vec_pretty(&actual).unwrap(),
        );
        assert_eq!(
            actual, expected,
            "composed {name} pass{pass}: payload/ID/handle/geometry/marker mismatch"
        );
        println!("F0 COMPOSED {name} pass={pass} AC1032 bytes={} definitions=1 occurrences=2 views=2 tables=2 balloons=2 quantity=2 handles=12 map=6 inventory340341=exact leader_link=exact undo_redo=one_step semantic=exact", bytes.len());
    }
}

#[test]
fn current_state_integer_spelling_of_float_fields_is_read_without_normalizing_payload() {
    let (mut session,_,_,_,_,_)=fixture();
    let mut payload=serde_json::to_value(model(&session)).unwrap();
    payload["profile"]["text_height"]=serde_json::json!(2);
    payload["profile"]["arrow_size"]=serde_json::json!(3);
    let text=format!(" \n{}\n ",serde_json::to_string_pretty(&payload).unwrap());
    overwrite_payload(&mut session,&text);
    let before=session.document.clone();let next=session.document.next_handle();
    let loaded=mec::load_document(&session.document).unwrap();
    let mec::LoadedDocument::Known(model)=loaded else {panic!("known keys with integer f64 spelling are supported");};
    assert_eq!(model.profile.as_ref().unwrap().text_height,2.0);
    assert_eq!(model.profile.as_ref().unwrap().arrow_size,3.0);
    assert_eq!(session.document,before);assert_eq!(session.document.next_handle(),next);
}
