use super::*;

fn fixture(origin: Vector3) -> (Document, Handle) {
    let mut doc = Document::new();
    let mut ts = document::tables::TextStyle::new("PLACEMENT_TXT");
    ts.handle = doc.allocate_handle();
    ts.font_file = "txt".into();
    let style = ts.handle;
    doc.text_styles.add(ts).unwrap();
    let mut table = Table::new(origin, 1, 2);
    table.set_uniform_column_width(50.0);
    table.set_uniform_row_height(20.0);
    let mut base = document::entities::CellStyle::new();
    base.property_flags = document::entities::CellStylePropertyFlags::TEXT_HEIGHT
        | document::entities::CellStylePropertyFlags::TEXT_STYLE;
    base.text_height = 2.5;
    base.text_style_handle = Some(style);
    table.base_style = Some(base);
    table.set_cell_text(0, 0, "12");
    table.set_cell_text(0, 1, "Chapa");
    // Um identificador de imagem pendente não é uma imagem incorporada. A única
    // evidência de posicionamento aqui é a geometria de conteúdo em linha já protegida.
    table.block_record_handle = Some(Handle::new(0x7fff));
    for (col, y) in [(0, -6.25), (1, -8.75)] {
        table.rows[0].cells[col].contents[0].geometry =
            Some(document::entities::table::CellContentGeometry {
                distance_to_top_left: Vector3::ZERO,
                distance_to_center: Vector3::new(25.0, y, 0.0),
                width: 6.0,
                height: 2.5,
                outer_width: 7.0,
                outer_height: 3.0,
                flags: 0,
            });
    }
    let h = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
    (doc, h)
}
fn table(doc: &Document, h: Handle) -> Table {
    let Some(EntityType::Table(t)) = doc.get_entity(h) else {
        panic!("TABLE")
    };
    (**t).clone()
}
fn changed(before: &Table) -> Table {
    let mut t = before.clone();
    t.set_cell_text(0, 0, "12345");
    t.block_record_handle = None;
    t.block_name.clear();
    t
}
fn publish(doc: &mut Document, h: Handle, t: Table) {
    let Some(EntityType::Table(target)) = doc.get_entity_mut(h) else {
        panic!("TABLE")
    };
    **target = t;
}
fn runs(doc: &Document, t: &Table) -> Vec<(String, String, f32, [f64; 3])> {
    crate::entities::table::tessellate_table(t, doc, false, [1.0; 4], 1.0, 1.0, false)
        .into_iter()
        .flat_map(|w| w.searchable_text.clone())
        .map(|r| (r.text, r.font, r.height, r.origin))
        .collect()
}
fn unchanged(doc: &Document, t: &Table) -> Vec<(String, String, f32, [f64; 3])> {
    runs(doc, t)
        .into_iter()
        .filter(|r| r.0 == "Chapa")
        .collect()
}

#[test]
fn original_expected_control_and_real_number_change_keep_unchanged_cells() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let before = table(&doc, h);
    let initial = unchanged(&doc, &before);
    assert!(!initial.is_empty());
    let mut expected = before.clone();
    expected.set_cell_text(0, 0, "12345");
    assert_eq!(
        unchanged(&doc, &expected),
        initial,
        "original expectedDoc cells control"
    );
    let after = changed(&before);
    assert!(stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap());
    publish(&mut doc, h, after.clone());
    assert_eq!(unchanged(&doc, &after), initial);
    assert!(
        preserved_cell_anchor(&doc, &after, 0, 0, 0).is_none(),
        "changed cell must recalculate"
    );
    assert_eq!(
        preserved_cell_anchor(&doc, &after, 0, 1, 0),
        Some(Vector3::new(25.0, -8.75, 0.0))
    );
    assert!(
        crate::entities::table::resolved_content_geometry(
            &doc,
            &after,
            0,
            1,
            &after.rows[0].cells[1],
            0
        )
        .is_none(),
        "global guard unchanged"
    );
    assert!(super::super::refresh_table_picture(&mut doc, h, true));
    let actual = table(&doc, h);
    let mut authored = actual.clone();
    authored.block_name = after.block_name.clone();
    authored.common.raw_record = after.common.raw_record.clone();
    assert_eq!(authored, after);
    assert_eq!(unchanged(&doc, &actual), initial);
    let b = doc.block_records.get(&actual.block_name).unwrap();
    let text = b
        .entity_handles
        .iter()
        .find_map(|h| match doc.get_entity(*h) {
            Some(EntityType::MText(t)) if t.value == "Chapa" => Some(t),
            _ => None,
        })
        .unwrap();
    assert!(super::super::is_generated_picture_text(text, &doc));
    assert_eq!(text.attachment_point, AttachmentPoint::MiddleCenter);
    let baked = crate::entities::mtext::layout_of(text, &doc, false);
    let strokes: Vec<_> = baked
        .strokes
        .iter()
        .filter_map(|s| {
            s.run.as_ref().filter(|r| r.text == "Chapa").map(|r| {
                (
                    r.text.clone(),
                    r.font.clone(),
                    r.height,
                    [s.origin[0], s.origin[1], text.insertion_point.z],
                )
            })
        })
        .collect();
    assert_eq!(strokes.len(), initial.len());
    for (a, b) in initial.iter().zip(strokes) {
        assert_eq!((&a.0, &a.1, a.2), (&b.0, &b.1, b.2));
        for k in 0..3 {
            assert!((a.3[k] - b.3[k]).abs() < 1e-5);
        }
    }
}

#[test]
fn normal_width_style_and_resource_changes_reject_stale_sidecar() {
    for change in 0..3 {
        let (mut doc, h) = fixture(Vector3::ZERO);
        let before = table(&doc, h);
        let after = changed(&before);
        stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
        publish(&mut doc, h, after);
        assert!(preserved_cell_anchor(&doc, &table(&doc, h), 0, 1, 0).is_some());
        match change {
            0 => {
                let mut t = table(&doc, h);
                t.columns[1].width = 70.0;
                publish(&mut doc, h, t);
            }
            1 => {
                let mut t = table(&doc, h);
                t.base_style.as_mut().unwrap().text_height = 3.0;
                publish(&mut doc, h, t);
            }
            _ => {
                doc.text_styles
                    .get_mut("PLACEMENT_TXT")
                    .unwrap()
                    .width_factor = 0.7;
            }
        }
        assert!(preserved_cell_anchor(&doc, &table(&doc, h), 0, 1, 0).is_none());
        assert!(super::super::refresh_table_picture(&mut doc, h, true));
        assert!(preserved_cell_anchor(&doc, &table(&doc, h), 0, 1, 0).is_none());
    }
}

#[test]
fn translated_grid_is_local_and_unsupported_affected_grid_refuses_without_mutation() {
    let (mut doc, h) = fixture(Vector3::new(100.0, 200.0, 30.0));
    let before = table(&doc, h);
    let initial = unchanged(&doc, &before);
    let after = changed(&before);
    stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
    publish(&mut doc, h, after.clone());
    assert_eq!(unchanged(&doc, &after), initial);
    for direction in [Vector3::new(0.0, 1.0, 0.0), Vector3::new(1.0, 0.0, 0.5)] {
        let (mut doc, h) = fixture(Vector3::ZERO);
        let mut before = table(&doc, h);
        before.horizontal_direction = direction;
        publish(&mut doc, h, before.clone());
        let after = changed(&before);
        let saved = doc.clone();
        assert!(stage_table_placement(&mut doc, &before, &after, &[Some(0)])
            .unwrap_err()
            .to_string()
            .contains("unrotated XY"));
        assert_eq!(doc, saved);
        assert!(
            !stage_table_placement(&mut doc, &before, &before, &[Some(0)]).unwrap(),
            "no-op must not refuse unrelated unsupported TABLE"
        );
        assert_eq!(doc, saved);
    }
}

#[test]
fn contributor_mapping_moves_only_its_own_local_anchor_and_new_rows_inherit_nothing() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let mut before = table(&doc, h);
    before.rows[0].style_id = 3;
    before.rows.push(before.rows[0].clone());
    before.rows[1].cells[1].contents[0]
        .geometry
        .as_mut()
        .unwrap()
        .distance_to_center
        .y = -10.0;
    publish(&mut doc, h, before.clone());
    let mut after = before.clone();
    after.rows.swap(0, 1);
    after.rows.push(document::entities::TableRow::new(2));
    after.rows[2].height = 20.0;
    after.set_cell_text(2, 1, "New");
    after.block_record_handle = None;
    after.block_name.clear();
    stage_table_placement(&mut doc, &before, &after, &[Some(1), Some(0), None]).unwrap();
    publish(&mut doc, h, after.clone());
    assert_eq!(
        preserved_cell_anchor(&doc, &after, 0, 1, 0).unwrap().y,
        -10.0
    );
    assert_eq!(
        preserved_cell_anchor(&doc, &after, 1, 1, 0).unwrap().y,
        -8.75
    );
    assert!(preserved_cell_anchor(&doc, &after, 2, 1, 0).is_none());
    let saved = doc.clone();
    assert!(stage_table_placement(
        &mut doc,
        &after,
        &changed(&after),
        &[Some(0), Some(0), Some(2)]
    )
    .is_err());
    assert_eq!(doc, saved);
}

