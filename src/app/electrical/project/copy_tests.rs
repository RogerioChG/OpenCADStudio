//! Oráculos independentes de cópia CAD: codecs DWG/DXF reais, sem aplicação/GPU/janela.
#![cfg(not(target_arch = "wasm32"))]
use super::*;
use crate::app::electrical::drawing;
use document::{entities::Text, tables::BlockRecord, types::Vector3, EntityType};
use project::{
    updates::{FileChange, Update},
    Manifest, Repository, Sheet,
};

fn run<F: std::future::Future>(f: F) -> F::Output {
    iced::futures::executor::block_on(f)
}
fn retain_zip(scenario: &str, bytes: &[u8]) {
    let Ok(root) = std::env::var("OCS_ELECTRICAL_COPY_ARTIFACT_DIR") else {
        return;
    };
    let dir = std::path::Path::new(&root).join(scenario);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project.zip"), bytes).unwrap();
    for (name, bytes) in project::package::decode(bytes).unwrap() {
        let path = dir.join("extracted").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}
fn xref(doc: &mut Document, name: &str, path: &str) {
    let mut record = BlockRecord::new(name);
    record.flags.is_xref = true;
    record.xref_path = path.into();
    doc.block_records.add(record).unwrap();
}
fn cad(label: &str, object: &db::Guid, function: &db::Guid) -> Document {
    let mut doc = Document::new();
    let mut app = document::tables::AppId::new(ocs_electrical::record::APP);
    app.handle = doc.allocate_handle();
    doc.app_ids.add(app).unwrap();
    let mut text = EntityType::Text(Text::with_value(label, Vector3::ZERO).with_height(2.0));
    drawing::set_record(
        &mut text,
        &ocs_electrical::record::Record::new("COMP", &object.to_string())
            .with("FUNCTION", function.to_string()),
    );
    doc.add_entity(text).unwrap();
    doc
}
fn save(doc: &Document, path: &str) -> Vec<u8> {
    ocs_save::serialize_document(doc, path.rsplit('.').next().unwrap()).unwrap()
}
fn parse(path: &str, bytes: &[u8]) -> Document {
    crate::io::load_bytes(path, bytes.to_vec()).unwrap()
}
fn reference(doc: &Document, name: &str) -> String {
    doc.block_records.get(name).unwrap().xref_path.clone()
}
fn identities(doc: &Document) -> Vec<(String, String)> {
    doc.entities()
        .filter_map(drawing::record_of)
        .map(|r| (r.id.clone(), r.get("FUNCTION").unwrap_or("").into()))
        .collect()
}
struct Fixture {
    _dir: tempfile::TempDir,
    session: Session,
    object: db::Guid,
    function: db::Guid,
}
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let object = project::guid().unwrap();
    let function = project::guid().unwrap();
    let mut manifest = Manifest::new("CAD copy oracle".into()).unwrap();
    for (i, path) in ["sheets/a.dwg", "sheets/b.dxf"].iter().enumerate() {
        manifest.sheets.push(Sheet {
            id: project::guid().unwrap(),
            path: path.to_string(),
            number: (i + 1).to_string(),
            drawing: format!("E{}", i + 1),
            description: format!("Folha {}", i + 1),
            folder: String::new(),
            section: String::new(),
            subsection: String::new(),
            overrides: Default::default(),
        });
    }
    let repo = Repository::new(
        dir.path()
            .join("source.ocep")
            .to_string_lossy()
            .into_owned(),
    )
    .unwrap();
    let mut session = run(repo.create(manifest)).unwrap();
    for (i, sheet) in session.manifest.sheets.iter().enumerate() {
        let doc = if i == 0 {
            cad("before", &object, &function)
        } else {
            Document::new()
        };
        let bytes = save(&doc, &sheet.path);
        if i == 0 {
            assert_eq!(
                identities(&parse(&sheet.path, &bytes)),
                vec![(object.to_string(), function.to_string())],
                "fixture must preserve registered electrical XDATA in first codec roundtrip"
            );
        }
        run(session.repo.write(&sheet.path, &bytes, None, true)).unwrap();
    }
    let f = db::Function {
        guid: function.clone(),
        device: None,
        definition: "coil".into(),
        role: db::FunctionRole::Standalone,
        placement: db::Placement::Placed {
            sheet: session.manifest.sheets[0].id.clone(),
            representation: object.clone(),
        },
        properties: Default::default(),
    };
    run(session.apply(vec![db::LogicalOp::PutFunction(f)])).unwrap();
    Fixture {
        _dir: dir,
        session,
        object,
        function,
    }
}
fn put(session: &Session, path: &str, doc: &Document) {
    run(session.repo.write(path, &save(doc, path), None, false)).unwrap();
}
fn files(session: &Session) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for path in std::iter::once(session.repo.filename().unwrap())
        .chain(std::iter::once(session.manifest.logical.as_str()))
        .chain(session.manifest.sheets.iter().map(|s| s.path.as_str()))
        .chain(session.manifest.dependencies.iter().map(String::as_str))
    {
        out.insert(path.into(), run(session.repo.read(path)).unwrap());
    }
    out
}

