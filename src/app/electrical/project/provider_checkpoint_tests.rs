//! As Tasks públicas do projeto publicam arquivos reais; só a entrega da saída delas é adiada.
use super::*;
use crate::ui::{command_line::CommandLineMsg, messages::{HistoryMsg,TabMsg}};

fn open_sheet(app: &mut OpenCADStudio, session: &Session, index: usize) -> usize {
    let path = drawings::source(session, &session.manifest.sheets[index]);
    let result = app.automation_op(&json!({"op":"open","path":path}).to_string());
    assert_eq!(result["ok"], true, "{result}");
    app.active_tab
}

fn draw(app: &mut OpenCADStudio, y: i32) {
    for value in ["LINE".to_owned(), format!("0,{y}"), format!("10,{y}"), String::new()] {
        let task = app.update(Message::CommandInput(value));
        drive(app, task);
        let task = app.update(Message::CommandLine(CommandLineMsg::Submit));
        drive(app, task);
    }
}

fn line_ys(doc: &Document) -> Vec<f64> {
    let mut values: Vec<_> = doc.entities().filter_map(|entity| match entity {
        EntityType::Line(line) => Some(line.start.y), _ => None,
    }).collect();
    values.sort_by(f64::total_cmp);
    values
}

fn finish_update_until_publication(app: &mut OpenCADStudio) -> Message {
    let prepared = OpenCADStudio::first_task_message(
        app.project_update_drawings(true, false, false, false, 700));
    assert!(matches!(prepared, Message::ElectricalProject(ProjectMsg::Done(_))));
    let writer = app.update(prepared);
    let published = OpenCADStudio::first_task_message(writer);
    assert!(matches!(published, Message::ElectricalProject(ProjectMsg::Done(_))));
    published
}

#[test]
fn project_saved_b_completion_preserves_c_and_undo_returns_to_actual_saved_b() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let i = open_sheet(&mut app, &session, 0);
    draw(&mut app, -400);
    let b = line_ys(&app.tabs[i].scene.session.document);
    let task = app.project_save_all();
    let published = OpenCADStudio::first_task_message(task);
    let path = drawings::source(&session, &session.manifest.sheets[0]);
    let bytes_b = std::fs::read(&path).unwrap();
    assert_eq!(line_ys(&crate::io::load_file(std::path::Path::new(&path)).unwrap()), b);
    draw(&mut app, -500);
    let c = line_ys(&app.tabs[i].scene.session.document);
    assert_ne!(b, c);
    let task = app.update(published); drive(&mut app, task);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    assert_eq!(line_ys(&app.tabs[i].scene.session.document), c);
    assert!(app.tabs[i].dirty);
    assert_eq!(std::fs::read(&path).unwrap(), bytes_b);
    let task = app.update(Message::History(HistoryMsg::UndoMany(1))); drive(&mut app, task);
    assert_eq!(line_ys(&app.tabs[i].scene.session.document), b);
    assert!(!app.tabs[i].dirty, "B is the image actually confirmed on disk");
    assert!(!app.project_has_dirty(&session), "project snapshots must use the same confirmed content identity after Undo");
}

