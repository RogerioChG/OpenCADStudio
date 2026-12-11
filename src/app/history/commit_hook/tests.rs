//! The post-commit hook: what observers receive, when, and how their own
//! edits join the step that triggered them.

#[path = "live_gate_tests.rs"]
mod live_gate_tests;

#[path = "history_gate_tests.rs"]
mod history_gate_tests;

#[path = "zero_scope_tests.rs"]
mod zero_scope_tests;

#[path = "saved_dirty_gate_tests.rs"]
mod saved_dirty_gate_tests;

#[path = "native_io_exclusion_lifetime_tests.rs"]
mod native_io_exclusion_lifetime_tests;

use std::cell::{Cell, RefCell};

use document::entities::Line;
use document::types::Vector3;
use document::{EntityType, Handle};

use super::{CommitDelta, CommitObserver, CommitOrigin};
use crate::app::{Message, OpenCADStudio};
use crate::ui::command_line::CommandLineMsg;
use crate::ui::messages::HistoryMsg;

thread_local! {
    /// Only the tests of this file listen; every other test runs with the
    /// observer silent.
    static LISTENING: Cell<bool> = const { Cell::new(false) };
    /// Derive one line on layer `DERIVED` from each edit.
    static DERIVE: Cell<bool> = const { Cell::new(false) };
    static MULTIPLE_WRITES: Cell<bool> = const { Cell::new(false) };
    static SEEN: RefCell<Vec<CommitDelta>> = const { RefCell::new(Vec::new()) };
    static REENTER_BOUNDARY: Cell<bool> = const { Cell::new(false) };
    static CALLBACK_DEPTH: Cell<usize> = const { Cell::new(0) };
    static MAX_CALLBACK_DEPTH: Cell<usize> = const { Cell::new(0) };
    static CROSS_DOCUMENT: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

const DERIVED: &str = "DERIVED";

fn observe(app: &mut OpenCADStudio, delta: &CommitDelta) {
    if !LISTENING.with(Cell::get) {
        return;
    }
    SEEN.with(|seen| seen.borrow_mut().push(delta.clone()));
    if delta.origin != CommitOrigin::Edit || !DERIVE.with(Cell::get) {
        return;
    }
    derive_line(app, delta.tab);
    if MULTIPLE_WRITES.with(Cell::get) {
        derive_line(app, delta.tab);
    }
}

fn derive_line(app: &mut OpenCADStudio, i: usize) {
    app.push_undo_snapshot(i, "DERIVED");
    let mut line = Line::from_points(Vector3::new(0.0, -5.0, 0.0), Vector3::new(1.0, -5.0, 0.0));
    line.common.layer = DERIVED.into();
    app.tabs[i].scene.add_entity(EntityType::Line(line));
    app.finish_pending_history(i);
}

inventory::submit!(CommitObserver { name: "commit-hook-test", notify: observe });

fn second_observer(app: &mut OpenCADStudio, delta: &CommitDelta) {
    if LISTENING.with(Cell::get)
        && DERIVE.with(Cell::get)
        && MULTIPLE_WRITES.with(Cell::get)
        && delta.origin == CommitOrigin::Edit
    {
        derive_line(app, delta.tab);
    }
}

inventory::submit!(CommitObserver { name: "commit-hook-second-test", notify: second_observer });

fn boundary_observer(app: &mut OpenCADStudio, delta: &CommitDelta) {
    if !REENTER_BOUNDARY.with(Cell::get) || delta.origin != CommitOrigin::Edit {
        return;
    }
    let depth = CALLBACK_DEPTH.with(|value| {
        value.set(value.get() + 1);
        value.get()
    });
    MAX_CALLBACK_DEPTH.with(|value| value.set(value.get().max(depth)));
    derive_line(app, delta.tab);
    // A normal boundary helper called by an observer must not recursively
    // invoke that observer on another drawing with a queued source edit.
    app.finish_all_pending_history();
    CALLBACK_DEPTH.with(|value| value.set(value.get() - 1));
}

inventory::submit!(CommitObserver { name: "commit-hook-boundary-test", notify: boundary_observer });

fn cross_document_observer(app: &mut OpenCADStudio, delta: &CommitDelta) {
    let Some((source, target)) = CROSS_DOCUMENT.with(Cell::get) else { return; };
    if delta.origin != CommitOrigin::Edit || ![source, target].contains(&delta.tab_id) {
        return;
    }
    let i = app.tabs.iter().position(|tab| tab.id == target).expect("target is open");
    derive_line(app, i);
}

inventory::submit!(CommitObserver { name: "commit-hook-cross-document-test", notify: cross_document_observer });

#[test]
fn cross_document_derivation_does_not_displace_the_targets_pending_source() {
    let mut app = listen(false);
    let a = app.active_tab;
    app.push_test_document();
    let b = app.tabs.len() - 1;
    let mut sources = Vec::new();
    for i in [a, b] {
        app.push_undo_snapshot(i, "SOURCE");
        sources.push(app.tabs[i].scene.add_entity(EntityType::Line(Line::default())));
        app.finish_pending_history(i);
    }
    CROSS_DOCUMENT.with(|value| value.set(Some((app.tabs[a].id, app.tabs[b].id))));
    app.finish_all_pending_history();
    CROSS_DOCUMENT.with(|value| value.set(None));
    LISTENING.with(|value| value.set(false));
    assert_eq!(seen().len(), 2, "derived changes do not generate recursive notices");
    app.active_tab = b;
    assert_eq!((count(&app, false), count(&app, true)), (1, 2));
    app.undo_steps(1);
    assert!(app.tabs[b].scene.session.document.get_entity(sources[1]).is_none(), "B's source stays in the atom with B's own derivation");
    assert_eq!((count(&app, false), count(&app, true)), (0, 0));
    assert!(app.tabs[a].scene.session.document.get_entity(sources[0]).is_some());
    app.redo_steps(1);
    assert_eq!((count(&app, false), count(&app, true)), (1, 2));
}

#[test]
fn a_boundary_inside_an_observer_does_not_reenter_on_another_document() {
    let mut app = listen(false);
    let a = app.active_tab;
    app.push_test_document();
    let b = app.tabs.len() - 1;
    for i in [a, b] {
        app.push_undo_snapshot(i, "SOURCE");
        app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
        app.finish_pending_history(i);
    }
    CALLBACK_DEPTH.with(|value| value.set(0));
    MAX_CALLBACK_DEPTH.with(|value| value.set(0));
    REENTER_BOUNDARY.with(|value| value.set(true));
    app.finish_all_pending_history();
    REENTER_BOUNDARY.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert_eq!(MAX_CALLBACK_DEPTH.with(Cell::get), 1, "observer delivery is not recursive across drawings");
    let deltas = seen();
    assert_eq!(deltas.len(), 2, "both source deltas delivered exactly once");
    for i in [a, b] {
        assert_eq!(deltas.iter().filter(|delta| delta.tab_id == app.tabs[i].id).count(), 1);
        app.active_tab = i;
        assert_eq!((count(&app, false), count(&app, true)), (1, 1));
        app.undo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (0, 0));
        app.redo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (1, 1));
        assert!(!app.tabs[i].history.commit_hook.dispatching);
    }
}

