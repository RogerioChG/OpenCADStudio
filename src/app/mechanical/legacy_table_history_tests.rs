//! Reprodução pública com DWG sintético: a reaplicação do histórico precisa preservar
//! a apresentação de TABLE criada pelo autor e a imagem resolvida, não só as strings da BOM.
use super::*;
use document::{entities::Table, objects::ObjectType, Document};
use serde::Serialize;
use serde_json::{json, Value};

const FIXTURE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/docs/mechanical/fixtures/f1/legacy-table-replay.dwg"
));
const FIXTURE_METADATA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/docs/mechanical/fixtures/f1/legacy-table-replay.json"
));

#[derive(Clone, Debug, Serialize)]
struct TextRun {
    text: String,
    font: String,
    origin: [f64; 3],
    height: f32,
    rotation: f32,
    advance: f32,
    color: [f32; 4],
    bold: bool,
}

#[derive(Clone, Debug, Serialize)]
struct Picture {
    runs: Vec<TextRun>,
    glyph_bounds: Option<[[f64; 3]; 2]>,
    glyph_vertices: usize,
    /// Só posições globais: UVs/profundidade do atlas/identidade do cache não são dados de aparência.
    glyph_positions: Vec<[f64; 3]>,
}

#[derive(Debug, Serialize)]
struct Frame {
    stage: String,
    author: Value,
    table: Value,
    table_style: Value,
    picture: Picture,
    baked_picture: Option<Picture>,
    generated_picture_valid: bool,
    picture_block_entities: Vec<Value>,
    entity_count: usize,
    balloons: Vec<Value>,
    resolved_cell_placements: Vec<Value>,
}

fn table(doc: &Document, handle: Handle) -> &Table {
    let Some(EntityType::Table(table)) = doc.get_entity(handle) else {
        panic!("missing fixture TABLE")
    };
    table
}

fn picture_record<'a>(
    doc: &'a Document,
    table: &Table,
) -> Option<&'a document::tables::BlockRecord> {
    table
        .block_record_handle
        .and_then(|h| doc.block_records.iter().find(|record| record.handle == h))
        .or_else(|| {
            (!table.block_name.is_empty())
                .then(|| doc.block_records.get(&table.block_name))
                .flatten()
        })
}

fn generated_picture_valid(doc: &Document, handle: Handle) -> bool {
    let Some(record) = picture_record(doc, table(doc, handle)) else {
        return false;
    };
    let texts: Vec<_> = record
        .entity_handles
        .iter()
        .filter_map(|h| match doc.get_entity(*h) {
            Some(EntityType::MText(text)) => Some(text),
            _ => None,
        })
        .collect();
    !texts.is_empty()
        && texts
            .iter()
            .all(|text| ocs_model::entities::table::picture::is_generated_picture_text(text, doc))
}

fn baked_picture(doc: &Document, handle: Handle) -> Option<Picture> {
    if !generated_picture_valid(doc, handle) {
        return None;
    }
    let record = picture_record(doc, table(doc, handle))?.handle;
    // Exercita o renderizador pré-calculado num clone do documento inteiro, preservando
    // proveniência/dono/pertencimento. O desenho vivo fica no modo de células do autor.
    let mut clone = doc.clone();
    let Some(EntityType::Table(table)) = clone.get_entity_mut(handle) else {
        return None;
    };
    table.block_record_handle = Some(record);
    Some(picture(&clone, handle))
}

/// Só a identidade da imagem e o suporte bruto são derivados. Alturas de linha, todos os estilos,
/// larguras, posições e conteúdo das células continuam dados exatos do autor neste oráculo.
fn author(table: &Table) -> Value {
    let mut value = serde_json::to_value(table).unwrap();
    let object = value.as_object_mut().unwrap();
    object.remove("block_record_handle");
    object.remove("block_name");
    object.remove("raw_record");
    if let Some(common) = object.get_mut("common").and_then(Value::as_object_mut) {
        common.remove("raw_record");
    }
    value
}