#[test]
fn project_replacement_published_before_c_cannot_certify_old_b_after_undo() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let i = open_sheet(&mut app, &session, 0);
    let old = drawing::read(&app.tabs[i].scene.session.document).schematic.components[0].tag.clone();
    let b = line_ys(&app.tabs[i].scene.session.document);
    let published = finish_update_until_publication(&mut app);
    let path = drawings::source(&session, &session.manifest.sheets[0]);
    let bytes = std::fs::read(&path).unwrap();
    let written = crate::io::load_file(std::path::Path::new(&path)).unwrap();
    assert_ne!(drawing::read(&written).schematic.components[0].tag, old);
    draw(&mut app, -600);
    let c = line_ys(&app.tabs[i].scene.session.document);
    let task = app.update(published); drive(&mut app, task);
    assert!(app.palettes.electrical.project.error.is_some());
    assert_eq!(line_ys(&app.tabs[i].scene.session.document), c);
    assert_eq!(drawing::read(&app.tabs[i].scene.session.document).schematic.components[0].tag, old);
    assert!(app.tabs[i].dirty);
    let task = app.update(Message::History(HistoryMsg::UndoMany(1))); drive(&mut app, task);
    assert_eq!(line_ys(&app.tabs[i].scene.session.document), b);
    assert!(app.tabs[i].dirty, "old B is not the newly published project image B-prime");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn project_replacement_completion_does_not_adopt_a_different_open_document() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let old_i = open_sheet(&mut app, &session, 0);
    let old_identity = (app.tabs[old_i].id, app.tabs[old_i].document_generation, app.tabs[old_i].current_path.clone());
    let published = finish_update_until_publication(&mut app);
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("other.dwg");
    let mut doc = Document::new();
    doc.add_entity(EntityType::Text(document::entities::Text::with_value("Independent C", document::types::Vector3::ZERO).with_height(2.0))).unwrap();
    let bytes = ocs_save::serialize_document(&doc, "dwg").unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let result = app.automation_op(&json!({"op":"open","path":path}).to_string());
    assert_eq!(result["ok"], true, "{result}");
    let i = app.active_tab;
    let identity = (app.tabs[i].id, app.tabs[i].document_generation, app.tabs[i].current_path.clone());
    assert_ne!(identity, old_identity, "the public open must establish a different document identity");
    let fingerprint = app.tabs[i].disk_fingerprint.clone();
    let task = app.update(published); drive(&mut app, task);
    assert_eq!((app.tabs[i].id, app.tabs[i].document_generation, app.tabs[i].current_path.clone()), identity);
    assert_eq!(app.tabs[i].disk_fingerprint, fingerprint);
    assert!(!app.tabs[i].dirty);
    assert!(app.tabs[i].scene.session.document.entities().any(|entity| matches!(entity,EntityType::Text(text) if text.value=="Independent C")));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn project_confirmed_replacement_adopts_active_and_inactive_saved_content() {
    let (_dir, mut app) = fixture(2);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let a = open_sheet(&mut app, &session, 0);
    let task = app.update(Message::Tab(TabMsg::Switch(if a==0 {1} else {0})));
    drive(&mut app, task);
    let b = open_sheet(&mut app, &session, 1);
    assert_ne!(a, b, "two genuinely open project sheets");
    // A fixture usa IEC: o catálogo atribui explicitamente K a HCR1 e
    // HCR21, embora a tag inicial criada seja CR100.
    for i in [a,b] {
        let model = drawing::read(&app.tabs[i].scene.session.document);
        assert_eq!(model.schematic.components.len(),1);
        assert_eq!(model.schematic.components[0].family,"K");
        assert_eq!(model.schematic.components[0].tag,"CR100");
    }
    let published = finish_update_until_publication(&mut app);
    let task = app.update(published); drive(&mut app, task);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    for i in [a, b] {
        assert!(!app.tabs[i].dirty);
        assert!(app.content_matches_persisted(i));
        let path = app.tabs[i].current_path.as_ref().unwrap();
        assert_eq!(app.tabs[i].disk_fingerprint.as_ref(), Some(&crate::io::edit_lock::FileFingerprint::capture(path).unwrap()));
        let base = app.palettes.electrical.project.document_bases.get(&(app.tabs[i].id, app.tabs[i].document_generation)).unwrap();
        assert_eq!(base.hash, project::hash(&std::fs::read(path).unwrap()));
        let resident = drawing::read(&app.tabs[i].scene.session.document);
        let written = drawing::read(&crate::io::load_file(path).unwrap());
        assert_eq!(resident.schematic.components.len(),1);
        assert_eq!(written.schematic.components.len(),1);
        assert_eq!(resident.schematic.components[0].tag,"K700");
        assert_eq!(written.schematic.components[0].tag,"K700");
    }
    assert_eq!(app.tabs[a].header_osmode_sync, None, "inactive replacement does not adopt another tab's controls");
}

#[test]
fn project_prepared_intent_cannot_publish_after_a_real_edit() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let i = open_sheet(&mut app, &session, 0);
    let path = drawings::source(&session, &session.manifest.sheets[0]);
    let bytes = std::fs::read(&path).unwrap();
    let task = app.project_update_drawings(true, false, false, false, 700);
    let prepared = OpenCADStudio::first_task_message(task);
    draw(&mut app, -700);
    let draft = line_ys(&app.tabs[i].scene.session.document);
    let task = app.update(prepared); drive(&mut app, task);
    assert!(app.command_line.last_error.is_some());
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "stale preparation never launches the project writer");
    assert_eq!(line_ys(&app.tabs[i].scene.session.document), draft);
    assert!(app.tabs[i].dirty);
}

