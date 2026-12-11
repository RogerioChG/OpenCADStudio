use super::*;

mod candidate_probes;

fn loaded(stored: i32) -> OpenCADStudio {
    let mut app = OpenCADStudio::new_for_test();
    let i = app.active_tab;
    app.tabs[i].is_start = false;
    app.stamp_header_sysvars(i);
    app.tabs[i].current_path = Some("header-representation.dwg".into());
    app.tabs[i].scene.session.document.header.object_snap_mode = stored;
    let (modes, enabled) = crate::app::settings::snaps_from_osmode(63);
    app.snapper.enabled = modes.into_iter().collect();
    app.snapper.snap_enabled = enabled;
    app.adopt_header_sysvars(i);
    app
}

#[test]
fn unchanged_adopted_zero_and_nonzero_preserve_the_complete_header() {
    for stored in [0, 8] {
        for (name, version) in [
            ("header.dxf", document::DxfVersion::AC1032),
            ("header-r13.dwg", document::DxfVersion::AC1012),
            ("header-r14.dwg", document::DxfVersion::AC1014),
            ("header-modern.dwg", document::DxfVersion::AC1032),
        ] {
            let mut app = loaded(stored);
            let i = app.active_tab;
            app.tabs[i].current_path = Some(name.into());
            app.tabs[i].scene.session.document.version = version;
            let before = app.tabs[i].scene.session.document.header.clone();
            let token = app.tabs[i].history.checkpoint.current_token();
            let dirty = app.tabs[i].dirty;
            app.stamp_header_sysvars(i);
            app.stamp_header_sysvars(i);
            assert_eq!(app.tabs[i].scene.session.document.header, before, "{name}");
            assert_eq!(app.tabs[i].history.checkpoint.current_token(), token);
            assert_eq!(app.tabs[i].dirty, dirty);
        }
    }
}

#[test]
fn persistent_header_producer_is_not_overwritten_by_unchanged_runtime_defaults() {
    let mut app = loaded(0);
    let i = app.active_tab;
    let before_token = app.tabs[i].history.checkpoint.current_token();
    app.set_drawing_var(|header| header.object_snap_mode = 8);
    let changed_token = app.tabs[i].history.checkpoint.current_token();
    assert_ne!(changed_token, before_token);
    assert!(app.tabs[i].dirty);
    let header = app.tabs[i].scene.session.document.header.clone();
    app.stamp_header_sysvars(i);
    assert_eq!(app.tabs[i].scene.session.document.header, header);
    assert_eq!(app.tabs[i].history.checkpoint.current_token(), changed_token);
    assert!(app.tabs[i].dirty);
}

#[test]
fn installation_resets_the_old_pair_and_requires_adoption_for_the_new_generation() {
    let mut app = loaded(0);
    let i = app.active_tab;
    let old_generation = app.tabs[i].document_generation;
    app.tabs[i].note_document_loaded(None);
    assert_ne!(app.tabs[i].document_generation, old_generation);
    assert!(app.tabs[i].header_osmode_sync.is_none());
    app.tabs[i].scene.session.document.header.object_snap_mode = 9;
    app.stamp_header_sysvars(i);
    assert_eq!(app.tabs[i].scene.session.document.header.object_snap_mode, 9);
    assert!(app.tabs[i].header_osmode_sync.is_none());
    app.adopt_header_sysvars(i);
    assert_eq!(app.tabs[i].header_osmode_sync,
        Some((app.tabs[i].document_generation, 9, 9)));
    app.tabs[i].note_drawing_cleared();
    assert!(app.tabs[i].header_osmode_sync.is_none());
}

#[test]
fn another_tabs_running_snaps_do_not_change_the_original_header_or_pair() {
    let mut app = loaded(0);
    let original = app.active_tab;
    let pair = app.tabs[original].header_osmode_sync;
    app.tabs.push(crate::app::tab_document::DocumentTab::new_drawing(99));
    app.active_tab = app.tabs.len() - 1;
    let current = app.active_tab;
    app.tabs[current].scene.session.document.header.object_snap_mode = 8;
    app.adopt_header_sysvars(current);
    app.stamp_header_sysvars(original);
    assert_eq!(app.tabs[original].scene.session.document.header.object_snap_mode, 0);
    assert_eq!(app.tabs[original].header_osmode_sync, pair);
}
