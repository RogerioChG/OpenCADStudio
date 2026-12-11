use super::*;
use serde_json::{json, Value};

fn runtime_osmode(app: &OpenCADStudio) -> i32 {
    crate::app::settings::osmode_from_snaps(app.snapper.enabled.iter(), app.snapper.snap_enabled)
}

fn state(app: &OpenCADStudio, id: u64) -> Value {
    let Some((i, tab)) = app.tabs.iter().enumerate().find(|(_, tab)| tab.id == id) else {
        return json!({"id":id,"closed":true});
    };
    json!({"id":id,"index":i,"active":i==app.active_tab,"generation":tab.document_generation,
        "path":tab.current_path,"header":tab.scene.session.document.header,
        "runtime_osmode":runtime_osmode(app),"runtime_ortho":app.drafting_settings.ortho_mode,
        "dirty":tab.dirty,"pair":tab.header_osmode_sync,
        "token":tab.history.checkpoint.current_token(),"pending":tab.history.pending.is_some(),
        "matches":app.content_matches_persisted(i),"undo":tab.history.undo_stack.len(),
        "redo":tab.history.redo_stack.len(),"modal":format!("{:?}",app.active_modal)})
}

fn record(name: &str, trace: &[Value]) {
    eprintln!("{name}: {}", trace.last().unwrap_or(&Value::Null));
    if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
        let root = std::path::PathBuf::from(root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(format!("{name}.json")), serde_json::to_vec_pretty(trace).unwrap()).unwrap();
    }
}

fn archive(name: &str, bytes: &[u8]) {
    if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
        let root = std::path::PathBuf::from(root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(name), bytes).unwrap();
    }
}

