//! Consumidor combinado de ocs_io e ocs_session fora do grafo de dependências.
//! Veja run_real_io.py. Isto propositalmente não acrescenta dependência de ocs_io à sessão.
// ocs_io reexporta publicamente exatamente estes caminhos do modelo. Dá à fixture
// compartilhada o mesmo nome de fachada dos testes nativos da sessão, sem mudar manifestos.
extern crate ocs_io as ocs_model;
#[path = "fixture.rs"]
mod fixture;

#[test]
fn real_io_two_rewrites_selected_c2_versions() {
    let mut failures = Vec::new();
    let mut cases = 0;
    for (label, version) in fixture::VERSIONS {
        for extension in ["dwg", "dxf"] {
            // A perda de unidade do DWG R14 nativo é diagnosticada pelo próprio teste abaixo.
            if extension == "dwg" && version == document::DxfVersion::AC1014 {
                continue;
            }
            cases += 1;
            let result = std::panic::catch_unwind(|| {
                let fixture = fixture::build(version);
                fixture::assert_fixture(&fixture.document, &fixture.handles);
                let expected = fixture::snapshot(&fixture.document, &fixture.handles);
                let text_baselines: Vec<_> = fixture
                    .document
                    .entities()
                    .filter_map(|entity| {
                        let document::EntityType::Text(text) = entity else {
                            return None;
                        };
                        let origin = ocs_model::entities::text::text_run_placement_at_scale(
                            text,
                            &fixture.document,
                            1.0,
                        )
                        .origin;
                        Some((
                            text.common.handle,
                            text.insertion_point,
                            document::types::Vector3::new(
                                origin[0],
                                origin[1],
                                text.insertion_point.z,
                            ),
                        ))
                    })
                    .collect();
                assert_eq!(text_baselines.len(), 1, "fixture has one balloon TEXT");
                let mut first_raw_baselines = std::collections::BTreeMap::new();
                let mut document = fixture.document;
                for pass in 1..=2 {
                    let raw_before: std::collections::BTreeMap<_, _> = text_baselines
                        .iter()
                        .map(|(handle, _, _)| {
                            let Some(document::EntityType::Text(text)) =
                                document.get_entity(*handle)
                            else {
                                panic!("TEXT lost before save")
                            };
                            (*handle, text.insertion_point)
                        })
                        .collect();
                    fixture::clear_entity_cache(&mut document);
                    let bytes = ocs_io::io::save_to_bytes(&document.clone(), extension, version)
                        .unwrap_or_else(|error| {
                            panic!("save {extension} {label} pass {pass}: {error}")
                        });
                    let name = format!("real-io-{extension}-{label}-pass{pass}.{extension}");
                    fixture::retain(&name, &bytes);
                    document = ocs_io::io::load_bytes(&name, bytes).unwrap_or_else(|error| {
                        panic!("open {extension} {label} pass {pass}: {error}")
                    });
                    fixture::retain(
                        &format!("real-io-{extension}-{label}-pass{pass}-decoded.json"),
                        &serde_json::to_vec_pretty(&document).unwrap(),
                    );
                    assert_eq!(document.version, version);
                    fixture::assert_fixture(&document, &fixture.handles);
                    for (handle, initial_raw, expected_baseline) in &text_baselines {
                        let Some(document::EntityType::Text(text)) = document.get_entity(*handle)
                        else {
                            panic!("TEXT lost after save")
                        };
                        assert_eq!(text.insertion_point, *expected_baseline, "{extension} {label} pass {pass}: raw insertion must equal the pre-save resolved baseline, including Z");
                        if pass == 1 {
                            first_raw_baselines.insert(*handle, text.insertion_point);
                        } else {
                            assert_eq!(
                                text.insertion_point, first_raw_baselines[handle],
                                "raw baseline must remain exact from first to second reopen"
                            );
                        }
                        let record = serde_json::json!({"handle":handle.value(),"pass":pass,
                            "initial_raw":initial_raw,"raw_before":raw_before[handle],"raw_after":text.insertion_point,
                            "expected_pre_save_resolved_baseline":expected_baseline,
                            "semantic_anchor":ocs_model::entities::text::position(text),"alignment_point":text.alignment_point});
                        fixture::retain(
                            &format!("real-io-{extension}-{label}-pass{pass}-text-baseline.json"),
                            &serde_json::to_vec_pretty(&record).unwrap(),
                        );
                        println!("REAL_IO_TEXT_BASELINE {extension} {label} pass={pass} raw_before={:?} raw_after={:?} expected={expected_baseline:?} semantic_anchor={:?}", raw_before[handle], text.insertion_point, ocs_model::entities::text::position(text));
                    }
                    let actual = fixture::snapshot(&document, &fixture.handles);
                    fixture::retain(
                        &format!("real-io-{extension}-{label}-pass{pass}-semantic.json"),
                        &serde_json::to_vec_pretty(&actual).unwrap(),
                    );
                    assert_eq!(actual, expected, "real I/O {extension} {label} pass {pass}");
                    println!("REAL_IO {extension} {label} pass={pass} semantic=exact");
                }
            });
            if let Err(error) = result {
                let message = error
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| error.downcast_ref::<&str>().copied())
                    .unwrap_or("non-string panic");
                eprintln!("REAL_IO FAILURE {extension} {label}: {message}");
                failures.push(format!("{extension} {label}"));
            }
        }
    }
    assert_eq!(cases, 13, "explicit C2 capability profile");
    assert!(failures.is_empty(), "Real I/O matrix failed: {failures:?}");
}

