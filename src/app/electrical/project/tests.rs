//! As regressões do hospedeiro usam serialização real de CAD e o mesmo caminho de tarefa/mensagem
//! que o painel; elas não certificam um navegador gráfico nem uma sessão de desktop.
use super::*;
use super::super::{drawing,Request};
use project::{Manifest,Repository,Sheet};
use document::{Document,EntityType};
use ocs_electrical::{geom::p,ladder::Ladder};

fn run<F:std::future::Future>(future:F)->F::Output{iced::futures::executor::block_on(future)}
fn drive(app:&mut OpenCADStudio,task:Task<Message>){app.drive_headless_task(task).unwrap();}
fn index_rows(session:&Session)->Vec<serde_json::Value>{session.manifest.sheets.iter().map(|sheet|{let rows=run(session.repo.database(json!({"op":"index","path":session.manifest.index,"owner":session.manifest.id,"command":{"op":"objects_on_sheet","guid":sheet.id}}))).unwrap();assert!(!rows.as_array().unwrap().is_empty(),"real drawing must contribute objects");rows}).collect()}
fn fixture(count:usize)->(tempfile::TempDir,OpenCADStudio){
 let dir=tempfile::tempdir().unwrap();let mut app=OpenCADStudio::new_for_test();
 let mut manifest=Manifest::new("Electrical F1 fixture".into()).unwrap();manifest.defaults.insert("XREFFMT".into(),"%S-%N".into());
 let mut documents=vec![];
 for n in 0..count {
  app.push_test_document();let i=app.tabs.len()-1;app.active_tab=i;
  app.electrical(i,Request::InsertLadder(Ladder{origin:p(0.0,0.0),width:200.0,spacing:20.0,rungs:4,first_ref:100,increment:1,show_refs:true,draw_rungs:true,phases:1}));
  let (symbol,field,tag)=match n {0=>("HCR1","TAG1","CR100".into()),1..=3=>("HCR21","TAG2","CR100".into()),_=>("HPB11","TAG1",format!("PB{n}"))};
  app.electrical(i,Request::InsertComponent{symbol:symbol.into(),at:p(60.0,0.0),values:vec![(field.into(),tag)]});
  let id=project::guid().unwrap();let sheet=Sheet{id:id.clone(),path:format!("sheets/{id}.dwg"),number:(n+1).to_string(),drawing:format!("E{}",n+1),description:format!("Sheet {}",n+1),folder:String::new(),section:String::new(),subsection:String::new(),overrides:Default::default()};
  let mut doc=app.tabs[i].scene.session.document.clone();drawings::apply_settings(&mut doc,&manifest.effective(&sheet));documents.push((sheet.path.clone(),ocs_save::serialize_document(&doc,"dwg").unwrap()));manifest.sheets.push(sheet);
 }
 let repo=Repository::new(dir.path().join("fixture.ocep").to_string_lossy().into_owned()).unwrap();let session=run(repo.create(manifest)).unwrap();
 for (path,bytes) in documents{run(session.repo.write(&path,&bytes,None,true)).unwrap();}
 app.palettes.electrical.project.state.selected=session.manifest.sheets.first().map(|s|s.id.to_string());app.palettes.electrical.project.session=Some(session);
 (dir,app)
}

#[test]
fn f1_save_before_close_writes_the_project_source_before_closing_the_exact_tab(){
 for legacy in [true,false]{
 let (_dir,mut app)=fixture(1);let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();let sheet=session.manifest.sheets[0].clone();let path=drawings::source(&session,&sheet);
 if legacy{assert_eq!(app.automation_op(&json!({"op":"open","path":path}).to_string())["ok"],true);}else{let task=app.project_open_sheet(&sheet.id.to_string());drive(&mut app,task);}
 let i=app.active_tab;let id=app.tabs[i].id;assert_eq!(app.tabs[i].current_path.as_ref().unwrap().to_string_lossy(),path);assert!(app.tabs[i].disk_fingerprint.is_some(),"loaded base required for legacy={legacy}");assert_eq!(app.palettes.electrical.project.document_bases.get(&(id,app.tabs[i].document_generation)).unwrap().hash,project::hash(&run(session.repo.read(&sheet.path)).unwrap()));
 app.tabs[i].scene.session.document.add_entity(EntityType::Text(document::entities::Text::with_value("Saved before close",document::types::Vector3::ZERO).with_height(2.0))).unwrap();app.tabs[i].edit_revision+=1;app.tabs[i].dirty=true;
 app.pending.pending_close=Some(crate::app::PendingClose::for_tab(id));app.save_dialog.save_dialog_for_unsaved=true;
 let task=app.save_project_before_close(i).expect("project source must bypass the generic browser exporter");drive(&mut app,task);
 assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);assert!(!app.tabs.iter().any(|tab|tab.id==id));assert!(app.pending.pending_close.is_none());
 let doc=crate::io::load_bytes(&sheet.path,run(session.repo.read(&sheet.path)).unwrap()).unwrap();assert!(doc.entities().any(|entity|matches!(entity,EntityType::Text(text) if text.value=="Saved before close")));
 }
}

#[test]
fn f1_save_before_close_conflict_keeps_external_bytes_local_draft_and_pending_target(){
 let (_dir,mut app)=fixture(1);let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();let sheet=session.manifest.sheets[0].clone();let path=drawings::source(&session,&sheet);
 assert_eq!(app.automation_op(&json!({"op":"open","path":path}).to_string())["ok"],true);let i=app.active_tab;let id=app.tabs[i].id;
 app.tabs[i].scene.session.document.add_entity(EntityType::Text(document::entities::Text::with_value("Keep local draft",document::types::Vector3::ZERO).with_height(2.0))).unwrap();app.tabs[i].edit_revision+=1;app.tabs[i].dirty=true;
 let external=ocs_save::serialize_document(&Document::new(),"dwg").unwrap();run(session.repo.write(&sheet.path,&external,None,false)).unwrap();
 app.pending.pending_close=Some(crate::app::PendingClose::for_tab(id));app.save_dialog.save_dialog_for_unsaved=true;let task=app.save_project_before_close(i).unwrap();drive(&mut app,task);
 assert!(app.palettes.electrical.project.error.is_some());assert_eq!(run(session.repo.read(&sheet.path)).unwrap(),external);let tab=app.tabs.iter().find(|tab|tab.id==id).expect("failed save must not close the draft");assert!(tab.dirty);assert!(tab.scene.session.document.entities().any(|entity|matches!(entity,EntityType::Text(text) if text.value=="Keep local draft")));assert!(matches!(app.pending.pending_close,Some(crate::app::PendingClose::Tab(target,_)) if target==id));
}

#[test]
fn f1_save_close_continuation_rejects_changed_revision_and_unowned_opfs_never_falls_back(){
 let mut app=OpenCADStudio::new_for_test();let i=app.active_tab;let tab=&app.tabs[i];let id=tab.id;let identity=drawings::SavedIdentity{tab:id,generation:tab.document_generation,revision:tab.edit_revision,geometry:tab.scene.epochs.geometry_epoch,camera:tab.scene.epochs.camera_generation,path:tab.current_path.clone(),content:None};
 app.pending.pending_close=Some(crate::app::PendingClose::for_tab(id));app.tabs[i].edit_revision+=1;app.tabs[i].dirty=true;
 let pending=app.pending.pending_close.clone().unwrap();let task=app.finish_project_save_close(SaveClose{identity,pending},true);drive(&mut app,task);assert!(app.tabs.iter().any(|tab|tab.id==id&&tab.dirty));assert!(matches!(app.pending.pending_close,Some(crate::app::PendingClose::Tab(target,_)) if target==id));
 app.tabs[i].current_path=Some("opfs/old-project/sheets/draft.dwg".into());let task=app.save_active_project().expect("unowned OPFS sources must never reach a download or FS Access save");drive(&mut app,task);assert!(app.command_line.last_error.is_some());assert!(app.tabs[i].dirty);assert!(app.palettes.electrical.project.session.is_none());
}