fn picture(doc: &Document, handle: Handle) -> Picture {
    // Este é o renderizador de entidades de verdade, incluindo o atalho do bloco
    // TablePicture. Chamar tessellate_table diretamente esconderia o defeito.
    let wires = crate::scene::convert::tess::tessellate_entity(
        doc,
        &Default::default(),
        None,
        [0.08, 0.08, 0.08, 1.],
        1.,
        None,
        doc.get_entity(handle).unwrap(),
        None,
        None,
        None,
        None,
        &Default::default(),
        Default::default(),
    );
    let mut runs: Vec<_> = wires
        .iter()
        .flat_map(|w| &w.searchable_text)
        .map(|run| TextRun {
            text: run.text.clone(),
            font: run.font.clone(),
            origin: run.origin,
            height: run.height,
            rotation: run.rotation,
            advance: run.adv_width,
            color: run.color,
            bold: run.bold,
        })
        .collect();
    runs.sort_by(|a, b| {
        a.text
            .cmp(&b.text)
            .then(a.font.cmp(&b.font))
            .then(a.origin[0].total_cmp(&b.origin[0]))
            .then(a.origin[1].total_cmp(&b.origin[1]))
            .then(a.origin[2].total_cmp(&b.origin[2]))
            .then(a.height.total_cmp(&b.height))
    });
    assert!(!runs.is_empty(), "fixture must exercise resolved text runs");
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut glyph_vertices = 0;
    let mut glyph_positions = vec![];
    for vertex in wires.iter().flat_map(|w| &w.text_verts) {
        glyph_vertices += 1;
        let mut position = [0.; 3];
        for axis in 0..3 {
            let p = f64::from(vertex.pos[axis]) + f64::from(vertex.pos_low[axis]);
            position[axis] = p;
            min[axis] = min[axis].min(p);
            max[axis] = max[axis].max(p);
        }
        glyph_positions.push(position);
    }
    sort_positions(&mut glyph_positions);
    Picture {
        runs,
        glyph_bounds: (glyph_vertices != 0).then_some([min, max]),
        glyph_vertices,
        glyph_positions,
    }
}

fn sort_positions(points: &mut [[f64; 3]]) {
    points.sort_by(|a, b| {
        a[0].total_cmp(&b[0])
            .then(a[1].total_cmp(&b[1]))
            .then(a[2].total_cmp(&b[2]))
    });
}

fn compare_positions(a: &[[f64; 3]], b: &[[f64; 3]]) -> bool {
    a.len() == b.len()
        && a.iter()
            .flatten()
            .zip(b.iter().flatten())
            .all(|(a, b)| a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-4)
}

fn frame(app: &OpenCADStudio, handle: Handle, stage: &str) -> Frame {
    let doc = &app.tabs[app.active_tab].scene.session.document;
    frame_document(doc, handle, stage)
}

fn frame_document(doc: &Document, handle: Handle, stage: &str) -> Frame {
    let table = table(doc, handle);
    let table_style = table
        .table_style_handle
        .and_then(|h| doc.objects.get(&h))
        .and_then(|object| {
            if let ObjectType::TableStyle(style) = object {
                Some(serde_json::to_value(style).unwrap())
            } else {
                None
            }
        })
        .unwrap_or(Value::Null);
    let picture_block_entities = picture_record(doc, table)
        .map(|record| {
            record
                .entity_handles
                .iter()
                .filter_map(|h| doc.get_entity(*h))
                .map(|e| serde_json::to_value(e).unwrap())
                .collect()
        })
        .unwrap_or_default();
    let mechanical::LoadedDocument::Known(model) = mechanical::load_document(doc).unwrap() else {
        panic!("fixture mechanical metadata")
    };
    let mut balloons = vec![];
    for balloon in model.balloons {
        let text = Handle::new(balloon.entity_id);
        balloons.push(serde_json::to_value(doc.get_entity(text).unwrap()).unwrap());
        let record = doc.xrecord(text, "OCS_MECHANICAL").unwrap();
        for code in [340, 341] {
            let h = record
                .entries
                .iter()
                .find(|e| e.code == code)
                .and_then(|e| e.value.as_handle())
                .unwrap();
            balloons.push(serde_json::to_value(doc.get_entity(h).unwrap()).unwrap());
        }
    }
    let resolved_cell_placements = table
        .rows
        .iter()
        .enumerate()
        .flat_map(|(row_index, row)| {
            row.cells
                .iter()
                .enumerate()
                .flat_map(move |(column_index, cell)| {
                    cell.contents.iter().enumerate().map(move |(content_index, content)| json!({
                "row": row_index, "column": column_index, "content": content_index,
                "cell_text": table.cell_text(row_index, column_index),
                "inline_geometry": content.geometry,
                "resolved_geometry": ocs_model::entities::table::resolved_content_geometry(
                    doc, table, row_index, column_index, cell, content_index),
            }))
                })
        })
        .collect();
    let result = Frame {
        stage: stage.into(),
        author: author(table),
        table: serde_json::to_value(table).unwrap(),
        table_style,
        picture: picture(doc, handle),
        baked_picture: baked_picture(doc, handle),
        generated_picture_valid: generated_picture_valid(doc, handle),
        picture_block_entities,
        entity_count: doc.entities().count(),
        balloons,
        resolved_cell_placements,
    };
    eprintln!(
        "TABLE_REPLAY_FRAME {}",
        serde_json::to_string(&result).unwrap()
    );
    if let Ok(folder) = std::env::var("OCM_TABLE_REPLAY_EVIDENCE_DIR") {
        let folder = std::path::Path::new(&folder);
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(
            folder.join(format!("{stage}.json")),
            serde_json::to_vec_pretty(&result).unwrap(),
        )
        .unwrap();
    }
    result
}

