use super::*;
use super::super::{drawing,signals};
use project::updates::{Update,FileChange};
use document::{Document,EntityType,Handle};
use ocs_electrical::{symbols::{Role,Contact},signals::SignalKind};
use std::collections::{HashMap,HashSet};

fn change(doc:&mut Document,key:u64,values:&[(&str,String)]) {
 if let Some(EntityType::Insert(insert))=doc.get_entity_mut(Handle::new(key)){drawing::set_attributes(insert,values);}
}
fn update_documents(session:&Session,docs:&mut [drawings::SheetDocument],tags:bool,wires:bool,xref:bool,title:bool,start:u32,functions:&[db::Function],ladders:Option<(u32,u32)>,inherit_modes:bool)->Result<(),String>{
 // Resolve a herança atual antes de expandir tags ou quaisquer referências.
 for source in docs.iter_mut(){drawings::apply_settings(&mut source.doc,&session.manifest.effective(&source.sheet));}
 if let Some((first,increment))=ladders{renumber::ladders(docs,first,increment)?;}
 let mut taken:HashSet<String>=functions.iter().filter(|f|matches!(f.placement,db::Placement::Unplaced)).filter_map(|f|f.properties.get("TAG1").or_else(||f.properties.get("TAG2"))).map(|s|s.to_ascii_uppercase()).collect();
 // Pais fixos posicionados são reservas antes que qualquer pai normal aloque.
 // Mantém seu texto do autor; funções não posicionadas e duplicatas genuínas continuam
 // conflitos da verificação prévia, independentes da ordem de iteração do manifesto/CAD.
 if tags {
  let mut fixed_reservations=HashSet::new();
  for source in docs.iter(){let snapshot=drawing::read(&source.doc);
   for c in snapshot.schematic.components.iter().filter(|c|c.role==Role::Parent&&!c.tag.is_empty()&&snapshot.fixed_tags.get(&c.key).copied().unwrap_or(false)){
    let key=c.tag.to_ascii_uppercase();
    if !fixed_reservations.insert(key.clone()){return Err(crate::tf!("Duplicate parent tag {} in project",c.tag).into_owned());}
    if !taken.insert(key){let tag=&c.tag;return Err(crate::tf!("Tag conflicts with a planned function: {tag}").into_owned());}
   }
  }
 }
 let mut renames=HashMap::new();let mut number=start;let mut family_counters=HashMap::new();
 for source in docs.iter(){let snapshot=drawing::read(&source.doc);for c in &snapshot.schematic.components{if c.role==Role::Parent&&!c.tag.is_empty(){
  let old=c.tag.to_ascii_uppercase();if renames.contains_key(&old){return Err(crate::tf!("Duplicate parent tag {} in project",c.tag).into_owned());}
  let mut tag=c.tag.clone();if tags&&!snapshot.fixed_tags.get(&c.key).copied().unwrap_or(false){
   if inherit_modes{tag=renumber::tag(&snapshot.schematic.settings,&c.family,snapshot.schematic.component_ref(c),&taken,start,&mut family_counters)?;}
   else{loop{tag=snapshot.schematic.settings.expand(&snapshot.schematic.settings.tag_format,&c.family,&number.to_string());number=number.checked_add(1).ok_or(crate::t!("Component numbering overflow").into_owned())?;if !taken.contains(&tag.to_ascii_uppercase()){break;}}}
  }
  // Sua própria reserva já é válida; todo outro pai precisa reivindicar uma
  // tag livre. Pais duplicados do autor continuam rejeitados pelas renomeações acima.
  let reserved_fixed=tags&&snapshot.fixed_tags.get(&c.key).copied().unwrap_or(false);
  if !reserved_fixed&&!taken.insert(tag.to_ascii_uppercase()){return Err(crate::tf!("Tag conflicts with a planned function: {tag}").into_owned());}renames.insert(old,tag);
 }}}
 for source in docs.iter_mut(){let snapshot=drawing::read(&source.doc);
  if tags {for c in &snapshot.schematic.components{if let Some(tag)=renames.get(&c.tag.to_ascii_uppercase()){change(&mut source.doc,c.key,&[(if c.role==Role::Child{"TAG2"}else{"TAG1"},tag.clone())]);}}}
 }
 // Resolve referências de todas as folhas, usando a localização de cada folha.
 let snapshots:Vec<_>=docs.iter().map(|d|drawing::read(&d.doc)).collect();
 let mut parents=HashMap::<String,(String,String)>::new();let mut children=HashMap::<String,Vec<(Option<Contact>,String)>>::new();
 for (i,snapshot) in snapshots.iter().enumerate(){for c in &snapshot.schematic.components{
  if c.tag.is_empty()||c.is_terminal(){continue;}
  let reference=snapshot.schematic.component_ref(c).map(|n|n.to_string()).unwrap_or_else(||"?".into());
  let location=snapshot.schematic.settings.xref_format.replace("%S",&docs[i].sheet.number).replace("%N",&reference);
  if c.role==Role::Parent{parents.insert(c.tag.to_ascii_uppercase(),(location,docs[i].sheet.number.clone()));}else{children.entry(c.tag.to_ascii_uppercase()).or_default().push((c.contact,location));}
 }}
 let arrows:Vec<_>=docs.iter().enumerate().flat_map(|(i,d)|signals::read_arrows(&d.doc).into_iter().map(move|a|(i,a))).collect();
 let wire_plan=if wires{if inherit_modes{renumber::wires_inherited(&snapshots,&arrows,start)?}else{renumber::wires(&snapshots,&arrows,start)?}}else{renumber::WirePlan::default()};
 for (i,source) in docs.iter_mut().enumerate(){let snapshot=&snapshots[i];
  if xref{for c in &snapshot.schematic.components{
   let key=c.tag.to_ascii_uppercase();let values=if c.role==Role::Child{vec![("XREF",parents.get(&key).map(|p|p.0.clone()).unwrap_or_default())]}else{
    let list=|want|children.get(&key).into_iter().flatten().filter(|(contact,_)|*contact==want).map(|(_,location)|location.clone()).collect::<Vec<_>>().join(",");
    vec![("XREF",list(None)),("XREFNO",list(Some(Contact::No))),("XREFNC",list(Some(Contact::Nc)))]};change(&mut source.doc,c.key,&values);
  }
  for (_,arrow) in arrows.iter().filter(|(sheet,_)|*sheet==i){
   let code=arrow.code.trim();
   let peers:Vec<_>=arrows.iter().filter(|(sheet,other)|(*sheet!=i||other.key!=arrow.key)&&!code.is_empty()&&other.code.trim().eq_ignore_ascii_case(code)&&other.kind!=arrow.kind).collect();
   if arrow.kind==SignalKind::Destination&&peers.len()>1{return Err(crate::tf!("Multiple signal sources for {}",arrow.code).into_owned());}
   let references=peers.iter().map(|(sheet,other)|{let schematic=&snapshots[*sheet].schematic;let reference=schematic.line_ref(other.at).map(|n|n.to_string()).unwrap_or_else(||"?".into());schematic.settings.xref_format.replace("%S",&docs_sheet_number(session,*sheet)).replace("%N",&reference)}).collect::<Vec<_>>().join(",");
   change(&mut source.doc,arrow.key,&[("XREF",references)]);
  }}
  if wires{let networks=snapshot.networks();
   for (n,net) in networks.iter().enumerate(){let Some(text)=wire_plan.networks.get(&(i,n)).cloned()else{continue;};
    let contains=|at|net.wires.iter().any(|w|ocs_electrical::geom::on_segment(at,snapshot.schematic.wires[*w].a,snapshot.schematic.wires[*w].b,0.05));
    let markers:Vec<_>=snapshot.wire_numbers.iter().filter(|m|contains(m.at)).collect();
    if !markers.is_empty(){for marker in markers{if !marker.fixed{change(&mut source.doc,marker.handle.value(),&[("WIRENO",text.clone())]);}}}
    else if let Some((_,rotation,wire))=snapshot.schematic.label_spot(net){
     let block=if rotation==0.0{drawing::WIRENO_H}else{drawing::WIRENO_V};
     if source.doc.block_records.get(block).is_none(){let mut definition=document::entities::AttributeDefinition::new("WIRENO".into(),crate::t!("Wire number").into_owned(),String::new());definition.height=snapshot.schematic.settings.text_height;crate::entities::doc_edit::define_block_raw_doc(&mut source.doc,block,document::types::Vector3::ZERO,&[EntityType::AttributeDefinition(definition)]);}
     let wire=&snapshot.schematic.wires[wire];let at=ocs_electrical::geom::p((wire.a.x+wire.b.x)/2.0,(wire.a.y+wire.b.y)/2.0);let values=HashMap::from([("WIRENO".into(),text)]);let mut entity=EntityType::Insert(drawing::make_insert(&source.doc,block,at,1.0,"WIRENO",&values));drawing::set_record(&mut entity,&ocs_electrical::record::Record::new("WIRENO",&project::guid()?.to_string()));source.doc.add_entity(entity).map_err(|e|e.to_string())?;
    }
   }
  }
  if title {let values:Vec<_>=session.manifest.title_block.iter().map(|(attribute,field)|{let value=match field.as_str(){"PROJECT_NAME"=>session.manifest.name.clone(),"PROJECT_DESCRIPTION"=>session.manifest.description.clone(),"SHEET_NUMBER"=>source.sheet.number.clone(),"SHEET_DESCRIPTION"=>source.sheet.description.clone(),"DRAWING"=>source.sheet.drawing.clone(),_=>session.manifest.effective(&source.sheet).get(field).cloned().unwrap_or_default()};(attribute.clone(),value)}).collect();
   let handles:Vec<_>=source.doc.entities().filter_map(|e|match e{EntityType::Insert(ins) if ins.block_name!=drawing::WD_M&&drawing::record_of(e).is_none()&&ins.attributes.iter().any(|a|session.manifest.title_block.keys().any(|k|k.eq_ignore_ascii_case(&a.tag)))=>Some(ins.common.handle.value()),_=>None}).collect();
   for key in handles{let refs:Vec<_>=values.iter().map(|(k,v)|(k.as_str(),v.clone())).collect();change(&mut source.doc,key,&refs);}
  }
 }
 if wires{for (i,arrow) in &arrows{if let Some(number)=wire_plan.signals.get(&(*i,arrow.key)){change(&mut docs[*i].doc,arrow.key,&[("WIRENO",number.clone())]);}}}
 Ok(())
}
fn docs_sheet_number(session:&Session,index:usize)->String{session.manifest.sheets[index].number.clone()}
async fn published_replacements(session:&Session,update:&Update,snapshots:&[drawings::Snapshot])->Result<Vec<Replacement>,String>{
 let mut replacements=vec![];for file in &update.files{if session.repo.read(&file.path).await.is_ok_and(|b|b==file.after){if let Some(snapshot)=snapshots.iter().find(|s|s.sheet==file.sheet){
  let fingerprint=drawings::publication_fingerprint(&session.repo.root().join(&file.path),&file.after)?;
  if session.repo.read(&file.path).await?!=file.after{return Err(crate::t!("Project drawing changed after publication; the open draft was preserved").into_owned());}
   let published_path=session.repo.root().join(&file.path).to_string_lossy().into_owned();
  replacements.push(Replacement{identity:snapshot.identity.clone(),path:published_path,document:drawings::parse(&file.path,file.after.clone()).await?,hash:project::hash(&file.after),fingerprint});}}}Ok(replacements)
}