fn listen(derive: bool) -> OpenCADStudio {
    let mut app = OpenCADStudio::new_for_test();
    let _ = app.automation_op(r#"{"op":"new"}"#);
    app.finish_all_pending_history();
    LISTENING.with(|l| l.set(true));
    DERIVE.with(|d| d.set(derive));
    SEEN.with(|seen| seen.borrow_mut().clear());
    app
}

fn seen() -> Vec<CommitDelta> {
    SEEN.with(|seen| seen.borrow().clone())
}

fn type_line(app: &mut OpenCADStudio, text: &str) {
    let _ = app.update(Message::CommandInput(text.to_string()));
    let _ = app.update(Message::CommandLine(CommandLineMsg::Submit));
}

fn count(app: &OpenCADStudio, derived: bool) -> usize {
    app.tabs[app.active_tab]
        .scene
        .session
        .document
        .entities()
        .filter(|e| matches!(e, EntityType::Line(l) if (l.common.layer == DERIVED) == derived))
        .count()
}

fn line_handles(app: &OpenCADStudio) -> Vec<Handle> {
    app.tabs[app.active_tab]
        .scene
        .session
        .document
        .entities()
        .filter(|e| matches!(e, EntityType::Line(l) if l.common.layer != DERIVED))
        .map(|e| e.common().handle)
        .collect()
}

#[test]
fn a_command_delivers_its_delta_once_after_it_closed() {
    let mut app = listen(false);
    type_line(&mut app, "LINE");
    for point in ["0,0", "10,0", "10,10", ""] {
        type_line(&mut app, point);
    }
    let lines = line_handles(&app);
    assert_eq!(lines.len(), 2);
    let deltas = seen();
    // LINE commits each segment while it runs; each boundary after a commit
    // delivers what closed since the last one.
    let added: Vec<Handle> = deltas.iter().flat_map(|d| d.added.clone()).collect();
    assert_eq!(added.len(), 2, "{deltas:?}");
    assert!(lines.iter().all(|h| added.contains(h)));
    assert!(deltas.iter().all(|d| d.origin == CommitOrigin::Edit));
    assert!(deltas.iter().all(|d| d.tab_id == app.tabs[app.active_tab].id));

    // Undo: the same handles come back as removed, read-only.
    SEEN.with(|seen| seen.borrow_mut().clear());
    let _ = app.update(Message::History(HistoryMsg::Undo));
    let deltas = seen();
    assert_eq!(deltas.len(), 1, "{deltas:?}");
    assert_eq!(deltas[0].origin, CommitOrigin::Undo);
    let mut removed = deltas[0].removed.clone();
    removed.sort_unstable();
    let mut expected = lines.clone();
    expected.sort_unstable();
    assert_eq!(removed, expected);
    assert!(deltas[0].before(lines[0]).is_some(), "the before-image of a removed entity");

    SEEN.with(|seen| seen.borrow_mut().clear());
    let _ = app.update(Message::History(HistoryMsg::Redo));
    let deltas = seen();
    assert_eq!(deltas.len(), 1);
    assert_eq!(deltas[0].origin, CommitOrigin::Redo);
    assert_eq!(deltas[0].added.len(), 2);
    LISTENING.with(|l| l.set(false));
}

#[test]
fn a_move_reports_the_moved_entity_as_modified_with_its_old_state() {
    let mut app = listen(false);
    let i = app.active_tab;
    let _ = app.run_command_line("LINE 0,0 10,0 ");
    app.finish_all_pending_history();
    let line = line_handles(&app)[0];
    SEEN.with(|seen| seen.borrow_mut().clear());
    app.tabs[i].scene.select_entity(line, false);
    type_line(&mut app, "MOVE");
    type_line(&mut app, "0,0");
    type_line(&mut app, "5,5");
    let deltas = seen();
    assert_eq!(deltas.len(), 1, "{deltas:?}");
    assert_eq!(deltas[0].modified, vec![line]);
    let Some(EntityType::Line(old)) = deltas[0].before(line).map(|e| &**e) else {
        panic!("the old line");
    };
    assert_eq!((old.start.x, old.start.y), (0.0, 0.0));
    LISTENING.with(|l| l.set(false));
}

#[test]
fn observer_edits_join_the_step_and_are_not_notified_again() {
    let mut app = listen(true);
    type_line(&mut app, "LINE");
    for point in ["0,0", "10,0", ""] {
        type_line(&mut app, point);
    }
    assert_eq!(count(&app, false), 1);
    assert_eq!(count(&app, true), 1, "the observer derived one line");
    assert_eq!(seen().len(), 1, "the derived edit was not notified again");
    let i = app.active_tab;
    assert_eq!(
        super::super::history_dropdown_labels(&app.tabs[i].history.undo_stack, None).len(),
        1,
        "the command and its derived edit are one step"
    );

    LISTENING.with(|l| l.set(false));
    let _ = app.update(Message::History(HistoryMsg::Undo));
    assert_eq!((count(&app, false), count(&app, true)), (0, 0), "one UNDO takes back both");
    let _ = app.update(Message::History(HistoryMsg::Redo));
    assert_eq!((count(&app, false), count(&app, true)), (1, 1), "one REDO brings back both");
}

#[test]
fn an_edit_made_outside_a_command_also_fuses_with_its_derived_edit() {
    let mut app = listen(true);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "ADD");
    app.tabs[i].scene.add_entity(EntityType::Line(Line::from_points(
        Vector3::new(0.0, 0.0, 0.0),
        Vector3::new(3.0, 0.0, 0.0),
    )));
    app.finish_pending_history(i);
    assert_eq!(app.tabs[i].history.undo_stack.len(), 1, "no observer ran inside the commit");
    app.finish_all_pending_history();
    assert_eq!((count(&app, false), count(&app, true)), (1, 1));
    assert_eq!(app.tabs[i].history.undo_stack.len(), 2, "two entries…");
    LISTENING.with(|l| l.set(false));
    app.undo_steps(1);
    assert_eq!((count(&app, false), count(&app, true)), (0, 0), "…one step");
}