fn request(app: &mut OpenCADStudio, mut req: Value, id: &str) -> Value {
    let observed = app.automation_op(r#"{"protocol":1,"op":"state"}"#);
    req["protocol"] = json!(1);
    req["document_id"] = observed["document_id"].clone();
    req["revision"] = observed["revision"].clone();
    req["client_id"] = json!("header-candidate-probe");
    req["request_id"] = json!(id);
    app.automation_op(&req.to_string())
}

fn apply_osmode(app: &mut OpenCADStudio, value: i32) {
    let mut preferences = app.current_settings();
    preferences.osmode = value;
    app.apply_settings(&preferences);
}

#[test]
fn control_osmode_roundtrip_then_preferences_cannot_erase_persistent_zero() {
    let name = "header-control-aba";
    let mut app = OpenCADStudio::new_for_test();
    let created = request(&mut app, json!({"op":"new"}), "header-aba-new");
    assert_eq!(created["ok"], true, "premise: Control new: {created}");
    let i = app.active_tab;
    let id = app.tabs[i].id;
    let mut trace = vec![json!({"stage":"new","reply":created,"state":state(&app,id)})];
    apply_osmode(&mut app, 1);
    let seeded = request(&mut app, json!({"op":"sysvar","set":{"osmode":0}}), "header-aba-seed");
    trace.push(json!({"stage":"seed Control zero","reply":seeded,"state":state(&app,id)}));
    record(name, &trace);
    assert_eq!(seeded["ok"], true, "premise: Control seed: {seeded}");
    app.adopt_header_sysvars(i);
    trace.push(json!({"stage":"adopted","state":state(&app,id)}));
    record(name, &trace);
    assert_eq!(app.tabs[i].scene.session.document.header.object_snap_mode, 0);
    assert_eq!(runtime_osmode(&app), 1, "premise: effective default was adopted");
    assert_eq!(app.tabs[i].header_osmode_sync, Some((app.tabs[i].document_generation,0,1)),
        "premise: pair must come from adoption, never fixture metadata");
    let eight = request(&mut app, json!({"op":"sysvar","set":{"osmode":8}}), "header-aba-eight");
    app.finish_all_pending_history();
    trace.push(json!({"stage":"Control8","reply":eight,"state":state(&app,id)}));
    record(name, &trace);
    assert_eq!(eight["ok"], true, "premise: Control8: {eight}");
    assert_eq!(app.tabs[i].scene.session.document.header.object_snap_mode, 8);
    let eight_token = app.tabs[i].history.checkpoint.current_token();
    let zero = request(&mut app, json!({"op":"sysvar","set":{"osmode":0}}), "header-aba-zero");
    app.finish_all_pending_history();
    trace.push(json!({"stage":"Control0","reply":zero,"state":state(&app,id)}));
    record(name, &trace);
    assert_eq!(zero["ok"], true, "premise: Control0: {zero}");
    assert_eq!(app.tabs[i].scene.session.document.header.object_snap_mode, 0);
    assert_ne!(app.tabs[i].history.checkpoint.current_token(), eight_token,
        "premise: two material Control changes reached distinct history states");
    assert!(app.tabs[i].dirty);
    apply_osmode(&mut app, 4);
    trace.push(json!({"stage":"apply_settings4","state":state(&app,id)}));
    record(name, &trace);
    assert_eq!(runtime_osmode(&app), 4);
    assert_eq!(app.tabs[i].scene.session.document.header.object_snap_mode, 0,
        "premise: preferences did not themselves change persistent zero");
    assert_eq!(app.tabs[i].header_osmode_sync, Some((app.tabs[i].document_generation,0,1)),
        "premise: real producers left the original pair, do not force it back");
    let before = state(&app,id);
    app.stamp_header_sysvars(i);
    trace.push(json!({"stage":"after faithful stamp producer","before":before,"state":state(&app,id)}));
    record(name, &trace);
    assert_eq!(app.tabs[i].scene.session.document.header.object_snap_mode, 0,
        "persistent Control8→0 must survive unrelated application preferences4");
    assert!(app.tabs[i].dirty);
}

fn fixture_file(path: &std::path::Path, ortho: bool, osmode: i32, version: document::DxfVersion, ext: &str) -> Vec<u8> {
    let mut drawing = document::Document::new();
    drawing.header.ortho_mode = ortho;
    drawing.header.object_snap_mode = osmode;
    drawing.add_entity(document::EntityType::Line(document::entities::Line::from_points(
        document::types::Vector3::ZERO, document::types::Vector3::new(10.0,0.0,0.0)))).unwrap();
    let bytes = crate::io::save_to_bytes(&drawing, ext, version).unwrap();
    std::fs::write(path, &bytes).unwrap();
    bytes
}

fn file_header(path: &std::path::Path) -> Value {
    match crate::io::load_file(path) {
        Ok(document) => json!({"ok":true,"header":document.header}),
        Err(error) => json!({"ok":false,"error":error}),
    }
}

#[test]
fn native_public_saveall_cannot_stamp_inactive_a_with_active_b_ortho() {
    let name = "header-native-saveall-ortho";
    let scratch = tempfile::tempdir().unwrap();
    let path_a = scratch.path().join("inactive-a.dwg");
    let path_b = scratch.path().join("active-b.dwg");
    archive("header-native-saveall-a-before.dwg",
        &fixture_file(&path_a, false, 0, document::DxfVersion::AC1032, "dwg"));
    archive("header-native-saveall-b-before.dwg",
        &fixture_file(&path_b, true, 0, document::DxfVersion::AC1032, "dwg"));
    let mut app = OpenCADStudio::new_for_test();
    app.prefs.backup_on_save = false;
    let opened_a = request(&mut app, json!({"op":"open","path":path_a}), "header-ortho-open-a");
    assert_eq!(opened_a["ok"], true, "premise: real openA: {opened_a}");
    let id_a = app.tabs[app.active_tab].id;
    let opened_b = request(&mut app, json!({"op":"open","path":path_b}), "header-ortho-open-b");
    let id_b = app.tabs[app.active_tab].id;
    let mut trace = vec![json!({"stage":"opened","reply":opened_b,
        "a":state(&app,id_a),"b":state(&app,id_b),"file_a":file_header(&path_a),"file_b":file_header(&path_b)})];
    record(name, &trace);
    assert_eq!(opened_b["ok"], true, "premise: real openB: {opened_b}");
    assert_ne!(id_a,id_b,"premise: public open kept A and selected distinct B");
    let a = app.tabs.iter().position(|tab|tab.id==id_a).unwrap();
    let b = app.tabs.iter().position(|tab|tab.id==id_b).unwrap();
    assert_eq!(app.active_tab,b);
    assert!(!app.tabs[a].scene.session.document.header.ortho_mode);
    assert!(app.tabs[b].scene.session.document.header.ortho_mode);
    assert!(app.drafting_settings.ortho_mode);
    let header_a = app.tabs[a].scene.session.document.header.clone();
    let header_b = app.tabs[b].scene.session.document.header.clone();
    trace.push(json!({"stage":"before public SAVEALL","a":state(&app,id_a),"b":state(&app,id_b)}));
    record(name, &trace);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
        request(&mut app,json!({"op":"run","cmd":"SAVEALL"}),"header-ortho-saveall")));
    trace.push(json!({"stage":"after public SAVEALL","guard_panicked":result.is_err(),
        "a_before_header":header_a,"b_before_header":header_b,
        "a":state(&app,id_a),"b":state(&app,id_b),"file_a":file_header(&path_a),"file_b":file_header(&path_b)}));
    record(name, &trace);
    if let Ok(bytes) = std::fs::read(&path_a) {archive("header-native-saveall-a-after.dwg",&bytes);}
    if let Ok(bytes) = std::fs::read(&path_b) {archive("header-native-saveall-b-after.dwg",&bytes);}
    let reply = match result {
        Ok(reply) => reply,
        Err(payload) => std::panic::resume_unwind(payload),
    };
    assert_eq!(reply["ok"],true,"public SAVEALL reply: {reply}");
    assert!(!app.tabs[a].scene.session.document.header.ortho_mode,
        "inactive A must retain its persistent ORTHOMODE0");
    assert!(app.tabs[b].scene.session.document.header.ortho_mode,
        "active B must retain its own ORTHOMODE1");
    assert_eq!(app.tabs[a].scene.session.document.header,header_a,
        "all resident header fields of inactive A remain observable and protected");
    assert_eq!(app.tabs[b].scene.session.document.header,header_b,
        "active B's resident header remains its own image");
    assert!(!crate::io::load_file(&path_a).unwrap().header.ortho_mode,
        "actual A publication must not inherit B's running ortho");
    assert!(crate::io::load_file(&path_b).unwrap().header.ortho_mode);
}

