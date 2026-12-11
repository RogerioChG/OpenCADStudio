//! Fixture autoral MEC-001. Incluída pelo teste de integração da sessão e pelo
//! harness opcional de E/S real; nenhum dado comercial de CAD ou de catálogo é usado.
#![allow(dead_code)]

use document::entities::{Circle, Line};
use document::objects::{ObjectType, XRecordEntry, XRecordValue};
use document::xdata::{ExtendedDataRecord, XDataValue};
use document::{Document, DxfVersion, EntityType, Handle};
use ocs_mechanical::{MechanicalDocument, PartProperties};
use ocs_session::mechanical::{load_document, store_document, LoadedDocument};
use serde_json::{json, Value};
use std::path::PathBuf;

pub const VERSIONS: [(&str, DxfVersion); 7] = [
    ("r14", DxfVersion::AC1014),
    ("2000", DxfVersion::AC1015),
    ("2004", DxfVersion::AC1018),
    ("2007", DxfVersion::AC1021),
    ("2010", DxfVersion::AC1024),
    ("2013", DxfVersion::AC1027),
    ("2018", DxfVersion::AC1032),
];

pub struct Fixture {
    pub document: Document,
    pub handles: Vec<Handle>,
    pub table: Handle,
    pub balloon: Handle,
}

fn properties(code: &str, description: &str) -> PartProperties {
    PartProperties {
        code: code.into(),
        revision: "A".into(),
        description: description.into(),
        material: "Aço autoral F0".into(),
        variant: "Métrico".into(),
    }
}

pub fn build(version: DxfVersion) -> Fixture {
    use ocs_session::mechanical;
    let mut session = ocs_session::Session::new();
    session.document = Document::with_version(version);
    mechanical::apply_metric_profile(&mut session).unwrap();
    let front = session
        .document
        .add_entity(EntityType::Line(Line::from_coords(0., 0., 0., 40., 0., 0.)))
        .unwrap();
    let side = session
        .document
        .add_entity(EntityType::Line(Line::from_coords(
            60., 0., 0., 60., 8., 0.,
        )))
        .unwrap();
    let bolt1 = session
        .document
        .add_entity(EntityType::Circle(Circle::from_coords(10., 0., 0., 3.)))
        .unwrap();
    let bolt2 = session
        .document
        .add_entity(EntityType::Circle(Circle::from_coords(30., 0., 0., 3.)))
        .unwrap();
    let plate = mechanical::reference_part(
        &mut session,
        &[front],
        properties("F0-PLACA-40", "Placa de apoio autoral"),
    )
    .unwrap();
    let bolt = mechanical::reference_part(
        &mut session,
        &[bolt1],
        properties("F0-PINO-6", "Pino liso autoral"),
    )
    .unwrap();
    mechanical::reference_part(
        &mut session,
        &[bolt2],
        properties("F0-PINO-6", "Pino liso autoral"),
    )
    .unwrap();
    mechanical::add_view(&mut session, &plate, &[side]).unwrap();
    let table = mechanical::create_parts_list(&mut session, [0., -20., 0.]).unwrap();
    let balloon =
        mechanical::create_balloon(&mut session, &bolt, [10., 0., 0.], [10., 20., 0.]).unwrap();
    assert!(mechanical::audit(&session).unwrap().is_empty());
    let circle = session
        .document
        .entities()
        .find_map(|entity| match entity {
            EntityType::Circle(circle) if circle.common.layer == "OCM_BALLOON" => {
                Some(circle.common.handle)
            }
            _ => None,
        })
        .unwrap();
    let leader = session
        .document
        .entities()
        .find_map(|entity| match entity {
            EntityType::Leader(leader) if leader.common.layer == "OCM_BALLOON" => {
                Some(leader.common.handle)
            }
            _ => None,
        })
        .unwrap();
    let model = model(&session.document);
    // Exercita também uma atualização pública de persistência sobre um STATE existente.
    store_document(&mut session.document, &model).unwrap();
    let mut document = session.document;
    ocs_session::block_metadata::ensure_application(&mut document, "OCS_F0_AUTHORIAL");
    let handles = vec![front, side, bolt1, bolt2, table, balloon, circle, leader];
    for (index, handle) in handles.iter().enumerate() {
        let role = [
            "physical-reference",
            "second-view",
            "physical-reference",
            "physical-reference",
            "parts-list",
            "balloon-text",
            "balloon-circle",
            "balloon-leader",
        ][index];
        let marker = json!({"fixture":"MEC-001-authorial-v1", "role":role, "entity":handle.value(),
            "recipe":"line-circle-text-leader-table/v1", "units":"mm"})
        .to_string();
        let record_handle = document.ensure_xrecord(*handle, "OCS_F0_AUTHORIAL");
        if let Some(ObjectType::XRecord(record)) = document.objects.get_mut(&record_handle) {
            record.entries = vec![XRecordEntry::string(1, marker)];
        }
        let mut xdata = ExtendedDataRecord::new("OCS_F0_AUTHORIAL");
        xdata.add_value(XDataValue::String(role.into()));
        xdata.add_value(XDataValue::String("MEC-001-authorial-v1".into()));
        document
            .get_entity_mut(*handle)
            .unwrap()
            .common_mut()
            .extended_data
            .add_record(xdata);
    }
    Fixture {
        document,
        handles,
        table,
        balloon,
    }
}

