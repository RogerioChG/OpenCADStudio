//! Um estado salvo pertence à versão gravada, não ao bit de estado modificado (dirty) de um instantâneo antigo.
use super::*;
use crate::ui::messages::{SaveMsg, TabMsg};
use iced::futures::StreamExt;

struct Fixture {
    app: OpenCADStudio,
    path: std::path::PathBuf,
    _scratch: tempfile::TempDir,
    a: Vec<(f64, f64, f64, f64)>,
    b: Vec<(f64, f64, f64, f64)>,
}

impl Drop for Fixture {
    fn drop(&mut self) { LISTENING.with(|value| value.set(false)); }
}

fn lines(document: &document::Document) -> Vec<(f64, f64, f64, f64)> {
    let mut values: Vec<_> = document.entities().filter_map(|entity| match entity {
        EntityType::Line(line) => Some((line.start.x, line.start.y, line.end.x, line.end.y)),
        _ => None,
    }).collect();
    values.sort_by(|a, b| a.1.total_cmp(&b.1));
    values
}

fn draw(app: &mut OpenCADStudio, y: i32) {
    for text in ["LINE".into(), format!("0,{y}"), format!("10,{y}"), String::new()] {
        type_line(app, &text);
    }
}

fn save_file(app: &mut OpenCADStudio) {
    let task = app.update(Message::Save(SaveMsg::File));
    app.drive_headless_task(task).expect("drive the real native save completion");
    assert!(!app.tabs[app.active_tab].dirty, "confirmed current save is clean");
}

fn with_fixture(save_b: bool, probe: impl FnOnce(&mut Fixture)) {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("dirty-after-save.dxf");
    let mut app = listen(false);
    app.prefs.backup_on_save = false;
    draw(&mut app, 0);
    let a = lines(&app.tabs[app.active_tab].scene.session.document);
    let saved = app.automation_op(&serde_json::json!({"op":"save", "path":path}).to_string());
    assert_eq!(saved["ok"], true, "{saved}");
    assert!(!app.tabs[app.active_tab].dirty);
    assert_eq!(lines(&crate::io::load_file(&path).unwrap()), a);
    draw(&mut app, 5);
    let b = lines(&app.tabs[app.active_tab].scene.session.document);
    assert_ne!(a, b);
    assert!(app.tabs[app.active_tab].dirty);
    if save_b { save_file(&mut app); }
    probe(&mut Fixture { app, path, _scratch:scratch, a, b });
}

#[test]
fn undo_without_an_intervening_save_returns_to_the_clean_saved_a() {
    with_fixture(false, |f| {
        let i = f.app.active_tab;
        let bytes_a = std::fs::read(&f.path).unwrap();
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.a);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_a);
        assert!(!f.app.tabs[i].dirty, "control: Undo reached the version actually saved as A");
    });
}

#[test]
fn undo_after_saving_b_marks_restored_a_dirty_without_changing_file_b() {
    with_fixture(true, |f| {
        let i = f.app.active_tab;
        let bytes_b = std::fs::read(&f.path).unwrap();
        assert_eq!(lines(&crate::io::load_file(&f.path).unwrap()), f.b);
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.a);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        eprintln!("saved B / Undo A: dirty={}, revision={}", f.app.tabs[i].dirty, f.app.tabs[i].edit_revision);
        assert!(f.app.tabs[i].dirty, "restored A diverges from the confirmed file B");
    });
}

#[test]
fn close_after_save_b_then_undo_a_requires_the_unsaved_prompt() {
    with_fixture(true, |f| {
        let i = f.app.active_tab;
        let id = f.app.tabs[i].id;
        let bytes_b = std::fs::read(&f.path).unwrap();
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.a);
        // Chega ao Close mesmo quando o oráculo separado de estado modificado falharia.
        let _ = f.app.update(Message::Tab(TabMsg::Close(id)));
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(f.app.tabs.iter().any(|tab| tab.id == id), "A must remain available for the close decision");
        assert!(matches!(f.app.pending.pending_close, Some(crate::app::PendingClose::Tab(owner, _)) if owner == id));
    });
}

