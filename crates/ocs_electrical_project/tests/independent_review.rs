use ocs_electrical_project::{db, Manifest, Repository, Session, Sheet, guid, hash};
use ocs_electrical_project::updates::{Update, FileChange};
use serde_json::json;
use std::{future::Future,pin::pin,task::{Context,Poll,Waker},path::Path,collections::BTreeMap};
fn run<F:Future>(f:F)->F::Output {let mut f=pin!(f);let mut c=Context::from_waker(Waker::noop());match f.as_mut().poll(&mut c){Poll::Ready(v)=>v,Poll::Pending=>panic!("unexpected native pending")}}
fn repo(dir:&Path,name:&str)->Repository {Repository::new(dir.join(name).to_string_lossy().into()).unwrap()}
fn make(dir:&Path,count:usize)->Session {
 let mut m=Manifest::new("Independent".into()).unwrap();
 for n in 0..count {m.sheets.push(Sheet{id:guid().unwrap(),path:format!("sheets/{n}.dwg"),number:n.to_string(),drawing:String::new(),description:String::new(),folder:String::new(),section:String::new(),subsection:String::new(),overrides:BTreeMap::new()})}
 let s=run(repo(dir,"plant.ocep").create(m)).unwrap();for sheet in &s.manifest.sheets{run(s.repo.write(&sheet.path,b"before",None,true)).unwrap()}s
}
fn update(s:&Session)->Update {Update{files:s.manifest.sheets.iter().map(|sheet|FileChange{sheet:sheet.id.clone(),path:sheet.path.clone(),before:b"before".to_vec(),after:b"after".to_vec()}).collect(),forward:vec![db::LogicalOp::SetProperty{key:"phase".into(),value:Some("planned".into())}],reverse:vec![db::LogicalOp::SetProperty{key:"phase".into(),value:None}]}}
fn property(s:&Session,key:&str)->serde_json::Value {run(s.repo.logical(&s.manifest,json!({"op":"property","key":key}))).unwrap()}
fn task(s:&Session,id:&db::Guid)->db::PendingTask {serde_json::from_value(run(s.repo.logical(&s.manifest,json!({"op":"task","guid":id}))).unwrap()).unwrap()}

#[test]
fn reject_manifest_and_recovery_redirection_preserves_both_projects() {
 let d=tempfile::tempdir().unwrap();let mut a=make(d.path(),0);let b=run(repo(d.path(),"b.ocep").create(Manifest::new("B".into()).unwrap())).unwrap();
 let before=std::fs::read(&a.repo.manifest).unwrap();let other=std::fs::read(d.path().join(&b.manifest.logical)).unwrap();
 for field in ["logical","index","id"] {
  let mut next=a.manifest.clone();match field{"logical"=>next.logical=b.manifest.logical.clone(),"index"=>next.index=b.manifest.index.clone(),_=>next.id=b.manifest.id.clone()}
  assert!(run(a.save_manifest(next.clone())).is_err());assert_eq!(std::fs::read(&a.repo.manifest).unwrap(),before);assert!(a.tasks.is_empty());
  let id=guid().unwrap();let t=db::PendingTask{op_id:id.clone(),kind:"manifest".into(),state:db::TaskState::Pending,objects:vec![],expected_revisions:Default::default(),payload:json!({"before":hash(&before),"after":next}).to_string()};
  run(a.apply(vec![db::LogicalOp::PutTask(t.clone())])).unwrap();assert!(run(a.recover_manifest(&id)).is_err());assert_eq!(task(&a,&id),t);assert_eq!(std::fs::read(&a.repo.manifest).unwrap(),before);
  run(a.apply(vec![db::LogicalOp::DeleteTask(id)])).unwrap();
 }
 assert_eq!(std::fs::read(d.path().join(&b.manifest.logical)).unwrap(),other);
}

#[test]
fn restore_lease_and_reserved_manifest_dependencies_refuse_before_publish() {
 let source=tempfile::tempdir().unwrap();let s=make(source.path(),1);let archive=run(s.package()).unwrap();let dest=tempfile::tempdir().unwrap();let r=repo(dest.path(),"plant.ocep");
 let lock=std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(format!("{}.lock",r.manifest)).unwrap();lock.try_lock().unwrap();
 assert!(run(r.restore(&archive)).unwrap_err().contains("in use"));assert_eq!(std::fs::read_dir(dest.path()).unwrap().count(),1);
 for name in ["project.ocep","plant.ocep","PROJECT.OCEP","sub/plant.ocep"] {let mut m=s.manifest.clone();m.dependencies.push(name.into());assert!(m.validate().is_err(),"{name}");}
}