pub fn model(document: &Document) -> MechanicalDocument {
    match load_document(document).expect("decode public session STATE") {
        LoadedDocument::Known(model) => model,
        other => panic!("expected known mechanical model, got {other:?}"),
    }
}

pub fn state_handle(document: &Document) -> Handle {
    let dictionary = document
        .named_objects_dictionary()
        .unwrap()
        .get("OCS_MECHANICAL")
        .unwrap();
    match document.objects.get(&dictionary).unwrap() {
        ObjectType::Dictionary(dictionary) => dictionary.get("STATE").unwrap(),
        other => panic!("mechanical dictionary type: {other:?}"),
    }
}

pub fn payload(document: &Document) -> String {
    match document.objects.get(&state_handle(document)).unwrap() {
        ObjectType::XRecord(record) => record
            .entries
            .iter()
            .map(|entry| match &entry.value {
                XRecordValue::String(value) if entry.code == 1 => value.clone(),
                other => panic!("invalid STATE chunk: {other:?}"),
            })
            .collect(),
        other => panic!("STATE type: {other:?}"),
    }
}

pub fn replace_payload(document: &mut Document, payload: &str) {
    let handle = state_handle(document);
    match document.objects.get_mut(&handle).unwrap() {
        ObjectType::XRecord(record) => {
            record.entries = payload
                .chars()
                .collect::<Vec<_>>()
                .chunks(100)
                .map(|chunk| XRecordEntry::string(1, chunk.iter().collect::<String>()))
                .collect()
        }
        _ => unreachable!(),
    }
}

fn dictionary_snapshot(document: &Document, handle: Handle) -> Value {
    match document.objects.get(&handle).unwrap() {
        ObjectType::Dictionary(dictionary) => {
            let mut entries = dictionary.entries.clone();
            // O codec fixado acrescenta TABLECONTENT/TABLEGEOMETRY nativos sob
            // esta chave para DXF moderno. Não é uma aresta mecânica de autoria;
            // o significado/estilos centrais da TABLE e todas as arestas OCS são comparados abaixo.
            entries.retain(|(key, _)| key != "ACAD_XREC_ROUNDTRIP");
            entries.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            json!({"handle":handle.value(), "owner":dictionary.owner.value(),
            "hard_owner":dictionary.hard_owner, "entries":entries})
        }
        _ => panic!("expected dictionary at {handle}"),
    }
}