fn compare_runs(a: &[TextRun], b: &[TextRun]) -> bool {
    // Tolerância numérica só para o leiaute; os campos do autor são comparados exatamente.
    // Em particular, isto não pode aceitar height2.5 virando6 ou header+0.5.
    let near = |a: f64, b: f64| a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-4;
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.text == b.text
                && a.font == b.font
                && a.bold == b.bold
                && a.origin.iter().zip(b.origin).all(|(a, b)| near(*a, b))
                && near(a.height.into(), b.height.into())
                && near(a.rotation.into(), b.rotation.into())
                && near(a.advance.into(), b.advance.into())
                && a.color
                    .iter()
                    .zip(b.color)
                    .all(|(a, b)| near((*a).into(), b.into()))
        })
}

fn compare_picture(a: &Picture, b: &Picture) -> bool {
    compare_runs(&a.runs, &b.runs)
        && compare_positions(&a.glyph_positions, &b.glyph_positions)
        && match (a.glyph_bounds, b.glyph_bounds) {
            (None, None) => true,
            (Some(a), Some(b)) => a
                .iter()
                .flatten()
                .zip(b.iter().flatten())
                .all(|(a, b)| a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-4),
            _ => false,
        }
}

fn compare_unchanged_bom_text(a: &Picture, b: &Picture, initial: &Table) -> bool {
    // Só a célula item12 muda para12345 nesta fixture. As métricas de trechos de texto
    // também cobrem os textos inalterados da primeira coluna; a geometria fora dessa coluna
    // cobre todas as demais células sem adivinhar faixas de UV/atlas de glifo para trecho.
    let keep = |run: &&TextRun| run.text != "12" && run.text != "12345";
    let ar: Vec<_> = a.runs.iter().filter(keep).cloned().collect();
    let br: Vec<_> = b.runs.iter().filter(keep).cloned().collect();
    let (right, _) = ocs_model::entities::table::table_axes(initial);
    let outside_item = |p: &&[f64; 3]| {
        let d = [
            p[0] - initial.insertion_point.x,
            p[1] - initial.insertion_point.y,
            p[2] - initial.insertion_point.z,
        ];
        d[0] * f64::from(right.x) + d[1] * f64::from(right.y) + d[2] * f64::from(right.z)
            >= initial.columns[0].width + 1e-4
    };
    let ap: Vec<_> = a
        .glyph_positions
        .iter()
        .filter(outside_item)
        .copied()
        .collect();
    let bp: Vec<_> = b
        .glyph_positions
        .iter()
        .filter(outside_item)
        .copied()
        .collect();
    compare_runs(&ar, &br) && compare_positions(&ap, &bp)
}