#[test]
fn redo_to_the_confirmed_saved_b_is_clean() {
    with_fixture(true, |f| {
        let i = f.app.active_tab;
        let bytes_b = std::fs::read(&f.path).unwrap();
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.a);
        // Caracteriza o Redo independentemente da asserção de estado modificado do Undo.
        let _ = f.app.update(Message::History(HistoryMsg::RedoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.b);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        eprintln!("saved B / Undo A / Redo B: dirty={}", f.app.tabs[i].dirty);
        assert!(!f.app.tabs[i].dirty, "Redo reached exactly the confirmed saved version B");
    });
}

fn finish_b_after_editing_c(f: &mut Fixture) -> Vec<u8> {
    let i = f.app.active_tab;
    let revision_b = f.app.tabs[i].edit_revision;
    let task = f.app.update(Message::Save(SaveMsg::File));
    let mut stream = iced_runtime::task::into_stream(task).expect("native save task");
    let action = iced::futures::executor::block_on(stream.next()).expect("real save output");
    let iced_runtime::Action::Output(message) = action else { panic!("expected save completion") };
    let Message::Save(SaveMsg::Finished(outcome)) = &message else { panic!("expected Save Finished") };
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    assert_eq!(outcome.revision, revision_b, "the worker wrote the captured B revision");
    let bytes_b = std::fs::read(&f.path).unwrap();
    assert_eq!(lines(&crate::io::load_file(&f.path).unwrap()), f.b);
    draw(&mut f.app, 10);
    let c = lines(&f.app.tabs[i].scene.session.document);
    assert_ne!(c, f.b);
    assert_ne!(f.app.tabs[i].edit_revision, revision_b);
    let task = f.app.update(message);
    f.app.drive_headless_task(task).unwrap();
    assert_eq!(lines(&f.app.tabs[i].scene.session.document), c);
    assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
    assert!(f.app.tabs[i].dirty, "late completion of B cannot mark C clean");
    bytes_b
}

#[test]
fn a_late_save_completion_cannot_mark_a_later_edit_clean() {
    with_fixture(false, |f| { finish_b_after_editing_c(f); });
}

#[test]
fn undo_after_a_late_save_completion_recognizes_the_actual_written_b() {
    with_fixture(false, |f| {
        let bytes_b = finish_b_after_editing_c(f);
        let i = f.app.active_tab;
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.b);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(!f.app.tabs[i].dirty, "Undo reached the B captured by the real worker, although completion was late");
    });
}

fn hold_real_save_before_close(f: &mut Fixture) -> (Message, crate::app::history::checkpoint::ContentVersion, Vec<u8>) {
    let i = f.app.active_tab;
    let id = f.app.tabs[i].id;
    let _ = f.app.update(Message::Tab(TabMsg::Close(id)));
    assert!(matches!(f.app.pending.pending_close, Some(crate::app::PendingClose::Tab(owner, _)) if owner == id));
    let task = f.app.update(Message::UnsavedDialog(crate::ui::messages::UnsavedDialogMsg::Save));
    let mut stream = iced_runtime::task::into_stream(task).expect("Save-before-close task");
    let message = loop {
        match iced::futures::executor::block_on(stream.next()).expect("real save output") {
            iced_runtime::Action::Output(message) => break message,
            iced_runtime::Action::Window(_) => {}, // desmontagem de diálogo sem interface
            other => panic!("unexpected Save-before-close action: {other:?}"),
        }
    };
    let Message::Save(SaveMsg::Finished(outcome)) = &message else { panic!("expected real Save Finished") };
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    assert_eq!(outcome.continuation, crate::app::SaveContinuation::CloseTab);
    let capture = f.app.tabs[i].saved_content.native_saves.get(&outcome.job_id)
        .expect("the real writer's captured content version").clone();
    assert_eq!(lines(&crate::io::load_file(&f.path).unwrap()), f.b);
    let bytes = std::fs::read(&f.path).unwrap();
    (message, capture, bytes)
}

#[test]
fn saved_b_roundtrip_is_clean_but_the_old_close_completion_is_not_exact() {
    with_fixture(false, |f| {
        let i = f.app.active_tab;
        let id = f.app.tabs[i].id;
        let (completion, capture, bytes_b) = hold_real_save_before_close(f);
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.a);
        let _ = f.app.update(Message::History(HistoryMsg::RedoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.b);
        assert!(!f.app.content_capture_still_exact(&capture), "roundtrip changed the continuation's monotonic identity");
        let _ = f.app.update(completion);
        assert!(f.app.tabs.iter().any(|tab| tab.id == id), "late close cannot use content equivalence as exact continuation identity");
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(f.app.content_matches_persisted(i));
        assert!(!f.app.tabs[i].dirty, "the writer saved B and history returned to B");
    });
}

