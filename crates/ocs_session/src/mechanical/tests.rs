use super::*;
use document::entities::Line;
use document::objects::XRecordEntry;

fn line(session: &mut Session) -> Handle {
    session
        .document
        .add_entity(EntityType::Line(Line::new()))
        .unwrap()
}
fn input(code: &str) -> PartInput {
    PartInput {
        code: code.into(),
        description: "Peça çã".into(),
        material: "Steel".into(),
        ..Default::default()
    }
}
fn model(session: &Session) -> MechanicalDocument {
    storage::known(&session.document).unwrap()
}
fn payload(session: &mut Session, text: String) {
    let handle = storage::record_handle(&session.document).unwrap().unwrap();
    let Some(ObjectType::XRecord(record)) = session.document.objects.get_mut(&handle) else {
        panic!()
    };
    record.entries = vec![XRecordEntry::string(1, text)];
}
fn part(session: &mut Session, code: &str) -> (String, Handle) {
    let handle = line(session);
    let id = reference_part(session, &[handle], input(code)).unwrap();
    (id, handle)
}

#[test]
fn profile_is_idempotent_and_preserves_existing_geometry_and_resources() {
    let mut session = Session::new();
    let handle = line(&mut session);
    let before = session.document.get_entity(handle).unwrap().clone();
    assert!(apply_metric_profile(&mut session).unwrap());
    let first = session.document.clone();
    assert!(!apply_metric_profile(&mut session).unwrap());
    assert!(session.document == first);
    assert!(session.document.get_entity(handle) == Some(&before));
    assert_eq!(session.document.header.insertion_units, 4);
    assert!(session.document.text_styles.contains("OCM_METRIC_1"));
    assert!(session.document.dim_styles.contains("OCM_METRIC_1"));
}

#[test]
fn profile_refuses_other_units_and_unknown_revision_without_mutation() {
    let mut session = Session::new();
    session.document.header.insertion_units = 1;
    let before = session.document.clone();
    assert!(apply_metric_profile(&mut session).is_err());
    assert!(session.document == before);
    session.document.header.insertion_units = 0;
    apply_metric_profile(&mut session).unwrap();
    let mut state = model(&session);
    state.profile.as_mut().unwrap().revision = "future".into();
    store_document(&mut session.document, &state).unwrap();
    let before = session.document.clone();
    assert!(apply_metric_profile(&mut session).is_err());
    assert!(session.document == before);
}

#[test]
fn references_views_and_extra_balloons_do_not_double_count() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (a, handle) = part(&mut session, "A");
    let second = line(&mut session);
    add_view(&mut session, &a, &[second]).unwrap();
    assert_eq!(occurrence_for_handle(&session, second).unwrap(), a);
    assert_eq!(part_input_for_handle(&session, second).unwrap(), input("A"));
    assert_eq!(part_inputs_by_handle(&session).unwrap().len(), 2);
    create_balloon(&mut session, &a, [0.; 3], [5., 5., 0.]).unwrap();
    create_balloon(&mut session, &a, [0.; 3], [10., 5., 0.]).unwrap();
    assert_eq!(bom(&session).unwrap()[0].quantity, 1);
    part(&mut session, "A");
    assert_eq!(bom(&session).unwrap()[0].quantity, 2);
    assert!(reference_part(&mut session, &[handle], input("A")).is_err());
    assert!(audit(&session).unwrap().is_empty());
}

#[test]
fn table_update_preserves_handles_width_position_styles_headers_and_row_identity() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (a, _) = part(&mut session, "A");
    let (b, _) = part(&mut session, "B");
    let table_handle = create_parts_list(&mut session, [20., 30., 0.]).unwrap();
    let root=session.document.header.named_objects_dict_handle;
    let Some(ObjectType::Dictionary(dictionary))=session.document.objects.get(&root) else {panic!()};
    let owner=dictionary.get("ACAD_TABLESTYLE").unwrap();
    let mut chosen=document::objects::TableStyle::new("MEC_CUSTOM_PRESERVED");
    chosen.handle=session.document.allocate_handle();chosen.owner_handle=owner;
    let chosen_style=chosen.handle;
    session.document.objects.insert(chosen_style,ObjectType::TableStyle(Box::new(chosen)));
    let Some(ObjectType::Dictionary(dictionary))=session.document.objects.get_mut(&owner) else {panic!()};
    dictionary.entries.push(("MEC_CUSTOM_PRESERVED".into(),chosen_style));

    let Some(EntityType::Table(table)) = session.document.get_entity_mut(table_handle) else {
        panic!()
    };
    table.set_column_width(2, 91.0);
    table.insertion_point = Vector3::new(70., 80., 0.);
    table.table_style_handle = Some(chosen_style);
    table.set_cell_text(0, 0, "Número personalizado");
    table.rows[1].height = 17.0;
    table.rows[2].height = 23.0;
    // Fixa B à frente de A, preservando a formatação ligada a cada chave da BOM.
    set_item_number(&mut session, &a, Some(12)).unwrap();
    set_item_number(&mut session, &b, Some(8)).unwrap();
    update(&mut session).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(table_handle) else {
        panic!()
    };
    assert_eq!(table.columns[2].width, 91.0);
    assert_eq!(table.insertion_point, Vector3::new(70., 80., 0.));
    assert_eq!(table.table_style_handle, Some(chosen_style));
    assert_eq!(table.cell_text(0, 0), Some("Número personalizado"));
    assert_eq!(table.cell_text(1, 1), Some("B"));
    assert_eq!(table.rows[1].height, 23.0);
    assert_eq!(table.rows[2].height, 17.0);
    assert!(audit(&session).unwrap().is_empty());
}

#[test]
fn unchanged_bom_preserves_the_entire_table_and_its_existing_picture() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (occurrence, _) = part(&mut session, "A");
    let handle = create_parts_list(&mut session, [20., 30., 0.]).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    // Uma imagem importada e a geometria de linha criada pelo autor precisam
    // sobreviver a uma atualização que não muda nenhum valor da BOM. Não a
    // regenere com outro resolvedor de estilo só porque OCMUPDATE foi pedido.
    table.block_record_handle = Some(Handle::new(242));
    table.block_name = "*T2".into();
    table.rows[0].height = 9.166666507720947;
    table.rows[1].height = 17.;
    table.columns[2].width = 91.;
    let before = session.document.get_entity(handle).unwrap().clone();
    update(&mut session).unwrap();
    assert_eq!(session.document.get_entity(handle), Some(&before));

    // Valores iguais também ficam intocados durante uma edição de anotação não relacionada.
    create_balloon(&mut session, &occurrence, [0.; 3], [5., 5., 0.]).unwrap();
    update(&mut session).unwrap();
    assert_eq!(session.document.get_entity(handle), Some(&before));
}