#[test]
fn mechanical_legacy_table_update_replay_preserves_authored_presentation() {
    use sha2::Digest;
    let metadata: Value = serde_json::from_str(FIXTURE_METADATA).unwrap();
    assert_eq!(
        crate::io::recovery::hex_digest(sha2::Sha256::digest(FIXTURE)),
        metadata["sha256"].as_str().unwrap(),
        "public synthetic fixture hash"
    );
    let mut failures = vec![];
    for real_change in [false, true] {
        let label = if real_change { "renumber" } else { "update" };
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("legacy-table-replay.dwg");
        std::fs::write(&path, FIXTURE).unwrap();
        let mut app = OpenCADStudio::new_for_test();
        let opened = app.automation_op(&json!({"op":"open","path":path}).to_string());
        assert_eq!(opened["ok"], true, "{opened}");
        let doc = &app.tabs[app.active_tab].scene.session.document;
        let mechanical::LoadedDocument::Known(model) = mechanical::load_document(doc).unwrap()
        else {
            panic!("fixture mechanical metadata")
        };
        assert_eq!(model.parts_lists.len(), 1);
        let handle = Handle::new(model.parts_lists[0].entity_id);
        assert_eq!(handle.value(), 0x96, "public fixture TABLE identity");
        let initial = frame(&app, handle, &format!("{label}-01-opened"));
        let initial_table = table(&app.tabs[app.active_tab].scene.session.document, handle).clone();
        let mut expected_after = initial_table.clone();
        let mut expected_projection = None;
        if real_change {
            let row = rows(&app)
                .into_iter()
                .find(|row| row.item_number == 12)
                .expect("fixture item12");
            let id: u64 = row.occurrence_ids[0].parse().unwrap();
            let part = model
                .occurrences
                .iter()
                .find(|part| part.id.0 == id)
                .unwrap();
            let part = Handle::new(part.entity_ids[0]);
            let indices: Vec<_> = (1..expected_after.rows.len())
                .filter(|r| expected_after.cell_text(*r, 0) == Some("12"))
                .collect();
            assert_eq!(indices.len(), 1);
            expected_after.set_cell_text(indices[0], 0, "12345");
            // Controle de diagnóstico: preserva o Document aberto completo,
            // os recursos, a guarda da imagem e os caches de posicionamento. Só projeta o
            // único valor esperado; não roda Session, invalidação nem atualização.
            let mut expected_document = app.tabs[app.active_tab].scene.session.document.clone();
            let Some(EntityType::Table(expected_table)) = expected_document.get_entity_mut(handle)
            else {
                panic!("missing TABLE in complete expected Document clone")
            };
            expected_table.set_cell_text(indices[0], 0, "12345");
            expected_projection = Some(frame_document(
                &expected_document,
                handle,
                "renumber-00-expected-projection",
            ));
            select(&mut app, part);
            let _ = app.dispatch_command("OCMITEMNUMBER");
            text(&mut app, "12345");
            assert!(rows(&app).iter().any(|row| row.item_number == 12345));
        }
        let _ = app.dispatch_command("OCMUPDATE");
        text(&mut app, "APPLY");
        assert!(app.tabs[app.active_tab].active_cmd.is_none());
        let applied = frame(&app, handle, &format!("{label}-02-applied"));
        app.undo_active_tab();
        let undone = frame(&app, handle, &format!("{label}-03-undone"));
        app.redo_active_tab();
        let redone = frame(&app, handle, &format!("{label}-04-redone"));
        if let Some(expected) = &expected_projection {
            // Só evidência. As asserções existentes e sua tolerância permanecem
            // inalteradas, então isto não pode transformar o teste vermelho anterior em verde.
            let comparison = json!({
                "stage": "renumber-expected-projection-comparison",
                "initial_expected_unchanged_bom_text": compare_unchanged_bom_text(
                    &initial.picture, &expected.picture, &initial_table),
                "expected_applied_unchanged_bom_text": compare_unchanged_bom_text(
                    &expected.picture, &applied.picture, &initial_table),
                "expected_redone_unchanged_bom_text": compare_unchanged_bom_text(
                    &expected.picture, &redone.picture, &initial_table),
                "expected_applied_picture": compare_picture(&expected.picture, &applied.picture),
                "expected_redone_picture": compare_picture(&expected.picture, &redone.picture),
                "expected_applied_author": expected.author == applied.author,
                "initial_picture_handle": initial.table["block_record_handle"],
                "expected_picture_handle": expected.table["block_record_handle"],
                "applied_picture_handle": applied.table["block_record_handle"],
                "initial_expected_table_style": initial.table_style == expected.table_style,
                "expected_applied_table_style": expected.table_style == applied.table_style,
            });
            eprintln!(
                "TABLE_EXPECTED_PROJECTION {}",
                serde_json::to_string(&comparison).unwrap()
            );
            if let Ok(folder) = std::env::var("OCM_TABLE_REPLAY_EVIDENCE_DIR") {
                std::fs::write(
                    std::path::Path::new(&folder)
                        .join("renumber-expected-projection-comparison.json"),
                    serde_json::to_vec_pretty(&comparison).unwrap(),
                )
                .unwrap();
            }
        }
        let expected_after = author(&expected_after);
        for (name, actual, expected) in [
            ("apply author", &applied.author, &expected_after),
            ("undo author", &undone.author, &initial.author),
            ("redo author", &redone.author, &applied.author),
        ] {
            if actual != expected {
                failures.push(format!("{label}: {name} changed authored TABLE data"));
            }
        }
        for (name, a, b) in [
            ("undo picture", &initial.picture, &undone.picture),
            ("redo picture", &applied.picture, &redone.picture),
        ] {
            if !compare_picture(a, b) {
                failures.push(format!(
                    "{label}: {name} changed resolved TABLE text/layout"
                ));
            }
        }
        if !real_change && !compare_picture(&initial.picture, &applied.picture) {
            failures.push("update: apply changed resolved TABLE picture without BOM change".into());
        }
        if initial.balloons != undone.balloons || applied.balloons != redone.balloons {
            failures.push(format!(
                "{label}: balloon replay changed repaired components"
            ));
        }
        if real_change {
            for state in [&applied, &redone] {
                if !state.generated_picture_valid {
                    failures.push(format!(
                        "{}: public command did not generate a valid picture",
                        state.stage
                    ));
                }
                if !state
                    .baked_picture
                    .as_ref()
                    .is_some_and(|baked| compare_picture(&state.picture, baked))
                {
                    failures.push(format!("{}: baked/cells presentation differs", state.stage));
                }
                if !compare_unchanged_bom_text(&initial.picture, &state.picture, &initial_table) {
                    failures.push(format!(
                        "{}: unchanged BOM text/layout differs",
                        state.stage
                    ));
                }
            }
            if applied.picture_block_entities != redone.picture_block_entities {
                failures.push("renumber: redo changed generated picture entities".into());
            }
        }
        for state in [&applied, &undone, &redone] {
            if state.table_style != initial.table_style {
                failures.push(format!("{}: external TableStyle changed", state.stage));
            }
        }
        drop(app);
        drop(temporary);
    }
    width_property_case(&mut failures);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn width_property_case(failures: &mut Vec<String>) {
    const WIDTH_FIXTURE: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/mechanical/fixtures/f1/table-width-replay.dwg"
    ));
    let metadata: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/docs/mechanical/fixtures/f1/table-width-replay.json"
    )))
    .unwrap();
    use sha2::Digest;
    assert_eq!(
        crate::io::recovery::hex_digest(sha2::Sha256::digest(WIDTH_FIXTURE)),
        metadata["sha256"].as_str().unwrap()
    );
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("table-width-replay.dwg");
    std::fs::write(&path, WIDTH_FIXTURE).unwrap();
    let mut app = OpenCADStudio::new_for_test();
    let opened = app.automation_op(&json!({"op":"open","path":path}).to_string());
    assert_eq!(opened["ok"], true, "{opened}");
    // A reprodução pública pela GUI primeiro editou esta peça física existente.
    select(&mut app, Handle::new(0x8a));
    let _ = app.dispatch_command("OCMPARTEDIT");
    enter(&mut app);
    enter(&mut app);
    text(&mut app, "Alumínio");
    enter(&mut app);
    enter(&mut app);
    assert!(app.tabs[app.active_tab].active_cmd.is_none());
    let handle = Handle::new(0x96);
    let before = frame(&app, handle, "width-01-before");
    assert_eq!(before.author["columns"][2]["width"], 25.0);
    let result = app.automation_op(
        &json!({
            "protocol":1,"op":"set_properties","request_id":"mechanical-table-width-replay",
            "document_id":app.tabs[app.active_tab].id,"collection":"entities","handle":"96",
            "updates":[{"path":"/columns/2/width","expected":25.0,"value":40.0}]
        })
        .to_string(),
    );
    assert_eq!(result["ok"], true, "{result}");
    let applied = frame(&app, handle, "width-02-applied");
    app.undo_active_tab();
    let undone = frame(&app, handle, "width-03-undone");
    app.redo_active_tab();
    let redone = frame(&app, handle, "width-04-redone");
    assert_eq!(applied.author["columns"][2]["width"], 40.0);
    let mut expected_width = before.author.clone();
    expected_width["columns"][2]["width"] = json!(40.0);
    for (expected, actual) in expected_width["rows"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(applied.author["rows"].as_array().unwrap())
    {
        expected["height"] = actual["height"].clone();
    }
    if expected_width != applied.author {
        failures.push(
            "width: property edit changed fields beyond width and normal row auto-fit".into(),
        );
    }

    // A edição normal de propriedades pode legitimamente ajustar a altura das linhas.
    // A reaplicação do histórico precisa restaurar cada estado exato do autor, incluindo essas alturas resultantes.
    for (name, a, b) in [("undo", &before, &undone), ("redo", &applied, &redone)] {
        if a.author != b.author {
            failures.push(format!("width: {name} changed authored data"));
        }
        if !compare_picture(&a.picture, &b.picture) {
            failures.push(format!("width: {name} changed resolved picture"));
        }
        if a.balloons != b.balloons {
            failures.push(format!("width: {name} changed balloons"));
        }
    }
    for state in [&applied, &undone, &redone] {
        if state.table_style != before.table_style {
            failures.push(format!("{}: external TableStyle changed", state.stage));
        }
    }
    // Mudanças de largura podem requebrar/reposicionar trechos, mas não podem trocar em silêncio a
    // fonte/altura efetiva por texto substituto minúsculo. Associa pelo texto inalterado.
    for state in [&applied, &redone] {
        for run in &state.picture.runs {
            let matches: Vec<_> = before
                .picture
                .runs
                .iter()
                .filter(|r| r.text == run.text)
                .collect();
            if !matches.is_empty()
                && !matches
                    .iter()
                    .any(|r| r.font == run.font && (r.height - run.height).abs() <= 1e-4)
            {
                failures.push(format!(
                    "{}: effective font/height changed for {:?}: {}/{}",
                    state.stage, run.text, run.font, run.height
                ));
            }
            if !run.height.is_finite() || run.height < 2.49 {
                failures.push(format!(
                    "{}: tiny/nonfinite text {:?} height{}",
                    state.stage, run.text, run.height
                ));
            }
        }
    }
}