#[test]
fn pan_during_save_b_preserves_content_equivalence_but_denies_the_old_close() {
    with_fixture(false, |f| {
        let i = f.app.active_tab;
        let id = f.app.tabs[i].id;
        let (completion, capture, bytes_b) = hold_real_save_before_close(f);
        f.app.tabs[i].scene.selection.borrow_mut().view.vp_size = (800.0, 600.0);
        let target = f.app.tabs[i].scene.view_state.camera.borrow().target;
        // O corpo real compartilhado pela navegação com o botão do meio e com dois dedos.
        f.app.pan_active_view(i, 20.0, 10.0, iced::time::Instant::now());
        assert_ne!(f.app.tabs[i].scene.view_state.camera.borrow().target, target);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.b);
        assert!(!f.app.content_capture_still_exact(&capture));
        let _ = f.app.update(completion);
        assert!(f.app.tabs.iter().any(|tab| tab.id == id));
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(f.app.content_matches_persisted(i));
        assert!(!f.app.tabs[i].dirty, "pan changed navigation guards, not the persisted content identity");
    });
}

fn hold_plain_real_save_b(f: &mut Fixture) -> (Message, Vec<u8>) {
    let task = f.app.update(Message::Save(SaveMsg::File));
    let mut stream = iced_runtime::task::into_stream(task).expect("native save task");
    let action = iced::futures::executor::block_on(stream.next()).expect("real save output");
    let iced_runtime::Action::Output(message) = action else { panic!("expected save output") };
    let Message::Save(SaveMsg::Finished(outcome)) = &message else { panic!("expected native completion") };
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    assert_eq!(lines(&crate::io::load_file(&f.path).unwrap()), f.b);
    let bytes = std::fs::read(&f.path).unwrap();
    (message, bytes)
}

fn prepare_block_edit_save_probe(f: &mut Fixture) -> Handle {
    let i = f.app.active_tab;
    f.app.push_undo_snapshot(i, "BLOCK SAVE FIXTURE");
    f.app.tabs[i].scene.define_block_raw("SAVE_TOKEN_PROBE", Vector3::ZERO,
        vec![EntityType::Line(Line::from_points(Vector3::new(0.0,40.0,0.0),Vector3::new(10.0,40.0,0.0)))]);
    let handle = f.app.tabs[i].scene.session.document.add_entity(EntityType::Insert(
        document::entities::Insert::new("SAVE_TOKEN_PROBE", Vector3::ZERO))).unwrap();
    f.app.tabs[i].dirty = true;
    f.app.finish_all_pending_history();
    save_file(&mut f.app);
    draw(&mut f.app, 10);
    f.b = lines(&f.app.tabs[i].scene.session.document);
    handle
}

#[test]
fn writer_started_before_bedit_keeps_its_capture_and_saved_baseline() {
    with_fixture(false, |f| {
        let reference = prepare_block_edit_save_probe(f);
        let i = f.app.active_tab;
        let generation = f.app.tabs[i].document_generation;
        let (completion, bytes_b) = hold_plain_real_save_b(f);
        let _ = f.app.dispatch_command(&format!("BEDIT_BEGIN:{}",reference.value()));
        assert!(f.app.tabs[i].active_block_edit.is_some());
        assert_eq!(f.app.tabs[i].document_generation, generation);
        let _ = f.app.update(completion);
        let _ = f.app.dispatch_command("BCLOSE");
        assert!(f.app.tabs[i].active_block_edit.is_none(), "no block change required a decision");
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.b);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(!f.app.tabs[i].dirty, "the real B writer must remain the saved baseline across history swaps");
        assert!(f.app.content_matches_persisted(i));
    });
}