#[test]
fn an_edit_undone_before_the_boundary_is_delivered_read_only() {
    let mut app = listen(true);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "ADD");
    app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_pending_history(i);
    app.undo_steps(1);
    app.finish_all_pending_history();
    let deltas = seen();
    assert_eq!(deltas.len(), 1, "{deltas:?}");
    assert_eq!(deltas[0].origin, CommitOrigin::Undo);
    assert!(deltas[0].touched().next().is_none(), "added then removed nets to nothing");
    assert_eq!(count(&app, true), 0, "nothing was derived from a replay");
    LISTENING.with(|l| l.set(false));
}

fn discarded_provisional(earlier_queued: bool) -> (OpenCADStudio, usize, Handle, Vec<Handle>) {
    let mut app = listen(false);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "OLDER");
    let older = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_all_pending_history();
    SEEN.with(|seen| seen.borrow_mut().clear());
    let mut expected = Vec::new();
    if earlier_queued {
        app.push_undo_snapshot(i, "EARLIER QUEUED");
        expected.push(app.tabs[i].scene.add_entity(EntityType::Line(Line::default())));
        app.finish_pending_history(i);
    }

    // PLINE can erase its provisional live entity and discard the closed
    // entry before the next message boundary (handle_remove_live_entity).
    app.push_undo_snapshot(i, "PROVISIONAL");
    let provisional = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_pending_history(i);
    let _ = app.apply_cmd_result(crate::command::CmdResult::Edit(
        crate::command::result::DocumentEdit::RemoveLiveEntity(provisional),
    ));
    app.push_undo_snapshot(i, "NEXT");
    let next = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    expected.push(next);
    app.finish_pending_history(i);
    DERIVE.with(|value| value.set(true));
    app.finish_all_pending_history();
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    (app, i, older, expected)
}