#[test]
fn mechanical_legacy_placement_supports_real_dwg_dxf_reopen_and_repeated_public_pin_edits() {
    for format in ["dwg", "dxf"] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("input.dwg");
        let saved = dir.path().join(format!("sidecar-roundtrip.{format}"));
        std::fs::write(&input, FIXTURE).unwrap();
        let mut app = OpenCADStudio::new_for_test();
        assert_eq!(
            app.automation_op(&json!({"op":"open","path":input}).to_string())["ok"],
            true
        );
        let mechanical::LoadedDocument::Known(model) =
            mechanical::load_document(&app.tabs[app.active_tab].scene.session.document).unwrap()
        else {
            panic!()
        };
        let h = Handle::new(model.parts_lists[0].entity_id);
        let initial_table = table(&app.tabs[app.active_tab].scene.session.document, h).clone();
        let initial = picture(&app.tabs[app.active_tab].scene.session.document, h);
        let occurrence = rows(&app)
            .into_iter()
            .find(|r| r.item_number == 12)
            .unwrap()
            .occurrence_ids[0]
            .parse::<u64>()
            .unwrap();
        let part = Handle::new(
            model
                .occurrences
                .iter()
                .find(|o| o.id.0 == occurrence)
                .unwrap()
                .entity_ids[0],
        );
        select(&mut app, part);
        let _ = app.dispatch_command("OCMITEMNUMBER");
        text(&mut app, "12345");
        assert!(rows(&app).iter().any(|r| r.item_number == 12345));
        assert!(compare_unchanged_bom_text(
            &initial,
            &picture(&app.tabs[app.active_tab].scene.session.document, h),
            &initial_table
        ));
        let payload_before = proposed_sidecar(&app.tabs[app.active_tab].scene.session.document, h);
        let payload_bytes_before =
            proposed_sidecar_bytes(&app.tabs[app.active_tab].scene.session.document, h);
        let mut expected_saved = table(&app.tabs[app.active_tab].scene.session.document, h).clone();
        for row in &mut expected_saved.rows {
            for cell in &mut row.cells {
                cell.geometry_data_flag = 3;
            }
        }
        assert_eq!(
            app.automation_op(&json!({"op":"save","path":saved}).to_string())["ok"],
            true
        );
        let live = &app.tabs[app.active_tab].scene.session.document;
        assert_eq!(
            proposed_sidecar(live, h),
            payload_before,
            "Save does not rewrite proof/payload"
        );
        assert_eq!(
            proposed_sidecar_bytes(live, h),
            payload_bytes_before,
            "joined UTF-8 payload bytes stay exact"
        );
        assert_eq!(
            author(table(live, h)),
            author(&expected_saved),
            "live Save changes only its documented geometry flag"
        );
        assert!(compare_unchanged_bom_text(
            &initial,
            &picture(live, h),
            &initial_table
        ));
        let bytes = serde_json::to_vec(live).unwrap();
        let next = live.next_handle();
        assert!(!ocs_model::entities::table::picture::refresh_table_picture(
            &mut app.tabs[app.active_tab].scene.session.document,
            h,
            true
        ));
        assert_eq!(
            serde_json::to_vec(&app.tabs[app.active_tab].scene.session.document).unwrap(),
            bytes
        );
        assert_eq!(
            app.tabs[app.active_tab]
                .scene
                .session
                .document
                .next_handle(),
            next
        );
        assert!(!app.tabs[app.active_tab].dirty);
        select(&mut app, part);
        let _ = app.dispatch_command("OCMITEMNUMBER");
        text(&mut app, "12");
        assert!(rows(&app).iter().any(|r| r.item_number == 12));
        app.undo_active_tab();
        app.redo_active_tab();
        assert!(compare_unchanged_bom_text(
            &initial,
            &picture(&app.tabs[app.active_tab].scene.session.document, h),
            &initial_table
        ));
        capture_mechanical_transport_diagnostic(&app,"legacy",format,"pre-save",&saved);
        // Salva de novo o estado público atual antes de abrir uma aplicação independente.
        assert_eq!(
            app.automation_op(&json!({"op":"save","path":saved}).to_string())["ok"],
            true
        );
        let transported_payload =
            proposed_sidecar(&app.tabs[app.active_tab].scene.session.document, h);
        let transported_bytes =
            proposed_sidecar_bytes(&app.tabs[app.active_tab].scene.session.document, h);

        capture_mechanical_transport_diagnostic(&app,"legacy",format,"post-save",&saved);
        close_saved_mechanical_editor(&mut app, &saved);
        let mut reopened = OpenCADStudio::new_for_test();
        let opened = reopened.automation_op(&json!({"op":"open","path":saved}).to_string());
        assert_eq!(opened["ok"], true, "{opened}");
        assert_reopened_mechanical_editor(&reopened, &saved, &opened);
        capture_mechanical_transport_diagnostic(&reopened,"legacy",format,"reopened",&saved);
        let doc = &reopened.tabs[reopened.active_tab].scene.session.document;
        let t = table(doc, h);
        let b = picture_record(doc, t).expect("transported generated picture");
        assert!(!b.entity_handles.is_empty());
        assert!(generated_picture_valid(doc, h));
        eprintln!(
            "TABLE reopen mode: handle={:?}, block={}, members={}",
            t.block_record_handle,
            t.block_name,
            b.entity_handles.len()
        );
        assert!(
            compare_unchanged_bom_text(&initial, &picture(doc, h), &initial_table),
            "DWG transport preserves unchanged visible placement"
        );
        assert_eq!(
            proposed_sidecar(doc, h),
            transported_payload,
            "typed NOD payload/proof transport"
        );
        assert_eq!(
            proposed_sidecar_bytes(doc, h),
            transported_bytes,
            "DWG/DXF payload bytes"
        );
        for number in [12345, 12] {
            let before = table(
                &reopened.tabs[reopened.active_tab].scene.session.document,
                h,
            )
            .clone();
            let mut expected = before.clone();
            // Localiza o item alterado pela ocorrência física persistida em vez
            // de supor o índice da linha; todas as outras strings/metadados das células ficam exatos.
            let mechanical::LoadedDocument::Known(m) = mechanical::load_document(
                &reopened.tabs[reopened.active_tab].scene.session.document,
            )
            .unwrap() else {
                panic!()
            };
            let current = m
                .try_bom()
                .unwrap()
                .into_iter()
                .find(|r| r.occurrence_ids.iter().any(|id| id.0 == occurrence))
                .unwrap()
                .item_number;
            let current = current.to_string();
            let row = (1..before.rows.len())
                .find(|r| before.cell_text(*r, 0) == Some(current.as_str()))
                .expect("row of the physical occurrence's current BOM item");
            expected.set_cell_text(row, 0, &number.to_string());
            select(&mut reopened, part);
            let _ = reopened.dispatch_command("OCMITEMNUMBER");
            text(&mut reopened, &number.to_string());
            report_reopened_mechanical_pin(&reopened, format, number);
            capture_mechanical_transport_diagnostic(&reopened,"legacy",format,&format!("after-pin-{number}"),&saved);
            assert!(rows(&reopened).iter().any(|r| r.item_number == number));
            let doc = &reopened.tabs[reopened.active_tab].scene.session.document;
            assert_eq!(author(table(doc, h)), author(&expected));
            let applied = picture(doc, h);
            assert!(compare_unchanged_bom_text(
                &initial,
                &applied,
                &initial_table
            ));
            reopened.undo_active_tab();
            reopened.redo_active_tab();
            assert!(
                compare_picture(
                    &applied,
                    &picture(
                        &reopened.tabs[reopened.active_tab].scene.session.document,
                        h
                    )
                ),
                "redo restores the exact applied representation"
            );
        }
    }
}

