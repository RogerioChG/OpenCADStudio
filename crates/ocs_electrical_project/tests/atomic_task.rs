use ocs_electrical_project::{db::{self,LogicalStore},Manifest,Repository,updates::Update};
use std::sync::{Arc,Barrier};
fn run<F:std::future::Future>(f:F)->F::Output{let mut f=std::pin::pin!(f);let mut cx=std::task::Context::from_waker(std::task::Waker::noop());match f.as_mut().poll(&mut cx){std::task::Poll::Ready(v)=>v,_=>panic!("native repository unexpectedly yielded")}}
#[test]
fn concurrent_sqlite_task_completion_runs_forward_once_and_never_regresses_done(){
 let dir=tempfile::tempdir().unwrap();let mut session=run(Repository::new(dir.path().join("project.ocep").to_string_lossy().into_owned()).unwrap().create(Manifest::new("Atomic".into()).unwrap())).unwrap();
 let id=run(session.queue_update("concurrent",Update{files:vec![],forward:vec![db::LogicalOp::SetProperty{key:"phase".into(),value:Some("planned".into())}],reverse:vec![]})).unwrap();let payload=session.tasks.iter().find(|t|t.op_id==id).unwrap().payload.clone();let path=dir.path().join(&session.manifest.logical);let barrier=Arc::new(Barrier::new(2));
 let threads:Vec<_>=(0..2).map(|_|{let (path,id,payload,barrier)=(path.clone(),id.clone(),payload.clone(),barrier.clone());std::thread::spawn(move||{let mut store=db::SqliteLogicalStore::open(path).unwrap();barrier.wait();store.advance_task(&id,&payload,true).unwrap()})}).collect();
 let results:Vec<_>=threads.into_iter().map(|t|t.join().unwrap()).collect();assert_eq!(results.iter().filter(|done|**done).count(),1);
 let mut store=db::SqliteLogicalStore::open(&path).unwrap();store.apply(&[db::LogicalOp::SetProperty{key:"phase".into(),value:Some("newer author edit".into())}]).unwrap();assert!(!store.advance_task(&id,&payload,false).unwrap());assert!(!store.advance_task(&id,&payload,true).unwrap());assert_eq!(store.property("phase").unwrap().as_deref(),Some("newer author edit"));assert_eq!(store.task(&id).unwrap().unwrap().state,db::TaskState::Done);
}
