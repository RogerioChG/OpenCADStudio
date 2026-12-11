use super::*;
use crate::command::StepInput;
use document::{entities::Line, types::Vector3, EntityType};
use glam::DVec3;

#[path = "balloon_bounds_tests.rs"]
mod balloon_bounds_tests;

#[path = "legacy_table_history_tests.rs"]
mod legacy_table_history_tests;

fn app() -> OpenCADStudio {
    let mut app = OpenCADStudio::new_for_test();
    let _ = app.automation_op(r#"{"op":"new"}"#);
    app.tabs[app.active_tab]
        .scene
        .session
        .document
        .header
        .insertion_units = 4;
    app.tabs[app.active_tab]
        .scene
        .session
        .document
        .header
        .measurement = 1;
    app
}
/// Estabelece um ponto de verificação real por SaveAs público antes de medir a
/// próxima edição. Mantenha o diretório devolvido vivo no chamador durante a reaplicação do histórico.
fn saved_mechanical_test_baseline(app: &mut OpenCADStudio) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mechanical-saved-baseline.dwg");
    assert!(path.is_absolute(), "baseline must have its own absolute path: {}", path.display());
    let i = app.active_tab;
    let result = app.automation_op(&serde_json::json!({"op":"save","path":path}).to_string());
    assert_eq!(result["ok"], true, "real saved baseline failed: {result}");
    assert_eq!(app.active_tab, i);
    assert_eq!(app.tabs[i].current_path.as_deref(), Some(path.as_path()), "SaveAs must publish the actual baseline path: {result}");
    assert!(!app.tabs[i].dirty, "successful persisted baseline must be clean: {result}");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("baseline bytes {}: {e}", path.display()));
    assert!(bytes.len() > 6 && bytes.starts_with(b"AC10"), "baseline must contain a real DWG: {} ({} bytes)", path.display(), bytes.len());
    // Leitor sem interface gráfica, não um segundo editor/App: sem segunda concessão (lease) de posse.
    let readback = crate::io::load_file(&path)
        .unwrap_or_else(|e| panic!("baseline readback {}: {e}", path.display()));
    let live = &app.tabs[i].scene.session.document;
    let loaded = mechanical::load_document(&readback).expect("baseline readback mechanical state");
    assert_eq!(loaded, mechanical::load_document(live).expect("saved live mechanical state"), "readback must preserve existing domain authority");
    if let mechanical::LoadedDocument::Known(model) = &loaded {
        for occurrence in &model.occurrences {
            for &handle in &occurrence.entity_ids {
                assert!(readback.get_entity(Handle::new(handle)).is_some(), "saved occurrence {} binding {handle} must exist", occurrence.id.0);
            }
        }
        for list in &model.parts_lists {
            assert!(matches!(readback.get_entity(Handle::new(list.entity_id)), Some(EntityType::Table(_))), "saved parts list {} binding must remain TABLE", list.id.0);
        }
    }
    // Tanto para a base genérica quanto para a mecânica, prova a identidade/as dimensões
    // da grade da TABLE e o texto lógico das células sem achatar metadados do codec/brutos.
    for entity in live.entities() {
        if let EntityType::Table(table) = entity {
            let h = table.common.handle;
            let Some(EntityType::Table(back)) = readback.get_entity(h) else { panic!("saved TABLE {h} must read back"); };
            assert_eq!(back.columns.len(), table.columns.len(), "baseline TABLE {h} columns");
            assert_eq!(back.rows.len(), table.rows.len(), "baseline TABLE {h} rows");
            for (row, cells) in table.rows.iter().enumerate() {
                assert_eq!(back.rows[row].cells.len(), cells.cells.len(), "baseline TABLE {h} row {row}");
                for col in 0..cells.cells.len() {
                    assert_eq!(back.cell_text(row, col), table.cell_text(row, col), "baseline TABLE {h} cell ({row},{col})");
                }
            }
        }
    }
    dir
}

/// Transfere um desenho realmente salvo para o próximo editor pela operação
/// pública de fechar. A automação do Protocol1 leva a tarefa TabClose devolvida até a
/// conclusão; não há mutação manual de concessão, token ou estado modificado (dirty) nem descarte do App.
fn close_saved_mechanical_editor(app: &mut OpenCADStudio, path: &std::path::Path) {
    let i = app.active_tab;
    let id = app.tabs[i].id;
    assert_eq!(app.tabs[i].current_path.as_deref(), Some(path), "close the actual saved source");
    assert!(!app.tabs[i].dirty, "source must be clean from successful Save before Close");
    assert!(app.tabs[i].active_cmd.is_none());
    assert!(app.tabs[i].history.pending.is_none());
    assert!(app.file_jobs.opening.is_none());
    assert!(app.file_jobs.active_save_jobs.is_empty());
    assert!(app.file_jobs.saves_after_autosave.is_empty());
    assert!(app.pending.pending_close.is_none());
    assert!(app.pending.pending_block_close.is_none());
    assert!(app.pending.pending_tab_closes.is_empty());
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("saved source {} before Close: {e}", path.display()));
    assert!(!bytes.is_empty(), "Save must have produced real source bytes");
    let closed = app.automation_op(&serde_json::json!({
        "protocol":1,"op":"close","request_id":"mechanical-saved-editor-close","document_id":id
    }).to_string());
    assert_eq!(closed["ok"], true, "public Close failed: {closed}");
    assert_eq!(closed["result"]["closed"], true, "public Close did not close: {closed}");
    assert_eq!(closed["result"]["closed_document_id"], id, "public Close targeted wrong editor: {closed}");
    assert!(app.tabs.iter().all(|tab| tab.id != id && tab.current_path.as_deref() != Some(path)), "saved source tab/path must be gone: {closed}");
    assert!(app.pending.pending_close.is_none(), "Close must not await an unsaved decision: {closed}");
    assert!(app.pending.pending_block_close.is_none());
    assert!(app.pending.pending_tab_closes.is_empty());
    assert!(app.file_jobs.active_save_jobs.is_empty());
    assert!(app.file_jobs.saves_after_autosave.is_empty());
    assert_eq!(std::fs::read(path).unwrap(), bytes, "clean Close must preserve the saved transport bytes");
}

fn assert_reopened_mechanical_editor(app: &OpenCADStudio, path: &std::path::Path, opened: &serde_json::Value) {
    let tab = &app.tabs[app.active_tab];
    assert_eq!(tab.current_path.as_deref(), Some(path), "public Open path: {opened}");
    assert!(!tab.is_start && !tab.dirty, "public Open must adopt a clean drawing: {opened}");
    assert!(tab.edit_lease.is_some(), "reopened fixture must acquire its editor lease after public Close: {opened}");
    assert!(!tab.edit_lock_conflict, "reopened fixture must be editable before the original two pin edits: {opened}");
}