#[test]
fn discarding_a_provisional_entry_removes_only_its_queued_delta() {
    for earlier_queued in [false, true] {
        let (_app, _i, _older, expected) = discarded_provisional(earlier_queued);
        let deltas = seen();
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].added, expected, "discard only the provisional delta, preserve earlier queued sources");
    }
}

#[test]
fn discarding_a_provisional_entry_does_not_fuse_an_older_step() {
    for earlier_queued in [false, true] {
        let (mut app, i, older, expected) = discarded_provisional(earlier_queued);
        // This oracle reaches real Undo independently of the delta oracle.
        app.undo_steps(1);
        assert!(app.tabs[i].scene.session.document.get_entity(older).is_some(), "the unrelated older step survives");
        assert_eq!((count(&app, false), count(&app, true)), (1, 0));
        app.redo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (expected.len() + 1, 1));
    }
}

#[test]
fn discarding_the_only_queued_source_releases_trimming_without_notifying() {
    let mut app = listen(false);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "OLDER");
    let older = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_all_pending_history();
    SEEN.with(|seen| seen.borrow_mut().clear());
    app.push_undo_snapshot(i, "PROVISIONAL");
    let provisional = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_pending_history(i);
    let _ = app.apply_cmd_result(crate::command::CmdResult::Edit(
        crate::command::result::DocumentEdit::RemoveLiveEntity(provisional),
    ));
    let notices_empty = app.tabs[i].history.commit_hook.notices.is_empty();
    let trim_released = !app.tabs[i].history.commit_hook.trim_deferred;
    DERIVE.with(|value| value.set(true));
    app.finish_all_pending_history();
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert!(notices_empty);
    assert!(trim_released);
    assert!(seen().is_empty());
    assert_eq!((count(&app, false), count(&app, true)), (1, 0));
    assert!(app.tabs[i].scene.session.document.get_entity(older).is_some());
}

#[test]
fn pline_backoff_before_the_boundary_preserves_the_previous_command() {
    let mut app = listen(false);
    type_line(&mut app, "LINE");
    for text in ["0,10", "10,10", ""] {
        type_line(&mut app, text);
    }
    let i = app.active_tab;
    let older = line_handles(&app)[0];
    SEEN.with(|seen| seen.borrow_mut().clear());
    let _ = app.dispatch_command("PLINE");
    for (x, y) in [(0.0, 0.0), (10.0, 0.0)] {
        let result = app.tabs[i].active_cmd.as_mut().expect("PLINE runs")
            .on_point(glam::DVec3::new(x, y, 0.0));
        let _ = app.apply_cmd_result(result);
    }
    let result = app.tabs[i].active_cmd.as_mut().expect("PLINE runs")
        .on_text_input("U").expect("PLINE accepts its Undo option");
    let _ = app.apply_cmd_result(result);
    let result = app.tabs[i].active_cmd.as_mut().expect("PLINE keeps its first vertex")
        .on_point(glam::DVec3::new(20.0, 0.0, 0.0));
    let _ = app.apply_cmd_result(result);
    let result = app.tabs[i].active_cmd.as_mut().expect("PLINE runs").on_enter();
    let _ = app.apply_cmd_result(result);
    assert!(app.tabs[i].active_cmd.is_none());
    let polyline = app.tabs[i].scene.session.document.entities()
        .find(|entity| matches!(entity, EntityType::LwPolyline(_) | EntityType::Polyline(_)))
        .expect("the replacement polyline").common().handle;
    DERIVE.with(|value| value.set(true));
    app.finish_all_pending_history();
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    app.undo_steps(1);
    assert!(app.tabs[i].scene.session.document.get_entity(older).is_some(), "the earlier LINE survives PLINE Undo");
    assert!(app.tabs[i].scene.session.document.get_entity(polyline).is_none());
    assert_eq!(count(&app, true), 0);
    app.redo_steps(1);
    assert!(app.tabs[i].scene.session.document.get_entity(polyline).is_some());
    assert_eq!(count(&app, true), 1);
}