#[test]
fn wdp_numeric_descriptions_and_edits_survive_both_utf16_orders() {
 let text=(1..=12).rev().map(|n|format!("*[{n}]Descrição {n}\r\n")).collect::<String>()+"?[12]controle\r\n+[1]símbolos\r\n";
 let expected=(1..=12).map(|n|format!("Descrição {n}")).collect::<Vec<_>>().join("\n");
 for le in [true,false] {let mut bytes=if le{vec![255,254]}else{vec![254,255]};for ch in text.encode_utf16(){bytes.extend(if le{ch.to_le_bytes()}else{ch.to_be_bytes()})}
  let mut m=ocs_electrical_project::wdp::parse("WDP".into(),&bytes).unwrap();assert_eq!(m.description,expected);m.description="Descrição alterada\nSegunda atual".into();let (bytes,_)=ocs_electrical_project::wdp::export(&m).unwrap();let next=ocs_electrical_project::wdp::parse("WDP".into(),&bytes).unwrap();assert_eq!(next.description,m.description);assert_eq!(next.defaults["WDP:?[12]"],"controle");assert_eq!(next.defaults["WDP:+[1]"],"símbolos");
 }
}

#[test]
fn partial_update_conflict_preflight_and_reopen_recovery_preserve_every_state() {
 let d=tempfile::tempdir().unwrap();let mut s=make(d.path(),3);let u=update(&s);let id=run(s.queue_update("reindex",u.clone())).unwrap();
 run(s.repo.write(&u.files[0].path,b"after",None,false)).unwrap();run(s.repo.write(&u.files[1].path,b"external",None,false)).unwrap();drop(s);
 let mut s=run(repo(d.path(),"plant.ocep").open()).unwrap();let before=task(&s,&id);assert!(run(s.recover_update(&id)).is_err());assert_eq!(task(&s,&id),before);assert_eq!(property(&s,"phase"),json!(null));
 for (n,value) in [b"after".as_slice(),b"external".as_slice(),b"before".as_slice()].iter().enumerate(){assert_eq!(run(s.repo.read(&u.files[n].path)).unwrap(),*value)}
 run(s.repo.write(&u.files[1].path,b"before",Some(&hash(b"external")),false)).unwrap();run(s.recover_update(&id)).unwrap();let saved=std::fs::read(d.path().join(&s.manifest.logical)).unwrap();run(s.recover_update(&id)).unwrap();assert_eq!(std::fs::read(d.path().join(&s.manifest.logical)).unwrap(),saved);assert_eq!(property(&s,"phase"),json!("planned"));assert_eq!(task(&s,&id).state,db::TaskState::Done);
}

#[test]
fn recovery_payload_cannot_write_outside_declared_sheet_identity() {
 let d=tempfile::tempdir().unwrap();let mut s=make(d.path(),1);run(s.repo.write("unrelated.dwg",b"keep",None,true)).unwrap();
 for variant in 0..3 {let mut u=update(&s);match variant{0=>u.files[0].path="../escape.dwg".into(),1=>u.files[0].path="unrelated.dwg".into(),_=>u.files[0].sheet=guid().unwrap()};
  assert!(run(s.queue_update("invalid",u.clone())).is_err());let id=guid().unwrap();let t=db::PendingTask{op_id:id.clone(),kind:"forged".into(),state:db::TaskState::Pending,objects:vec![],expected_revisions:Default::default(),payload:serde_json::to_string(&u).unwrap()};run(s.apply(vec![db::LogicalOp::PutTask(t.clone())])).unwrap();assert!(run(s.recover_update(&id)).is_err());assert_eq!(task(&s,&id),t);assert_eq!(run(s.repo.read("unrelated.dwg")).unwrap(),b"keep");assert_eq!(property(&s,"phase"),json!(null));
 }
}