pub fn snapshot(document: &Document, handles: &[Handle]) -> Value {
    let entities: Vec<Value> = handles.iter().map(|handle| {
        let entity = document.get_entity(*handle).unwrap_or_else(|| panic!("lost entity {handle}"));
        let common = entity.common();
        let geometry = match entity {
            EntityType::Line(line) => json!({"line":[line.start,line.end]}),
            EntityType::Circle(circle) => json!({"circle":[circle.center],"radius":circle.radius}),
            EntityType::Text(text) => {
                let placement = ocs_model::entities::text::text_run_placement_at_scale(text, document, 1.0);
                let rendered = ocs_model::entities::text::to_render_at_scale(text, document, 1.0);
                let ocs_model::display::render_entity::RenderObject::Text(runs) = rendered.object else {
                    panic!("TEXT must produce actual display-model glyph geometry")
                };
                let world_glyphs: Vec<Value> = runs.iter().map(|run| {
                    let point = |p: &[f32; 2]| [run.origin[0] + f64::from(p[0]), run.origin[1] + f64::from(p[1]), text.insertion_point.z];
                    json!({"strokes":run.strokes.iter().map(|stroke| stroke.iter().map(point).collect::<Vec<_>>()).collect::<Vec<_>>(),
                        "fill":run.fill_tris.iter().map(point).collect::<Vec<_>>()})
                }).collect();
                assert!(runs.iter().any(|run| !run.strokes.is_empty() || !run.fill_tris.is_empty()), "fixture TEXT has no glyph geometry");
                // TEXT justificado tem uma âncora de alinhamento autoral e uma
                // inserção bruta de linha de base derivada. Salvar pode materializar
                // esta última; o consumidor de E/S real a comprova separadamente.
                json!({"text":text.value,"at":ocs_model::entities::text::position(text),
                    "alignment_point":text.alignment_point,"horizontal_alignment":text.horizontal_alignment,
                    "vertical_alignment":text.vertical_alignment,"height":text.height,"style":text.style,
                    "rotation":text.rotation,"width_factor":text.width_factor,"oblique_angle":text.oblique_angle,
                    "normal":text.normal,"resolved_origin":placement.origin,"world_glyphs":world_glyphs})
            },
            EntityType::Leader(leader) => json!({"leader":leader.vertices,"annotation":leader.annotation_handle,
                "style":leader.dimension_style,"text_height":leader.text_height,"arrow":leader.arrow_enabled}),
            EntityType::Table(table) => {
                let cells: Vec<Vec<String>> = (0..table.row_count()).map(|row| (0..table.column_count())
                    .map(|col| table.cell_text(row,col).unwrap_or_default().to_string()).collect()).collect();
                let styles: Vec<Vec<Value>> = (0..table.row_count()).map(|row| (0..table.column_count()).map(|col| {
                    let cell = table.legacy_layout_cell(row,col).unwrap();
                    let style = cell.style.as_ref();
                    let name = style.map(|style| style.text_style_handle.and_then(|handle|
                        document.text_styles.iter().find(|entry|entry.handle == handle).map(|entry|entry.name.clone())
                    ).unwrap_or_else(||style.text_style_name.clone()));
                    json!({"height":style.map(|style|style.text_height),"style":name})
                }).collect()).collect();
                json!({"table":cells,"at":table.insertion_point,
                    "effective_text_styles":styles,
                    "row_heights":table.rows.iter().map(|row| row.height).collect::<Vec<_>>(),
                    "column_widths":table.columns.iter().map(|column| column.width).collect::<Vec<_>>()})
            }
            other => panic!("fixture entity changed type: {other:?}"),
        };
        let dictionary = common.xdictionary_handle.expect("fixture entity dictionary retained");
        let mut records = match document.objects.get(&dictionary).unwrap() {
            ObjectType::Dictionary(dictionary) => dictionary.entries.clone(),
            _ => panic!("entity extension dictionary changed type"),
        };
        records.retain(|(key,_)| key != "ACAD_XREC_ROUNDTRIP");
        records.sort_by(|a,b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let markers: Vec<Value> = records.iter().map(|(key, record)| match document.objects.get(record).unwrap() {
            ObjectType::XRecord(value) => json!({"key":key,"handle":record.value(),"owner":value.owner.value(),
                "complete":value.entries_complete,"entries":value.entries}),
            _ => panic!("fixture marker changed type"),
        }).collect();
        json!({"handle":handle.value(),"owner":common.owner_handle.value(),"layer":common.layer,"geometry":geometry,
            "xdata":common.extended_data,"dictionary":dictionary_snapshot(document,dictionary),"markers":markers})
    }).collect();
    let mechanical_dictionary = document
        .named_objects_dictionary()
        .unwrap()
        .get("OCS_MECHANICAL")
        .unwrap();
    json!({"model":model(document),"payload":payload(document),"state_handle":state_handle(document).value(),
        "units":{"insertion":document.header.insertion_units,"measurement":document.header.measurement},
        "mechanical_text_style_handle":document.text_styles.get("OCM_METRIC_1").map(|style|style.handle),
        "dictionary":dictionary_snapshot(document,mechanical_dictionary),"entities":entities})
}

pub fn assert_fixture(document: &Document, handles: &[Handle]) {
    let expected: Value = serde_json::from_str(include_str!("expected.json")).unwrap();
    let model = model(document);
    assert_eq!(
        model.definitions.len() as u64,
        expected["definitions"].as_u64().unwrap()
    );
    assert_eq!(
        model.occurrences.len() as u64,
        expected["physical_occurrences"].as_u64().unwrap()
    );
    assert_eq!(
        model.views.len(),
        1,
        "second view must not create a physical occurrence"
    );
    assert_eq!(model.parts_lists.len(), 1);
    assert_eq!(model.balloons.len(), 1);
    let rows = model.bom().expect("valid fixture BOM");
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter()
            .find(|row| row.properties.code == "F0-PLACA-40")
            .unwrap()
            .quantity,
        1
    );
    assert_eq!(
        rows.iter()
            .find(|row| row.properties.code == "F0-PINO-6")
            .unwrap()
            .quantity,
        2
    );
    let existing = document
        .entities()
        .map(|entity| entity.common().handle.value())
        .collect();
    assert!(
        model.audit_with_entities(&existing).is_empty(),
        "fixture domain audit: {:?}",
        model.audit_with_entities(&existing)
    );
    assert_eq!(
        handles.len() as u64,
        expected["top_level_fixture_entities"].as_u64().unwrap()
    );
    let mut marked: Vec<Handle> = document
        .entities()
        .filter(|entity| {
            entity
                .common()
                .extended_data
                .get_record("OCS_F0_AUTHORIAL")
                .is_some()
        })
        .map(|entity| entity.common().handle)
        .collect();
    let mut expected_handles = handles.to_vec();
    marked.sort();
    expected_handles.sort();
    assert_eq!(
        marked, expected_handles,
        "fixture marker count/identity changed"
    );
    assert!(matches!(
        document.get_entity(Handle::new(model.parts_lists[0].entity_id)),
        Some(EntityType::Table(_))
    ));
    assert!(matches!(
        document.get_entity(Handle::new(model.balloons[0].entity_id)),
        Some(EntityType::Text(_))
    ));
    let Some(EntityType::Table(table)) =
        document.get_entity(Handle::new(model.parts_lists[0].entity_id))
    else {
        unreachable!()
    };
    assert_eq!(
        table.row_count() as u64,
        expected["table"]["rows"].as_u64().unwrap()
    );
    assert_eq!(
        table.column_count() as u64,
        expected["table"]["columns"].as_u64().unwrap()
    );
    for (column, header) in expected["table"]["headers"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        assert_eq!(table.cell_text(0, column), header.as_str());
    }
    for row in &rows {
        let index = rows
            .iter()
            .position(|candidate| candidate.key == row.key)
            .unwrap()
            + 1;
        assert_eq!(
            table.cell_text(index, 1),
            Some(row.properties.code.as_str())
        );
        assert_eq!(
            table.cell_text(index, 6),
            Some(row.quantity.to_string().as_str())
        );
    }
    for row in 0..table.row_count() {
        for column in 0..table.column_count() {
            let cell = table.legacy_layout_cell(row, column).unwrap();
            let style = cell
                .style
                .as_ref()
                .expect("effective metric TABLE text style");
            assert_eq!(
                style.text_height,
                expected["table"]["text_height_mm"].as_f64().unwrap(),
                "TABLE cell {row},{column} text height"
            );
            let name = style
                .text_style_handle
                .and_then(|handle| {
                    document
                        .text_styles
                        .iter()
                        .find(|entry| entry.handle == handle)
                        .map(|entry| entry.name.as_str())
                })
                .unwrap_or(style.text_style_name.as_str());
            assert_eq!(
                name,
                expected["table"]["text_style"].as_str().unwrap(),
                "TABLE cell {row},{column} text style"
            );
        }
    }
    for (index, key) in [(0, "front_length_mm"), (1, "side_length_mm")] {
        let Some(EntityType::Line(line)) = document.get_entity(handles[index]) else {
            panic!("reference/view must remain LINE")
        };
        assert_eq!(line.length(), expected["bom"][0][key].as_f64().unwrap());
    }
    for index in [2, 3] {
        let Some(EntityType::Circle(circle)) = document.get_entity(handles[index]) else {
            panic!("pin must remain CIRCLE")
        };
        assert_eq!(
            circle.radius,
            expected["bom"][1]["radius_mm"].as_f64().unwrap()
        );
    }
    let Some(EntityType::Text(text)) = document.get_entity(handles[5]) else {
        panic!("balloon must remain TEXT")
    };
    assert_eq!(
        text.height,
        expected["balloon_recipe"]["text_height_mm"]
            .as_f64()
            .unwrap()
    );
    let Some(EntityType::Circle(circle)) = document.get_entity(handles[6]) else {
        panic!("balloon circle lost")
    };
    assert_eq!(
        circle.radius,
        expected["balloon_recipe"]["radius_mm"].as_f64().unwrap()
    );
    let Some(EntityType::Leader(leader)) = document.get_entity(handles[7]) else {
        panic!("balloon LEADER lost")
    };
    assert_eq!(leader.annotation_handle, handles[5]);
    assert_eq!(leader.vertices.len(), 2);
    let marker = document
        .xrecord(handles[5], "OCS_MECHANICAL")
        .expect("balloon marker");
    for (code, expected_handle) in [(340, handles[6]), (341, handles[7])] {
        let entries: Vec<_> = marker
            .entries
            .iter()
            .filter(|entry| entry.code == code)
            .collect();
        assert_eq!(
            entries.len(),
            1,
            "balloon component inventory must be unique"
        );
        assert_eq!(
            entries[0].value,
            XRecordValue::Handle(expected_handle),
            "balloon component inventory must retain typed handle {code}"
        );
    }
    let mut session = ocs_session::Session::new();
    session.document = document.clone();
    assert!(
        ocs_session::mechanical::audit(&session).unwrap().is_empty(),
        "session audit: {:?}",
        ocs_session::mechanical::audit(&session).unwrap()
    );
}

