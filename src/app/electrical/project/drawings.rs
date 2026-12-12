use super::*;
use std::collections::{HashMap,HashSet};
use document::{Document,EntityType};
use super::super::{drawing,signals};

#[derive(Debug,Clone)]
pub(super) struct SavedIdentity {
 pub tab:u64,pub generation:u64,pub revision:u64,pub geometry:u64,pub camera:u64,
 pub path:Option<std::path::PathBuf>,
 pub content:Option<crate::app::history::checkpoint::ContentVersion>,
}
#[derive(Clone)]
pub(super) struct Snapshot {pub sheet:db::Guid,pub doc:Document,pub identity:SavedIdentity,pub dirty:bool,
 pub fingerprint:Option<crate::io::edit_lock::FileFingerprint>,
 pub io_exclusion:Option<Arc<crate::io::edit_lock::IoExclusionGuard>>,
 pub base_hash:Option<String>}
pub(super) struct SheetDocument {pub sheet:project::Sheet,pub doc:Document,pub source_bytes:Vec<u8>,pub open:Option<SavedIdentity>,pub dirty:bool,
 _io_exclusion:Option<Arc<crate::io::edit_lock::IoExclusionGuard>>,
}
pub(super) async fn parse(name:&str,bytes:Vec<u8>)->Result<Document,String>{
 crate::io::load_bytes(name,bytes)
}

pub(super) fn representation_display(doc:&Document,representation:&db::Guid)->Result<(String,String),String>{
 let entities:Vec<_>=doc.entities().filter(|e|drawing::record_of(e).is_some_and(|r|has_guid(&r,representation.as_str()))).collect();
 if entities.len()!=1{return Err(crate::tf!("Missing or duplicate placed function representation {representation}").into_owned());}
 let EntityType::Insert(insert)=entities[0]else{return Err(crate::tf!("Function representation {representation} is not a block").into_owned());};
 let tag=insert.attributes.iter().find(|a|matches!(a.tag.to_ascii_uppercase().as_str(),"TAG1"|"TAG1F"|"TAG2")).map(|a|a.value.clone()).unwrap_or_default();Ok((tag,insert.block_name.clone()))
}
pub(super) fn has_guid(record:&ocs_electrical::record::Record,wanted:&str)->bool{
 record.guid().zip(ocs_electrical::record::Guid::parse(wanted)).is_some_and(|(actual,wanted)|actual==wanted)
}
fn ensure_app_id(doc:&mut Document){
 if !doc.app_ids.contains(ocs_electrical::record::APP){let mut app=document::tables::AppId::new(ocs_electrical::record::APP);app.handle=doc.allocate_handle();let _=doc.app_ids.add(app);}
}
pub(super) async fn function_display(session:&Session,functions:&[db::Function])->Result<BTreeMap<db::Guid,(String,String)>,String>{
 let mut sources=HashMap::new();let mut display=BTreeMap::new();
 for function in functions{if let db::Placement::Placed{sheet,representation}=&function.placement{
  if !sources.contains_key(sheet){let source=session.manifest.sheets.iter().find(|s|&s.id==sheet).ok_or_else(||crate::tf!("Function {} refers to a missing project sheet",function.guid).into_owned())?;let bytes=session.repo.read(&source.path).await?;sources.insert(sheet.clone(),parse(&source.path,bytes).await?);}
  display.insert(function.guid.clone(),representation_display(&sources[sheet],representation)?);
 }}Ok(display)
}

pub(super) fn source(session:&Session,sheet:&project::Sheet)->String {
 session.repo.root().join(&sheet.path).to_string_lossy().into_owned()
}

/// Observa a impressão digital e os bytes esperados completos pelo mesmo FD.
/// Uma captura só pelo caminho após uma leitura separada poderia adotar outra imagem.
pub(super) fn publication_fingerprint(path:&std::path::Path,expected:&[u8])->Result<crate::io::edit_lock::FileFingerprint,String>{
 use std::io::{Read,Seek,SeekFrom};
 use crate::io::edit_lock::FileFingerprint;
 let mut reader=std::fs::File::open(path).map_err(|e|e.to_string())?;
 let before=FileFingerprint::capture_from(&mut reader).map_err(|e|e.to_string())?;
 reader.seek(SeekFrom::Start(0)).map_err(|e|e.to_string())?;
 let mut bytes=Vec::new();reader.read_to_end(&mut bytes).map_err(|e|e.to_string())?;
 let after=FileFingerprint::capture_from(&mut reader).map_err(|e|e.to_string())?;
 let current=FileFingerprint::capture(path).map_err(|e|e.to_string())?;
 if bytes!=expected||before!=after||after!=current{return Err(crate::t!("Project drawing changed after publication; the open draft was preserved").into_owned());}
 Ok(after)
}