#[test]
fn changed_bom_invalidates_picture_but_preserves_authorial_table_styles_and_geometry() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (occurrence, _) = part(&mut session, "A");
    let handle = create_parts_list(&mut session, [20., 30., 0.]).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    table.block_record_handle = Some(Handle::new(242));
    table.block_name = "*T2".into();
    table.rows[0].height = 9.166666507720947;
    table.rows[1].height = 17.;
    table.columns[2].width = 91.;
    let before = table.clone();
    set_item_number(&mut session, &occurrence, Some(12)).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert_eq!(table.cell_text(1, 0), Some("12"));
    assert_eq!(table.block_record_handle, None);
    assert!(table.block_name.is_empty());
    assert_eq!(table.base_style, before.base_style);
    assert_eq!(table.columns, before.columns);
    assert_eq!(table.rows[0], before.rows[0]);
    assert_eq!(table.rows[1].height, before.rows[1].height);
    assert_eq!(table.rows[1].style, before.rows[1].style);
    for column in 1..7 {
        assert_eq!(table.rows[1].cells[column], before.rows[1].cells[column]);
    }
}

/// Mede a geometria real de glifos na GPU de uma célula de texto comum. As
/// outras células são esvaziadas só neste clone de diagnóstico, mantendo
/// intactos os estilos efetivos de tabela/linha/coluna/célula do alvo, a
/// largura de quebra e a posição.
fn assert_table_cell_glyphs_fit(session: &Session, handle: Handle, row: usize, column: usize) {
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    let label = table.cell_text(row, column).unwrap().to_owned();
    let left =
        table.insertion_point.x + table.columns[..column].iter().map(|c| c.width).sum::<f64>();
    let right = left + table.columns[column].width;
    let top = table.insertion_point.y - table.rows[..row].iter().map(|r| r.height).sum::<f64>();
    let bottom = top - table.rows[row].height;
    let mut isolated = table.clone();
    for (ri, cells) in isolated.rows.iter_mut().enumerate() {
        for (ci, cell) in cells.cells.iter_mut().enumerate() {
            if (ri, ci) != (row, column) {
                cell.contents.clear();
            }
        }
    }
    let wires = ocs_model::entities::table::tessellate_table(
        &isolated,
        &session.document,
        false,
        [1.; 4],
        1.,
        1.,
        false,
    );
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let mut count = 0;
    let mut runs = Vec::new();
    for wire in &wires {
        for vertex in &wire.text_verts {
            for axis in 0..2 {
                let coordinate = f64::from(vertex.pos[axis]) + f64::from(vertex.pos_low[axis]);
                low[axis] = low[axis].min(coordinate);
                high[axis] = high[axis].max(coordinate);
            }
            count += 1;
        }
        for run in &wire.searchable_text {
            runs.push((run.text.clone(), run.origin, run.height, run.font.clone()));
        }
    }
    assert!(count > 0, "no glyph vertices for {label:?}");
    let clearance = [
        low[0] - left,
        right - high[0],
        top - high[1],
        low[1] - bottom,
    ];
    println!("TABLE_LAYOUT row={row} column={column} text={label:?} cell=[{left},{bottom},{right},{top}] glyphs={low:?}..{high:?} quad_clearance_left_right_top_bottom={clearance:?} runs={runs:?}");
    let epsilon = 1e-4;
    assert!(
        low[0] >= left - epsilon
            && high[0] <= right + epsilon
            && low[1] >= bottom - epsilon
            && high[1] <= top + epsilon,
        "cell ({row},{column}) {label:?} overflows: glyphs={low:?}..{high:?}, cell=[{left},{bottom},{right},{top}]"
    );
    // O ajustador usa a altura da linha mais as mesmas margens efetivas
    // superior/inferior do layout. Isso é diferente da folga medida do quad
    // do atlas: sua margem interna transparente (padding) não é contorno de tinta nem margem de desenho.
    let before = table.clone();
    let needed = ocs_model::entities::table::minimum_row_heights(table, &session.document);
    assert_eq!(table, &before);
    assert!(table.rows[row].height + 1e-9 >= needed[row]);
}

fn described_part(session: &mut Session, code: &str, description: &str) {
    let handle = line(session);
    let mut properties = input(code);
    properties.description = description.into();
    reference_part(session, &[handle], properties).unwrap();
}

#[test]
fn new_parts_list_wrapped_descriptions_fit_their_cells_at_metric_text_height() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    described_part(&mut session, "CH-001", "Chapa de aço");
    described_part(&mut session, "PN-001", "Pino de ensaio");
    let handle = create_parts_list(&mut session, [0.; 3]).unwrap();
    for row in 1..=2 {
        assert_table_cell_glyphs_fit(&session, handle, row, 2);
    }
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert!(table.columns.iter().all(|c| c.width == 25.));
    assert_eq!(table.base_style.as_ref().unwrap().text_height, 2.5);
}

#[test]
fn newly_added_parts_list_row_fits_without_resizing_an_existing_custom_row() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    described_part(&mut session, "A", "Curta");
    let handle = create_parts_list(&mut session, [0.; 3]).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    table.rows[1].height = 4.;
    let authored = table.rows[1].clone();
    described_part(&mut session, "B", "Pino de ensaio");
    update(&mut session).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert_eq!(table.rows[1], authored);
    assert!(table.columns.iter().all(|c| c.width == 25.));
    assert_table_cell_glyphs_fit(&session, handle, 2, 2);
}

