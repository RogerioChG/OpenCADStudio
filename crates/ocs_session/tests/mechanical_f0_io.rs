//! Prova de E/S do MEC-001 pelo codec de documento fixado e pela API pública de
//! persistência da sessão. Arquivos CAD reais são gerados quando OCS_F0_EVIDENCE_DIR está definida.
#[path = "../../../docs/mechanical/fixtures/f0/fixture.rs"]
mod fixture;

use document::{Dwg, Dxf, DxfVersion, Format};
use ocs_session::mechanical::{load_document, store_document, LoadedDocument};

fn two_rewrites(format: &dyn Format, version: DxfVersion, name: &str) {
    let fixture = fixture::build(version);
    fixture::assert_fixture(&fixture.document, &fixture.handles);
    let expected = fixture::snapshot(&fixture.document, &fixture.handles);
    fixture::retain(
        &format!("{name}-expected.json"),
        &serde_json::to_vec_pretty(&expected).unwrap(),
    );
    let mut document = fixture.document;
    for pass in 1..=2 {
        // Descarta o cache de registros brutos do leitor: a segunda gravação precisa exercitar o
        // codificador, e não apenas copiar byte a byte um registro DWG inalterado.
        document = document.clone();
        fixture::clear_entity_cache(&mut document);
        let (bytes, write_losses) = format
            .write(&document)
            .unwrap_or_else(|error| panic!("{name} write {pass}: {error}"));
        fixture::retain(
            &format!("{name}-pass{pass}.{}", format.extensions()[0]),
            &bytes,
        );
        assert!(
            write_losses.is_empty(),
            "{name} write {pass}: {write_losses:?}"
        );
        let (reopened, read_losses) = format
            .read(&bytes)
            .unwrap_or_else(|error| panic!("{name} reopen {pass}: {error}"));
        fixture::retain(
            &format!("{name}-pass{pass}-decoded.json"),
            &serde_json::to_vec_pretty(&reopened).unwrap(),
        );
        assert!(
            read_losses.is_empty(),
            "{name} reopen {pass}: {read_losses:?}"
        );
        assert_eq!(reopened.version, version, "{name}: target version changed");
        fixture::assert_fixture(&reopened, &fixture.handles);
        let actual = fixture::snapshot(&reopened, &fixture.handles);
        fixture::retain(
            &format!("{name}-pass{pass}-semantic.json"),
            &serde_json::to_vec_pretty(&actual).unwrap(),
        );
        assert_eq!(
            actual, expected,
            "{name} semantic/ID/handle/payload mismatch at reopen {pass}"
        );
        println!("F0 {name} pass={pass} bytes={} occurrences=3 views=1 quantities=1,2 handles=8 payload=exact", bytes.len());
        document = reopened;
    }
}

macro_rules! matrix {
    ($($test:ident: $format:expr, $version:ident;)+) => {$ (
        #[test] fn $test() { two_rewrites(&$format, DxfVersion::$version, stringify!($test)); }
    )+};
}
matrix! {
    dwg_2000: Dwg, AC1015; dwg_2004: Dwg, AC1018;
    dwg_2007: Dwg, AC1021; dwg_2010: Dwg, AC1024; dwg_2013: Dwg, AC1027; dwg_2018: Dwg, AC1032;
    dxf_r14: Dxf, AC1014; dxf_2000: Dxf, AC1015; dxf_2004: Dxf, AC1018;
    dxf_2007: Dxf, AC1021; dxf_2010: Dxf, AC1024; dxf_2013: Dxf, AC1027; dxf_2018: Dxf, AC1032;
}

