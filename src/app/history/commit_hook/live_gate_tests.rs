//! Regressões de PLINE por mensagens normais para a confirmação ao vivo de antes/depois.
use super::*;

fn polyline(app: &OpenCADStudio) -> Handle {
    app.tabs[app.active_tab].scene.session.document.entities()
        .find(|entity| matches!(entity, EntityType::LwPolyline(_)))
        .expect("a live polyline exists").common().handle
}

fn vertices(app: &OpenCADStudio, handle: Handle) -> Vec<(f64, f64)> {
    let Some(EntityType::LwPolyline(poly)) = app.tabs[app.active_tab].scene.session.document.get_entity(handle) else {
        panic!("the polyline must be present");
    };
    poly.vertices.iter().map(|vertex| (vertex.location.x, vertex.location.y)).collect()
}

fn older_line() -> (OpenCADStudio, Handle) {
    let mut app = listen(false);
    for text in ["LINE", "0,20", "10,20", ""] {
        type_line(&mut app, text);
    }
    let older = line_handles(&app)[0];
    SEEN.with(|seen| seen.borrow_mut().clear());
    DERIVE.with(|value| value.set(true));
    (app, older)
}

#[test]
fn a_live_pline_backoff_after_a_boundary_leaves_no_orphan_derivation() {
    let (mut app, older) = older_line();
    for text in ["PLINE", "0,0", "10,0", "U"] {
        type_line(&mut app, text);
    }
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert!(app.tabs[app.active_tab].scene.session.document.get_entity(older).is_some());
    assert_eq!(count(&app, true), 0, "backing off an unconfirmed live entity leaves no derived entity");
    assert!(!app.tabs[app.active_tab].scene.session.document.entities().any(|entity| matches!(entity, EntityType::LwPolyline(_))));
    assert!(seen().is_empty(), "a removed provisional source is not delivered");
    type_line(&mut app, "");
    app.undo_steps(1);
    assert!(app.tabs[app.active_tab].scene.session.document.get_entity(older).is_none());
}

#[test]
fn a_live_pline_redo_restores_final_geometry_after_enter_or_escape() {
    for escape in [false, true] {
        let (mut app, older) = older_line();
        for text in ["PLINE", "0,0", "10,0", "10,10"] {
            type_line(&mut app, text);
        }
        let handle = polyline(&app);
        if escape {
            let _ = app.update(Message::CommandLine(CommandLineMsg::Escape));
        } else {
            type_line(&mut app, "");
        }
        DERIVE.with(|value| value.set(false));
        LISTENING.with(|value| value.set(false));
        assert!(app.tabs[app.active_tab].active_cmd.is_none());
        assert_eq!(vertices(&app, handle), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        assert_eq!(count(&app, true), 1);
        app.undo_steps(1);
        assert!(app.tabs[app.active_tab].scene.session.document.get_entity(older).is_some());
        assert!(app.tabs[app.active_tab].scene.session.document.get_entity(handle).is_none());
        assert_eq!(count(&app, true), 0);
        app.redo_steps(1);
        assert_eq!(vertices(&app, handle), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)], "redo restores the final vertices, not a deferred empty image");
        assert_eq!(count(&app, true), 1);
    }
}

#[test]
fn a_live_source_is_not_delivered_until_its_after_image_is_final() {
    let mut app = listen(true);
    for text in ["PLINE", "0,0", "10,0"] {
        type_line(&mut app, text);
    }
    let premature = seen();
    let derived_before_finish = count(&app, true);
    type_line(&mut app, "");
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert!(premature.is_empty(), "live history has no usable final after-image yet");
    assert_eq!(derived_before_finish, 0);
    assert_eq!(seen().len(), 1);
    assert_eq!(count(&app, true), 1);
    assert_eq!(seen()[0].added, vec![polyline(&app)]);
}

#[test]
fn removing_a_live_source_preserves_a_legitimate_earlier_queued_delta() {
    let mut app = listen(false);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "LEGITIMATE");
    let legitimate = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_pending_history(i);
    app.push_undo_snapshot(i, "LIVE");
    let live = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_pending_history(i);
    app.defer_live_entity_history_after(i, live);
    DERIVE.with(|value| value.set(true));
    app.finish_all_pending_history();
    let premature = seen();
    let _ = app.apply_cmd_result(crate::command::CmdResult::Edit(
        crate::command::result::DocumentEdit::RemoveLiveEntity(live),
    ));
    app.finish_all_pending_history();
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    let deltas = seen();
    app.undo_steps(1);
    assert_eq!((count(&app, false), count(&app, true)), (0, 0), "legitimate source and its derivation undo together, without a live orphan");
    assert!(premature.is_empty());
    assert_eq!(deltas.len(), 1);
    assert_eq!(deltas[0].added, vec![legitimate]);
}