#[test]
fn real_codec_renames_sheets_and_nested_dependencies_without_changing_sources_or_guids() {
    let mut fx = fixture();
    let s = &mut fx.session;
    let mut a = cad("root", &fx.object, &fx.function);
    xref(&mut a, "B", "b.dxf");
    xref(&mut a, "NESTED", "../refs/nested.dwg");
    put(s, "sheets/a.dwg", &a);
    let b_object = project::guid().unwrap();
    let b_function = project::guid().unwrap();
    run(s.apply(vec![db::LogicalOp::PutFunction(db::Function {
        guid: b_function.clone(),
        device: None,
        definition: "contact".into(),
        role: db::FunctionRole::Standalone,
        placement: db::Placement::Placed {
            sheet: s.manifest.sheets[1].id.clone(),
            representation: b_object.clone(),
        },
        properties: Default::default(),
    })]))
    .unwrap();
    let mut b = cad("DXF identity", &b_object, &b_function);
    xref(&mut b, "A", "a.dwg");
    put(s, "sheets/b.dxf", &b);
    let mut nested = Document::new();
    xref(&mut nested, "INNER", "deep/inner.dxf");
    let image = nested.allocate_handle();
    let mut definition =
        document::objects::ImageDefinition::with_dimensions("textures/logo.png", 1, 1);
    definition.handle = image;
    nested.objects.insert(
        image,
        document::objects::ObjectType::ImageDefinition(definition),
    );
    let mut raster =
        document::entities::RasterImage::new("textures/logo.png", Vector3::ZERO, 1.0, 1.0);
    raster.definition_handle = Some(image);
    nested.add_entity(EntityType::RasterImage(raster)).unwrap();
    let mut inner = Document::new();
    xref(&mut inner, "A", "../../sheets/a.dwg");
    run(s
        .repo
        .write("refs/nested.dwg", &save(&nested, "nested.dwg"), None, true))
    .unwrap();
    run(s.repo.write(
        "refs/deep/inner.dxf",
        &save(&inner, "inner.dxf"),
        None,
        true,
    ))
    .unwrap();
    run(s.repo.write(
        "refs/textures/logo.png",
        b"copied resource bytes",
        None,
        true,
    ))
    .unwrap();
    let before = files(s);
    let nested_before = run(s.repo.read("refs/nested.dwg")).unwrap();
    let (zip, _) = run(capture(s, "copied/{index}-{drawing}")).unwrap();
    retain_zip("renamed-cycle", &zip);
    let out = project::package::decode(&zip).unwrap();
    let manifest = Manifest::parse(&out["project.ocep"]).unwrap();
    assert_eq!(
        manifest.sheets.iter().map(|s| &s.id).collect::<Vec<_>>(),
        s.manifest.sheets.iter().map(|s| &s.id).collect::<Vec<_>>()
    );
    assert_eq!(
        reference(&parse("a.dwg", &out["copied/001-E1.dwg"]), "B"),
        "002-E2.dxf"
    );
    assert_eq!(
        reference(&parse("b.dxf", &out["copied/002-E2.dxf"]), "A"),
        "001-E1.dwg"
    );
    assert_eq!(
        reference(&parse("inner.dxf", &out["refs/deep/inner.dxf"]), "A"),
        "../../copied/001-E1.dwg"
    );
    assert_eq!(&out["refs/textures/logo.png"], b"copied resource bytes");
    assert!(
        transmit::direct_dependencies(&parse("nested.dwg", &out["refs/nested.dwg"]), None)
            .iter()
            .any(|d| d.reference == "textures/logo.png")
    );
    assert_eq!(
        identities(&parse("a.dwg", &out["copied/001-E1.dwg"])),
        vec![(fx.object.to_string(), fx.function.to_string())]
    );
    assert_eq!(
        identities(&parse("b.dxf", &out["copied/002-E2.dxf"])),
        vec![(b_object.to_string(), b_function.to_string())]
    );
    let dest = tempfile::tempdir().unwrap();
    let copy = run(
        Repository::new(dest.path().join("copy.ocep").to_string_lossy().into_owned())
            .unwrap()
            .copy_independent(&zip, "Independent".into()),
    )
    .unwrap();
    assert_ne!(copy.manifest.id, s.manifest.id);
    assert_eq!(
        run(copy.repo.logical(&copy.manifest, json!({"op":"functions"}))).unwrap(),
        run(s.repo.logical(&s.manifest, json!({"op":"functions"}))).unwrap()
    );
    assert_eq!(files(s), before);
    assert_eq!(run(s.repo.read("refs/nested.dwg")).unwrap(), nested_before);
    // Verifica que a cópia se resolve sem a pasta de origem.
    drop(fx);
    let doc = parse("a.dwg", &run(copy.repo.read("copied/001-E1.dwg")).unwrap());
    assert!(dest
        .path()
        .join("copied")
        .join(reference(&doc, "B"))
        .is_file());
    assert!(dest
        .path()
        .join("copied")
        .join(reference(&doc, "NESTED"))
        .is_file());
}

