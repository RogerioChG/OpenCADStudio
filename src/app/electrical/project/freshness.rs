//! Verificação das origens do índice derivado. A linha de base pertence à
//! sessão ativa do hospedeiro: abrir uma sessão invalida o índice em disco.
use super::*;

pub(super) async fn key(session:&Session)->Result<String,String>{
 key_inner(session,true).await
}
pub(super) async fn permanent_key(session:&Session)->Result<String,String>{
 key_inner(session,false).await
}
async fn key_inner(session:&Session,drawings:bool)->Result<String,String>{
 let manifest=session.repo.read(session.repo.filename()?).await?;
 if project::hash(&manifest)!=session.manifest_hash{return Err(crate::t!("Project manifest changed outside the active session").into_owned());}
 let mut sources=BTreeMap::new();sources.insert("manifest".to_string(),json!(session.manifest_hash));
 for op in ["project_id","properties","devices","functions","tasks","decisions"]{
  sources.insert(format!("logical:{op}"),session.repo.logical(&session.manifest,json!({"op":op})).await?);
 }
 for device in sources["logical:devices"].as_array().ok_or(crate::t!("Invalid logical device list").into_owned())?.clone(){
  let id=device["guid"].as_str().ok_or(crate::t!("Invalid logical device identity").into_owned())?;
  sources.insert(format!("parts:{id}"),session.repo.logical(&session.manifest,json!({"op":"part_assignments","guid":id})).await?);
 }
 if drawings{for sheet in &session.manifest.sheets{sources.insert(format!("drawing:{}",sheet.id),json!(session.repo.content_hash(&sheet.path).await?));}}
 for catalog in &session.manifest.catalogs{
  let info=if catalog.external{
   {
    use db::CatalogStore;
    let path=std::path::Path::new(&catalog.path);let path=if path.is_absolute(){path.to_path_buf()}else{session.repo.root().join(path)};
    let store=db::SqliteCatalogStore::open(&path).map_err(|e|crate::tf!("External catalog {} is unavailable: {e}",catalog.path).into_owned())?;
    let info=store.catalog_info().map_err(|e|e.to_string());let closed=store.close().map_err(|e|e.to_string());let info=info?;closed?;serde_json::to_value(info).map_err(|e|e.to_string())?
   }
  }else{session.repo.database(json!({"op":"catalog","path":catalog.path,"command":{"op":"info"}})).await?};
  if info["catalog_id"]!=json!(catalog.id){return Err(crate::tf!("Catalog identity changed: {}",catalog.path).into_owned());}
  sources.insert(format!("catalog:{}",catalog.id),info);
 }
 Ok(project::hash(&serde_json::to_vec(&sources).map_err(|e|e.to_string())?))
}

/// Estado observado de uma aba de folha do projeto: (aba, geração do documento,
/// revisão de edição, identidade do conteúdo, modificado). Só a geração e a
/// identidade do conteúdo dizem se o desenho mudou; a revisão e a marca de
/// modificado também mudam com zoom, pan, troca de aba e outros estados de sessão.
pub(super) type Observed=(u64,u64,u64,u64,bool);

pub(super) fn observed(tab:&crate::app::tab_document::DocumentTab)->Observed{
 (tab.id,tab.document_generation,tab.edit_revision,tab.history.checkpoint.current_token(),tab.dirty)
}

/// Diz se a passagem de `before` para `after` deixa o índice derivado desatualizado.
/// Abrir ou fechar uma folha sem alterações não muda nada: o índice foi feito
/// com o conteúdo salvo, que é o mesmo da aba. Uma folha modificada que abre ou
/// fecha (descartar) muda; uma folha aberta muda quando o seu conteúdo muda.
pub(super) fn content_changed(before:&[Observed],after:&[Observed])->bool{
 let find=|list:&[Observed],id:u64|list.iter().find(|entry|entry.0==id).copied();
 before.iter().any(|old|match find(after,old.0){Some(new)=>old.1!=new.1||old.3!=new.3,None=>old.4})
  ||after.iter().any(|new|find(before,new.0).is_none()&&new.4)
}

#[cfg(test)]
mod observed_tests {
 use super::content_changed;
 #[test]
 fn f1_index_warning_ignores_clean_tabs_and_session_only_state(){
  // Abrir e fechar folhas sem alterações não desatualiza o índice.
  assert!(!content_changed(&[],&[(1,1,0,10,false)]));
  assert!(!content_changed(&[(1,1,0,10,false)],&[]));
  // Zoom, pan ou troca de aba: muda a revisão e a marca de modificado, não o conteúdo.
  assert!(!content_changed(&[(1,1,0,10,false)],&[(1,1,3,10,true)]));
  assert!(!content_changed(&[(1,1,3,10,true)],&[(1,1,3,10,false)]));
  // Edição real, documento trocado, folha modificada descartada ou aberta já modificada.
  assert!(content_changed(&[(1,1,0,10,false)],&[(1,1,1,11,true)]));
  assert!(content_changed(&[(1,1,0,10,false)],&[(1,2,0,10,false)]));
  assert!(content_changed(&[(1,1,1,11,true)],&[]));
  assert!(content_changed(&[],&[(1,1,1,11,true)]));
 }
}