pub(super) fn apply_settings(doc:&mut Document,values:&BTreeMap<String,String>){
 ensure_app_id(doc);
 let settings=ocs_electrical::settings::Settings::from_pairs(values.iter().map(|(key,value)|(key.as_str(),value.as_str())));
 drawing::ensure_layers(doc);
 if doc.block_records.get(drawing::WD_M).is_none(){
  let defs:Vec<_>=settings.to_pairs().into_iter().map(|(key,value)|EntityType::AttributeDefinition(document::entities::AttributeDefinition::invisible(key,value))).collect();
  crate::entities::doc_edit::define_block_raw_doc(doc,drawing::WD_M,document::types::Vector3::ZERO,&defs);
 }
 let existing=drawing::read(doc).settings_insert;
 let entity=drawing::settings_insert(doc,existing,&settings);
 if let Some(handle)=existing{if let Some(slot)=doc.get_entity_mut(handle){*slot=entity;}}
 else{let _=doc.add_entity(entity);}
}

pub(super) fn ensure_ids(doc:&mut Document)->Result<(),String>{
 ensure_app_id(doc);
 let settings=drawing::read(doc).schematic.settings;
 let (slots,handles,ambiguous)=drawing::id_slots_checked(doc,&settings);
 if !ambiguous.is_empty(){return Err(crate::t!("Ambiguous copied ladder parts must be repaired before adding this drawing").into_owned());}
 let changes=ocs_electrical::record::assign_ids(&slots,&mut drawing::new_guid);
 for change in changes{if let Some(entity)=doc.get_entity_mut(handles[change.index]){drawing::set_record(entity,&change.record);}}
 Ok(())
}
/// Uma folha nova é um novo conjunto de representações. Ligações de projeto existentes
/// exigem uma cópia completa do projeto, para a qual os dados permanentes também vão.
pub(super) fn fresh_copy(doc:&mut Document)->Result<(),String>{
 if doc.entities().any(|entity|drawing::record_of(entity).is_some_and(|record|record.get("FUNCTION").is_some())){return Err(crate::t!("This drawing contains logical function links; import or copy the complete project package").into_owned());}
 ensure_ids(doc)?;let mut ids=HashMap::<String,String>::new();let handles:Vec<_>=doc.entities().map(|e|e.common().handle).collect();
 for handle in handles{if let Some(entity)=doc.get_entity_mut(handle){if let Some(mut record)=drawing::record_of(entity){let old=record.guid().ok_or(crate::t!("Invalid drawing representation GUID").into_owned())?.to_string();let id=match ids.get(&old){Some(id)=>id.clone(),None=>{let id=project::guid()?.to_string();ids.insert(old,id.clone());id}};record.id=id;drawing::set_record(entity,&record);}}}Ok(())
}

pub(super) async fn load(session:&Session,snapshots:Vec<Snapshot>)->Result<Vec<SheetDocument>,String>{
 let mut snapshots:HashMap<_,_>=snapshots.into_iter().map(|s|(s.sheet.clone(),s)).collect();let mut out=vec![];
 for sheet in &session.manifest.sheets{
  if let Some(snapshot)=snapshots.get(&sheet.id){let current=crate::io::edit_lock::FileFingerprint::capture(&session.repo.root().join(&sheet.path)).map_err(|e|e.to_string())?;if snapshot.fingerprint.as_ref()!=Some(&current){return Err(crate::tf!("{} changed since this tab was loaded; reload or preserve the local draft with Save As",sheet.number).into_owned());}}
  let bytes=session.repo.read(&sheet.path).await?;
  if let Some(snapshot)=snapshots.get(&sheet.id){if crate::io::edit_lock::FileFingerprint::capture(&session.repo.root().join(&sheet.path)).ok().as_ref()!=snapshot.fingerprint.as_ref(){return Err(crate::t!("Project source changed while it was being read").into_owned());}}
  if let Some(snapshot)=snapshots.get(&sheet.id){if snapshot.base_hash.as_ref().is_some_and(|base|*base!=project::hash(&bytes)){return Err(crate::tf!("{} changed since this tab was loaded",sheet.number).into_owned());}
  }
   let snapshot=snapshots.remove(&sheet.id);
   let io_exclusion=snapshot.as_ref().and_then(|snapshot|snapshot.io_exclusion.clone());
   let (doc,open,dirty)=if let Some(snapshot)=snapshot{(snapshot.doc,Some(snapshot.identity),snapshot.dirty)}else{(parse(&sheet.path,bytes.clone()).await?,None,false)};
   out.push(SheetDocument{sheet:sheet.clone(),doc,source_bytes:bytes,open,dirty,
    _io_exclusion:io_exclusion,
   });
 }Ok(out)
}

