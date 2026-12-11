#![cfg(not(target_arch = "wasm32"))]
use ocs_electrical_project::{db, guid, hash, Manifest, Repository, Session, Sheet, SheetRenames, DrawingVersion, updates::{Update, FileChange}};
use serde_json::json;
use std::{collections::BTreeMap, future::Future, path::Path, pin::pin, task::{Context, Poll, Waker}};

fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(x) => x,
        Poll::Pending => panic!("native operation yielded"),
    }
}
fn repo(root: &Path, name: &str) -> Repository { Repository::new(root.join(name).to_string_lossy().into_owned()).unwrap() }
fn fixture(root: &Path, count: usize) -> Session {
    let mut m = Manifest::new("Independent F18".into()).unwrap();
    for i in 0..count {
        m.sheets.push(Sheet { id: guid().unwrap(), path: format!("drawings/{i}.dwg"), number: (i+1).to_string(), drawing: "test".into(), description: "synthetic, not CAD".into(), folder: String::new(), section: String::new(), subsection: String::new(), overrides: BTreeMap::new() });
    }
    let s = run(repo(root,"original.ocep").create(m)).unwrap();
    for sheet in &s.manifest.sheets { run(s.repo.write(&sheet.path,b"before",None,true)).unwrap(); }
    s
}
fn inventory(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() { walk(root,&p,out); } else { out.insert(p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(p).unwrap()); }
        }
    }
    let mut out=BTreeMap::new();walk(root,root,&mut out);out
}
fn fresh(s: &Session) {
    run(s.rebuild(s.manifest.sheets.iter().map(|sh| db::SheetIndex { source: db::SheetSource { sheet: sh.id.clone(), content_hash: "test".into(), mtime_ms: 1 }, objects: vec![] }).collect())).unwrap();
}
fn state(s: &Session) -> String {
    run(s.repo.database(json!({"op":"index","path":s.manifest.index,"owner":s.manifest.id,"command":{"op":"status"}}))).unwrap()["state"]["state"].as_str().unwrap().into()
}

#[test]
fn removal_api_cannot_delete_a_database_via_deserialized_repository() {
    let dir = tempfile::tempdir().unwrap();
    let s = fixture(dir.path(),0);
    // Repository pode ser construído publicamente e Deserialize não chama new.
    // A própria guarda de remoção precisa proteger arquivos permanentes, como a web faz.
    for name in [&s.manifest.logical, "retained.v1.bak"] {
        if name.ends_with(".bak") { std::fs::write(dir.path().join(name),b"migration backup").unwrap(); }
        let target = dir.path().join(name);
        let before = std::fs::read(&target).unwrap();
        let forged: Repository = serde_json::from_value(json!({"manifest":target.to_string_lossy()})).unwrap();
        let result = run(forged.remove(name,&hash(&before)));
        assert!(result.is_err(), "permanent data was treated as a removable manifest: {name}");
        assert_eq!(std::fs::read(&target).unwrap(),before);
    }
}

#[test]
fn refresh_failure_after_permanent_commit_must_not_leave_fresh_index() {
    let dir=tempfile::tempdir().unwrap();let mut s=fixture(dir.path(),1);
    let id=guid().unwrap();
    run(s.apply(vec![db::LogicalOp::PutTask(db::PendingTask { op_id:id,kind:"fixture".into(),state:db::TaskState::Pending,objects:vec![],expected_revisions:BTreeMap::new(),payload:"opaque".into() })])).unwrap();
    fresh(&s);assert_eq!(state(&s),"fresh");
    // Simula um dano externo enquanto a sessão continua aberta. Um lote SQL
    // ainda pode fazer commit mesmo que a atualização de tarefa seguinte não consiga decodificar.
    let status=std::process::Command::new("python3").args(["-c","import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute(\"UPDATE pending_task SET objects='broken-json'\"); c.commit()"])
        .arg(dir.path().join(&s.manifest.logical)).status().unwrap();assert!(status.success());
    let error=run(s.apply(vec![db::LogicalOp::SetProperty { key:"committed".into(),value:Some("new value".into()) }])).unwrap_err();
    assert!(error.contains("committed"),"{error}");
    assert_eq!(run(s.repo.logical(&s.manifest,json!({"op":"property","key":"committed"}))).unwrap(),json!("new value"));
    assert_ne!(state(&s),"fresh","permanent commit was acknowledged in the error but its old index stayed Fresh");
}

#[test]
fn error_after_zip_publication_retains_recovery_and_original_manifest() {
    let dir=tempfile::tempdir().unwrap();let restore=tempfile::tempdir().unwrap();let s=fixture(dir.path(),1);
    // A descompressão cria uma janela de escalonamento determinística folgada
    // depois que o arquivo compactado existe e antes da verificação final das fontes.
    let path=dir.path().join(&s.manifest.sheets[0].path);
    std::fs::write(&path,vec![b'X';8*1024*1024]).unwrap();
    let recovery=dir.path().join("trash/recovery.zip");let watch=recovery.clone();
    let thread=std::thread::spawn(move || {
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(10);
        while !watch.exists() { assert!(std::time::Instant::now()<deadline,"archive was never published");std::thread::yield_now(); }
        std::fs::write(path,b"external edit after ZIP publication").unwrap();
    });
    let result=run(s.archive("trash/recovery.zip"));thread.join().unwrap();
    let error=result.unwrap_err();assert!(error.contains("recovery ZIP retained at trash/recovery.zip"),"{error}");
    assert!(dir.path().join("original.ocep").exists());
    assert_eq!(run(s.repo.read(&s.manifest.sheets[0].path)).unwrap(),b"external edit after ZIP publication");
    let bytes=std::fs::read(recovery).unwrap();
    let back=run(repo(restore.path(),"restored.ocep").restore(&bytes)).unwrap();
    assert_eq!(back.manifest.id,s.manifest.id);
    assert_eq!(run(back.repo.read(&back.manifest.sheets[0].path)).unwrap(),vec![b'X';8*1024*1024]);
}
