//! Controles de identidade/tempo de vida de recursos por mensagens públicas e travas reais.
//! Só escritos. Observações Queued/Finished NÃO provam a lacuna física pós-CAS.
use super::*;
use crate::io::edit_lock::{EditLease, EditLeaseError, FileFingerprint};
use crate::ui::messages::SaveMsg;
use iced::futures::StreamExt;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn evidence(app: &OpenCADStudio, label: &str, files: &[&Path], extra: Value) {
    let i = app.active_tab;
    let tab = &app.tabs[i];
    let state = json!({"extra":extra,"tab":tab.id,"generation":tab.document_generation,
        "path":tab.current_path,"dirty":tab.dirty,"matches":app.content_matches_persisted(i),
        "fingerprint":format!("{:?}",tab.disk_fingerprint),"conflict":tab.edit_lock_conflict,
        "lease":tab.edit_lease.as_ref().map(|l|l.lock_path().to_owned()),
        "header":tab.scene.session.document.header,"modal":format!("{:?}",app.active_modal),
        "jobs":app.file_jobs.active_save_jobs,
        "destination_leases":app.pending.pending_save_leases.iter().map(|(id,l)|
            json!({"tab":id,"sidecar":l.lock_path()})).collect::<Vec<_>>(),
        "failure":app.pending.pending_save_failure.as_ref().map(|p|
            json!({"tab":p.tab_id,"path":p.path,"error":p.error})),
        "command_tail":app.command_line.history.iter().rev().take(12)
            .map(|l|l.text.clone()).collect::<Vec<_>>()});
    eprintln!("native-io-identity {label}: {state}");
    if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
        let scope = files.first().and_then(|p|p.parent()).and_then(|p|p.file_name())
            .expect("own scratch parent labels material per fixture");
        let root = PathBuf::from(root).join(scope);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(format!("native-io-{label}.json")),
            serde_json::to_vec_pretty(&state).unwrap()).unwrap();
        for (n, file) in files.iter().enumerate() {
            if file.is_file() {
                std::fs::copy(file, root.join(format!("native-io-{label}-{n}.dwg"))).unwrap();
            }
        }
    }
}

/// Mantém visível uma falha de guarda/preparação, incluindo o payload original do pânico.
/// Sem normalização de cabeçalho, limpeza de flags, construção pendente nem gravador privado.
fn start(app: &mut OpenCADStudio, message: Message, label: &str, files: &[&Path]) -> iced::Task<Message> {
    evidence(app, &format!("{label}-update-before"), files, json!({"message":format!("{message:?}")}));
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(||app.update(message))) {
        Ok(task) => {
            evidence(app, &format!("{label}-update-return"), files, json!({}));
            task
        }
        Err(payload) => {
            evidence(app, &format!("{label}-update-panic"), files, json!({"target":"update guard/precondition; Task not returned"}));
            std::panic::resume_unwind(payload)
        }
    }
}

fn step(app: &mut OpenCADStudio, message: Message, label: &str, files: &[&Path]) {
    evidence(app, &format!("{label}-before"), files, json!({"message":format!("{message:?}")}));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let task = start(app,message,label,files);
        app.drive_headless_task(task).expect("complete public Task outputs");
    }));
    evidence(app, &format!("{label}-after"), files, json!({"panicked":result.is_err()}));
    if let Err(payload) = result { std::panic::resume_unwind(payload); }
}

fn draw(app: &mut OpenCADStudio, y: i32, files: &[&Path]) {
    for (n, text) in ["LINE".into(), format!("0,{y}"), format!("10,{y}"), String::new()]
        .into_iter().enumerate()
    {
        step(app, Message::CommandInput(text), &format!("draw-{y}-{n}-text"), files);
        step(app, Message::CommandLine(CommandLineMsg::Submit), &format!("draw-{y}-{n}-enter"), files);
    }
}

fn geometry(document: &document::Document) -> Vec<(f64, f64, f64, f64)> {
    let mut values: Vec<_> = document.entities().filter_map(|e| match e {
        EntityType::Line(l) => Some((l.start.x,l.start.y,l.end.x,l.end.y)), _ => None,
    }).collect();
    values.sort_by(|a,b|a.1.total_cmp(&b.1));
    values
}

struct Fixture {
    app: OpenCADStudio,
    b: PathBuf,
    d: PathBuf,
    _scratch: tempfile::TempDir,
}

