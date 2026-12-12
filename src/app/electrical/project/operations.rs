use super::*;
use project::{Manifest,Repository,Sheet};

/// Grava o WDP em `path`, com os caminhos das folhas válidos a partir dali.
pub(super) fn export_wdp(session:&Session,path:&std::path::Path)->Result<String,String>{
 let canonical=|path:&std::path::Path|std::fs::canonicalize(path).unwrap_or_else(|_|path.to_path_buf());
 let folder=canonical(path.parent().ok_or(crate::t!("Missing WDP directory").into_owned())?);
 let file=folder.join(path.file_name().ok_or(crate::t!("Select a WDP file").into_owned())?);
 let (bytes,warning)=project::wdp::export_for(&session.manifest,&canonical(session.repo.root()),&file)?;
 std::fs::write(&file,bytes).map_err(|e|e.to_string())?;Ok(warning)
}

impl OpenCADStudio {
 pub(super) fn project_preview(&mut self,id:String)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};let Some(sheet)=session.manifest.sheets.iter().find(|s|s.id.to_string()==id).cloned()else{return Task::none();};
  let snapshot=self.project_snapshots(&session).into_iter().find(|s|s.sheet==sheet.id);
  // A prévia só lê: não ocupa o projeto (sem `busy`, sem trocar a época). Assim a lista
  // de folhas não muda entre os dois cliques de um duplo clique, que então abre a folha.
  let epoch=self.palettes.electrical.project.epoch;
  let message_id=id.clone();
  Task::perform(async move{let bytes=session.repo.read(&sheet.path).await?;
   let preview=if snapshot.as_ref().is_none_or(|s|!s.dirty){dwg_thumbnailer::extract_bytes(&bytes,256).map(|image|ui::Preview::Image(iced::widget::image::Handle::from_rgba(image.width(),image.height(),image.into_raw())))}else{None};
   let preview=match preview{Some(preview)=>preview,None=>{
    let doc=match snapshot{Some(s)=>s.doc,None=>drawings::parse(&sheet.path,bytes).await?};let schematic=super::super::drawing::read(&doc).schematic;
    let mut primitives:Vec<_>=schematic.wires.iter().map(|w|ocs_electrical::geom::Prim::Line{a:w.a,b:w.b}).collect();
    for component in &schematic.components{if let Some((symbol,vertical))=ocs_electrical::symbols::find(&component.symbol){primitives.extend(symbol.oriented(vertical).prims.iter().map(|p|p.transformed(0.0,schematic.settings.symbol_scale,component.at,true)));}}
    let svg=ocs_electrical::svg::render(&primitives,&[],"#0066aa",&ocs_electrical::svg::Style::tile(240.0));ui::Preview::Schematic(iced::widget::svg::Handle::from_memory(svg.into_bytes()))
   }};Ok::<_,String>(preview)},move|result|{
    if let Err(error)=&result{log::warn!("Electrical sheet preview failed: {error}");}
    Message::ElectricalProject(ProjectMsg::Preview{epoch,id:message_id.clone(),preview:result.ok()})
   })
 }
 pub(super) fn project_open(&mut self,path:Option<String>)->Task<Message>{
   if path.as_ref().is_some_and(|path|self.palettes.electrical.project.session.as_ref().is_some_and(|s|s.repo.manifest==*path)){self.palettes.electrical.project.state.choose_project=false;return Task::none();}
   self.project_task(async move {
    let path=match path{Some(path)=>path,None=>match rfd::AsyncFileDialog::new().add_filter(crate::t!("OpenCAD Electrical Project").into_owned(),&["ocep"]).pick_file().await {Some(file)=>file.path().to_string_lossy().into_owned(),None=>return Ok(Completion::default())}};
    let session=Repository::new(path)?.open().await?;
    Ok(Completion::session(session,Ok(crate::t!("Project opened").into_owned())).await)
   })
 }

 pub(super) fn project_submit(&mut self)->Task<Message>{
   let Some(form)=self.palettes.electrical.project.state.form.clone()else{return Task::none();};
   if self.lifecycle.read_only&&form.command!="AESURF"{self.el_error(crate::t!("Read-only session (--read-only): saving is disabled."));return Task::none();}
   let values:BTreeMap<_,_>=form.fields.iter().map(|field|(field.key.clone(),field.value.clone())).collect();
   let text=|key:&str|values.get(key).cloned().unwrap_or_default();
   if form.command=="AENEWPROJECT" {
    let name=text("name");let path=text("path");
    return self.project_task(async move {
     let manifest=Manifest::new(name.clone())?;
     let path=if path.trim().is_empty(){match rfd::AsyncFileDialog::new().add_filter(crate::t!("OpenCAD Electrical Project").into_owned(),&["ocep"]).set_file_name(format!("{name}.ocep")).save_file().await{Some(file)=>file.path().to_string_lossy().into_owned(),None=>return Ok(Completion::default())}}else{path};
     let session=Repository::new(path)?.create(manifest).await?;
     Ok(Completion::session(session,Ok(crate::t!("Project created").into_owned())).await)
    });
   }
   if form.command=="AEIMPORTWDP" {return self.project_import_wdp_submit(values);}
   let Some(mut session)=self.palettes.electrical.project.session.clone()else{return Task::none();};
   let selected=self.palettes.electrical.project.state.selected.clone();
   match form.command.as_str() {
    "AEPROJECTPROPERTIES"|"AESHEETPROPERTIES"|"AESETUPTITLEBLOCK"=>{
      if form.command!="AESETUPTITLEBLOCK" {
       let mut settings=ocs_electrical::settings::Settings::default();
       for field in &form.fields {
        if field.page==0||field.value.trim().is_empty(){continue;}
        if let Err(error)=settings.set(&field.key,&field.value){
         // O nome do campo na tela, com a chave do AutoCAD Electrical entre parênteses
         // ("Escala do símbolo (FEATURE_SCL): …"); o resto é traduzido por messages::localize.
         let error=error.replacen(field.key.as_str(),&format!("{} ({})",crate::t!(field.label.as_str()),field.key),1);
         if let Some(active)=self.palettes.electrical.project.state.form.as_mut(){active.page=field.page;}
         self.palettes.electrical.project.error=Some(error.clone());
         self.el_error(error);return Task::none();
        }
       }
      }
      let mut next=session.manifest.clone();
      if form.command=="AEPROJECTPROPERTIES" {
       next.name=text("name");next.description=text("description");next.folders=text("folders").split(';').map(str::trim).filter(|s|!s.is_empty()).map(String::from).collect();
       for (key,value) in &values {if !["name","description","folders"].contains(&key.as_str()){if value.trim().is_empty(){next.defaults.remove(key);}else{next.defaults.insert(key.clone(),value.clone());}}}
      } else if form.command=="AESHEETPROPERTIES" {
       let Some(sheet)=next.sheets.iter_mut().find(|s|selected.as_deref()==Some(s.id.to_string().as_str()))else{self.project_refuse(crate::t!("Select a project sheet first").into_owned());return Task::none();};
       sheet.number=text("number");sheet.drawing=text("drawing");sheet.description=text("description");sheet.folder=text("folder");sheet.section=text("section");sheet.subsection=text("subsection");
       for (key,value) in &values {if !["number","drawing","description","folder","section","subsection"].contains(&key.as_str()){if value.trim().is_empty(){sheet.overrides.remove(key);}else{sheet.overrides.insert(key.clone(),value.clone());}}}
      }else{
       let mut mapping=BTreeMap::new();
       for entry in text("mapping").split(';').filter(|s|!s.trim().is_empty()){
         let Some((tag,value))=entry.split_once('=')else{self.el_error(crate::t!("Use ATTRIBUTE=PROJECT_NAME or ATTRIBUTE=SHEET_NUMBER").into_owned());return Task::none();};
         if tag.trim().is_empty(){self.el_error(crate::t!("Title block attribute is required").into_owned());return Task::none();}mapping.insert(tag.trim().to_ascii_uppercase(),value.trim().into());
       }next.title_block=mapping;
      }
      if let Err(error)=next.validate(){self.el_error(error);return Task::none();}
      self.project_task(async move{let result=session.save_manifest(next).await.map(|()|crate::t!("Project properties saved").into_owned());Ok(Completion::mutation(session,result).await)})
    }
    "AENEWSHEET"=>{
     let id=match project::guid(){Ok(id)=>id,Err(error)=>{self.el_error(error);return Task::none();}};
     let sheet=Sheet{id:id.clone(),path:format!("sheets/{id}.dwg"),number:text("number"),drawing:String::new(),description:text("description"),folder:text("folder").trim().into(),section:String::new(),subsection:String::new(),overrides:Default::default()};
     let template=text("template");
     self.project_task(async move {
      let mut next=session.manifest.clone();
      // A pasta lógica nasce junto com a folha, sem exigir um cadastro prévio.
      if !sheet.folder.is_empty()&&!next.folders.contains(&sheet.folder){next.folders.push(sheet.folder.clone());}
      next.sheets.push(sheet.clone());next.validate()?;
      let mut doc=if template.trim().is_empty(){document::Document::new()}else{
       crate::io::load_file(std::path::Path::new(&template))?
      };
      drawings::fresh_copy(&mut doc)?;
      drawings::apply_settings(&mut doc,&session.manifest.effective(&sheet));
      let bytes=ocs_save::serialize_document(&doc,"dwg")?;
      session.repo.write(&sheet.path,&bytes,None,true).await?;
      let result=session.save_manifest(next).await.map(|()|crate::t!("Project sheet created").into_owned());
      let path=drawings::source(&session,&sheet);let mut done=Completion::mutation(session,result).await;
      if done.error.is_none(){done.opened=Some((id.to_string(),path,bytes));}Ok(done)
     })
    }
    "AEPLANFUNCTION"=>{
      let tag=text("tag");let symbol=text("symbol");let description=text("description");
      if tag.trim().is_empty()||symbol.trim().is_empty(){self.el_error(crate::t!("Tag and symbol are required").into_owned());return Task::none();}
      self.project_task(async move {
       let functions:Vec<db::Function>=serde_json::from_value(session.repo.logical(&session.manifest,json!({"op":"functions"})).await?).map_err(|e|e.to_string())?;
       if functions.iter().any(|f|f.properties.get("TAG1").is_some_and(|t|t.eq_ignore_ascii_case(&tag))){return Err(crate::t!("Tag is already reserved by another project function").into_owned());}
       let id=project::guid()?;let device=project::guid()?;
       let (definition,_)=ocs_electrical::symbols::find(&symbol).ok_or("Unknown planned function symbol")?;
       let mut props=BTreeMap::new();props.insert(definition.tag_attr().into(),tag.clone());props.insert("DESC1".into(),description);
       let function=db::Function{guid:id.clone(),device:Some(device.clone()),definition:symbol,role:db::FunctionRole::Main,placement:db::Placement::Unplaced,properties:props};
       let item=db::Device{guid:device,refdes:tag,main_function:Some(id),properties:Default::default()};
       let result=session.apply(vec![db::LogicalOp::PutDevice(item),db::LogicalOp::PutFunction(function)]).await.map(|()|crate::t!("Planned function saved").into_owned());
       Ok(Completion::mutation(session,result).await)
      })
    }
    "AESURF"=>self.project_surf(text("tag")),
    "AECOPYPROJECT"=>self.project_copy(),
    "AEPLACEFUNCTION"=>self.project_place_function(),
    "AEPROJUPDATE"=>{
     let options=(||->Result<_,String>{
      let flag=|key:&str|match text(key).as_str(){"0"=>Ok(false),"1"=>Ok(true),_=>Err(crate::tf!("Invalid project update option: {key}").into_owned())};
      let number=|key:&str|text(key).parse::<u32>().map_err(|_|crate::tf!("Invalid project update option: {key}").into_owned());
      let start=number("start")?;let ladder_start=number("ladder_start")?;let increment=number("ladder_increment")?;
      if increment==0{return Err(crate::t!("Ladder reference increment must be positive").into_owned());}
      Ok((flag("tags")?,flag("wires")?,flag("xref")?,flag("title")?,start,flag("ladders")?.then_some((ladder_start,increment))))
     })();
     let mode=text("tagmode").trim().to_ascii_uppercase();
     let options=options.and_then(|options|if matches!(mode.as_str(),""|"R"|"S"){Ok(options)}else{{let key="tagmode";Err(crate::tf!("Invalid project update option: {key}").into_owned())}});
     match options{
      Ok(options)=>{
       self.palettes.electrical.project.update_form=Some(values.clone());
       let (tags,wires,xref,title,start,ladders)=options;
       if !mode.is_empty()&&mode!=super::project_tag_mode(&session.manifest){
        // O modo escolhido vale para o projeto (como nas propriedades do projeto):
        // grava primeiro e, se der certo, atualiza com ele.
        if !self.project_mutation_ready(&session,mutations::Publish::Update){return Task::none();}
        let mut next=session.manifest.clone();next.defaults.insert("TAGMODE".into(),mode);
        return self.project_task(async move{let result=session.save_manifest(next).await.map(|()|String::new());let mut done=Completion::mutation(session,result).await;if done.error.is_none(){done.clear_form=false;done.then_update=Some(options);}Ok(done)});
       }
       self.project_update_drawings_options(tags,wires,xref,title,start,ladders)
      }
      Err(error)=>{self.palettes.electrical.project.error=Some(error.clone());self.el_error(error);Task::none()}
     }
    },
    "AEDELETEPROJECT"=>{
      if text("confirm")!=session.manifest.name{self.el_error(crate::t!("Project name does not match; no files changed").into_owned());return Task::none();}
      self.project_archive()
    }
    _=>Task::none(),
   }
 }
 pub(super) fn project_open_sheet(&mut self,id:&str)->Task<Message>{
  if self.file_jobs.opening.is_some(){self.el_error(crate::t!("Finish the current file open first").into_owned());return Task::none();}
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};
  let Some(sheet)=session.manifest.sheets.iter().find(|s|s.id.to_string()==id).cloned()else{return Task::none();};
  self.project_task(async move{
   let bytes=session.repo.read(&sheet.path).await?;
   let path=drawings::source(&session,&sheet);let mut done=Completion::session(session,Ok(crate::t!("Opening project sheet").into_owned())).await;done.opened=Some((sheet.id.to_string(),path,bytes));Ok(done)})
 }
 pub(super) fn project_recover(&mut self,id:&str)->Task<Message>{
  let Some(mut session)=self.palettes.electrical.project.session.clone()else{return Task::none();};let id=match db::Guid::parse(id){Ok(id)=>id,Err(_)=>return Task::none()};
  if session.tasks.iter().any(|task|task.op_id==id&&task.kind!="manifest"){return self.project_apply_task(id);}
  self.project_task(async move{let result=session.recover_manifest(&id).await.map(|()|crate::t!("Project operation recovered").into_owned());Ok(Completion::mutation(session,result).await)})
 }
 pub(super) fn project_export(&mut self,name:String,bytes:Vec<u8>)->Task<Message>{
  // O seletor abre na pasta do projeto, não na pasta pessoal.
  let folder=self.palettes.electrical.project.session.as_ref().map(|session|session.repo.root().to_path_buf());
  self.project_task(async move {let mut dialog=rfd::AsyncFileDialog::new().set_file_name(&name);if let Some(folder)=&folder{dialog=dialog.set_directory(folder);}let Some(file)=dialog.save_file().await else{return Ok(Completion::default());};std::fs::write(file.path(),bytes).map_err(|e|e.to_string())?;Ok(Completion{status:crate::t!("Project export saved").into_owned(),..Default::default()})})
 }
 pub(super) fn project_import_package(&mut self)->Task<Message>{
  self.project_task(async move {
   let Some(file)=rfd::AsyncFileDialog::new().add_filter(crate::t!("OpenCAD Project Package").into_owned(),&["zip","ZIP"]).pick_file().await else{return Ok(Completion::default());};
   let bytes=file.read().await;
   let files=project::package::decode(&bytes)?;
   let manifest=Manifest::parse(&files["project.ocep"])?;
   let name=crate::tf!("{} copy",manifest.name).into_owned();
   let path=match rfd::AsyncFileDialog::new().add_filter(crate::t!("OpenCAD Electrical Project").into_owned(),&["ocep"]).set_file_name(format!("{name}.ocep")).save_file().await{Some(path)=>path.path().to_string_lossy().into_owned(),None=>return Ok(Completion::default())};
   let session=copy::restore_as_new(Repository::new(path)?,&bytes).await?;
   Ok(Completion::session(session,Ok(crate::t!("Project package restored").into_owned())).await)
  })
 }
 pub(super) fn project_copy(&mut self)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};
  let Some(form)=self.palettes.electrical.project.state.form.as_ref().filter(|f|f.command=="AECOPYPROJECT")else{return Task::none();};let field=|key:&str|form.fields.iter().find(|f|f.key==key).map(|f|f.value.clone()).unwrap_or_default();let name=field("name");let path=field("path");let pattern=field("pattern");
  if name.trim().is_empty(){self.el_error(crate::t!("Project name is required").into_owned());return Task::none();}
  if self.project_has_dirty(&session){self.el_error(crate::t!("Save project drawings before copying").into_owned());return Task::none();}
  self.project_task(async move{
   let (bytes,warnings)=copy::capture(&session,&pattern).await?;
   let path=if path.trim().is_empty(){match rfd::AsyncFileDialog::new().set_file_name(format!("{name}.ocep")).save_file().await{Some(file)=>file.path().to_string_lossy().into_owned(),None=>return Ok(Completion::default())}}else{path};
   let copy=Repository::new(path)?.copy_independent(&bytes,name).await?;
   let mut status=crate::t!("Independent project copy created").into_owned();if !warnings.is_empty(){status.push('\n');status.push_str(&copy::user_warnings(&warnings).join("\n"));}Ok(Completion::session(copy,Ok(status)).await)
  })
 }
 pub(super) fn project_import_wdp(&mut self)->Task<Message>{
  let mode=if self.palettes.electrical.project.session.is_some(){String::new()}else{"new".into()};
  self.project_form("AEIMPORTWDP","Import WDP",vec![("mode","Import mode",mode,0),("name","New project name (blank uses WDP name)",String::new(),0),("path","New project file",String::new(),0)],vec![]);
  // O modo é escolhido em botões traduzidos; o valor gravado continua new/merge.
  self.project_form_choices("mode",&[("new","New project"),("merge","Merge into active project")]);
  Task::none()
 }
 pub(super) fn project_import_wdp_submit(&mut self,values:BTreeMap<String,String>)->Task<Message>{
  let mode=values.get("mode").map(|v|v.trim().to_ascii_lowercase()).unwrap_or_default();
  if !matches!(mode.as_str(),"new"|"merge"){self.el_error(crate::t!("Choose the import mode: new project or merge into the active project.").into_owned());return Task::none();}
  let session=self.palettes.electrical.project.session.clone();
  if mode=="merge"&&session.is_none(){self.el_error(crate::t!("Open a project before choosing WDP merge.").into_owned());return Task::none();}
  let name=values.get("name").cloned().unwrap_or_default();let path=values.get("path").cloned().unwrap_or_default();
  self.project_task(async move{
   let selection={let Some(file)=rfd::AsyncFileDialog::new().add_filter(crate::t!("AutoCAD Electrical Project").into_owned(),&["wdp","WDP"]).pick_file().await else{return Ok(Completion::default());};Some(wdp_import::acquire_native(file.path())?)};
   let Some(mut selection)=selection else{return Ok(Completion::default());};
   let name=if name.trim().is_empty(){selection.name.clone()}else{name};
   let base=if mode=="merge"{session.as_ref().map(|s|&s.manifest)}else{None};
   let prepared=wdp_import::prepare_wdp(&name,&selection.bytes,&mut selection.sources,base).await?;
   let warnings=prepared.warnings.clone();
   let session=if mode=="merge" {wdp_import::import_merge(session.ok_or(crate::t!("Missing merge project").into_owned())?,prepared).await?}else{
    let path=if path.trim().is_empty(){match rfd::AsyncFileDialog::new().add_filter(crate::t!("OpenCAD Electrical Project").into_owned(),&["ocep"]).set_file_name(format!("{name}.ocep")).save_file().await{Some(file)=>file.path().to_string_lossy().into_owned(),None=>return Ok(Completion::default())}}else{path};
    wdp_import::import_new(Repository::new(path)?,prepared).await?
   };
   let mut status=if mode=="merge"{crate::t!("WDP merged; native permanent data preserved.").into_owned()}else{crate::t!("Native project imported from WDP.").into_owned()};if !warnings.is_empty(){status.push('\n');status.push_str(&warnings.join("\n"));}
   Ok(Completion::mutation(session,Ok(status)).await)
  })
 }
 #[cfg(test)]
 pub(super) fn project_import_wdp_data(&mut self,bytes:Vec<u8>,root:std::path::PathBuf)->Task<Message>{
  let Some(session)=self.palettes.electrical.project.session.clone()else{return Task::none();};
  self.project_task(async move{let mut sources=wdp_import::SourceSet::native_root(&root,bytes.len())?;let prepared=wdp_import::prepare_wdp(&session.manifest.name,&bytes,&mut sources,Some(&session.manifest)).await?;let warnings=prepared.warnings.clone();let session=wdp_import::import_merge(session,prepared).await?;let mut status=crate::t!("WDP imported into the native project; logical data preserved").into_owned();if !warnings.is_empty(){status.push(char::from(10));status.push_str(&warnings.join("\n"));}Ok(Completion::mutation(session,Ok(status)).await)})
 }
}