#[test]
fn discarding_pending_held_or_outer_scopes_preserves_closed_notices() {
    for scope in ["pending", "held", "graph"] {
        let mut app = listen(false);
        let i = app.active_tab;
        app.push_undo_snapshot(i, "SOURCE");
        let source = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
        app.finish_pending_history(i);
        app.push_undo_snapshot(i, "EMPTY PENDING");
        app.tabs[i].history.pending.as_mut().unwrap().held = scope == "held";
        app.graph_undo_open = scope == "graph";
        app.discard_last_undo_entry(i);
        assert_eq!(app.tabs[i].history.pending.is_some(), scope != "pending");
        assert_eq!(app.tabs[i].history.undo_stack.len(), 1);
        app.graph_undo_open = false;
        if let Some(pending) = app.tabs[i].history.pending.as_mut() {
            pending.held = false;
            app.discard_last_undo_entry(i);
        }
        DERIVE.with(|value| value.set(true));
        app.finish_all_pending_history();
        DERIVE.with(|value| value.set(false));
        LISTENING.with(|value| value.set(false));
        assert_eq!(seen().len(), 1);
        assert_eq!(seen()[0].added, vec![source]);
        app.undo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (0, 0));
    }
}

/// A line, then COPY of it to `targets` with the observer deriving one
/// line from each copy; COPY is left running.
fn copy_with_derived_history(targets: &[&str]) -> OpenCADStudio {
    let mut app = listen(false);
    type_line(&mut app, "LINE");
    for answer in ["0,0", "10,0", ""] {
        type_line(&mut app, answer);
    }
    let i = app.active_tab;
    let source = line_handles(&app)[0];
    DERIVE.with(|derive| derive.set(true));
    app.tabs[i].scene.select_entity(source, false);
    type_line(&mut app, "COPY");
    type_line(&mut app, "0,0");
    for target in targets {
        type_line(&mut app, target);
    }
    assert!(app.tabs[i].active_cmd.is_some(), "multiple COPY keeps running");
    assert_eq!(
        (count(&app, false), count(&app, true)),
        (1 + targets.len(), targets.len())
    );
    DERIVE.with(|derive| derive.set(false));
    app
}

fn running(app: &OpenCADStudio) -> bool {
    app.tabs[app.active_tab].active_cmd.is_some()
}

#[test]
fn ctrl_z_inside_a_running_copy_takes_back_one_copy_with_its_derived_edit() {
    let mut app = copy_with_derived_history(&["20,0", "40,0"]);
    let _ = app.update(Message::History(HistoryMsg::Undo));
    assert!(running(&app), "COPY still runs after Ctrl+Z");
    assert_eq!((count(&app, false), count(&app, true)), (2, 1), "the last copy and its derived line");
    let _ = app.update(Message::History(HistoryMsg::Undo));
    assert!(running(&app), "COPY still runs after a second Ctrl+Z");
    assert_eq!((count(&app, false), count(&app, true)), (1, 0), "then the first copy and its line");
    LISTENING.with(|l| l.set(false));
}

#[test]
fn copy_own_undo_option_takes_back_one_copy_with_its_derived_edit() {
    let mut app = copy_with_derived_history(&["20,0", "40,0"]);
    type_line(&mut app, "U");
    assert!(running(&app), "COPY still runs after U");
    assert_eq!((count(&app, false), count(&app, true)), (2, 1), "U: the last copy and its derived line");
    type_line(&mut app, "U");
    assert!(running(&app), "COPY still runs after a second U");
    assert_eq!((count(&app, false), count(&app, true)), (1, 0), "U again: the first copy and its line");
    type_line(&mut app, "");
    assert!(!running(&app));
    LISTENING.with(|l| l.set(false));
}

/// REDO ends the running command (`finish_history_apply` clears it), so
/// what follows a REDO is the undo of a finished COPY: one step for all of
/// it. Either way the copy and its derived line come back and go together.
#[test]
fn redo_after_an_undo_inside_copy_brings_back_the_copy_with_its_derived_edit() {
    for own_option in [false, true] {
        let mut app = copy_with_derived_history(&["20,0", "40,0"]);
        if own_option {
            type_line(&mut app, "U");
        } else {
            let _ = app.update(Message::History(HistoryMsg::Undo));
        }
        assert_eq!((count(&app, false), count(&app, true)), (2, 1));
        let _ = app.update(Message::History(HistoryMsg::Redo));
        assert_eq!((count(&app, false), count(&app, true)), (3, 2), "REDO brings both back (U: {own_option})");
        assert!(!running(&app), "REDO ended COPY");
        let _ = app.update(Message::History(HistoryMsg::Undo));
        assert_eq!(
            (count(&app, false), count(&app, true)),
            (1, 0),
            "one UNDO takes back the finished COPY with every derived line (U: {own_option})"
        );
        LISTENING.with(|l| l.set(false));
    }
}