/// Publica um pacote de recuperação portável para CAD antes de remover este manifesto.
/// A API de arquivo bruto do domínio continua disponível para chamadores sem codec.
pub(super) async fn archive_portable(session:&Session)->Result<(String,Vec<String>),String>{
 let before=freshness::key(session).await?;
 let (bytes,warnings)=copy::capture(session,"").await?;
 if freshness::key(session).await?!=before{return Err(crate::t!("Project sources changed during archive preparation; manifest preserved").into_owned());}
 let archive=loop{let name=format!("recovery-{}.zip",project::guid()?);if !session.repo.exists(&name).await?{break name;}};
 session.repo.write(&archive,&bytes,None,true).await?;
 let saved=session.repo.read(&archive).await?;
 if project::hash(&saved)!=project::hash(&bytes){return Err(crate::t!("Recovery ZIP could not be verified; project manifest preserved").into_owned());}
 let files=project::package::decode(&saved)?;let manifest=project::Manifest::parse(&files["project.ocep"])?;
 if manifest.id!=session.manifest.id{return Err(crate::t!("Recovery ZIP identity mismatch; project manifest preserved").into_owned());}
 let path=session.repo.root().join(&archive).to_string_lossy().into_owned();
 let removal=async{if freshness::key(session).await?!=before{return Err(crate::t!("Project source changed after recovery ZIP publication").into_owned());}session.repo.remove(session.repo.filename()?,&session.manifest_hash).await}.await;
 removal.map_err(|error:String|crate::tf!("{error}; original project preserved, verified recovery ZIP retained: {path}").into_owned())?;
 Ok((path,warnings))
}