fn fixture(block_b: bool) -> (Fixture, Option<EditLease>) {
    let scratch = tempfile::tempdir().unwrap();
    let b = scratch.path().join("b.dwg");
    let d = scratch.path().join("d.dwg");
    let mut source = document::Document::new();
    source.add_entity(EntityType::Line(Line::from_points(
        Vector3::new(0.0,0.0,0.0),Vector3::new(10.0,0.0,0.0)))).unwrap();
    // O IO público cria só a entrada da fixture, não o gravador de Salvar em teste.
    crate::io::save(&source,&b).unwrap();
    crate::io::save(&source,&d).unwrap();
    let foreign_b = block_b.then(||EditLease::acquire(&b).expect("real editor B"));
    let mut app = listen(false);
    // Isola o IO legítimo de recuperação; não desativa o salvamento automático nem limpa tarefas.
    app.prefs.save_file_path = scratch.path().join("recovery").to_string_lossy().into_owned();
    // Contexto de GUI nativa usado pelos testes existentes de Salvar Como; sem flag de integridade/pendência.
    let (reply,task) = app.control_request(json!({"protocol":1,"op":"open","path":b,
        "client_id":"native-io-fixture","request_id":"open-b"}));
    evidence(&app,"open-b-reply",&[&b,&d],reply.clone());
    assert_ne!(reply["ok"],false,"public open rejected: {reply}");
    app.drive_headless_task(task).expect("public Control open Task");
    // A abertura roda sem interface; instala o contexto de GUI só para os salvamentos seguintes pela GUI.
    app.windows.main_window = Some(iced::window::Id::unique());
    evidence(&app,"open-b-complete",&[&b,&d],reply);
    let tab = &app.tabs[app.active_tab];
    assert_eq!(tab.current_path.as_deref(),Some(b.as_path()),"open precondition");
    assert!(tab.disk_fingerprint.is_some(),"read/adopted B fingerprint");
    assert_eq!(tab.edit_lock_conflict,block_b,"real lock-conflict precondition");
    assert_eq!(tab.edit_lease.is_none(),block_b,"B authority precondition");
    assert!(!tab.dirty,"opened fixture must start clean");
    (Fixture{app,b,d,_scratch:scratch},foreign_b)
}

fn request_save_as(f: &mut Fixture) {
    let paths = [&*f.b,&*f.d];
    step(&mut f.app,Message::Save(SaveMsg::As),"save-as-open",&paths);
    assert_eq!(f.app.active_modal,Some(crate::app::ModalKind::SaveDialog),"SaveAs precondition");
    step(&mut f.app,Message::Save(SaveMsg::DialogFormatChanged("DWG 2018".into())),"save-as-format",&paths);
    step(&mut f.app,Message::Save(SaveMsg::DialogPathPicked(Some(f.d.clone()))),"save-as-picked",&paths);
    assert_eq!(f.app.active_modal,Some(crate::app::ModalKind::FileInUse),"actual D lock conflict");
    assert_eq!(f.app.pending.pending_save_failure.as_ref().expect("real failure").path,f.d);
    assert!(f.app.file_jobs.active_save_jobs.is_empty(),"no writer accepted on Locked");
}

fn retry_d(f: &mut Fixture, conflict_b: bool, expected_b: Option<FileFingerprint>) {
    evidence(&f.app,"retry-d-before",&[&f.b,&f.d],json!({}));
    let reply = Message::Save(SaveMsg::FileInUseRetry(f.app.native_save_callback_id(crate::app::ModalKind::FileInUse)));
    let task = start(&mut f.app,reply,"retry-d",&[&f.b,&f.d]);
    let tab = &f.app.tabs[f.app.active_tab];
    assert_eq!(tab.current_path.as_deref(),Some(f.b.as_path()),"no adoption before Finished");
    assert_eq!(tab.disk_fingerprint,expected_b,"RetryD cannot rebase B");
    assert_eq!(tab.edit_lock_conflict,conflict_b,"RetryD cannot certify B");
    if let Some(lease) = &tab.edit_lease { lease.validate_io_destination(&f.b).unwrap(); }
    else { assert!(conflict_b,"only genuine blocked B has no lease"); }
    assert!(f.app.file_jobs.active_save_jobs.contains_key(&tab.id),"real D job accepted");
    f.app.pending.pending_save_leases.get(&tab.id).expect("destination D owner")
        .validate_io_destination(&f.d).unwrap();
    evidence(&f.app,"retry-d-queued",&[&f.b,&f.d],json!({}));
    f.app.drive_headless_task(task).expect("real RetryD Work/completion");
    evidence(&f.app,"retry-d-finished",&[&f.b,&f.d],json!({}));
    let tab = &f.app.tabs[f.app.active_tab];
    assert_eq!(tab.current_path.as_deref(),Some(f.d.as_path()));
    tab.edit_lease.as_ref().expect("D adopted only after success")
        .validate_io_destination(&f.d).unwrap();
    assert!(!tab.dirty);
    assert!(f.app.content_matches_persisted(f.app.active_tab));
    assert_eq!(geometry(&crate::io::load_file(&f.d).unwrap()),geometry(&tab.scene.session.document));
}