fn rewrite(doc: &mut Document, h: Handle, edit: impl FnOnce(&mut Value)) {
    let (rh, p) = record(doc, h).unwrap().unwrap();
    let mut v = serde_json::to_value(p).unwrap();
    edit(&mut v);
    let Some(ObjectType::XRecord(r)) = doc.objects.get_mut(&rh) else {
        panic!()
    };
    r.entries = vec![
        r.entries[0].clone(),
        XRecordEntry::string(1, serde_json::to_string(&v).unwrap()),
    ];
}
#[test]
fn tampered_future_or_foreign_records_are_misses_and_refuse_staged_rewrite() {
    for change in 0..5 {
        let (mut doc, h) = fixture(Vector3::ZERO);
        let before = table(&doc, h);
        let after = changed(&before);
        stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
        publish(&mut doc, h, after.clone());
        if change < 4 {
            rewrite(&mut doc, h, |v| match change {
                0 => v["schema_version"] = json!(99),
                1 => v["source"] = json!(999999),
                2 => v["anchors"][0]["center"]["y"] = json!(-4.0),
                _ => v["anchors"][0]["inputs"] = json!("tampered"),
            });
        } else {
            let (rh, _) = record(&doc, h).unwrap().unwrap();
            if let Some(ObjectType::XRecord(r)) = doc.objects.get_mut(&rh) {
                r.owner = Handle::NULL;
            }
        }
        assert!(preserved_cell_anchor(&doc, &after, 0, 1, 0).is_none());
        let saved = doc.clone();
        let mut next = after.clone();
        next.set_cell_text(0, 0, "999");
        assert!(stage_table_placement(&mut doc, &after, &next, &[Some(0)]).is_err());
        assert_eq!(doc, saved);
        assert!(!stage_table_placement(&mut doc, &after, &after, &[Some(0)]).unwrap());
        assert_eq!(doc, saved);
    }
}

#[test]
fn sidecar_json_transport_and_refresh_are_idempotent_and_recorder_keeps_authorship() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let before = table(&doc, h);
    let after = changed(&before);
    stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
    publish(&mut doc, h, after);
    let wire = serde_json::to_vec(&doc).unwrap();
    let mut loaded: Document = serde_json::from_slice(&wire).unwrap();
    assert_eq!(
        resolved_table_placements(&doc, &table(&doc, h)),
        resolved_table_placements(&loaded, &table(&loaded, h))
    );
    let recorder = loaded.begin_entity_change_recording();
    let authored = table(&loaded, h);
    assert!(super::super::refresh_table_picture(&mut loaded, h, true));
    loaded.end_entity_change_recording();
    let image = recorder
        .take_before_images()
        .into_iter()
        .find(|(key, _)| *key == h)
        .unwrap()
        .1
        .unwrap();
    assert_eq!(image.as_ref(), &EntityType::Table(Box::new(authored)));
    let first = table(&loaded, h);
    let placement = resolved_table_placements(&loaded, &first);
    let mut again = first.clone();
    again.set_cell_text(0, 0, "888");
    stage_table_placement(&mut loaded, &first, &again, &[Some(0)]).unwrap();
    publish(&mut loaded, h, again);
    assert!(super::super::refresh_table_picture(&mut loaded, h, true));
    assert_eq!(
        placement,
        resolved_table_placements(&loaded, &table(&loaded, h))
    );
    let saved = loaded.clone();
    let t = table(&loaded, h);
    assert!(!stage_table_placement(&mut loaded, &t, &t, &[Some(0)]).unwrap());
    assert_eq!(loaded, saved);
}

#[test]
fn repeated_real_updates_with_own_active_picture_and_json_reopen_keep_valid_placement() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let before = table(&doc, h);
    let initial = unchanged(&doc, &before);
    let after = changed(&before);
    stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
    publish(&mut doc, h, after);
    for value in ["888", "1", "2"] {
        assert!(super::super::refresh_table_picture(&mut doc, h, true));
        let mut baked = table(&doc, h);
        baked.block_record_handle = Some(doc.block_records.get(&baked.block_name).unwrap().handle);
        publish(&mut doc, h, baked);
        assert!(
            active_picture(&doc, &table(&doc, h)).unwrap(),
            "actually active own picture, not handle-only evidence"
        );
        doc = serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
        let before = table(&doc, h);
        let mut after = before.clone();
        after.set_cell_text(0, 0, value);
        after.block_record_handle = None;
        after.block_name.clear();
        stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
        publish(&mut doc, h, after.clone());
        assert_eq!(unchanged(&doc, &after), initial);
    }
}

#[test]
fn active_external_stale_or_tampered_picture_refuses_atomically_but_own_canonical_without_anchors_is_allowed(
) {
    for tamper in 0..4 {
        let (mut doc, h) = fixture(Vector3::ZERO);
        let mut bare = table(&doc, h);
        bare.block_record_handle = None;
        for cell in &mut bare.rows[0].cells {
            cell.contents[0].geometry = None;
        }
        publish(&mut doc, h, bare);
        register_table_placement_target(&mut doc, h).unwrap();
        assert!(super::super::refresh_table_picture(&mut doc, h, true));
        let mut before = table(&doc, h);
        before.block_record_handle =
            Some(doc.block_records.get(&before.block_name).unwrap().handle);
        publish(&mut doc, h, before.clone());
        assert!(
            record(&doc, h).unwrap().unwrap().1.anchors.is_empty(),
            "canonical opt-in has no preserved anchors"
        );
        assert!(active_picture(&doc, &before).unwrap());
        let text = picture_text_handles(&doc, &before)[0];
        match tamper {
            0 => {}
            1 => {
                let Some(EntityType::MText(t)) = doc.get_entity_mut(text) else {
                    panic!()
                };
                t.insertion_point.y += 1.0;
            }
            2 => {
                let Some(EntityType::MText(t)) = doc.get_entity_mut(text) else {
                    panic!()
                };
                t.common.extended_data.clear();
            }
            _ => {
                doc.text_styles
                    .get_mut("PLACEMENT_TXT")
                    .unwrap()
                    .width_factor = 0.7;
            }
        }
        let saved = doc.clone();
        let after = changed(&before);
        let result = stage_table_placement(&mut doc, &before, &after, &[Some(0)]);
        if tamper == 0 {
            assert!(result.is_ok());
        } else {
            assert!(result.is_err());
            assert_eq!(doc, saved);
        }
    }
}

#[test]
fn refresh_valid_whole_picture_is_exact_persistent_noop_with_empty_recorder() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let before = table(&doc, h);
    let after = changed(&before);
    stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
    publish(&mut doc, h, after);
    assert!(super::super::refresh_table_picture(&mut doc, h, true));
    assert!(picture_reusable(&doc, h));
    let original = doc.clone();
    let bytes = serde_json::to_vec(&doc).unwrap();
    let next = doc.next_handle();
    let images: Vec<_> = doc
        .entities()
        .map(|e| {
            (
                e.common().handle,
                doc.get_entity_arc(e.common().handle).unwrap(),
            )
        })
        .collect();
    let recorder = doc.begin_entity_change_recording();
    for _ in 0..3 {
        assert!(!super::super::refresh_table_picture(&mut doc, h, true));
    }
    doc.end_entity_change_recording();
    assert!(recorder.take_before_images().is_empty());
    assert_eq!(doc, original);
    assert_eq!(serde_json::to_vec(&doc).unwrap(), bytes);
    assert_eq!(doc.next_handle(), next);
    for (h, before) in images {
        assert!(std::sync::Arc::ptr_eq(
            &before,
            &doc.get_entity_arc(h).unwrap()
        ));
    }
}

#[test]
fn move_after_staging_keeps_local_anchors_picture_members_and_only_translates_runs_xyz() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let before = table(&doc, h);
    let after = changed(&before);
    stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
    publish(&mut doc, h, after);
    assert!(super::super::refresh_table_picture(&mut doc, h, true));
    let initial = unchanged(&doc, &table(&doc, h));
    let (_, p) = record(&doc, h).unwrap().unwrap();
    let next = doc.next_handle();
    let block = picture_record(&doc, &table(&doc, h)).unwrap().clone();
    let delta = Vector3::new(100.0, 200.0, 30.0);
    let mut moved = table(&doc, h);
    moved.insertion_point = moved.insertion_point + delta;
    publish(&mut doc, h, moved);
    assert!(picture_reusable(&doc, h));
    assert!(!super::super::refresh_table_picture(&mut doc, h, true));
    assert_eq!(record(&doc, h).unwrap().unwrap().1, p);
    assert_eq!(doc.next_handle(), next);
    assert_eq!(picture_record(&doc, &table(&doc, h)).unwrap(), &block);
    let actual = unchanged(&doc, &table(&doc, h));
    assert_eq!(initial.len(), actual.len());
    for (a, b) in initial.iter().zip(actual) {
        assert_eq!((&a.0, &a.1, a.2), (&b.0, &b.1, b.2));
        for (axis, step) in [delta.x, delta.y, delta.z].into_iter().enumerate() {
            assert!((b.3[axis] - a.3[axis] - step).abs() < 1e-5);
        }
    }
}