#[test]
fn writer_started_inside_bedit_keeps_its_capture_after_bclose() {
    with_fixture(false, |f| {
        let reference = prepare_block_edit_save_probe(f);
        let i = f.app.active_tab;
        let generation = f.app.tabs[i].document_generation;
        let _ = f.app.dispatch_command(&format!("BEDIT_BEGIN:{}",reference.value()));
        assert!(f.app.tabs[i].active_block_edit.is_some());
        let (completion, bytes_b) = hold_plain_real_save_b(f);
        let _ = f.app.dispatch_command("BCLOSE");
        assert!(f.app.tabs[i].active_block_edit.is_none());
        assert_eq!(f.app.tabs[i].document_generation, generation);
        let _ = f.app.update(completion);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.b);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(!f.app.tabs[i].dirty, "BCLOSE cannot discard a writer capture belonging to this document");
        assert!(f.app.content_matches_persisted(i));
    });
}

fn change_isolines_after_capture(f: &mut Fixture) -> (i16,i16) {
    let i = f.app.active_tab;
    let old = f.app.tabs[i].scene.session.document.header.isolines;
    let new = if old < i16::MAX { old+1 } else { old-1 };
    let _ = f.app.update(Message::Options(crate::ui::window::options::OptionsMsg::IsolinesChanged(new)));
    assert_eq!(f.app.tabs[i].scene.session.document.header.isolines, new);
    assert_eq!(crate::io::load_file(&f.path).unwrap().header.isolines, old);
    assert!(f.app.tabs[i].dirty);
    (old,new)
}

fn with_header_fixture(probe: impl FnOnce(&mut Fixture)) {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("header-dirty-after-save.dwg");
    let mut app = listen(false);
    app.prefs.backup_on_save = false;
    draw(&mut app, 0);
    let a = lines(&app.tabs[app.active_tab].scene.session.document);
    let saved = app.automation_op(&serde_json::json!({"op":"save", "path":path}).to_string());
    assert_eq!(saved["ok"], true, "{saved}");
    assert!(!app.tabs[app.active_tab].dirty);
    assert_eq!(crate::io::load_file(&path).unwrap().header.isolines,
        app.tabs[app.active_tab].scene.session.document.header.isolines,
        "DWG precondition: the chosen header property really round-trips");
    draw(&mut app, 5);
    let b = lines(&app.tabs[app.active_tab].scene.session.document);
    probe(&mut Fixture {app,path,_scratch:scratch,a,b});
}

#[test]
fn header_changed_after_capture_is_not_certified_clean_by_the_older_writer() {
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        let (completion, bytes_b) = hold_plain_real_save_b(f);
        let (_,new) = change_isolines_after_capture(f);
        let _ = f.app.update(completion);
        assert_eq!(f.app.tabs[i].scene.session.document.header.isolines, new);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(f.app.tabs[i].dirty, "persistent header C was never written by captured B");
        assert!(!f.app.content_matches_persisted(i));
    });
}

#[test]
fn older_save_completion_cannot_close_over_a_later_header_edit() {
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        let id = f.app.tabs[i].id;
        let (completion,_,bytes_b) = hold_real_save_before_close(f);
        let (_,new) = change_isolines_after_capture(f);
        let _ = f.app.update(completion);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        assert!(f.app.tabs.iter().any(|tab| tab.id == id), "late completion must preserve header C for the close decision");
        assert_eq!(f.app.tabs[i].scene.session.document.header.isolines, new);
        assert!(f.app.tabs[i].dirty);
    });
}