pub(super) fn index_sheet(sheet:&project::Sheet,doc:&Document,hash:String)->Result<db::SheetIndex,String>{
 let mut snapshot=drawing::read(doc);signals::augment(doc,&mut snapshot);
 let components:HashMap<_,_>=snapshot.schematic.components.iter().map(|c|(c.key,c)).collect();
 let arrows:HashMap<_,_>=signals::read_arrows(doc).into_iter().map(|a|(a.key,a)).collect();
 let mut objects=vec![];let mut seen=HashMap::<db::Guid,String>::new();
 for entity in doc.entities(){
   let Some(record)=drawing::record_of(entity)else{if drawing::electrical_kind(entity,&snapshot.schematic.settings).is_some(){return Err(crate::tf!("{}: run AEASSIGNIDS before rebuilding the index",sheet.number).into_owned());}continue;};
   let id=record.guid().ok_or_else(||crate::tf!("{}: invalid electrical GUID; run AEASSIGNIDS",sheet.number).into_owned())?.to_string();
   let guid=db::Guid::parse(&id).map_err(|e|e.to_string())?;
   if let Some(previous)=seen.insert(guid.clone(),record.kind.clone()){
     if previous=="LADDER"&&record.kind=="LADDER"{continue;}
     return Err(crate::tf!("{}: duplicate object GUID {guid}; index was not replaced",sheet.number).into_owned());
   }
   let mut attributes:BTreeMap<String,String>=record.fields.iter().cloned().collect();
   let mut tag=String::new();
   if let EntityType::Insert(insert)=entity{attributes.extend(insert.attributes.iter().map(|a|(a.tag.to_ascii_uppercase(),a.value.clone())));}
   if let Some(component)=components.get(&entity.common().handle.value()){
     tag=component.tag.clone();attributes.insert("ROLE".into(),format!("{:?}",component.role));attributes.insert("CONTACT".into(),format!("{:?}",component.contact));
     attributes.insert("SHEET".into(),sheet.number.clone());attributes.insert("REF".into(),snapshot.schematic.component_ref(component).map(|n|n.to_string()).unwrap_or_else(||"?".into()));
   }else if let Some(arrow)=arrows.get(&entity.common().handle.value()){
     tag=arrow.code.clone();attributes.insert("ROLE".into(),format!("{:?}",arrow.kind));attributes.insert("SHEET".into(),sheet.number.clone());
   }else if record.kind=="WIRENO"{tag=attributes.get("WIRENO").cloned().unwrap_or_default();}
   let function=record.get("FUNCTION").map(db::Guid::parse).transpose().map_err(|e|e.to_string())?;
   attributes.insert("HANDLE".into(),entity.common().handle.value().to_string());
   objects.push(db::IndexedObject{guid,sheet:sheet.id.clone(),function,kind:record.kind.to_ascii_lowercase(),tag,attributes});
 }
 Ok(db::SheetIndex{source:db::SheetSource{sheet:sheet.id.clone(),content_hash:hash,mtime_ms:0},objects})
}

/// Refaz o índice a partir dos desenhos salvos, depois de uma operação do projeto
/// que publicou desenhos com todas as folhas abertas já salvas. Devolve a linha de
/// base das fontes, como a reconstrução; numa falha o índice fica desatualizado.
pub(super) async fn reindex_saved(session:&Session)->Result<String,String>{
 let result=async{
  let before=freshness::key(session).await?;
  let mut sheets=vec![];let mut seen=HashSet::new();
  for source in load(session,vec![]).await?{
   let sheet=index_sheet(&source.sheet,&source.doc,project::hash(&source.source_bytes))?;
   for object in &sheet.objects{if !seen.insert(object.guid.clone()){return Err(crate::tf!("Duplicate project representation GUID {}",object.guid).into_owned());}}
   sheets.push(sheet);
  }
  session.rebuild(sheets).await?;
  if freshness::key(session).await?!=before{return Err(crate::t!("Project source changed while publishing the index; rebuild required").into_owned());}
  Ok(before)
 }.await;
 if let Err(error)=&result{let _=session.stale(error).await;}
 result
}