#[test]
fn full_picture_membership_detects_changed_or_added_line_and_solid_before_staging() {
    let mut exercised=BTreeSet::new();
    for tamper in 0..8 {
        let (mut doc, h) = fixture(Vector3::ZERO);
        let mut before = table(&doc, h);
        let base = before.base_style.as_mut().unwrap();
        base.property_flags |= document::entities::CellStylePropertyFlags::BACKGROUND_COLOR;
        base.fill_enabled = true;
        base.background_color = document::Color::Rgb {
            r: 10,
            g: 20,
            b: 30,
        };
        publish(&mut doc, h, before.clone());
        let after = changed(&before);
        stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
        publish(&mut doc, h, after);
        assert!(super::super::refresh_table_picture(&mut doc, h, true));
        let generated=table(&doc,h);
        assert_eq!(picture_record(&doc,&generated).unwrap().entity_handles.iter().filter(|h|matches!(doc.get_entity(**h),Some(EntityType::Solid(_)))).count(),2,"real native base fill exists before any tamper");
        assert_eq!(picture_background_effect(&doc,&generated),direct_background_effect(&doc,&generated));
        assert_background_authoring_unchanged(&generated,&changed(&before));
        let mut before = table(&doc, h);
        let block = picture_record(&doc, &before).unwrap().clone();
        if tamper < 4 {
            before.block_record_handle = Some(block.handle);
        }
        publish(&mut doc, h, before.clone());
        assert!(picture_reusable(&doc, h));
        match tamper % 4 {
            0 => {
                let line = *block
                    .entity_handles
                    .iter()
                    .find(|h| matches!(doc.get_entity(**h), Some(EntityType::Line(_))))
                    .unwrap();
                let Some(EntityType::Line(line)) = doc.get_entity_mut(line) else {
                    panic!()
                };
                line.end.x += 1.0;
            }
            1 => {
                let solid = *block
                    .entity_handles
                    .iter()
                    .find(|h| matches!(doc.get_entity(**h), Some(EntityType::Solid(_))))
                    .unwrap();
                let Some(EntityType::Solid(solid)) = doc.get_entity_mut(solid) else {
                    panic!()
                };
                solid.first_corner.y += 1.0;
            }
            2 | 3 => {
                let mut entity = if tamper % 4 == 2 {
                    EntityType::Line(document::entities::Line::from_points(
                        Vector3::ZERO,
                        Vector3::new(1.0, 1.0, 0.0),
                    ))
                } else {
                    EntityType::Solid(document::entities::Solid::triangle(
                        Vector3::ZERO,
                        Vector3::new(1.0, 0.0, 0.0),
                        Vector3::new(0.0, 1.0, 0.0),
                    ))
                };
                entity.common_mut().owner_handle = block.handle;
                let extra = doc.add_entity(entity).unwrap();
                let b = doc.block_records.get_mut(&block.name).unwrap();
                if !b.entity_handles.contains(&extra) {
                    b.entity_handles.push(extra);
                }
            }
            _ => unreachable!(),
        }
        assert!(!picture_reusable(&doc, h));
        let saved = doc.clone();
        let mut next = before.clone();
        next.set_cell_text(0, 0, "9");
        next.block_record_handle = None;
        next.block_name.clear();
        assert!(stage_table_placement(&mut doc, &before, &next, &[Some(0)]).is_err());
        assert_eq!(doc, saved);
        exercised.insert(tamper);
    }
    assert_eq!(exercised,(0..8).collect::<BTreeSet<_>>(),"all eight original branches reached staging");
}

#[test]
fn save_cache_projection_preserves_effective_anchor_but_selected_raw_anchor_still_matters() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let before = table(&doc, h);
    let after = changed(&before);
    stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
    publish(&mut doc, h, after);
    assert!(super::super::refresh_table_picture(&mut doc, h, true));
    let initial = unchanged(&doc, &table(&doc, h));
    let payload = record(&doc, h).unwrap().unwrap().1;
    let mut stored = table(&doc, h);
    crate::entities::table::store_cell_geometry(&mut stored, &doc, true);
    publish(&mut doc, h, stored);
    let mut live = table(&doc, h);
    for row in &mut live.rows {
        for cell in &mut row.cells {
            cell.geometry_data_flag = 3;
        }
    }
    publish(&mut doc, h, live);
    assert_eq!(unchanged(&doc, &table(&doc, h)), initial);
    assert!(picture_reusable(&doc, h));
    assert!(!super::super::refresh_table_picture(&mut doc, h, true));
    assert_eq!(record(&doc, h).unwrap().unwrap().1, payload);
    // Sem uma âncora registrada, a geometria bruta escolhida pelo resolvedor é
    // uma entrada real de posicionamento. Este controle prova que essa geometria não é ignorada.
    let (mut raw, h) = fixture(Vector3::ZERO);
    let initial = unchanged(&raw, &table(&raw, h));
    let mut t = table(&raw, h);
    t.rows[0].cells[1].contents[0]
        .geometry
        .as_mut()
        .unwrap()
        .distance_to_center
        .y = -4.0;
    publish(&mut raw, h, t);
    assert_ne!(unchanged(&raw, &table(&raw, h)), initial);
}

#[test]
fn effective_axis_none_some_equivalence_keeps_proof_but_changed_axis_is_rejected() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let before = table(&doc, h);
    let after = changed(&before);
    stage_table_placement(&mut doc, &before, &after, &[Some(0)]).unwrap();
    publish(&mut doc, h, after);
    assert!(super::super::refresh_table_picture(&mut doc, h, true));
    let text = picture_text_handles(&doc, &table(&doc, h))[0];
    let original = doc.get_entity(text).unwrap().clone();
    let Some(EntityType::MText(t)) = doc.get_entity_mut(text) else {
        panic!()
    };
    assert!(t.dwg_x_direction.is_none());
    t.dwg_x_direction = Some(crate::entities::annotative::mtext_context_for(t).x_axis_dir);
    t.rectangle_height = Some(0.0);
    assert!(picture_reusable(&doc, h));
    let same = doc.clone();
    assert!(!super::super::refresh_table_picture(&mut doc, h, true));
    assert_eq!(doc, same);
    let Some(EntityType::MText(t)) = doc.get_entity_mut(text) else {
        panic!()
    };
    t.dwg_x_direction = Some(Vector3::new(0.0, 1.0, 0.0));
    assert!(!picture_reusable(&doc, h));
    let EntityType::MText(original) = original else {
        panic!()
    };
    assert_ne!(
        crate::entities::annotative::mtext_context_for(&original).x_axis_dir,
        Vector3::new(0.0, 1.0, 0.0)
    );
    let Some(EntityType::MText(t)) = doc.get_entity_mut(text) else {
        panic!()
    };
    t.dwg_x_direction = original.dwg_x_direction;
    t.rotation = 0.25;
    assert!(
        !picture_reusable(&doc, h),
        "actual renderer rotation cannot be hidden by a cached direction"
    );
}

#[test]
fn generic_table_does_not_opt_in_to_new_proof_or_new_appid_and_future_payload_is_retained() {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let mut t = table(&doc, h);
    t.block_record_handle = None;
    publish(&mut doc, h, t);
    assert!(record(&doc, h).unwrap().is_none());
    assert!(super::super::refresh_table_picture(&mut doc, h, true));
    assert!(record(&doc, h).unwrap().is_none());
    assert!(!doc.app_ids.contains("OCS_TABLE_PLACEMENT_PROOF"));
    assert!(doc.app_ids.contains(super::super::GENERATED_TEXT_APP));
    register_table_placement_target(&mut doc, h).unwrap();
    rewrite(&mut doc, h, |p| p["schema_version"] = json!(1));
    let saved = doc.clone();
    assert!(register_table_placement_target(&mut doc, h).is_err());
    assert_eq!(doc, saved);
}

fn generated_without_anchors(active: bool, fill: bool) -> (Document, Handle) {
    let (mut doc, h) = fixture(Vector3::ZERO);
    let mut t = table(&doc, h);
    t.block_record_handle = None;
    t.block_name.clear();
    for cell in &mut t.rows[0].cells { cell.contents[0].geometry = None; }
    if fill {
        // A geração nativa de preenchimento lê diretamente a substituição efetiva da célula.
        let mut style = document::entities::CellStyle::new();
        style.property_flags = document::entities::CellStylePropertyFlags::BACKGROUND_COLOR;
        style.fill_enabled = true;
        style.background_color = document::Color::Rgb { r:10, g:20, b:30 };
        t.rows[0].cells[0].style = Some(style);
    }
    publish(&mut doc, h, t);
    register_table_placement_target(&mut doc, h).unwrap();
    assert!(super::super::refresh_table_picture(&mut doc, h, !active));
    assert!(picture_reusable(&doc, h));
    let payload = record(&doc, h).unwrap().unwrap().1;
    assert!(payload.anchors.is_empty());
    assert!(payload.picture.is_some());
    assert_eq!(table(&doc, h).block_record_handle.is_some(), active);
    (doc,h)
}

