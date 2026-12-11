use ocs_electrical_project::{db,Manifest,Repository};
use std::{future::Future,pin::pin,task::{Context,Poll,Waker}};
fn run<F:Future>(future:F)->F::Output{let mut future=pin!(future);let mut cx=Context::from_waker(Waker::noop());match future.as_mut().poll(&mut cx){Poll::Ready(value)=>value,Poll::Pending=>panic!("native repository must not require a browser executor")}}
fn repo(dir:&std::path::Path)->Repository{Repository::new(dir.join("plant.ocep").to_string_lossy().into_owned()).unwrap()}

#[test]
fn missing_permanent_is_never_recreated_and_owner_is_checked(){
 let dir=tempfile::tempdir().unwrap();let manifest=Manifest::new("Plant".into()).unwrap();let logical=manifest.logical.clone();
 let session=run(repo(dir.path()).create(manifest)).unwrap();drop(session);
 std::fs::rename(dir.path().join(&logical),dir.path().join("retained.db")).unwrap();
 assert!(run(repo(dir.path()).open()).unwrap_err().contains("not recreated"));assert!(!dir.path().join(&logical).exists());
 db::SqliteLogicalStore::create(dir.path().join(&logical),&db::Guid::from_u128(987)).unwrap().close().unwrap();
 assert!(run(repo(dir.path()).open()).unwrap_err().contains("another project"));
}
#[test]
fn project_lease_and_manifest_revision_protect_edits(){
 let dir=tempfile::tempdir().unwrap();let mut session=run(repo(dir.path()).create(Manifest::new("Plant".into()).unwrap())).unwrap();
 assert!(run(repo(dir.path()).open()).unwrap_err().contains("in use"));
 let mut next=session.manifest.clone();next.name="Updated".into();run(session.save_manifest(next)).unwrap();
 assert_eq!(session.manifest.revision,1);assert!(session.tasks.iter().all(|t|t.state==db::TaskState::Done));drop(session);
 let session=run(repo(dir.path()).open()).unwrap();assert_eq!(session.manifest.name,"Updated");
}