#[test]
fn retry_save_as_d_from_blocked_b_keeps_b_authority_until_d_is_confirmed() {
    let (mut f,foreign_b) = fixture(true);
    let foreign_d = EditLease::acquire(&f.d).unwrap();
    let before_b = std::fs::read(&f.b).unwrap();
    draw(&mut f.app,5,&[&f.b,&f.d]);
    let expected_b = f.app.tabs[f.app.active_tab].disk_fingerprint.clone();
    request_save_as(&mut f);
    drop(foreign_d);
    retry_d(&mut f,true,expected_b);
    assert_eq!(std::fs::read(&f.b).unwrap(),before_b);
    assert!(matches!(EditLease::acquire(&f.b),Err(EditLeaseError::Locked(_))),"foreign B still owns B");
    drop(foreign_b);
}

#[test]
fn retry_save_as_d_with_an_existing_b_lease_does_not_self_conflict_or_retarget_b() {
    let (mut f,foreign_b) = fixture(false);
    assert!(foreign_b.is_none());
    let foreign_d = EditLease::acquire(&f.d).unwrap();
    let before_b = std::fs::read(&f.b).unwrap();
    draw(&mut f.app,5,&[&f.b,&f.d]);
    let expected_b = f.app.tabs[f.app.active_tab].disk_fingerprint.clone();
    request_save_as(&mut f);
    drop(foreign_d);
    retry_d(&mut f,false,expected_b);
    assert_eq!(std::fs::read(&f.b).unwrap(),before_b);
    let released_b = EditLease::acquire(&f.b).expect("old B released after eligible adoption D");
    drop(released_b);
}

#[test]
fn cancel_locked_save_as_d_preserves_blocked_b_and_does_not_leave_a_destination_lease() {
    let (mut f,foreign_b) = fixture(true);
    let foreign_d = EditLease::acquire(&f.d).unwrap();
    let before_b = std::fs::read(&f.b).unwrap();
    let before_d = std::fs::read(&f.d).unwrap();
    draw(&mut f.app,5,&[&f.b,&f.d]);
    let expected_b = f.app.tabs[f.app.active_tab].disk_fingerprint.clone();
    request_save_as(&mut f);
    let reply = Message::Save(SaveMsg::FileInUseRetry(f.app.native_save_callback_id(crate::app::ModalKind::FileInUse)));
    step(&mut f.app,reply,"retry-d-still-locked",&[&f.b,&f.d]);
    assert_eq!(f.app.active_modal,Some(crate::app::ModalKind::FileInUse));
    let reply = Message::Save(SaveMsg::FileInUseCancel(f.app.native_save_callback_id(crate::app::ModalKind::FileInUse)));
    step(&mut f.app,reply,"cancel-d",&[&f.b,&f.d]);
    let tab = &f.app.tabs[f.app.active_tab];
    assert_eq!(tab.current_path.as_deref(),Some(f.b.as_path()));
    assert_eq!(tab.disk_fingerprint,expected_b);
    assert!(tab.edit_lock_conflict && tab.edit_lease.is_none() && tab.dirty);
    assert!(f.app.pending.pending_save_failure.is_none());
    assert!(f.app.pending.pending_save_leases.is_empty());
    assert_eq!(std::fs::read(&f.b).unwrap(),before_b);
    assert_eq!(std::fs::read(&f.d).unwrap(),before_d);
    drop(foreign_d);
    let released_d = EditLease::acquire(&f.d).expect("CancelD left no adopted D in tabB");
    drop(released_d);
    drop(foreign_b);
    // A mesma cadeia original continua até um SaveB legítimo do arquivo atual.
    step(&mut f.app,Message::Save(SaveMsg::File),"save-b-needs-own-retry",&[&f.b]);
    assert_eq!(f.app.active_modal,Some(crate::app::ModalKind::FileInUse));
    let reply = Message::Save(SaveMsg::FileInUseRetry(f.app.native_save_callback_id(crate::app::ModalKind::FileInUse)));
    step(&mut f.app,reply,"save-b-own-retry",&[&f.b]);
    let tab = &f.app.tabs[f.app.active_tab];
    tab.edit_lease.as_ref().unwrap().validate_io_destination(&f.b).unwrap();
    assert!(!tab.dirty);
    assert_eq!(geometry(&crate::io::load_file(&f.b).unwrap()),geometry(&tab.scene.session.document));
}