#[test]
fn dwg_r14_incompatible_units_and_metric_guard() {
    // A sondagem estrita opcional continua útil ao investigar uma correção do codec.
    // O padrão é uma regressão de capacidade visível, nunca uma aprovação C2.
    if std::env::var_os("OCS_F0_STRICT_R14").is_some() {
        println!(
            "F0 STRICT_R14 opt-in: demanding C2 semantics from the excluded DWG R14 capability"
        );
        two_rewrites(&Dwg, DxfVersion::AC1014, "dwg_r14_strict");
        return;
    }
    let fixture = fixture::build(DxfVersion::AC1014);
    fixture::assert_fixture(&fixture.document, &fixture.handles);
    let expected = fixture::snapshot(&fixture.document, &fixture.handles);
    let mut document = fixture.document;
    assert_eq!(document.header.insertion_units, 4);
    for pass in 1..=2 {
        fixture::clear_entity_cache(&mut document);
        let (bytes, losses) = Dwg.write(&document).unwrap();
        assert!(losses.is_empty());
        assert_eq!(&bytes[..6], b"AC1014");
        fixture::retain(&format!("dwg-r14-capability-pass{pass}.dwg"), &bytes);
        document = Dwg.read(&bytes).unwrap().0;
        fixture::retain(
            &format!("dwg-r14-capability-pass{pass}-decoded.json"),
            &serde_json::to_vec_pretty(&document).unwrap(),
        );
        fixture::assert_r14_incompatible(&document, &fixture.handles, &expected);
        println!("F0 DWG R14 pass={pass} capability=incompatible insertion_units=0 metric_annotations=refused payload_and_handles=exact");
    }
}

#[test]
fn dwg_dxf_ac1032_exchange_preserves_semantics_twice_each() {
    let fixture = fixture::build(DxfVersion::AC1032);
    fixture::assert_fixture(&fixture.document, &fixture.handles);
    let expected = fixture::snapshot(&fixture.document, &fixture.handles);
    let mut document = fixture.document;
    // Duas gravações DWG e duas DXF no mesmo desenho, trocando de codec
    // a cada vez: isso prova o intercâmbio, além das regravações no mesmo formato.
    for (index, format) in [&Dwg as &dyn Format, &Dxf, &Dwg, &Dxf].iter().enumerate() {
        fixture::clear_entity_cache(&mut document);
        let (bytes, losses) = format.write(&document).unwrap();
        assert!(losses.is_empty());
        let name = format!("cross-ac1032-pass{}.{}", index + 1, format.extensions()[0]);
        fixture::retain(&name, &bytes);
        let (reopened, losses) = format.read(&bytes).unwrap();
        assert!(losses.is_empty());
        fixture::retain(
            &format!("{name}-decoded.json"),
            &serde_json::to_vec_pretty(&reopened).unwrap(),
        );
        fixture::assert_fixture(&reopened, &fixture.handles);
        assert_eq!(
            fixture::snapshot(&reopened, &fixture.handles),
            expected,
            "cross-format pass {}",
            index + 1
        );
        println!(
            "F0 cross-ac1032 pass={} format={} semantic=exact",
            index + 1,
            format.name()
        );
        document = reopened;
    }
}

#[test]
fn unknown_schema_retained_and_edit_refused_twice_each_format() {
    for (label, version) in fixture::VERSIONS {
        for format in [&Dwg as &dyn Format, &Dxf as &dyn Format] {
            let mut document = fixture::build(version).document;
            let unknown = "{\"schema_version\":999, \"future\":{\"opaque\":[1,2,3],\"recipe\":\"authorial-v99\"}}";
            fixture::replace_payload(&mut document, unknown);
            for pass in 1..=2 {
                let before = document.clone();
                assert!(store_document(
                    &mut document,
                    &ocs_mechanical::MechanicalDocument::default()
                )
                .is_err());
                assert_eq!(document, before, "unknown state edit must be atomic");
                assert_eq!(
                    load_document(&document).unwrap(),
                    LoadedDocument::Unknown {
                        schema_version: 999,
                        payload: unknown.into()
                    }
                );
                let (bytes, _) = format.write(&document.clone()).unwrap();
                fixture::retain(
                    &format!(
                        "unknown-{}-{label}-pass{pass}.{}",
                        format.name(),
                        format.extensions()[0]
                    ),
                    &bytes,
                );
                document = format.read(&bytes).unwrap().0;
                assert_eq!(
                    fixture::payload(&document),
                    unknown,
                    "{} {label} pass {pass} unknown payload",
                    format.name()
                );
                println!(
                    "F0 unknown {} {label} pass={pass} payload=exact edit=refused",
                    format.name()
                );
            }
        }
    }
}