#[test]
fn new_row_height_growth_invalidates_picture_when_projection_values_are_identical() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    described_part(&mut session, "CH-001", "Chapa de aço");
    let handle = create_parts_list(&mut session, [0.; 3]).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    table.rows[1].height = 6.;
    table.block_record_handle = Some(Handle::new(242));
    table.block_name = "*T2".into();
    let before = table.clone();
    let mut state = model(&session);
    state.parts_lists[0].rows.clear();
    store_document(&mut session.document, &state).unwrap();

    // Um instantâneo vazio desatualizado pode marcar a linha como nova mesmo
    // quando os valores atuais e a formatação padrão já são exatamente a projeção.
    let mut projected = before.clone();
    let fresh = write_table(&mut projected, &state.try_bom().unwrap(), &[]).fresh;
    assert_eq!(fresh, vec![1]);
    assert_eq!(projected, before);

    update(&mut session).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert!(table.rows[1].height > 6.);
    assert_eq!(table.block_record_handle, None);
    assert!(table.block_name.is_empty());
    assert_eq!(table.rows[0], before.rows[0]);
    assert_eq!(table.base_style, before.base_style);
    assert_eq!(table.columns, before.columns);
    assert_table_cell_glyphs_fit(&session, handle, 1, 2);

    let mut fitted = table.clone();
    fitted.block_record_handle = Some(Handle::new(242));
    fitted.block_name = "*T2".into();
    let unchanged = fitted.clone();
    assert!(!fit_new_table_rows(&mut fitted, &session.document, &[1]));
    assert_eq!(fitted, unchanged);
    let before = session.document.get_entity(handle).unwrap().clone();
    update(&mut session).unwrap();
    assert_eq!(session.document.get_entity(handle), Some(&before));
}

#[test]
fn balloon_tracks_selected_physical_anchor_across_split_merge_and_renumber() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    part(&mut session, "A");
    let (b, _) = part(&mut session, "A");
    let handle = create_balloon(&mut session, &b, [0.; 3], [8., 8., 0.]).unwrap();
    let table = create_parts_list(&mut session, [20.; 3]).unwrap();
    let balloon_id = model(&session).balloons[0].id;
    let original = session.document.get_entity(handle).unwrap().clone();
    edit_part(&mut session, &b, input("B")).unwrap();
    let state = model(&session);
    assert_eq!(state.balloons[0].occurrence_id.0.to_string(), b);
    assert_eq!(state.balloons[0].item_key.code, "B");
    assert_eq!(state.balloons[0].id, balloon_id);
    set_item_number(&mut session, &b, Some(9)).unwrap();
    renumber(&mut session).unwrap();
    let Some(EntityType::Text(text)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert_eq!(text.value, "9");
    let EntityType::Text(old) = original else {
        panic!()
    };
    assert_eq!(text.insertion_point, old.insertion_point);
    assert_eq!(text.style, old.style);
    set_item_number(&mut session, &b, None).unwrap();
    edit_part(&mut session, &b, input("A")).unwrap();
    renumber(&mut session).unwrap();
    assert_eq!(bom(&session).unwrap()[0].quantity, 2);
    assert!(session.document.get_entity(table).is_some());
    assert!(audit(&session).unwrap().is_empty());
    session.document.remove_entity(handle);
    assert_eq!(bom(&session).unwrap()[0].quantity, 2);
    assert!(audit(&session)
        .unwrap()
        .iter()
        .any(|d| d.code == "MEC_ORPHAN_REFERENCE" && d.handles.contains(&handle)));
}

#[test]
fn fixed_number_collision_is_atomic_and_release_preserves_item() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (a, _) = part(&mut session, "A");
    let (b, _) = part(&mut session, "B");
    create_parts_list(&mut session, [0.; 3]).unwrap();
    create_balloon(&mut session, &b, [0.; 3], [8.; 3]).unwrap();
    set_item_number(&mut session, &a, Some(7)).unwrap();
    let before = session.document.clone();
    assert!(set_item_number(&mut session, &b, Some(7)).is_err());
    assert!(session.document == before);
    assert!(set_item_number(&mut session, &b, Some(0)).is_err());
    assert!(session.document == before);
    set_item_number(&mut session, &a, None).unwrap();
    renumber(&mut session).unwrap();
    assert!(bom(&session).unwrap().iter().all(|r| r.item_number < 7));
}

#[test]
fn model_reconstruction_is_per_document_and_survives_serde_document_snapshot() {
    let mut session = Session::new();
    let (id, handle) = part(&mut session, "Á-1");
    let bytes = serde_json::to_vec(&session.document).unwrap();
    let mut loaded = Session::new();
    loaded.document = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(occurrence_for_handle(&loaded, handle).unwrap(), id);
    assert_eq!(bom(&loaded).unwrap()[0].code, "Á-1");
    assert!(bom(&Session::new()).unwrap().is_empty());
}

#[test]
fn corrupt_json_and_future_schema_are_preserved_on_every_write() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    for text in [
        "{bad".to_owned(),
        "{\"schema_version\":99,\"future\":{\"secret\":\"preserve çã\"}}".to_owned(),
    ] {
        payload(&mut session, text.clone());
        let before = session.document.clone();
        assert!(update(&mut session).is_err());
        assert!(apply_metric_profile(&mut session).is_err());
        assert!(store_document(&mut session.document, &MechanicalDocument::default()).is_err());
        assert!(session.document == before);
        if text.contains("99") {
            assert!(
                matches!(load_document(&session.document).unwrap(), LoadedDocument::Unknown { schema_version: 99, payload } if payload == text)
            );
        }
    }
}

#[test]
fn invalid_numbers_duplicate_ids_and_corrupt_previous_state_cannot_be_overwritten() {
    let mut session = Session::new();
    part(&mut session, "A");
    part(&mut session, "B");
    let good = model(&session);
    for collision in [false, true] {
        let mut broken = good.clone();
        broken.bom.item_numbers[0].item_number = if collision {
            broken.bom.item_numbers[1].item_number
        } else {
            0
        };
        let before = session.document.clone();
        assert!(store_document(&mut session.document, &broken).is_err());
        assert!(session.document == before);
    }
    let mut broken = good.clone();
    broken.definitions.push(broken.definitions[0].clone());
    payload(&mut session, serde_json::to_string(&broken).unwrap());
    let before = session.document.clone();
    assert!(store_document(&mut session.document, &good).is_err());
    assert!(update(&mut session).is_err());
    assert!(session.document == before);
    assert!(audit(&session)
        .unwrap()
        .iter()
        .any(|d| d.code == "MEC_DUPLICATE_ID"));
}