#[test]
fn retry_current_b_after_external_e_keeps_the_adopted_expected_b_and_refuses_publication() {
    let (mut f,foreign_b) = fixture(true);
    draw(&mut f.app,5,&[&f.b]);
    let expected_b = f.app.tabs[f.app.active_tab].disk_fingerprint.clone();
    step(&mut f.app,Message::Save(SaveMsg::File),"save-b-blocked",&[&f.b]);
    assert_eq!(f.app.active_modal,Some(crate::app::ModalKind::FileInUse));
    drop(foreign_b);
    let mut external = crate::io::load_file(&f.b).unwrap();
    external.add_entity(EntityType::Line(Line::from_points(
        Vector3::new(0.0,90.0,0.0),Vector3::new(10.0,90.0,0.0)))).unwrap();
    crate::io::save(&external,&f.b).unwrap();
    let bytes_e = std::fs::read(&f.b).unwrap();
    let resident = geometry(&f.app.tabs[f.app.active_tab].scene.session.document);
    let reply = Message::Save(SaveMsg::FileInUseRetry(f.app.native_save_callback_id(crate::app::ModalKind::FileInUse)));
    let task = start(&mut f.app,reply,"retry-b-external-e",&[&f.b]);
    assert_eq!(f.app.tabs[f.app.active_tab].disk_fingerprint,expected_b,"lock acquisition is not adoption E");
    f.app.drive_headless_task(task).unwrap();
    evidence(&f.app,"retry-b-external-e",&[&f.b],json!({}));
    assert_eq!(std::fs::read(&f.b).unwrap(),bytes_e);
    assert_eq!(geometry(&f.app.tabs[f.app.active_tab].scene.session.document),resident);
    assert!(f.app.tabs[f.app.active_tab].dirty);
    assert_eq!(f.app.tabs[f.app.active_tab].disk_fingerprint,expected_b);
    assert!(f.app.pending.pending_external_change.is_some(),"real expectedB versus E CAS refusal");
}

#[test]
fn queued_public_save_owns_the_sidecar_after_its_editor_is_dropped() {
    let (mut f,foreign_b) = fixture(false);
    assert!(foreign_b.is_none());
    draw(&mut f.app,5,&[&f.b]);
    let sidecar = f.app.tabs[f.app.active_tab].edit_lease.as_ref().unwrap().lock_path().to_owned();
    let before_b = std::fs::read(&f.b).unwrap();
    let task = start(&mut f.app,Message::Save(SaveMsg::File),"queued-save-b",&[&f.b]);
    evidence(&f.app,"queued-before-editor-drop",&[&f.b],json!({"sidecar":sidecar}));
    assert!(f.app.file_jobs.active_save_jobs.contains_key(&f.app.tabs[f.app.active_tab].id));
    // A Task pública não consultada é dona do Work; nada afirma que o IO começou.
    drop(f.app);
    let probe = std::fs::OpenOptions::new().read(true).write(true).open(&sidecar).unwrap();
    assert!(matches!(probe.try_lock(),Err(std::fs::TryLockError::WouldBlock)),
        "probe the SAME sidecar; queued drawing FD alone is not this oracle");
    assert_eq!(std::fs::read(&f.b).unwrap(),before_b);
    drop(probe);
    drop(task);
    assert!(!sidecar.exists(),"last queued Work owner released without spawning IO");
    let released_b = EditLease::acquire(&f.b).unwrap();
    drop(released_b);
}