impl OpenCADStudio {
 pub(in crate::app) fn save_active_project(&mut self)->Option<Task<Message>> {
  self.save_project_tab(self.active_tab,false)
 }
 /// O caminho de salvar-antes-de-fechar do navegador precisa fazer commit da origem OPFS,
 /// assim como Salvar, e continuar só para a revisão exata que foi capturada.
 pub(in crate::app) fn save_project_before_close(&mut self,index:usize)->Option<Task<Message>> {
  self.save_project_tab(index,true)
 }
 fn save_project_tab(&mut self,index:usize,closing:bool)->Option<Task<Message>> {
  let tab=self.tabs.get(index)?;let path=tab.current_path.as_ref()?.to_string_lossy();
  let owned=self.palettes.electrical.project.session.as_ref().is_some_and(|session|session.manifest.sheets.iter().any(|sheet|source(session,sheet)==path));
  if !owned {
   if path.starts_with("opfs/"){self.el_error(crate::t!("Create or open an electrical project."));return Some(if closing{self.open_unsaved_dialog_window()}else{Task::none()});}
   return None;
  }
  if self.lifecycle.read_only{self.el_error(crate::t!("Read-only session (--read-only): saving is disabled."));return Some(if closing{self.open_unsaved_dialog_window()}else{Task::none()});}
  if self.palettes.electrical.project.busy{self.el_error(crate::t!("Project operation in progress"));return Some(if closing{self.open_unsaved_dialog_window()}else{Task::none()});}
   let continuation=if closing{self.pending.pending_close.clone().map(|pending|SaveClose{identity:self.project_capture_identity(index),pending})}else{None};
  Some(self.project_save_all_with_close(continuation))
 }
 pub(super) fn finish_project_save_close(&mut self,close:SaveClose,success:bool)->Task<Message>{
  use crate::app::PendingClose;
  let pending_matches=match (&close.pending,&self.pending.pending_close){(PendingClose::Tab(a,ra),Some(PendingClose::Tab(b,rb)))=>a==b&&ra==rb&&*a==close.identity.tab,(PendingClose::Quit(ra),Some(PendingClose::Quit(rb)))=>ra==rb,_=>false};
  if !pending_matches{return Task::none();}
   let current=self.project_capture_still_exact(&close.identity)&&self.tabs.iter().find(|tab|tab.id==close.identity.tab).is_some_and(|tab|!tab.dirty);
  if !success||!current{return self.open_unsaved_dialog_window();}
  self.pending.pending_close=None;self.save_dialog.save_dialog_for_unsaved=false;
  let dialog=self.close_unsaved_dialog_window();
  match close.pending{
   PendingClose::Tab(id,_)=>{let close=self.update(Message::Tab(crate::ui::messages::TabMsg::Close(id)));let rest=self.continue_tab_close_queue();Task::batch([dialog,close,rest])},
   PendingClose::Quit(request_id)=>{if self.tabs.iter().any(|tab|tab.dirty){self.pending.pending_close=Some(PendingClose::Quit(request_id));Task::batch([dialog,self.open_unsaved_dialog_window()])}else{Task::batch([dialog,self.exit_app()])}}
  }
 }
 pub(super) fn project_snapshots(&self,session:&Session)->Vec<Snapshot>{
  session.manifest.sheets.iter().filter_map(|sheet|{
   let path=source(session,sheet);let tab=self.tabs.iter().find(|tab|tab.current_path.as_ref().is_some_and(|p|p.to_string_lossy()==path))?;
   let base=self.palettes.electrical.project.document_bases.get(&(tab.id,tab.document_generation)).filter(|base|base.path==path);
   // A revisão protege contra continuações obsoletas; não é identidade do conteúdo persistido.
   let mut dirty=tab.dirty;
   dirty|=tab.recovery_save_as_required;
   Some(Snapshot{sheet:sheet.id.clone(),doc:tab.scene.session.document.clone(),identity:SavedIdentity{tab:tab.id,generation:tab.document_generation,revision:tab.edit_revision,geometry:tab.scene.epochs.geometry_epoch,camera:tab.scene.epochs.camera_generation,path:tab.current_path.clone(),content:None},dirty,
    fingerprint:tab.disk_fingerprint.clone(),
     io_exclusion:None,
    base_hash:base.map(|base|base.hash.clone())})
  }).collect()
 }
 pub(super) fn project_has_dirty(&self,session:&Session)->bool{self.project_snapshots(session).iter().any(|s|s.dirty)}
 pub(super) fn project_rebuild(&mut self)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};let snapshots=self.project_snapshots(&session);
  self.project_task(async move{
   let mut source_key=None;
   let result:Result<String,String>=async {
    let before=freshness::key(&session).await?;
    let docs=load(&session,snapshots).await?;let mut sheets=vec![];let mut seen=HashSet::new();let mut dirty=false;
    for source in docs{dirty|=source.dirty;let bytes=ocs_save::serialize_document(&source.doc,if source.sheet.path.ends_with(".dxf"){"dxf"}else{"dwg"})?;
     let hash=if source.dirty{format!("session:{}",project::hash(&bytes))}else{project::hash(&source.source_bytes)};
     let sheet=index_sheet(&source.sheet,&source.doc,hash)?;
     for object in &sheet.objects{if !seen.insert(object.guid.clone()){return Err(crate::tf!("Duplicate project representation GUID {}",object.guid).into_owned());}}
     sheets.push(sheet);
    }
    if freshness::key(&session).await?!=before{return Err(crate::t!("Project source changed during index construction; rebuild required").into_owned());}
    session.rebuild(sheets).await?;
    if freshness::key(&session).await?!=before{return Err(crate::t!("Project source changed while publishing the index; rebuild required").into_owned());}
    source_key=Some(before);if dirty{session.stale(crate::t!("Index contains an unsaved session projection; saved source remains authoritative").as_ref()).await?;}
    Ok(crate::t!("Project index rebuilt; permanent databases were preserved").into_owned())
   }.await;
   if let Err(error)=&result{let _=session.stale(error).await;}
   let failed=result.is_err();let mut done=Completion::session(session,result).await;done.source_key=if failed{None}else{source_key};done.invalidate_sources=failed;done.clear_form=false;Ok(done)
  })
 }
 pub(super) fn project_add_files(&mut self)->Task<Message>{
  let Some(mut session)=self.palettes.electrical.project.session.clone()else{return Task::none();};
  self.project_task(async move{
   // O filtro do GTK diferencia maiúsculas: sem "DWG"/"DXF", arquivos como F0.DWG somem do seletor.
   let Some(files)=rfd::AsyncFileDialog::new().add_filter(crate::t!("CAD drawings").into_owned(),&["dwg","dxf","DWG","DXF"]).pick_files().await else{return Ok(Completion::default());};
   let result=async{let mut next=session.manifest.clone();for file in files{
    let name=file.file_name();let ext=if name.to_ascii_lowercase().ends_with(".dxf"){"dxf"}else{"dwg"};let id=project::guid()?;
    let mut doc=parse(&name,file.read().await).await?;fresh_copy(&mut doc)?;
    let sheet=project::Sheet{id:id.clone(),path:format!("sheets/{id}.{ext}"),number:(next.sheets.len()+1).to_string(),drawing:String::new(),description:name,folder:String::new(),section:String::new(),subsection:String::new(),overrides:Default::default()};
    apply_settings(&mut doc,&next.effective(&sheet));let bytes=ocs_save::serialize_document(&doc,ext)?;
    session.repo.write(&sheet.path,&bytes,None,true).await?;next.sheets.push(sheet);
   }session.save_manifest(next).await?;session.stale(crate::t!("Project sheet list changed; rebuild the index").as_ref()).await?;Ok(crate::t!("Drawings copied into the project; source drawings were preserved").into_owned())}.await;
   Ok(Completion::mutation(session,result).await)
  })
 }
 pub(super) fn project_add_current(&mut self)->Task<Message>{
  let Some(mut session)=self.palettes.electrical.project.session.clone()else{return Task::none();};let mut doc=self.tabs[self.active_tab].scene.session.document.clone();let name=self.tabs[self.active_tab].tab_title.clone();
  self.project_task(async move{let result=async{fresh_copy(&mut doc)?;let id=project::guid()?;let mut next=session.manifest.clone();let sheet=project::Sheet{id:id.clone(),path:format!("sheets/{id}.dwg"),number:(next.sheets.len()+1).to_string(),drawing:String::new(),description:name,folder:String::new(),section:String::new(),subsection:String::new(),overrides:Default::default()};
   apply_settings(&mut doc,&next.effective(&sheet));let bytes=ocs_save::serialize_document(&doc,"dwg")?;session.repo.write(&sheet.path,&bytes,None,true).await?;next.sheets.push(sheet);session.save_manifest(next).await?;session.stale(crate::t!("Project sheet list changed; rebuild the index").as_ref()).await?;Ok(crate::t!("Current drawing copied into the project").into_owned())}.await;Ok(Completion::mutation(session,result).await)})
 }
 pub(super) fn project_save_all(&mut self)->Task<Message>{
  self.project_save_all_with_close(None)
 }
 fn project_save_all_with_close(&mut self,save_close:Option<SaveClose>)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};
  {
   // Um gravador de projeto publica diretamente, sem a fila nativa. Conclui
   // uma definição de bloco ativa na MESMA imagem residente antes de capturar B,
   // assim como faz o gravador nativo, mantendo intocadas as guias não relacionadas.
   let editing:Vec<_>=self.tabs.iter().enumerate().filter_map(|(i,tab)|{
    (tab.active_block_edit_session().is_some()&&tab.current_path.as_ref().is_some_and(|path|
      session.manifest.sheets.iter().any(|sheet|source(&session,sheet)==path.to_string_lossy()))).then_some(i)
   }).collect();
   for i in editing {
    let blocked=self.file_jobs.active_save_jobs.contains_key(&self.tabs[i].id)
      ||self.pending.pending_native_thumbnail_save.as_ref().is_some_and(|p|p.tab_id==self.tabs[i].id)
      ||self.tabs[i].edit_lock_conflict||self.tabs[i].recovery_save_as_required||self.tabs[i].edit_lease.is_none();
    let prepared=if blocked{Err(crate::io::SaveFailure::other(crate::t!("A project drawing requires Save As or is locked by another editor").into_owned()))}
      else{self.prepare_native_save(i)};
    if let Err(error)=prepared{
     let error=error.to_string();self.palettes.electrical.project.error=Some(error.clone());self.el_error(error);return Task::none();
    }
   }
  }
  let snapshots=match self.project_capture_snapshots(&session){Ok(snapshots)=>snapshots,Err(error)=>{self.el_error(error);return Task::none();}};
  if snapshots.iter().any(|s|self.tabs.iter().any(|tab|tab.id==s.identity.tab&&(tab.edit_lock_conflict||tab.recovery_save_as_required))){self.el_error(crate::t!("A project drawing requires Save As or is locked by another editor").into_owned());return Task::none();}
  self.project_task(async move{
   let mut saved=vec![];let mut bases=vec![];let mut source_key=None;let result:Result<String,String>=async{
    let before=freshness::permanent_key(&session).await?;
    let docs=load(&session,snapshots).await?;let mut indices=vec![];
    for source in docs{
      let mut bytes=source.source_bytes.clone();
      if source.dirty {bytes=ocs_save::serialize_document(&source.doc,if source.sheet.path.ends_with(".dxf"){"dxf"}else{"dwg"})?;session.repo.write(&source.sheet.path,&bytes,Some(&project::hash(&source.source_bytes)),false).await?;}
      if let Some(identity)=source.open{if session.repo.read(&source.sheet.path).await?!=bytes{return Err(crate::t!("Project source changed after saving; the local draft was preserved").into_owned());}
       let fingerprint=publication_fingerprint(&session.repo.root().join(&source.sheet.path),&bytes)?;
       if source.dirty{saved.push(identity.clone());}bases.push(SavedBase{identity,path:super::drawings::source(&session,&source.sheet),hash:project::hash(&bytes),fingerprint});
      }
      let index=index_sheet(&source.sheet,&source.doc,project::hash(&bytes))?;
      session.repo.database(json!({"op":"index","path":session.manifest.index,"owner":session.manifest.id,"command":{"op":"replace_sheet","sheet":index}})).await?;
      indices.push(index);
    }
    if freshness::permanent_key(&session).await?!=before{return Err(crate::t!("Permanent project sources changed during saving; rebuild the index").into_owned());}
    let key=freshness::key(&session).await?;session.rebuild(indices).await?;
    if freshness::key(&session).await?!=key{return Err(crate::t!("Project sources changed while publishing the saved index; rebuild required").into_owned());}source_key=Some(key);Ok(crate::t!("Project drawings saved and index updated").into_owned())
   }.await;
   if let Err(error)=&result{let _=session.stale(error).await;}
   let failed=result.is_err();let mut done=Completion::session(session,result).await;done.saved=saved;done.bases=bases;done.source_key=if failed{None}else{source_key};done.invalidate_sources=failed;done.clear_form=false;done.save_close=save_close;Ok(done)
  })
 }
}