#[test]
fn f1_wdp_import_real_dwg_dxf_refreshes_ids_and_preflights_all_sources_before_publication(){
 fn tree(root:&std::path::Path)->BTreeMap<String,String>{
  fn walk(root:&std::path::Path,path:&std::path::Path,out:&mut BTreeMap<String,String>){for entry in std::fs::read_dir(path).unwrap(){let path=entry.unwrap().path();if path.is_dir(){walk(root,&path,out);}else{out.insert(path.strip_prefix(root).unwrap().to_string_lossy().into_owned(),project::hash(&std::fs::read(path).unwrap()));}}}
  let mut out=BTreeMap::new();walk(root,root,&mut out);out
 }
 let (_dir,mut app)=fixture(1);let input=tempfile::tempdir().unwrap();let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();let original_sheet=session.manifest.sheets[0].clone();let original=run(session.repo.read(&original_sheet.path)).unwrap();let doc=crate::io::load_bytes(&original_sheet.path,original.clone()).unwrap();
 let ids=|doc:&Document|doc.entities().filter_map(drawing::record_of).filter_map(|record|record.guid()).map(|id|id.to_string()).collect::<std::collections::BTreeSet<_>>();let source_ids=ids(&doc);assert!(!source_ids.is_empty());
 let names=["ação primeiro.dwg","contatos segundo.dxf"];for name in names{let ext=std::path::Path::new(name).extension().unwrap().to_str().unwrap();let bytes=ocs_save::serialize_document(&doc,ext).unwrap();let roundtrip=crate::io::load_bytes(name,bytes.clone()).unwrap();assert_eq!(ids(&roundtrip),source_ids,"fixture must retain XDATA before import");std::fs::write(input.path().join(name),bytes).unwrap();}
 let wdp=|second:&str|{let text=format!("*[1]Importação Unicode\r\n=====SUB=Controle ação\r\n===Primeira folha\r\n{}\r\n===Segunda folha\r\n{second}\r\n",names[0]);[vec![255,254],text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat()};
 std::fs::write(input.path().join("corrupt.dxf"),b"invalid CAD bytes").unwrap();let before=tree(session.repo.root());let source_before=tree(input.path());
 for second in ["absent.dxf","corrupt.dxf"]{let task=app.project_import_wdp_data(wdp(second),input.path().to_path_buf());drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_some(),"invalid WDP source must fail");assert_eq!(tree(session.repo.root()),before,"no publication before every CAD source validates");assert_eq!(app.palettes.electrical.project.session.as_ref().unwrap().manifest.sheets.len(),1);}
 let task=app.project_import_wdp_data(wdp(names[1]),input.path().to_path_buf());drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
 let imported=app.palettes.electrical.project.session.as_ref().unwrap();assert_eq!(imported.manifest.sheets.len(),3);assert_eq!(imported.manifest.description,"Importação Unicode");assert!(imported.manifest.folders.contains(&"Controle ação".into()));let mut all_ids=source_ids.clone();
 for (sheet,extension) in imported.manifest.sheets.iter().skip(1).zip(["dwg","dxf"]){assert!(sheet.path.ends_with(extension));assert_eq!(sheet.folder,"Controle ação");let doc=crate::io::load_bytes(&sheet.path,run(imported.repo.read(&sheet.path)).unwrap()).unwrap();let copied=ids(&doc);assert_eq!(copied.len(),source_ids.len());assert!(copied.is_disjoint(&all_ids),"imported drawings need fresh representation GUIDs");all_ids.extend(copied);}
 assert_eq!(run(imported.repo.read(&original_sheet.path)).unwrap(),original);assert_eq!(tree(input.path()),source_before,"import must not modify source drawings");assert_eq!(run(imported.repo.logical(&imported.manifest,json!({"op":"project_id"}))).unwrap(),json!(session.manifest.id));
}

#[test]
fn f1_hidden_invalid_settings_never_change_project_or_sheet_manifest(){
 let (_dir,mut app)=fixture(1);
 for command in ["AEPROJECTPROPERTIES","AESHEETPROPERTIES"] {for (key,bad) in [("TAGFMT","abc"),("FEATURE_SCL","NaN")] {
  let task=app.project_command(command,"");drive(&mut app,task);
  let host=&mut app.palettes.electrical.project;let form=host.state.form.as_mut().unwrap();
  let field=form.fields.iter_mut().find(|f|f.key==key).unwrap_or_else(||panic!("{command} must expose {key}; do not silently skip a validation case"));field.value=bad.into();form.page=0;
  let session=host.session.as_ref().unwrap();let before=run(session.repo.read(session.repo.filename().unwrap())).unwrap();let revision=session.manifest.revision;
  let task=app.project_submit();drive(&mut app,task);let host=&app.palettes.electrical.project;
  assert_eq!(host.state.form.as_ref().unwrap().page,1);assert!(host.error.as_ref().is_some_and(|e|e.contains(key)));let session=host.session.as_ref().unwrap();assert_eq!(session.manifest.revision,revision);assert_eq!(run(session.repo.read(session.repo.filename().unwrap())).unwrap(),before);
 }}
}

#[test]
fn f1_external_source_change_refuses_clean_rebuild_and_dirty_save(){
 let (_dir,mut app)=fixture(1);let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();let sheet=session.manifest.sheets[0].clone();let path=drawings::source(&session,&sheet);
 let result=app.automation_op(&json!({"op":"open","path":path}).to_string());assert_eq!(result["ok"],true,"{result}");let i=app.active_tab;
 let original_count=app.tabs[i].scene.session.document.entities().count();
 let mut external=Document::new();external.add_entity(EntityType::Text(document::entities::Text::with_value("External B",document::types::Vector3::new(1.0,2.0,0.0)).with_height(2.0))).unwrap();let bytes=ocs_save::serialize_document(&external,"dwg").unwrap();run(session.repo.write(&sheet.path,&bytes,None,false)).unwrap();
 let task=app.project_rebuild();drive(&mut app,task);assert!(app.command_line.last_error.is_some());assert_eq!(run(session.repo.read(&sheet.path)).unwrap(),bytes);
 app.tabs[i].scene.session.document.add_entity(EntityType::Text(document::entities::Text::with_value("Local C",document::types::Vector3::new(3.0,4.0,0.0)).with_height(2.0))).unwrap();app.tabs[i].dirty=true;app.tabs[i].edit_revision+=1;
 let task=app.project_save_all();drive(&mut app,task);assert_eq!(run(session.repo.read(&sheet.path)).unwrap(),bytes);assert!(app.tabs[i].dirty);assert_eq!(app.tabs[i].scene.session.document.entities().count(),original_count+1);
}

#[test]
fn f1_twenty_real_cad_sheets_update_cross_references_and_rebuild_consistently(){
 let (_dir,mut app)=fixture(20);let task=app.project_update_drawings(false,false,true,false,1);drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
 let session=app.palettes.electrical.project.session.as_ref().unwrap();
 for (i,sheet) in session.manifest.sheets.iter().take(4).enumerate(){let doc=crate::io::load_bytes(&sheet.path,run(session.repo.read(&sheet.path)).unwrap()).unwrap();let snapshot=drawing::read(&doc);let component=&snapshot.schematic.components[0];let EntityType::Insert(insert)=doc.get_entity(document::Handle::new(component.key)).unwrap()else{panic!("component insert")};let value=|key:&str|insert.attributes.iter().find(|a|a.tag==key).map(|a|a.value.as_str()).unwrap_or("");if i==0{assert_eq!(value("XREFNO"),"2-100,3-100,4-100");}else{assert_eq!(value("XREF"),"1-100");}}
 let task=app.project_save_all();drive(&mut app,task);let session=app.palettes.electrical.project.session.as_ref().unwrap();let query=|op:&str|run(session.repo.database(json!({"op":"index","path":session.manifest.index,"owner":session.manifest.id,"command":{"op":op}}))).unwrap();let incremental=query("sheets");assert_eq!(incremental.as_array().unwrap().len(),20);let objects_before=index_rows(session);
 let task=app.project_rebuild();drive(&mut app,task);let session=app.palettes.electrical.project.session.as_ref().unwrap();let consolidated=run(session.repo.database(json!({"op":"index","path":session.manifest.index,"owner":session.manifest.id,"command":{"op":"sheets"}}))).unwrap();assert_eq!(incremental,consolidated);assert_eq!(objects_before,index_rows(session));
}

#[test]
fn f1_index_maintenance_preserves_unsubmitted_form_page_and_values(){
 let (_dir,mut app)=fixture(1);let task=app.project_command("AEPROJECTPROPERTIES","");drive(&mut app,task);let form=app.palettes.electrical.project.state.form.as_mut().unwrap();form.page=3;form.fields[0].value="Unsubmitted Unicode \u{e9}".into();let before:Vec<_>=form.fields.iter().map(|f|(f.key.clone(),f.value.clone(),f.page)).collect();
 // Um conjunto observado alterado representa a fronteira de fechar/descartar mesmo que
 // não reste nenhuma aba de projeto. A manutenção não pode dispensar outro formulário.
 app.palettes.electrical.project.observed=vec![(999,1,1,1,true)];let task=app.project_observe();drive(&mut app,task);let form=app.palettes.electrical.project.state.form.as_ref().unwrap();assert_eq!(form.page,3);assert_eq!(form.fields.iter().map(|f|(f.key.clone(),f.value.clone(),f.page)).collect::<Vec<_>>(),before);
}