pub fn evidence_path(name: &str) -> Option<PathBuf> {
    std::env::var_os("OCS_F0_EVIDENCE_DIR").map(|directory| {
        let directory = PathBuf::from(directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory.join(name)
    })
}

pub fn retain(name: &str, bytes: &[u8]) {
    if let Some(path) = evidence_path(name) {
        std::fs::write(path, bytes).unwrap();
    }
}

/// CadDocument::clone compartilha os Arcs das entidades; um clone sozinho não
/// invalida os caches de registros DWG decodificados. Uma passada mutável os desanexa/limpa explicitamente.
pub fn clear_entity_cache(document: &mut Document) {
    for entity in document.entities_mut() {
        entity.common_mut().raw_record = None;
    }
    assert!(document
        .entities()
        .all(|entity| entity.common().raw_record.is_none()));
}

/// Prova negativa de capacidade, mantida separada dos 13 casos aprovados em C2.
/// Ela permite exatamente a perda de unidade R14 observada e nenhuma outra perda semântica.
pub fn assert_r14_incompatible(document: &Document, handles: &[Handle], original: &Value) {
    use ocs_session::mechanical;
    assert_eq!(document.version, DxfVersion::AC1014);
    assert_eq!(
        document.header.insertion_units, 0,
        "R14 capability changed: rerun strict diagnostic before approving C2"
    );
    assert_eq!(document.header.measurement, 1);
    let mut expected = original.clone();
    expected["units"]["insertion"] = json!(0);
    assert_eq!(
        snapshot(document, handles),
        expected,
        "R14 must not lose any other authored data"
    );
    let mut session = ocs_session::Session::new();
    session.document = document.clone();
    let diagnostics = mechanical::audit(&session).unwrap();
    assert_eq!(
        diagnostics
            .iter()
            .map(|item| item.code.as_str())
            .collect::<Vec<_>>(),
        vec!["MEC_INVALID_UNITS"]
    );
    let before = session.document.clone();
    assert!(mechanical::apply_metric_profile(&mut session).is_err());
    assert_eq!(
        session.document, before,
        "must not infer millimeters on reopen"
    );
    assert!(mechanical::create_parts_list(&mut session, [0., -40., 0.]).is_err());
    assert_eq!(
        session.document, before,
        "TABLE metric guard must be atomic"
    );
    let occurrence = model(document).balloons[0].occurrence_id.0.to_string();
    assert!(
        mechanical::create_balloon(&mut session, &occurrence, [0., 0., 0.], [10., 10., 0.])
            .is_err()
    );
    assert_eq!(
        session.document, before,
        "balloon metric guard must be atomic"
    );
}