fn report_reopened_mechanical_pin(app: &OpenCADStudio, format: &str, number: u32) {
    let tab=&app.tabs[app.active_tab];
    eprintln!("REOPEN_PIN format={format} number={number} document={} dirty={} lease={} conflict={} command={:?} rows={:?}\nCOMMAND_LINE\n{}",
        tab.id,tab.dirty,tab.edit_lease.is_some(),tab.edit_lock_conflict,
        tab.active_cmd.as_ref().map(|c|c.prompt()),rows(app),app.command_line.history_plain_text());
    for list in genuine_table_handles(app) {
        if let Some(EntityType::Table(t))=tab.scene.session.document.get_entity(list) {
            eprintln!("REOPEN_PIN_TABLE source={list} guard={:?} name={:?} resolved_by_handle={:?}",t.block_record_handle,t.block_name,
                t.block_record_handle.and_then(|h|tab.scene.session.document.block_records.iter().find(|b|b.handle==h)).map(|b|(b.handle,b.name.as_str(),b.entity_handles.len())));
        }
    }
}

fn capture_mechanical_transport_diagnostic(app: &OpenCADStudio, case: &str, format: &str, phase: &str, path: &std::path::Path) {
    use std::io::Write as _;
    let Some(root)=std::env::var_os("OCM_TABLE_REPLAY_EVIDENCE_DIR") else {return;};
    static SERIAL: std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
    let serial=SERIAL.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
    let parent=std::path::PathBuf::from(root).join("transport-projection");
    std::fs::create_dir_all(&parent).unwrap();
    let folder=parent.join(format!("{case}-{format}-{phase}-{serial:03}"));
    std::fs::create_dir(&folder).unwrap(); // só evidência nova; nunca sobrescrever
    let write=|name:&str,value:&serde_json::Value| {
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(folder.join(name)).unwrap();
        serde_json::to_writer(&mut file,value).unwrap();file.flush().unwrap();
    };
    let doc=&app.tabs[app.active_tab].scene.session.document;
    write("live.document.json",&serde_json::to_value(doc).unwrap());
    let handles=genuine_table_handles(app);
    for &h in &handles {
        write(&format!("live-source-{}.projection.json",h.value()),
            &ocs_model::entities::table::picture::table_placement_diagnostic(doc,h));
    }
    let mut status=serde_json::json!({"case":case,"format":format,"phase":phase,"path":path,
        "document_id":app.tabs[app.active_tab].id,"dirty":app.tabs[app.active_tab].dirty,"sources":handles});
    match std::fs::read(path) {
        Ok(bytes)=>{
            let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(folder.join(format!("transport.{format}"))).unwrap();
            file.write_all(&bytes).unwrap();file.flush().unwrap();status["transport_bytes"]=serde_json::json!(bytes.len());
            match crate::io::load_file(path) {
                Ok(readback)=>{
                    write("readback.document.json",&serde_json::to_value(&readback).unwrap());
                    for &h in &handles {
                        write(&format!("readback-source-{}.projection.json",h.value()),
                            &ocs_model::entities::table::picture::table_placement_diagnostic(&readback,h));
                    }
                    status["readback"]=serde_json::json!("ok");
                }
                Err(e)=>status["readback_error"]=serde_json::json!(e),
            }
        }
        Err(e)=>status["transport_read_error"]=serde_json::json!(e.to_string()),
    }
    write("capture.json",&status);
    eprintln!("MECHANICAL_TRANSPORT_DIAGNOSTIC {}",folder.display());
}

fn line(app: &mut OpenCADStudio, y: f64) -> Handle {
    let mut line = Line::new();
    line.start = Vector3::new(0., y, 0.);
    line.end = Vector3::new(10., y, 0.);
    app.tabs[app.active_tab]
        .scene
        .add_entity(EntityType::Line(line))
}
fn text(app: &mut OpenCADStudio, value: &str) {
    let _ = app.feed_command(StepInput::Text(value.into()));
}
fn enter(app: &mut OpenCADStudio) {
    let _ = app.feed_command(StepInput::Enter);
}
fn point(app: &mut OpenCADStudio, x: f64, y: f64) {
    let _ = app.feed_command(StepInput::Point(DVec3::new(x, y, 0.)));
}
fn select(app: &mut OpenCADStudio, h: Handle) {
    app.tabs[app.active_tab].scene.replace_selection_exact(&[h]);
}
fn reference(app: &mut OpenCADStudio, h: Handle, code: &str) {
    select(app, h);
    let _ = app.dispatch_ribbon_command("OCMPARTREF");
    for value in [code, "Plate with spaces", "Steel", "A", "V1"] {
        text(app, value);
    }
    assert!(app.tabs[app.active_tab].active_cmd.is_none());
    assert!(
        mechanical::occurrence_for_handle(&app.tabs[app.active_tab].scene.session, h).is_ok(),
        "reference command must create the selected physical occurrence"
    );
}
fn rows(app: &OpenCADStudio) -> Vec<mechanical::BomRow> {
    mechanical::bom(&app.tabs[app.active_tab].scene.session).unwrap()
}
fn table_count(app: &OpenCADStudio) -> usize {
    app.tabs[app.active_tab]
        .scene
        .session
        .document
        .entities()
        .filter(|e| matches!(e, EntityType::Table(_)))
        .count()
}