#[test]
fn f1_place_unplace_and_project_undo_redo_preserve_function_guid_without_duplicates(){
 let (_dir,mut app)=fixture(1);let task=app.project_command("AEPLANFUNCTION","");drive(&mut app,task);
 for field in &mut app.palettes.electrical.project.state.form.as_mut().unwrap().fields{if field.key=="tag"{field.value="PLANNED1".into();}if field.key=="description"{field.value="Logical description preserved".into();}}
 let task=app.project_submit();drive(&mut app,task);let function=app.palettes.electrical.project.functions[0].clone();let id=function.guid.to_string();app.palettes.electrical.project.state.selected_function=Some(id.clone());
 let task=app.project_place_function();drive(&mut app,task);let form=app.palettes.electrical.project.state.form.as_mut().unwrap();form.fields.iter_mut().find(|f|f.key=="x").unwrap().value="120".into();form.fields.iter_mut().find(|f|f.key=="y").unwrap().value="-20".into();
 let task=app.project_submit();drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
 let placed=app.palettes.electrical.project.functions[0].clone();assert_eq!(placed.guid,function.guid);assert!(matches!(placed.placement,db::Placement::Placed{..}));
 assert!(!placed.properties.contains_key("TAG1"));assert!(!placed.properties.contains_key("DESC1"),"the drawing owns represented fields while placed");
 let count=|app:&OpenCADStudio|{let session=app.palettes.electrical.project.session.as_ref().unwrap();let sheet=&session.manifest.sheets[0];let doc=crate::io::load_bytes(&sheet.path,run(session.repo.read(&sheet.path)).unwrap()).unwrap();doc.entities().filter(|e|drawing::record_of(e).is_some_and(|r|r.get("FUNCTION")==Some(id.as_str()))).count()};assert_eq!(count(&app),1);
 let task=app.project_unplace_function();drive(&mut app,task);assert_eq!(count(&app),0);assert_eq!(app.palettes.electrical.project.functions[0].guid,function.guid);assert!(matches!(app.palettes.electrical.project.functions[0].placement,db::Placement::Unplaced));assert_eq!(app.palettes.electrical.project.functions[0].properties.get("DESC1").unwrap(),"Logical description preserved");
 let task=app.project_undo(false);drive(&mut app,task);assert_eq!(count(&app),1);assert!(matches!(app.palettes.electrical.project.functions[0].placement,db::Placement::Placed{..}));
 let task=app.project_undo(true);drive(&mut app,task);assert_eq!(count(&app),0);assert!(matches!(app.palettes.electrical.project.functions[0].placement,db::Placement::Unplaced));assert_eq!(app.palettes.electrical.project.functions[0].guid,function.guid);
}

#[test]
fn f1_surfer_continues_wraps_and_preserves_an_open_unsaved_destination(){
 let (_dir,mut app)=fixture(4);let task=app.project_surf("CR100".into());drive(&mut app,task);let first=app.active_tab;let first_path=app.tabs[first].current_path.clone();assert_eq!(app.palettes.electrical.project.surf_cursor,0);assert!(!app.tabs[first].scene.selected_handles_in_order().is_empty(),"Surfer must select the matched representation");
 app.tabs[first].scene.session.document.add_entity(EntityType::Text(document::entities::Text::with_value("Unsaved Surfer destination",document::types::Vector3::new(4.0,5.0,0.0)))).unwrap();app.tabs[first].dirty=true;app.tabs[first].edit_revision+=1;let count=app.tabs[first].scene.session.document.entities().count();let task=app.project_observe();drive(&mut app,task);
 for expected in [1,2,3,0]{let task=app.project_command("AESURFCONT","");drive(&mut app,task);assert_eq!(app.palettes.electrical.project.surf_cursor,expected);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);}
 assert_eq!(app.tabs[app.active_tab].current_path,first_path);assert_eq!(app.active_tab,first);assert!(app.tabs[first].dirty);assert_eq!(app.tabs[first].scene.session.document.entities().count(),count);
}

#[test]
fn f1_structured_automation_edits_hidden_fields_and_rejects_stale_epoch(){
 let (_dir,mut app)=fixture(1);let task=app.project_command("AEPROJECTPROPERTIES","");drive(&mut app,task);let state=app.project_control_state();let epoch=state["epoch"].as_u64().unwrap();assert_eq!(state["enabled"],true);assert!(state["form"]["fields"].as_array().unwrap().iter().any(|f|f["key"]=="FEATURE_SCL"));
 let task=app.project_control_action(&json!({"epoch":epoch,"action":"field","field":"FEATURE_SCL","value":"NaN"})).unwrap();drive(&mut app,task);let task=app.project_control_action(&json!({"epoch":epoch,"action":"submit"})).unwrap();drive(&mut app,task);assert_eq!(app.project_control_state()["form"]["page"],1);assert!(app.project_control_state()["error"].as_str().unwrap().contains("FEATURE_SCL"));
 let before=app.project_control_state()["form"].clone();assert!(app.project_control_action(&json!({"epoch":epoch.wrapping_add(99),"action":"field","field":"name","value":"wrong"})).is_err());assert_eq!(app.project_control_state()["form"],before);
}

fn authored_fixture()->(tempfile::TempDir,OpenCADStudio){
 let spec:serde_json::Value=serde_json::from_str(include_str!("../../../../docs/electrical/demo/f1-20-sheet.scenario.json")).unwrap();
 let dir=tempfile::tempdir().unwrap();let mut app=OpenCADStudio::new_for_test();let mut manifest=Manifest::new(spec["name"].as_str().unwrap().into()).unwrap();
 manifest.defaults=serde_json::from_value(spec["defaults"].clone()).unwrap();manifest.folders=serde_json::from_value(spec["folders"].clone()).unwrap();manifest.title_block=serde_json::from_value(spec["title_block"].clone()).unwrap();let mut files=vec![];
 for row in spec["sheets"].as_array().unwrap(){
  app.push_test_document();let i=app.tabs.len()-1;app.active_tab=i;
  app.electrical(i,Request::InsertLadder(Ladder{origin:p(0.0,0.0),width:200.0,spacing:20.0,rungs:4,first_ref:100,increment:1,show_refs:true,draw_rungs:true,phases:1}));
  for component in row["components"].as_array().unwrap(){let values=["TAG1","TAG2"].into_iter().filter_map(|key|component[key].as_str().map(|v|(key.into(),v.into()))).collect();app.electrical(i,Request::InsertComponent{symbol:component["symbol"].as_str().unwrap().into(),at:p(component["at"][0].as_f64().unwrap(),component["at"][1].as_f64().unwrap()),values});}
  for signal in row["signals"].as_array().unwrap(){app.signal(i,super::super::signals::SigRequest::Insert{kind:if signal["role"]=="source"{ocs_electrical::signals::SignalKind::Source}else{ocs_electrical::signals::SignalKind::Destination},at:p(signal["at"][0].as_f64().unwrap(),signal["at"][1].as_f64().unwrap()),side:1,code:signal["code"].as_str().unwrap().into(),desc:String::new()});}
  let text=|key:&str|row[key].as_str().unwrap().to_string();let sheet=Sheet{id:project::guid().unwrap(),path:text("path"),number:text("number"),drawing:text("drawing"),description:text("description"),folder:text("folder"),section:text("section"),subsection:text("subsection"),overrides:Default::default()};
  let mut doc=app.tabs[i].scene.session.document.clone();drawings::apply_settings(&mut doc,&manifest.effective(&sheet));
  let defs:Vec<_>=["PROJ","FOLHA"].into_iter().map(|tag|EntityType::AttributeDefinition(document::entities::AttributeDefinition::invisible(tag,"initial"))).collect();crate::entities::doc_edit::define_block_raw_doc(&mut doc,"F1_TITLE",document::types::Vector3::ZERO,&defs);
  let insert=drawing::make_insert(&doc,"F1_TITLE",p(0.0,-150.0),1.0,"0",&std::collections::HashMap::new());doc.add_entity(EntityType::Insert(insert)).unwrap();
  files.push((sheet.path.clone(),ocs_save::serialize_document(&doc,"dwg").unwrap()));manifest.sheets.push(sheet);
 }
 let repo=Repository::new(dir.path().join("projeto-unicode.ocep").to_string_lossy().into_owned()).unwrap();let mut session=run(repo.create(manifest)).unwrap();for (path,bytes) in files{run(session.repo.write(&path,&bytes,None,true)).unwrap();}
 let function=db::Function{guid:db::Guid::parse(spec["unplaced"]["guid"].as_str().unwrap()).unwrap(),device:None,definition:spec["unplaced"]["definition"].as_str().unwrap().into(),role:db::FunctionRole::Standalone,placement:db::Placement::Unplaced,properties:BTreeMap::from([("TAG1".into(),spec["unplaced"]["TAG1"].as_str().unwrap().into())])};
 let task=db::PendingTask{op_id:db::Guid::parse(spec["pending_task"]["op_id"].as_str().unwrap()).unwrap(),kind:spec["pending_task"]["kind"].as_str().unwrap().into(),state:db::TaskState::Pending,objects:vec![function.guid.clone()],expected_revisions:Default::default(),payload:"{}".into()};
 run(session.apply(vec![db::LogicalOp::PutFunction(function),db::LogicalOp::PutTask(task)])).unwrap();app.palettes.electrical.project.session=Some(session);(dir,app)
}