/// A geração da fixture é uma ferramenta explícita, nunca contada como gate de release.
#[test]
#[ignore = "explicit isolated fixture export for the single final desktop GUI run"]
fn export_synthetic_project_for_final_desktop_gui() {
    let output = std::env::var_os("OCS_FINAL_GUI_FIXTURE_DIR").expect("explicit output directory");
    let output = std::path::PathBuf::from(output);
    assert!(!output.exists(), "never overwrite an existing GUI fixture or profile");
    let (_dir, app) = fixture(3);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let sources = session.repo.root();
    fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let ty = entry.file_type().unwrap();
            assert!(!ty.is_symlink());
            if ty.is_dir() { copy_tree(&entry.path(), &to.join(entry.file_name())); }
            else { assert!(ty.is_file()); std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap(); }
        }
    }
    copy_tree(sources, &output);
    let mut wdp = String::from("*[1]Validação elétrica ação 2026.49.2\r\n");
    let mut drawings = Vec::new();
    for (index, sheet) in session.manifest.sheets.iter().enumerate() {
        let bytes = std::fs::read(output.join(&sheet.path)).unwrap();
        let doc = crate::io::load_bytes(&sheet.path, bytes.clone()).unwrap();
        let snapshot = drawing::read(&doc);
        assert_eq!(snapshot.schematic.components.len(), 1);
        assert_eq!(snapshot.schematic.components[0].tag, "CR100");
        wdp.push_str(&format!("===Folha ação {}\r\n{}\r\n",index+1,sheet.path));
        drawings.push(json!({"path":sheet.path,"sha256":project::hash(&bytes),"component_tag":"CR100","rungs":4,"role":if index==0 {"parent"} else {"child"}}));
    }
    let wdp_bytes: Vec<u8> = [vec![255,254],wdp.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
    std::fs::write(output.join("importação.wdp"), &wdp_bytes).unwrap();
    let receipt = json!({"purpose":"synthetic final native GUI fixture, not a runtime acceptance result","package_version":env!("CARGO_PKG_VERSION"),"project":"fixture.ocep","wdp":"importação.wdp","wdp_sha256":project::hash(&wdp_bytes),"drawings":drawings,"oracles":{"initial_tag":"CR100","parent_xrefno_after_update":"2-100,3-100","children_xref_after_update":"1-100","requires_isolated_profile":true}});
    std::fs::write(output.join("fixture-receipt.json"),serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    eprintln!("GUI fixture: {}",output.display());
}


#[test]
fn project_save_inside_block_editor_prepares_the_confirmed_image_before_bsave() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let i = open_sheet(&mut app, &session, 0);
    app.push_undo_snapshot(i,"F1 block fixture");
    app.tabs[i].scene.define_block_raw("F1_SAVED_BLOCK",document::types::Vector3::ZERO,
        vec![EntityType::Line(document::entities::Line::from_points(
            document::types::Vector3::new(0.0,-40.0,0.0),document::types::Vector3::new(10.0,-40.0,0.0)))]);
    let insert=app.tabs[i].scene.add_entity(EntityType::Insert(
        document::entities::Insert::new("F1_SAVED_BLOCK",document::types::Vector3::ZERO)));
    app.finish_pending_history(i);
    let task=app.project_save_all();drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    assert!(!app.tabs[i].dirty);
    let task=app.dispatch_command(&format!("BEDIT_BEGIN:{}",insert.value()));drive(&mut app,task);
    assert!(app.tabs[i].active_block_edit_session().is_some());
    draw(&mut app,-800);
    assert!(app.tabs[i].dirty);
    let task=app.project_save_all();drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    assert!(!app.tabs[i].dirty);
    assert!(app.content_matches_persisted(i));
    let path=app.tabs[i].current_path.as_ref().unwrap().clone();
    let bytes=std::fs::read(&path).unwrap();
    let written=crate::io::load_file(&path).unwrap();
    let resident=&app.tabs[i].scene.session.document;
    let block=resident.block_records.get("F1_SAVED_BLOCK").unwrap();
    let published=written.block_records.get("F1_SAVED_BLOCK").unwrap();
    assert_eq!(block.block_end_handle,published.block_end_handle);
    assert_eq!(block.entity_handles,published.entity_handles);
    assert!(block.entity_handles.iter().all(|h|h.value()<block.block_end_handle.value()),"termination must precede capture/publication, not a later BSAVE");
    assert_eq!(line_ys(resident),line_ys(&written));
    let confirmed=resident.clone();
    let task=app.dispatch_command("BSAVE");drive(&mut app,task);
    assert_eq!(app.tabs[i].scene.session.document,confirmed,"BSAVE after project publication must preserve the complete confirmed material");
    let task=app.dispatch_command("BCLOSE");drive(&mut app,task);
    assert!(app.tabs[i].active_block_edit_session().is_none());
    assert_eq!(line_ys(&app.tabs[i].scene.session.document),line_ys(&written));
    assert_eq!(std::fs::read(&path).unwrap(),bytes);
    assert!(!app.tabs[i].dirty);
    assert!(app.content_matches_persisted(i));
    assert!(!app.project_has_dirty(&session));
}