#[test]
fn resource_after_generation_native_nochange_renews_effects_in_cells_and_active_picture() {
    for active in [false,true] {
        let (mut doc,h) = generated_without_anchors(active,false);
        let old = record(&doc,h).unwrap().unwrap().1;
        let old_proof = old.picture.as_ref().unwrap();
        let block = picture_record(&doc,&table(&doc,h)).unwrap().clone();
        let members: Vec<_> = block.entity_handles.iter().map(|h| (*h,doc.get_entity_arc(*h).unwrap())).collect();
        let allocator = doc.next_handle();
        let appids = doc.app_ids.clone();
        doc.text_styles.get_mut("PLACEMENT_TXT").unwrap().width_factor = 0.7;
        assert!(!picture_reusable(&doc,h));
        assert!(members_unchanged(&doc,&table(&doc,h),old_proof));
        let authored = table(&doc,h);
        let before_native = doc.clone();
        assert!(!super::super::rebuild_with(&mut doc,h,!active,|d,h|d.refresh_table_block(h)),
            "R1 must exercise native key equality AFTER real resource change");
        assert_eq!(doc,before_native);
        assert!(candidate_change(&mut doc,h,!active,super::super::CapturedTableIntent::RenewKnownEffects).changed(), "NOD write must return true");
        let new = record(&doc,h).unwrap().unwrap().1;
        let new_proof = new.picture.as_ref().unwrap();
        assert_ne!(new,old);
        assert_ne!(new_proof.members,old_proof.members,"effective layout really changed");
        assert_eq!(new_proof.recipe,old_proof.recipe);
        assert_eq!(new_proof.shape,old_proof.shape);
        assert_eq!(table(&doc,h),authored);
        assert_eq!(doc.app_ids,appids);
        assert_eq!(doc.next_handle(),allocator);
        assert_eq!(picture_record(&doc,&table(&doc,h)).unwrap(),&block);
        for (h,arc) in &members { assert!(std::sync::Arc::ptr_eq(arc,&doc.get_entity_arc(*h).unwrap())); }
        assert!(picture_reusable(&doc,h));
        let exact = doc.clone();let bytes = serde_json::to_vec(&doc).unwrap();
        let recorder = doc.begin_entity_change_recording();
        assert!(!super::super::refresh_table_picture(&mut doc,h,!active));
        doc.end_entity_change_recording();
        assert!(recorder.take_before_images().is_empty());
        assert_eq!(doc,exact);assert_eq!(serde_json::to_vec(&doc).unwrap(),bytes);
        let before = table(&doc,h);let after = changed(&before);
        assert!(stage_table_placement(&mut doc,&before,&after,&[Some(0)]).is_ok());
        publish(&mut doc,h,after);
        assert!(super::super::refresh_table_picture(&mut doc,h,!active));
        assert_eq!(table(&doc,h).cell_text(0,0),Some("12345"));
        assert!(picture_reusable(&doc,h));
    }
}

#[test]
fn native_nochange_never_reattests_adulterated_or_foreign_members() {
    // Todas as modificações abaixo ficam de fora das chaves nativas (ou da ordem
    // de pertencimento, que o nativo ordena). Um resultado de igualdade NÃO pode aprová-las.
    for tamper in 0..6 {
        let (mut doc,h) = generated_without_anchors(true,true);
        let block = picture_record(&doc,&table(&doc,h)).unwrap().clone();
        let handles = block.entity_handles.clone();
        match tamper {
            0 => { let h = *handles.iter().find(|h|matches!(doc.get_entity(**h),Some(EntityType::Line(_)))).unwrap();
                let Some(EntityType::Line(l))=doc.get_entity_mut(h) else {panic!()};l.thickness=1.0; }
            1 => { let h = *handles.iter().find(|h|matches!(doc.get_entity(**h),Some(EntityType::Solid(_)))).unwrap();
                let Some(EntityType::Solid(s))=doc.get_entity_mut(h) else {panic!()};s.first_corner.z=1.0; }
            2 | 3 | 4 => { let h = picture_text_handles(&doc,&table(&doc,h))[0];
                let Some(EntityType::MText(t))=doc.get_entity_mut(h) else {panic!()};
                match tamper {2=>t.normal=Vector3::new(0.,1.,0.),3=>t.common.owner_handle=Handle::new(0x123456),_=>t.common.extended_data.clear()} }
            _ => doc.block_records.get_mut(&block.name).unwrap().entity_handles.reverse(),
        }
        doc.text_styles.get_mut("PLACEMENT_TXT").unwrap().width_factor=0.7;
        let saved=doc.clone();let payload=record(&doc,h).unwrap().unwrap().1;
        assert!(!super::super::rebuild_with(&mut doc,h,false,|d,h|d.refresh_table_block(h)));
        assert_eq!(doc,saved);
        assert!(!super::super::refresh_table_picture(&mut doc,h,false));
        assert_eq!(doc,saved);assert_eq!(record(&doc,h).unwrap().unwrap().1,payload);
        for intent in [super::super::CapturedTableIntent::RenewKnownEffects,super::super::CapturedTableIntent::RepairKnownBackground] {
            assert!(super::super::refresh_table_picture_in_candidate(&mut doc,h,false,intent).is_err());
            assert_eq!(doc,saved,"captured authorization must not bless edited/foreign members");
        }

        let before=table(&doc,h);let after=changed(&before);
        assert!(stage_table_placement(&mut doc,&before,&after,&[Some(0)]).is_err());
        assert_eq!(doc,saved);
    }
}

#[test]
fn metadata_only_renewal_requires_same_authoring_recipe_and_a_previous_known_proof() {
    for change in 0..5 {
        let (mut doc,h)=generated_without_anchors(true,false);
        match change {
            0 => { let mut t=table(&doc,h);t.columns[0].width+=1.;publish(&mut doc,h,t); }
            1 => { let mut t=table(&doc,h);t.base_style.as_mut().unwrap().text_height+=1.;publish(&mut doc,h,t); }
            2 => { let mut t=table(&doc,h);t.rows[0].cells[0].contents[0].color=document::Color::Rgb{r:1,g:2,b:3};publish(&mut doc,h,t); }
            3 => { let (_,mut p)=record(&doc,h).unwrap().unwrap();p.picture=None;write_payload(&mut doc,p).unwrap(); }
            _ => rewrite(&mut doc,h,|v|v["schema_version"]=json!(2)),
        }
        doc.text_styles.get_mut("PLACEMENT_TXT").unwrap().width_factor=0.7;
        let exact=doc.clone();
        assert!(!candidate_change(&mut doc,h,true,super::super::CapturedTableIntent::RenewKnownEffects).changed());
        assert_eq!(doc,exact,"metadata-only branch cannot adopt unknown proof or changed recipe");
    }
}


fn background_override(enabled: bool, color: document::Color) -> document::entities::CellStyle {
    let mut style = document::entities::CellStyle::new();
    style.property_flags = document::entities::CellStylePropertyFlags::BACKGROUND_COLOR;
    style.fill_enabled = enabled;
    style.background_color = color;
    style
}

// Oráculo de efeito independente: triângulos reais da TABLE direta contra
// triângulos reais de SOLID::to_render nativo sob a transformação real do INSERT da imagem própria.
// A expansão de cor é verificada explicitamente contra o contrato de bloco existente
// (ByBlock -> cor da entidade INSERT; layer0 ByLayer -> cor da camada do INSERT).
// Este é um oráculo do Model, não uma execução do renderizador de blocos da Scene.
type FillEffect = ([u32; 4], [f64; 6], f64);
fn fill_effect_summary(triangles: Vec<([f32; 4], Vec<[f64; 3]>)>) -> Vec<FillEffect> {
    let mut groups = BTreeMap::<[u32;4], Vec<[f64;3]>>::new();
    for (color, vertices) in triangles { groups.entry(color.map(f32::to_bits)).or_default().extend(vertices); }
    groups.into_iter().map(|(color, vertices)| {
        assert_eq!(vertices.len()%3,0);
        let mut bounds=[f64::INFINITY;6];
        for v in &vertices { for axis in 0..3 {bounds[axis]=bounds[axis].min(v[axis]);bounds[axis+3]=if bounds[axis+3]==f64::INFINITY {v[axis]} else {bounds[axis+3].max(v[axis])};} }
        let area=vertices.chunks_exact(3).map(|t| {
            let a=glam::DVec3::from_array(t[1])-glam::DVec3::from_array(t[0]);
            let b=glam::DVec3::from_array(t[2])-glam::DVec3::from_array(t[0]);a.cross(b).length()*0.5
        }).sum();
        (color,bounds,area)
    }).collect()
}
fn table_entity_color(doc: &Document, common: &document::entities::EntityCommon) -> [f32;4] {
    let raw=match common.color {
        document::Color::ByLayer => doc.layers.get(&common.layer).unwrap().color,
        color=>color,
    };
    crate::display::tess_util::aci_to_rgba(&raw)
}
fn direct_background_effect(doc:&Document,t:&Table)->Vec<FillEffect> {
    fill_effect_summary(crate::entities::table::tessellate_table(t,doc,false,table_entity_color(doc,&t.common),1.,1.,false)
        .into_iter().filter(|w|!w.fill_tris.is_empty())
        .map(|w|(w.color,w.fill_tris.iter().map(|p|p.map(f64::from)).collect())).collect())
}
fn picture_background_effect(doc:&Document,t:&Table)->Vec<FillEffect> {
    use crate::entities::traits::RenderConvertible;
    let mut active=t.clone();active.block_record_handle=Some(picture_record(doc,t).unwrap().handle);
    let host=EntityType::Table(Box::new(active));
    let uses=crate::entities::block_ref::entity_owned_block_uses(doc,&host,1.);
    let insert=&uses.iter().find(|u|u.active&&u.role==crate::entities::block_ref::BlockRole::TablePicture).unwrap().insert;
    let transform=crate::entities::block_ref::insert_transform(doc,insert);
    let insert_color=table_entity_color(doc,&insert.common);
    let layer_color=crate::display::tess_util::aci_to_rgba(&doc.layers.get(&insert.common.layer).unwrap().color);
    let triangles=picture_record(doc,t).unwrap().entity_handles.iter().filter_map(|h|{
        let EntityType::Solid(s)=doc.get_entity(*h)? else{return None;};
        let color=match s.common.color {
            document::Color::ByBlock=>insert_color,
            document::Color::ByLayer if s.common.layer=="0"=>layer_color,
            document::Color::ByLayer=>crate::display::tess_util::aci_to_rgba(&doc.layers.get(&s.common.layer).unwrap().color),
            color=>crate::display::tess_util::aci_to_rgba(&color),
        };
        let vertices=s.to_render(doc).unwrap().fill_tris.into_iter().map(|p|{
            let p=transform.matrix.transform_point(Vector3::new(p[0],p[1],p[2]));[p.x,p.y,p.z]
        }).collect();Some((color,vertices))
    }).collect();fill_effect_summary(triangles)
}
fn assert_background_authoring_unchanged(actual:&Table,before:&Table) {
    let mut actual=actual.clone();actual.block_name=before.block_name.clone();
    actual.block_record_handle=before.block_record_handle;actual.common.raw_record=before.common.raw_record.clone();
    assert_eq!(&actual,before,"only legitimate derived references may change");
}