fn saved_document(session:&Session,n:usize)->Document{let sheet=&session.manifest.sheets[n];crate::io::load_bytes(&sheet.path,run(session.repo.read(&sheet.path)).unwrap()).unwrap()}
fn attribute(doc:&Document,key:u64,tag:&str)->String{let Some(EntityType::Insert(insert))=doc.get_entity(document::Handle::new(key))else{panic!("expected block")};insert.attributes.iter().find(|a|a.tag==tag).map(|a|a.value.clone()).unwrap_or_default()}

#[test]
fn f1_authored_twenty_cad_sheets_signals_renumber_and_permanent_reopen(){
 let (dir,mut app)=authored_fixture();let spec:serde_json::Value=serde_json::from_str(include_str!("../../../../docs/electrical/demo/f1-20-sheet.scenario.json")).unwrap();
 let task=app.project_update_drawings(false,false,true,false,1);drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
 {
  let session=app.palettes.electrical.project.session.as_ref().unwrap();assert_eq!(session.manifest.sheets.len(),20);
  for n in 0..4{let doc=saved_document(session,n);let components=drawing::read(&doc).schematic.components;assert_eq!(components.len(),1);let component=&components[0];if n==0{assert_eq!(attribute(&doc,component.key,"XREFNO"),"02-100,03-100");assert_eq!(attribute(&doc,component.key,"XREFNC"),"04-100");}else{assert_eq!(attribute(&doc,component.key,"XREF"),"01-100");}}
  for (n,expected) in [(4,"06-100"),(5,"05-100")]{let doc=saved_document(session,n);let arrows=super::super::signals::read_arrows(&doc);assert_eq!(arrows.len(),1);assert_eq!(arrows[0].code,"S-ENERGIA");assert_eq!(attribute(&doc,arrows[0].key,"XREF"),expected);}
 }
 let task=app.project_update_drawings(true,true,true,true,900);drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
 let task=app.project_save_all();drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);assert_eq!(index_state(&app),"fresh");
 let (repo,index_path,logical_path,rows,function,task_id)={
  let session=app.palettes.electrical.project.session.as_ref().unwrap();let coil=drawing::read(&saved_document(session,0)).schematic.components[0].tag.clone();assert_eq!(coil,"K900");for n in 1..4{assert_eq!(drawing::read(&saved_document(session,n)).schematic.components[0].tag,coil);}
  let numbers:Vec<_>=[4,5].into_iter().map(|n|{let doc=saved_document(session,n);let arrows=super::super::signals::read_arrows(&doc);assert_eq!(arrows.len(),1);attribute(&doc,arrows[0].key,"WIRENO")}).collect();assert!(!numbers[0].is_empty(),"signal networks must be numbered");assert_eq!(numbers[0],numbers[1]);
  for n in 0..20{let doc=saved_document(session,n);let title=doc.entities().find_map(|e|match e{EntityType::Insert(ins) if ins.block_name=="F1_TITLE"=>Some(ins.common.handle.value()),_=>None}).unwrap();assert_eq!(attribute(&doc,title,"PROJ"),session.manifest.name);assert_eq!(attribute(&doc,title,"FOLHA"),format!("{:02}",n+1));}
  let function:serde_json::Value=run(session.repo.logical(&session.manifest,json!({"op":"function","guid":spec["unplaced"]["guid"]}))).unwrap();let task_id=spec["pending_task"]["op_id"].clone();
  (session.repo.clone(),session.manifest.index.clone(),session.manifest.logical.clone(),index_rows(session),function,task_id)
 };
 let task=app.project_command("AECLOSEPROJECT","");drive(&mut app,task);assert!(app.palettes.electrical.project.session.is_none());let permanent_before=std::fs::read(dir.path().join(&logical_path)).unwrap();std::fs::remove_file(dir.path().join(&index_path)).unwrap();assert_eq!(std::fs::read(dir.path().join(&logical_path)).unwrap(),permanent_before);
 let task=app.project_open(Some(repo.manifest.clone()));drive(&mut app,task);let task=app.project_rebuild();drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
 let session=app.palettes.electrical.project.session.as_ref().unwrap();assert_eq!(index_rows(session),rows);assert_eq!(run(session.repo.logical(&session.manifest,json!({"op":"function","guid":spec["unplaced"]["guid"]}))).unwrap(),function);let pending=run(session.repo.logical(&session.manifest,json!({"op":"task","guid":task_id}))).unwrap();assert_eq!(pending["state"],"pending");assert_eq!(pending["objects"][0],spec["unplaced"]["guid"]);
 let (wdp,_)=project::wdp::export(&session.manifest).unwrap();let imported=project::wdp::parse("Unicode round trip".into(),&wdp).unwrap();assert_eq!(imported.sheets.len(),20);for (a,b) in imported.sheets.iter().zip(&session.manifest.sheets){assert_eq!((&a.path,&a.folder,&a.description,&a.section,&a.subsection),(&b.path,&b.folder,&b.description,&b.section,&b.subsection));}
 if let Ok(root)=std::env::var("OCS_ELECTRICAL_F1_ARTIFACT_DIR"){
  let path=std::path::Path::new(&root).join(format!("authored20-{}",project::guid().unwrap()));std::fs::create_dir_all(&path).unwrap();let (bytes,warnings)=run(copy::capture(session,"")).unwrap();std::fs::write(path.join("project.zip"),&bytes).unwrap();std::fs::write(path.join("project.wdp"),wdp).unwrap();std::fs::write(path.join("warnings.json"),serde_json::to_vec_pretty(&warnings).unwrap()).unwrap();for (name,bytes) in project::package::decode(&bytes).unwrap(){let destination=path.join("extracted").join(name);std::fs::create_dir_all(destination.parent().unwrap()).unwrap();std::fs::write(destination,bytes).unwrap();}eprintln!("Verified authored F1 fixture: {}",path.display());
 }
}

fn index_state(app:&OpenCADStudio)->String{let session=app.palettes.electrical.project.session.as_ref().unwrap();run(session.repo.database(json!({"op":"index","path":session.manifest.index,"owner":session.manifest.id,"command":{"op":"status"}}))).unwrap()["state"]["state"].as_str().unwrap().into()}