/// Operações que publicam desenhos do projeto. Cada uma pede para salvar as folhas
/// abertas com o seu próprio texto (antes todas falavam em compactar).
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(in crate::app) enum Publish{Update,References,Signals,TitleBlocks,Recover,Place,Unplace,Undo,Redo,Archive}
impl Publish{
 pub(super) fn save_first(self)->String{
  match self{
   Self::Update=>crate::t!("Save project drawings before updating the project."),
   Self::References=>crate::t!("Save project drawings before updating cross-references."),
   Self::Signals=>crate::t!("Save project drawings before updating signal references."),
   Self::TitleBlocks=>crate::t!("Save project drawings before updating title blocks."),
   Self::Recover=>crate::t!("Save project drawings before recovering the project operation."),
   Self::Place=>crate::t!("Save project drawings before placing the function."),
   Self::Unplace=>crate::t!("Save project drawings before unplacing the function."),
   Self::Undo=>crate::t!("Save project drawings before undoing the project operation."),
   Self::Redo=>crate::t!("Save project drawings before redoing the project operation."),
   Self::Archive=>crate::t!("Save project drawings before deleting the project."),
  }.into_owned()
 }
 /// O tipo gravado na tarefa preparada, de volta à operação que a pediu.
 pub(super) fn of_kind(kind:&str)->Self{match kind{"place_function"=>Self::Place,"unplace_function"=>Self::Unplace,"undo_project"=>Self::Undo,"redo_project"=>Self::Redo,_=>Self::Update}}
}