#[test]
fn background_cascade_disabled_and_absent_match_direct_fill_without_flattening() {
    // Uma grade XY de inteiros exatos torna exata a igualdade de limites/área
    // transformados; não se usa quantização de geometria, épsilon novo nem normalização de posição.
    for active in [false,true] {for case in 0..18 {
        let (mut doc,h)=fixture(Vector3::new(100.,200.,30.));let mut t=table(&doc,h);
        t.block_record_handle=None;
        for c in &mut t.rows[0].cells {c.contents[0].geometry=None;}
        let colors=[document::Color::Rgb{r:11,g:22,b:33},document::Color::Rgb{r:44,g:55,b:66},document::Color::Rgb{r:77,g:88,b:99},document::Color::Rgb{r:101,g:112,b:123}];
        // 0 nenhum; 1 base; 2 linha>base; 3 coluna>linha; 4 célula>coluna;
        // 5 célula selecionada desativada; 6 propriedade ausente segue adiante;
        // 7/8 coluna/linha selecionada desativada; 9 base desativada;
        // 10/11/12 sem substituição -> tipo de linha legado de título/cabeçalho/dados do TableStyle;
        // 13..17 estilo moderno nomeado por tipo de linha/linha, célula>coluna>linha e alternativa para id inválido (fallback).
        if (1..10).contains(&case) {
            let base=t.base_style.as_mut().unwrap();base.property_flags|=document::entities::CellStylePropertyFlags::BACKGROUND_COLOR;
            base.fill_enabled=case!=9;base.background_color=colors[0];
        }
        if (2..9).contains(&case) {t.rows[0].style=Some(background_override(case!=8,colors[1]));}
        if (3..8).contains(&case) {t.columns[0].style=Some(background_override(case!=7,colors[2]));}
        if (4..7).contains(&case) {
            let mut cell=background_override(case!=5,colors[3]);
            if case==6 {cell.property_flags=document::entities::CellStylePropertyFlags::NONE;}
            t.rows[0].cells[0].style=Some(cell);
        }
        if case>=10 {
            let mut style=document::objects::TableStyle::new("FILL_ROLE");style.handle=doc.allocate_handle();
            style.title_row_style.fill_enabled=true;style.title_row_style.fill_color=colors[0];
            style.header_row_style.fill_enabled=true;style.header_row_style.fill_color=colors[1];
            style.data_row_style.fill_enabled=true;style.data_row_style.fill_color=colors[2];
            if case<13 {t.rows[0].style_id=case-9;} else {
                style.ensure_cell_styles(|_|t.base_style.as_ref().unwrap().text_style_handle.unwrap());
                for (id,named) in &mut style.modern_overrides {
                    named.cell_style.background_color=match *id {1=>colors[3],2=>colors[2],_=>colors[1]};
                }
                t.rows[0].style_id=1;
                match case {
                    13=>{},
                    14=>{t.rows[0].style_id=2;style.modern_overrides.iter_mut().find(|(id,_)|*id==2).unwrap().1.cell_style.background_color=document::Color::None;},
                    15=>{t.columns[0].style_id=2;t.rows[0].cells[0].style_id=3;},
                    16=>t.columns[0].style_id=2,
                    _=>{t.columns[0].style_id=2;t.rows[0].cells[0].style_id=999;},
                }
            }
            t.table_style_handle=Some(style.handle);
            doc.objects.insert(style.handle,ObjectType::TableStyle(Box::new(style)));
        }
        publish(&mut doc,h,t.clone());let expected=direct_background_effect(&doc,&t);
        register_table_placement_target(&mut doc,h).unwrap();
        assert!(super::super::refresh_table_picture(&mut doc,h,!active));
        let actual=table(&doc,h);assert_background_authoring_unchanged(&actual,&t);
        assert_eq!(picture_background_effect(&doc,&actual),expected,"case {case}, active {active}");
        let exact=doc.clone();let bytes=serde_json::to_vec(&doc).unwrap();let next=doc.next_handle();
        let recorder=doc.begin_entity_change_recording();assert!(!super::super::refresh_table_picture(&mut doc,h,!active));doc.end_entity_change_recording();
        assert!(recorder.take_before_images().is_empty());assert_eq!(doc,exact);assert_eq!(serde_json::to_vec(&doc).unwrap(),bytes);assert_eq!(doc.next_handle(),next);
    }}
}

#[test]
fn inherited_background_colors_follow_table_insert_entity_not_only_its_layer() {
    for fill in [document::Color::ByLayer,document::Color::ByBlock] {for explicit in [false,true] {
        let (mut doc,h)=fixture(Vector3::new(100.,200.,30.));
        let mut layer=document::tables::Layer::new("TABLE_COLOR");layer.handle=doc.allocate_handle();layer.color=document::Color::Rgb{r:10,g:80,b:140};doc.layers.add(layer).unwrap();
        doc.layers.get_mut("0").unwrap().color=document::Color::Rgb{r:200,g:10,b:20};
        let mut t=table(&doc,h);t.block_record_handle=None;t.common.layer="TABLE_COLOR".into();
        t.common.color=if explicit {document::Color::Rgb{r:30,g:180,b:70}} else {document::Color::ByLayer};
        for c in &mut t.rows[0].cells {c.contents[0].geometry=None;}
        let base=t.base_style.as_mut().unwrap();base.property_flags|=document::entities::CellStylePropertyFlags::BACKGROUND_COLOR;base.fill_enabled=true;base.background_color=fill;
        publish(&mut doc,h,t.clone());let expected=direct_background_effect(&doc,&t);assert!(!expected.is_empty());
        register_table_placement_target(&mut doc,h).unwrap();assert!(super::super::refresh_table_picture(&mut doc,h,false));
        let actual=table(&doc,h);assert_background_authoring_unchanged(&actual,&t);
        assert_eq!(picture_background_effect(&doc,&actual),expected,"fill {fill:?}, explicit {explicit}");
        // Se a cor do membro nativo for editada externamente para layer0 ByLayer,
        // a prova de forma integral precisa rejeitá-la em vez de recarimbá-la.
        let solid=*picture_record(&doc,&actual).unwrap().entity_handles.iter().find(|h|matches!(doc.get_entity(**h),Some(EntityType::Solid(_)))).unwrap();
        let Some(EntityType::Solid(s))=doc.get_entity_mut(solid) else {panic!()};s.common.color=document::Color::ByLayer;
        assert!(!picture_reusable(&doc,h));
        if explicit {assert_ne!(picture_background_effect(&doc,&actual),expected,"oracle distinguishes layer inheritance from entity inheritance");}
        let saved=doc.clone();let after=changed(&actual);assert!(stage_table_placement(&mut doc,&actual,&after,&[Some(0)]).is_err());assert_eq!(doc,saved);
    }}
}

#[test]
fn background_temporary_image_is_restored_on_failure_unwind_and_recorded_as_authoring() {
    for unwind in [false,true] {
        let (mut doc,h)=fixture(Vector3::ZERO);let mut t=table(&doc,h);
        let base=t.base_style.as_mut().unwrap();base.property_flags|=document::entities::CellStylePropertyFlags::BACKGROUND_COLOR;base.fill_enabled=true;base.background_color=document::Color::ByLayer;
        publish(&mut doc,h,t.clone());let original=doc.clone();let arc=doc.get_entity_arc(h).unwrap();
        let recorder=doc.begin_entity_change_recording();
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||super::super::rebuild_with(&mut doc,h,true,|d,h|{
            let Some(EntityType::Table(temporary))=d.get_entity(h) else {panic!()};
            let own=temporary.rows[0].cells[0].style.as_ref().unwrap();
            assert!(own.property_flags.contains(document::entities::CellStylePropertyFlags::BACKGROUND_COLOR));assert!(own.fill_enabled);assert_eq!(own.background_color,document::Color::ByBlock);
            if unwind {panic!("injected background builder failure");}false
        })));
        assert_eq!(result.is_err(),unwind);if !unwind {assert!(!result.unwrap());}
        doc.end_entity_change_recording();assert_eq!(doc,original);assert!(std::sync::Arc::ptr_eq(&arc,&doc.get_entity_arc(h).unwrap()));
        let images=recorder.take_before_images();let image=images.iter().find(|(key,_)|*key==h).unwrap().1.as_ref().unwrap();assert_eq!(image.as_ref(),&EntityType::Table(Box::new(t)));
    }
}


