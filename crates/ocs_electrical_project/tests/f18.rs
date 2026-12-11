#![cfg(not(target_arch = "wasm32"))]
use ocs_electrical_project::{
    db, guid, hash,
    updates::{FileChange, Update},
    DrawingVersion, Manifest, Repository, Session, Sheet, SheetRenames,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    future::Future,
    path::Path,
    pin::pin,
    task::{Context, Poll, Waker},
};

fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    match f.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("native repository yielded"),
    }
}
fn repo(path: &Path, name: &str) -> Repository {
    Repository::new(path.join(name).to_string_lossy().into_owned()).unwrap()
}
fn make(path: &Path) -> Session {
    let mut m = Manifest::new("Original".into()).unwrap();
    for n in 0..2 {
        m.sheets.push(Sheet {
            id: guid().unwrap(),
            path: format!("sheet{n}.dwg"),
            number: (n + 1).to_string(),
            drawing: String::new(),
            description: String::new(),
            folder: String::new(),
            section: String::new(),
            subsection: String::new(),
            overrides: BTreeMap::new(),
        });
    }
    let s = run(repo(path, "source.ocep").create(m)).unwrap();
    for sheet in &s.manifest.sheets {
        run(s.repo.write(
            &sheet.path,
            format!("ref=sheet1.dwg;state=before;sheet={}", sheet.id).as_bytes(),
            None,
            true,
        ))
        .unwrap()
    }
    s
}
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, path: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for item in std::fs::read_dir(path).unwrap() {
            let path = item.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out)
            } else {
                out.insert(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}
fn pending(s: &mut Session) -> (db::Guid, Update) {
    let update = Update {
        files: s
            .manifest
            .sheets
            .iter()
            .map(|sheet| {
                let before = run(s.repo.read(&sheet.path)).unwrap();
                let after = String::from_utf8(before.clone())
                    .unwrap()
                    .replace("state=before", "state=after")
                    .into_bytes();
                FileChange {
                    sheet: sheet.id.clone(),
                    path: sheet.path.clone(),
                    before,
                    after,
                }
            })
            .collect(),
        forward: vec![db::LogicalOp::SetProperty {
            key: "phase".into(),
            value: Some("complete".into()),
        }],
        reverse: vec![],
    };
    let id = run(s.queue_update("rename_test", update.clone())).unwrap();
    (id, update)
}

#[test]
fn renames_rewrite_all_drawings_and_pending_before_after_without_changing_source() {
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    let function = guid().unwrap();
    run(s.apply(vec![db::LogicalOp::PutFunction(db::Function {
        guid: function.clone(),
        device: None,
        definition: "coil".into(),
        role: db::FunctionRole::Standalone,
        placement: db::Placement::Unplaced,
        properties: Default::default(),
    })]))
    .unwrap();
    let (id, u) = pending(&mut s);
    // Uma transação de arquivo parcial genuína é capturada no seu estado misto de antes/depois.
    run(s
        .repo
        .write(&u.files[0].path, &u.files[0].after, None, false))
    .unwrap();
    let before = files(src.path());
    let moved = s.manifest.sheets[1].id.clone();
    let names = SheetRenames::from([(moved.clone(), "renamed/second.dwg".into())]);
    let mut calls = Vec::new();
    let zip = run(s.package_with_renames(&names, |ctx, bytes, renames| {
        calls.push(ctx.version.clone());
        let mut text = String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())?;
        for rename in renames {
            text = text.replace(&rename.before, &rename.after);
        }
        Ok(text.into_bytes())
    }))
    .unwrap();
    assert_eq!(
        calls
            .iter()
            .filter(|v| matches!(v, DrawingVersion::Current))
            .count(),
        2
    );
    assert_eq!(
        calls
            .iter()
            .filter(|v| matches!(v, DrawingVersion::TaskBefore(_)))
            .count(),
        2
    );
    assert_eq!(
        calls
            .iter()
            .filter(|v| matches!(v, DrawingVersion::TaskAfter(_)))
            .count(),
        2
    );
    assert_eq!(files(src.path()), before);
    let mut copy =
        run(repo(dst.path(), "copy.ocep").copy_independent(&zip, "Copy".into())).unwrap();
    assert_ne!(copy.manifest.id, s.manifest.id);
    assert_eq!(
        copy.manifest
            .sheets
            .iter()
            .map(|s| &s.id)
            .collect::<Vec<_>>(),
        s.manifest.sheets.iter().map(|s| &s.id).collect::<Vec<_>>()
    );
    assert_eq!(copy.manifest.sheets[1].path, "renamed/second.dwg");
    assert!(!dst.path().join("sheet1.dwg").exists());
    let task = copy.tasks.iter().find(|t| t.op_id == id).unwrap();
    let remapped: Update = serde_json::from_str(&task.payload).unwrap();
    assert_eq!(remapped.files[1].path, "renamed/second.dwg");
    assert_eq!(
        task.expected_revisions[&moved.to_string()],
        hash(&remapped.files[1].before)
    );
    for file in &remapped.files {
        assert!(String::from_utf8(file.before.clone())
            .unwrap()
            .contains("ref=renamed/second.dwg"));
        assert!(String::from_utf8(file.after.clone())
            .unwrap()
            .contains("ref=renamed/second.dwg"));
    }
    run(copy.recover_update(&id)).unwrap();
    run(copy.recover_update(&id)).unwrap();
    for file in &remapped.files {
        assert_eq!(run(copy.repo.read(&file.path)).unwrap(), file.after);
    }
    let funcs = run(copy.repo.logical(&copy.manifest, json!({"op":"functions"}))).unwrap();
    assert_eq!(funcs[0]["guid"], json!(function));
    assert_eq!(files(src.path()), before);
}