#[test]
fn empty_pattern_normalizes_absolute_internal_references_in_current_and_pending_images() {
    let mut fx = fixture();
    let s = &mut fx.session;
    let absolute = s
        .repo
        .root()
        .join("sheets/b.dxf")
        .to_string_lossy()
        .into_owned();
    let mut before = cad("before", &fx.object, &fx.function);
    xref(&mut before, "B", &absolute);
    put(s, "sheets/a.dwg", &before);
    let mut after = before.clone();
    after
        .add_entity(EntityType::Text(Text::with_value("after", Vector3::ZERO)))
        .unwrap();
    let sheet = s.manifest.sheets[0].clone();
    let task = run(s.queue_update(
        "rename-free",
        Update {
            files: vec![FileChange {
                sheet: sheet.id.clone(),
                path: sheet.path.clone(),
                before: save(&before, &sheet.path),
                after: save(&after, &sheet.path),
            }],
            forward: vec![],
            reverse: vec![],
        },
    ))
    .unwrap();
    let source = files(s);
    for pattern in ["", "sheets/{name}"] {
        let (zip, _) = run(capture(s, pattern)).unwrap();
        retain_zip(
            if pattern.is_empty() {
                "no-rename"
            } else {
                "unchanged-pattern"
            },
            &zip,
        );
        let out = project::package::decode(&zip).unwrap();
        assert_eq!(
            reference(&parse("a.dwg", &out[&sheet.path]), "B"),
            "b.dxf",
            "current image must not refer to source root"
        );
        let dest = tempfile::tempdir().unwrap();
        let mut restored = run(Repository::new(
            dest.path()
                .join("restore.ocep")
                .to_string_lossy()
                .into_owned(),
        )
        .unwrap()
        .restore(&zip))
        .unwrap();
        let task_value = run(restored
            .repo
            .logical(&restored.manifest, json!({"op":"task","guid":task})))
        .unwrap();
        let pending: db::PendingTask = serde_json::from_value(task_value).unwrap();
        let update: Update = serde_json::from_str(&pending.payload).unwrap();
        for bytes in [&update.files[0].before, &update.files[0].after] {
            assert_eq!(reference(&parse("a.dwg", bytes), "B"), "b.dxf");
        }
        run(restored.recover_update(&task)).unwrap();
    }
    assert_eq!(files(s), source);
}