#[test]
fn after_copy_ends_one_undo_takes_back_every_copy_and_derived_edit() {
    let mut app = copy_with_derived_history(&["20,0", "40,0"]);
    type_line(&mut app, "");
    assert!(app.tabs[app.active_tab].active_cmd.is_none());
    let _ = app.update(Message::History(HistoryMsg::Undo));
    assert_eq!((count(&app, false), count(&app, true)), (1, 0));
    let _ = app.update(Message::History(HistoryMsg::Redo));
    assert_eq!((count(&app, false), count(&app, true)), (3, 2));
    LISTENING.with(|l| l.set(false));
}

/// Two LINE commands under tight history limits, the observer deriving a
/// line from each. Trimming never splits an edit from its derived edit:
/// an entry limit keeps the newest atom whole (one step, even past the
/// limit); a byte limit below the newest step drops it whole, as it drops a
/// plain entry. Either way no UNDO leaves a line without its derived line.
fn derived_edits_under_limits(limits: (usize, usize), kept: usize) {
    super::super::TEST_HISTORY_LIMITS.with(|l| l.set(Some(limits)));
    let mut app = listen(true);
    for (from, to) in [("0,0", "10,0"), ("0,20", "10,20")] {
        type_line(&mut app, "LINE");
        for point in [from, to, ""] {
            type_line(&mut app, point);
        }
    }
    assert_eq!((count(&app, false), count(&app, true)), (2, 2));
    let i = app.active_tab;
    assert_eq!(app.tabs[i].history.undo_stack.len(), kept, "{limits:?}");
    LISTENING.with(|l| l.set(false));
    for _ in 0..2 {
        let _ = app.update(Message::History(HistoryMsg::Undo));
        assert_eq!(count(&app, false), count(&app, true), "no half step ({limits:?})");
    }
    assert_eq!(count(&app, false), 2 - kept / 2, "{limits:?}");
    let _ = app.update(Message::History(HistoryMsg::Redo));
    assert_eq!((count(&app, false), count(&app, true)), (2, 2), "REDO brings back what UNDO took");
    super::super::TEST_HISTORY_LIMITS.with(|l| l.set(None));
}

#[test]
fn a_one_entry_history_limit_keeps_an_edit_with_its_derived_edit() {
    derived_edits_under_limits((1, usize::MAX), 2);
}

#[test]
fn a_one_byte_history_limit_drops_an_edit_with_its_derived_edit() {
    derived_edits_under_limits((usize::MAX, 1), 0);
}

/// Two observers make three separate commits. None may evict the triggering
/// edit before all four entries have become an atom, even if the limit is
/// smaller than that atom. Exercise real UNDO/REDO after the boundary.
#[test]
fn multiple_observers_preserve_the_original_under_limits_one_and_three() {
    for limit in [1, 3] {
        super::super::TEST_HISTORY_LIMITS.with(|l| l.set(Some((limit, usize::MAX))));
        let mut app = listen(true);
        MULTIPLE_WRITES.with(|m| m.set(true));
        type_line(&mut app, "LINE");
        for point in ["0,0", "10,0", ""] {
            type_line(&mut app, point);
        }
        assert_eq!((count(&app, false), count(&app, true)), (1, 3));
        assert_eq!(seen().len(), 1, "derived commits must not recurse");
        assert_eq!(app.tabs[app.active_tab].history.undo_stack.len(), 4);
        LISTENING.with(|l| l.set(false));
        app.undo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (0, 0), "limit {limit}");
        app.redo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (1, 3), "limit {limit}");
        MULTIPLE_WRITES.with(|m| m.set(false));
        super::super::TEST_HISTORY_LIMITS.with(|l| l.set(None));
    }
}

#[test]
fn byte_pressure_never_leaves_half_a_multi_observer_edit() {
    for limit in [1, 4096, 16_384, 65_536] {
        super::super::TEST_HISTORY_LIMITS.with(|l| l.set(Some((usize::MAX, limit))));
        let mut app = listen(true);
        MULTIPLE_WRITES.with(|m| m.set(true));
        type_line(&mut app, "LINE");
        for point in ["0,0", "10,0", ""] {
            type_line(&mut app, point);
        }
        let kept = app.tabs[app.active_tab].history.undo_stack.len();
        assert!(kept == 0 || kept == 4, "byte limit {limit}: retained {kept}");
        LISTENING.with(|l| l.set(false));
        app.undo_steps(1);
        let expected = if kept == 0 { (1, 3) } else { (0, 0) };
        assert_eq!((count(&app, false), count(&app, true)), expected, "byte limit {limit}");
        app.redo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (1, 3), "byte limit {limit}");
        MULTIPLE_WRITES.with(|m| m.set(false));
        super::super::TEST_HISTORY_LIMITS.with(|l| l.set(None));
    }
}