#[test]
fn sql_phase_failure_remains_recoverable_without_duplicate_entities() {
 let d=tempfile::tempdir().unwrap();let mut s=make(d.path(),1);let device=guid().unwrap();let function=guid().unwrap();let mut u=update(&s);
 u.forward.push(db::LogicalOp::PutFunction(db::Function{guid:function.clone(),device:Some(device.clone()),definition:"coil".into(),role:db::FunctionRole::Aux,placement:db::Placement::Unplaced,properties:Default::default()}));
 let id=run(s.queue_update("placement",u.clone())).unwrap();assert!(run(s.recover_update(&id)).is_err());assert_eq!(task(&s,&id).state,db::TaskState::DrawingApplied);assert_eq!(property(&s,"phase"),json!(null));assert_eq!(run(s.repo.read(&u.files[0].path)).unwrap(),b"after");
 run(s.apply(vec![db::LogicalOp::PutDevice(db::Device{guid:device,refdes:"K1".into(),main_function:None,properties:Default::default()})])).unwrap();run(s.recover_update(&id)).unwrap();run(s.recover_update(&id)).unwrap();let functions=run(s.repo.logical(&s.manifest,json!({"op":"functions"}))).unwrap();assert_eq!(functions.as_array().unwrap().len(),1);assert_eq!(functions[0]["guid"],json!(function));
}

#[test]
fn pending_partial_update_survives_zip_restore_and_independent_copy() {
 let d=tempfile::tempdir().unwrap();let dst=tempfile::tempdir().unwrap();let copied=tempfile::tempdir().unwrap();let mut s=make(d.path(),2);let function=guid().unwrap();run(s.apply(vec![db::LogicalOp::PutFunction(db::Function{guid:function.clone(),device:None,definition:"future".into(),role:db::FunctionRole::Standalone,placement:db::Placement::Unplaced,properties:Default::default()})])).unwrap();let u=update(&s);let id=run(s.queue_update("persistent_update",u.clone())).unwrap();run(s.repo.write(&u.files[0].path,b"after",None,false)).unwrap();let original_task=task(&s,&id);let archive=run(s.package()).unwrap();
 let mut restored=run(repo(dst.path(),"plant.ocep").restore(&archive)).unwrap();let mut copy=run(repo(copied.path(),"copy.ocep").copy_independent(&archive,"Copy".into())).unwrap();assert_eq!(restored.manifest.id,s.manifest.id);assert_ne!(copy.manifest.id,s.manifest.id);assert_eq!(task(&restored,&id),original_task);assert_eq!(task(&copy,&id),original_task);
 for session in [&mut restored,&mut copy] {assert_eq!(run(session.repo.logical(&session.manifest,json!({"op":"project_id"}))).unwrap(),json!(session.manifest.id));run(session.recover_update(&id)).unwrap();run(session.recover_update(&id)).unwrap();for f in &u.files{assert_eq!(run(session.repo.read(&f.path)).unwrap(),f.after)}let functions=run(session.repo.logical(&session.manifest,json!({"op":"functions"}))).unwrap();assert_eq!(functions[0]["guid"],json!(function));assert_eq!(task(session,&id).state,db::TaskState::Done)}
 assert_eq!(task(&s,&id),original_task);assert_eq!(property(&s,"phase"),json!(null));assert_eq!(run(s.repo.read(&u.files[1].path)).unwrap(),b"before");
}

#[test]
fn done_task_from_stale_session_must_not_overwrite_newer_logical_edit() {
 let d=tempfile::tempdir().unwrap();let mut s=make(d.path(),1);let u=update(&s);let id=run(s.queue_update("update",u)).unwrap();let mut stale=s.clone();
 run(s.recover_update(&id)).unwrap();run(s.apply(vec![db::LogicalOp::SetProperty{key:"phase".into(),value:Some("newer author edit".into())}])).unwrap();assert_eq!(task(&s,&id).state,db::TaskState::Done);
 run(stale.recover_update(&id)).unwrap();assert_eq!(property(&s,"phase"),json!("newer author edit"),"A durable Done task cannot replay its logical writes from an old Session snapshot");
}

#[test]
fn logical_index_alias_must_be_rejected_portably() {
 let mut m=Manifest::new("Portable".into()).unwrap();m.logical="same.db".into();m.index="SAME.db".into();assert!(m.validate().is_err(),"Logical and index collide on case-insensitive filesystems");
}