#[test]
fn audit_locates_missing_codes_orphans_and_modified_cad_lists() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (_, handle) = part(&mut session, "");
    let table = create_parts_list(&mut session, [0.; 3]).unwrap();
    let Some(EntityType::Table(t)) = session.document.get_entity_mut(table) else {
        panic!()
    };
    t.set_cell_text(1, 6, "999");
    let diagnostics = audit(&session).unwrap();
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "MEC_MISSING_CODE" && d.handles.contains(&handle)));
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "MEC_STALE_PARTS_LIST" && d.handles.contains(&table)));
    session.document.remove_entity(handle);
    assert!(audit(&session)
        .unwrap()
        .iter()
        .any(|d| d.code == "MEC_ORPHAN_REFERENCE" && d.handles.contains(&handle)));
}

#[test]
fn graphical_insertions_require_metric_profile_units_and_resources_atomically() {
    let mut session = Session::new();
    let (id, _) = part(&mut session, "A");
    let before = session.document.clone();
    assert!(create_parts_list(&mut session, [0.; 3]).is_err());
    assert!(create_balloon(&mut session, &id, [0.; 3], [8.; 3]).is_err());
    assert!(session.document == before);
    session.document.header.insertion_units = 1;
    let before = session.document.clone();
    assert!(create_balloon(&mut session, &id, [0.; 3], [8.; 3]).is_err());
    assert!(session.document == before);
    session.document.header.insertion_units = 0;
    apply_metric_profile(&mut session).unwrap();
    session.document.header.insertion_units = 1;
    let before = session.document.clone();
    assert!(create_parts_list(&mut session, [0.; 3]).is_err());
    assert!(create_balloon(&mut session, &id, [0.; 3], [8.; 3]).is_err());
    assert!(session.document == before);
    assert!(audit(&session)
        .unwrap()
        .iter()
        .any(|d| d.code == "MEC_INVALID_UNITS"));
}

#[test]
fn table_key_edits_follow_physical_identity_without_stealing_another_rows_format() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (a, _) = part(&mut session, "A");
    part(&mut session, "B");
    let handle = create_parts_list(&mut session, [0.; 3]).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    table.rows[1].height = 17.;
    table.rows[2].height = 23.;
    table.rows[1].cells[1].contents[0].text_height = 3.7;
    table.rows[2].cells[1].contents[0].text_height = 4.8;
    table.rows[1].cells[1].contents[0].format_property_flags =
        CellStylePropertyFlags::TEXT_HEIGHT.bits() as i32;
    table.rows[2].cells[1].contents[0].format_property_flags =
        CellStylePropertyFlags::TEXT_HEIGHT.bits() as i32;
    for properties in [
        input("C"),
        PartInput {
            material: "Brass".into(),
            ..input("C")
        },
        PartInput {
            variant: "V2".into(),
            ..input("C")
        },
    ] {
        edit_part(&mut session, &a, properties).unwrap();
        let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
            panic!()
        };
        let b = (1..table.row_count())
            .find(|i| table.cell_text(*i, 1) == Some("B"))
            .unwrap();
        let c = (1..table.row_count())
            .find(|i| table.cell_text(*i, 1) == Some("C"))
            .unwrap();
        assert_eq!(table.rows[b].height, 23.);
        assert_eq!(table.rows[c].height, 17.);
        assert_eq!(table.rows[b].cells[1].contents[0].text_height, 4.8);
        assert_eq!(table.rows[c].cells[1].contents[0].text_height, 3.7);
    }
}

#[test]
fn split_merge_table_policy_preserves_lowest_physical_contributor() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (a, _) = part(&mut session, "A");
    let (b, _) = part(&mut session, "A");
    let handle = create_parts_list(&mut session, [0.; 3]).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    table.rows[1].height = 17.;
    edit_part(&mut session, &b, input("B")).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert_eq!(table.rows[1].height, 17.);
    assert_eq!(table.rows[2].height, 6.);
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    table.rows[2].height = 23.;
    edit_part(&mut session, &a, input("B")).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert_eq!(table.row_count(), 2);
    assert_eq!(table.rows[1].height, 17.);
}

#[test]
fn new_table_and_new_rows_resolve_metric_text_and_keep_translated_custom_headers() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    part(&mut session, "A");
    let handle = create_parts_list_with_headers(
        &mut session,
        [0.; 3],
        [
            "Item",
            "Código",
            "Descrição",
            "Material",
            "Revisão",
            "Variante",
            "Quantidade",
        ]
        .map(str::to_owned),
    )
    .unwrap();
    part(&mut session, "B");
    update(&mut session).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert_eq!(table.cell_text(0, 1), Some("Código"));
    let style = table.base_style.as_ref().unwrap();
    assert_eq!(style.text_style_name, "OCM_METRIC_1");
    assert_eq!(
        style.text_style_handle,
        session
            .document
            .text_styles
            .get("OCM_METRIC_1")
            .map(|s| s.handle)
    );
    for row in &table.rows {
        assert_eq!(row.height, 6.);
        let cell = &row.cells[1];
        let content = &cell.contents[0];
        assert_eq!(
            ocs_model::entities::table::cell_text_height(table, row, 1, cell, content, None),
            Some(2.5)
        );
    }
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    table.set_cell_text(0, 1, "Meu cabeçalho");
    update(&mut session).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity(handle) else {
        panic!()
    };
    assert_eq!(table.cell_text(0, 1), Some("Meu cabeçalho"));
}

#[test]
fn missing_or_invalid_balloon_components_are_located_without_changing_bom() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (id, _) = part(&mut session, "A");
    let text = create_balloon(&mut session, &id, [0.; 3], [8.; 3]).unwrap();
    let refs: Vec<_> = session
        .document
        .xrecord(text, storage::DICTIONARY)
        .unwrap()
        .entries
        .iter()
        .filter_map(|e| e.value.as_handle())
        .collect();
    assert_eq!(refs.len(), 2);
    let valid_composite = session.document.clone();
    for component in &refs {
        session.document = valid_composite.clone();
        let before = session.document.clone();
        session.document.remove_entity(*component);
        assert!(audit(&session)
            .unwrap()
            .iter()
            .any(|d| d.code == "MEC_ORPHAN_REFERENCE"
                && d.handles.contains(&text)
                && d.handles.contains(component)));
        assert_eq!(bom(&session).unwrap()[0].quantity, 1);
        session.document = before;
        let mut wrong_type = Line::new();
        wrong_type.common.handle = *component;
        session.document.replace_entity_arc(
            *component,
            std::sync::Arc::new(EntityType::Line(wrong_type)),
        );
        assert!(audit(&session)
            .unwrap()
            .iter()
            .any(|d| d.code == "MEC_ORPHAN_REFERENCE" && d.handles.contains(&text)));
    }
    // Restaura o composto válido para o caso da linha de chamada desconectada.
    session.document = valid_composite;
    let leader = refs[1];
    let Some(EntityType::Leader(detached)) = session.document.get_entity_mut(leader) else {
        panic!()
    };
    detached.annotation_handle = Handle::NULL;
    assert!(audit(&session)
        .unwrap()
        .iter()
        .any(|d| d.code == "MEC_ORPHAN_REFERENCE" && d.handles.contains(&leader)));
    assert_eq!(bom(&session).unwrap()[0].quantity, 1);
}