#[test]
fn mechanical_flow_uses_real_commands_and_snapshot_undo_redo() {
    let mut app = app();
    let a = line(&mut app, 0.);
    let side = line(&mut app, 10.);
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    reference(&mut app, a, "P1");
    assert_eq!(rows(&app)[0].quantity, 1);

    select(&mut app, a);
    let _baseline_guard = saved_mechanical_test_baseline(&mut app);
    let _ = app.dispatch_command("OCMPARTEDIT");
    enter(&mut app);
    enter(&mut app);
    text(&mut app, "Aluminum");
    enter(&mut app);
    enter(&mut app);
    assert_eq!(rows(&app)[0].material, "Aluminum");
    assert!(app.tabs[app.active_tab].dirty);
    app.undo_active_tab();
    assert_eq!(rows(&app)[0].material, "Steel");
    assert!(!app.tabs[app.active_tab].dirty);
    app.redo_active_tab();
    assert_eq!(rows(&app)[0].material, "Aluminum");
    assert!(app.tabs[app.active_tab].dirty);

    select(&mut app, a);
    let _ = app.dispatch_command("OCMVIEWREF");
    let _ = app.feed_command(StepInput::SelectionComplete(vec![side]));
    enter(&mut app);
    assert_eq!(rows(&app)[0].quantity, 1);
    let i = app.active_tab;
    let occurrence = mechanical::occurrence_for_handle(&app.tabs[i].scene.session, side).unwrap();
    app.undo_active_tab();
    assert!(mechanical::occurrence_for_handle(&app.tabs[i].scene.session, side).is_err());
    app.redo_active_tab();
    assert_eq!(
        mechanical::occurrence_for_handle(&app.tabs[i].scene.session, side).unwrap(),
        occurrence
    );
    let _ = app.dispatch_command("OCMPARTSLIST");
    point(&mut app, 40., 40.);
    assert_eq!(table_count(&app), 1);
    app.undo_active_tab();
    assert_eq!(table_count(&app), 0);
    app.redo_active_tab();
    assert_eq!(table_count(&app), 1);
    for y in [20., 30.] {
        select(&mut app, a);
        let _ = app.dispatch_command("OCMBALLOON");
        point(&mut app, 5., 0.);
        point(&mut app, 20., y);
    }
    assert_eq!(rows(&app)[0].quantity, 1);
    select(&mut app, a);
    let _ = app.dispatch_command("OCMITEMNUMBER");
    text(&mut app, "12");
    assert_eq!(rows(&app)[0].item_number, 12);
    let _ = app.dispatch_command("OCMRENUMBER");
    text(&mut app, "APPLY");
    assert_eq!(rows(&app)[0].item_number, 12);
    let _ = app.dispatch_command("OCMUPDATE");
    text(&mut app, "APPLY");
    let _ = app.dispatch_command("OCMBOM");
    let _ = app.dispatch_command("OCMAUDIT");
    assert!(mechanical::audit(&app.tabs[app.active_tab].scene.session)
        .unwrap()
        .is_empty());
}

