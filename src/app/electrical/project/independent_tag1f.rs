// Oráculos candidatos TAG1F separados. Apenas escritos; sem compilação/execução.
// Incluídos em project::tests num instantâneo produtor ECE, nunca no pin de 46.

fn ftf_parents(doc: &Document) -> BTreeMap<String, (String, bool)> {
    let snapshot = drawing::read(doc);
    snapshot.schematic.components.iter()
        .filter(|c| c.role == ocs_electrical::symbols::Role::Parent)
        .map(|c| {
            let record = drawing::record_of(doc.get_entity(document::Handle::new(c.key)).unwrap()).unwrap();
            (record.guid().expect("parent GUID").to_string(),
             (c.tag.clone(), snapshot.fixed_tags.get(&c.key).copied().unwrap_or(false)))
        }).collect()
}

fn ftf_fixture(collision: bool) -> (tempfile::TempDir, OpenCADStudio, String, String) {
    let (dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let mut doc = saved_document(&session, 0);
    let first = drawing::read(&doc).schematic.components.into_iter()
        .find(|c| c.role == ocs_electrical::symbols::Role::Parent).expect("first parent");
    let EntityType::Insert(insert) = doc.get_entity_mut(document::Handle::new(first.key)).unwrap() else { panic!("parent insert") };
    let attr = insert.attributes.iter_mut().find(|a| a.tag.eq_ignore_ascii_case("TAG1")).expect("authored TAG1");
    attr.value = if collision { "K7" } else { "OLD-NORMAL" }.into();
    if collision { attr.tag = "TAG1F".into(); }
    app.tabs[app.active_tab].scene.session.document = doc;
    let i = app.active_tab;
    app.electrical(i, Request::InsertComponent { symbol: "HCR1".into(), at: p(120.0, -20.0),
        values: vec![("TAG1".into(), "K7".into())] });
    let doc = &mut app.tabs[i].scene.session.document;
    let snapshot = drawing::read(doc);
    let parents: Vec<_> = snapshot.schematic.components.iter()
        .filter(|c| c.role == ocs_electrical::symbols::Role::Parent).collect();
    assert_eq!(parents.len(), 2, "two real parents must exist before changing fixed metadata");
    assert_eq!(parents[0].key, first.key, "normal/first fixed parent must precede the later fixed one");
    assert_eq!(parents[0].family, parents[1].family, "same family is required to contend for K7");
    assert_eq!(parents[0].family, "K", "IEC relay fixture must expand K7/K8");
    let later_key = parents[1].key;
    let EntityType::Insert(insert) = doc.get_entity_mut(document::Handle::new(later_key)).unwrap() else { panic!("later parent insert") };
    let attr = insert.attributes.iter_mut().find(|a| a.tag.eq_ignore_ascii_case("TAG1")).expect("later TAG1");
    assert_eq!(attr.value, "K7"); attr.tag = "TAG1F".into();
    let bytes = ocs_save::serialize_document(doc, "dwg").unwrap();
    run(session.repo.write(&session.manifest.sheets[0].path, &bytes, None, false)).unwrap();
    let session = app.palettes.electrical.project.session.as_mut().unwrap();
    let mut next = session.manifest.clone();
    next.defaults.insert("TAGMODE".into(), "S".into());
    next.defaults.insert("TAGFMT".into(), "%F%N".into());
    run(session.save_manifest(next)).unwrap();
    let reopened = saved_document(session, 0);
    let snapshot = drawing::read(&reopened);
    let parents: Vec<_> = snapshot.schematic.components.iter()
        .filter(|c| c.role == ocs_electrical::symbols::Role::Parent).collect();
    assert_eq!(parents.len(), 2);
    assert_eq!(parents[0].key, first.key); assert_eq!(parents[1].key, later_key);
    assert_eq!(snapshot.fixed_tags.get(&first.key).copied().unwrap_or(false), collision);
    assert_eq!(snapshot.fixed_tags.get(&later_key), Some(&true), "TAG1F must survive real DWG reopen");
    assert_eq!(parents[1].tag, "K7");
    assert_eq!(attribute(&reopened, later_key, "TAG1F"), "K7");
    let ids: Vec<_> = parents.iter().map(|c| drawing::record_of(reopened.get_entity(document::Handle::new(c.key)).unwrap())
        .unwrap().guid().unwrap().to_string()).collect();
    assert_ne!(ids[0], ids[1], "separate representations need distinct permanent GUIDs");
    (dir, app, ids[0].clone(), ids[1].clone())
}

fn ftf_submit(app: &mut OpenCADStudio) {
    let task = app.project_command("AEPROJUPDATE", ""); drive(app, task);
    let form = app.palettes.electrical.project.state.form.as_mut().expect("public update form");
    assert_eq!(form.command, "AEPROJUPDATE");
    for (key, value) in [("tags", "1"), ("wires", "0"), ("xref", "0"), ("title", "0"), ("ladders", "0"), ("start", "7")] {
        form.fields.iter_mut().find(|f| f.key == key).unwrap_or_else(|| panic!("missing field {key}")).value = value.into();
    }
    let task = app.project_submit(); drive(app, task);
}

fn ftf_tree(root: &std::path::Path) -> BTreeMap<String, String> {
    fn walk(root: &std::path::Path, path: &std::path::Path, out: &mut BTreeMap<String, String>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() { walk(root, &path, out); }
            else { out.insert(path.strip_prefix(root).unwrap().to_string_lossy().into_owned(), project::hash(&std::fs::read(path).unwrap())); }
        }
    }
    let mut out = BTreeMap::new(); walk(root, root, &mut out); out
}