#[test]
fn conflicting_imported_entity_owners_reject_store_and_edits_without_mutation() {
    let mut session = Session::new();
    let (id, handle) = part(&mut session, "A");
    let mut broken = model(&session);
    let mut conflicting = broken.occurrences[0].clone();
    conflicting.id = OccurrenceId(9);
    broken.occurrences.push(conflicting);
    let before = session.document.clone();
    assert!(store_document(&mut session.document, &broken).is_err());
    assert!(session.document == before);
    payload(&mut session, serde_json::to_string(&broken).unwrap());
    stamp(&mut session.document, handle, "occurrence", 9).unwrap();
    let before = session.document.clone();
    assert!(update(&mut session).is_err());
    assert!(edit_part(&mut session, &id, input("B")).is_err());
    assert!(session.document == before);
    assert!(audit(&session)
        .unwrap()
        .iter()
        .any(|d| d.code == "MEC_CONFLICTING_ENTITY_BINDING" && d.handles.contains(&handle)));
}

#[test]
fn late_staged_failure_does_not_touch_live_document_or_history_recorder() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    part(&mut session, "A");
    let first = create_parts_list(&mut session, [0.; 3]).unwrap();
    let second = create_parts_list(&mut session, [20.; 3]).unwrap();
    let Some(EntityType::Table(table)) = session.document.get_entity_mut(first) else {
        panic!()
    };
    table.set_cell_text(1, 1, "stale");
    let mut line = Line::new();
    line.common.handle = second;
    session
        .document
        .replace_entity_arc(second, std::sync::Arc::new(EntityType::Line(line)));
    let before = session.document.clone();
    let structure = session.document.snapshot_structure();
    let recorder = session.document.begin_entity_change_recording();
    assert!(update(&mut session).is_err());
    assert!(session.document == before);
    assert!(session.document.snapshot_structure() == structure);
    assert!(recorder.take_before_images().is_empty());
    session.document.end_entity_change_recording();
}

#[test]
fn missing_profile_resources_and_measurement_divergence_reject_graphics_atomically() {
    let mut session = Session::new();
    apply_metric_profile(&mut session).unwrap();
    let (id, _) = part(&mut session, "A");
    let good = session.document.clone();
    for case in 0..4 {
        session.document = good.clone();
        match case {
            0 => {
                session.document.text_styles.remove("OCM_METRIC_1");
            }
            1 => {
                session.document.dim_styles.remove("OCM_METRIC_1");
            }
            2 => {
                session.document.layers.remove("OCM_BALLOON");
            }
            _ => session.document.header.measurement = 0,
        }
        let before = session.document.clone();
        assert!(create_balloon(&mut session, &id, [0.; 3], [8.; 3]).is_err());
        assert!(create_parts_list(&mut session, [0.; 3]).is_err());
        assert!(session.document == before);
    }
}