#[test]
fn document_undo_before_live_confirmation_preserves_final_geometry_for_redo() {
    let mut app = listen(true);
    for text in ["PLINE", "0,0", "10,0", "10,10"] {
        type_line(&mut app, text);
    }
    let handle = polyline(&app);
    // UndoMany é a operação do documento. Ctrl+Z oferece de propósito à
    // PLINE ativa primeiro a sua opção Desfazer de vértice (caracterizada abaixo).
    let _ = app.update(Message::History(HistoryMsg::UndoMany(1)));
    let _ = app.update(Message::History(HistoryMsg::Redo));
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert_eq!(vertices(&app, handle), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
    assert_eq!(count(&app, true), 0, "the unconfirmed source was replayed read-only, with no phantom derivation");
    assert!(seen().iter().all(|delta| delta.origin != CommitOrigin::Edit));
}

#[test]
fn ctrl_z_in_a_live_pline_steps_back_one_vertex_without_redoing_it() {
    let mut app = listen(true);
    for text in ["PLINE", "0,0", "10,0", "10,10"] { type_line(&mut app, text); }
    let handle = polyline(&app);
    let _ = app.update(Message::History(HistoryMsg::Undo));
    let _ = app.update(Message::History(HistoryMsg::Redo));
    let current = vertices(&app, handle);
    let premature = seen();
    let derived = count(&app, true);
    let running = app.tabs[app.active_tab].active_cmd.as_ref().map(|command| command.name());
    let _ = app.update(Message::CommandLine(CommandLineMsg::Escape));
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert_eq!(current, vec![(0.0, 0.0), (10.0, 0.0)]);
    assert_eq!(running, Some("PLINE"));
    assert!(premature.is_empty());
    assert_eq!(derived, 0);
    assert_eq!(count(&app, true), 1);
}

#[test]
fn document_undo_zero_does_not_confirm_a_live_source() {
    let mut app = listen(true);
    for text in ["PLINE", "0,0", "10,0"] { type_line(&mut app, text); }
    let handle = polyline(&app);
    let _ = app.update(Message::History(HistoryMsg::UndoMany(0)));
    let held = app.live_commit_index(app.active_tab, handle).is_some();
    let premature = seen();
    let derived = count(&app, true);
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert!(held, "a zero-step request did not replay or confirm the source");
    assert!(premature.is_empty());
    assert_eq!(derived, 0);
}

#[test]
fn cancelling_live_after_a_foreign_write_preserves_that_writes_history() {
    for earlier in [false, true] {
        let mut app = listen(false);
        let a = app.active_tab;
        app.push_test_document();
        let b = app.tabs.len() - 1;
        app.active_tab = b;
        let legitimate = if earlier {
            app.push_undo_snapshot(b, "EARLIER");
            let handle = app.tabs[b].scene.add_entity(EntityType::Line(Line::default()));
            app.finish_all_pending_history();
            Some(handle)
        } else { None };
        for text in ["PLINE", "0,0", "10,0"] { type_line(&mut app, text); }
        let live = polyline(&app);
        SEEN.with(|seen| seen.borrow_mut().clear());
        app.active_tab = a;
        app.push_undo_snapshot(a, "SOURCE A");
        let source_a = app.tabs[a].scene.add_entity(EntityType::Line(Line::default()));
        app.finish_pending_history(a);
        CROSS_DOCUMENT.with(|value| value.set(Some((app.tabs[a].id, app.tabs[b].id))));
        app.finish_all_pending_history();
        CROSS_DOCUMENT.with(|value| value.set(None));
        app.active_tab = b;
        let foreign = app.tabs[b].scene.session.document.entities()
            .find(|entity| matches!(entity, EntityType::Line(line) if line.common.layer == DERIVED))
            .expect("A wrote its derivation into B").common().handle;
        type_line(&mut app, "U");
        type_line(&mut app, "");
        let hold_released = app.live_commit_index(b, live).is_none();
        let foreign_recorded = app.tabs[b].history.undo_stack.iter().any(|entry| {
            matches!(entry, crate::app::tab_document::HistorySnapshot::Delta(delta) if delta.entities.iter().any(|(handle, _, _)| *handle == foreign))
        });
        let notifications = seen();
        LISTENING.with(|value| value.set(false));
        app.undo_steps(1);
        assert!(app.tabs[b].scene.session.document.get_entity(foreign).is_none(), "the foreign write remains independently undoable after live cancellation");
        assert!(app.tabs[a].scene.session.document.get_entity(source_a).is_some());
        if let Some(handle) = legitimate { assert!(app.tabs[b].scene.session.document.get_entity(handle).is_some()); }
        crate::app::history::memory::test_assert_census(&app.tabs[b].history);
        app.redo_steps(1);
        assert!(app.tabs[b].scene.session.document.get_entity(foreign).is_some());
        assert!(app.tabs[b].scene.session.document.get_entity(live).is_none());
        assert!(hold_released && foreign_recorded);
        assert_eq!(notifications.len(), 1, "only A had a surviving source to notify");
        assert_eq!(notifications[0].tab_id, app.tabs[a].id);
        crate::app::history::memory::test_assert_census(&app.tabs[b].history);
    }
}

#[test]
fn live_cancellation_preserves_pending_held_and_outer_scope_history() {
    for scope in ["pending", "held", "graph"] {
        let mut app = listen(false);
        let i = app.active_tab;
        app.push_undo_snapshot(i, "LIVE");
        let live = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
        app.finish_pending_history(i);
        app.defer_live_entity_history_after(i, live);
        app.push_undo_snapshot(i, "FOREIGN SCOPE");
        let foreign = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
        app.tabs[i].history.pending.as_mut().unwrap().held = scope == "held";
        app.graph_undo_open = scope == "graph";
        let _ = app.apply_cmd_result(crate::command::CmdResult::Edit(
            crate::command::result::DocumentEdit::RemoveLiveEntity(live),
        ));
        assert!(app.tabs[i].history.pending.is_some(), "the legitimate enclosing scope survives");
        assert_eq!(app.tabs[i].history.undo_stack.len(), 1);
        assert!(app.live_commit_index(i, live).is_none(), "a vanished live handle cannot hold the enclosing scope forever");
        app.graph_undo_open = false;
        app.tabs[i].history.pending.as_mut().unwrap().held = false;
        DERIVE.with(|value| value.set(true));
        app.finish_all_pending_history();
        DERIVE.with(|value| value.set(false));
        LISTENING.with(|value| value.set(false));
        assert_eq!(seen().len(), 1);
        assert_eq!(seen()[0].added, vec![foreign]);
        assert!(!app.tabs[i].history.commit_hook.trim_deferred);
        // O modelo mantém de propósito os identificadores apagados no pertencimento ao bloco
        // para restauração barata. O armazenamento plano é a autoridade; a reaplicação não pode
        // duplicar esse vínculo de dono mantido.
        let memberships = app.tabs[i].scene.session.document.block_records.iter()
            .flat_map(|record| &record.entity_handles).filter(|handle| **handle == live).count();
        crate::app::history::memory::test_assert_census(&app.tabs[i].history);
        app.undo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (0, 0));
        assert!(app.tabs[i].scene.session.document.get_entity(live).is_none());
        app.redo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (1, 1));
        assert!(app.tabs[i].scene.session.document.get_entity(live).is_none());
        assert_eq!(app.tabs[i].scene.session.document.block_records.iter()
            .flat_map(|record| &record.entity_handles).filter(|handle| **handle == live).count(), memberships);
        crate::app::history::memory::test_assert_census(&app.tabs[i].history);
    }
}