#[test]
fn unknown_pending_payload_refuses_rename_but_plain_copy_preserves_it() {
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    let task = db::PendingTask {
        op_id: guid().unwrap(),
        kind: "opaque_future".into(),
        state: db::TaskState::Pending,
        objects: vec![],
        expected_revisions: Default::default(),
        payload: "cannot safely interpret".into(),
    };
    run(s.apply(vec![db::LogicalOp::PutTask(task.clone())])).unwrap();
    let before = files(src.path());
    let rename = SheetRenames::from([(s.manifest.sheets[0].id.clone(), "other.dwg".into())]);
    let error = run(s.package_with_renames(&rename, |_, bytes, _| Ok(bytes.to_vec()))).unwrap_err();
    assert!(error.contains("unknown payload"), "{error}");
    assert_eq!(files(src.path()), before);
    let zip = run(s.package()).unwrap();
    let copy = run(repo(dst.path(), "copy.ocep").copy_independent(&zip, "Copy".into())).unwrap();
    assert!(copy.tasks.contains(&task));
    assert_eq!(files(src.path()), before);
}

#[test]
fn invalid_rename_paths_are_rejected_before_callback_or_destination_publication() {
    let src = tempfile::tempdir().unwrap();
    let s = make(src.path());
    let before = files(src.path());
    for target in [
        "../outside.dwg",
        "sheet1.dwg",
        "SHEET1.dwg",
        "sheet1.dwg/child.dwg",
        "project.ocep/child.dwg",
    ] {
        let names = SheetRenames::from([(s.manifest.sheets[0].id.clone(), target.into())]);
        let result = run(s.package_with_renames(&names, |_, _, _| {
            panic!("callback ran before path validation")
        }));
        assert!(result.is_err(), "{target}");
    }
    let names = SheetRenames::from([(guid().unwrap(), "valid.dwg".into())]);
    assert!(run(s.package_with_renames(&names, |_, _, _| panic!())).is_err());
    assert_eq!(files(src.path()), before);
}

#[test]
fn callback_failure_and_source_change_leave_no_capture_temporaries() {
    let src = tempfile::tempdir().unwrap();
    let s = make(src.path());
    let before = files(src.path());
    let names = SheetRenames::from([(s.manifest.sheets[1].id.clone(), "new.dwg".into())]);
    assert!(
        run(s.package_with_renames(&names, |_, _, _| Err("codec refused".into())))
            .unwrap_err()
            .contains("codec refused")
    );
    assert_eq!(files(src.path()), before);
    let source = src.path().join(&s.manifest.sheets[0].path);
    let mut wrote = false;
    let error = run(s.package_with_renames(&names, |_, bytes, _| {
        if !wrote {
            std::fs::write(&source, b"newer author edit").unwrap();
            wrote = true;
        }
        Ok(bytes.to_vec())
    }))
    .unwrap_err();
    assert!(error.contains("changed during capture"), "{error}");
    assert_eq!(std::fs::read(&source).unwrap(), b"newer author edit");
    assert!(!files(src.path())
        .keys()
        .any(|n| n.starts_with("ocs-capture-")));
}