fn placement_cache(session: &mut Session, h: Handle) {
    let Some(EntityType::Table(t)) = session.document.get_entity_mut(h) else {
        panic!()
    };
    t.block_record_handle = Some(Handle::new(0x7ffff));
    let center = Vector3::new(t.columns[1].width * 0.5, -t.rows[1].height * 0.5, 0.0);
    t.rows[1].cells[1].contents[0].geometry =
        Some(document::entities::table::CellContentGeometry {
            distance_to_top_left: Vector3::ZERO,
            distance_to_center: center,
            width: 5.0,
            height: 2.5,
            outer_width: 6.0,
            outer_height: 3.0,
            flags: 0,
        });
}
#[test]
fn mechanical_placement_is_staged_and_late_refusal_keeps_live_document_and_recorder() {
    let mut s = Session::new();
    apply_metric_profile(&mut s).unwrap();
    let (id, _) = part(&mut s, "A");
    let a = create_parts_list(&mut s, [0.; 3]).unwrap();
    let b = create_parts_list(&mut s, [20.; 3]).unwrap();
    placement_cache(&mut s, a);
    placement_cache(&mut s, b);
    let Some(EntityType::Table(t)) = s.document.get_entity_mut(b) else {
        panic!()
    };
    t.horizontal_direction = Vector3::new(0.0, 1.0, 0.0);
    let saved = s.document.clone();
    let structure = s.document.snapshot_structure();
    let dirty = s.layer_table_dirty;
    let recorder = s.document.begin_entity_change_recording();
    let err = set_item_number(&mut s, &id, Some(12345)).unwrap_err();
    assert!(err.to_string().contains("unrotated XY"));
    assert_eq!(s.document, saved);
    assert_eq!(s.document.snapshot_structure(), structure);
    assert_eq!(s.layer_table_dirty, dirty);
    assert!(recorder.take_before_images().is_empty());
    s.document.end_entity_change_recording();
    // A TABLE sem suporte não mudou; a atualização é uma não operação real e
    // não pode ser recusada nem criar um registro NOD derivado.
    update(&mut s).unwrap();
    assert_eq!(s.document, saved);
}
#[test]
fn mechanical_staged_sidecar_survives_snapshot_and_noop_does_not_register_again() {
    let mut s = Session::new();
    apply_metric_profile(&mut s).unwrap();
    let (id, _) = part(&mut s, "A");
    let h = create_parts_list(&mut s, [0.; 3]).unwrap();
    placement_cache(&mut s, h);
    set_item_number(&mut s, &id, Some(12345)).unwrap();
    let Some(EntityType::Table(t)) = s.document.get_entity(h) else {
        panic!()
    };
    let anchor =
        ocs_model::entities::table::picture::preserved_cell_anchor(&s.document, t, 1, 1, 0);
    assert!(anchor.is_some());
    let saved = s.document.clone();
    update(&mut s).unwrap();
    assert_eq!(s.document, saved);
    let bytes = serde_json::to_vec(&s.document).unwrap();
    let loaded: Document = serde_json::from_slice(&bytes).unwrap();
    let Some(EntityType::Table(t)) = loaded.get_entity(h) else {
        panic!()
    };
    assert_eq!(
        ocs_model::entities::table::picture::preserved_cell_anchor(&loaded, t, 1, 1, 0),
        anchor
    );
}
#[test]
fn mechanical_copy_does_not_transport_source_placement_or_touch_source_table() {
    let mut s = Session::new();
    apply_metric_profile(&mut s).unwrap();
    let (id, _) = part(&mut s, "A");
    let old = create_parts_list(&mut s, [0.; 3]).unwrap();
    placement_cache(&mut s, old);
    set_item_number(&mut s, &id, Some(12)).unwrap();
    let source = s.document.clone();
    let mut target = Session::new();
    apply_metric_profile(&mut target).unwrap();
    part(&mut target, "B");
    let existing = create_parts_list(&mut target, [0.; 3]).unwrap();
    placement_cache(&mut target, existing);
    let Some(EntityType::Table(t)) = target.document.get_entity_mut(existing) else {
        panic!()
    };
    t.rows[1].style_id = 3;
    let original = target.document.get_entity(existing).unwrap().clone();
    let copied = copy_occurrence_between(&s, &mut target, &id, [100., 50., 0.]).unwrap();
    let new = copied.handle_map[&old];
    assert_ne!(old, new);
    assert_ne!(existing, new);
    let Some(EntityType::Table(t)) = target.document.get_entity(new) else {
        panic!()
    };
    for row in 0..t.rows.len() {
        assert!(ocs_model::entities::table::picture::preserved_cell_anchor(
            &target.document,
            t,
            row,
            1,
            0
        )
        .is_none());
    }
    assert_eq!(
        s.document, source,
        "cross-document source must remain entirely intact"
    );
    let EntityType::Table(before) = original else {
        panic!()
    };
    let Some(EntityType::Table(after)) = target.document.get_entity(existing) else {
        panic!()
    };
    assert_eq!(before.columns, after.columns);
    assert_eq!(before.base_style, after.base_style);
    let row = (1..after.rows.len())
        .find(|r| after.cell_text(*r, 1) == Some("B"))
        .unwrap();
    assert_eq!(
        ocs_model::entities::table::picture::preserved_cell_anchor(
            &target.document,
            after,
            row,
            1,
            0
        ),
        Some(Vector3::new(
            after.columns[1].width * 0.5,
            -after.rows[row].height * 0.5,
            0.0
        ))
    );
}

#[test]
fn mechanical_own_active_picture_supports_pin_release_renumber_and_second_real_edit_after_snapshot()
{
    let mut s = Session::new();
    apply_metric_profile(&mut s).unwrap();
    let (id, _) = part(&mut s, "A");
    let h = create_parts_list(&mut s, [0.; 3]).unwrap();
    placement_cache(&mut s, h);
    set_item_number(&mut s, &id, Some(12)).unwrap();
    for number in [None, Some(12345), Some(31)] {
        assert!(ocs_model::entities::table::picture::refresh_table_picture(
            &mut s.document,
            h,
            true
        ));
        let name = match s.document.get_entity(h).unwrap() {
            EntityType::Table(t) => t.block_name.clone(),
            _ => panic!(),
        };
        let block = s.document.block_records.get(&name).unwrap().handle;
        let Some(EntityType::Table(t)) = s.document.get_entity_mut(h) else {
            panic!()
        };
        t.block_record_handle = Some(block);
        s.document = serde_json::from_slice(&serde_json::to_vec(&s.document).unwrap()).unwrap();
        set_item_number(&mut s, &id, number).unwrap();
        if number.is_none() {
            renumber(&mut s).unwrap();
            assert_eq!(bom(&s).unwrap()[0].item_number, 1);
        }
        let Some(EntityType::Table(t)) = s.document.get_entity(h) else {
            panic!()
        };
        assert!(ocs_model::entities::table::picture::preserved_cell_anchor(
            &s.document,
            t,
            1,
            1,
            0
        )
        .is_some());
    }
}

#[test]
fn mechanical_literal_description_without_eligible_cache_keeps_public_number_edit_for_absent_and_empty_optin(
) {
    for absent in [true, false] {
        let mut s = Session::new();
        apply_metric_profile(&mut s).unwrap();
        let handle = line(&mut s);
        let mut props = input("LITERAL");
        props.description = "A{B}".into();
        let id = reference_part(&mut s, &[handle], props).unwrap();
        let table = create_parts_list(&mut s, [0.; 3]).unwrap();
        // Um cache derivado opcional pode estar ausente em documentos criados
        // antes deste esquema. Esta fixture remove só nosso registro vazio
        // CONHECIDO; ela não descarta um esquema desconhecido nem o STATE mecânico.
        if absent {
            s.document
                .remove_subdictionary("OCS_TABLE_DERIVED_PLACEMENT");
        }
        let Some(EntityType::Table(t)) = s.document.get_entity(table) else {
            panic!()
        };
        assert!(t.block_record_handle.is_none());
        assert!(t.block_name.is_empty());
        for row in 0..t.rows.len() {
            for col in 0..t.columns.len() {
                assert!(ocs_model::entities::table::picture::preserved_cell_anchor(
                    &s.document,
                    t,
                    row,
                    col,
                    0
                )
                .is_none());
            }
        }
        if absent {
            assert!(s
                .document
                .get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT")
                .is_none());
        }
        set_item_number(&mut s, &id, Some(12345)).unwrap();
        update(&mut s).unwrap();
        assert_eq!(bom(&s).unwrap()[0].item_number, 12345);
        let Some(EntityType::Table(t)) = s.document.get_entity(table) else {
            panic!()
        };
        assert_eq!(t.cell_text(1, 2), Some("A{B}"));
        assert_eq!(t.cell_text(1, 0), Some("12345"));
    }
}