fn ascii_dxf_osmode(bytes: &[u8]) -> i32 {
    let text = std::str::from_utf8(bytes).expect("premise: selected DXF output is ASCII");
    let lines: Vec<_> = text.lines().map(str::trim).collect();
    let groups: Vec<_> = lines.chunks_exact(2).map(|pair|(pair[0],pair[1])).collect();
    let index = groups.iter().position(|(code,value)|*code=="9"&&*value=="$OSMODE")
        .expect("physical DXF header contains $OSMODE");
    assert_eq!(groups[index+1].0,"70","OSMODE has a typed integer group");
    groups[index+1].1.parse().expect("physical OSMODE integer")
}

#[test]
fn physical_osmode_zero_and_nonzero_codec_and_adoption_observation() {
    let name = "header-physical-osmode";
    let scratch = tempfile::tempdir().unwrap();
    let mut trace = Vec::new();
    for (format,ext,version) in [
        ("DXF","dxf",document::DxfVersion::AC1032),
        ("R13","dwg",document::DxfVersion::AC1012),
        ("R14","dwg",document::DxfVersion::AC1014),
    ] {
        for stored in [0,8] {
            let path = scratch.path().join(format!("stored-{format}-{stored}.{ext}"));
            let bytes = fixture_file(&path,false,stored,version,ext);
            archive(&format!("header-physical-{format}-{stored}.{ext}"),&bytes);
            let raw = crate::io::load_file(&path).unwrap();
            trace.push(json!({"stage":"physical codec","format":format,"stored":stored,
                "bytes":bytes.len(),"decoded_header":raw.header,
                "dxf_group70":if ext=="dxf" {Some(ascii_dxf_osmode(&bytes))}else{None}}));
            record(name,&trace);
            if ext=="dxf" {assert_eq!(ascii_dxf_osmode(&bytes),stored);}
            assert_eq!(raw.header.object_snap_mode,stored,
                "physical {format} codec retains zero as well as nonzero");
            let mut app = OpenCADStudio::new_for_test();
            apply_osmode(&mut app,1);
            let runtime_before = runtime_osmode(&app);
            assert_eq!(runtime_before,1,"premise: application default is actually1");
            let opened = request(&mut app,json!({"op":"open","path":path}),
                &format!("physical-{format}-{stored}"));
            let i = app.active_tab;
            let id = app.tabs[i].id;
            let runtime_after = runtime_osmode(&app);
            trace.push(json!({"stage":"real Control open/adoption","format":format,"stored":stored,
                "reply":opened,"runtime_before":runtime_before,"runtime_after":runtime_after,
                "runtime_matches_stored":runtime_after==stored,"zero_adoption_policy_unaccepted":stored==0,
                "state":state(&app,id)}));
            record(name,&trace);
            assert_eq!(opened["ok"],true,"premise: physical open {format}/{stored}: {opened}");
            assert_eq!(app.tabs[i].scene.session.document.header.object_snap_mode,stored);
            if stored!=0 {
                assert_eq!(runtime_after,stored,"nonzero file state must be adopted");
            }
            // O zero está fisicamente presente acima. A fonte de adoção existente
            // mantém de propósito os padrões do app para todo zero do cabeçalho. Registra
            // essa divergência sem aprová-la nem impor em silêncio uma
            // nova política. Um controle de codec verde não é aceitação da adoção de zeros.
        }
    }
}