#[test]
fn reloading_external_c_cannot_certify_an_old_history_b_as_the_saved_file() {
    with_fixture(true, |f| {
        let i = f.app.active_tab;
        let generation = f.app.tabs[i].document_generation;
        let mut external = crate::io::load_file(&f.path).unwrap();
        let target = external.entities().find_map(|entity| match entity {
            EntityType::Line(line) if line.start.y == 5.0 => Some(line.common.handle),
            _ => None,
        }).expect("B's second line");
        let Some(EntityType::Line(line)) = external.get_entity_mut(target) else { unreachable!() };
        line.start.y = 25.0;
        line.end.y = 25.0;
        // Um gravador separado muda o mesmo arquivo físico, fora do caminho
        // protegido de Salvar do app. Este é o C persistido externo, não um rascunho.
        let staged = f._scratch.path().join("external-c.dxf");
        crate::io::save(&external, &staged).unwrap();
        let external_bytes = std::fs::read(&staged).unwrap();
        // Preserva o inode aberto para que esta sonda chegue ao oráculo
        // independente de token/geração, e não à lacuna do leitor de substituição atômica.
        std::fs::write(&f.path, &external_bytes).unwrap();
        let bytes_c = std::fs::read(&f.path).unwrap();
        let c = lines(&crate::io::load_file(&f.path).unwrap());
        assert_ne!(c, f.b);
        let opened = f.app.automation_op(&serde_json::json!({"op":"open", "path":f.path}).to_string());
        assert_eq!(opened["ok"], true, "{opened}");
        assert_ne!(f.app.tabs[i].document_generation, generation);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), c);
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        let _ = f.app.update(Message::History(HistoryMsg::RedoMany(1)));
        let current = lines(&f.app.tabs[i].scene.session.document);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_c);
        // Limpar o histórico antigo ao carregar também é válido: deixa C residente.
        // Se o histórico antigo continuar utilizável, restaurar B precisa continuar não salvo.
        assert!(current == c || current == f.b, "complete geometry must be C or the replayed B");
        let actually_saved = current == c;
        eprintln!("reload C / replay old B: actual_saved={actually_saved}, dirty={}", f.app.tabs[i].dirty);
        assert_eq!(f.app.tabs[i].dirty, !actually_saved, "baseline belongs to the loaded generation's actual C");
        assert_eq!(f.app.content_matches_persisted(i), actually_saved);
    });
}

#[test]
fn dxf_isolines_roundtrip_is_a_separate_format_observation() {
    with_fixture(true, |f| {
        let i = f.app.active_tab;
        let source = f.app.tabs[i].scene.session.document.header.isolines;
        let loaded = crate::io::load_file(&f.path).unwrap().header.isolines;
        eprintln!("DXF ISOLINES roundtrip: source={source}, loaded={loaded}");
        assert_eq!(loaded,source,"format observation, independent of SavedToken");
    });
}

#[test]
fn atomic_replace_reload_must_read_the_current_path_not_the_old_leased_inode() {
    with_fixture(true, |f| {
        let i = f.app.active_tab;
        let mut external = crate::io::load_file(&f.path).unwrap();
        let target = external.entities().find_map(|entity| match entity {
            EntityType::Line(line) if line.start.y == 5.0 => Some(line.common.handle),
            _ => None,
        }).unwrap();
        let Some(EntityType::Line(line)) = external.get_entity_mut(target) else { unreachable!() };
        line.start.y = 25.0;
        line.end.y = 25.0;
        crate::io::save(&external, &f.path).unwrap();
        let bytes_c = std::fs::read(&f.path).unwrap();
        let c = lines(&crate::io::load_file(&f.path).unwrap());
        assert_ne!(c,f.b);
        let opened = f.app.automation_op(&serde_json::json!({"op":"open", "path":f.path}).to_string());
        assert_eq!(opened["ok"],true,"{opened}");
        assert_eq!(std::fs::read(&f.path).unwrap(),bytes_c);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document),c,
            "reader identity oracle, before any history replay");
    });
}

