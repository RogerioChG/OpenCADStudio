//! Átomos de substituição e entre documentos com o censo real de memória.
use super::*;
use crate::app::history::{memory, TEST_HISTORY_LIMITS};

struct Limits(Option<(usize, usize)>);
impl Drop for Limits {
    fn drop(&mut self) { TEST_HISTORY_LIMITS.with(|value| value.set(self.0)); }
}
fn limits(entries: usize, bytes: usize) -> Limits {
    Limits(TEST_HISTORY_LIMITS.with(|value| value.replace(Some((entries, bytes)))))
}
fn x(app: &OpenCADStudio, handle: Handle) -> f64 {
    match app.tabs[app.active_tab].scene.session.document.get_entity(handle) {
        Some(EntityType::Line(line)) => line.start.x,
        _ => panic!("the source line must remain"),
    }
}

#[test]
fn replacing_a_queued_style_step_preserves_its_first_delta_and_budget() {
    for (entries, bytes) in [(usize::MAX, 64 * 1024 * 1024), (1, 64 * 1024 * 1024), (usize::MAX, 1)] {
        let _limits = limits(entries, bytes);
        let mut app = listen(false);
        let i = app.active_tab;
        app.push_undo_snapshot(i, "OLDER");
        let older = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
        let target = app.tabs[i].scene.add_entity(EntityType::Line(Line::default()));
        app.finish_all_pending_history();
        SEEN.with(|seen| seen.borrow_mut().clear());
        let height = app.tabs[i].scene.session.document.text_styles.get("Standard").unwrap().height;
        for n in 1..=2 {
            let before = app.capture_style_state(false);
            let dirty_before = app.tabs[i].dirty;
            let image = app.tabs[i].scene.session.document.get_entity_arc(target).unwrap();
            app.tabs[i].scene.session.document.text_styles.get_mut("Standard").unwrap().height = height + n as f64;
            if let Some(EntityType::Line(line)) = app.tabs[i].scene.session.document.get_entity_mut(target) {
                line.start.x = n as f64;
            }
            app.tabs[i].dirty = true;
            let after_image = app.tabs[i].scene.session.document.get_entity_arc(target).unwrap();
            let after = app.capture_style_state(false);
            let merge = (n == 2).then_some(app.tabs[i].history.undo_stack.len());
            app.commit_style_undo(i, before, after, vec![(target, Some(image), Some(after_image))], dirty_before, merge);
        }
        DERIVE.with(|value| value.set(true));
        app.finish_all_pending_history();
        DERIVE.with(|value| value.set(false));
        LISTENING.with(|value| value.set(false));
        let deltas = seen();
        assert_eq!(deltas.len(), 1);
        assert_eq!(deltas[0].modified, vec![target]);
        assert!(deltas[0].structure_changed);
        assert!(matches!(deltas[0].before(target).map(|image| image.as_ref()), Some(EntityType::Line(line)) if line.start.x == 0.0));
        memory::test_assert_census(&app.tabs[i].history);
        assert_eq!(x(&app, target), 2.0);
        assert_eq!(count(&app, true), 1);
        if bytes == 1 { assert!(app.tabs[i].history.undo_stack.is_empty()); }
        app.undo_steps(1);
        assert!(app.tabs[i].scene.session.document.get_entity(older).is_some());
        assert_eq!(x(&app, target), if bytes == 1 { 2.0 } else { 0.0 });
        assert_eq!(app.tabs[i].scene.session.document.text_styles.get("Standard").unwrap().height,
            if bytes == 1 { height + 2.0 } else { height });
        assert_eq!(count(&app, true), usize::from(bytes == 1));
        memory::test_assert_census(&app.tabs[i].history);
        app.redo_steps(1);
        assert_eq!(x(&app, target), 2.0);
        assert_eq!(app.tabs[i].scene.session.document.text_styles.get("Standard").unwrap().height, height + 2.0);
        assert_eq!(count(&app, true), 1);
        memory::test_assert_census(&app.tabs[i].history);
    }
}

#[test]
fn cross_document_atoms_replay_both_drawings_under_count_and_byte_limits() {
    const BYTE_LIMIT: usize = 64 * 1024;
    for (entries, bytes) in [(1, 64 * 1024 * 1024), (usize::MAX, BYTE_LIMIT)] {
        let _limits = limits(entries, bytes);
        let mut app = listen(false);
        let a = app.active_tab;
        app.push_test_document();
        let b = app.tabs.len() - 1;
        let mut sources = Vec::new();
        for i in [a, b] {
            app.push_undo_snapshot(i, "SOURCE");
            let mut line = Line::default();
            if i == b { line.common.graphic_data = Some(vec![0; 1_000_000]); }
            sources.push(app.tabs[i].scene.add_entity(EntityType::Line(line)));
            app.finish_pending_history(i);
        }
        CROSS_DOCUMENT.with(|value| value.set(Some((app.tabs[a].id, app.tabs[b].id))));
        app.finish_all_pending_history();
        CROSS_DOCUMENT.with(|value| value.set(None));
        LISTENING.with(|value| value.set(false));
        assert_eq!(seen().len(), 2);
        for i in [a, b] { memory::test_assert_census(&app.tabs[i].history); }
        if bytes != BYTE_LIMIT {
            let stack = &app.tabs[b].history.undo_stack;
            assert_eq!(stack.len(), 3, "count limit retains the complete newest atom");
            let source = memory::test_snapshot_bytes(&stack[..1]);
            let derived = memory::test_snapshot_bytes(&stack[1..]);
            assert!(source > BYTE_LIMIT && derived < BYTE_LIMIT);
            eprintln!("cross-document census: source={source}, derivations={derived}, byte_limit={BYTE_LIMIT}");
        } else {
            assert!(app.tabs[b].history.undo_stack.is_empty(), "byte limit evicts the entire target atom");
        }
        app.active_tab = b;
        app.undo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), if bytes == BYTE_LIMIT { (1, 2) } else { (0, 0) });
        assert!(app.tabs[a].scene.session.document.get_entity(sources[0]).is_some());
        memory::test_assert_census(&app.tabs[b].history);
        app.redo_steps(1);
        assert_eq!((count(&app, false), count(&app, true)), (1, 2));
        memory::test_assert_census(&app.tabs[b].history);
        app.active_tab = a;
        app.undo_steps(1);
        assert!(app.tabs[a].scene.session.document.get_entity(sources[0]).is_none());
        assert!(app.tabs[b].scene.session.document.get_entity(sources[1]).is_some());
        memory::test_assert_census(&app.tabs[a].history);
        app.redo_steps(1);
        assert!(app.tabs[a].scene.session.document.get_entity(sources[0]).is_some());
        memory::test_assert_census(&app.tabs[a].history);
    }
}