#[test]
fn renamed_pending_update_restores_and_recovers_with_consistent_codec_versions() {
    let mut fx = fixture();
    let s = &mut fx.session;
    let sheet = s.manifest.sheets[0].clone();
    let mut before = cad("before", &fx.object, &fx.function);
    xref(&mut before, "B", "b.dxf");
    let mut after = before.clone();
    after
        .add_entity(EntityType::Text(Text::with_value("after", Vector3::ZERO)))
        .unwrap();
    let before = save(&before, &sheet.path);
    let after = save(&after, &sheet.path);
    run(s.repo.write(&sheet.path, &before, None, false)).unwrap();
    let task = run(s.queue_update(
        "CAD-update",
        Update {
            files: vec![FileChange {
                sheet: sheet.id.clone(),
                path: sheet.path.clone(),
                before: before.clone(),
                after: after.clone(),
            }],
            forward: vec![db::LogicalOp::SetProperty {
                key: "completed".into(),
                value: Some("yes".into()),
            }],
            reverse: vec![],
        },
    ))
    .unwrap();
    run(s
        .repo
        .write(&sheet.path, &after, Some(&project::hash(&before)), false))
    .unwrap(); // publicação parcial
    let source = files(s);
    let (zip, _) = run(capture(s, "moved/{index}")).unwrap();
    retain_zip("pending-update", &zip);
    let dest = tempfile::tempdir().unwrap();
    let mut restored = run(Repository::new(
        dest.path()
            .join("restore.ocep")
            .to_string_lossy()
            .into_owned(),
    )
    .unwrap()
    .restore(&zip))
    .unwrap();
    let update = run(restored.recover_update(&task)).unwrap();
    assert_eq!(update.files[0].path, "moved/001.dwg");
    for image in [&update.files[0].before, &update.files[0].after] {
        assert_eq!(reference(&parse("a.dwg", image), "B"), "002.dxf");
        assert_eq!(
            identities(&parse("a.dwg", image)),
            vec![(fx.object.to_string(), fx.function.to_string())]
        );
    }
    assert_eq!(
        run(restored.repo.read("moved/001.dwg")).unwrap(),
        update.files[0].after
    );
    assert_eq!(
        restored
            .tasks
            .iter()
            .find(|t| t.op_id == task)
            .unwrap()
            .state,
        db::TaskState::Done
    );
    let properties: Vec<(String, String)> = serde_json::from_value(
        run(restored
            .repo
            .logical(&restored.manifest, json!({"op":"properties"})))
        .unwrap(),
    )
    .unwrap();
    assert!(properties.contains(&("completed".into(), "yes".into())));
    assert_eq!(files(s), source);
}

#[test]
fn missing_internal_and_external_resources_are_explicit_and_builtins_are_omitted() {
    let fx = fixture();
    let s = &fx.session;
    let mut doc = cad("missing", &fx.object, &fx.function);
    xref(&mut doc, "INTERNAL", "missing-internal.dwg");
    xref(&mut doc, "EXTERNAL", "/outside/missing-external.dwg");
    let mut style = document::tables::TextStyle::new("Builtin");
    style.font_file = "simplex.shx".into();
    doc.text_styles.add(style).unwrap();
    put(s, "sheets/a.dwg", &doc);
    let (zip, warnings) = run(capture(s, "new/{index}")).unwrap();
    retain_zip("missing-resources", &zip);
    assert!(
        warnings.iter().any(|w| w.contains("missing-internal.dwg")
            && w.contains("Project dependency unavailable")
            && w.contains("sheets/a.dwg")),
        "internal resource needs project/owner diagnosis: {warnings:?}"
    );
    assert!(warnings.iter().any(|w| w.contains("missing-external.dwg")));
    assert!(
        !warnings.iter().any(|w| w.contains("simplex.shx")),
        "builtin cannot be reported missing: {warnings:?}"
    );
    let files = project::package::decode(&zip).unwrap();
    let m = Manifest::parse(&files["project.ocep"]).unwrap();
    let report = m
        .dependencies
        .iter()
        .find(|p| p.starts_with("reports/"))
        .unwrap();
    let report = String::from_utf8(files[report].clone()).unwrap();
    for warning in warnings {
        assert!(report.contains(&warning));
    }
}