fn captured_state_bytes(session:&Session)->Vec<u8> {
    serde_json::to_vec(&session.document).unwrap()
}
fn captured_test_fixture()->Session {
    let path=std::env::var_os("OCS_TABLE_7766_FIXTURE").map(std::path::PathBuf::from)
        .unwrap_or_else(||std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ocs_model/tests/fixtures/table-picture-7766-base-fill.json"));
    let bytes=std::fs::read(&path).unwrap_or_else(|e|panic!("approved old-source7766 fixture required at {}: {e}",path.display()));
    let mut session=Session::new();session.document=serde_json::from_slice(&bytes).unwrap();session
}

#[test]
fn captured_update_absent_and_known_alternate_chunks_are_exact_noops() {
    let mut absent=Session::new();absent.layer_table_dirty=false;
    let before=absent.document.clone();let bytes=captured_state_bytes(&absent);let rec=absent.document.begin_entity_change_recording();
    assert_eq!(update_captured(&mut absent).unwrap(),RepresentationReport::default());
    absent.document.end_entity_change_recording();assert!(rec.take_before_images().is_empty());
    assert_eq!(absent.document,before);assert_eq!(captured_state_bytes(&absent),bytes);assert!(!absent.layer_table_dirty);
    assert!(matches!(load_document(&absent.document).unwrap(),LoadedDocument::Absent));
    let mut known=Session::new();apply_metric_profile(&mut known).unwrap();
    let state=storage::record_handle(&known.document).unwrap().unwrap();
    let Some(ObjectType::XRecord(record))=known.document.objects.get_mut(&state) else {panic!()};
    let old: String=record.entries.iter().filter_map(|e|e.value.as_string()).collect();
    let pretty=serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(&old).unwrap()).unwrap();
    record.entries=vec![XRecordEntry::string(1,format!(" \n{pretty}\n "))];
    known.layer_table_dirty=false;let before=known.document.clone();let bytes=captured_state_bytes(&known);
    let rec=known.document.begin_entity_change_recording();let report=update_captured(&mut known).unwrap();known.document.end_entity_change_recording();
    assert!(!report.domain_changed);assert!(report.rebuilt.is_empty());assert!(report.proof_renewed.is_empty());
    assert!(rec.take_before_images().is_empty());assert_eq!(known.document,before);assert_eq!(captured_state_bytes(&known),bytes);assert!(!known.layer_table_dirty);
}

#[test]
fn captured_update_repairs_genuine_fixture_preserving_state_chunks_and_second_noop() {
    let mut session=captured_test_fixture();let state=storage::record_handle(&session.document).unwrap().unwrap();
    let original_state=session.document.objects.get(&state).unwrap().clone();
    let before_model=model(&session);let before=session.document.clone();
    let report=update_captured(&mut session).unwrap();
    assert!(!report.domain_changed);assert_eq!(report.rebuilt.len(),2);assert!(report.not_applicable.is_empty());
    assert_eq!(session.document.objects.get(&state),Some(&original_state));assert_eq!(model(&session),before_model);assert_ne!(session.document,before);
    for list in &before_model.parts_lists {
        let h=Handle::new(list.entity_id);let Some(EntityType::Table(t))=session.document.get_entity(h) else {panic!()};
        let block=session.document.block_records.get(&t.block_name).unwrap();
        assert!(block.entity_handles.iter().any(|h|matches!(session.document.get_entity(*h),Some(EntityType::Solid(_)))));
    }
    session.layer_table_dirty=false;let exact=session.document.clone();let bytes=captured_state_bytes(&session);let next=session.document.next_handle();
    let rec=session.document.begin_entity_change_recording();let report=update_captured(&mut session).unwrap();session.document.end_entity_change_recording();
    assert_eq!(report,RepresentationReport::default());assert_eq!(session.document,exact);assert_eq!(captured_state_bytes(&session),bytes);assert_eq!(session.document.next_handle(),next);assert!(!session.layer_table_dirty);assert!(rec.take_before_images().is_empty());
}

#[test]
fn captured_update_not_applicable_future_is_pure_and_late_integrity_error_aborts_all() {
    let mut session=captured_test_fixture();let m=model(&session);
    // Um payload futuro é opcional/não aplicável enquanto a TABLE/domínio não muda.
    for list in &m.parts_lists {
        let h=Handle::new(list.entity_id);
        let dict=session.document.get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT").unwrap();
        let Some(ObjectType::Dictionary(d))=session.document.objects.get(&dict) else {panic!()};
        let rec=d.get(&format!("T{:X}",h.value())).unwrap();
        let Some(ObjectType::XRecord(r))=session.document.objects.get_mut(&rec) else {panic!()};
        let text:String=r.entries.iter().filter_map(|e|(e.code==1).then(||e.value.as_string()).flatten()).collect();
        let mut value:serde_json::Value=serde_json::from_str(&text).unwrap();value["schema_version"]=serde_json::json!(99);value["opaque_future"]=serde_json::json!("preserve chunks exactly");
        r.entries.truncate(1);r.entries.push(XRecordEntry::string(1,serde_json::to_string_pretty(&value).unwrap()));
    }
    session.layer_table_dirty=false;let exact=session.document.clone();let rec=session.document.begin_entity_change_recording();
    let report=update_captured(&mut session).unwrap();session.document.end_entity_change_recording();
    assert_eq!(report.not_applicable.len(),2);assert!(report.rebuilt.is_empty());assert_eq!(session.document,exact);assert!(!session.layer_table_dirty);assert!(rec.take_before_images().is_empty());
    // A primeira lista pode de fato reparar; um membro editado na segunda deve
    // abortar o candidato inteiro, sem publicar identificadores/prova/STATE da primeira lista.
    let mut session=captured_test_fixture();let m=model(&session);let h=Handle::new(m.parts_lists[1].entity_id);
    let Some(EntityType::Table(t))=session.document.get_entity(h) else {panic!()};
    let b=session.document.block_records.get(&t.block_name).unwrap();
    let member=*b.entity_handles.iter().find(|h|matches!(session.document.get_entity(**h),Some(EntityType::Line(_)))).unwrap();
    let Some(EntityType::Line(line))=session.document.get_entity_mut(member) else {panic!()};line.thickness=1.;
    session.layer_table_dirty=false;let exact=session.document.clone();let next=session.document.next_handle();let rec=session.document.begin_entity_change_recording();
    assert!(update_captured(&mut session).is_err());session.document.end_entity_change_recording();
    assert_eq!(session.document,exact);assert_eq!(session.document.next_handle(),next);assert!(!session.layer_table_dirty);assert!(rec.take_before_images().is_empty());
}

