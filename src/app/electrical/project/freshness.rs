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
   #[cfg(not(target_arch="wasm32"))] {
    use db::CatalogStore;
    let path=std::path::Path::new(&catalog.path);let path=if path.is_absolute(){path.to_path_buf()}else{session.repo.root().join(path)};
    let store=db::SqliteCatalogStore::open(&path).map_err(|e|crate::tf!("External catalog {} is unavailable: {e}",catalog.path).into_owned())?;
    let info=store.catalog_info().map_err(|e|e.to_string());let closed=store.close().map_err(|e|e.to_string());let info=info?;closed?;serde_json::to_value(info).map_err(|e|e.to_string())?
   }
   #[cfg(target_arch="wasm32")] {return Err(crate::tf!("External catalog {} is unavailable in this browser; import a local project catalog before rebuilding",catalog.path).into_owned());}
  }else{session.repo.database(json!({"op":"catalog","path":catalog.path,"command":{"op":"info"}})).await?};
  if info["catalog_id"]!=json!(catalog.id){return Err(crate::tf!("Catalog identity changed: {}",catalog.path).into_owned());}
  sources.insert(format!("catalog:{}",catalog.id),info);
 }
 Ok(project::hash(&serde_json::to_vec(&sources).map_err(|e|e.to_string())?))
}