#[test]
fn invalid_patterns_collisions_and_prefixes_leave_all_source_bytes_intact() {
    let fx = fixture();
    let before = files(&fx.session);
    for pattern in [
        "{unknown}",
        "{index",
        "../{index}",
        "{index}.dxf",
        "constant.dwg",
        "project.ocep/{index}",
    ] {
        assert!(
            run(capture(&fx.session, pattern)).is_err(),
            "pattern {pattern} must fail"
        );
        assert_eq!(files(&fx.session), before);
    }
    assert!(renamed_paths(&fx.session, "p/{index}-{description}").is_ok());
    let mut same_format = fx.session.clone();
    same_format.manifest.sheets[1].path = "sheets/b.dwg".into();
    assert!(
        renamed_paths(&same_format, "constant.dwg").is_err(),
        "two DWGs cannot occupy one copied path"
    );
}

#[test]
fn patterns_reject_names_that_cannot_be_restored_on_desktop_platforms() {
    let fx = fixture();
    for pattern in [
        "bad*/{index}",
        "bad?/{index}",
        "bad|/{index}",
        "bad\"/{index}",
        "CON/{index}",
        "LPT1/{index}",
        "trailing. /{index}",
        "line\n/{index}",
    ] {
        assert!(
            renamed_paths(&fx.session, pattern).is_err(),
            "unsafe portable pattern accepted: {pattern:?}"
        );
    }
}

#[test]
fn recovery_zip_interface_keeps_declared_sources_but_does_not_discover_cad_dependencies() {
    let fx = fixture();
    let s = &fx.session;
    let mut doc = cad("archive", &fx.object, &fx.function);
    xref(&mut doc, "NESTED", "../refs/nested.dwg");
    put(s, "sheets/a.dwg", &doc);
    run(s.repo.write(
        "refs/nested.dwg",
        &save(&Document::new(), "nested.dwg"),
        None,
        true,
    ))
    .unwrap();
    let receipt = run(s.remove_project()).unwrap();
    let bytes = run(s.repo.read(&receipt.archive_path)).unwrap();
    retain_zip("raw-recovery-boundary", &bytes);
    assert_eq!(project::hash(&bytes), receipt.archive_hash);
    assert!(!run(s.repo.exists(s.repo.filename().unwrap())).unwrap());
    let files = project::package::decode(&bytes).unwrap();
    assert!(
        !files.contains_key("refs/nested.dwg"),
        "documents current recovery interface boundary, not CAD completeness acceptance"
    );
    assert!(run(s.repo.exists("refs/nested.dwg")).unwrap());
    let dest = tempfile::tempdir().unwrap();
    let restored = run(Repository::new(
        dest.path()
            .join("restored.ocep")
            .to_string_lossy()
            .into_owned(),
    )
    .unwrap()
    .restore(&bytes))
    .unwrap();
    assert_eq!(restored.manifest.id, s.manifest.id);
    assert_eq!(
        identities(&parse(
            "a.dwg",
            &run(restored.repo.read("sheets/a.dwg")).unwrap()
        )),
        vec![(fx.object.to_string(), fx.function.to_string())]
    );
    assert!(!run(restored.repo.exists("refs/nested.dwg")).unwrap());
}

#[test]
fn discovered_dependencies_cannot_alias_renamed_sheets_or_capture_permanent_sql() {
    let fx = fixture();
    let s = &fx.session;
    let mut doc = cad("collision", &fx.object, &fx.function);
    xref(&mut doc, "COLLISION", "../copied/001.dwg");
    put(s, "sheets/a.dwg", &doc);
    run(s.repo.write(
        "copied/001.dwg",
        &save(&Document::new(), "extra.dwg"),
        None,
        true,
    ))
    .unwrap();
    let before = files(s);
    assert!(run(capture(s, "copied/{index}"))
        .unwrap_err()
        .contains("collision"));
    assert_eq!(files(s), before);
    let mut doc = cad("protected", &fx.object, &fx.function);
    xref(&mut doc, "SQL", &format!("../{}", s.manifest.logical));
    put(s, "sheets/a.dwg", &doc);
    let before = files(s);
    assert!(run(capture(s, "copied/{index}"))
        .unwrap_err()
        .contains("protected"));
    assert_eq!(files(s), before);
}