#[test]
fn f1_real_undo_redo_discard_invalidates_projection_and_keeps_form_draft(){
 use crate::ui::messages::{HistoryMsg,TabMsg,UnsavedDialogMsg};
 let (_dir,mut app)=fixture(1);let id=app.palettes.electrical.project.session.as_ref().unwrap().manifest.sheets[0].id.to_string();let task=app.project_open_sheet(&id);drive(&mut app,task);let i=app.active_tab;
 app.electrical(i,Request::InsertComponent{symbol:"HPB11".into(),at:p(80.0,-20.0),values:vec![("TAG1".into(),"DRAFT".into())]});let task=app.project_observe();drive(&mut app,task);let task=app.project_save_all();drive(&mut app,task);assert_eq!(index_state(&app),"fresh");
 let task=app.project_command("AEPROJECTPROPERTIES","");drive(&mut app,task);let form=app.palettes.electrical.project.state.form.as_mut().unwrap();form.page=3;form.fields[0].value="Unsubmitted retained".into();let draft=form.clone();
 let task=app.update(Message::History(HistoryMsg::Undo));drive(&mut app,task);assert_eq!(index_state(&app),"stale");assert!(app.tabs[i].dirty,"Undo of a saved revision must be kept as an unsaved draft");assert!(!drawing::read(&app.tabs[i].scene.session.document).schematic.components.iter().any(|c|c.tag=="DRAFT"));assert_eq!(app.palettes.electrical.project.state.form.as_ref().unwrap().fields[0].value,draft.fields[0].value);assert_eq!(app.palettes.electrical.project.state.form.as_ref().unwrap().page,3);
 let task=app.project_rebuild();drive(&mut app,task);assert_eq!(index_state(&app),"stale","unsaved session projections remain explicitly stale");let task=app.update(Message::History(HistoryMsg::Redo));drive(&mut app,task);assert_eq!(index_state(&app),"stale");assert!(drawing::read(&app.tabs[i].scene.session.document).schematic.components.iter().any(|c|c.tag=="DRAFT"));
 let task=app.project_save_all();drive(&mut app,task);assert_eq!(index_state(&app),"fresh");
 let task=app.project_command("AEPROJECTPROPERTIES","");drive(&mut app,task);app.palettes.electrical.project.state.form=Some(draft.clone());app.electrical(i,Request::InsertComponent{symbol:"HPB11".into(),at:p(100.0,-40.0),values:vec![("TAG1".into(),"DRAFT2".into())]});let task=app.project_observe();drive(&mut app,task);let task=app.project_rebuild();drive(&mut app,task);assert_eq!(index_state(&app),"stale");let tab_id=app.tabs[i].id;let task=app.update(Message::Tab(TabMsg::Close(tab_id)));drive(&mut app,task);assert!(app.pending.pending_close.is_some());let task=app.update(Message::UnsavedDialog(UnsavedDialogMsg::Discard));drive(&mut app,task);assert!(!app.tabs.iter().any(|t|t.id==tab_id));assert_eq!(index_state(&app),"stale");assert_eq!(app.palettes.electrical.project.state.form.as_ref().unwrap().fields[0].value,draft.fields[0].value);
 let task=app.project_rebuild();drive(&mut app,task);let session=app.palettes.electrical.project.session.as_ref().unwrap();assert!(!drawing::read(&saved_document(session,0)).schematic.components.iter().any(|c|c.tag=="DRAFT2"));assert!(drawing::read(&saved_document(session,0)).schematic.components.iter().any(|c|c.tag=="DRAFT"));assert_eq!(index_state(&app),"fresh");
}

#[test]
fn f1_external_sql_and_catalog_changes_invalidate_an_index_with_unchanged_drawings(){
 let (_dir,mut app)=fixture(1);
 let catalog=project::guid().unwrap();{
  let session=app.palettes.electrical.project.session.as_mut().unwrap();run(session.repo.database(json!({"op":"create_catalog","path":"catalog.db","owner":catalog,"name":"Original"}))).unwrap();let mut manifest=session.manifest.clone();manifest.catalogs.push(project::CatalogRef{id:catalog.clone(),path:"catalog.db".into(),external:false});run(session.save_manifest(manifest)).unwrap();
 }
 for source in ["logical","catalog"]{
  let task=app.project_rebuild();drive(&mut app,task);assert_eq!(index_state(&app),"fresh");
  let session=app.palettes.electrical.project.session.as_ref().unwrap();let drawing=run(session.repo.read(&session.manifest.sheets[0].path)).unwrap();let original_manifest=run(session.repo.read(session.repo.filename().unwrap())).unwrap();
  if source=="logical"{run(session.repo.logical(&session.manifest,json!({"op":"apply","ops":[db::LogicalOp::SetProperty{key:"external-author-edit".into(),value:Some("changed outside Session.apply".into())}]}))).unwrap();}
  else{run(session.repo.database(json!({"op":"catalog","path":"catalog.db","command":{"op":"apply","ops":[db::CatalogOp::SetName("Externally changed".into())]}}))).unwrap();}
  assert_eq!(index_state(&app),"fresh","the external writer did not run a host invalidation");app.palettes.electrical.project.source_poll=Some(iced::time::Instant::now()-std::time::Duration::from_secs(6));let task=app.project_observe();drive(&mut app,task);assert_eq!(index_state(&app),"stale");
  let session=app.palettes.electrical.project.session.as_ref().unwrap();assert_eq!(run(session.repo.read(&session.manifest.sheets[0].path)).unwrap(),drawing);assert_eq!(run(session.repo.read(session.repo.filename().unwrap())).unwrap(),original_manifest);
 }
}

#[test]
fn f1_confirmed_archive_keeps_sources_and_restores_interrupted_update_idempotently(){
 let (dir,mut app)=fixture(1);let function=project::guid().unwrap();
 let (manifest_path,logical_path,source_path,manifest_before,logical_before,source_before,task_id,project_id)={
  let session=app.palettes.electrical.project.session.as_mut().unwrap();let sheet=session.manifest.sheets[0].clone();let before=run(session.repo.read(&sheet.path)).unwrap();let mut doc=crate::io::load_bytes(&sheet.path,before.clone()).unwrap();doc.add_entity(EntityType::Text(document::entities::Text::with_value("Interrupted author edit",document::types::Vector3::new(20.0,-140.0,0.0)))).unwrap();let after=ocs_save::serialize_document(&doc,"dwg").unwrap();
  let update=project::updates::Update{files:vec![project::updates::FileChange{sheet:sheet.id,path:sheet.path.clone(),before,after:after.clone()}],forward:vec![db::LogicalOp::PutFunction(db::Function{guid:function.clone(),device:None,definition:"HCR1".into(),role:db::FunctionRole::Standalone,placement:db::Placement::Unplaced,properties:BTreeMap::from([("DESC1".into(),"Retained author data".into())])})],reverse:vec![]};let task_id=run(session.queue_update("interrupted-host-fixture",update)).unwrap();run(session.repo.write(&sheet.path,&after,None,false)).unwrap();
  (session.repo.manifest.clone(),session.manifest.logical.clone(),sheet.path,run(session.repo.read(session.repo.filename().unwrap())).unwrap(),run(session.repo.read(&session.manifest.logical)).unwrap(),after,task_id,session.manifest.id.clone())
 };
 app.palettes.electrical.project.recents.push(manifest_path.clone());let task=app.project_command("AEDELETEPROJECT","");drive(&mut app,task);let task=app.project_submit();drive(&mut app,task);assert_eq!(std::fs::read(&manifest_path).unwrap(),manifest_before,"wrong confirmation cannot remove a manifest");
 let name=app.palettes.electrical.project.session.as_ref().unwrap().manifest.name.clone();app.palettes.electrical.project.state.form.as_mut().unwrap().fields.iter_mut().find(|f|f.key=="confirm").unwrap().value=name;let task=app.project_submit();drive(&mut app,task);
 assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);assert!(app.palettes.electrical.project.session.is_none());assert!(!std::path::Path::new(&manifest_path).exists());assert!(!app.palettes.electrical.project.recents.contains(&manifest_path));assert_eq!(std::fs::read(dir.path().join(&logical_path)).unwrap(),logical_before);assert_eq!(std::fs::read(dir.path().join(&source_path)).unwrap(),source_before);
 let archives:Vec<_>=std::fs::read_dir(dir.path()).unwrap().map(|e|e.unwrap().path()).filter(|p|p.file_name().unwrap().to_string_lossy().starts_with("recovery-")&&p.extension().is_some_and(|e|e=="zip")).collect();assert_eq!(archives.len(),1);let bytes=std::fs::read(&archives[0]).unwrap();let files=project::package::decode(&bytes).unwrap();assert_eq!(project::Manifest::parse(&files["project.ocep"]).unwrap().id,project_id);
 let restored_dir=tempfile::tempdir().unwrap();let mut restored=run(Repository::new(restored_dir.path().join("restored.ocep").to_string_lossy().into_owned()).unwrap().restore(&bytes)).unwrap();let recovered=run(restored.recover_update(&task_id)).unwrap();assert_eq!(recovered.files.len(),1);let after_recovery=run(restored.repo.read(&source_path)).unwrap();run(restored.recover_update(&task_id)).unwrap();assert_eq!(run(restored.repo.read(&source_path)).unwrap(),after_recovery);let functions=run(restored.repo.logical(&restored.manifest,json!({"op":"functions"}))).unwrap();assert_eq!(functions.as_array().unwrap().len(),1);assert_eq!(functions[0]["guid"],function.to_string());assert_eq!(functions[0]["properties"]["DESC1"],"Retained author data");assert_eq!(run(restored.repo.logical(&restored.manifest,json!({"op":"task","guid":task_id}))).unwrap()["state"],"done");
}

