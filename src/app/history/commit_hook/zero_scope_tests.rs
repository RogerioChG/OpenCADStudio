//! Sondagens do tratador de zero passos, independentes do commit automático de uma mensagem normal.
use super::*;

fn pending(held: bool, graph: bool) -> (OpenCADStudio, usize, Handle, u64) {
    let mut app = listen(false);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "ZERO PROBE");
    let handle = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.tabs[i].history.pending.as_mut().unwrap().held = held;
    app.graph_undo_open = graph;
    let revision = app.tabs[i].edit_revision;
    (app, i, handle, revision)
}

fn unchanged(app: &OpenCADStudio, i: usize, handle: Handle, revision: u64, held: bool, plugin: bool) {
    let scope = app.tabs[i].history.pending.as_ref()
        .map(|pending| (pending.label.as_str().to_owned(), pending.held, pending.plugin_owned));
    LISTENING.with(|value| value.set(false));
    eprintln!("zero scope: pending={scope:?}, undo={}, redo={}, revision={}",
        app.tabs[i].history.undo_stack.len(), app.tabs[i].history.redo_stack.len(), app.tabs[i].edit_revision);
    assert_eq!(scope, Some(("ZERO PROBE".into(), held, plugin)), "the zero operation preserves the enclosing record");
    assert!(app.tabs[i].history.undo_stack.is_empty());
    assert!(app.tabs[i].history.redo_stack.is_empty());
    assert_eq!(app.tabs[i].edit_revision, revision);
    assert!(app.tabs[i].scene.session.document.get_entity(handle).is_some());
    assert!(app.tabs[i].history.commit_hook.notices.is_empty());
    assert!(seen().is_empty());
}

#[test]
fn zero_steps_preserve_normal_pending_before_the_message_boundary() {
    let (mut app, i, handle, revision) = pending(false, false);
    // O UndoMany usa esta primitiva. Uma fronteira normal de mensagem pode depois
    // fazer commit automático de um registro não retido; esta asserção isola o pedido de zero.
    app.undo_steps_reported(0, false);
    unchanged(&app, i, handle, revision, false, false);
}

#[test]
fn zero_entries_preserve_normal_pending_before_the_message_boundary() {
    let (mut app, i, handle, revision) = pending(false, false);
    app.undo_entries_reported(0, false);
    unchanged(&app, i, handle, revision, false, false);
}

#[test]
fn zero_undo_many_preserves_held_through_the_message_boundary() {
    let (mut app, i, handle, revision) = pending(true, false);
    let _ = app.update(Message::History(HistoryMsg::UndoMany(0)));
    unchanged(&app, i, handle, revision, true, false);
}

#[test]
fn zero_undo_many_preserves_graph_through_the_message_boundary() {
    let (mut app, i, handle, revision) = pending(false, true);
    let _ = app.update(Message::History(HistoryMsg::UndoMany(0)));
    let graph_still_open = app.graph_undo_open;
    app.graph_undo_open = false;
    unchanged(&app, i, handle, revision, false, false);
    assert!(graph_still_open);
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn zero_undo_many_preserves_a_real_plugin_undo_group() {
    let mut app = listen(false);
    let i = app.active_tab;
    crate::app::plugin_host::HostSession::new(&mut app, i).begin_undo_group("ZERO PROBE");
    let handle = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.plugins.plugin_request_active = true;
    let revision = app.tabs[i].edit_revision;
    let _ = app.update(Message::History(HistoryMsg::UndoMany(0)));
    let request_still_active = app.plugins.plugin_request_active;
    app.plugins.plugin_request_active = false;
    unchanged(&app, i, handle, revision, true, true);
    assert!(request_still_active);
}