#[test]
fn opaque_future_update_is_preserved_without_parsing_its_images_and_warns_explicitly() {
    let mut fx = fixture();
    let s = &mut fx.session;
    let sheet = s.manifest.sheets[0].clone();
    let id = project::guid().unwrap();
    let mut payload = serde_json::to_value(Update {
        files: vec![FileChange {
            sheet: sheet.id,
            path: sheet.path,
            before: b"opaque future bytes".to_vec(),
            after: b"different future bytes".to_vec(),
        }],
        forward: vec![],
        reverse: vec![],
    })
    .unwrap();
    payload["future_extension"] = json!({"CAD_links":"unknown"});
    let task = db::PendingTask {
        op_id: id.clone(),
        kind: "future-payload".into(),
        state: db::TaskState::Pending,
        objects: vec![fx.object.clone()],
        expected_revisions: BTreeMap::from([("future-key".into(), "opaque-revision".into())]),
        payload: serde_json::to_string(&payload).unwrap(),
    };
    run(s.apply(vec![db::LogicalOp::PutTask(task.clone())])).unwrap();
    let source = files(s);
    let (zip, warnings) = run(capture(s, "")).unwrap();
    retain_zip("opaque-task", &zip);
    assert!(warnings.iter().any(|w| w.contains(&id.to_string())
        && w.contains("Opaque project task")
        && w.contains("could not be verified")));
    let dest = tempfile::tempdir().unwrap();
    let restored = run(Repository::new(
        dest.path()
            .join("restore.ocep")
            .to_string_lossy()
            .into_owned(),
    )
    .unwrap()
    .restore(&zip))
    .unwrap();
    let actual: db::PendingTask = serde_json::from_value(
        run(restored
            .repo
            .logical(&restored.manifest, json!({"op":"task","guid":id})))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(actual, task);
    // O contrato comum de pacote/arquivo continua preservando os bytes de payloads
    // desconhecidos, embora a API de cópia CAD agora sempre regrave as imagens conhecidas.
    let ordinary = run(s.package()).unwrap();
    let archive_dir = tempfile::tempdir().unwrap();
    let archived = run(Repository::new(
        archive_dir
            .path()
            .join("archived.ocep")
            .to_string_lossy()
            .into_owned(),
    )
    .unwrap()
    .restore(&ordinary))
    .unwrap();
    let receipt = run(archived.remove_project()).unwrap();
    let recovery = run(archived.repo.read(&receipt.archive_path)).unwrap();
    let recovered_dir = tempfile::tempdir().unwrap();
    let recovered = run(Repository::new(
        recovered_dir
            .path()
            .join("recovered.ocep")
            .to_string_lossy()
            .into_owned(),
    )
    .unwrap()
    .restore(&recovery))
    .unwrap();
    let after_archive: db::PendingTask = serde_json::from_value(
        run(recovered
            .repo
            .logical(&recovered.manifest, json!({"op":"task","guid":id})))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(after_archive, task);
    assert_eq!(files(s), source);
    assert!(run(capture(s, "moved/{index}"))
        .unwrap_err()
        .contains("unknown Update fields"));
    assert_eq!(files(s), source);
}

#[test]
fn cad_api_determinism_guard_is_active_without_renames_and_preserves_sources_on_error() {
    let mut fx = fixture();
    let s = &mut fx.session;
    let sheet = s.manifest.sheets[0].clone();
    let before = run(s.repo.read(&sheet.path)).unwrap();
    let mut after = parse(&sheet.path, &before);
    after
        .add_entity(EntityType::Text(Text::with_value("after", Vector3::ZERO)))
        .unwrap();
    let after = save(&after, &sheet.path);
    run(s.queue_update(
        "determinism",
        Update {
            files: vec![FileChange {
                sheet: sheet.id,
                path: sheet.path,
                before,
                after,
            }],
            forward: vec![],
            reverse: vec![],
        },
    ))
    .unwrap();
    let original = files(s);
    let error = run(
        s.package_with_cad_rewrite(&SheetRenames::new(), |context, bytes, _| {
            let mut out = bytes.to_vec();
            if context.version == project::DrawingVersion::Current {
                out.push(0);
            }
            Ok(out)
        }),
    )
    .unwrap_err();
    assert!(error.contains("inconsistent versions"), "{error}");
    assert_eq!(files(s), original);
}