#[test]
fn missing_live_source_does_not_withdraw_an_unrelated_queued_entry() {
    let mut app = listen(false);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "LEGITIMATE");
    let handle = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_pending_history(i);
    let entries = app.tabs[i].history.undo_stack.len();
    app.discard_live_entity_history(i, Handle::new(u64::MAX), None);
    assert_eq!(app.tabs[i].history.undo_stack.len(), entries);
    app.finish_all_pending_history();
    LISTENING.with(|value| value.set(false));
    assert_eq!(seen().len(), 1);
    assert_eq!(seen()[0].added, vec![handle]);
}

#[test]
fn cancelling_live_inside_a_scope_keeps_a_usable_source_image_for_read_only_replay() {
    for scope in ["pending", "held", "graph"] {
        let mut app = listen(false);
        let i = app.active_tab;
        app.push_undo_snapshot(i, "LIVE");
        let live = app.tabs[i].scene.add_entity(EntityType::Line(Line::from_points(
            Vector3::new(0.0, 0.0, 0.0), Vector3::new(10.0, 0.0, 0.0),
        )));
        app.finish_pending_history(i);
        app.defer_live_entity_history_after(i, live);
        app.push_undo_snapshot(i, "ENCLOSING");
        let foreign = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
        app.tabs[i].history.pending.as_mut().unwrap().held = scope == "held";
        app.graph_undo_open = scope == "graph";
        let _ = app.apply_cmd_result(crate::command::CmdResult::Edit(
            crate::command::result::DocumentEdit::RemoveLiveEntity(live),
        ));
        app.graph_undo_open = false;
        app.tabs[i].history.pending.as_mut().unwrap().held = false;
        app.finish_all_pending_history();
        assert_eq!(app.tabs[i].history.undo_stack.len(), 2, "no mutating observer fused the two operations");
        SEEN.with(|seen| seen.borrow_mut().clear());
        let _ = app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert!(app.tabs[i].scene.session.document.get_entity(live).is_some());
        assert!(app.tabs[i].scene.session.document.get_entity(foreign).is_none());
        let _ = app.update(Message::History(HistoryMsg::UndoMany(1)));
        assert!(app.tabs[i].scene.session.document.get_entity(live).is_none());
        let _ = app.update(Message::History(HistoryMsg::RedoMany(1)));
        let restored = app.tabs[i].scene.session.document.get_entity(live).cloned();
        let replay = seen();
        let _ = app.update(Message::History(HistoryMsg::RedoMany(1)));
        LISTENING.with(|value| value.set(false));
        assert!(matches!(restored, Some(EntityType::Line(line)) if line.start.x == 0.0 && line.end.x == 10.0),
            "redo of the retained source restores its usable final image");
        assert_eq!(replay[1].removed, vec![live], "undo source reports the entity it actually removed");
        assert!(app.tabs[i].scene.session.document.get_entity(live).is_none());
        assert!(app.tabs[i].scene.session.document.get_entity(foreign).is_some());
        assert_eq!(count(&app, true), 0);
        crate::app::history::memory::test_assert_census(&app.tabs[i].history);
    }
}