#[test]
fn project_lock_is_removed_only_when_the_last_session_owner_leaves() {
 let dir=tempfile::tempdir().unwrap();
 let repository=repo(dir.path());
 let lock=std::path::PathBuf::from(format!("{}.lock",repository.manifest));
 let session=run(repository.clone().create(Manifest::new("Lock".into()).unwrap())).unwrap();
 let worker=session.clone();
 assert!(lock.exists());
 run(session.close()).unwrap();drop(session);
 assert!(lock.exists(),"uma tarefa ainda detém a sessão");
 assert!(run(repository.clone().open()).is_err());
 drop(worker);
 assert!(!lock.exists(),"o último dono deve remover o arquivo da trava");
 let reopened=run(repository.open()).unwrap();
 drop(reopened);
 assert!(!lock.exists());
}
#[test]
fn interrupted_manifest_edit_is_explicit_and_idempotent(){
 let dir=tempfile::tempdir().unwrap();let mut session=run(repo(dir.path()).create(Manifest::new("Before".into()).unwrap())).unwrap();
 let mut after=session.manifest.clone();after.name="Recovered".into();after.revision=1;
 let task=db::PendingTask{op_id:db::Guid::from_u128(54),kind:"manifest".into(),state:db::TaskState::Pending,objects:vec![],expected_revisions:Default::default(),payload:serde_json::json!({"before":session.manifest_hash,"after":after}).to_string()};
 run(session.apply(vec![db::LogicalOp::PutTask(task.clone())])).unwrap();drop(session);
 let mut session=run(repo(dir.path()).open()).unwrap();assert_eq!(session.manifest.name,"Before");
 run(session.recover_manifest(&task.op_id)).unwrap();run(session.recover_manifest(&task.op_id)).unwrap();assert_eq!(session.manifest.name,"Recovered");
}
#[test]
fn index_rebuild_and_zip_restore_preserve_unplaced_functions_and_tasks(){
 let dir=tempfile::tempdir().unwrap();let restore=tempfile::tempdir().unwrap();let copy=tempfile::tempdir().unwrap();
 let mut session=run(repo(dir.path()).create(Manifest::new("Permanent".into()).unwrap())).unwrap();let id=db::Guid::from_u128(55);
 let function=db::Function{guid:id.clone(),device:None,definition:"relay".into(),role:db::FunctionRole::Standalone,placement:db::Placement::Unplaced,properties:Default::default()};
 let task=db::PendingTask{op_id:db::Guid::from_u128(56),kind:"future_drawing_update".into(),state:db::TaskState::Pending,objects:vec![id.clone()],expected_revisions:Default::default(),payload:"preserved task payload".into()};
 run(session.apply(vec![db::LogicalOp::PutFunction(function),db::LogicalOp::PutTask(task.clone())])).unwrap();
 run(session.rebuild(vec![])).unwrap();let bytes=run(session.package()).unwrap();
 let back=run(repo(restore.path()).restore(&bytes)).unwrap();assert_eq!(back.manifest.id,session.manifest.id);
 let functions=run(back.repo.logical(&back.manifest,serde_json::json!({"op":"functions"}))).unwrap();assert_eq!(functions[0]["guid"],serde_json::json!(id));
 assert!(back.tasks.contains(&task));
 let copied=run(repo(copy.path()).copy_independent(&bytes,"Independent".into())).unwrap();assert_ne!(copied.manifest.id,session.manifest.id);assert!(copied.tasks.contains(&task));let copied_functions=run(copied.repo.logical(&copied.manifest,serde_json::json!({"op":"functions"}))).unwrap();assert_eq!(copied_functions[0]["guid"],serde_json::json!(id));
}
#[test]
fn unicode_wdp_preserves_prefixes_and_drawing_assignments(){
 let text="*[1]Painel elétrico\r\n?[12]valor\r\n+[1]símbolos\r\n=Potência\r\n==Entrada\r\n=====SUB=Geral\r\n===Primeira folha\r\n====REF\r\nfolhas\\um.dwg\r\n===Segunda\r\nfolhas\\dois.dwg\r\n";
 let bytes=[vec![255,254],text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
 let project=ocs_electrical_project::wdp::parse("Teste".into(),&bytes).unwrap();
 assert_eq!(project.sheets[0].description,"Primeira folha");assert_eq!(project.sheets[1].description,"Segunda");
 assert_eq!(project.sheets[0].section,"Potência");assert_eq!(project.sheets[0].subsection,"Entrada");assert_eq!(project.sheets[0].folder,"Geral");
 let (bytes,warning)=ocs_electrical_project::wdp::export(&project).unwrap();assert!(!warning.is_empty());let back=ocs_electrical_project::wdp::parse("Teste".into(),&bytes).unwrap();
 assert_eq!(back.sheets[0].description,project.sheets[0].description);assert_eq!(back.defaults,project.defaults);
}
#[test]
fn package_and_manifest_reject_traversal_and_database_aliases(){
 let mut manifest=Manifest::new("Unsafe".into()).unwrap();manifest.logical="../outside.db".into();assert!(manifest.validate().is_err());
 let files=std::collections::BTreeMap::from([("../outside".into(),vec![1])]);assert!(ocs_electrical_project::package::encode(&files).is_err());
}

#[test]
fn manifest_cannot_redirect_tasks_into_another_projects_database(){
 let dir=tempfile::tempdir().unwrap();let mut session=run(repo(dir.path()).create(Manifest::new("A".into()).unwrap())).unwrap();
 let other=Manifest::new("B".into()).unwrap();let other_repo=Repository::new(dir.path().join("other.ocep").to_string_lossy().into_owned()).unwrap();let other=run(other_repo.create(other)).unwrap();
 let before=std::fs::read(dir.path().join(&other.manifest.logical)).unwrap();let revision=session.manifest.revision;
 let mut next=session.manifest.clone();next.logical=other.manifest.logical.clone();assert!(run(session.save_manifest(next)).unwrap_err().contains("paths cannot change"));
 assert_eq!(session.manifest.revision,revision);assert_eq!(std::fs::read(dir.path().join(&other.manifest.logical)).unwrap(),before);assert!(session.tasks.is_empty());
}

#[test]
fn twenty_sheet_task_recovers_partial_publish_and_replays_idempotently(){
 use ocs_electrical_project::{guid,Sheet,updates::{Update,FileChange}};
 let dir=tempfile::tempdir().unwrap();let mut manifest=Manifest::new("Twenty".into()).unwrap();
 for number in 1..=20 {let id=guid().unwrap();manifest.sheets.push(Sheet{id:id.clone(),path:format!("sheets/{id}.dwg"),number:number.to_string(),drawing:String::new(),description:String::new(),folder:String::new(),section:String::new(),subsection:String::new(),overrides:Default::default()});}
 let mut session=run(repo(dir.path()).create(manifest)).unwrap();let mut files=vec![];
 for sheet in &session.manifest.sheets {let before=format!("before {}",sheet.number).into_bytes();let after=format!("after {}",sheet.number).into_bytes();run(session.repo.write(&sheet.path,&before,None,true)).unwrap();files.push(FileChange{sheet:sheet.id.clone(),path:sheet.path.clone(),before,after});}
 let update=Update{files,forward:vec![db::LogicalOp::SetProperty{key:"phase".into(),value:Some("after".into())}],reverse:vec![db::LogicalOp::SetProperty{key:"phase".into(),value:None}]};
 let id=run(session.queue_update("test_multisheet",update.clone())).unwrap();
 // Simula uma interrupção depois do primeiro arquivo, antes de concluir o SQLite.
 run(session.repo.write(&update.files[0].path,&update.files[0].after,None,false)).unwrap();drop(session);
 let mut session=run(repo(dir.path()).open()).unwrap();run(session.recover_update(&id)).unwrap();run(session.recover_update(&id)).unwrap();
 for file in &update.files {assert_eq!(run(session.repo.read(&file.path)).unwrap(),file.after);}
 assert!(session.tasks.iter().any(|t|t.op_id==id&&t.state==db::TaskState::Done));
 let undo=run(session.queue_update("test_undo",update.reversed())).unwrap();run(session.recover_update(&undo)).unwrap();for file in &update.files{assert_eq!(run(session.repo.read(&file.path)).unwrap(),file.before);}
}

#[test]
fn update_conflict_preserves_every_drawing_and_pending_task(){
 use ocs_electrical_project::{guid,Sheet,updates::{Update,FileChange}};
 let dir=tempfile::tempdir().unwrap();let mut manifest=Manifest::new("Conflict".into()).unwrap();let sheet=Sheet{id:guid().unwrap(),path:"sheet.dwg".into(),number:"1".into(),drawing:String::new(),description:String::new(),folder:String::new(),section:String::new(),subsection:String::new(),overrides:Default::default()};manifest.sheets.push(sheet.clone());let mut session=run(repo(dir.path()).create(manifest)).unwrap();
 run(session.repo.write(&sheet.path,b"before",None,true)).unwrap();let id=run(session.queue_update("conflict",Update{files:vec![FileChange{sheet:sheet.id,path:sheet.path.clone(),before:b"before".to_vec(),after:b"after".to_vec()}],forward:vec![],reverse:vec![]})).unwrap();
 run(session.repo.write(&sheet.path,b"external",None,false)).unwrap();assert!(run(session.recover_update(&id)).is_err());assert_eq!(run(session.repo.read(&sheet.path)).unwrap(),b"external");assert!(session.tasks.iter().any(|t|t.op_id==id&&t.state==db::TaskState::Pending));
}

#[test]
fn restore_acquires_destination_lease_before_publishing_files(){
 let source=tempfile::tempdir().unwrap();let destination=tempfile::tempdir().unwrap();let session=run(repo(source.path()).create(Manifest::new("Source".into()).unwrap())).unwrap();let bytes=run(session.package()).unwrap();let target=repo(destination.path());
 let lock=std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(format!("{}.lock",target.manifest)).unwrap();lock.try_lock().unwrap();assert!(run(target.restore(&bytes)).unwrap_err().contains("in use"));assert!(!destination.path().join(&session.manifest.logical).exists());assert!(!destination.path().join("plant.ocep").exists());
}

#[test]
fn edited_wdp_description_exports_current_lines_in_numeric_order(){
 let mut manifest=ocs_electrical_project::wdp::parse("Unicode".into(),b"*[1]old description\r\n").unwrap();manifest.description=(1..=12).map(|n|format!("Linha {n} \u{e9}")).collect::<Vec<_>>().join("\n");let (bytes,_)=ocs_electrical_project::wdp::export(&manifest).unwrap();let back=ocs_electrical_project::wdp::parse("Unicode".into(),&bytes).unwrap();assert_eq!(back.description,manifest.description);
}

#[test]
fn authored_wdp_example_parses_all_twenty_sheets_descriptions_and_prefixes() {
    let bytes = include_bytes!("../../../docs/electrical/demo/f1-20-sheet-import.wdp");
    assert!(bytes.starts_with(&[0xff, 0xfe]), "fixture UTF-16 LE com BOM");
    let project = ocs_electrical_project::wdp::parse("Exemplo F1".into(), bytes).unwrap();
    assert_eq!(project.description, "Gate F1 — vinte folhas");
    assert_eq!(project.defaults["WDP:*[1]"], project.description);
    assert_eq!(project.defaults["WDP:?[12]"], "valor Unicode çã");
    assert_eq!(project.defaults["WDP:+[1]"], "símbolos");
    assert_eq!(project.folders, ["Comando", "Potência"]);
    assert_eq!(project.sheets.len(), 20);
    for (index, sheet) in project.sheets.iter().enumerate() {
        let number = index + 1;
        let group = if number <= 10 { "Comando" } else { "Potência" };
        assert_eq!(sheet.path, format!("folhas/folha-{number:02}.dwg"));
        assert_eq!(sheet.number, number.to_string());
        assert_eq!(sheet.description, format!("Folha elétrica {number:02}"));
        assert_eq!(sheet.section, "EL");
        assert_eq!(sheet.subsection, group);
        assert_eq!(sheet.folder, group);
    }
    let (exported, _) = ocs_electrical_project::wdp::export(&project).unwrap();
    let reparsed = ocs_electrical_project::wdp::parse(project.name.clone(), &exported).unwrap();
    assert_eq!(reparsed.description, project.description);
    assert_eq!(reparsed.defaults, project.defaults);
    for (before, after) in project.sheets.iter().zip(&reparsed.sheets) {
        assert_eq!((&before.path, &before.description, &before.section, &before.subsection, &before.folder),
                   (&after.path, &after.description, &after.section, &after.subsection, &after.folder));
    }
}