#[test]
fn held_public_finished_does_not_claim_to_retain_a_physical_io_exclusion() {
    let (mut f,foreign_b) = fixture(false);
    assert!(foreign_b.is_none());
    draw(&mut f.app,5,&[&f.b]);
    let resident = geometry(&f.app.tabs[f.app.active_tab].scene.session.document);
    let task = start(&mut f.app,Message::Save(SaveMsg::File),"held-save-b",&[&f.b]);
    let mut streams = Vec::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) { streams.push(stream); }
    let completion = 'outputs: loop {
        let Some(stream) = streams.last_mut() else { panic!("public Save ended before Finished"); };
        match iced::futures::executor::block_on(stream.next()) {
            Some(iced_runtime::Action::Output(message)) => {
                evidence(&f.app,"finished-public-output",&[&f.b],json!({"output":format!("{message:?}")}));
                if matches!(&message,Message::Save(SaveMsg::Finished(_))) { break 'outputs message; }
                if let Some(next) = iced_runtime::task::into_stream(f.app.update(message)) { streams.push(next); }
            }
            Some(iced_runtime::Action::Widget(_)) | Some(iced_runtime::Action::Tick)
            | Some(iced_runtime::Action::Reload)
            | Some(iced_runtime::Action::Window(iced_runtime::window::Action::GainFocus(_))) => {}
            Some(action) => panic!("real GUI runtime required before Finished: {action:?}"),
            None => { streams.pop(); }
        }
    };
    let Message::Save(SaveMsg::Finished(outcome)) = &completion else { unreachable!() };
    assert!(outcome.result.is_ok(),"publication precondition: {:?}",outcome.result);
    assert_eq!(geometry(&crate::io::load_file(&f.b).unwrap()),resident);
    evidence(&f.app,"finished-held",&[&f.b],json!({"job":outcome.job_id}));
    drop(streams);
    drop(f.app);
    let next_editor = EditLease::acquire(&f.b).expect("Finished is not the physical IO guard");
    drop(next_editor);
    drop(completion); // a mensagem retida nunca forneceu adoção nem tempo de vida de trava.
}

// Os controles de verificação prévia da entrada final abaixo são acréscimos. Os seis testes de recurso
// acima e seus auxiliares são preservados, incluindo suas asserções originais.
fn alias_records(doc: &document::Document) -> Value {
    json!({"entities":doc.entities().collect::<Vec<_>>(),"objects":doc.objects,
        "block_records":doc.block_records,"classes":doc.classes,"layers":doc.layers,
        "line_types":doc.line_types,"text_styles":doc.text_styles,"dim_styles":doc.dim_styles,
        "app_ids":doc.app_ids,"views":doc.views,"vports":doc.vports,"ucss":doc.ucss,
        "file_dependencies":doc.file_dependencies})
}

fn alias_authority(app: &OpenCADStudio) -> Value {
    let tab = &app.tabs[app.active_tab];
    json!({"id":tab.id,"generation":tab.document_generation,"path":tab.current_path,
        "dirty":tab.dirty,"matches":app.content_matches_persisted(app.active_tab),
        "baseline":format!("{:?}",tab.disk_fingerprint),"conflict":tab.edit_lock_conflict,
        "lease":tab.edit_lease.as_ref().map(|l|l.lock_path()),
        "header":tab.scene.session.document.header,"records":alias_records(&tab.scene.session.document),
        "undo":tab.history.undo_stack.len(),"redo":tab.history.redo_stack.len(),
        "captures":tab.saved_content.native_saves.len(),"jobs":app.file_jobs.active_save_jobs,
        "destination_owners":app.pending.pending_save_leases.len(),
        "pending_close":format!("{:?}",app.pending.pending_close)})
}

fn alias_identity(metadata: &std::fs::Metadata) -> Value {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        json!({"dev":metadata.dev(),"inode":metadata.ino(),"len":metadata.len(),
            "link":metadata.file_type().is_symlink(),"directory":metadata.is_dir()})
    }
    #[cfg(not(unix))]
    { json!({"len":metadata.len(),"link":metadata.file_type().is_symlink(),
        "directory":metadata.is_dir(),"native_file_id":"not captured by this fixture"}) }
}

fn alias_entry(path: &Path) -> Value {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let entry = std::fs::symlink_metadata(path);
    let mut target = Value::Null;
    if let Ok(mut file) = std::fs::File::open(path) {
        let metadata = file.metadata().unwrap();
        if metadata.is_file() {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            let sha: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
            let readback = crate::io::load_bytes("entry.dwg",bytes);
            target = json!({"fd":alias_identity(&metadata),"sha256":sha,
                "fd_still_matches_path":format!("{:?}",crate::io::edit_lock::path_matches_file(path,&file)),
                "material":readback.as_ref().ok().map(|d|json!({"header":d.header,"records":alias_records(d)})),
                "decode_error":readback.as_ref().err().map(|e|e.to_string())});
        }
    }
    json!({"path":path,"lstat":entry.as_ref().ok().map(alias_identity),
        "lstat_error":entry.as_ref().err().map(|e|e.to_string()),
        "read_link":std::fs::read_link(path).ok(),"target":target})
}