#[test]
fn f1_template_sheet_has_new_representation_ids_and_manager_actions_preserve_files(){
 let (_dir,mut app)=fixture(1);let (template,original_bytes,original_ids)={let session=app.palettes.electrical.project.session.as_mut().unwrap();let mut next=session.manifest.clone();next.folders.push("Pasta vazia".into());run(session.save_manifest(next)).unwrap();let sheet=&session.manifest.sheets[0];let bytes=run(session.repo.read(&sheet.path)).unwrap();let doc=crate::io::load_bytes(&sheet.path,bytes.clone()).unwrap();let ids:std::collections::HashSet<_>=doc.entities().filter_map(|e|drawing::record_of(e).and_then(|r|r.guid()).map(|id|id.to_string())).collect();(drawings::source(session,sheet),bytes,ids)};
 let task=app.project_command("AENEWSHEET","");drive(&mut app,task);for field in &mut app.palettes.electrical.project.state.form.as_mut().unwrap().fields{match field.key.as_str(){"number"=>field.value="02".into(),"folder"=>field.value="Pasta vazia".into(),"template"=>field.value=template.clone(),_=>{}}}let task=app.project_submit();drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
 let added=app.palettes.electrical.project.session.as_ref().unwrap().manifest.sheets[1].clone();let session=app.palettes.electrical.project.session.as_ref().unwrap();let doc=saved_document(session,1);let copied:std::collections::HashSet<_>=doc.entities().filter_map(|e|drawing::record_of(e).and_then(|r|r.guid()).map(|id|id.to_string())).collect();assert_eq!(copied.len(),original_ids.len());assert!(copied.is_disjoint(&original_ids));assert_eq!(std::fs::read(&template).unwrap(),original_bytes);assert_eq!(session.manifest.folders,vec!["Pasta vazia"]);assert_eq!(added.folder,"Pasta vazia");
 let task=app.project_command("AEMOVESHEETUP","");drive(&mut app,task);assert_eq!(app.palettes.electrical.project.session.as_ref().unwrap().manifest.sheets[0].id,added.id);let task=app.project_command("AENEXT","");drive(&mut app,task);assert_eq!(app.tabs[app.active_tab].current_path.as_ref().unwrap().to_string_lossy(),template);let task=app.project_command("AEPREV","");drive(&mut app,task);assert_eq!(app.palettes.electrical.project.state.selected,Some(added.id.to_string()));
 let task=app.project_command("AEREMOVESHEET","");drive(&mut app,task);let session=app.palettes.electrical.project.session.as_ref().unwrap();assert_eq!(session.manifest.sheets.len(),1);assert!(run(session.repo.exists(&added.path)).unwrap());assert_eq!(std::fs::read(&template).unwrap(),original_bytes);assert_eq!(session.manifest.folders,vec!["Pasta vazia"]);
}

#[test]
fn f1_control_protocol_runs_project_command_and_reports_validation_error(){
 let (_dir,mut app)=fixture(1);let state=app.automation_op(&json!({"protocol":1,"op":"state"}).to_string());let document_id=state["document_id"].clone();assert!(document_id.is_number(),"{state}");
 let response=app.automation_op(&json!({"protocol":1,"op":"run","cmd":"AEPROJECTPROPERTIES","request_id":"f1-open-form","document_id":document_id}).to_string());assert_eq!(response["ok"],true,"{response}");let epoch=app.project_control_state()["epoch"].as_u64().unwrap();assert_eq!(app.project_control_state()["form"]["command"],"AEPROJECTPROPERTIES");
 let response=app.automation_op(&json!({"protocol":1,"op":"action","name":"electrical_project","action":"field","field":"FEATURE_SCL","value":"NaN","epoch":epoch,"request_id":"f1-field","document_id":document_id}).to_string());assert_eq!(response["ok"],true,"{response}");let response=app.automation_op(&json!({"protocol":1,"op":"action","name":"electrical_project","action":"submit","epoch":epoch,"request_id":"f1-submit","document_id":document_id}).to_string());assert_eq!(response["ok"],false,"validation failure must reach protocol client: {response}");assert!(app.project_control_state()["error"].as_str().unwrap().contains("FEATURE_SCL"));assert_eq!(app.project_control_state()["form"]["page"],1);
}

#[test]
fn f1_representation_identity_and_function_link_survive_dwg_dxf_with_mixed_guid_spelling(){
 let id=project::guid().unwrap();let function=project::guid().unwrap();
 for spelling in [id.to_string(),id.to_string().to_ascii_uppercase(),format!("{{{id}}}")]{
  let mut doc=Document::new();assert!(!doc.app_ids.contains(ocs_electrical::record::APP));drawings::apply_settings(&mut doc,&BTreeMap::new());assert!(doc.app_ids.contains(ocs_electrical::record::APP));
  crate::entities::doc_edit::define_block_raw_doc(&mut doc,"F1_GUID",document::types::Vector3::ZERO,&[EntityType::AttributeDefinition(document::entities::AttributeDefinition::invisible("TAG1","PROBE"))]);let mut entity=EntityType::Insert(drawing::make_insert(&doc,"F1_GUID",p(10.0,0.0),1.0,"SYMS",&std::collections::HashMap::new()));drawing::set_record(&mut entity,&ocs_electrical::record::Record::new("COMPONENT",&spelling).with("FUNCTION",function.to_string()));doc.add_entity(entity).unwrap();assert_eq!(drawings::representation_display(&doc,&id).unwrap().0,"PROBE");
  for ext in ["dwg","dxf"]{let bytes=ocs_save::serialize_document(&doc,ext).unwrap();let reopened=crate::io::load_bytes(&format!("probe.{ext}"),bytes).unwrap();assert_eq!(drawings::representation_display(&reopened,&id).unwrap().0,"PROBE");let records:Vec<_>=reopened.entities().filter_map(drawing::record_of).filter(|r|drawings::has_guid(r,id.as_str())).collect();assert_eq!(records.len(),1);assert_eq!(db::Guid::parse(records[0].get("FUNCTION").unwrap()).unwrap(),function);}
 }
}

// Estes oráculos rodam primeiro contra os produtores da linha de base inalterados. Eles exercitam
// arquivos de CAD reais e o caminho existente de tarefa/mensagem de update, não uma nova API stub.

#[test]
fn f16_ladder_references_and_cross_sheet_consumers_follow_full_project_update() {
    let (_dir, mut app) = fixture(4);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let ladder_ids = |doc: &Document| doc.entities().filter_map(drawing::record_of)
        .filter(|r| r.kind == "LADDER").map(|r| r.id).collect::<std::collections::BTreeSet<_>>();
    let before: Vec<_> = (0..4).map(|i| ladder_ids(&saved_document(&session, i))).collect();
    let task = app.project_command("AEPROJUPDATE", ""); drive(&mut app, task);
    let task = app.project_submit(); drive(&mut app, task);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    for (i, expected) in [100, 104, 108, 112].into_iter().enumerate() {
        let doc = saved_document(session, i);
        let snapshot = drawing::read(&doc);
        assert_eq!(snapshot.schematic.ladders.len(), 1);
        assert_eq!(snapshot.schematic.ladders[0].first_ref, expected, "sheet {} must be renumbered in the full dialog operation", i+1);
        assert_eq!(ladder_ids(&doc), before[i], "renumbering must preserve ladder GUIDs");
        let labels: Vec<_> = doc.entities().filter_map(|entity| match entity {
            EntityType::Text(text) if drawing::record_of(entity).is_some_and(|r| r.kind == "LADDER") => Some(text.value.clone()),
            _ => None,
        }).collect();
        assert!(labels.contains(&expected.to_string()), "visible reference text must agree with its record");
        let component = &snapshot.schematic.components[0];
        let xref = attribute(&doc, component.key, if i == 0 {"XREFNO"} else {"XREF"});
        assert_eq!(xref, if i == 0 {"2-104,3-108,4-112"} else {"1-100"}, "consumers must be calculated after ladder references");
    }
}