/// The source snapshot is far larger than the three derived snapshots.
/// A pre-dispatch trim must not leave an undoable derived-only atom.
/// A read-only observer must also release the deferred trim at the boundary.
#[test]
fn a_heavy_original_and_small_derivations_are_pruned_only_after_delivery() {
    const LIMIT: usize = 65_536;
    let add_heavy = |app: &mut OpenCADStudio| {
        let i = app.active_tab;
        app.push_undo_snapshot(i, "HEAVY SOURCE");
        let mut line = Line::from_points(Vector3::new(0.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0));
        line.common.graphic_data = Some(vec![0; 1_000_000]);
        app.tabs[i].scene.add_entity(EntityType::Line(line));
        app.finish_pending_history(i);
    };
    // Establish the asymmetric precondition with the production byte census,
    // not the nominal capacity of the source entity or a weighted stand-in.
    super::super::TEST_HISTORY_LIMITS.with(|l| l.set(Some((usize::MAX, usize::MAX))));
    let mut probe = listen(true);
    MULTIPLE_WRITES.with(|m| m.set(true));
    add_heavy(&mut probe);
    probe.finish_all_pending_history();
    let stack = &probe.tabs[probe.active_tab].history.undo_stack;
    assert_eq!(stack.len(), 4);
    let source_bytes = super::super::memory::test_snapshot_bytes(&stack[..1]);
    let derived_bytes = super::super::memory::test_snapshot_bytes(&stack[1..]);
    assert!(source_bytes > LIMIT, "source census {source_bytes}");
    assert!(derived_bytes < LIMIT, "derived census {derived_bytes}");
    eprintln!("real history census: source {source_bytes} bytes, three derivations {derived_bytes} bytes, limit {LIMIT}");
    LISTENING.with(|l| l.set(false));
    for derive in [true, false] {
        super::super::TEST_HISTORY_LIMITS.with(|l| l.set(Some((usize::MAX, LIMIT))));
        let mut app = listen(derive);
        MULTIPLE_WRITES.with(|m| m.set(true));
        let i = app.active_tab;
        add_heavy(&mut app);
        assert_eq!(app.tabs[i].history.undo_stack.len(), 1, "the source waits for observer delivery");
        app.finish_all_pending_history();
        let derived = if derive { 3 } else { 0 };
        assert_eq!(seen().len(), 1);
        assert_eq!((count(&app, false), count(&app, true)), (1, derived));
        assert!(app.tabs[i].history.undo_stack.is_empty(), "the entire oversized step is pruned, including zero-write callbacks");
        LISTENING.with(|l| l.set(false));
        app.undo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (1, derived), "no derived-only UNDO");
        // The suspension must end: a later small independent edit can be
        // recorded and undone under the same byte ceiling.
        app.push_undo_snapshot(i, "SMALL SOURCE");
        app.tabs[i].scene.add_entity(EntityType::Line(Line::from_points(Vector3::new(20.0, 0.0, 0.0), Vector3::new(30.0, 0.0, 0.0))));
        app.finish_pending_history(i);
        app.finish_all_pending_history();
        assert_eq!(app.tabs[i].history.undo_stack.len(), 1);
        app.undo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (1, derived));
        MULTIPLE_WRITES.with(|m| m.set(false));
        super::super::TEST_HISTORY_LIMITS.with(|l| l.set(None));
    }
}

#[test]
fn undo_before_delivery_still_releases_the_deferred_byte_trim() {
    super::super::TEST_HISTORY_LIMITS.with(|l| l.set(Some((usize::MAX, 65_536))));
    let mut app = listen(false);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "HEAVY SOURCE");
    let mut line = Line::from_points(Vector3::new(0.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0));
    line.common.graphic_data = Some(vec![0; 1_000_000]);
    app.tabs[i].scene.add_entity(EntityType::Line(line));
    app.finish_pending_history(i);
    app.undo_steps(1);
    app.finish_all_pending_history();
    assert_eq!(count(&app, false), 0);
    assert!(app.tabs[i].history.undo_stack.is_empty());
    assert!(app.tabs[i].history.redo_stack.is_empty(), "the deferred trim must also end after replay");
    assert!(!app.tabs[i].history.commit_hook.trim_deferred);
    LISTENING.with(|l| l.set(false));
    super::super::TEST_HISTORY_LIMITS.with(|l| l.set(None));
}

