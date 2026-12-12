//! Integração do hospedeiro com o Gerenciador de projetos elétricos (F1).
mod operations;
mod wdp_import;
mod drawings;
mod mutations;
mod renumber;
mod copy;
mod freshness;
mod checkpoint;
mod sheet_tabs;
// A tela inicial (upstream) mostra as folhas de projeto pelo nome amigável.
pub(in crate::app) use sheet_tabs::{document_name as recent_document_name,SHEET_TAB_TIP};
#[cfg(test)] mod tests;

use std::{collections::BTreeMap,sync::{Arc,Mutex}};
use iced::{Element,Task};
use serde_json::json;
use ocs_electrical_project::{self as project,db,Session};
use crate::app::{Message,OpenCADStudio};
use crate::ui::{dock::{ElectricalPanelKind,Chrome},window::electrical_project::{self as ui,ProjectMsg}};

#[derive(Default,Debug)]
pub(in crate::app) struct Host {
 pub open:bool,pub session:Option<Session>,pub state:ui::State,pub recents:Vec<String>,
 pub epoch:u64,pub busy:bool,pub status:String,pub error:Option<String>,
 functions:Vec<db::Function>,pending:Arc<Mutex<Option<Result<Completion,String>>>>,
 undo:Vec<project::updates::Update>,redo:Vec<project::updates::Update>,surf:Option<(String,String)>,
 bases:BTreeMap<String,String>,observed:Vec<freshness::Observed>,
 document_bases:BTreeMap<(u64,u64),DocumentBase>,
 preview:Option<(String,ui::Preview)>,
 surf_query:String,surf_cursor:usize,
 function_display:BTreeMap<db::Guid,(String,String)>,
 browser_projects:Vec<(String,String)>,
 source_key:Option<String>,source_poll:Option<iced::time::Instant>,
 /// Últimos valores aplicados no formulário "Atualizar projeto".
 update_form:Option<BTreeMap<String,String>>,
 /// Verificações em segundo plano ainda sem resposta (ver `project_check`).
 checks:usize,gate:Arc<iced::futures::lock::Mutex<()>>,
 /// Recentes cujo manifesto já foi lido (nome do projeto e folhas).
 learned:std::collections::BTreeSet<String>,
}
#[derive(Debug)]
struct SaveClose{identity:drawings::SavedIdentity,pending:crate::app::PendingClose}
#[derive(Debug,Default)]
struct Completion {session:Option<Session>,functions:Vec<db::Function>,status:String,error:Option<String>,
 source_key:Option<String>,invalidate_sources:bool,save_close:Option<SaveClose>,
 opened:Option<(String,String,Vec<u8>)>,artifact:Option<(String,Vec<u8>)>,close:bool,
 saved:Vec<drawings::SavedIdentity>,replacements:Vec<Replacement>,bases:Vec<SavedBase>,
 update:Option<(i8,project::updates::Update)>,prepared:Option<(Session,project::updates::Update,String,Vec<drawings::SavedIdentity>)>,surf:Option<(String,String)>,preview:Option<(String,ui::Preview)>,clear_form:bool,surf_position:Option<(String,usize)>,function_display:BTreeMap<db::Guid,(String,String)>,browser_projects:Option<Vec<(String,String)>>,removed_recent:Option<String>,
 /// Atualização a executar depois de gravar o modo de tag escolhido no formulário.
 then_update:Option<UpdateOptions>}
/// (renumerar tags, fios, referências, carimbos, número inicial, referências das escadas).
type UpdateOptions=(bool,bool,bool,bool,u32,Option<(u32,u32)>);
/// Modo de tag do projeto ("R" ou "S"); sem valor gravado é o padrão R.
fn project_tag_mode(manifest:&project::Manifest)->String{manifest.defaults.get("TAGMODE").map(|v|v.trim().to_ascii_uppercase()).filter(|v|!v.is_empty()).unwrap_or_else(||"R".into())}
#[derive(Debug)]
struct Replacement{identity:drawings::SavedIdentity,path:String,document:document::Document,hash:String,fingerprint:crate::io::edit_lock::FileFingerprint}
#[derive(Debug)]
struct SavedBase{identity:drawings::SavedIdentity,path:String,hash:String,fingerprint:crate::io::edit_lock::FileFingerprint}
#[derive(Debug)]
struct DocumentBase{path:String,hash:String}

impl Completion {
 async fn mutation(session:Session,result:Result<String,String>)->Self {
   let mut done=Self::session(session,result).await;
   // O índice já foi invalidado pela mutação. Sua chave antiga não pode
   // acusar como externa a alteração que a própria sessão acabou de publicar.
   done.invalidate_sources=true;
   done
 }
 async fn session(mut session:Session,result:Result<String,String>)->Self {
   let mut error=result.as_ref().err().cloned();
   if let Err(e)=session.refresh().await{error.get_or_insert(e);}
   let functions:Vec<db::Function>=match session.repo.logical(&session.manifest,json!({"op":"functions"})).await.and_then(|v|serde_json::from_value(v).map_err(|e|e.to_string())){Ok(v)=>v,Err(e)=>{error.get_or_insert(e);vec![]}};
   let function_display=match drawings::function_display(&session,&functions).await{Ok(display)=>display,Err(e)=>{error.get_or_insert(e);BTreeMap::new()}};
   Self{session:Some(session),functions,status:result.unwrap_or_default(),error,clear_form:true,function_display,..Default::default()}
 }
}