#[test]
fn mechanical_cancel_and_wrong_document_leave_state_unchanged() {
    let mut app = app();
    let a = line(&mut app, 0.);
    let id = app.tabs[app.active_tab].id;
    let structure = app.tabs[app.active_tab]
        .scene
        .session
        .document
        .snapshot_structure();
    select(&mut app, a);
    let _ = app.dispatch_command("OCMPARTREF");
    text(&mut app, "P1");
    let _ = app.feed_command(StepInput::Escape);
    assert!(rows(&app).is_empty());
    assert_eq!(
        app.tabs[app.active_tab]
            .scene
            .session
            .document
            .snapshot_structure(),
        structure
    );
    let request = Apply {
        document: id,
        command: "OCMSETUP".into(),
        handles: vec![],
        target: None,
        fields: PartFields::default(),
        anchor: None,
        position: None,
        item_number: None,
    };
    let _ = app.automation_op(r#"{"op":"new"}"#);
    let new_i = app.active_tab;
    let before = app.tabs[new_i].scene.session.document.snapshot_structure();
    let _ = apply(
        &mut app,
        &format!("_OCMAPPLY {}", serde_json::to_string(&request).unwrap()),
        new_i,
    );
    assert_eq!(
        app.tabs[new_i].scene.session.document.snapshot_structure(),
        before
    );
}

#[test]
fn mechanical_fixed_number_collision_is_atomic_and_undoable() {
    let mut app = app();
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    let a = line(&mut app, 0.);
    let b = line(&mut app, 10.);
    reference(&mut app, a, "A");
    reference(&mut app, b, "B");
    select(&mut app, a);
    let _ = app.dispatch_command("OCMITEMNUMBER");
    text(&mut app, "20");
    assert_eq!(
        rows(&app)
            .iter()
            .find(|r| r.code == "A")
            .unwrap()
            .item_number,
        20
    );
    let before = rows(&app)
        .iter()
        .map(|r| (r.code.clone(), r.item_number))
        .collect::<Vec<_>>();
    select(&mut app, b);
    let _ = app.dispatch_command("OCMITEMNUMBER");
    text(&mut app, "20");
    assert_eq!(
        rows(&app)
            .iter()
            .map(|r| (r.code.clone(), r.item_number))
            .collect::<Vec<_>>(),
        before
    );
    app.undo_active_tab();
    assert_ne!(
        rows(&app)
            .iter()
            .find(|r| r.code == "A")
            .unwrap()
            .item_number,
        20
    );
    app.redo_active_tab();
    assert_eq!(
        rows(&app)
            .iter()
            .find(|r| r.code == "A")
            .unwrap()
            .item_number,
        20
    );
    select(&mut app, a);
    let _ = app.dispatch_command("OCMITEMNUMBER");
    text(&mut app, "0");
    let _ = app.dispatch_command("OCMRENUMBER");
    text(&mut app, "APPLY");
    assert_ne!(
        rows(&app)
            .iter()
            .find(|r| r.code == "A")
            .unwrap()
            .item_number,
        20
    );
}

#[test]
fn mechanical_setup_noop_keeps_clean_state_and_redo() {
    let mut app = app();
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    let a = line(&mut app, 0.);
    reference(&mut app, a, "A");
    app.undo_active_tab();
    app.tabs[app.active_tab].dirty = false;
    let i = app.active_tab;
    let undo_depth = app.tabs[i].history.undo_stack.len();
    let redo_depth = app.tabs[i].history.redo_stack.len();
    assert!(redo_depth > 0);
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    assert!(!app.tabs[i].dirty);
    assert_eq!(app.tabs[i].history.undo_stack.len(), undo_depth);
    assert_eq!(app.tabs[i].history.redo_stack.len(), redo_depth);
    app.redo_active_tab();
    assert_eq!(rows(&app)[0].code, "A");
}

#[test]
fn mechanical_setup_rejects_incompatible_units_without_history() {
    let mut app = app();
    let i = app.active_tab;
    app.tabs[i].scene.session.document.header.insertion_units = 1;
    app.tabs[i].dirty = false;
    let before = app.tabs[i].scene.session.document.snapshot_structure();
    let depth = app.tabs[i].history.undo_stack.len();
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    assert_eq!(
        app.tabs[i].scene.session.document.snapshot_structure(),
        before
    );
    assert_eq!(app.tabs[i].history.undo_stack.len(), depth);
    assert!(!app.tabs[i].dirty);
}

#[test]
fn mechanical_physical_repetitions_sum_and_reference_undo_keeps_geometry() {
    let mut app = app();
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    let a = line(&mut app, 0.);
    let b = line(&mut app, 10.);
    reference(&mut app, a, "P1");
    reference(&mut app, b, "P1");
    assert_eq!(rows(&app).len(), 1);
    assert_eq!(rows(&app)[0].quantity, 2);
    app.undo_active_tab();
    assert_eq!(rows(&app)[0].quantity, 1);
    assert!(app.tabs[app.active_tab]
        .scene
        .session
        .document
        .get_entity(b)
        .is_some());
    app.redo_active_tab();
    assert_eq!(rows(&app)[0].quantity, 2);
}

/// O idioma vale para o processo inteiro. Execute este teste sozinho com --ignored --test-threads=1.
#[test]
#[ignore = "global locale: execute explicitly in an isolated test process"]
fn mechanical_parts_list_pt_br_headers_survive_update() {
    let mut app = app();
    struct RestoreLocale(crate::i18n::Language);
    impl Drop for RestoreLocale {
        fn drop(&mut self) {
            let _ = crate::i18n::set_language(self.0);
        }
    }
    let _restore = RestoreLocale(crate::i18n::active_language());
    crate::i18n::set_language(crate::i18n::Language::PtBr).unwrap();
    assert_eq!(
        crate::i18n::ribbon_module_title("mechanical", "Mechanical"),
        "Mecânica"
    );
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    let a = line(&mut app, 0.);
    reference(&mut app, a, "P1");
    let _ = app.dispatch_command("OCMPARTSLIST");
    point(&mut app, 40., 40.);
    let i = app.active_tab;
    let table = app.tabs[i]
        .scene
        .session
        .document
        .entities()
        .find_map(|e| {
            if let EntityType::Table(t) = e {
                Some(t.common.handle)
            } else {
                None
            }
        })
        .unwrap();
    let headers = |app: &OpenCADStudio| {
        let Some(EntityType::Table(t)) = app.tabs[app.active_tab]
            .scene
            .session
            .document
            .get_entity(table)
        else {
            panic!("missing TABLE")
        };
        (0..7)
            .map(|column| t.cell_text(0, column).unwrap_or("").to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        headers(&app),
        [
            "Item",
            "Código",
            "Descrição",
            "Material",
            "Revisão",
            "Variante",
            "Quantidade"
        ]
    );
    // Um cabeçalho intencional do usuário é dado de apresentação, mantido pela atualização.
    app.push_undo_snapshot(i, "Custom mechanical header");
    let Some(EntityType::Table(t)) = app.tabs[i].scene.session.document.get_entity_mut(table)
    else {
        unreachable!()
    };
    t.set_cell_text(0, 1, "Código interno");
    app.tabs[i].dirty = true;
    app.finish_pending_history(i);
    let _ = app.dispatch_command("OCMUPDATE");
    text(&mut app, "APPLY");
    assert_eq!(headers(&app)[1], "Código interno");
    assert_eq!(headers(&app)[6], "Quantidade");
}

#[test]
fn mechanical_placement_refusal_keeps_existing_redo_dirty_and_unpublished_history() {
    let mut app = app();
    let entity = line(&mut app, 0.0);
    let i = app.active_tab;
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    reference(&mut app, entity, "A");
    let table =
        mechanical::create_parts_list(&mut app.tabs[i].scene.session, [20., 30., 0.]).unwrap();
    // R2: uma TABLE nova rotacionada sem posicionamento elegível NÃO é uma recusa.
    // Instala uma carga futura conhecida neste alvo exato e prova que a
    // alteração real pedida do item precisa validar (não apagar) essa carga.
    let record = placement_record_handle(&app.tabs[i].scene.session.document, table);
    let Some(document::objects::ObjectType::XRecord(r)) = app.tabs[i].scene.session.document.objects.get_mut(&record) else { panic!() };
    assert!(matches!(r.entries.first(), Some(e) if e.code == 340 && matches!(e.value, document::objects::XRecordValue::Handle(h) if h == table)));
    let mut payload: serde_json::Value = serde_json::from_slice(&placement_payload_bytes(r)).unwrap();
    assert!(payload["anchors"].as_array().unwrap().is_empty());
    assert!(payload["picture"].is_null());
    payload["schema_version"] = serde_json::json!(99);
    payload["future_opaque"] = serde_json::json!("retain exact bytes R2");
    r.entries.truncate(1);
    for chunk in serde_json::to_string(&payload).unwrap().as_bytes().chunks(100) {
        r.entries.push(document::objects::XRecordEntry::string(1, String::from_utf8(chunk.to_vec()).unwrap()));
    }
    let future_bytes = placement_payload_bytes(r);
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&future_bytes).unwrap()["schema_version"], 99);
    assert_ne!(rows(&app)[0].item_number, 12345, "public command must request a real TABLE change");
    let Some(EntityType::Table(t)) = app.tabs[i].scene.session.document.get_entity(table) else { panic!() };
    assert!(t.block_record_handle.is_none() && t.block_name.is_empty());
    select(&mut app, entity);
    app.tabs[i].dirty = false;
    app.push_undo_snapshot(i, "Placement refusal redo control");
    let Some(EntityType::Line(line)) = app.tabs[i].scene.session.document.get_entity_mut(entity)
    else {
        panic!()
    };
    line.end.x = 42.0;
    app.tabs[i].dirty = true;
    app.finish_pending_history(i);
    app.undo_active_tab();
    let mut doc = app.tabs[i].scene.session.document.clone();
    let structure = doc.snapshot_structure();
    let next = doc.next_handle();
    let undo = app.tabs[i].history.undo_stack.len();
    let redo = app.tabs[i].history.redo_stack.len();
    let dirty = app.tabs[i].dirty;
    assert!(redo > 0);
    let _ = app.dispatch_command("OCMITEMNUMBER");
    text(&mut app, "12345");
    assert_eq!(app.tabs[i].scene.session.document, doc);
    assert_eq!(app.tabs[i].scene.session.document.snapshot_structure(), structure);
    assert_eq!(app.tabs[i].scene.session.document.next_handle(), next);
    assert_eq!(app.tabs[i].dirty, dirty);
    assert_eq!(app.tabs[i].history.undo_stack.len(), undo);
    assert_eq!(app.tabs[i].history.redo_stack.len(), redo);
    assert!(app.tabs[i].history.pending.is_none());
    let Some(document::objects::ObjectType::XRecord(r)) = app.tabs[i].scene.session.document.objects.get(&record) else { panic!() };
    assert_eq!(placement_payload_bytes(r), future_bytes, "future payload retained byte-exact");
    assert_ne!(rows(&app)[0].item_number, 12345);
    app.redo_active_tab();
    let Some(EntityType::Line(line)) = app.tabs[i].scene.session.document.get_entity(entity) else {
        panic!()
    };
    assert_eq!(
        line.end.x, 42.0,
        "pre-existing redo content survives refusal"
    );
}