#[test]
fn f16_tag1f_ui_later_placed_fixed_tag_is_reserved_before_normal_allocation() {
    let (_dir, mut app, normal, fixed) = ftf_fixture(false);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let before = ftf_parents(&saved_document(&session, 0));
    assert_eq!(before[&normal], ("OLD-NORMAL".into(), false));
    assert_eq!(before[&fixed], ("K7".into(), true));
    let rows = run(session.repo.logical(&session.manifest, json!({"op":"functions"}))).unwrap();
    let functions: Vec<db::Function> = serde_json::from_value(rows).unwrap();
    assert!(!functions.iter().any(|f| matches!(f.placement, db::Placement::Unplaced)
        && f.properties.get("TAG1").or_else(|| f.properties.get("TAG2")).is_some_and(|tag| tag.eq_ignore_ascii_case("K7"))),
        "no Unplaced K7 reservation may mask the placed TAG1F candidate");
    let original = run(session.repo.read(&session.manifest.sheets[0].path)).unwrap();
    let before_tasks = run(session.repo.logical(&session.manifest, json!({"op":"tasks"}))).unwrap();
    ftf_submit(&mut app);
    assert!(app.palettes.electrical.project.error.is_none(), "valid late placed TAG1F must not cause preflight refusal: {:?}", app.palettes.electrical.project.error);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let published = run(session.repo.read(&session.manifest.sheets[0].path)).unwrap();
    assert_ne!(published, original, "real CAD publication must occur");
    let reopened = saved_document(session, 0);
    let after = ftf_parents(&reopened);
    assert_eq!(after.keys().collect::<Vec<_>>(), before.keys().collect::<Vec<_>>(), "representation GUIDs remain stable");
    assert_eq!(after[&normal], ("K8".into(), false));
    assert_eq!(after[&fixed], ("K7".into(), true));
    let fixed_component = drawing::read(&reopened).schematic.components.into_iter().find(|c| {
        drawing::record_of(reopened.get_entity(document::Handle::new(c.key)).unwrap()).unwrap().guid().unwrap().to_string() == fixed
    }).unwrap();
    assert_eq!(attribute(&reopened, fixed_component.key, "TAG1F"), "K7");
    let tasks = run(session.repo.logical(&session.manifest, json!({"op":"tasks"}))).unwrap();
    assert_eq!(tasks.as_array().unwrap().len(), before_tasks.as_array().unwrap().len() + 1, "successful publication needs its persisted project task");
}

#[test]
fn f16_tag1f_ui_two_placed_fixed_tags_collide_before_any_publication() {
    let (_dir, mut app, first, later) = ftf_fixture(true);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let parents = ftf_parents(&saved_document(&session, 0));
    assert_eq!(parents[&first], ("K7".into(), true));
    assert_eq!(parents[&later], ("K7".into(), true));
    let rows = |s: &Session| ["tasks", "functions", "devices"].map(|op| run(s.repo.logical(&s.manifest, json!({"op":op}))).unwrap());
    let before_rows = rows(&session); let before = ftf_tree(session.repo.root());
    ftf_submit(&mut app);
    assert!(app.palettes.electrical.project.error.is_some(), "genuine duplicate fixed tags must refuse");
    assert_eq!(rows(&session), before_rows, "preflight must not publish a task or logical rows");
    assert_eq!(ftf_tree(session.repo.root()), before, "manifest, SQL, CAD and directory tree must remain intact");
}