#[test]
fn successful_captures_clean_only_owned_temporaries_not_migration_backups() {
    let src = tempfile::tempdir().unwrap();
    let s = make(src.path());
    let migration = format!("{}.v0.bak", s.manifest.logical);
    std::fs::write(src.path().join(&migration), b"retained migration backup").unwrap();
    let before = files(src.path());
    let a = run(s.package()).unwrap();
    let b = run(s.package()).unwrap();
    assert_eq!(a, b);
    assert_eq!(files(src.path()), before);
    for path in [&s.manifest.logical, &migration] {
        assert!(run(s.repo.database(json!({"op":"remove_capture","path":path}))).is_err());
    }
    assert_eq!(files(src.path()), before);
    for path in [
        "ocs-capture-not-a-guid.bak",
        "prefix-ocs-capture-00000000-0000-0000-0000-000000000001.bak",
    ] {
        assert!(run(s.repo.database(json!({"op":"remove_capture","path":path}))).is_err());
    }
}

#[test]
fn archive_removes_only_manifest_and_zip_restores_identity_tasks_and_drawings() {
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    let (_id, _) = pending(&mut s);
    let outside = external.path().join("external.db");
    std::fs::write(&outside, b"untouched external catalog").unwrap();
    let mut next = s.manifest.clone();
    next.catalogs.push(ocs_electrical_project::CatalogRef {
        id: guid().unwrap(),
        path: outside.to_string_lossy().into(),
        external: true,
    });
    run(s.save_manifest(next)).unwrap();
    let before = files(src.path());
    let expected = s.manifest.clone();
    let tasks = s.tasks.clone();
    let receipt = run(s.remove_project()).unwrap();
    assert_eq!(receipt.project_id, expected.id);
    assert!(receipt.archive_path.starts_with("trash/"));
    assert!(receipt.message.contains("retained"));
    assert!(!src.path().join("source.ocep").exists());
    let bytes = run(s.repo.read(&receipt.archive_path)).unwrap();
    assert_eq!(hash(&bytes), receipt.archive_hash);
    for (path, data) in &before {
        if path != "source.ocep" {
            assert_eq!(
                std::fs::read(src.path().join(path)).unwrap(),
                *data,
                "{path}"
            );
        }
    }
    assert_eq!(
        std::fs::read(&outside).unwrap(),
        b"untouched external catalog"
    );
    drop(s);
    assert!(run(repo(src.path(), "source.ocep").open()).is_err());
    let restored = run(repo(dst.path(), "restored.ocep").restore(&bytes)).unwrap();
    assert_eq!(restored.manifest, expected);
    assert_eq!(restored.tasks, tasks);
    for sheet in &expected.sheets {
        assert_eq!(
            run(restored.repo.read(&sheet.path)).unwrap(),
            before[&sheet.path]
        );
    }
}

#[test]
fn archive_rejects_occupied_unsafe_and_stale_destinations_without_removal() {
    let src = tempfile::tempdir().unwrap();
    let s = make(src.path());
    run(s.repo.write("existing.zip", b"old recovery", None, true)).unwrap();
    let before = files(src.path());
    for path in [
        "existing.zip",
        "../escape.zip",
        "source.ocep/child.zip",
        "sheet0.dwg/child.zip",
        "not-a-zip.txt",
    ] {
        assert!(run(s.archive(path)).is_err(), "{path}");
        assert_eq!(files(src.path()), before);
    }
    let mut edited = s.manifest.clone();
    edited.name = "external change".into();
    std::fs::write(&s.repo.manifest, edited.bytes().unwrap()).unwrap();
    let current = files(src.path());
    assert!(run(s.archive("trash/conflict.zip")).is_err());
    assert_eq!(files(src.path()), current);
}

#[test]
fn remove_checks_original_path_hash_and_refuses_symlinks() {
    let src = tempfile::tempdir().unwrap();
    let s = make(src.path());
    let before = files(src.path());
    assert!(run(s.repo.remove(&s.manifest.logical, &s.manifest_hash)).is_err());
    assert!(run(s.repo.remove("../source.ocep", &s.manifest_hash)).is_err());
    assert!(run(s.repo.remove("source.ocep", &"0".repeat(64))).is_err());
    assert_eq!(files(src.path()), before);
    #[cfg(unix)]
    {
        let target = src.path().join("retained.ocep");
        std::fs::rename(&s.repo.manifest, &target).unwrap();
        std::os::unix::fs::symlink(&target, &s.repo.manifest).unwrap();
        assert!(run(s.repo.remove("source.ocep", &s.manifest_hash)).is_err());
        assert_eq!(std::fs::read(target).unwrap(), before["source.ocep"]);
    }
}