#[test]
fn f16_current_manifest_metadata_precedes_tag_format_expansion() {
    let (_dir, mut app) = fixture(1);
    {
        let session = app.palettes.electrical.project.session.as_mut().unwrap();
        let mut next = session.manifest.clone();
        next.defaults.insert("TAGFMT".into(), "%S-%D-%F%N".into());
        next.sheets[0].number = "7A".into();
        next.sheets[0].drawing = "Å-07".into();
        run(session.save_manifest(next)).unwrap();
    }
    let task = app.project_update_drawings(true, false, false, false, 900); drive(&mut app, task);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let snapshot = drawing::read(&saved_document(session, 0));
    assert_eq!(snapshot.schematic.settings.sheet, "7A");
    assert_eq!(snapshot.schematic.settings.drawing, "Å-07");
    assert_eq!(snapshot.schematic.components[0].tag, "7A-Å-07-K900", "tags must use the current effective settings, not the WD_M from before the edit");
}

fn f16_fixed_wire_fixture(session: &Session, sheet_index: usize, value: &str) {
    let sheet = &session.manifest.sheets[sheet_index];
    let mut doc = saved_document(session, sheet_index);
    assert!(doc.block_records.get(drawing::WIRENO_H).is_some(), "fixture needs a real wire-number definition");
    let at = p(20.0, 0.0);
    let snapshot = drawing::read(&doc);
    assert!(snapshot.schematic.networks().iter().any(|network| !network.pins.is_empty()
        && network.wires.iter().any(|key| {let wire=&snapshot.schematic.wires[*key]; ocs_electrical::geom::on_segment(at,wire.a,wire.b,0.05)})), "fixture marker must be on an eligible electrical network");
    let values = std::collections::HashMap::from([("WIRENO".into(),value.into())]);
    let mut marker = EntityType::Insert(drawing::make_insert(&doc,drawing::WIRENO_H,at,1.0,"WIREFIXED",&values));
    drawing::set_record(&mut marker,&ocs_electrical::record::Record::new("WIRENO",&project::guid().unwrap().to_string()));
    doc.add_entity(marker).unwrap();
    let bytes=ocs_save::serialize_document(&doc,"dwg").unwrap();
    run(session.repo.write(&sheet.path,&bytes,None,false)).unwrap();
    let roundtrip=drawing::read(&saved_document(session,sheet_index));
    assert!(roundtrip.wire_numbers.iter().any(|number| number.fixed&&number.text==value));
}

#[test]
fn f16_fixed_wire_on_later_sheet_is_reserved_before_first_allocation() {
    let (_dir, mut app) = fixture(2);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    f16_fixed_wire_fixture(&session,1,"1");
    let task=app.project_update_drawings(false,true,false,false,1); drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    let session=app.palettes.electrical.project.session.as_ref().unwrap();
    let first=drawing::read(&saved_document(session,0));
    assert!(!first.wire_numbers.is_empty(),"the first sheet must receive an allocated number");
    assert!(first.wire_numbers.iter().all(|number| !number.text.eq_ignore_ascii_case("1")),"fixed value on a later unrelated network must already be reserved: {:?}",first.wire_numbers.iter().map(|n|&n.text).collect::<Vec<_>>());
    assert!(drawing::read(&saved_document(session,1)).wire_numbers.iter().any(|n|n.fixed&&n.text=="1"),"fixed author value must remain intact");
}

#[test]
fn f16_conflicting_fixed_wire_numbers_refuse_before_any_task_or_drawing_publish() {
    let (_dir, mut app) = fixture(2);
    let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();
    f16_fixed_wire_fixture(&session,0,"1");f16_fixed_wire_fixture(&session,1,"1");
    let before:Vec<_>=session.manifest.sheets.iter().map(|s|run(session.repo.read(&s.path)).unwrap()).collect();
    let tasks=run(session.repo.logical(&session.manifest,json!({"op":"tasks"}))).unwrap();
    let task=app.project_update_drawings(false,true,false,false,1); drive(&mut app,task);
    let after:Vec<_>=session.manifest.sheets.iter().map(|s|run(session.repo.read(&s.path)).unwrap()).collect();
    let after_tasks=run(session.repo.logical(&session.manifest,json!({"op":"tasks"}))).unwrap();
    assert!(app.palettes.electrical.project.error.is_some()&&before==after&&tasks==after_tasks,
        "preflight must reject before publishing; error={:?}, drawings_changed={}, tasks_changed={}",app.palettes.electrical.project.error,before!=after,tasks!=after_tasks);
}

#[test]
fn f16_repeat_and_project_undo_redo_preserve_numbered_records_and_real_index() {
    fn records(session: &Session) -> Vec<Vec<Vec<String>>> {
        (0..session.manifest.sheets.len()).map(|i| {
            let doc=saved_document(session,i);
            let mut records:Vec<_>=doc.entities().filter_map(drawing::record_of).map(|record|record.encode()).collect();
            records.sort(); records
        }).collect()
    }
    let (_dir,mut app)=fixture(2);
    let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let original:Vec<_>=session.manifest.sheets.iter().map(|s|run(session.repo.read(&s.path)).unwrap()).collect();
    let original_ids:Vec<_>=(0..2).map(|i|saved_document(&session,i).entities().filter_map(drawing::record_of)
        .filter(|r|r.kind=="LADDER").map(|r|r.id).collect::<std::collections::BTreeSet<_>>()).collect();
    let task=app.project_update_drawings_options(false,true,true,false,1,Some((500,2)));drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    // Atualizações duráveis invalidam o índice derivado antes de publicar e, depois
    // de concluídas, o refazem a partir dos desenhos publicados (`reindex_saved`).
    // Nunca consulte uma projeção vazia/desatualizada como se fosse um índice Fresh.
    assert_eq!(index_state(&app),"fresh");
    let task=app.project_rebuild();drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    assert_eq!(index_state(&app),"fresh");
    let session=app.palettes.electrical.project.session.as_ref().unwrap();
    let expected=records(session);let indexed=index_rows(session);
    for (i,first) in [500,508].into_iter().enumerate(){
        let doc=saved_document(session,i);let snapshot=drawing::read(&doc);
        assert_eq!(snapshot.schematic.ladders[0].first_ref,first);assert_eq!(snapshot.schematic.ladders[0].increment,2);
        assert_eq!(doc.entities().filter_map(drawing::record_of).filter(|r|r.kind=="LADDER").map(|r|r.id).collect::<std::collections::BTreeSet<_>>(),original_ids[i]);
    }
    let task=app.project_update_drawings_options(false,true,true,false,1,Some((500,2)));drive(&mut app,task);
    assert_eq!(index_state(&app),"fresh");let reindexed=index_rows(app.palettes.electrical.project.session.as_ref().unwrap());
    let task=app.project_rebuild();drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    assert_eq!(index_state(&app),"fresh");assert_eq!(index_rows(app.palettes.electrical.project.session.as_ref().unwrap()),reindexed,"the automatic reindex equals a full rebuild");
    let session=app.palettes.electrical.project.session.as_ref().unwrap();
    assert_eq!(records(session),expected,"repeating the same plan must not regenerate object GUIDs");assert_eq!(index_rows(session),indexed);
    for _ in 0..2 {let task=app.project_undo(false);drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none());}
    let session=app.palettes.electrical.project.session.as_ref().unwrap();
    assert_eq!(session.manifest.sheets.iter().map(|s|run(session.repo.read(&s.path)).unwrap()).collect::<Vec<_>>(),original,"Undo must restore the exact authored CAD bytes");
    assert_eq!(index_state(&app),"fresh");let reindexed=index_rows(app.palettes.electrical.project.session.as_ref().unwrap());
    let task=app.project_rebuild();drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    assert_eq!(index_state(&app),"fresh");assert_eq!(index_rows(app.palettes.electrical.project.session.as_ref().unwrap()),reindexed,"the automatic reindex equals a full rebuild");
    assert!(!index_rows(app.palettes.electrical.project.session.as_ref().unwrap()).is_empty());
    for _ in 0..2 {let task=app.project_undo(true);drive(&mut app,task);assert!(app.palettes.electrical.project.error.is_none());}
    assert_eq!(index_state(&app),"fresh");let reindexed=index_rows(app.palettes.electrical.project.session.as_ref().unwrap());
    let task=app.project_rebuild();drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_none(),"{:?}",app.palettes.electrical.project.error);
    assert_eq!(index_state(&app),"fresh");assert_eq!(index_rows(app.palettes.electrical.project.session.as_ref().unwrap()),reindexed,"the automatic reindex equals a full rebuild");
    let session=app.palettes.electrical.project.session.as_ref().unwrap();assert_eq!(records(session),expected);assert_eq!(index_rows(session),indexed);
}