impl OpenCADStudio {
 pub(in crate::app) fn project_release_for_exit(&mut self){
  let host=&mut self.palettes.electrical.project;
  // Uma conclusão pronta ainda não entregue também pode reter a sessão.
  host.pending=Arc::new(Mutex::new(None));
  host.session=None;
 }
 pub(in crate::app) fn project_control_state(&self)->serde_json::Value{
  let host=&self.palettes.electrical.project;
  json!({"enabled":true,"epoch":host.epoch,"busy":host.busy,"status":host.status,"error":host.error,"visible":host.open,"selected":host.state.selected,"selected_function":host.state.selected_function,"open_picker":host.state.choose_project,"available_projects":host.browser_projects,
   "manifest":host.session.as_ref().map(|s|&s.manifest),"tasks":host.session.as_ref().map(|s|s.tasks.iter().map(|task|json!({"op_id":task.op_id,"kind":task.kind,"state":task.state,"objects":task.objects,"expected_revisions":task.expected_revisions,"payload_bytes":task.payload.len(),"payload_sha256":project::hash(task.payload.as_bytes())})).collect::<Vec<_>>()),"functions":host.functions,"recent":host.recents,
   "form":host.state.form.as_ref().map(|f|json!({"command":f.command,"title":f.title,"page":f.page,"tabs":f.tabs,"fields":f.fields.iter().map(|field|json!({"key":field.key,"label":field.label,"value":field.value,"page":field.page})).collect::<Vec<_>>()}))})
 }
 pub(in crate::app) fn project_control_action(&mut self,request:&serde_json::Value)->Result<Task<Message>,String>{
  let host=&self.palettes.electrical.project;let epoch=request["epoch"].as_u64().ok_or(crate::t!("Read electrical_project.epoch from state first").into_owned())?;
  if epoch!=host.epoch{return Err(crate::t!("Stale project epoch; no operation was performed").into_owned());}if host.busy{return Err(crate::t!("Project operation in progress").into_owned());}
  let text=|key:&str|request[key].as_str().map(str::to_string).ok_or_else(||crate::tf!("Missing project {key}").into_owned());
  let message=match request["action"].as_str().unwrap_or(""){
   "field"=>{let key=text("field")?;let form=host.state.form.as_ref().ok_or(crate::t!("No project form is open").into_owned())?;let index=form.fields.iter().position(|f|f.key==key).ok_or(crate::t!("Unknown project form field").into_owned())?;ProjectMsg::Field{epoch,index,value:text("value")?}},
   "page"=>ProjectMsg::FormPage{epoch,page:request["page"].as_u64().ok_or(crate::t!("Missing page").into_owned())? as usize},
   "submit"=>{if host.state.form.is_none(){return Err(crate::t!("No project form is open").into_owned());}ProjectMsg::Submit{epoch}},
   "cancel"=>ProjectMsg::Cancel{epoch},"select"=>ProjectMsg::Select{epoch,id:text("id")?},"open"=>ProjectMsg::Open{epoch,id:text("id")?},"project"=>ProjectMsg::Recent{epoch,path:text("path")?},"function"=>ProjectMsg::Planned{epoch,id:text("id")?},"recover"=>ProjectMsg::Recover{epoch,id:text("id")?},
   _=>return Err(crate::t!("Unknown project action").into_owned()),
  };Ok(self.on_electrical_project(message))
 }
 pub(in crate::app) fn electrical_project_view<'a>(&'a self,width:f32,chrome:Chrome)->Element<'a,Message>{
  let host=&self.palettes.electrical.project;
  let mut model=ui::Model{busy:host.busy,error:host.error.as_deref().map(super::messages::localize),status:super::messages::localize(&host.status),recent:host.recents.iter().map(|path|(path.clone(),sheet_tabs::project_name(path).unwrap_or_default())).collect(),available_projects:host.browser_projects.clone(),..Default::default()};
  if let Some(session)=&host.session {
   model.name=Some(session.manifest.name.clone());model.source=session.repo.manifest.clone();
   model.folders=session.manifest.folders.clone();
   if let Some(sheet)=self.project_selected(session){model.details=vec![("Sheet".into(),sheet.number.clone()),("Drawing".into(),sheet.drawing.clone()),("Description".into(),sheet.description.clone()),("Folder".into(),sheet.folder.clone()),("Section".into(),sheet.section.clone()),("Sub-section".into(),sheet.subsection.clone()),("Project file".into(),sheet.path.clone())];model.preview=host.preview.as_ref().filter(|(id,_)|*id==sheet.id.to_string()).map(|(_,p)|p.clone());}
   for sheet in &session.manifest.sheets{let path=drawings::source(session,sheet);let dirty=self.tabs.iter().any(|tab|tab.current_path.as_ref().is_some_and(|p|p.to_string_lossy()==path)&&tab.dirty);
    model.sheets.push(ui::SheetRow{id:sheet.id.to_string(),number:sheet.number.clone(),description:sheet.description.clone(),path:sheet.path.clone(),folder:sheet.folder.clone(),status:if dirty{"*".into()}else{String::new()}});
   }
   model.tasks=session.tasks.iter().filter(|t|t.state!=db::TaskState::Done).map(|task|{let operation=match task.kind.as_str(){"manifest"=>crate::t!("Project properties"),"place_function"=>crate::t!("Place function"),"unplace_function"=>crate::t!("Unplace function"),"undo_project"=>crate::t!("Undo"),"redo_project"=>crate::t!("Redo"),_=>crate::t!("Update project")};let state=match task.state{db::TaskState::Pending=>crate::t!("Pending"),db::TaskState::DrawingApplied=>crate::t!("Drawing updated; awaiting database"),db::TaskState::Failed=>crate::t!("Needs recovery"),db::TaskState::Done=>crate::t!("Done")};ui::TaskRow{id:task.op_id.to_string(),description:format!("{operation} — {state}")}}).collect();
   model.functions=host.functions.iter().map(|f|{
    let (tag,definition)=if let db::Placement::Placed{sheet,representation}=&f.placement {
     let live=session.manifest.sheets.iter().find(|s|&s.id==sheet).and_then(|s|{let path=drawings::source(session,s);self.tabs.iter().find(|t|t.current_path.as_ref().is_some_and(|p|p.to_string_lossy()==path))}).and_then(|tab|drawings::representation_display(&tab.scene.session.document,representation).ok());
     live.or_else(||host.function_display.get(&f.guid).cloned()).unwrap_or_else(||(String::new(),f.definition.clone()))
    }else{(f.properties.get("TAG1").or_else(||f.properties.get("TAG2")).cloned().unwrap_or_default(),f.definition.clone())};
    ui::FunctionRow{id:f.guid.to_string(),description:format!("{tag} {definition}"),placed:!matches!(f.placement,db::Placement::Unplaced)}
   }).collect();
  }
  ui::view(host.epoch,&host.state,model,width,chrome)
 }
 fn project_task<F>(&mut self,future:F)->Task<Message>
 where F:std::future::Future<Output=Result<Completion,String>>+iced_runtime::futures::MaybeSend+'static {
   let host=&mut self.palettes.electrical.project;host.busy=true;host.error=None;host.epoch=host.epoch.wrapping_add(1);
   let epoch=host.epoch;let pending=Arc::new(Mutex::new(None));host.pending=pending.clone();let gate=host.gate.clone();
   Task::perform(async move{let _turn=gate.lock().await;future.await},move|result|{if let Ok(mut slot)=pending.lock(){*slot=Some(result);}Message::ElectricalProject(ProjectMsg::Done(epoch))})
 }
 pub(in crate::app) fn on_electrical_project(&mut self,message:ProjectMsg)->Task<Message>{
  let host=&mut self.palettes.electrical.project;
  if let ProjectMsg::Checked{epoch,error,invalidate}=message{
   host.checks=host.checks.saturating_sub(1);
   // Uma operação iniciada depois substitui a verificação: ela mesma confere as fontes.
   if epoch!=host.epoch||host.busy{return Task::none();}
   if invalidate{host.source_key=None;}
   if let Some(error)=error{let repeated=host.error.as_ref()==Some(&error);host.error=Some(error.clone());if !repeated{self.el_error(error);}}
   return Task::none();
  }
  if message.epoch()!=host.epoch{return Task::none();}
  if let ProjectMsg::Done(_)=message {
    let outcome=host.pending.lock().ok().and_then(|mut slot|slot.take());host.busy=false;
    let Some(outcome)=outcome else{return Task::none();};
    match outcome {
      Err(error)=>{host.error=Some(error.clone());self.el_error(error);}
      Ok(mut done)=>{
        let save_close=done.save_close.take();
        if let Some((session,update,kind,captured))=done.prepared {
          if captured.iter().any(|identity|!self.project_capture_still_exact(identity)){self.el_error(crate::t!("An open drawing changed during project update; its draft was preserved. Reload or recover explicitly.").into_owned());return Task::none();}
          if !self.project_mutation_ready(&session,mutations::Publish::of_kind(&kind)){return Task::none();}
          return self.project_commit_update(session,update,&kind,1);
        }
        self.project_confirm_saved(&done.saved,&done.bases,&mut done.error);
        self.project_confirm_replacements(std::mem::take(&mut done.replacements),&mut done.error);
        let host=&mut self.palettes.electrical.project;
        if let Some(preview)=done.preview{host.preview=Some(preview);}
        if let Some(projects)=done.browser_projects{host.browser_projects=projects;host.state.choose_project=true;host.state.form=None;host.state.filter.clear();}
        if done.clear_form&&done.error.is_none(){host.state.form=None;}
        // Cada conclusão registra o próprio erro uma vez; as verificações periódicas das
        // fontes vão por `ProjectMsg::Checked` e não reemitem o erro que já está no painel.
        let fresh=done.error.clone();
        host.status=done.status;host.error=done.error;
        if done.close{
         host.session=None;host.functions.clear();host.state=Default::default();host.undo.clear();host.redo.clear();host.surf=None;
        }
        if let Some(path)=done.removed_recent{sheet_tabs::forget(&path);host.recents.retain(|entry|entry!=&path);host.browser_projects.retain(|(entry,_)|entry!=&path);}
        if let Some(session)=done.session {
          if host.session.as_ref().is_none_or(|old|old.repo!=session.repo){
           host.undo.clear();host.redo.clear();host.source_key=None;host.source_poll=None;
          }
          let path=session.repo.manifest.clone();sheet_tabs::learn(&path,&session.manifest);host.learned.insert(path.clone());host.recents.retain(|p|p!=&path);host.recents.insert(0,path);host.recents.truncate(20);
          host.functions=done.functions;host.function_display=done.function_display;host.session=Some(session);host.state.choose_project=false;
        }
        if done.invalidate_sources{host.source_key=None;}
        if let Some(key)=done.source_key{host.source_key=Some(key);host.source_poll=Some(iced::time::Instant::now());}
        if let Some(hit)=done.surf{host.surf=Some(hit);}
        if let Some((query,cursor))=done.surf_position{host.surf_query=query;host.surf_cursor=cursor;}
        if let Some((mode,update))=done.update{match mode{-1=>{host.undo.pop();host.redo.push(update.reversed());},2=>{host.redo.pop();host.undo.push(update);},_=>{host.undo.push(update);host.redo.clear();}}}
        let save_success=host.error.is_none();
        if let Some(error)=fresh{self.el_error(error);}
        self.save_config();
        if let Some((tags,wires,xref,title,start,ladders))=done.then_update{return self.project_update_drawings_options(tags,wires,xref,title,start,ladders);}
        if let Some((name,bytes))=done.artifact{return self.project_export(name,bytes);}
        if let Some((id,path,bytes))=done.opened {
          if self.file_jobs.opening.is_some(){self.el_error(crate::t!("Finish the current file open first").into_owned());return Task::none();}
          self.palettes.electrical.project.state.selected=Some(id);
          // Ativar uma folha do projeto que já está carregada precisa manter seu rascunho
          // e sua base persistida. Em particular, uma abertura na web não pode instalar
          // os bytes salvos por cima de um destino Surfer não salvo.
          if let Some(index)=self.tabs.iter().position(|tab|tab.current_path.as_ref().is_some_and(|p|p.to_string_lossy()==path)) {return self.update(Message::Tab(crate::ui::messages::TabMsg::Switch(index)));}
          self.palettes.electrical.project.bases.insert(path.clone(),project::hash(&bytes));
          {let _=bytes;return self.update(Message::FileOpen(crate::ui::messages::FileOpenMsg::OpenRecent(path.into())));}
        }
        if let Some(close)=save_close{return self.finish_project_save_close(close,save_success);}
      }
    }
    self.save_config();return Task::none();
  }
  // A prévia chega sem ocupar o projeto; vale mesmo com outra operação em andamento.
  if let ProjectMsg::Preview{id,preview,..}=message{if let Some(preview)=preview{host.preview=Some((id,preview));}return Task::none();}
  if host.busy&&!matches!(&message,ProjectMsg::Field{..}|ProjectMsg::FormPage{..}|ProjectMsg::Cancel{..}|ProjectMsg::Filter{..}|ProjectMsg::Fold{..}|ProjectMsg::Page{..}){return Task::none();}
  match message {
   ProjectMsg::Filter{text,..}=>host.state.filter=text,
   ProjectMsg::Fold{folder,..}=>{if !host.state.folded.remove(&folder){host.state.folded.insert(folder);}},
   ProjectMsg::Page{page,..}=>host.state.page=page.min(2),
   ProjectMsg::Select{id,..}=>{host.state.selected=Some(id.clone());return self.project_preview(id);},
   ProjectMsg::Planned{id,..}=>host.state.selected_function=Some(id),
   ProjectMsg::Field{index,value,..}=>{if let Some(field)=host.state.form.as_mut().and_then(|form|form.fields.get_mut(index)){field.value=value;}},
   ProjectMsg::FormPage{page,..}=>{if let Some(form)=&mut host.state.form{form.page=page.min(form.tabs.len().saturating_sub(1));}},
   // Cancelar fecha o formulário e o erro que ele deixou no topo do painel.
   ProjectMsg::Cancel{..}=>{host.state.form=None;host.state.choose_project=false;host.error=None;},
   ProjectMsg::Command{name,..}=>return self.project_command(&name,""),
   ProjectMsg::Submit{..}=>return self.project_submit(),
   ProjectMsg::Recent{path,..}=>return self.project_open(Some(path)),
   ProjectMsg::Open{id,..}=>return self.project_open_sheet(&id),
   ProjectMsg::Recover{id,..}=>return self.project_recover(&id),
   ProjectMsg::Done(_)|ProjectMsg::Preview{..}|ProjectMsg::Checked{..}=>{},
  }
  Task::none()
 }

 fn project_form(&mut self,command:&str,title:&str,fields:Vec<(&str,&str,String,usize)>,tabs:Vec<&str>){
   // Um formulário novo é uma operação nova: o erro da anterior sai do painel.
   self.palettes.electrical.project.state.choose_project=false;self.palettes.electrical.project.error=None;
   self.palettes.electrical.project.state.form=Some(ui::Form{command:command.into(),title:crate::t!(title).into_owned(),fields:fields.into_iter().map(|(key,label,value,page)|ui::Field{key:key.into(),label:label.into(),value,page,options:Vec::new()}).collect(),tabs:tabs.into_iter().map(String::from).collect(),page:0});
 }
 /// Troca o campo de texto `key` do formulário aberto por opções escolhíveis:
 /// (valor gravado, rótulo-fonte que a tela traduz).
 fn project_form_choices(&mut self,key:&str,options:&[(&str,&str)]){
   if let Some(field)=self.palettes.electrical.project.state.form.as_mut().and_then(|form|form.fields.iter_mut().find(|field|field.key==key)){
     field.options=options.iter().map(|(value,label)|(value.to_string(),label.to_string())).collect();
   }
 }
 fn project_command(&mut self,name:&str,args:&str)->Task<Message>{
  if self.palettes.electrical.project.busy{self.el_error(crate::t!("Project operation in progress").into_owned());return Task::none();}
  if self.lifecycle.read_only&&!matches!(name,"AEPROJECT"|"AEOPENPROJECT"|"AECLOSEPROJECT"|"AEPREV"|"AENEXT"|"AESURF"|"AESURFCONT"|"AEPROJECTPROPERTIES"|"AESHEETPROPERTIES") {self.el_error(crate::t!("Read-only session (--read-only): saving is disabled."));return Task::none();}
  self.set_electrical_panel(ElectricalPanelKind::Project,true);
  match name {
    "AEPROJECT"=>return Task::none(),
    "AEOPENPROJECT"=>return self.project_open((!args.is_empty()).then(||args.trim_matches('"').into())),
    "AEIMPORTPROJECT"=>return self.project_import_package(),
    "AEIMPORTWDP"=>return self.project_import_wdp(),
    "AENEWPROJECT"=>{self.project_form(name,"New Project",vec![("name","Name",crate::t!("Project").into_owned(),0),("path","Project file",args.trim_matches('"').into(),0)],vec![]);return Task::none();},
    _=>{},
  }
  let Some(session)=self.palettes.electrical.project.session.clone() else{self.el_error(crate::t!("Create or open an electrical project."));return Task::none();};
  match name {
   "AECLOSEPROJECT"=>return self.project_task(async move {session.close().await?;drop(session);Ok(Completion{close:true,status:crate::t!("Project closed").into_owned(),..Default::default()})}),
   "AEPROJECTPROPERTIES"=>{
    let defaults=&session.manifest.defaults;
    let value=|key:&str,fallback:&str|defaults.get(key).cloned().unwrap_or_else(||fallback.into());
    self.project_form(name,"Project Properties",vec![("name","Name",session.manifest.name.clone(),0),("description","Description",session.manifest.description.clone(),0),("folders","Folders",session.manifest.folders.join(";"),0),
      ("TAGFMT","Tag format",value("TAGFMT","%F%N"),1),("TAGMODE","Tag mode",value("TAGMODE","R").to_ascii_uppercase(),1),("FEATURE_SCL","Symbol scale",value("FEATURE_SCL","1"),1),
      ("WIREFMT","Wire number format",value("WIREFMT","%N"),2),("WIRE-START","Wire number start",value("WIRE-START","1"),2),
      ("XREFFMT","Cross-reference format",value("XREFFMT","%S-%N"),3),("OCS_STANDARD","Electrical standard",value("OCS_STANDARD","IEC"),4),
      ("RUNGDIST","Rung spacing",value("RUNGDIST","20"),5),("DLADW","Ladder width",value("DLADW","200"),5)],
      vec!["Project Settings","Components","Wire Numbers","Cross-References","Styles","Drawing Format"]);
    self.project_form_choices("OCS_STANDARD",&[("IEC","IEC"),("JIC","JIC")]);
    // Como no AutoCAD Electrical (Componentes → formato da tag): referência de linha ou sequencial.
    self.project_form_choices("TAGMODE",&[("R","Line reference"),("S","Sequential")]);
   }
   "AENEWSHEET"=>self.project_form(name,"New sheet",vec![("number","Sheet",(session.manifest.sheets.len()+1).to_string(),0),("description","Description",String::new(),0),("folder","Folder",String::new(),0),("template","Template drawing",String::new(),0)],vec![]),
   "AESHEETPROPERTIES"=>{
    let sheet=self.project_selected(&session);
    if let Some(sheet)=sheet {let sheet=sheet.clone();self.project_form(name,"Drawing Properties",vec![("number","Sheet",sheet.number,0),("drawing","Drawing",sheet.drawing,0),("description","Description",sheet.description,0),("folder","Folder",sheet.folder,0),("section","Section",sheet.section,0),("subsection","Sub-section",sheet.subsection,0),
      ("TAGFMT","Tag format (blank uses project)",sheet.overrides.get("TAGFMT").cloned().unwrap_or_default(),1),
      ("TAGMODE","Tag mode",sheet.overrides.get("TAGMODE").map(|v|v.to_ascii_uppercase()).unwrap_or_default(),1),
      ("FEATURE_SCL","Symbol scale",sheet.overrides.get("FEATURE_SCL").cloned().unwrap_or_default(),1),
      ("WIREFMT","Wire format (blank uses project)",sheet.overrides.get("WIREFMT").cloned().unwrap_or_default(),2),
      ("XREFFMT","Reference format (blank uses project)",sheet.overrides.get("XREFFMT").cloned().unwrap_or_default(),3),
      ("OCS_STANDARD","Electrical standard",sheet.overrides.get("OCS_STANDARD").cloned().unwrap_or_default(),4),
      ("RUNGDIST","Rung spacing (blank uses project)",sheet.overrides.get("RUNGDIST").cloned().unwrap_or_default(),5)],vec!["Project Settings","Components","Wire Numbers","Cross-References","Styles","Drawing Format"]);
      self.project_form_choices("OCS_STANDARD",&[("","Use project"),("IEC","IEC"),("JIC","JIC")]);
      self.project_form_choices("TAGMODE",&[("","Use project"),("R","Line reference"),("S","Sequential")]);}
   }
   "AEPREV"|"AENEXT"=>{let current=self.project_selected(&session).and_then(|s|session.manifest.sheets.iter().position(|x|x.id==s.id)).unwrap_or(0);let next=if name=="AEPREV"{current.saturating_sub(1)}else{(current+1).min(session.manifest.sheets.len().saturating_sub(1))};if let Some(sheet)=session.manifest.sheets.get(next){return self.project_open_sheet(&sheet.id.to_string());}}
   "AEMOVESHEETUP"|"AEMOVESHEETDOWN"|"AEREMOVESHEET"=>{
    if let Some(sheet)=self.project_selected(&session){let id=sheet.id.clone();let removing=name=="AEREMOVESHEET";let mut session=session;let mut next=session.manifest.clone();
     if name=="AEREMOVESHEET"{next.sheets.retain(|s|s.id!=id);}else{let _=next.move_sheet(&id,if name=="AEMOVESHEETUP"{-1}else{1});}
     return self.project_task(async move {let result=async{if removing{let functions:Vec<db::Function>=serde_json::from_value(session.repo.logical(&session.manifest,json!({"op":"functions"})).await?).map_err(|e|e.to_string())?;if functions.iter().any(|f|matches!(&f.placement,db::Placement::Placed{sheet,..} if *sheet==id)){return Err(crate::t!("Unplace logical functions before removing their sheet from the project").into_owned());}}session.save_manifest(next).await?;Ok(crate::t!("Project sheet list saved; drawing files were preserved").into_owned())}.await;Ok(Completion::mutation(session,result).await)});
    }
   }
   "AEADDDRAWINGS"=>return self.project_add_files(),
   "AEADDCURRENT"=>return self.project_add_current(),
   "AEREBUILDINDEX"=>return self.project_rebuild(),
   "AESAVEPROJECT"=>return self.project_save_all(),
   "AEZIPPROJECT"=>{if self.project_has_dirty(&session){self.el_error(crate::t!("Save project drawings before packaging."));return Task::none();}return self.project_task(async move{let (bytes,warnings)=copy::capture(&session,"").await?;let name=format!("{}.zip",session.manifest.name);let mut status=crate::t!("Project package captured").into_owned();if !warnings.is_empty(){status.push('\n');status.push_str(&copy::user_warnings(&warnings).join("\n"));}let mut done=Completion::session(session,Ok(status)).await;done.artifact=Some((name,bytes));Ok(done)});},
   "AECOPYPROJECT"=>self.project_form(name,"Copy project",vec![("name","Name",crate::tf!("{} copy",session.manifest.name).into_owned(),0),("path","Project file",args.trim_matches('"').into(),0),("pattern","Sheet filename pattern (blank keeps names)",String::new(),0)],vec![]),
   "AEEXPORTWDP"=>{
    // O seletor abre na pasta do projeto, e os caminhos das folhas são gravados
    // a partir do lugar escolhido para o WDP (ver `wdp::export_for`).
    let root=session.repo.root().to_path_buf();let name=format!("{}.wdp",session.manifest.name);
    return self.project_task(async move{
     let Some(file)=rfd::AsyncFileDialog::new().set_directory(&root).set_file_name(&name).add_filter(crate::t!("AutoCAD Electrical Project").into_owned(),&["wdp","WDP"]).save_file().await else{return Ok(Completion::default());};
     let warning=operations::export_wdp(&session,file.path())?;
     Ok(Completion::session(session,Ok(format!("{}\n{warning}",crate::t!("Project export saved")))).await)
    });
   },
   "AEPLANFUNCTION"=>self.project_form(name,"Planned Functions",vec![("tag","Component tag",String::new(),0),("symbol","Symbol","HCR1".into(),0),("description","Description",String::new(),0)],vec![]),
   "AESURF"|"AESURFCONT"=>{if !args.is_empty(){return self.project_surf(args.trim_matches('"').into());}if name=="AESURFCONT"&&!self.palettes.electrical.project.surf_query.is_empty(){return self.project_surf(self.palettes.electrical.project.surf_query.clone());}self.project_form("AESURF","Surfer",vec![("tag","Tag or signal code",String::new(),0)],vec![]);},
   "AEPROJUPDATE"|"AEUTILITIES"=>{
     // O formulário lembra os últimos valores aplicados (o número inicial não volta a 1).
     // O modo de tag vem das propriedades do projeto; trocá-lo aqui grava no projeto.
     let last=self.palettes.electrical.project.update_form.clone().unwrap_or_default();
     let remembered=|key:&str,fallback:&str|last.get(key).cloned().unwrap_or_else(||fallback.into());
     let mode=if project_tag_mode(&session.manifest)=="S"{"S"}else{"R"};
     self.project_form("AEPROJUPDATE","Update project",vec![("tags","Renumber components",remembered("tags","1"),0),("tagmode","Tag mode",mode.into(),0),("start","Starting number (sequential mode)",remembered("start","1"),0),("wires","Renumber wires",remembered("wires","1"),0),("ladders","Renumber ladder references",remembered("ladders","1"),0),("ladder_start","Starting ladder reference",remembered("ladder_start","100"),0),("ladder_increment","Ladder reference increment",remembered("ladder_increment","1"),0),("xref","Update references",remembered("xref","1"),0),("title","Update title blocks",remembered("title","1"),0)],vec![]);
     // Sim/Não escolhidos na tela; os valores continuam 1/0.
     for key in ["tags","wires","ladders","xref","title"]{self.project_form_choices(key,&[("1","Yes"),("0","No")]);}
     self.project_form_choices("tagmode",&[("R","Line reference"),("S","Sequential")]);},
   "AESETUPTITLEBLOCK"=>self.project_form(name,"Title block mapping",vec![("mapping","Attribute=project or sheet field",session.manifest.title_block.iter().map(|(k,v)|format!("{k}={v}")).collect::<Vec<_>>().join(";"),0)],vec![]),
   "AEUPDATETITLEBLOCK"=>return self.project_update_drawings(false,false,false,true,1),
   "AEDELETEPROJECT"=>self.project_form(name,"Delete project",vec![("confirm","Type project name to archive the project",String::new(),0)],vec![]),
   "AEPLACEFUNCTION"=>return self.project_place_function(),
   "AEUNPLACEFUNCTION"=>return self.project_unplace_function(),
   "AEPROJECTUNDO"|"AEPROJECTREDO"=>return self.project_undo(name=="AEPROJECTREDO"),
   _=>{},
  }Task::none()
 }
 fn project_selected<'a>(&self,session:&'a Session)->Option<&'a project::Sheet>{self.palettes.electrical.project.state.selected.as_ref().and_then(|id|session.manifest.sheets.iter().find(|s|s.id.to_string()==*id))}
}