#[test]
fn generic_table_property_generation_save_and_replay_add_no_new_placement_metadata() {
    let mut app = app();
    let i = app.active_tab;
    let mut t = document::entities::Table::new(Vector3::ZERO, 1, 1);
    t.set_cell_text(0, 0, "Generic");
    t.set_uniform_column_width(25.0);
    t.set_uniform_row_height(6.0);
    app.push_undo_snapshot(i, "TABLE generic contract");
    let h = app
        .commit_entity_handle(EntityType::Table(Box::new(t)))
        .unwrap();
    app.finish_pending_history(i);
    let _baseline_guard = saved_mechanical_test_baseline(&mut app);
    let doc = &app.tabs[i].scene.session.document;
    assert!(matches!(
        mechanical::load_document(doc).unwrap(),
        mechanical::LoadedDocument::Absent
    ));
    assert!(doc
        .get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT")
        .is_none());
    assert!(!doc.app_ids.contains("OCS_TABLE_PLACEMENT_PROOF"));
    let request = serde_json::json!({"protocol":1,"op":"set_properties","request_id":"generic-table-proof-contract","document_id":app.tabs[i].id,"collection":"entities","handle":format!("{:X}",h.value()),"updates":[{"path":"/columns/0/width","expected":25.0,"value":40.0}]});
    let result = app.automation_op(&request.to_string());
    assert_eq!(result["ok"], true, "{result}");
    app.finish_pending_history(i);
    assert!(app.tabs[i].dirty);
    app.undo_active_tab();
    assert!(!app.tabs[i].dirty);
    let Some(EntityType::Table(t)) = app.tabs[i].scene.session.document.get_entity(h) else {
        panic!()
    };
    assert_eq!(t.columns[0].width, 25.0);
    app.redo_active_tab();
    assert!(app.tabs[i].dirty);
    let Some(EntityType::Table(t)) = app.tabs[i].scene.session.document.get_entity(h) else {
        panic!()
    };
    assert_eq!(t.columns[0].width, 40.0);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("generic-table.dwg");
    let saved = app.automation_op(&serde_json::json!({"op":"save","path":path}).to_string());
    assert_eq!(saved["ok"], true, "{saved}");
    let mut reopened = OpenCADStudio::new_for_test();
    assert_eq!(
        reopened.automation_op(&serde_json::json!({"op":"open","path":path}).to_string())["ok"],
        true
    );
    for app in [&app, &reopened] {
        let doc = &app.tabs[app.active_tab].scene.session.document;
        assert!(doc
            .get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT")
            .is_none());
        assert!(!doc.app_ids.contains("OCS_TABLE_PLACEMENT_PROOF"));
        assert!(matches!(
            mechanical::load_document(doc).unwrap(),
            mechanical::LoadedDocument::Absent
        ));
    }
}

fn placement_record_handle(doc: &document::Document, table: Handle) -> Handle {
    let owner = doc.get_subdictionary("OCS_TABLE_DERIVED_PLACEMENT").unwrap();
    let Some(document::objects::ObjectType::Dictionary(d)) = doc.objects.get(&owner) else { panic!() };
    d.get(&format!("T{:X}", table.value())).unwrap()
}
fn placement_payload_bytes(rec: &document::objects::XRecord) -> Vec<u8> {
    rec.entries.iter().filter_map(|e| (e.code == 1).then(|| e.value.as_string()).flatten()).collect::<String>().into_bytes()
}

#[test]
fn mechanical_resource_after_picture_refresh_captures_metadata_then_allows_public_edit() {
    for active in [false,true] {
        let mut app=app();let entity=line(&mut app,0.);let i=app.active_tab;
        let _=app.dispatch_command("OCMSETUP");text(&mut app,"METRIC");reference(&mut app,entity,"R1");
        let h=mechanical::create_parts_list(&mut app.tabs[i].scene.session,[20.,30.,0.]).unwrap();
        assert!(ocs_model::entities::table::picture::refresh_table_picture(&mut app.tabs[i].scene.session.document,h,!active));
        let _baseline_guard = saved_mechanical_test_baseline(&mut app);
        let Some(EntityType::Table(t))=app.tabs[i].scene.session.document.get_entity(h) else {panic!()};
        assert_eq!(t.block_record_handle.is_some(),active);
        let style=t.base_style.as_ref().unwrap().text_style_handle.unwrap();
        let style_name=app.tabs[i].scene.session.document.text_styles.iter().find(|s|s.handle==style).unwrap().name.clone();
        let rec=placement_record_handle(&app.tabs[i].scene.session.document,h);
        let Some(document::objects::ObjectType::XRecord(r))=app.tabs[i].scene.session.document.objects.get(&rec) else {panic!()};
        let payload=placement_payload_bytes(r);
        let decoded:serde_json::Value=serde_json::from_slice(&payload).unwrap();
        assert!(decoded["picture"].is_object());assert!(decoded["anchors"].as_array().unwrap().is_empty());
        let old_doc=app.tabs[i].scene.session.document.clone();
        let next=old_doc.next_handle();let undo=app.tabs[i].history.undo_stack.len();
        // Mesmo limite de instantâneo estrutural completo dos chamadores de propriedade
        // e mecânicos em produção; a mutação só de prova ocorre antes de concluir.
        app.push_undo_snapshot(i,"Resource edit plus derived TABLE proof");
        let old_width=app.tabs[i].scene.session.document.text_styles.get(&style_name).unwrap().width_factor;
        let new_width=old_width*0.7;
        app.tabs[i].scene.session.document.text_styles.get_mut(&style_name).unwrap().width_factor=new_width;
        assert!(ocs_model::entities::table::picture::refresh_table_picture_in_candidate(&mut app.tabs[i].scene.session.document,h,!active,ocs_model::entities::table::picture::CapturedTableIntent::RenewKnownEffects).unwrap().changed(),"proof mutation must report true");
        let Some(document::objects::ObjectType::XRecord(r))=app.tabs[i].scene.session.document.objects.get(&rec) else {panic!()};
        let renewed=placement_payload_bytes(r);assert_ne!(renewed,payload);
        assert_eq!(app.tabs[i].scene.session.document.next_handle(),next);
        app.tabs[i].dirty=true;app.finish_pending_history(i);
        assert_eq!(app.tabs[i].history.undo_stack.len(),undo+1);assert!(app.tabs[i].dirty);
        let exact=app.tabs[i].scene.session.document.clone();
        assert!(!ocs_model::entities::table::picture::refresh_table_picture(&mut app.tabs[i].scene.session.document,h,!active));
        assert_eq!(app.tabs[i].scene.session.document,exact);
        assert_eq!(app.tabs[i].history.undo_stack.len(),undo+1);
        app.undo_active_tab();assert_eq!(app.tabs[i].scene.session.document,old_doc);assert!(!app.tabs[i].dirty);
        app.redo_active_tab();assert_eq!(app.tabs[i].scene.session.document,exact);assert!(app.tabs[i].dirty);
        select(&mut app,entity);let _=app.dispatch_command("OCMITEMNUMBER");text(&mut app,"12345");
        assert!(rows(&app).iter().any(|r|r.item_number==12345),"public edit after refresh succeeds in either representation");
        assert!(app.tabs[i].history.pending.is_none());
        app.undo_active_tab();assert!(!rows(&app).iter().any(|r|r.item_number==12345));
        app.redo_active_tab();assert!(rows(&app).iter().any(|r|r.item_number==12345));
    }
}