#[test]
fn f16_invalid_options_and_ladder_overflow_preserve_manifest_sources_and_tasks() {
    for (field,value) in [("ladder_increment","0"),("ladder_start","4294967295"),("start","not-a-number"),("wires","maybe")] {
        let (_dir,mut app)=fixture(2);let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();
        let before:Vec<_>=session.manifest.sheets.iter().map(|s|run(session.repo.read(&s.path)).unwrap()).collect();
        let manifest=run(session.repo.read(session.repo.filename().unwrap())).unwrap();let tasks=run(session.repo.logical(&session.manifest,json!({"op":"tasks"}))).unwrap();
        let task=app.project_command("AEPROJUPDATE","");drive(&mut app,task);
        app.palettes.electrical.project.state.form.as_mut().unwrap().fields.iter_mut().find(|f|f.key==field).expect("explicit update option must be present").value=value.into();
        app.command_line.last_error=None;let task=app.project_submit();drive(&mut app,task);
        assert!(app.command_line.last_error.is_some()||app.palettes.electrical.project.error.is_some(),"{field}={value} must refuse");
        assert_eq!(run(session.repo.read(session.repo.filename().unwrap())).unwrap(),manifest);
        assert_eq!(session.manifest.sheets.iter().map(|s|run(session.repo.read(&s.path)).unwrap()).collect::<Vec<_>>(),before);
        assert_eq!(run(session.repo.logical(&session.manifest,json!({"op":"tasks"}))).unwrap(),tasks);
    }
}

#[test]
fn f16_fixed_conflict_preserves_the_complete_project_tree_and_permanent_rows() {
    fn tree(root:&std::path::Path)->BTreeMap<String,String>{
        fn visit(root:&std::path::Path,path:&std::path::Path,out:&mut BTreeMap<String,String>){
            for entry in std::fs::read_dir(path).unwrap(){let path=entry.unwrap().path();if path.is_dir(){visit(root,&path,out);}else{out.insert(path.strip_prefix(root).unwrap().to_string_lossy().into_owned(),project::hash(&std::fs::read(path).unwrap()));}}
        }
        let mut out=BTreeMap::new();visit(root,root,&mut out);out
    }
    let (_dir,mut app)=fixture(2);let session=app.palettes.electrical.project.session.as_ref().unwrap().clone();
    f16_fixed_wire_fixture(&session,0,"1");f16_fixed_wire_fixture(&session,1,"1");
    let rows=|session:&Session|["tasks","functions","devices"].map(|op|run(session.repo.logical(&session.manifest,json!({"op":op}))).unwrap());
    let before_rows=rows(&session);let before=tree(session.repo.root());
    let task=app.project_update_drawings(false,true,false,false,1);drive(&mut app,task);
    assert!(app.palettes.electrical.project.error.is_some());
    assert_eq!(rows(&session),before_rows);assert_eq!(tree(session.repo.root()),before,"no staging, manifest, permanent database, index or source may be published on preflight failure");
}

include!("independent_review.rs");

include!("independent_modes.rs");

include!("independent_tag1f.rs");

#[path = "provider_checkpoint_tests.rs"]
mod provider_checkpoint_tests;

#[path = "validation_freshness_tests.rs"]
mod validation_freshness_tests;

#[path = "validation_sheet_tests.rs"]
mod validation_sheet_tests;

#[path = "validation_lock_tests.rs"]
mod validation_lock_tests;

#[path = "validation_numbering_tests.rs"]
mod validation_numbering_tests;

#[path = "validation_restore_tests.rs"]
mod validation_restore_tests;

#[path = "validation_ops_tests.rs"]
mod validation_ops_tests;

/// Um erro do painel vai uma vez para o histórico. Antes, cada observação de
/// manutenção (a cada atualização da tela) o reemitia enquanto ele ficava no
/// topo do painel: "fonte WDP ausente" apareceu 13 vezes para uma tentativa.
/// Cancelar e abrir outro formulário limpam o erro do topo do painel.
#[test]
fn f1_panel_error_is_logged_once_and_cleared_by_cancel_or_a_new_form(){
 let (_dir,mut app)=fixture(1);
 let fail=|app:&mut OpenCADStudio|{let task=app.project_command("AEPROJECTPROPERTIES","");drive(app,task);let form=app.palettes.electrical.project.state.form.as_mut().unwrap();let k=form.fields.iter().position(|f|f.key=="FEATURE_SCL").unwrap();form.fields[k].value="abc".into();let task=app.project_submit();drive(app,task);assert!(app.palettes.electrical.project.error.is_some());};
 fail(&mut app);let logged=app.command_line.error_revision;
 let observe=|app:&mut OpenCADStudio|for n in 0..5u64{app.palettes.electrical.project.observed=vec![(900+n,1,1,1,true)];let task=app.project_observe();drive(app,task);};
 observe(&mut app);
 assert_eq!(app.command_line.error_revision,logged,"maintenance completions must not log the standing error again");
 assert!(app.palettes.electrical.project.error.is_some(),"the error stays visible until the user acts");
 // Um erro novo de uma manutenção (fonte alterada fora da sessão) é registrado uma vez.
 app.palettes.electrical.project.source_key=Some("other".into());app.palettes.electrical.project.observed.clear();let task=app.project_observe();drive(&mut app,task);
 assert_eq!(app.command_line.error_revision,logged+1);observe(&mut app);assert_eq!(app.command_line.error_revision,logged+1);
 let epoch=app.palettes.electrical.project.epoch;let task=app.on_electrical_project(ProjectMsg::Cancel{epoch});drive(&mut app,task);
 assert!(app.palettes.electrical.project.error.is_none(),"Cancel closes the form and its error");
 fail(&mut app);let task=app.project_command("AENEWSHEET","");drive(&mut app,task);
 assert!(app.palettes.electrical.project.error.is_none(),"a new form is a new operation");
}

/// Recentes pelo nome do projeto (não pelo nome do arquivo) e folhas com nome
/// amigável na aba, no título, depois de fechar o projeto e na tela inicial.
#[test]
fn f1_project_names_and_sheet_captions_survive_close_and_reach_recents(){
 let (_dir,mut app)=fixture(2);let session=app.palettes.electrical.project.session.clone().unwrap();let manifest=session.repo.manifest.clone();
 let sheet=session.manifest.sheets[0].clone();let path=std::path::PathBuf::from(drawings::source(&session,&sheet));drop(session);
 let task=app.project_open_sheet(&sheet.id.to_string());drive(&mut app,task);let i=app.active_tab;
 assert_eq!(app.tabs[i].current_path.as_deref(),Some(path.as_path()));
 assert_eq!(app.tab_caption(i),"Sheet 1 – Sheet 1","the window title uses the sheet caption, not the GUID file name");
 assert_eq!(sheet_tabs::project_name(&manifest).as_deref(),Some("Electrical F1 fixture"));
 assert!(app.palettes.electrical.project.recents.contains(&manifest));
 let task=app.project_command("AECLOSEPROJECT","");drive(&mut app,task);
 assert!(app.palettes.electrical.project.session.is_none());
 assert_eq!(app.electrical_tab_captions()[i].as_deref(),Some("Sheet 1 – Sheet 1"),"open sheets keep a readable tab after the project closes");
 assert_eq!(app.tab_caption(i),"Sheet 1 – Sheet 1");
 assert_eq!(recent_document_name(&path).as_deref(),Some("Sheet 1 – Sheet 1 (Electrical F1 fixture)"));
 assert_eq!(recent_document_name(std::path::Path::new("/elsewhere/plain.dwg")),None);
 // Numa sessão nova, o recente é lido do manifesto: o nome do projeto, não "fixture".
 sheet_tabs::forget(&manifest);app.palettes.electrical.project.learned.clear();assert_eq!(sheet_tabs::project_name(&manifest),None);
 app.project_learn_recents();assert_eq!(sheet_tabs::project_name(&manifest).as_deref(),Some("Electrical F1 fixture"));
 assert_eq!(recent_document_name(&path).as_deref(),Some("Sheet 1 – Sheet 1 (Electrical F1 fixture)"));
}

/// A dica da aba de folha abre acima: abaixo dela abre a lista de layouts.
#[test]
fn f1_sheet_tab_tip_opens_above_the_layout_list(){
 assert!(matches!(SHEET_TAB_TIP,crate::ui::kit::TipPosition::Top));
}