#[test]
fn captured_candidate_unwind_never_publishes_or_touches_live_flags() {
    let mut session=captured_test_fixture();session.layer_table_dirty=false;
    let exact=session.document.clone();let rec=session.document.begin_entity_change_recording();
    let result:Result<((),RepresentationReport),MechanicalError>=captured_transaction(&mut session,RepresentationPolicy::ExplicitUpdate,|doc,_,_|{
        let _=doc.add_entity(EntityType::Line(Line::new())).unwrap();panic!("injected candidate unwind before publish");
    });
    assert!(result.is_err());session.document.end_entity_change_recording();assert_eq!(session.document,exact);assert!(!session.layer_table_dirty);assert!(rec.take_before_images().is_empty());
}

#[test]
fn captured_update_mixed_repaired_and_future_reports_without_rewriting_future() {
    let mut session=captured_test_fixture();let m=model(&session);let h=Handle::new(m.parts_lists[1].entity_id);
    let dict=session.document.get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT").unwrap();
    let Some(ObjectType::Dictionary(d))=session.document.objects.get(&dict) else {panic!()};let rec=d.get(&format!("T{:X}",h.value())).unwrap();
    let Some(ObjectType::XRecord(r))=session.document.objects.get_mut(&rec) else {panic!()};
    let text:String=r.entries.iter().filter_map(|e|(e.code==1).then(||e.value.as_string()).flatten()).collect();
    let mut value:serde_json::Value=serde_json::from_str(&text).unwrap();value["schema_version"]=serde_json::json!(99);
    r.entries.truncate(1);r.entries.push(XRecordEntry::string(1,serde_json::to_string(&value).unwrap()));
    let future=session.document.objects.get(&rec).unwrap().clone();let original_table=session.document.get_entity(h).unwrap().clone();
    let report=update_captured(&mut session).unwrap();assert!(!report.domain_changed);assert_eq!(report.rebuilt.len(),1);assert_eq!(report.not_applicable.len(),1);
    assert_eq!(session.document.objects.get(&rec),Some(&future));assert_eq!(session.document.get_entity(h),Some(&original_table));
}

#[test]
fn captured_update_late_corrupt_payload_aborts_real_first_repair_before_publication() {
    for corruption in ["checksum", "foreign_source", "invalid_json"] {
        let mut session=captured_test_fixture();
        let m=model(&session);
        assert_eq!(m.parts_lists.len(),2);
        let first=Handle::new(m.parts_lists[0].entity_id);
        let second=Handle::new(m.parts_lists[1].entity_id);
        // Prova que o primeiro alvo real de origem antiga pode reparar antes de
        // testar uma falha posterior. Este controle não publicado nunca toca o estado ativo.
        let mut control=session.document.clone();
        let preserve=matches!(control.get_entity(first),Some(EntityType::Table(t)) if t.block_record_handle.is_none());
        assert_eq!(ocs_model::entities::table::picture::refresh_table_picture_in_candidate(
            &mut control,first,preserve,ocs_model::entities::table::picture::CapturedTableIntent::RepairKnownBackground
        ).unwrap(),ocs_model::entities::table::picture::CapturedTableChange::Rebuilt);
        assert_ne!(control,session.document);
        let dict=session.document.get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT").unwrap();
        let Some(ObjectType::Dictionary(d))=session.document.objects.get(&dict) else {panic!()};
        let record=d.get(&format!("T{:X}",second.value())).unwrap();
        let Some(ObjectType::XRecord(r))=session.document.objects.get_mut(&record) else {panic!()};
        let text:String=r.entries.iter().filter_map(|e|(e.code==1).then(||e.value.as_string()).flatten()).collect();
        let mut value:serde_json::Value=serde_json::from_str(&text).unwrap();
        assert_eq!(value["schema_version"],serde_json::json!(3));
        match corruption {
            "checksum"=>value["checksum"]=serde_json::json!("known checksum corruption"),
            "foreign_source"=>value["source"]=serde_json::to_value(first).unwrap(),
            "invalid_json"=>{},
            _=>unreachable!(),
        }
        r.entries.truncate(1);
        r.entries.push(XRecordEntry::string(1,if corruption=="invalid_json" {"{invalid known payload".into()} else {serde_json::to_string(&value).unwrap()}));
        // A rotina fica false/somente leitura tanto para dados sem suporte quanto corrompidos.
        let before_routine=session.document.clone();
        assert!(!ocs_model::entities::table::picture::refresh_table_picture(&mut session.document,second,false));
        assert_eq!(session.document,before_routine);
        session.layer_table_dirty=false;
        let exact=session.document.clone();let bytes=captured_state_bytes(&session);
        let structure=session.document.snapshot_structure();let next=session.document.next_handle();
        let state=storage::record_handle(&session.document).unwrap().unwrap();
        let state_before=session.document.objects.get(&state).unwrap().clone();
        let payload_before=session.document.objects.get(&record).unwrap().clone();
        let layout=session.current_layout.clone();let viewport=session.active_viewport;
        let selected=session.selection_set.selected.clone();let selection_generation=session.selection_set.selection_generation;
        let rec=session.document.begin_entity_change_recording();
        let error=update_captured(&mut session).unwrap_err();
        session.document.end_entity_change_recording();
        assert!(error.to_string().contains("placement"),"{corruption}: {error}");
        assert_eq!(session.document,exact,"{corruption}");assert_eq!(captured_state_bytes(&session),bytes);
        assert_eq!(session.document.snapshot_structure(),structure);assert_eq!(session.document.next_handle(),next);
        assert_eq!(session.document.objects.get(&state),Some(&state_before));
        assert_eq!(session.document.objects.get(&record),Some(&payload_before));
        assert_eq!(session.current_layout,layout);assert_eq!(session.active_viewport,viewport);
        assert_eq!(session.selection_set.selected,selected);assert_eq!(session.selection_set.selection_generation,selection_generation);
        assert!(!session.layer_table_dirty);assert!(rec.take_before_images().is_empty());
    }
}