fn candidate_change(doc:&mut Document,h:Handle,preserve:bool,intent:super::super::CapturedTableIntent)->super::super::CapturedTableChange {
    super::super::refresh_table_picture_in_candidate(doc,h,preserve,intent).unwrap()
}
fn genuine_7766_document()->Document {
    let path=std::env::var_os("OCS_TABLE_7766_FIXTURE").map(std::path::PathBuf::from)
        .unwrap_or_else(||std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/table-picture-7766-base-fill.json"));
    let bytes=std::fs::read(&path).unwrap_or_else(|e|panic!("genuine old-source7766 fixture required at {}: {e}; never synthesize authority or skip",path.display()));
    serde_json::from_slice(&bytes).expect("approved7766 Document JSON")
}

#[test]
fn genuine_7766_background_is_not_repaired_by_routine_but_captured_repair_is_idempotent() {
    let mut doc=genuine_7766_document();
    let tables:Vec<_>=doc.entities().filter_map(|e|match e {EntityType::Table(t) if t.column_count()==7=>Some(t.common.handle),_=>None}).collect();
    assert_eq!(tables.len(),2,"public old fixture has two PartsLists, not TABLE1x2");
    for h in tables {
        let before=table(&doc,h);let preserve=before.block_record_handle.is_none();
        assert!(picture_reusable(&doc,h),"old complete proof really validates before repair");
        assert!(before.base_style.as_ref().unwrap().fill_enabled);
        assert_eq!(picture_record(&doc,&before).unwrap().entity_handles.iter().filter(|h|matches!(doc.get_entity(**h),Some(EntityType::Solid(_)))).count(),0);
        let exact=doc.clone();let rec=doc.begin_entity_change_recording();
        assert!(!super::super::refresh_table_picture(&mut doc,h,preserve));doc.end_entity_change_recording();
        assert!(rec.take_before_images().is_empty());assert_eq!(doc,exact);
        let expected=direct_background_effect(&doc,&before);assert!(!expected.is_empty());
        assert!(candidate_change(&mut doc,h,preserve,super::super::CapturedTableIntent::RepairKnownBackground).changed());
        let after=table(&doc,h);assert_background_authoring_unchanged(&after,&before);
        assert_fixture_fill_close(&picture_background_effect(&doc,&after),&expected);assert!(picture_reusable(&doc,h));
        let exact=doc.clone();let bytes=serde_json::to_vec(&doc).unwrap();let next=doc.next_handle();
        let rec=doc.begin_entity_change_recording();
        assert!(!candidate_change(&mut doc,h,preserve,super::super::CapturedTableIntent::RepairKnownBackground).changed());
        doc.end_entity_change_recording();assert!(rec.take_before_images().is_empty());
        assert_eq!(doc,exact);assert_eq!(serde_json::to_vec(&doc).unwrap(),bytes);assert_eq!(doc.next_handle(),next);
    }
}

fn assert_fixture_fill_close(actual:&[FillEffect],expected:&[FillEffect]) {
    assert_eq!(actual.len(),expected.len());
    for (a,b) in actual.iter().zip(expected) {
        assert_eq!(a.0,b.0,"contextual rendered colour");
        // As linhas da fixture são f64 não inteiros. O preenchimento direto da TABLE
        // é documentado como f32, enquanto a geometria SOLID é f64. Mantém a precisão
        // de coordenada 1e-5 existente; testes em cascata de grade inteira mantêm igualdade exata.
        for axis in 0..6 {assert!((a.1[axis]-b.1[axis]).abs()<1e-5,"fill bounds: {a:?} != {b:?}");}
        assert!((a.2-b.2).abs()<1e-5*b.2.abs().max(1.),"total filled area");
    }
}

#[test]
fn same_recipe_resource_stale_routine_is_exact_readonly_for_both_modes() {
    for active in [false,true] {
        let (mut doc,h)=generated_without_anchors(active,false);
        doc.text_styles.get_mut("PLACEMENT_TXT").unwrap().width_factor=0.7;
        assert!(!picture_reusable(&doc,h));
        let original=doc.clone();let bytes=serde_json::to_vec(&doc).unwrap();let next=doc.next_handle();
        let rec=doc.begin_entity_change_recording();
        for _ in 0..3 {assert!(!super::super::refresh_table_picture(&mut doc,h,!active));}
        doc.end_entity_change_recording();assert!(rec.take_before_images().is_empty());
        assert_eq!(doc,original);assert_eq!(serde_json::to_vec(&doc).unwrap(),bytes);assert_eq!(doc.next_handle(),next);
        assert!(candidate_change(&mut doc,h,!active,super::super::CapturedTableIntent::RenewKnownEffects).changed());
        assert!(picture_reusable(&doc,h));
    }
}

#[test]
fn resource_invalidated_anchor_eligibility_is_not_routine_authoring() {
    let (mut doc,h)=fixture(Vector3::ZERO);let before=table(&doc,h);let after=changed(&before);
    stage_table_placement(&mut doc,&before,&after,&[Some(0)]).unwrap();publish(&mut doc,h,after);
    assert!(super::super::refresh_table_picture(&mut doc,h,true));
    assert!(!record(&doc,h).unwrap().unwrap().1.anchors.is_empty());
    doc.text_styles.get_mut("PLACEMENT_TXT").unwrap().width_factor=0.7;
    let exact=doc.clone();let rec=doc.begin_entity_change_recording();
    assert!(!super::super::refresh_table_picture(&mut doc,h,true));doc.end_entity_change_recording();
    assert!(rec.take_before_images().is_empty());assert_eq!(doc,exact);
    assert!(candidate_change(&mut doc,h,true,super::super::CapturedTableIntent::RepairKnownBackground).changed());
    assert!(picture_reusable(&doc,h));
}

#[test]
fn active_picture_handle_without_codec_name_keeps_integral_proof_and_allows_next_edit() {
    let mut doc=genuine_7766_document();
    let h=doc.entities().find_map(|e|match e {
        EntityType::Table(t) if t.block_record_handle.is_some()=>Some(t.common.handle),_=>None,
    }).unwrap();
    assert!(candidate_change(&mut doc,h,false,super::super::CapturedTableIntent::RepairKnownBackground).changed());
    let before=table(&doc,h);
    let block=picture_record(&doc,&before).unwrap().handle;
    assert_eq!(before.block_record_handle,Some(block));assert!(!before.block_name.is_empty());
    // A saída real do leitor DWG observada em host005 tem identificador ativo mas não
    // tem o nome redundante. Isso não altera nenhum dado de autoria nem de membro/prova.
    let mut unnamed=before.clone();unnamed.block_name.clear();publish(&mut doc,h,unnamed.clone());
    assert_eq!(picture_record(&doc,&unnamed).unwrap().handle,block);
    assert!(picture_reusable(&doc,h));assert!(active_picture(&doc,&unnamed).unwrap());
    assert_eq!(picture_background_effect(&doc,&unnamed),picture_background_effect(&doc,&before));
    let exact=doc.clone();let next=doc.next_handle();let rec=doc.begin_entity_change_recording();
    assert!(!candidate_change(&mut doc,h,false,super::super::CapturedTableIntent::RepairKnownBackground).changed());
    doc.end_entity_change_recording();assert!(rec.take_before_images().is_empty());assert_eq!(doc,exact);assert_eq!(doc.next_handle(),next);
    let other=doc.entities().find_map(|e|match e {
        EntityType::Table(t) if t.common.handle!=h=>Some((t.block_name.clone(),picture_record(&doc,t).unwrap().handle)),_=>None,
    }).unwrap();
    let mut mismatch=unnamed.clone();mismatch.block_name=other.0.clone();
    assert!(picture_record(&doc,&mismatch).is_none(),"provided name must not contradict active handle");
    let mut foreign=doc.clone();let mut t=unnamed.clone();t.block_record_handle=Some(other.1);publish(&mut foreign,h,t.clone());
    assert!(!picture_reusable(&foreign,h));assert!(active_picture(&foreign,&t).is_err());
    let mut dangling=unnamed.clone();dangling.block_record_handle=Some(Handle::new(u64::MAX));
    assert!(picture_record(&doc,&dangling).is_none(),"invalid guard cannot fall back to a different record");
    let mut missing=unnamed.clone();missing.block_record_handle=None;
    assert!(picture_record(&doc,&missing).is_none(),"no handle and no name is not evidence of a picture");
    let mut after=unnamed.clone();after.set_cell_text(1,0,"12345");after.block_record_handle=None;after.block_name.clear();
    let origins:Vec<_>=(0..after.rows.len()).map(Some).collect();
    assert!(stage_table_placement(&mut doc,&unnamed,&after,&origins).unwrap());
    publish(&mut doc,h,after);
    assert!(candidate_change(&mut doc,h,false,super::super::CapturedTableIntent::GenerateAuthored).changed());
    assert_eq!(table(&doc,h).cell_text(1,0),Some("12345"));assert!(picture_reusable(&doc,h));
}

fn authentic_transport(case:&str,side:&str)->Document {
    let path=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/table-projection4/{case}-{side}.json"));
    serde_json::from_slice(&std::fs::read(&path).unwrap_or_else(|e|panic!("authentic transport {}: {e}",path.display()))).unwrap()
}

#[test]
fn effective_projection_keeps_unresolved_ids_and_opaque_words_but_aliases_writer_stale8() {
    use document::objects::{TableStyleFlags,NamedTableCellStyle};
    let source=authentic_transport("legacy-dxf","readback");let h=Handle::new(150);let t=table(&source,h);
    let exact=serde_json::to_vec(&source).unwrap();let next=source.next_handle();
    let style_handle=super::super::super::effective_table_style(&t,&source).unwrap().handle;
    let common=|doc:&Document|super::super::effective::common(&t,doc);
    let mut zero=source.clone();
    let Some(ObjectType::TableStyle(s))=zero.objects.get_mut(&style_handle) else {panic!()};
    s.flags=TableStyleFlags::from_bits_retain(s.flags.bits() & !8);s.modern_unknown_long1=0;
    let baseline=common(&zero);
    let mut stale=zero.clone();let Some(ObjectType::TableStyle(s))=stale.objects.get_mut(&style_handle) else {panic!()};
    s.flags=TableStyleFlags::from_bits_retain(s.flags.bits() | 8);s.modern_unknown_long1=8;
    assert_eq!(common(&stale),baseline,"writer explicitly strips only stale bit8");
    let (a,b)=one_atlas_generation(||(direct_semantics(&stale,&t),direct_semantics(&zero,&t)));assert_eq!(a,b);
    for arm in 0..5 {
        let mut opaque=zero.clone();let Some(ObjectType::TableStyle(s))=opaque.objects.get_mut(&style_handle) else {panic!()};
        match arm {
            0=>s.flags=TableStyleFlags::from_bits_retain(s.flags.bits() | 16),
            1=>s.modern_unknown_long1=16,
            2=>s.modern_unknown_byte^=1,
            3=>s.modern_unknown_long2^=1,
            _=>s.modern_style=Some(NamedTableCellStyle::default()),
        }
        assert_ne!(common(&opaque),baseline,"opaque TableStyle arm {arm} is not a default alias");
    }
    let image=super::super::effective::row_image(&t,&source,0,0);
    for arm in 0..3 {
        let mut unresolved=t.clone();match arm {0=>unresolved.rows[0].style_id=9999,1=>unresolved.columns[0].style_id=9999,_=>unresolved.rows[0].cells[0].style_id=9999}
        assert_ne!(super::super::effective::row_image(&unresolved,&source,0,0),image,"unresolved reference arm {arm} cannot authenticate by fallback");
    }
    let mut opaque=t.clone();opaque.base_style.as_mut().unwrap().content_property_flags|=0x4000_0000;
    assert_ne!(super::super::effective::row_image(&opaque,&source,0,0),image);
    assert_eq!(serde_json::to_vec(&source).unwrap(),exact);assert_eq!(source.next_handle(),next);
}
fn direct_semantics(doc:&Document,t:&Table)->String {
    format!("{:?}",crate::entities::table::tessellate_table(t,doc,false,[0.3,0.6,0.9,1.],1.,1.,false))
}
/// Executa `f` até que nenhum reset do atlas (de um teste paralelo) ocorra
/// durante a execução, para que os UVs de glifo comparados nela venham de uma única geração do atlas.
fn one_atlas_generation<T>(mut f:impl FnMut()->T)->T {
    loop {
        let generation=crate::text::sdf_atlas::generation();
        let value=f();
        if crate::text::sdf_atlas::generation()==generation {return value;}
    }
}
fn effective_payload(source:&Document,t:&Table,p:&Payload)->Payload {
    let mut effective=p.clone();let mut ctx=Context::new(source,t).unwrap();
    for a in &mut effective.anchors {a.inputs=ctx.cell(source,t,a.row,a.col).unwrap();}
    effective.schema_version=VERSION;effective.picture=None;effective
}

#[test]
fn implicit_current_style_is_pure_and_matches_explicit_native_binding() {
    let (mut doc,h)=fixture(Vector3::ZERO);
    let root=doc.header.named_objects_dict_handle;
    let Some(ObjectType::Dictionary(d))=doc.objects.get(&root) else {panic!()};let styles=d.get("ACAD_TABLESTYLE").unwrap();
    let mut style=document::objects::TableStyle::new("EFFECTIVE_CUSTOM");style.handle=doc.allocate_handle();style.owner_handle=styles;
    style.horizontal_margin=1.75;style.vertical_margin=0.5;style.data_row_style.text_height=4.25;
    style.title_row_style.fill_enabled=true;style.header_row_style.fill_enabled=true;style.data_row_style.fill_enabled=true;
    let handle=style.handle;doc.objects.insert(handle,ObjectType::TableStyle(Box::new(style)));
    let Some(ObjectType::Dictionary(d))=doc.objects.get_mut(&styles) else {panic!()};d.entries.push(("EFFECTIVE_CUSTOM".into(),handle));
    doc.header.current_table_style_name="EFFECTIVE_CUSTOM".into();
    let mut implicit=table(&doc,h);implicit.table_style_handle=None;
    let mut explicit=implicit.clone();explicit.table_style_handle=Some(handle);
    let exact=doc.clone();let next=doc.next_handle();
    assert_eq!(super::super::super::effective_table_style(&implicit,&doc).unwrap().handle,handle);
    let (a,b)=one_atlas_generation(||(direct_semantics(&doc,&implicit),direct_semantics(&doc,&explicit)));assert_eq!(a,b);
    let a=super::super::prepared_source(&implicit,&doc);let b=super::super::prepared_source(&explicit,&doc);
    assert_eq!(a,b,"temporary native image binds the same existing style");
    assert_eq!(super::super::effective::common(&implicit,&doc),super::super::effective::common(&explicit,&doc));
    assert_eq!(doc,exact);assert_eq!(doc.next_handle(),next);
    let mut zero=implicit.clone();let zero_style=zero.base_style.as_mut().unwrap();
    zero_style.property_flags|=document::entities::CellStylePropertyFlags::MARGIN_LEFT|document::entities::CellStylePropertyFlags::MARGIN_RIGHT
        |document::entities::CellStylePropertyFlags::MARGIN_TOP|document::entities::CellStylePropertyFlags::MARGIN_BOTTOM|document::entities::CellStylePropertyFlags::BACKGROUND_COLOR;
    zero_style.margin_left=0.0;zero_style.margin_right=0.0;zero_style.margin_top=0.0;zero_style.margin_bottom=0.0;zero_style.fill_enabled=false;
    assert!(!direct_background_effect(&doc,&implicit).is_empty());assert!(direct_background_effect(&doc,&zero).is_empty());
    let staged=super::super::prepared_source(&zero,&doc);let style=staged.rows[0].cells[0].style.as_ref().unwrap();
    assert_eq!([style.margin_left,style.margin_right,style.margin_top,style.margin_bottom],[0.;4]);assert!(!style.fill_enabled);
    assert_eq!(doc,exact);assert_eq!(doc.next_handle(),next);
    let mut invalid=implicit.clone();invalid.table_style_handle=Some(Handle::new(u64::MAX));
    assert!(super::super::super::effective_table_style(&invalid,&doc).is_none());
    invalid.table_style_handle=Some(Handle::NULL);assert!(super::super::super::effective_table_style(&invalid,&doc).is_none());
    doc.header.current_table_style_name="missing-current".into();
    assert_eq!(super::super::super::effective_table_style(&implicit,&doc).unwrap().name,"Standard");
}

#[test]
fn authentic_transport_effective_inputs_preserve_full_recipe_and_members_without_reattesting_v3() {
    for (case,handles) in [("genuine-dwg",vec![68,73]),("legacy-dxf",vec![150])] {
        let source=authentic_transport(case,"source");let readback=authentic_transport(case,"readback");
        let source_exact=source.clone();let readback_exact=readback.clone();
        for id in handles {
            let h=Handle::new(id);let before=table(&source,h);let after=table(&readback,h);
            let (_,payload)=record(&source,h).unwrap().unwrap();assert_eq!(payload.schema_version,LEGACY_VERSION);
            assert!(picture_reusable(&source,h),"authentic published old proof validates with the old algorithm");
            assert!(!picture_reusable(&readback,h),"transport-stale old identity is not silently recertified as4");
            let effective=effective_payload(&source,&before,&payload);
            let a=proof_for(&mut Context::new(&source,&before).unwrap(),&source,&before,&effective).unwrap();
            let b=proof_for(&mut Context::new(&readback,&after).unwrap(),&readback,&after,&effective).unwrap();
            assert_eq!(a,b,"full effective recipe/layout/member effects {case} source {id}");
            // Compara a imagem de geração de cada célula efetiva, incluindo as
            // margens/alinhamento/fonte/altura/preenchimento reais e a cadeia direta de bordas.
            for row in 0..before.rows.len() {for col in 0..before.columns.len() {
                assert_eq!(super::super::effective::row_image(&before,&source,row,col),super::super::effective::row_image(&after,&readback,row,col));
                assert_eq!(Context::new(&source,&before).unwrap().cell(&source,&before,row,col),Context::new(&readback,&after).unwrap().cell(&readback,&after,row,col));
            }}
            let mut foreign=readback.clone();let owner=picture_record(&foreign,&after).unwrap().handle;
            let member=picture_record(&foreign,&after).unwrap().entity_handles[0];
            foreign.get_entity_mut(member).unwrap().common_mut().owner_handle=Handle::NULL;
            assert!(!members_unchanged(&foreign,&after,payload.picture.as_ref().unwrap()));
            assert_ne!(owner,Handle::NULL);
            // Mudanças reais de layout/estilo/largura/fonte ainda precisam rejeitar a igualdade.
            let mut width=after.clone();width.columns[0].width+=3.0;
            assert_ne!(proof_for(&mut Context::new(&readback,&width).unwrap(),&readback,&width,&effective),Some(b.clone()));
            let mut changed=readback.clone();
            let name=changed.text_styles.iter().find(|s|s.name=="OCM_METRIC_1").map(|s|s.name.clone()).unwrap_or_else(||"Standard".into());
            changed.text_styles.get_mut(&name).unwrap().width_factor*=0.7;
            assert_ne!(proof_for(&mut Context::new(&changed,&after).unwrap(),&changed,&after,&effective),Some(b.clone()));
            let mut font=readback.clone();
            let old_font=font.text_styles.get(&name).unwrap().font_file.clone();
            font.text_styles.get_mut(&name).unwrap().font_file=if old_font=="romans" {"txt".into()} else {"romans".into()};
            assert_ne!(proof_for(&mut Context::new(&font,&after).unwrap(),&font,&after,&effective),Some(b.clone()));
            let mut style_doc=readback.clone();let style=super::super::super::effective_table_style(&after,&style_doc).unwrap().handle;
            let Some(ObjectType::TableStyle(style))=style_doc.objects.get_mut(&style) else {panic!()};
            style.title_row_style.text_color=document::Color::Index(1);style.header_row_style.text_color=document::Color::Index(1);style.data_row_style.text_color=document::Color::Index(1);
            for (_,named) in &mut style.modern_overrides {named.cell_style.content_format.content_color=document::Color::Index(1);}
            let (style_view,readback_view)=one_atlas_generation(||(direct_semantics(&style_doc,&after),direct_semantics(&readback,&after)));assert_ne!(style_view,readback_view,"real selected style colour affects rendering");
            assert_ne!(proof_for(&mut Context::new(&style_doc,&after).unwrap(),&style_doc,&after,&effective),Some(b));
        }
        assert_eq!(source,source_exact);assert_eq!(readback,readback_exact,"observation never edits transported data");
    }
}

#[test]
fn projection3_migrates_only_under_capture_then_roundtrips_twice_with_real_codecs() {
    use document::{Format,Dwg,Dxf};
    for (case,h) in [("genuine-dwg",Handle::new(68)),("legacy-dxf",Handle::new(150))] {
        let source=authentic_transport(case,"source");
        let before=table(&source,h);let mut routine=source.clone();let exact=routine.clone();let next=routine.next_handle();
        assert!(!super::super::refresh_table_picture(&mut routine,h,before.block_record_handle.is_none()));
        assert_eq!(routine,exact);assert_eq!(routine.next_handle(),next);
        let mut current=source.clone();
        assert!(candidate_change(&mut current,h,before.block_record_handle.is_none(),super::super::CapturedTableIntent::RepairKnownBackground).changed());
        assert_eq!(record(&current,h).unwrap().unwrap().1.schema_version,VERSION);assert!(picture_reusable(&current,h));
        assert_background_authoring_unchanged(&table(&current,h),&before);
        let exact=current.clone();assert!(!candidate_change(&mut current,h,before.block_record_handle.is_none(),super::super::CapturedTableIntent::RepairKnownBackground).changed());assert_eq!(current,exact);
        for codec in [&Dwg as &dyn Format,&Dxf as &dyn Format] {
            let mut doc=current.clone();
            for number in [12345,31] {
                let t=table(&doc,h);let mut cells=t.clone();cells.block_record_handle=None;
                let (bytes,losses)=codec.write(&doc).unwrap();assert!(losses.is_empty());
                let (mut back,losses)=codec.read(&bytes).unwrap();assert!(losses.is_empty());
                assert!(picture_reusable(&back,h),"{} {case}:4 survives transport without renewal",codec.name());
                let after=table(&back,h);let mut after_cells=after.clone();after_cells.block_record_handle=None;
                // Os UVs de glifo endereçam o atlas global do processo, que um teste
                // paralelo pode resetar; compara os dois lados dentro de uma geração do atlas.
                let (visible,transported)=one_atlas_generation(||(direct_semantics(&doc,&cells),direct_semantics(&back,&after_cells)));
                assert_eq!(transported,visible,"{} {case}: complete direct text/border/fill geometry",codec.name());
                let next=changed_number(&after,number);
                let origins:Vec<_>=(0..next.rows.len()).map(Some).collect();
                stage_table_placement(&mut back,&after,&next,&origins).unwrap();publish(&mut back,h,next);
                assert!(candidate_change(&mut back,h,false,super::super::CapturedTableIntent::GenerateAuthored).changed());assert!(picture_reusable(&back,h));
                doc=back;
            }
        }
        let mut stale=authentic_transport(case,"readback");let exact=stale.clone();
        assert!(super::super::refresh_table_picture_in_candidate(&mut stale,h,false,super::super::CapturedTableIntent::RepairKnownBackground).is_err());
        assert_eq!(stale,exact,"old stale bytes are never migrated just by rehashing4");
    }
}
fn changed_number(before:&Table,number:u32)->Table {
    let mut next=before.clone();next.set_cell_text(1,0,&number.to_string());next.block_record_handle=None;next.block_name.clear();next
}

#[test]
fn routine_never_mints_projection3_after_authoring_but_unregistered_and4_still_generate() {
    let mut old=authentic_transport("legacy-dxf","source");let h=Handle::new(150);
    let mut authored=table(&old,h);authored.columns[0].width+=5.0;authored.block_record_handle=None;publish(&mut old,h,authored);
    let exact=old.clone();let next=old.next_handle();let rec=old.begin_entity_change_recording();
    assert!(!super::super::refresh_table_picture(&mut old,h,true));old.end_entity_change_recording();
    assert_eq!(old,exact);assert_eq!(old.next_handle(),next);assert!(rec.take_before_images().is_empty());
    assert_eq!(record(&old,h).unwrap().unwrap().1.schema_version,LEGACY_VERSION);
    for registered in [false,true] {
        let (mut doc,h)=fixture(Vector3::ZERO);let mut t=table(&doc,h);t.block_record_handle=None;publish(&mut doc,h,t);
        if registered {register_table_placement_target(&mut doc,h).unwrap();}
        assert!(super::super::refresh_table_picture(&mut doc,h,true));
        let mut t=table(&doc,h);t.columns[0].width+=5.0;publish(&mut doc,h,t);
        assert!(super::super::refresh_table_picture(&mut doc,h,true),"normal authored generation remains enabled: registered={registered}");
        if registered {assert_eq!(record(&doc,h).unwrap().unwrap().1.schema_version,VERSION);} else {assert!(record(&doc,h).unwrap().is_none());}
    }
}

#[test]
fn invalid_explicit_style_never_becomes_none_or_mints_effective_proof() {
    for invalid in [Handle::NULL,Handle::new(u64::MAX)] {
        let (mut doc,h)=fixture(Vector3::ZERO);let mut t=table(&doc,h);t.table_style_handle=Some(invalid);publish(&mut doc,h,t.clone());
        register_table_placement_target(&mut doc,h).unwrap();let exact=doc.clone();let next=doc.next_handle();
        assert_eq!(super::super::prepared_source(&t,&doc).table_style_handle,Some(invalid));assert!(Context::new(&doc,&t).is_none());
        let rec=doc.begin_entity_change_recording();assert!(!super::super::refresh_table_picture(&mut doc,h,true));
        assert!(super::super::refresh_table_picture_in_candidate(&mut doc,h,true,super::super::CapturedTableIntent::GenerateAuthored).is_err());
        doc.end_entity_change_recording();assert!(rec.take_before_images().is_empty());assert_eq!(doc,exact);assert_eq!(doc.next_handle(),next);
    }
}

#[test]
fn migration_retains_unknown_legacy_fields_including_vector_center_and_future_payloads() {
    for field in ["top","picture","center","future"] {
        let mut doc=authentic_transport("legacy-dxf","source");let h=Handle::new(150);
        let (handle,p)=record(&doc,h).unwrap().unwrap();assert_eq!(p.schema_version,LEGACY_VERSION);assert!(!p.anchors.is_empty());
        let mut value=serde_json::to_value(&p).unwrap();
        match field {
            "top"=>value["future_field"]=json!({"preserve":"raw"}),
            "picture"=>value["picture"]["future_field"]=json!(true),
            "center"=>value["anchors"][0]["center"]["future_field"]=json!(17),
            "future"=>{value["schema_version"]=json!(99);value["opaque_future"]=json!(true);},
            _=>unreachable!(),
        }
        assert_eq!(value["checksum"],json!(p.checksum),"do not recompute the old checksum to hide unknown data");
        let Some(ObjectType::XRecord(record))=doc.objects.get_mut(&handle) else {panic!()};
        record.entries.truncate(1);record.entries.push(XRecordEntry::string(1,serde_json::to_string_pretty(&value).unwrap()));
        let exact=doc.clone();let bytes=serde_json::to_vec(&doc).unwrap();let next=doc.next_handle();let rec=doc.begin_entity_change_recording();
        assert!(!super::super::refresh_table_picture(&mut doc,h,false));
        let result=super::super::refresh_table_picture_in_candidate(&mut doc,h,false,super::super::CapturedTableIntent::RepairKnownBackground);
        if field=="future" {assert!(matches!(result,Ok(super::super::CapturedTableChange::NotApplicable(_))));} else {assert!(result.is_err());}
        doc.end_entity_change_recording();assert!(rec.take_before_images().is_empty());assert_eq!(doc,exact);assert_eq!(serde_json::to_vec(&doc).unwrap(),bytes);assert_eq!(doc.next_handle(),next);
    }
}