#[test]
fn rename_refuses_extended_unknown_update_fields_and_inconsistent_codec_versions() {
    let src = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    let (id, _) = pending(&mut s);
    let mut task = s.tasks.iter().find(|t| t.op_id == id).unwrap().clone();
    let mut value: serde_json::Value = serde_json::from_str(&task.payload).unwrap();
    value["opaque_new_field"] = json!("must not disappear");
    task.payload = value.to_string();
    run(s.apply(vec![db::LogicalOp::PutTask(task.clone())])).unwrap();
    let names = SheetRenames::from([(s.manifest.sheets[1].id.clone(), "next.dwg".into())]);
    let before = files(src.path());
    assert!(
        run(s.package_with_renames(&names, |_, bytes, _| Ok(bytes.to_vec())))
            .unwrap_err()
            .contains("unknown Update fields")
    );
    assert_eq!(files(src.path()), before);
    let mut task = task;
    value.as_object_mut().unwrap().remove("opaque_new_field");
    task.payload = value.to_string();
    run(s.apply(vec![db::LogicalOp::PutTask(task)])).unwrap();
    let before = files(src.path());
    assert!(run(s.package_with_renames(&names, |ctx, bytes, _| {
        let mut bytes = bytes.to_vec();
        if matches!(ctx.version, DrawingVersion::Current) {
            bytes.push(0);
        }
        Ok(bytes)
    }))
    .unwrap_err()
    .contains("inconsistent versions"));
    assert_eq!(files(src.path()), before);
}

#[test]
fn catalog_capture_checks_identity_and_round_trips_the_referenced_catalog() {
    let src = tempfile::tempdir().unwrap();
    let dst = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    let id = guid().unwrap();
    run(s
        .repo
        .database(json!({"op":"create_catalog","path":"catalog.db","owner":id,"name":"Parts"})))
    .unwrap();
    let mut next = s.manifest.clone();
    next.catalogs.push(ocs_electrical_project::CatalogRef {
        id: id.clone(),
        path: "catalog.db".into(),
        external: false,
    });
    run(s.save_manifest(next)).unwrap();
    let before = files(src.path());
    let bytes = run(s.package()).unwrap();
    assert_eq!(files(src.path()), before);
    let copy = run(repo(dst.path(), "copy.ocep").copy_independent(&bytes, "Copy".into())).unwrap();
    assert_eq!(
        run(copy
            .repo
            .database(json!({"op":"catalog","path":"catalog.db","command":{"op":"info"}})))
        .unwrap()["catalog_id"],
        json!(id)
    );
    let mut altered = s.manifest.clone();
    altered.catalogs[0].id = guid().unwrap();
    run(s.save_manifest(altered)).unwrap();
    let before = files(src.path());
    assert!(run(s.package()).unwrap_err().contains("identity mismatch"));
    assert_eq!(files(src.path()), before);
}

fn build_fresh(s: &Session) {
    let sheets = s
        .manifest
        .sheets
        .iter()
        .map(|sheet| db::SheetIndex {
            source: db::SheetSource {
                sheet: sheet.id.clone(),
                content_hash: hash(&run(s.repo.read(&sheet.path)).unwrap()),
                mtime_ms: 1,
            },
            objects: vec![],
        })
        .collect();
    run(s.rebuild(sheets)).unwrap();
}
fn index_state(s: &Session) -> String {
    run(s.repo.database(json!({"op":"index","path":s.manifest.index,"owner":s.manifest.id,"command":{"op":"status"}}))).unwrap()["state"]["state"].as_str().unwrap().into()
}