fn alias_observe(app: &OpenCADStudio,label: &str,files: &[&Path],extra: Value) {
    evidence(app,label,files,json!({"observation":extra,"authority":alias_authority(app),
        "entries":files.iter().map(|p|alias_entry(p)).collect::<Vec<_>>()}));
}

#[cfg(unix)]
fn alias_file(target: &Path,link: &Path) { std::os::unix::fs::symlink(target,link).unwrap(); }
#[cfg(target_os = "windows")]
fn alias_file(target: &Path,link: &Path) {
    std::os::windows::fs::symlink_file(target,link)
        .expect("fixture requires Windows permission to create its own symlink");
}
#[cfg(unix)]
fn alias_directory(target: &Path,link: &Path) { std::os::unix::fs::symlink(target,link).unwrap(); }
#[cfg(target_os = "windows")]
fn alias_directory(target: &Path,link: &Path) {
    std::os::windows::fs::symlink_dir(target,link)
        .expect("fixture requires Windows permission to create its own directory symlink");
}

fn alias_headless_fixture() -> Fixture {
    let (Fixture{app,b,d,_scratch},foreign_b) = fixture(false);
    assert!(foreign_b.is_none());
    drop(app); // Libera o editor GUI real antes que um novo editor sem interface abra B.
    let mut app = listen(false);
    assert!(app.windows.main_window.is_none(),"genuine headless Control fixture");
    app.prefs.save_file_path = _scratch.path().join("headless-recovery").to_string_lossy().into_owned();
    let (reply,task) = app.control_request(json!({"protocol":1,"op":"open","path":b,
        "client_id":"alias-headless-fixture","request_id":"open-b"}));
    alias_observe(&app,"headless-open-reply",&[&b,&d],reply.clone());
    app.drive_headless_task(task).expect("headless Control open outputs");
    assert_eq!(app.tabs[app.active_tab].current_path.as_deref(),Some(b.as_path()),"open precondition: {reply}");
    Fixture{app,b,d,_scratch}
}

fn alias_control_save(app: &mut OpenCADStudio,path: &Path,files: &[&Path]) -> Value {
    let tab = &app.tabs[app.active_tab];
    let request = json!({"protocol":1,"op":"save","path":path,"overwrite":true,
        "document_id":tab.id,"revision":tab.edit_revision,"active_only":true,
        "client_id":"alias-headless-fixture","request_id":"save-chosen-d"});
    alias_observe(app,"control-save-before",files,request.clone());
    let attempted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (reply,task) = app.control_request(request);
        app.drive_headless_task(task).unwrap();
        reply
    }));
    match attempted {
        Ok(reply) => { alias_observe(app,"control-save-after",files,reply.clone()); reply }
        Err(payload) => {
            alias_observe(app,"control-save-panic",files,json!({"reach":"guard/setup before claimed preflight"}));
            std::panic::resume_unwind(payload)
        }
    }
}

fn alias_pick(app: &mut OpenCADStudio,path: &Path,files: &[&Path]) {
    step(app,Message::Save(SaveMsg::As),"alias-save-as-open",files);
    assert_eq!(app.active_modal,Some(crate::app::ModalKind::SaveDialog),"public SaveAs precondition");
    step(app,Message::Save(SaveMsg::DialogFormatChanged("DWG 2018".into())),"alias-save-as-format",files);
    alias_observe(app,"alias-picked-before",files,json!({"chosen":path}));
    step(app,Message::Save(SaveMsg::DialogPathPicked(Some(path.to_owned()))),"alias-picked",files);
    alias_observe(app,"alias-picked-after",files,json!({"chosen":path}));
}

#[cfg(any(unix,target_os = "windows"))]
fn alias_distinct_e(f: &Fixture) -> PathBuf {
    let e = f._scratch.path().join("e.dwg");
    let mut source = crate::io::load_file(&f.d).unwrap();
    source.add_entity(EntityType::Line(Line::from_points(
        Vector3::new(0.0,90.0,0.0),Vector3::new(10.0,90.0,0.0)))).unwrap();
    crate::io::save(&source,&e).unwrap();
    e
}

