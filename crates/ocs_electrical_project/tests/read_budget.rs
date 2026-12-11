use ocs_electrical_project::Repository;
use std::{future::Future,pin::pin,task::{Context,Poll,Waker}};
fn run<F:Future>(future:F)->F::Output{let mut future=pin!(future);let mut context=Context::from_waker(Waker::noop());match future.as_mut().poll(&mut context){Poll::Ready(value)=>value,Poll::Pending=>panic!("native read must complete synchronously")}}
#[test]
fn raw_source_budget_accepts_exact_size_and_rejects_before_oversized_read(){
 let dir=tempfile::tempdir().unwrap();let repo=Repository::new(dir.path().join("project.ocep").to_string_lossy().into_owned()).unwrap();std::fs::write(dir.path().join("source.dwg"),[1,2,3,4]).unwrap();
 assert_eq!(run(repo.read_limited("source.dwg",4)).unwrap(),[1,2,3,4]);assert!(run(repo.read_limited("source.dwg",3)).unwrap_err().contains("byte budget"));assert!(run(repo.read_limited("source.dwg",64*1024*1024+1)).is_err());assert!(run(repo.read_limited("../source.dwg",4)).is_err());assert_eq!(run(repo.content_hash_limited("source.dwg",4)).unwrap(),ocs_electrical_project::hash(&[1,2,3,4]));assert!(run(repo.content_hash_limited("source.dwg",3)).is_err());assert_eq!(std::fs::read(dir.path().join("source.dwg")).unwrap(),[1,2,3,4]);
}