#[test]
fn logical_manifest_changes_and_reopen_invalidate_existing_index() {
    let src = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    build_fresh(&s);
    assert_eq!(index_state(&s), "fresh");
    run(s.apply(vec![db::LogicalOp::SetProperty {
        key: "changed".into(),
        value: Some("yes".into()),
    }]))
    .unwrap();
    assert_eq!(index_state(&s), "stale");
    build_fresh(&s);
    let mut next = s.manifest.clone();
    next.defaults.insert("TAGFMT".into(), "%F%N".into());
    run(s.save_manifest(next)).unwrap();
    assert_eq!(index_state(&s), "stale");
    build_fresh(&s);
    let logical = std::fs::read(src.path().join(&s.manifest.logical)).unwrap();
    drop(s);
    let s = run(repo(src.path(), "source.ocep").open()).unwrap();
    assert_eq!(index_state(&s), "stale");
    assert_eq!(
        std::fs::read(src.path().join(&s.manifest.logical)).unwrap(),
        logical
    );
}

#[test]
fn failed_sql_after_drawing_publish_never_leaves_fresh_index() {
    let src = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    let (_id, u) = pending(&mut s);
    let mut bad = u;
    bad.forward.push(db::LogicalOp::PutFunction(db::Function {
        guid: guid().unwrap(),
        device: Some(guid().unwrap()),
        definition: "missing".into(),
        role: db::FunctionRole::Aux,
        placement: db::Placement::Unplaced,
        properties: Default::default(),
    }));
    let id = run(s.queue_update("failure", bad.clone())).unwrap();
    build_fresh(&s);
    assert_eq!(index_state(&s), "fresh");
    assert!(run(s.recover_update(&id)).is_err());
    assert_eq!(index_state(&s), "stale");
    assert_eq!(
        run(s.repo.read(&bad.files[0].path)).unwrap(),
        bad.files[0].after
    );
    let task: db::PendingTask = serde_json::from_value(
        run(s.repo.logical(&s.manifest, json!({"op":"task","guid":id}))).unwrap(),
    )
    .unwrap();
    assert_eq!(task.state, db::TaskState::DrawingApplied);
}

#[test]
fn derived_failure_reports_permanent_commit_without_erasing_data_or_task() {
    let src = tempfile::tempdir().unwrap();
    let mut s = make(src.path());
    build_fresh(&s);
    std::fs::remove_file(src.path().join(&s.manifest.index)).unwrap();
    run(s.repo.database(json!({"op":"create_catalog","path":s.manifest.index,"owner":guid().unwrap(),"name":"Wrong derived destination"}))).unwrap();
    let id = guid().unwrap();
    let task = db::PendingTask {
        op_id: id.clone(),
        kind: "retained".into(),
        state: db::TaskState::Pending,
        objects: vec![],
        expected_revisions: Default::default(),
        payload: "original".into(),
    };
    let error = run(s.apply(vec![
        db::LogicalOp::SetProperty {
            key: "committed".into(),
            value: Some("yes".into()),
        },
        db::LogicalOp::PutTask(task.clone()),
    ]))
    .unwrap_err();
    assert!(
        error.contains("committed") && error.contains("no rollback"),
        "{error}"
    );
    assert_eq!(
        run(s
            .repo
            .logical(&s.manifest, json!({"op":"property","key":"committed"})))
        .unwrap(),
        json!("yes")
    );
    assert_eq!(
        run(s.repo.logical(&s.manifest, json!({"op":"task","guid":id}))).unwrap(),
        json!(task)
    );
}

#[test]
fn private_capture_cleanup_accepts_only_its_native_or_web_namespaced_names() {
    let src = tempfile::tempdir().unwrap();
    let s = make(src.path());
    let before = files(src.path());
    for prefix in ["", "0123456789abcdef0123456789abcdef-"] {
        let path = format!("{prefix}ocs-capture-{}.bak", guid().unwrap());
        run(s.repo.database(
            json!({"op":"backup","path":s.manifest.logical,"kind":"logical","dest":path}),
        ))
        .unwrap();
        assert!(src.path().join(&path).exists());
        run(s.repo.database(json!({"op":"remove_capture","path":path}))).unwrap();
        assert_eq!(files(src.path()), before);
    }
}

#[test]
fn missing_drawing_aborts_archive_and_retains_the_original_manifest() {
    let src = tempfile::tempdir().unwrap();
    let s = make(src.path());
    std::fs::remove_file(src.path().join(&s.manifest.sheets[1].path)).unwrap();
    let before = files(src.path());
    assert!(run(s.archive("trash/missing.zip")).is_err());
    assert_eq!(files(src.path()), before);
    assert!(src.path().join("source.ocep").exists());
    assert!(!src.path().join("trash/missing.zip").exists());
}