fn genuine_7766_app()->OpenCADStudio {
    let path=std::env::var_os("OCS_TABLE_7766_FIXTURE").map(std::path::PathBuf::from)
        .unwrap_or_else(||std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/ocs_model/tests/fixtures/table-picture-7766-base-fill.json"));
    let bytes=std::fs::read(&path).unwrap_or_else(|e|panic!("approved genuine7766 fixture required at {}: {e}; no skip or authority synthesis",path.display()));
    let mut app=app();let i=app.active_tab;
    app.tabs[i].scene.session.document=serde_json::from_slice(&bytes).unwrap();
    let mechanical::LoadedDocument::Known(model)=mechanical::load_document(&app.tabs[i].scene.session.document).unwrap() else {panic!("fixture STATE must already exist");};
    assert_eq!(model.parts_lists.len(),2);assert_eq!(model.occurrences.len(),2);
    app.tabs[i].scene.rebuild_derived_caches();app.tabs[i].dirty=false;app
}
fn genuine_table_handles(app:&OpenCADStudio)->Vec<Handle> {
    let mechanical::LoadedDocument::Known(model)=mechanical::load_document(&app.tabs[app.active_tab].scene.session.document).unwrap() else {panic!()};
    model.parts_lists.iter().map(|l|Handle::new(l.entity_id)).collect()
}
fn fixture_background_members(doc:&document::Document,h:Handle)->usize {
    let Some(EntityType::Table(t))=doc.get_entity(h) else {panic!()};
    // Imagens ativas da TABLE são resolvidas pelo identificador, como faz o renderizador
    // real de block_ref. O leitor pode legitimamente deixar block_name vazio.
    let block = if let Some(handle) = t.block_record_handle {
        doc.block_records.iter().find(|record| record.handle == handle)
    } else {
        crate::entities::block_ref::block_record_by_name(doc, &t.block_name)
    }.unwrap_or_else(|| panic!("TABLE {h}: actual picture missing: name={:?}, handle={:?}, records={:?}",
        t.block_name,t.block_record_handle,doc.block_records.iter().map(|r|(r.handle,r.name.as_str(),r.entity_handles.len())).collect::<Vec<_>>()));
    assert!(!block.entity_handles.is_empty(), "TABLE {h}: picture has no real members");
    block.entity_handles.iter().filter(|member|matches!(doc.get_entity(**member),Some(EntityType::Solid(_)))).count()
}
fn assert_replayed_document_values(actual:&document::Document,expected:&document::Document) {
    // A reaplicação do delta de entidades pode fazer swap-remove/append no armazenamento
    // plano; a ordem do vetor e o índice correspondente não são a ordem do desenho. Prova
    // cada valor pela identidade, mais a estrutura exata (incluindo pertença/ordem nos blocos,
    // NOD/STATE/provas, recursos, alocador e cabeçalho) sem normalizá-la.
    let mut actual_structure=actual.clone();let mut expected_structure=expected.clone();
    assert_eq!(actual_structure.snapshot_structure(),expected_structure.snapshot_structure());
    assert_eq!(actual.entities().count(),expected.entities().count());
    for entity in expected.entities() {
        assert_eq!(actual.get_entity(entity.common().handle),Some(entity),"entity {}",entity.common().handle);
        if matches!(entity, EntityType::Table(_)) {
            let h=entity.common().handle;
            let render = |doc:&document::Document| format!("{:?}",crate::scene::convert::tess::tessellate_entity(
                doc,&Default::default(),None,[0.08,0.08,0.08,1.],1.,None,doc.get_entity(h).unwrap(),None,None,None,None,&Default::default(),Default::default()));
            assert_eq!(render(actual),render(expected),"complete TABLE render after replay: {h}");
        }
    }
}
fn public_update(app:&mut OpenCADStudio) {
    let _=app.dispatch_command("OCMUPDATE");text(app,"APPLY");assert!(app.tabs[app.active_tab].active_cmd.is_none());
}
fn public_move_table(app:&mut OpenCADStudio,h:Handle,delta:Vector3) {
    let i=app.active_tab;select(app,h);let _=app.run_command_line("MOVE");
    if app.tabs[i].active_cmd.as_ref().is_some_and(|c|c.selection_gathering().is_some_and(|s|s.is_selection_gathering())) {
        let _=app.feed_command(StepInput::SelectionComplete(vec![h]));
    }
    let _=app.feed_command(StepInput::Point(DVec3::ZERO));
    let _=app.feed_command(StepInput::Point(DVec3::new(delta.x,delta.y,delta.z)));
    assert!(app.tabs[i].active_cmd.is_none());
}

#[test]
fn mechanical_genuine_7766_public_repair_and_noop_have_complete_history() {
    let mut app=genuine_7766_app();let i=app.active_tab;let handles=genuine_table_handles(&app);
    for h in &handles {assert_eq!(fixture_background_members(&app.tabs[i].scene.session.document,*h),0);}
    let before=app.tabs[i].scene.session.document.clone();let depth=app.tabs[i].history.undo_stack.len();
    public_update(&mut app);
    assert_eq!(app.tabs[i].history.undo_stack.len(),depth+1);assert!(app.tabs[i].dirty);assert!(app.tabs[i].history.pending.is_none());
    for h in &handles {assert!(fixture_background_members(&app.tabs[i].scene.session.document,*h)>0);}
    let after=app.tabs[i].scene.session.document.clone();
    let bytes=serde_json::to_vec(&after).unwrap();let next=after.next_handle();let depth=app.tabs[i].history.undo_stack.len();
    public_update(&mut app);assert_eq!(app.tabs[i].history.undo_stack.len(),depth);
    assert_eq!(app.tabs[i].scene.session.document,after);assert_eq!(serde_json::to_vec(&app.tabs[i].scene.session.document).unwrap(),bytes);assert_eq!(app.tabs[i].scene.session.document.next_handle(),next);
    app.undo_active_tab();assert!(!app.tabs[i].dirty);
    // O histórico existente mantém de propósito a marca máxima de alocação para
    // adições. Compara o estado anterior exato documentado, não uma semente reiniciada.
    let mut expected_before=before.clone();
    let added:Vec<_>=after.entities().map(|e|e.common().handle).filter(|h|before.get_entity(*h).is_none()).collect();
    document::Document::align_added_entity_structure(&mut expected_before,&after,&added);
    assert_replayed_document_values(&app.tabs[i].scene.session.document,&expected_before);
    for h in &handles {assert_eq!(fixture_background_members(&app.tabs[i].scene.session.document,*h),0);}
    app.redo_active_tab();assert!(app.tabs[i].dirty);assert_replayed_document_values(&app.tabs[i].scene.session.document,&after);
}

#[test]
fn mechanical_genuine_and_resource_stale_move_never_write_representation() {
    for repaired in [false,true] {for active in [false,true] {
        let mut app=genuine_7766_app();let i=app.active_tab;
        if repaired {
            public_update(&mut app);
            let style="OCM_METRIC_1";
            let width=app.tabs[i].scene.session.document.text_styles.get(style).unwrap().width_factor;
            // A alteração legítima de recurso é o estado obsoleto preparado; o MOVE
            // abaixo é o comando público em teste, nos dois modos reais.
            app.tabs[i].scene.session.document.text_styles.get_mut(style).unwrap().width_factor=width*0.7;
        }
        let h=genuine_table_handles(&app).into_iter().find(|h|matches!(app.tabs[i].scene.session.document.get_entity(*h),Some(EntityType::Table(t)) if t.block_record_handle.is_some()==active)).unwrap();
        let _baseline_guard = saved_mechanical_test_baseline(&mut app);let before=app.tabs[i].scene.session.document.clone();let structure=app.tabs[i].scene.session.document.snapshot_structure();let next=before.next_handle();
        let table_before=before.get_entity(h).unwrap().clone();let delta=Vector3::new(100.,200.,30.);
        public_move_table(&mut app,h,delta);
        let mut expected=before.clone();let Some(EntityType::Table(t))=expected.get_entity_mut(h) else {panic!()};t.insertion_point=t.insertion_point+delta;t.common.raw_record=None;
        assert_eq!(app.tabs[i].scene.session.document,expected,"only TABLE translation may persist: repaired={repaired} active={active}");
        assert_eq!(app.tabs[i].scene.session.document.snapshot_structure(),structure);assert_eq!(app.tabs[i].scene.session.document.next_handle(),next);assert!(app.tabs[i].dirty);
        app.undo_active_tab();assert_eq!(app.tabs[i].scene.session.document,before);assert!(!app.tabs[i].dirty);
        assert_eq!(app.tabs[i].scene.session.document.get_entity(h),Some(&table_before));
        app.redo_active_tab();assert_eq!(app.tabs[i].scene.session.document,expected);assert!(app.tabs[i].dirty);
    }}
}

#[test]
fn mechanical_captured_update_absent_and_late_failure_preserve_redo_and_dirty() {
    let mut empty=app();let i=empty.active_tab;empty.tabs[i].dirty=false;empty.tabs[i].scene.session.layer_table_dirty=false;
    let doc=empty.tabs[i].scene.session.document.clone();let depth=empty.tabs[i].history.undo_stack.len();
    public_update(&mut empty);assert_eq!(empty.tabs[i].scene.session.document,doc);assert!(!empty.tabs[i].dirty);assert!(!empty.tabs[i].scene.session.layer_table_dirty);assert_eq!(empty.tabs[i].history.undo_stack.len(),depth);
    assert!(matches!(mechanical::load_document(&empty.tabs[i].scene.session.document).unwrap(),mechanical::LoadedDocument::Absent));
    let mut app=genuine_7766_app();let i=app.active_tab;let handles=genuine_table_handles(&app);
    let Some(EntityType::Table(t))=app.tabs[i].scene.session.document.get_entity(handles[1]) else {panic!()};
    let b=app.tabs[i].scene.session.document.block_records.get(&t.block_name).unwrap();
    let member=*b.entity_handles.iter().find(|h|matches!(app.tabs[i].scene.session.document.get_entity(**h),Some(EntityType::Line(_)))).unwrap();
    let Some(EntityType::Line(l))=app.tabs[i].scene.session.document.get_entity_mut(member) else {panic!()};l.thickness=1.;
    let mechanical::LoadedDocument::Known(m)=mechanical::load_document(&app.tabs[i].scene.session.document).unwrap() else {panic!()};
    let part=Handle::new(m.occurrences[0].entity_ids[0]);assert!(app.tabs[i].scene.session.document.get_entity(part).is_some());
    app.push_undo_snapshot(i,"Existing redo before failed captured update");
    let Some(EntityType::Line(l))=app.tabs[i].scene.session.document.get_entity_mut(part) else {panic!()};l.end.x=42.;app.tabs[i].dirty=true;app.finish_pending_history(i);app.undo_active_tab();
    let doc=app.tabs[i].scene.session.document.clone();let undo=app.tabs[i].history.undo_stack.len();let redo=app.tabs[i].history.redo_stack.len();let dirty=app.tabs[i].dirty;assert!(redo>0);
    public_update(&mut app);assert_eq!(app.tabs[i].scene.session.document,doc);assert_eq!(app.tabs[i].history.undo_stack.len(),undo);assert_eq!(app.tabs[i].history.redo_stack.len(),redo);assert_eq!(app.tabs[i].dirty,dirty);assert!(app.tabs[i].history.pending.is_none());
    app.redo_active_tab();let Some(EntityType::Line(l))=app.tabs[i].scene.session.document.get_entity(part) else {panic!()};assert_eq!(l.end.x,42.);
}

fn rendered_table_fills(doc:&document::Document,h:Handle)->Vec<([u32;4],[f64;6])> {
    let wires=crate::scene::convert::tess::tessellate_entity(doc,&Default::default(),None,[0.08,0.08,0.08,1.],1.,None,doc.get_entity(h).unwrap(),None,None,None,None,&Default::default(),Default::default());
    let mut groups=std::collections::BTreeMap::<[u32;4],[f64;6]>::new();
    for wire in wires {if wire.fill_tris.is_empty(){continue;}
        let bounds=groups.entry(wire.color.map(f32::to_bits)).or_insert([f64::INFINITY,f64::INFINITY,f64::INFINITY,f64::NEG_INFINITY,f64::NEG_INFINITY,f64::NEG_INFINITY]);
        for (index,p) in wire.fill_tris.iter().enumerate() {let low=wire.fill_tris_low.get(index).copied().unwrap_or([0.;3]);for axis in 0..3 {let v=f64::from(p[axis])+f64::from(low[axis]);bounds[axis]=bounds[axis].min(v);bounds[axis+3]=bounds[axis+3].max(v);}}
    }groups.into_iter().collect()
}

#[test]
fn mechanical_repaired_fill_uses_real_cells_and_baked_renderer_with_table_color_context() {
    let mut app=genuine_7766_app();public_update(&mut app);let i=app.active_tab;
    for h in genuine_table_handles(&app) {
        let mut cells=app.tabs[i].scene.session.document.clone();
        let Some(EntityType::Table(t))=cells.get_entity_mut(h) else {panic!()};t.block_record_handle=None;
        let direct=rendered_table_fills(&cells,h);assert!(!direct.is_empty());
        let mut baked=cells.clone();let Some(EntityType::Table(t))=baked.get_entity(h) else {panic!()};let owner=baked.block_records.get(&t.block_name).unwrap().handle;
        let Some(EntityType::Table(t))=baked.get_entity_mut(h) else {panic!()};t.block_record_handle=Some(owner);
        let actual=rendered_table_fills(&baked,h);assert_eq!(actual.len(),direct.len());
        for (a,b) in actual.iter().zip(&direct) {assert_eq!(a.0,b.0,"real INSERT colour must equal TABLE fill context");for axis in 0..6 {assert!((a.1[axis]-b.1[axis]).abs()<1e-5,"real fill bounds {a:?} != {b:?}");}}
    }
}

#[test]
fn mechanical_capture_wrong_drawing_and_graph_scope_do_not_enable_extra_repair() {
    let mut app=genuine_7766_app();let i=app.active_tab;let before=app.tabs[i].scene.session.document.clone();let depth=app.tabs[i].history.undo_stack.len();
    let request=Apply{document:app.tabs[i].id+1,command:"OCMUPDATE".into(),handles:vec![],target:None,fields:PartFields::default(),anchor:None,position:None,item_number:None};
    let _=app.run_command_line(&format!("_OCMAPPLY {}",serde_json::to_string(&request).unwrap()));
    assert_eq!(app.tabs[i].scene.session.document,before);assert_eq!(app.tabs[i].history.undo_stack.len(),depth);assert!(app.tabs[i].history.pending.is_none());
    let payloads:Vec<_>=genuine_table_handles(&app).into_iter().map(|h|{
        let rec=placement_record_handle(&app.tabs[i].scene.session.document,h);let Some(document::objects::ObjectType::XRecord(r))=app.tabs[i].scene.session.document.objects.get(&rec) else {panic!()};(h,placement_payload_bytes(r))
    }).collect();let allocator=app.tabs[i].scene.session.document.next_handle();
    app.graph_undo_open=true;public_update(&mut app);
    assert!(app.tabs[i].history.pending.is_none());assert_eq!(app.tabs[i].history.undo_stack.len(),depth);assert_eq!(app.tabs[i].scene.session.document.next_handle(),allocator);
    for (h,bytes) in payloads {assert_eq!(fixture_background_members(&app.tabs[i].scene.session.document,h),0);let rec=placement_record_handle(&app.tabs[i].scene.session.document,h);let Some(document::objects::ObjectType::XRecord(r))=app.tabs[i].scene.session.document.objects.get(&rec) else {panic!()};assert_eq!(placement_payload_bytes(r),bytes);}
    app.graph_undo_open=false;
}

#[test]
fn mechanical_genuine_background_save_is_explicit_and_repaired_dwg_dxf_reopens() {
    for format in ["dwg","dxf"] {
        let mut app=genuine_7766_app();let i=app.active_tab;let handles=genuine_table_handles(&app);let dir=tempfile::tempdir().unwrap();let path=dir.path().join(format!("known-background.{format}"));
        let payloads:Vec<_>=handles.iter().map(|h|{let rec=placement_record_handle(&app.tabs[i].scene.session.document,*h);let Some(document::objects::ObjectType::XRecord(r))=app.tabs[i].scene.session.document.objects.get(&rec) else {panic!()};(*h,placement_payload_bytes(r))}).collect();
        eprintln!("genuine-background phase=save-legacy format={format}");
        assert_eq!(app.automation_op(&serde_json::json!({"op":"save","path":path}).to_string())["ok"],true);
        eprintln!("genuine-background phase=live-after-legacy-save format={format}");
        for (h,bytes) in &payloads {assert_eq!(fixture_background_members(&app.tabs[i].scene.session.document,*h),0);let rec=placement_record_handle(&app.tabs[i].scene.session.document,*h);let Some(document::objects::ObjectType::XRecord(r))=app.tabs[i].scene.session.document.objects.get(&rec) else {panic!()};assert_eq!(placement_payload_bytes(r),*bytes);}
        public_update(&mut app);eprintln!("genuine-background phase=live-after-repair format={format}");
        for h in &handles {assert!(fixture_background_members(&app.tabs[i].scene.session.document,*h)>0);}
        capture_mechanical_transport_diagnostic(&app,"genuine-bg",format,"pre-save",&path);
        assert_eq!(app.automation_op(&serde_json::json!({"op":"save","path":path}).to_string())["ok"],true);
        capture_mechanical_transport_diagnostic(&app,"genuine-bg",format,"post-save",&path);
        close_saved_mechanical_editor(&mut app,&path);
        let mut reopened=OpenCADStudio::new_for_test();
        let opened=reopened.automation_op(&serde_json::json!({"op":"open","path":path}).to_string());
        assert_eq!(opened["ok"],true,"{opened}");
        assert_reopened_mechanical_editor(&reopened,&path,&opened);
        capture_mechanical_transport_diagnostic(&reopened,"genuine-bg",format,"reopened",&path);
        eprintln!("genuine-background phase=reopened format={format}");
        let j=reopened.active_tab;for h in genuine_table_handles(&reopened){assert!(fixture_background_members(&reopened.tabs[j].scene.session.document,h)>0);}
        let mechanical::LoadedDocument::Known(m)=mechanical::load_document(&reopened.tabs[j].scene.session.document).unwrap() else {panic!()};let part=Handle::new(m.occurrences[0].entity_ids[0]);
        for number in [12345,31] {select(&mut reopened,part);let _=reopened.dispatch_command("OCMITEMNUMBER");text(&mut reopened,&number.to_string());report_reopened_mechanical_pin(&reopened,format,number);capture_mechanical_transport_diagnostic(&reopened,"genuine-bg",format,&format!("after-pin-{number}"),&path);assert!(rows(&reopened).iter().any(|r|r.item_number==number));reopened.undo_active_tab();reopened.redo_active_tab();assert!(rows(&reopened).iter().any(|r|r.item_number==number));}
    }
}