impl OpenCADStudio {
 /// Motivo de uma operação não ter começado: no painel e na linha de comando,
 /// para que nenhum Aplicar termine sem resposta.
 pub(super) fn project_refuse(&mut self,text:String){self.palettes.electrical.project.error=Some(text.clone());self.el_error(text);}
 pub(super) fn project_mutation_ready(&mut self,session:&Session,operation:Publish)->bool{
  if self.project_has_dirty(session){self.project_refuse(operation.save_first());return false;}
  if self.project_snapshots(session).iter().any(|s|self.tabs.iter().any(|t|t.id==s.identity.tab&&(t.edit_lock_conflict||t.recovery_save_as_required||t.edit_lease.is_none()))){self.el_error(crate::t!("A project drawing is locked or requires Save As").into_owned());return false;}
  true
 }
 pub(super) fn project_commit_update(&mut self,mut session:Session,update:Update,kind:&str,mode:i8)->Task<Message>{
  let snapshots=match self.project_capture_snapshots(&session){Ok(value)=>value,Err(error)=>{self.el_error(error);return Task::none();}};let kind=kind.to_string();
  self.project_task(async move{
   let _leases:Vec<_>=update.files.iter().filter(|f|!snapshots.iter().any(|s|s.sheet==f.sheet)).map(|f|crate::io::edit_lock::EditLease::acquire(&session.repo.root().join(&f.path)).map_err(|e|e.to_string())).collect::<Result<_,_>>()?;
   let result=async{let id=session.queue_update(&kind,update.clone()).await?;session.recover_update(&id).await?;Ok(crate::t!("Project operation applied").into_owned())}.await;
   // Mesmo quando a conclusão no SQLite falhou, reflete todo arquivo realmente
   // publicado; a tarefa durável guarda o resto para recuperação explícita.
   let replacements=published_replacements(&session,&update,&snapshots).await?;
   // O índice acompanha os desenhos publicados: sem isso o painel pedia para
   // reconstruir depois de toda atualização que deu certo.
   let mut result=result;let mut source_key=None;
   if let Ok(status)=&mut result{match drawings::reindex_saved(&session).await{Ok(key)=>source_key=Some(key),Err(_)=>{status.push('\n');status.push_str(&crate::t!("Project index requires rebuild"));}}}
   let success=result.is_ok();let mut done=Completion::mutation(session,result).await;done.replacements=replacements;done.source_key=source_key;if success{done.update=Some((mode,update));}Ok(done)
  })
 }
 pub(super) fn project_update_drawings(&mut self,tags:bool,wires:bool,xref:bool,title:bool,start:u32)->Task<Message>{
  // Operações internas legadas pedem explicitamente numeração sequencial.
  // Este invólucro não é o caminho de modo herdado do formulário público AEPROJUPDATE.
  let operation=match (tags||wires,xref,title){(false,true,false)=>Publish::References,(false,false,true)=>Publish::TitleBlocks,_=>Publish::Update};
  self.project_update_drawings_plan(tags,wires,xref,title,start,None,false,operation)
 }
 pub(super) fn project_update_drawings_options(&mut self,tags:bool,wires:bool,xref:bool,title:bool,start:u32,ladders:Option<(u32,u32)>)->Task<Message>{
  self.project_update_drawings_plan(tags,wires,xref,title,start,ladders,true,Publish::Update)
 }
 pub(super) fn project_update_drawings_plan(&mut self,tags:bool,wires:bool,xref:bool,title:bool,start:u32,ladders:Option<(u32,u32)>,inherit_modes:bool,operation:Publish)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};if !self.project_mutation_ready(&session,operation){return Task::none();}
  let snapshots=match self.project_capture_snapshots(&session){Ok(value)=>value,Err(error)=>{self.el_error(error);return Task::none();}};let captured=snapshots.iter().map(|snapshot|snapshot.identity.clone()).collect();let functions=self.palettes.electrical.project.functions.clone();
  self.project_task(async move{
   let mut docs=drawings::load(&session,snapshots.clone()).await?;update_documents(&session,&mut docs,tags,wires,xref,title,start,&functions,ladders,inherit_modes)?;
   let mut update=Update{files:vec![],forward:vec![],reverse:vec![]};
   for source in docs {let after=ocs_save::serialize_document(&source.doc,if source.sheet.path.ends_with(".dxf"){"dxf"}else{"dwg"})?;update.files.push(FileChange{sheet:source.sheet.id,path:source.sheet.path,before:source.source_bytes,after});}
   // Preparação e publicação são mensagens separadas: a thread principal
   // confere de novo cada revisão aberta antes de executar a gravação durável.
   Ok(Completion{prepared:Some((session,update,"project_update".into(),captured)),..Default::default()})
  })
 }
 pub(super) fn project_apply_task(&mut self,id:db::Guid)->Task<Message>{
  let Some(mut session)=self.palettes.electrical.project.session.clone()else{return Task::none();};if !self.project_mutation_ready(&session,Publish::Recover){return Task::none();}
  let snapshots=match self.project_capture_snapshots(&session){Ok(value)=>value,Err(error)=>{self.el_error(error);return Task::none();}};
  self.project_task(async move{
   let task:db::PendingTask=serde_json::from_value(session.repo.logical(&session.manifest,json!({"op":"task","guid":id})).await?).map_err(|e|e.to_string())?;let planned:Update=serde_json::from_str(&task.payload).map_err(|e|e.to_string())?;
   if task.state!=db::TaskState::Done{for file in &planned.files{drawings::parse(&file.path,file.after.clone()).await?;}}
   let _leases:Vec<_>=planned.files.iter().filter(|f|!snapshots.iter().any(|s|s.sheet==f.sheet)).map(|f|crate::io::edit_lock::EditLease::acquire(&session.repo.root().join(&f.path)).map_err(|e|e.to_string())).collect::<Result<_,_>>()?;
   let result=session.recover_update(&id).await;let replacements=match &result{Ok(update)=>published_replacements(&session,update,&snapshots).await?,Err(_)=>vec![]};let mut done=Completion::mutation(session,result.map(|_|crate::t!("Project operation recovered").into_owned())).await;done.replacements=replacements;Ok(done)})
 }
 pub(super) fn project_place_function(&mut self)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};if !self.project_mutation_ready(&session,Publish::Place){return Task::none();}
  let Some(function)=self.palettes.electrical.project.functions.iter().find(|f|Some(&f.guid.to_string())==self.palettes.electrical.project.state.selected_function.as_ref()).cloned()else{self.project_refuse(crate::t!("Select a planned function first").into_owned());return Task::none();};
  if !matches!(function.placement,db::Placement::Unplaced){self.el_error(crate::t!("Function is already placed").into_owned());return Task::none();}
  let Some(sheet)=self.project_selected(&session).cloned()else{self.el_error(crate::t!("Select a project sheet first").into_owned());return Task::none();};
  let Some(form)=self.palettes.electrical.project.state.form.as_ref().filter(|f|f.command=="AEPLACEFUNCTION")else{self.project_form("AEPLACEFUNCTION","Place function",vec![("x","X","0".into(),0),("y","Y","0".into(),0)],vec![]);return Task::none();};
  let point=|key:&str|form.fields.iter().find(|f|f.key==key).and_then(|f|f.value.parse::<f64>().ok()).filter(|v|v.is_finite());
  let (Some(x),Some(y))=(point("x"),point("y"))else{self.el_error(crate::t!("Enter finite drawing coordinates").into_owned());return Task::none();};
  let captured=match self.project_capture_identities(&session){Ok(value)=>value,Err(error)=>{self.el_error(error);return Task::none();}};
   self.project_task(async move{
   let before=session.repo.read(&sheet.path).await?;let mut doc=drawings::parse(&sheet.path,before.clone()).await?;
   let (symbol,vertical)=ocs_electrical::symbols::find(&function.definition).ok_or(crate::t!("Unknown planned function symbol").into_owned())?;let oriented=symbol.oriented(vertical);
   drawings::apply_settings(&mut doc,&session.manifest.effective(&sheet));
   if doc.block_records.get(&oriented.block).is_none(){let mut entities:Vec<_>=oriented.prims.iter().map(|p|drawing::entity(p,"0")).collect();entities.extend(oriented.attrs.iter().map(|a|EntityType::AttributeDefinition(drawing::attdef(a))));crate::entities::doc_edit::define_block_raw_doc(&mut doc,&oriented.block,document::types::Vector3::ZERO,&entities);}
   let scale=drawing::read(&doc).schematic.settings.symbol_scale;let mut properties:HashMap<String,String>=function.properties.iter().map(|(k,v)|(k.to_ascii_uppercase(),v.clone())).collect();if !properties.contains_key(symbol.tag_attr()){if let Some(tag)=properties.get("TAG1").or_else(||properties.get("TAG2")).cloned(){properties.insert(symbol.tag_attr().into(),tag);}}let mut entity=EntityType::Insert(drawing::make_insert(&doc,&oriented.block,ocs_electrical::geom::p(x,y),scale,"SYMS",&properties));
   let representation=project::guid()?;let record=ocs_electrical::record::Record::new("COMPONENT",&representation.to_string()).with("FUNCTION",function.guid.to_string());drawing::set_record(&mut entity,&record);doc.add_entity(entity).map_err(|e|e.to_string())?;
   let mut placed=function.clone();placed.placement=db::Placement::Placed{sheet:sheet.id.clone(),representation};
   let represented:HashSet<_>=oriented.attrs.iter().map(|a|a.tag.to_ascii_uppercase()).chain(["TAG1".into(),"TAG1F".into(),"TAG2".into()]).collect();placed.properties.retain(|key,_|!represented.contains(&key.to_ascii_uppercase()));
   let after=ocs_save::serialize_document(&doc,if sheet.path.ends_with(".dxf"){"dxf"}else{"dwg"})?;
   let update=Update{files:vec![FileChange{sheet:sheet.id,path:sheet.path,before,after}],forward:vec![db::LogicalOp::PutFunction(placed)],reverse:vec![db::LogicalOp::PutFunction(function)]};
   Ok(Completion{prepared:Some((session,update,"place_function".into(),captured)),..Default::default()})
  })
 }
 pub(super) fn project_unplace_function(&mut self)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};if !self.project_mutation_ready(&session,Publish::Unplace){return Task::none();}
  let Some(function)=self.palettes.electrical.project.functions.iter().find(|f|Some(&f.guid.to_string())==self.palettes.electrical.project.state.selected_function.as_ref()).cloned()else{self.project_refuse(crate::t!("Select a planned function first").into_owned());return Task::none();};
  let db::Placement::Placed{sheet,representation}=&function.placement else{self.project_refuse(crate::t!("Function is not placed").into_owned());return Task::none();};let Some(sheet)=session.manifest.sheets.iter().find(|s|&s.id==sheet).cloned()else{return Task::none();};let representation=representation.to_string();
  let captured=match self.project_capture_identities(&session){Ok(value)=>value,Err(error)=>{self.el_error(error);return Task::none();}};
   self.project_task(async move{let before=session.repo.read(&sheet.path).await?;let mut doc=drawings::parse(&sheet.path,before.clone()).await?;let handle=doc.entities().find(|e|drawing::record_of(e).is_some_and(|r|drawings::has_guid(&r,&representation))).map(|e|e.common().handle).ok_or(crate::t!("Function representation is missing; drawing was preserved").into_owned())?;
   let mut unplaced=function.clone();if let Some(EntityType::Insert(insert))=doc.get_entity(handle){unplaced.properties.extend(insert.attributes.iter().map(|a|(a.tag.clone(),a.value.clone())));unplaced.definition=insert.block_name.clone();}unplaced.placement=db::Placement::Unplaced;doc.remove_entity(handle);
   let mut forward=vec![db::LogicalOp::PutFunction(unplaced.clone())];let mut reverse=vec![db::LogicalOp::PutFunction(function.clone())];
   if function.role==db::FunctionRole::Main{if let Some(id)=&function.device{let original:db::Device=serde_json::from_value(session.repo.logical(&session.manifest,json!({"op":"device","guid":id})).await?).map_err(|e|e.to_string())?;let mut device=original.clone();if let Some(tag)=unplaced.properties.get("TAG1").or_else(||unplaced.properties.get("TAG2")){device.refdes=tag.clone();}forward.push(db::LogicalOp::PutDevice(device));reverse.push(db::LogicalOp::PutDevice(original));}}
   let after=ocs_save::serialize_document(&doc,if sheet.path.ends_with(".dxf"){"dxf"}else{"dwg"})?;let update=Update{files:vec![FileChange{sheet:sheet.id,path:sheet.path,before,after}],forward,reverse};Ok(Completion{prepared:Some((session,update,"unplace_function".into(),captured)),..Default::default()})
  })
 }
 pub(super) fn project_undo(&mut self,redo:bool)->Task<Message>{let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};if !self.project_mutation_ready(&session,if redo{Publish::Redo}else{Publish::Undo}){return Task::none();}let host=&self.palettes.electrical.project;let update=if redo{host.redo.last().cloned()}else{host.undo.last().map(Update::reversed)};match update{Some(update)=>self.project_commit_update(session,update,if redo{"redo_project"}else{"undo_project"},if redo{2}else{-1}),None=>{self.project_refuse(if redo{crate::t!("Nothing to redo in the project")}else{crate::t!("Nothing to undo in the project")}.into_owned());Task::none()}}}
 pub(super) fn project_surf(&mut self,query:String)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};let snapshots=self.project_snapshots(&session);
  let previous=(self.palettes.electrical.project.surf_query.clone(),self.palettes.electrical.project.surf_cursor);
  self.project_task(async move{let docs=drawings::load(&session,snapshots).await?;let mut hits=vec![];for (i,source) in docs.iter().enumerate(){let index=drawings::index_sheet(&source.sheet,&source.doc,project::hash(&source.source_bytes))?;for object in index.objects.iter().filter(|o|o.tag.eq_ignore_ascii_case(query.trim())){hits.push((i,object.guid.to_string()));}}
   if hits.is_empty(){return Err(crate::t!("No matching tag or signal in project").into_owned());}let cursor=if previous.0.eq_ignore_ascii_case(&query){previous.1.wrapping_add(1)%hits.len()}else{0};let (i,guid)=&hits[cursor];let source=&docs[*i];let path=drawings::source(&session,&source.sheet);let mut done=Completion::session(session.clone(),Ok(crate::tf!("Surfer match {}/{}",cursor+1,hits.len()).into_owned())).await;done.opened=Some((source.sheet.id.to_string(),path.clone(),source.source_bytes.clone()));done.surf=Some((path,guid.clone()));done.surf_position=Some((query,cursor));Ok(done)})
 }
 pub(super) fn project_archive(&mut self)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};if !self.project_mutation_ready(&session,Publish::Archive){return Task::none();}
  self.project_task(async move{let (recovery_path,warnings)=archive_portable(&session).await?;let path=session.repo.manifest.clone();let close_error=session.close().await.err();drop(session);let mut status=crate::tf!("Project removed; recovery ZIP: {recovery_path}. Drawings and permanent databases were retained.").into_owned();if !warnings.is_empty(){status.push('\n');status.push_str(&copy::user_warnings(&warnings).join("\n"));}Ok(Completion{close:true,removed_recent:Some(path),status,error:close_error,..Default::default()})})
 }
}
