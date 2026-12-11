//! Demonstração reprodutível do hospedeiro no F0, com oráculos CSV escritos à mão e idas e voltas físicas.
//! É deliberadamente separada do cenário de aceite F1 de vinte folhas.

#![cfg(not(target_arch = "wasm32"))]

use super::*;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
struct Fixture {
    sheet: String,
    ladder: Ladder,
    components: Vec<Component>,
}
#[derive(Deserialize)]
struct Ladder {
    width: f64,
    spacing: f64,
    rungs: u32,
    first_ref: u32,
}
#[derive(Deserialize)]
struct Component {
    symbol: String,
    x: f64,
    y: f64,
    values: BTreeMap<String, String>,
}

fn checked_op(app: &mut OpenCADStudio, op: &str, path: &Path) {
    let request = serde_json::json!({"op": op, "path": path}).to_string();
    let result = app.automation_op(&request);
    assert_eq!(
        result["ok"].as_bool(),
        Some(true),
        "{op} {}: {result}",
        path.display()
    );
}

fn ids(app: &OpenCADStudio, i: usize) -> Vec<(String, String, String)> {
    let mut ids: Vec<_> = app.tabs[i]
        .scene
        .session
        .document
        .entities()
        .filter_map(|entity| {
            let record = drawing::record_of(entity)?;
            assert!(el::record::is_guid(&record.id), "{record:?}");
            let place = match entity {
                EntityType::Line(line) => format!(
                    "{:.3},{:.3}-{:.3},{:.3}",
                    line.start.x, line.start.y, line.end.x, line.end.y
                ),
                EntityType::Insert(insert) => format!(
                    "{}@{:.3},{:.3}",
                    insert.block_name, insert.insert_point.x, insert.insert_point.y
                ),
                EntityType::Text(text) => format!("text {}", text.value),
                _ => String::new(),
            };
            Some((record.kind, place, record.id))
        })
        .collect();
    ids.sort();
    assert!(!ids.is_empty(), "demo has electrical objects with IDs");
    assert!(
        ids.iter().all(|(_, _, id)| !id.trim().is_empty()),
        "no blank GUID"
    );
    ids
}

fn reports(app: &OpenCADStudio, i: usize, out: &Path, prefix: &str) {
    use el::reports::{Report, ReportKind};
    let snap = app.electrical_snapshot(i);
    assert_eq!(snap.schematic.components.len(), 3);
    assert_eq!(snap.schematic.ladders.len(), 1);
    assert_eq!(snap.schematic.settings.sheet, "01");
    let mut symbols: Vec<_> = snap
        .schematic
        .components
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    symbols.sort();
    assert_eq!(symbols, ["HCR1", "HCR1", "HCR21"]);
    let component_ids: std::collections::HashSet<_> = snap
        .schematic
        .components
        .iter()
        .map(|component| {
            let insert = app.el_insert(i, component.key).expect("component insert");
            let record = drawing::record_of(&EntityType::Insert(insert)).expect("component XDATA");
            assert!(el::record::is_guid(&record.id));
            record.id
        })
        .collect();
    assert_eq!(component_ids.len(), 3, "each component has its own GUID");
    for (kind, name, expected) in [
        (
            ReportKind::BillOfMaterials,
            "bom",
            include_str!("../../../docs/electrical/demo/f0-bom.expected.csv"),
        ),
        (
            ReportKind::Component,
            "components",
            include_str!("../../../docs/electrical/demo/f0-components.expected.csv"),
        ),
    ] {
        let actual = Report::build(kind, &snap.schematic).to_csv();
        std::fs::write(out.join(format!("{prefix}-{name}.csv")), &actual)
            .expect("write actual CSV");
        assert_eq!(
            actual.replace("\r\n", "\n"),
            expected.replace("\r\n", "\n"),
            "{prefix}/{name}: authored oracle"
        );
    }
    let coil = snap
        .schematic
        .components
        .iter()
        .find(|c| c.tag == "K100" && c.role == el::symbols::Role::Parent)
        .unwrap();
    let insert = app.el_insert(i, coil.key).expect("coil insert");
    assert_eq!(
        insert
            .attributes
            .iter()
            .find(|a| a.tag == "XREFNO")
            .map(|a| a.value.as_str()),
        Some("102")
    );
}

