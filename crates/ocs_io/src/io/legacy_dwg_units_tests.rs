//! Exercita os caminhos reais de disco/gravação atômica e de bytes. O codec DWG bruto
//! fixado, sozinho, ainda não tem o campo de cabeçalho INSUNITS no AC1014.
use super::*;
use document::entities::{Circle, Line};
use document::{DxfVersion, EntityType, Format, Handle};
use ocs_session::mechanical::{self, LoadedDocument, PartInput};

fn mechanical_drawing() -> (ocs_session::Session, Vec<Handle>, Handle) {
    let mut session = ocs_session::Session::new();
    session.document.version = DxfVersion::AC1014;
    mechanical::apply_metric_profile(&mut session).unwrap();
    let mut handles = vec![];
    let mut part = String::new();
    for (index, code) in ["PLACA-Á", "PINO", "PINO"].into_iter().enumerate() {
        let shape = if index == 0 {
            EntityType::Line(Line::new())
        } else {
            EntityType::Circle(Circle::from_coords(index as f64 * 10., 0., 0., 3.))
        };
        let handle = session.document.add_entity(shape).unwrap();
        handles.push(handle);
        part = mechanical::reference_part(
            &mut session,
            &[handle],
            PartInput {
                code: code.into(),
                material: "Aço".into(),
                description: "Peça autoral".into(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let view = session
        .document
        .add_entity(EntityType::Line(Line::new()))
        .unwrap();
    mechanical::add_view(&mut session, &part, &[view]).unwrap();
    handles.push(view);
    let table = mechanical::create_parts_list(&mut session, [30., -20., 0.]).unwrap();
    mechanical::create_balloon(&mut session, &part, [0.; 3], [10., 10., 0.]).unwrap();
    let Some(EntityType::Table(t)) = session.document.get_entity_mut(table) else {
        panic!()
    };
    t.set_column_width(2, 73.);
    t.set_cell_text(0, 1, "Código personalizado");
    handles = session
        .document
        .entities()
        .map(|entity| entity.common().handle)
        .collect();
    assert_eq!(handles.len(), 8);
    (session, handles, table)
}

#[test]
fn r14_two_physical_saves_and_reopens_preserve_units_mechanical_state_and_handles() {
    let temporary = tempfile::tempdir().unwrap();
    let directory = std::env::var_os("OCS_R14_EVIDENCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| temporary.path().to_owned());
    std::fs::create_dir_all(&directory).unwrap();
    let (mut session, handles, table) = mechanical_drawing();
    let state = mechanical::load_document(&session.document).unwrap();
    assert!(matches!(state, LoadedDocument::Known(_)));
    let mut compatibility_handle = None;
    for pass in 1..=2 {
        for entity in session.document.entities_mut() {
            entity.common_mut().raw_record = None;
        }
        let before = session.document.clone();
        let path = directory.join(format!("mechanical-r14-pass{pass}.dwg"));
        save_as_version(&session.document, &path, DxfVersion::AC1014).unwrap();
        assert!(
            session.document == before,
            "disk save mutated live document"
        );
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..6], b"AC1014");
        session.document = load_file(&path).unwrap();
        assert_eq!(session.document.version, DxfVersion::AC1014);
        assert_eq!(session.document.header.insertion_units, 4);
        assert_eq!(session.document.header.measurement, 1);
        assert_eq!(mechanical::load_document(&session.document).unwrap(), state);
        assert!(handles
            .iter()
            .all(|h| session.document.get_entity(*h).is_some()));
        assert!(mechanical::audit(&session).unwrap().is_empty());
        let rows = mechanical::bom(&session).unwrap();
        assert_eq!(rows.iter().map(|row| row.quantity).sum::<u64>(), 3);
        assert_eq!(
            rows.iter().find(|row| row.code == "PINO").unwrap().quantity,
            2
        );
        let Some(EntityType::Table(t)) = session.document.get_entity(table) else {
            panic!()
        };
        assert_eq!(t.columns[2].width, 73.);
        assert_eq!(t.cell_text(0, 1), Some("Código personalizado"));
        let handle = session
            .document
            .named_objects_dictionary()
            .unwrap()
            .get("OCS_HEADER_INSUNITS")
            .unwrap();
        if let Some(previous) = compatibility_handle {
            assert_eq!(handle, previous);
        }
        compatibility_handle = Some(handle);
        // Uma nova anotação métrica funciona após reabrir; a própria proteção
        // ainda exige unidades explícitas em milímetros e não é contornada.
        let mut probe = ocs_session::Session::new();
        probe.document = session.document.clone();
        mechanical::create_parts_list(&mut probe, [60., -20., 0.]).unwrap();
        std::fs::write(
            directory.join(format!("mechanical-r14-pass{pass}-decoded.json")),
            serde_json::to_vec_pretty(&session.document).unwrap(),
        )
        .unwrap();
        println!("R14 DISK pass={pass} path={} bytes={} INSUNITS=4 MEASUREMENT=1 domain=exact handles=8 audit=clean metric-guard=accepted", path.display(), bytes.len());
    }
}

#[test]
fn r14_byte_pipeline_preserves_unitless_and_nonmetric_values_without_inference() {
    for units in [0, 1, 6] {
        let mut doc = Document::with_version(DxfVersion::AC1014);
        doc.header.insertion_units = units;
        doc.header.measurement = 1; // de propósito, não é uma pista para o valor
        let handle = doc.add_entity(EntityType::Line(Line::new())).unwrap();
        for pass in 1..=2 {
            let before = doc.clone();
            let bytes = save_to_bytes(&doc, "dwg", DxfVersion::AC1014).unwrap();
            assert!(doc == before);
            assert_eq!(&bytes[..6], b"AC1014");
            doc = load_bytes("units-r14.dwg", bytes).unwrap();
            assert_eq!(doc.header.insertion_units, units);
            assert_eq!(doc.header.measurement, 1);
            assert!(doc.get_entity(handle).is_some());
            println!("R14 BYTES INSUNITS={units} pass={pass} exact-value=preserved");
        }
    }
}

#[test]
fn foreign_r14_without_compatibility_data_stays_unitless_and_future_record_refuses_save() {
    let (mut session, _, _) = mechanical_drawing();
    let bytes = document::Dwg.write(&session.document).unwrap().0;
    session.document = load_bytes("foreign-r14.dwg", bytes).unwrap();
    assert_eq!(session.document.header.insertion_units, 0);
    assert!(mechanical::create_parts_list(&mut session, [0.; 3]).is_err());
    let mut doc = Document::with_version(DxfVersion::AC1014);
    doc.header.insertion_units = 4;
    doc.add_entity(EntityType::Line(Line::new())).unwrap();
    ocs_save::prepare_legacy_dwg_units(&mut doc).unwrap();
    let handle = doc
        .named_objects_dictionary()
        .unwrap()
        .get("OCS_HEADER_INSUNITS")
        .unwrap();
    let Some(document::objects::ObjectType::XRecord(record)) = doc.objects.get_mut(&handle) else {
        panic!()
    };
    record.entries[0] =
        document::objects::XRecordEntry::new(70, document::objects::XRecordValue::Int16(99));
    let before = doc.clone();
    let temporary = tempfile::tempdir().unwrap();
    let path = temporary.path().join("protected.dwg");
    let original_bytes = b"existing destination must survive";
    std::fs::write(&path, original_bytes).unwrap();
    assert!(save_as_version(&doc, &path, DxfVersion::AC1014).is_err());
    assert_eq!(std::fs::read(path).unwrap(), original_bytes);
    assert!(doc == before);
    assert!(save_to_bytes(&doc, "dwg", DxfVersion::AC1014).is_err());
    assert!(doc == before);
}