#[test]
fn real_io_raw_legacy_r14_without_units_record_and_metric_guard() {
    use document::Format;
    let fixture = fixture::build(document::DxfVersion::AC1014);
    fixture::assert_fixture(&fixture.document, &fixture.handles);
    let expected = fixture::snapshot(&fixture.document, &fixture.handles);
    let mut document = fixture.document;
    for pass in 1..=2 {
        assert!(document
            .named_objects_dictionary()
            .unwrap()
            .get("OCS_HEADER_INSUNITS")
            .is_none());
        fixture::clear_entity_cache(&mut document);
        // Uma entrada legada não pode injetar o registro de compatibilidade do
        // adaptador de unidades por save_to_bytes. Sua prova positiva é uma tarefa separada.
        let bytes = document::Dwg.write(&document).unwrap().0;
        assert_eq!(&bytes[..6], b"AC1014");
        let name = format!("real-io-raw-legacy-r14-without-units-record-pass{pass}.dwg");
        fixture::retain(&name, &bytes);
        document = ocs_io::io::load_bytes(&name, bytes).unwrap();
        assert!(document
            .named_objects_dictionary()
            .unwrap()
            .get("OCS_HEADER_INSUNITS")
            .is_none());
        fixture::retain(
            &format!("{name}-decoded.json"),
            &serde_json::to_vec_pretty(&document).unwrap(),
        );
        fixture::assert_r14_incompatible(&document, &fixture.handles, &expected);
        println!("REAL_IO raw legacy DWG R14 pass={pass} without_units_record=true insertion_units=0 metric_annotations=refused payload_and_handles=exact");
    }
}

#[test]
fn real_io_unknown_and_corrupt_retained_without_semantic_edit() {
    use ocs_session::mechanical::{load_document, store_document, LoadedDocument};
    for (label, version) in fixture::VERSIONS {
        for extension in ["dwg", "dxf"] {
            for (kind, payload) in [
                (
                    "unknown",
                    "{\"schema_version\":999, \"future\":\"authorial-opaque-recipe\"}",
                ),
                ("corrupt", "{\"schema_version\":1,\"broken\":[AUTHORIAL"),
            ] {
                let mut document = fixture::build(version).document;
                fixture::replace_payload(&mut document, payload);
                for pass in 1..=2 {
                    let before = document.clone();
                    assert!(store_document(
                        &mut document,
                        &ocs_mechanical::MechanicalDocument::default()
                    )
                    .is_err());
                    assert_eq!(document, before);
                    let name = format!("real-io-{kind}-{extension}-{label}-pass{pass}.{extension}");
                    let bytes =
                        ocs_io::io::save_to_bytes(&document.clone(), extension, version).unwrap();
                    fixture::retain(&name, &bytes);
                    document = ocs_io::io::load_bytes(&name, bytes).unwrap();
                    assert_eq!(
                        fixture::payload(&document),
                        payload,
                        "{kind} {extension} {label} {pass}"
                    );
                    match kind {
                        "unknown" => assert_eq!(
                            load_document(&document).unwrap(),
                            LoadedDocument::Unknown {
                                schema_version: 999,
                                payload: payload.into()
                            }
                        ),
                        _ => assert!(load_document(&document).is_err()),
                    }
                    println!(
                        "REAL_IO {kind} {extension} {label} pass={pass} payload=exact edit=refused"
                    );
                }
            }
        }
    }
}