#[test]
fn corrupt_payload_retained_and_edit_refused_twice_each_format() {
    for (label, version) in fixture::VERSIONS {
        for format in [&Dwg as &dyn Format, &Dxf as &dyn Format] {
            let mut document = fixture::build(version).document;
            let corrupt = "{\"schema_version\":1,\"definitions\":[BROKEN-authorial";
            fixture::replace_payload(&mut document, corrupt);
            for pass in 1..=2 {
                assert!(load_document(&document).is_err());
                let before = document.clone();
                assert!(store_document(
                    &mut document,
                    &ocs_mechanical::MechanicalDocument::default()
                )
                .is_err());
                assert_eq!(document, before, "corrupt state edit must be atomic");
                let (bytes, _) = format.write(&document.clone()).unwrap();
                fixture::retain(
                    &format!(
                        "corrupt-{}-{label}-pass{pass}.{}",
                        format.name(),
                        format.extensions()[0]
                    ),
                    &bytes,
                );
                document = format.read(&bytes).unwrap().0;
                assert_eq!(
                    fixture::payload(&document),
                    corrupt,
                    "{} {label} pass {pass} corrupt payload",
                    format.name()
                );
                assert!(load_document(&document).is_err());
                println!(
                    "F0 corrupt {} {label} pass={pass} payload=exact edit=refused",
                    format.name()
                );
            }
        }
    }
}

#[test]
fn incomplete_or_invalid_record_refuses_semantic_write_without_mutation() {
    use document::objects::{ObjectType, XRecordEntry};
    for incomplete in [false, true] {
        let mut document = fixture::build(DxfVersion::AC1032).document;
        let state = fixture::state_handle(&document);
        if let Some(ObjectType::XRecord(record)) = document.objects.get_mut(&state) {
            if incomplete {
                record.entries_complete = false;
            } else {
                record.entries = vec![XRecordEntry::string(2, "wrong group code")];
            }
        }
        let before = document.clone();
        assert!(load_document(&document).is_err());
        assert!(store_document(
            &mut document,
            &ocs_mechanical::MechanicalDocument::default()
        )
        .is_err());
        assert_eq!(document, before);
    }
}

#[test]
fn duplicate_domain_id_retained_and_edit_refused() {
    for format in [&Dwg as &dyn Format, &Dxf as &dyn Format] {
        let mut document = fixture::build(DxfVersion::AC1032).document;
        let mut invalid = fixture::model(&document);
        invalid.definitions.push(invalid.definitions[0].clone());
        let payload = serde_json::to_string(&invalid).unwrap();
        // Isto simula um desenho importado malformado, não uma gravação suportada.
        fixture::replace_payload(&mut document, &payload);
        for pass in 1..=2 {
            let before = document.clone();
            assert!(store_document(
                &mut document,
                &ocs_mechanical::MechanicalDocument::default()
            )
            .is_err());
            assert_eq!(document, before);
            assert!(fixture::model(&document)
                .audit()
                .iter()
                .any(|issue| issue.code.as_str() == "MEC_DUPLICATE_ID"));
            let (bytes, _) = format.write(&document.clone()).unwrap();
            fixture::retain(
                &format!(
                    "duplicate-id-{}-pass{pass}.{}",
                    format.name(),
                    format.extensions()[0]
                ),
                &bytes,
            );
            document = format.read(&bytes).unwrap().0;
            assert_eq!(fixture::payload(&document), payload);
        }
    }
}