fn alias_assert_publication(app: &OpenCADStudio,path: &Path) {
    let resident = &app.tabs[app.active_tab].scene.session.document;
    let reopened = crate::io::load_file(path).unwrap();
    // Registros brutos de entidade/objeto/tabela; nunca normalizar pelo codec o lado residente.
    assert_eq!(alias_records(&reopened),alias_records(resident),"published complete records");
    assert!(!app.tabs[app.active_tab].dirty);
    assert!(app.content_matches_persisted(app.active_tab));
}

#[cfg(any(unix,target_os = "windows"))]
#[test]
fn final_alias_gui_save_as_is_refused_by_preflight_before_io_without_touching_b_d_e() {
    for block_b in [false,true] {
        let (mut f,foreign_b) = fixture(block_b);
        draw(&mut f.app,5,&[&f.b]);
        let e = alias_distinct_e(&f);
        std::fs::remove_file(&f.d).unwrap(); alias_file(&e,&f.d);
        let before_b = alias_entry(&f.b); let before_d = alias_entry(&f.d); let before_e = alias_entry(&e);
        let authority = alias_authority(&f.app);
        alias_pick(&mut f.app,&f.d,&[&f.b,&f.d,&e]);
        assert!(f.app.command_line.last_error.as_deref().is_some_and(|s|
            s.contains("Native Save-As destination preflight") && s.contains("Final alias/reparse")),
            "must reach THIS preflight, not another guard/modal; B blocked={block_b}");
        assert_eq!(alias_authority(&f.app),authority);
        assert_eq!(alias_entry(&f.b),before_b);assert_eq!(alias_entry(&f.d),before_d);assert_eq!(alias_entry(&e),before_e);
        drop(foreign_b); // Um ramo genuíno de B sem concessão (lease), nunca um flag limpo.
    }
}

#[cfg(any(unix,target_os = "windows"))]
#[test]
fn final_alias_headless_control_save_as_is_refused_by_the_same_preflight_before_io() {
    let mut f = alias_headless_fixture();
    draw(&mut f.app,5,&[&f.b]);
    let e = alias_distinct_e(&f);
    std::fs::remove_file(&f.d).unwrap(); alias_file(&e,&f.d);
    let authority = alias_authority(&f.app);
    let before = [&f.b,&f.d,&e].map(|p|alias_entry(p));
    let reply = alias_control_save(&mut f.app,&f.d,&[&f.b,&f.d,&e]);
    assert!(reply.to_string().contains("Native Save-As destination preflight")
        && reply.to_string().contains("Final alias/reparse"),"specific synchronous refusal: {reply}");
    assert_eq!(alias_authority(&f.app),authority);
    assert_eq!([&f.b,&f.d,&e].map(|p|alias_entry(p)),before);
}

#[cfg(any(unix,target_os = "windows"))]
#[test]
fn final_alias_control_in_gui_context_reaches_owned_queue_preflight_without_a_picker() {
    let (mut f,foreign_b) = fixture(false);assert!(foreign_b.is_none());
    assert!(f.app.windows.main_window.is_some(),"Control must choose its async GUI branch");
    draw(&mut f.app,5,&[&f.b]);
    let e = alias_distinct_e(&f);
    std::fs::remove_file(&f.d).unwrap();alias_file(&e,&f.d);
    let authority = alias_authority(&f.app);
    let before = [&f.b,&f.d,&e].map(|p|alias_entry(p));
    let reply = alias_control_save(&mut f.app,&f.d,&[&f.b,&f.d,&e]);
    // Este ramo público prepara antes de enfileirar. Se a guarda existente de desfazer/cabeçalho
    // parar antes, preserva esse mesmo pânico; não afirma verificação prévia.
    assert!(f.app.command_line.last_error.as_deref().is_some_and(|s|
        s.contains("Native Save-As destination preflight") && s.contains("Final alias/reparse")),
        "owned queue preflight must be the refusal reached; public reply: {reply}");
    assert_eq!(alias_authority(&f.app),authority);
    assert_eq!([&f.b,&f.d,&e].map(|p|alias_entry(p)),before);
}

#[test]
fn other_destination_new_filename_remains_a_public_save_as_target() {
    let (mut f,foreign_b) = fixture(false);assert!(foreign_b.is_none());
    draw(&mut f.app,5,&[&f.b]);
    std::fs::remove_file(&f.d).unwrap();
    let before_b = std::fs::read(&f.b).unwrap();
    alias_pick(&mut f.app,&f.d,&[&f.b,&f.d]);
    assert!(std::fs::symlink_metadata(&f.d).unwrap().is_file());
    alias_assert_publication(&f.app,&f.d);
    assert_eq!(std::fs::read(&f.b).unwrap(),before_b);
}