impl OpenCADStudio {
 pub(in crate::app) fn project_tracks_path(&self,path:&std::path::Path)->bool{
  self.palettes.electrical.project.session.as_ref().is_some_and(|session|session.manifest.sheets.iter().any(|sheet|drawings::source(session,sheet)==path.to_string_lossy()))
 }
 pub(in crate::app) fn project_adopt_opened_base(&mut self,index:usize,path:&std::path::Path,confirmed:Option<String>){
  let path=path.to_string_lossy().into_owned();let host=&mut self.palettes.electrical.project;
  let pending=host.bases.remove(&path);if let Some(hash)=confirmed.or(pending){let tab=&self.tabs[index];host.document_bases.insert((tab.id,tab.document_generation),DocumentBase{path,hash});}
 }
 /// AEXREF (`signals` falso) e AEUPDATESIGREF atualizam as referências de todo o projeto.
 pub(in crate::app::electrical) fn project_references(&mut self,signals:bool)->Option<Task<Message>>{
  self.palettes.electrical.project.session.as_ref()?;
  if self.lifecycle.read_only||self.palettes.electrical.project.busy{self.el_error(crate::t!("Project is busy or read-only").into_owned());return Some(Task::none());}
  let operation=if signals{mutations::Publish::Signals}else{mutations::Publish::References};
  Some(self.project_update_drawings_plan(false,false,true,false,1,None,false,operation))
 }
 pub(in crate::app::electrical) fn project_drawing_properties(&mut self,index:usize)->Option<Task<Message>>{
  let session=self.palettes.electrical.project.session.as_ref()?;let path=self.tabs[index].current_path.as_ref()?.to_string_lossy();let id=session.manifest.sheets.iter().find(|s|drawings::source(session,s)==path)?.id.to_string();self.palettes.electrical.project.state.selected=Some(id);Some(self.project_command("AESHEETPROPERTIES",""))
 }
 pub(in crate::app) fn project_observe(&mut self)->Task<Message>{
  self.project_learn_recents();
  let host=&mut self.palettes.electrical.project;
  host.document_bases.retain(|(id,generation),_|self.tabs.iter().any(|t|t.id==*id&&t.document_generation==*generation));
  // O núcleo deduz o estado modificado a partir do conteúdo de fato confirmado no disco.
  // Desfazer/Refazer podem restaurar esse conteúdo numa revisão monotônica mais nova. Mantém
  // as verificações de revisão/época para a posse da continuação; nunca sobrescreve o estado
  // modificado a partir de uma comparação de revisões aqui. Os hashes das fontes ainda validam as bases em disco.
  if let Some((path,guid))=host.surf.clone(){if let Some(tab)=self.tabs.iter_mut().find(|tab|tab.current_path.as_ref().is_some_and(|p|p.to_string_lossy()==path)){
   let handles:Vec<_>=tab.scene.session.document.entities().filter(|e|super::drawing::record_of(e).is_some_and(|r|drawings::has_guid(&r,&guid))).map(|e|e.common().handle).collect();
   if !handles.is_empty(){tab.scene.select_entities(&handles);tab.scene.zoom_to_entities(&handles);host.surf=None;}
  }}
  if host.busy||self.lifecycle.read_only{return Task::none();}
  let Some(session)=host.session.clone()else{host.observed.clear();return Task::none();};
  let mut current:Vec<_>=session.manifest.sheets.iter().filter_map(|sheet|{let path=drawings::source(&session,sheet);self.tabs.iter().find(|tab|tab.current_path.as_ref().is_some_and(|p|p.to_string_lossy()==path)).map(freshness::observed)}).collect();current.sort_unstable_by_key(|entry|entry.0);
  let host=&mut self.palettes.electrical.project;
  host.observed.sort_unstable_by_key(|entry|entry.0);
  if host.observed==current{
   if let Some(expected)=host.source_key.clone(){
    if host.checks==0&&host.source_poll.is_none_or(|last|last.elapsed()>=std::time::Duration::from_secs(5)){
     host.source_poll=Some(iced::time::Instant::now());
     return self.project_check(async move{let checked=freshness::key(&session).await;let reason=match checked{Ok(found) if found==expected=>None,Ok(_)=>Some(crate::t!("Project source changed outside the active session; rebuild the index").into_owned()),Err(error)=>Some(error)};
      match reason{None=>(None,false),Some(reason)=>(session.stale(&reason).await.err().or(Some(reason)),true)}});
    }
   }return Task::none();
  }
  // Só uma mudança de conteúdo desatualiza o índice; zoom, troca de aba e abrir
  // ou fechar uma folha sem alterações não pedem reconstrução.
  let changed=freshness::content_changed(&host.observed,&current);host.observed=current;
  if !changed{return Task::none();}
  host.status=crate::t!("Project index requires rebuild").into_owned();
  self.project_check(async move{(session.stale(crate::t!("Open project drawings changed, closed, or changed Undo/Redo state; rebuild the index").as_ref()).await.err(),false)})
 }
 /// Manutenção do índice em segundo plano (verificação das fontes, marca de
 /// desatualizado). Não ocupa o projeto nem troca a época: o formulário aberto
 /// continua com o mesmo estado e os botões continuam ativos. A trava `gate`
 /// mantém a ordem com as operações do projeto, e o resultado é descartado se
 /// uma operação começou depois (ela já leva em conta o estado das fontes).
 fn project_check<F>(&mut self,future:F)->Task<Message>
 where F:std::future::Future<Output=(Option<String>,bool)>+iced_runtime::futures::MaybeSend+'static {
   let host=&mut self.palettes.electrical.project;host.checks+=1;
   let epoch=host.epoch;let gate=host.gate.clone();
   Task::perform(async move{let _turn=gate.lock().await;future.await},move|(error,invalidate)|Message::ElectricalProject(ProjectMsg::Checked{epoch,error,invalidate}))
 }
}

fn start(app:&mut OpenCADStudio,text:&str,_i:usize)->Option<Task<Message>>{
 let (name,args)=text.trim().split_once(char::is_whitespace).unwrap_or((text.trim(),""));
 Some(app.project_command(&name.to_ascii_uppercase(),args.trim()))
}
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEPROJECT","AENEWPROJECT","AEOPENPROJECT","AECLOSEPROJECT","AEPROJECTPROPERTIES","AEADDDRAWINGS","AEADDCURRENT","AENEWSHEET","AESHEETPROPERTIES","AEMOVESHEETUP","AEMOVESHEETDOWN","AEREMOVESHEET","AEPREV","AENEXT","AESAVEPROJECT","AEREBUILDINDEX","AEPROJUPDATE","AEUTILITIES","AESETUPTITLEBLOCK","AEUPDATETITLEBLOCK","AECOPYPROJECT","AEZIPPROJECT","AEDELETEPROJECT","AEIMPORTPROJECT","AEIMPORTWDP","AEEXPORTWDP","AESURF","AESURFCONT","AEPLANFUNCTION","AEPLACEFUNCTION","AEUNPLACEFUNCTION","AEPROJECTUNDO","AEPROJECTREDO"],start));
