//! A abertura de projeto no navegador usa um conjunto explícito e limitado de fontes OPFS.
//! Nenhuma fonte é registrada pelo nome base e caminhos virtuais do resolvedor nunca chegam
//! à aba do desenho nem ao seu caminho de salvamento. A validação completa no navegador é uma etapa à parte.
use super::*;
use crate::io::xref::project_sources::{self as sources,ProjectSource,ProjectSourceLimits,ProjectSourceKey};

// Localiza só os erros conhecidos exatos deste protocolo na fronteira do hospedeiro.
// Diagnósticos do repositório, da ponte e desconhecidos/do SO ficam independentes da interface.
pub(super) fn source_error(source:&str,error:String)->String{
 match error.as_str(){
  "Project source read limit exceeds 64 MiB"=>return crate::t!("Project source read limit exceeds 64 MiB").into_owned(),
  "Invalid project source byte budget"=>return crate::t!("Invalid project source byte budget").into_owned(),
  "Invalid saved source digest"=>return crate::t!("Invalid saved source digest").into_owned(),
  _=>{}
 }
 if let Some(path)=error.strip_prefix("Project source exceeds remaining byte budget: "){
  return crate::tf!("Project source exceeds remaining byte budget: {path}").into_owned();
 }
 crate::tf!("Could not prepare project source {source}: {error}").into_owned()
}

async fn register_sources(session:&Session,path:&str,selected:Vec<u8>,valid:&std::sync::atomic::AtomicBool)->Result<ProjectSourceKey,String>{
 let root=session.repo.manifest.rsplit_once('/').map(|(root,_)|root).ok_or(crate::t!("Missing OPFS project root").into_owned())?;
 let relative=path.strip_prefix(root).and_then(|path|path.strip_prefix('/')).ok_or(crate::t!("Project sheet does not belong to the active OPFS root").into_owned())?;
 if !session.manifest.sheets.iter().any(|sheet|sheet.path==relative){return Err(crate::t!("Project source is not a sheet in the active manifest").into_owned());}
 let namespace=project::hash(root.as_bytes())[..32].to_string();
 let paths:std::collections::BTreeSet<_>=session.manifest.sheets.iter().map(|sheet|sheet.path.clone()).chain(session.manifest.dependencies.iter().cloned()).collect();
 if paths.len()>256{return Err(crate::t!("Project source count exceeds the browser XREF budget").into_owned());}
 if selected.len()>64*1024*1024{return Err(crate::t!("Project sources exceed the browser XREF byte budget").into_owned());}
 let selected_hash=project::hash(&selected);let mut selected=Some(selected);let mut remaining=64*1024*1024usize;let mut batch=Vec::new();let mut expected=Vec::new();
 for source in paths{
  let bytes=if source==relative{selected.take().ok_or(crate::t!("Duplicate selected source").into_owned())?}else{session.repo.read_limited(&source,remaining).await.map_err(|error|source_error(&source,error))?};
  remaining=remaining.checked_sub(bytes.len()).ok_or(crate::t!("Project sources exceed the browser XREF byte budget").into_owned())?;
  let hash=if source==relative{selected_hash.clone()}else{project::hash(&bytes)};expected.push((source.clone(),hash,bytes.len()));batch.push(ProjectSource{path:source,bytes:Arc::new(bytes)});
 }
 // Cada leitura é um instantâneo do arquivo. Verifica de novo o lote completo e o
 // manifesto antes de publicar uma geração, incluindo a fonte capturada selecionada.
 if session.repo.content_hash_limited(session.repo.filename().map_err(|error|source_error(&session.repo.manifest,error))?,512*1024).await.map_err(|error|source_error(&session.repo.manifest,error))?!=session.manifest_hash{return Err(crate::t!("Project manifest changed while preparing browser sources").into_owned());}
 for (source,hash,size) in expected{if session.repo.content_hash_limited(&source,size).await.map_err(|error|source_error(&source,error))?!=hash{return Err(crate::tf!("Project source changed while preparing browser references: {source}").into_owned());}}
 if !valid.load(std::sync::atomic::Ordering::Acquire){return Err(crate::t!("Project source opening was cancelled").into_owned());}
 let set=sources::replace_project_sources(&namespace,root,batch,ProjectSourceLimits::default()).map_err(|error|source_error(path,error))?;
 set.key(relative).map_err(|error|source_error(path,error))
}

impl OpenCADStudio{
 pub(super) fn open_project_web_bytes(&mut self,path:String,bytes:Vec<u8>)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{self.el_error(crate::t!("Create or open an electrical project."));return Task::none();};
  let (open_id,progress)=self.begin_web_open(path.clone(),bytes.len() as u64);
  let root=session.repo.manifest.rsplit_once('/').map(|(root,_)|root).unwrap_or("");
  let valid=Arc::new(std::sync::atomic::AtomicBool::new(true));
  let host=&mut self.palettes.electrical.project;host.web_namespace=Some(project::hash(root.as_bytes())[..32].to_string());host.web_open=Some((open_id,valid.clone()));host.busy=true;
  Task::perform(async move{
   match register_sources(&session,&path,bytes,&valid).await{
    Ok(key)=>crate::loader::open_project_bytes_web(key,path,progress).await,
    Err(error)=>crate::loader::WebOpenOutcome{name:path,size_bytes:0,result:Err(crate::io::OpenLoadError::from(error)),recovery_bytes:None,cache_bytes:None,record_recent:false},
   }
  },move|outcome|Message::Web(crate::ui::messages::WebMsg::FileOpened(open_id,outcome)))
 }
}