#[cfg(any(unix,target_os = "windows"))]
#[test]
fn other_destination_parent_alias_preserves_the_parent_link_and_publishes_its_child() {
    let (mut f,foreign_b) = fixture(false);assert!(foreign_b.is_none());
    draw(&mut f.app,5,&[&f.b]);
    let real = f._scratch.path().join("real-parent");std::fs::create_dir(&real).unwrap();
    let parent = f._scratch.path().join("parent-link");alias_directory(&real,&parent);
    let real_d = real.join("d.dwg");std::fs::copy(&f.d,&real_d).unwrap();
    let logical_d = parent.join("d.dwg");let before_parent = std::fs::read_link(&parent).unwrap();
    let before_b = std::fs::read(&f.b).unwrap();
    alias_pick(&mut f.app,&logical_d,&[&f.b,&logical_d,&real_d]);
    alias_observe(&f.app,"parent-alias-after",&[&f.b,&logical_d,&real_d,&parent],json!({}));
    assert_eq!(std::fs::read_link(&parent).unwrap(),before_parent);
    alias_assert_publication(&f.app,&real_d);
    assert_eq!(std::fs::read(&f.b).unwrap(),before_b);
}

#[cfg(any(unix,target_os = "windows"))]
#[test]
fn current_file_final_alias_keeps_the_canonical_writer_and_the_logical_link() {
    let (mut f,foreign_b) = fixture(false);assert!(foreign_b.is_none());
    draw(&mut f.app,5,&[&f.b]);
    std::fs::remove_file(&f.d).unwrap();alias_file(&f.b,&f.d);
    let before_link = std::fs::read_link(&f.d).unwrap();
    alias_pick(&mut f.app,&f.d,&[&f.b,&f.d]);
    assert_eq!(std::fs::read_link(&f.d).unwrap(),before_link,"current alias must not become a regular entry");
    alias_assert_publication(&f.app,&f.b);
    assert_eq!(std::fs::canonicalize(&f.d).unwrap(),std::fs::canonicalize(&f.b).unwrap());
}

#[test]
fn other_destination_hardlink_is_a_distinct_replace_entry_and_preserves_the_other_name() {
    let (mut f,foreign_b) = fixture(false);assert!(foreign_b.is_none());
    draw(&mut f.app,5,&[&f.b]);
    let e = f._scratch.path().join("hardlink-e.dwg");std::fs::copy(&f.d,&e).unwrap();
    std::fs::remove_file(&f.d).unwrap();std::fs::hard_link(&e,&f.d).unwrap();
    let before_e = alias_entry(&e);let before_b = std::fs::read(&f.b).unwrap();
    alias_pick(&mut f.app,&f.d,&[&f.b,&f.d,&e]);
    assert_eq!(alias_entry(&e),before_e,"rename D must leave E bytes/material/inode alone");
    alias_assert_publication(&f.app,&f.d);
    assert_eq!(std::fs::read(&f.b).unwrap(),before_b);
}

#[cfg(any(unix,target_os = "windows"))]
#[test]
fn dangling_final_alias_is_not_a_new_filename_in_gui_or_headless_control() {
    for headless in [false,true] {
        let mut f = if headless { alias_headless_fixture() } else { fixture(false).0 };
        draw(&mut f.app,5,&[&f.b]);
        let missing = f._scratch.path().join("absent-e.dwg");
        std::fs::remove_file(&f.d).unwrap();alias_file(&missing,&f.d);
        let before = alias_entry(&f.d);let authority = alias_authority(&f.app);
        if headless {
            let reply = alias_control_save(&mut f.app,&f.d,&[&f.b,&f.d]);
            assert!(reply.to_string().contains("Native Save-As destination preflight")
                && reply.to_string().contains("Final alias/reparse"),"dangling preflight: {reply}");
        } else {
            alias_pick(&mut f.app,&f.d,&[&f.b,&f.d]);
            assert!(f.app.command_line.last_error.as_deref().is_some_and(|s|
                s.contains("Native Save-As destination preflight") && s.contains("Final alias/reparse")));
        }
        assert_eq!(alias_entry(&f.d),before);assert!(!missing.exists());
        assert_eq!(alias_authority(&f.app),authority);
    }
}