#[cfg(unix)]
#[test]
fn symlink_project_sources_and_databases_are_refused_without_external_writes() {
 let d=tempfile::tempdir().unwrap();let ext=tempfile::tempdir().unwrap();let s=make(d.path(),1);let source=s.manifest.sheets[0].path.clone();let outside=ext.path().join("outside.dwg");std::fs::write(&outside,b"external").unwrap();std::fs::remove_file(d.path().join(&source)).unwrap();std::os::unix::fs::symlink(&outside,d.path().join(&source)).unwrap();assert!(run(s.repo.read(&source)).is_err());assert!(run(s.repo.write(&source,b"clobber",None,false)).is_err());assert_eq!(std::fs::read(&outside).unwrap(),b"external");
 let name=s.manifest.logical.clone();drop(s);let outside=ext.path().join("outside.db");std::fs::rename(d.path().join(&name),&outside).unwrap();let before=std::fs::read(&outside).unwrap();std::os::unix::fs::symlink(&outside,d.path().join(&name)).unwrap();assert!(run(repo(d.path(),"plant.ocep").open()).is_err());assert_eq!(std::fs::read(&outside).unwrap(),before);
}

#[test]
fn invalid_copy_name_must_be_rejected_before_importing_permanent_data() {
 let source=tempfile::tempdir().unwrap();let dest=tempfile::tempdir().unwrap();let s=make(source.path(),0);let archive=run(s.package()).unwrap();
 let result=run(repo(dest.path(),"copy.ocep").copy_independent(&archive,"  ".into()));assert!(result.is_err());let names=std::fs::read_dir(dest.path()).unwrap().map(|p|p.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();assert_eq!(names,vec!["copy.ocep.lock"],"Invalid copy input must not leave an imported/reidentified permanent DB without a manifest");
}

#[test]
fn occupied_restore_source_must_be_detected_before_any_publication() {
 let source=tempfile::tempdir().unwrap();let dest=tempfile::tempdir().unwrap();let s=make(source.path(),2);let archive=run(s.package()).unwrap();std::fs::create_dir(dest.path().join("sheets")).unwrap();std::fs::write(dest.path().join("sheets/1.dwg"),b"unrelated existing drawing").unwrap();let logical=dest.path().join(&s.manifest.logical);
 assert!(run(repo(dest.path(),"plant.ocep").restore(&archive)).is_err());assert_eq!(std::fs::read(dest.path().join("sheets/1.dwg")).unwrap(),b"unrelated existing drawing");assert!(!logical.exists(),"Restore must preflight occupied destinations before importing permanent data");assert!(!dest.path().join("sheets/0.dwg").exists());assert!(!dest.path().join("plant.ocep").exists());
}

#[test]
fn execute_at_and_reidentify_keep_roots_and_owner_checks() {
 let a=tempfile::tempdir().unwrap();let b=tempfile::tempdir().unwrap();let cwd=std::env::current_dir().unwrap();
 let call=|root:&Path,v|db::protocol::execute_at(root,serde_json::from_value(v).unwrap());let owner_a=guid().unwrap();let owner_b=guid().unwrap();
 for (root,owner) in [(a.path(),&owner_a),(b.path(),&owner_b)]{call(root,json!({"op":"create_logical","path":"same.db","owner":owner})).unwrap();call(root,json!({"op":"logical","path":"same.db","command":{"op":"apply","ops":[{"SetProperty":{"key":"root","value":owner.to_string()}}]}})).unwrap();}
 assert_eq!(std::env::current_dir().unwrap(),cwd);assert!(call(a.path(),json!({"op":"reidentify","path":"same.db","expected":owner_b,"owner":owner_b})).is_err());assert_eq!(call(a.path(),json!({"op":"logical","path":"same.db","command":{"op":"project_id"}})).unwrap(),json!(owner_a));
 let next=guid().unwrap();call(a.path(),json!({"op":"reidentify","path":"same.db","expected":owner_a,"owner":next})).unwrap();assert_eq!(call(a.path(),json!({"op":"logical","path":"same.db","command":{"op":"project_id"}})).unwrap(),json!(next));assert_eq!(call(b.path(),json!({"op":"logical","path":"same.db","command":{"op":"project_id"}})).unwrap(),json!(owner_b));
 assert!(call(a.path(),json!({"op":"create_logical","path":"../escape.db","owner":next})).is_err());assert!(call(a.path(),json!({"op":"backup","path":"same.db","kind":"logical","dest":"../escape.db"})).is_err());assert_eq!(std::env::current_dir().unwrap(),cwd);
}