#[test]
fn finalizing_live_history_finds_its_source_below_an_interposed_entry() {
    let mut app = listen(false);
    for text in ["PLINE", "0,0", "10,0", "10,10"] {
        type_line(&mut app, text);
    }
    let i = app.active_tab;
    let handle = polyline(&app);
    derive_line(&mut app, i);
    DERIVE.with(|value| value.set(true));
    type_line(&mut app, "");
    DERIVE.with(|value| value.set(false));
    LISTENING.with(|value| value.set(false));
    assert_eq!(count(&app, true), 2);
    app.undo_steps(1);
    assert_eq!(count(&app, true), 0);
    app.redo_steps(1);
    assert_eq!(vertices(&app, handle), vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
    assert_eq!(count(&app, true), 2);
}

#[test]
fn live_revision_requires_a_recorded_present_source_and_real_change() {
    let mut app = listen(false);
    let i = app.active_tab;
    app.push_undo_snapshot(i, "ORDINARY");
    let ordinary = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
    app.finish_all_pending_history();
    let revision = app.tabs[i].edit_revision;
    app.note_live_entity_updated(i, ordinary, true);
    app.note_live_entity_updated(i, Handle::new(u64::MAX), true);
    assert_eq!(app.tabs[i].edit_revision, revision, "neither an ordinary nor a missing handle has a live source");
    for text in ["PLINE", "0,0", "10,0"] { type_line(&mut app, text); }
    let handle = polyline(&app);
    let revision = app.tabs[i].edit_revision;
    let identical = app.tabs[i].scene.session.document.get_entity(handle).unwrap().clone();
    let _ = app.apply_cmd_result(crate::command::CmdResult::Edit(
        crate::command::result::DocumentEdit::UpdateLiveEntity { handle, entity: identical, finish: false },
    ));
    assert_eq!(app.tabs[i].edit_revision, revision, "the real consumer does not certify a no-op");
    app.tabs[i].scene.erase_entities(&[handle]);
    app.note_live_entity_updated(i, handle, true);
    assert_eq!(app.tabs[i].edit_revision, revision, "a registered entry with a missing entity does not certify an edit");
    LISTENING.with(|value| value.set(false));
}