#[test]
fn session_visibility_after_a_live_source_remains_transparent_to_saved_content() {
    with_fixture(true, |f| {
        let i = f.app.active_tab;
        f.app.push_undo_snapshot(i, "LIVE SOURCE");
        let live = f.app.tabs[i].scene.add_entity(EntityType::Line(Line::from_points(
            Vector3::new(0.0,50.0,0.0),Vector3::new(10.0,50.0,0.0))));
        f.app.tabs[i].dirty = true;
        f.app.finish_pending_history(i);
        f.app.defer_live_entity_history_after(i, live);
        let before = f.app.tabs[i].scene.session.visibility.object_isolation.clone();
        let hidden = line_handles(&f.app)[0];
        f.app.tabs[i].scene.session.visibility.object_isolation.hidden.insert(hidden);
        f.app.push_object_visibility_history(i,"SESSION VISIBILITY",before,Vec::new());
        let mut changed = f.app.tabs[i].scene.session.document.get_entity(live).unwrap().clone();
        let EntityType::Line(line) = &mut changed else { unreachable!() };
        line.end.x = 12.0;
        let _ = f.app.apply_cmd_result(crate::command::CmdResult::Edit(
            crate::command::result::DocumentEdit::UpdateLiveEntity {handle:live,entity:changed,finish:false}));
        let _ = f.app.apply_cmd_result(crate::command::CmdResult::Edit(
            crate::command::result::DocumentEdit::FinalizeLiveEntity(live)));
        f.app.finish_all_pending_history();
        assert!(matches!(f.app.tabs[i].history.undo_stack.last(),Some(crate::app::tab_document::HistorySnapshot::ObjectVisibility(_))));
        save_file(&mut f.app);
        let geometry = lines(&f.app.tabs[i].scene.session.document);
        assert_eq!(lines(&crate::io::load_file(&f.path).unwrap()),geometry);
        let bytes = std::fs::read(&f.path).unwrap();
        let _ = f.app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document),geometry);
        assert!(!f.app.tabs[i].scene.session.visibility.object_isolation.hidden.contains(&hidden));
        let undo = (f.app.tabs[i].dirty,f.app.content_matches_persisted(i));
        // Chega ao Redo independentemente da asserção de igualdade depois do Undo.
        let _ = f.app.update(Message::History(HistoryMsg::RedoMany(1)));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document),geometry);
        assert!(f.app.tabs[i].scene.session.visibility.object_isolation.hidden.contains(&hidden));
        let redo = (f.app.tabs[i].dirty,f.app.content_matches_persisted(i));
        assert_eq!(std::fs::read(&f.path).unwrap(),bytes);
        eprintln!("session-only replay after live reidentification: Undo={undo:?}, Redo={redo:?}");
        assert_eq!((undo,redo),((false,true),(false,true)),"session-only transitions are transparent to persisted content");
    });
}

#[test]
fn saving_current_block_content_then_bsave_and_bclose_keeps_the_saved_equivalence() {
    with_fixture(false, |f| {
        let reference = prepare_block_edit_save_probe(f);
        let i = f.app.active_tab;
        let observe = |app: &OpenCADStudio, stage: &str| {
            if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
                let root = std::path::PathBuf::from(root);
                std::fs::create_dir_all(&root).unwrap();
                std::fs::write(root.join(format!("simple-bsave-{stage}.debug")),
                    format!("{:#?}", app.tabs[i].scene.session.document)).unwrap();
                std::fs::write(root.join(format!("simple-bsave-{stage}-state.json")),
                    serde_json::to_vec_pretty(&serde_json::json!({
                        "dirty":app.tabs[i].dirty,"matches":app.content_matches_persisted(i),
                        "generation":app.tabs[i].document_generation,
                        "path":app.tabs[i].current_path,
                        "content_token":format!("{:?}",app.tabs[i].history.checkpoint.current_token())
                    })).unwrap()).unwrap();
            }
        };
        let _ = f.app.dispatch_command(&format!("BEDIT_BEGIN:{}",reference.value()));
        assert!(f.app.tabs[i].active_block_edit.is_some());
        draw(&mut f.app,60);
        let geometry = lines(&f.app.tabs[i].scene.session.document);
        observe(&f.app, "before-manual");
        save_file(&mut f.app);
        observe(&f.app, "published-resident-b");
        assert_eq!(lines(&crate::io::load_file(&f.path).unwrap()),geometry,
            "the native writer actually published the current block content");
        let bytes = std::fs::read(&f.path).unwrap();
        if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
            let root = std::path::PathBuf::from(root);
            std::fs::write(root.join("simple-bsave-manual-b.dxf"), &bytes).unwrap();
            std::fs::write(root.join("simple-bsave-published-readback-b.debug"),
                format!("{:#?}", crate::io::load_file(&f.path).unwrap())).unwrap();
        }
        let _ = f.app.dispatch_command("BSAVE");
        observe(&f.app, "after-bsave");
        assert!(f.app.tabs[i].active_block_edit.is_some());
        let _ = f.app.dispatch_command("BCLOSE");
        observe(&f.app, "after-bclose");
        assert!(f.app.tabs[i].active_block_edit.is_none());
        assert_eq!(lines(&f.app.tabs[i].scene.session.document),geometry);
        assert_eq!(std::fs::read(&f.path).unwrap(),bytes);
        assert!(!f.app.tabs[i].dirty,"parent/editor history handoff must retain the confirmed current content");
        assert!(f.app.content_matches_persisted(i));
    });
}

#[path = "saved_material_gate_tests.rs"]
mod material;