#[test]
fn f0_demo_save_reopen_matches_authored_csv_and_preserves_guids() {
    let fixture: Fixture =
        serde_json::from_str(include_str!("../../../docs/electrical/demo/f0-demo.json"))
            .expect("versioned fixture");
    let temporary = tempfile::tempdir().expect("demo temp directory");
    // Nenhuma variável de ambiente é necessária. Uma pasta de saída explícita guarda
    // os artefatos para uma revisão posterior na GUI; o teste ainda verifica cada artefato.
    let output = if let Some(base) = std::env::var_os("OCS_UI_GATE_DEMO_DIR") {
        std::fs::create_dir_all(&base).expect("create demo output base");
        tempfile::Builder::new()
            .prefix("f0-demo-")
            .tempdir_in(base)
            .expect("fresh persistent demo directory")
            .keep()
    } else {
        temporary.path().to_path_buf()
    };
    let mut app = OpenCADStudio::new_for_test();
    assert_eq!(
        app.automation_op(r#"{"op":"new"}"#)["ok"].as_bool(),
        Some(true)
    );
    let i = app.active_tab;
    let mut settings = el::settings::Settings::default();
    settings.sheet = fixture.sheet;
    app.electrical(i, Request::Settings(settings));
    app.electrical(
        i,
        Request::InsertLadder(el::ladder::Ladder {
            origin: p(0.0, 0.0),
            width: fixture.ladder.width,
            spacing: fixture.ladder.spacing,
            rungs: fixture.ladder.rungs,
            first_ref: fixture.ladder.first_ref,
            increment: 1,
            show_refs: true,
            draw_rungs: true,
            phases: 1,
        }),
    );
    for component in fixture.components {
        app.electrical(
            i,
            Request::InsertComponent {
                symbol: component.symbol,
                at: p(component.x, component.y),
                values: component.values.into_iter().collect(),
            },
        );
    }
    app.finish_all_pending_history();
    reports(&app, i, &output, "before");
    let before = ids(&app, i);
    for extension in ["dwg", "dxf"] {
        let path = output.join(format!("f0-demo.{extension}"));
        assert!(
            !path.exists(),
            "a stale artifact cannot satisfy this execution"
        );
        checked_op(&mut app, "save", &path);
        assert!(path.is_file());
        assert!(std::fs::metadata(&path).expect("saved file metadata").len() > 0);
        let mut reopened = OpenCADStudio::new_for_test();
        checked_op(&mut reopened, "open", &path);
        let j = reopened.active_tab;
        assert_eq!(
            ids(&reopened, j),
            before,
            "{extension}: every kind/GUID preserved"
        );
        reports(&reopened, j, &output, extension);
    }
    eprintln!("Verified demo artifacts: {}", output.display());
}

#[test]
fn f0_demo_save_failure_is_an_error_and_creates_no_drawing() {
    let temporary = tempfile::tempdir().expect("failure fixture");
    let parent = temporary.path().join("parent-is-a-file");
    std::fs::write(&parent, b"preserve this file").expect("invalid destination fixture");
    let path = parent.join("must-not-exist.dwg");
    let mut app = OpenCADStudio::new_for_test();
    let request = serde_json::json!({"op":"save", "path":path}).to_string();
    let result = app.automation_op(&request);
    assert_eq!(result["ok"].as_bool(), Some(false), "{result}");
    assert!(
        !path.exists(),
        "a failed save cannot satisfy the artifact gate"
    );
    assert_eq!(std::fs::read(parent).unwrap(), b"preserve this file");
}