#[test]
fn mechanical_legacy_public_move_after_staging_preserves_block_bytes_members_allocator_and_replay()
{
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("move-after-staging.dwg");
    std::fs::write(&path, FIXTURE).unwrap();
    let mut app = OpenCADStudio::new_for_test();
    assert_eq!(
        app.automation_op(&json!({"op":"open","path":path}).to_string())["ok"],
        true
    );
    let mechanical::LoadedDocument::Known(m) =
        mechanical::load_document(&app.tabs[app.active_tab].scene.session.document).unwrap()
    else {
        panic!()
    };
    let h = Handle::new(m.parts_lists[0].entity_id);
    let occurrence = rows(&app)
        .into_iter()
        .find(|r| r.item_number == 12)
        .unwrap()
        .occurrence_ids[0]
        .parse::<u64>()
        .unwrap();
    let part = Handle::new(
        m.occurrences
            .iter()
            .find(|o| o.id.0 == occurrence)
            .unwrap()
            .entity_ids[0],
    );
    select(&mut app, part);
    let _ = app.dispatch_command("OCMITEMNUMBER");
    text(&mut app, "12345");
    assert!(rows(&app).iter().any(|r| r.item_number == 12345));
    let i = app.active_tab;
    let _baseline_guard = saved_mechanical_test_baseline(&mut app);
    select(&mut app, h);
    let before = table(&app.tabs[i].scene.session.document, h).clone();
    let initial = picture(&app.tabs[i].scene.session.document, h);
    let next = app.tabs[i].scene.session.document.next_handle();
    let structure = app.tabs[i].scene.session.document.snapshot_structure();
    let block = picture_record(&app.tabs[i].scene.session.document, &before)
        .unwrap()
        .clone();
    let members: Vec<_> = block
        .entity_handles
        .iter()
        .map(|h| {
            (
                *h,
                app.tabs[i]
                    .scene
                    .session
                    .document
                    .get_entity_arc(*h)
                    .unwrap(),
            )
        })
        .collect();
    let undo = app.tabs[i].history.undo_stack.len();
    let delta = Vector3::new(100.0, 200.0, 30.0);
    let _ = app.run_command_line("MOVE");
    if app.tabs[i].active_cmd.as_ref().is_some_and(|c| {
        c.selection_gathering()
            .is_some_and(|s| s.is_selection_gathering())
    }) {
        let _ = app.feed_command(StepInput::SelectionComplete(vec![h]));
    }
    let _ = app.feed_command(StepInput::Point(DVec3::ZERO));
    let _ = app.feed_command(StepInput::Point(DVec3::new(delta.x, delta.y, delta.z)));
    assert!(app.tabs[i].active_cmd.is_none());
    let mut expected = before.clone();
    expected.insertion_point = expected.insertion_point + delta;
    assert_eq!(
        author(table(&app.tabs[i].scene.session.document, h)),
        author(&expected)
    );
    assert!(app.tabs[i].dirty);
    assert_eq!(app.tabs[i].history.undo_stack.len(), undo + 1);
    assert_eq!(
        app.tabs[i].scene.session.document.snapshot_structure(),
        structure
    );
    assert_eq!(app.tabs[i].scene.session.document.next_handle(), next);
    assert_eq!(
        picture_record(
            &app.tabs[i].scene.session.document,
            table(&app.tabs[i].scene.session.document, h)
        )
        .unwrap(),
        &block
    );
    for (h, image) in &members {
        assert!(std::sync::Arc::ptr_eq(
            image,
            &app.tabs[i]
                .scene
                .session
                .document
                .get_entity_arc(*h)
                .unwrap()
        ));
    }
    let translate = |p: [f64; 3]| [p[0] + delta.x, p[1] + delta.y, p[2] + delta.z];
    let mut expected_picture = Picture {
        runs: initial
            .runs
            .iter()
            .cloned()
            .map(|mut r| {
                r.origin = translate(r.origin);
                r
            })
            .collect(),
        glyph_bounds: initial
            .glyph_bounds
            .map(|b| [translate(b[0]), translate(b[1])]),
        glyph_vertices: initial.glyph_vertices,
        glyph_positions: initial
            .glyph_positions
            .iter()
            .copied()
            .map(translate)
            .collect(),
    };
    sort_positions(&mut expected_picture.glyph_positions);
    let moved = picture(&app.tabs[i].scene.session.document, h);
    assert!(compare_picture(&expected_picture, &moved));
    app.undo_active_tab();
    assert!(!app.tabs[i].dirty);
    assert_eq!(
        author(table(&app.tabs[i].scene.session.document, h)),
        author(&before)
    );
    assert!(compare_picture(
        &initial,
        &picture(&app.tabs[i].scene.session.document, h)
    ));
    app.redo_active_tab();
    assert!(app.tabs[i].dirty);
    assert_eq!(
        author(table(&app.tabs[i].scene.session.document, h)),
        author(&expected)
    );
    assert!(compare_picture(
        &moved,
        &picture(&app.tabs[i].scene.session.document, h)
    ));
    assert_eq!(
        app.tabs[i].scene.session.document.snapshot_structure(),
        structure
    );
    assert_eq!(app.tabs[i].scene.session.document.next_handle(), next);
}

fn proposed_sidecar(doc: &Document, h: Handle) -> Value {
    serde_json::from_slice(&proposed_sidecar_bytes(doc, h)).unwrap()
}
fn proposed_sidecar_bytes(doc: &Document, h: Handle) -> Vec<u8> {
    let owner = doc
        .get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT")
        .unwrap();
    let Some(ObjectType::Dictionary(d)) = doc.objects.get(&owner) else {
        panic!()
    };
    let rec = d.get(&format!("T{:X}", h.value())).unwrap();
    let Some(ObjectType::XRecord(r)) = doc.objects.get(&rec) else {
        panic!()
    };
    let text: String = r
        .entries
        .iter()
        .filter_map(|e| (e.code == 1).then(|| e.value.as_string()).flatten())
        .collect();
    text.into_bytes()
}