/// A replay and a later Edit can be queued in one message boundary. Delivering
/// the earlier replay must not release the later source's trim suspension.
#[test]
fn a_mixed_undo_and_edit_batch_keeps_the_later_atom_whole() {
    const LIMIT: usize = 65_536;
    for derive in [true, false] {
        for ceiling in [usize::MAX, LIMIT] {
            super::super::TEST_HISTORY_LIMITS.with(|l| l.set(Some((usize::MAX, ceiling))));
            let mut app = listen(derive);
            MULTIPLE_WRITES.with(|m| m.set(true));
            let i = app.active_tab;
            app.push_undo_snapshot(i, "FIRST SOURCE");
            app.tabs[i].scene.add_entity(EntityType::Line(Line::from_points(Vector3::new(0.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0))));
            app.finish_pending_history(i);
            app.undo_steps(1);
            app.push_undo_snapshot(i, "LATER HEAVY SOURCE");
            let mut line = Line::from_points(Vector3::new(20.0, 0.0, 0.0), Vector3::new(30.0, 0.0, 0.0));
            line.common.graphic_data = Some(vec![0; 1_000_000]);
            app.tabs[i].scene.add_entity(EntityType::Line(line));
            app.finish_pending_history(i);
            assert_eq!(app.tabs[i].history.commit_hook.notices.iter().map(|n| n.origin).collect::<Vec<_>>(), vec![CommitOrigin::Undo, CommitOrigin::Edit]);
            app.finish_all_pending_history();
            assert_eq!(seen().iter().map(|d| d.origin).collect::<Vec<_>>(), vec![CommitOrigin::Undo, CommitOrigin::Edit]);
            let derived = if derive { 3 } else { 0 };
            assert_eq!((count(&app, false), count(&app, true)), (1, derived));
            let stack = &app.tabs[i].history.undo_stack;
            if ceiling == usize::MAX {
                assert_eq!(stack.len(), 1 + derived);
                let source = super::super::memory::test_snapshot_bytes(&stack[..1]);
                let smaller = super::super::memory::test_snapshot_bytes(&stack[1..]);
                assert!(source > LIMIT);
                assert!(smaller < LIMIT);
                eprintln!("mixed-notice real census: source {source}, derivations {smaller}, limit {LIMIT}, derive={derive}");
            }
            let retained = stack.len();
            LISTENING.with(|l| l.set(false));
            app.undo_steps(1);
            let expected = if ceiling == usize::MAX { (0, 0) } else { (1, derived) };
            assert_eq!((count(&app, false), count(&app, true)), expected, "Undo+Edit batch, derive={derive}, ceiling={ceiling}, retained={retained}");
            if ceiling == LIMIT {
                assert_eq!(retained, 0, "oversized later atom is pruned in full");
            }
            assert!(!app.tabs[i].history.commit_hook.trim_deferred);
            MULTIPLE_WRITES.with(|m| m.set(false));
            super::super::TEST_HISTORY_LIMITS.with(|l| l.set(None));
        }
    }
}

/// Cost of the hook on a large step: `cargo test --release commit_hook_cost
/// -- --ignored --nocapture`.
#[test]
#[ignore]
fn commit_hook_cost() {
    use std::time::Instant;
    let mut app = listen(false);
    let i = app.active_tab;
    let n = 100_000;
    app.push_undo_snapshot(i, "ADD");
    for k in 0..n {
        let y = k as f64;
        app.tabs[i].scene.add_entity(EntityType::Line(Line::from_points(
            Vector3::new(0.0, y, 0.0),
            Vector3::new(1.0, y, 0.0),
        )));
    }
    app.finish_pending_history(i);
    app.finish_all_pending_history();
    let handles = line_handles(&app);
    // A MOVE-like step: every entity modified.
    let started = Instant::now();
    app.push_undo_snapshot(i, "SHIFT");
    for handle in &handles {
        if let Some(EntityType::Line(line)) = app.tabs[i].scene.session.document.get_entity_mut(*handle) {
            line.start.x += 1.0;
            line.end.x += 1.0;
        }
    }
    app.finish_pending_history(i);
    let commit = started.elapsed();
    // The recording alone, on a copy of the step and an empty queue. Save
    // the real queue: note_commit coalesces into an existing Edit notice,
    // so popping after it would discard SHIFT's original notice too.
    let entry = app.tabs[i].history.undo_stack.last().cloned().expect("the step");
    let queued = std::mem::take(&mut app.tabs[i].history.commit_hook);
    let started = Instant::now();
    app.note_commit(i, &entry);
    let record = started.elapsed();
    app.tabs[i].history.commit_hook = queued;
    // Dispatch: classification plus every registered observer (this file's
    // test observer clones the whole delta; the electrical one looks up
    // each handle).
    let started = Instant::now();
    SEEN.with(|seen| seen.borrow_mut().clear());
    app.finish_all_pending_history();
    let dispatch = started.elapsed();
    assert_eq!(seen().last().map(|d| d.modified.len()), Some(n));
    eprintln!(
        "commit_hook_cost: {n} modified: whole commit {commit:?}, of which recording {record:?}; dispatch {dispatch:?}"
    );
    LISTENING.with(|l| l.set(false));
}
