//! Pacotes de projeto portáteis e limitados. Nunca extrai caminhos ZIP arbitrários.
use std::{collections::BTreeMap,io::{Cursor,Read,Write}};
use serde_json::json;
use crate::{Manifest,Repository,Session,Result};
pub const MAX_PACKAGE:usize=512*1024*1024;

pub fn encode(files:&BTreeMap<String,Vec<u8>>)->Result<Vec<u8>> {
    let mut zip=zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path,bytes) in files {
        crate::manifest::relative(path)?;
        zip.start_file(path,zip::write::SimpleFileOptions::default()).map_err(|e|e.to_string())?;
        zip.write_all(bytes).map_err(|e|e.to_string())?;
    }
    Ok(zip.finish().map_err(|e|e.to_string())?.into_inner())
}
pub fn decode(bytes:&[u8])->Result<BTreeMap<String,Vec<u8>>> {
    if bytes.len()>MAX_PACKAGE{return Err("Project package exceeds 512 MiB".into());}
    let mut zip=zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e|e.to_string())?;
    if zip.len()>4096{return Err("Project package has too many entries".into());}
    let mut files=BTreeMap::new();let mut names=std::collections::HashSet::new();let mut total=0usize;
    for i in 0..zip.len() {
        let mut entry=zip.by_index(i).map_err(|e|e.to_string())?;
        if entry.is_dir(){continue;}
        let name=entry.name().map_err(|e|e.to_string())?.into_owned();
        crate::manifest::relative(&name)?;
        if entry.unix_mode().is_some_and(|mode|mode&0o170000==0o120000){return Err("Symbolic links are not allowed in project packages".into());}
        if !names.insert(name.to_lowercase()){return Err("Duplicate package path".into());}
        let size=usize::try_from(entry.size()).map_err(|_|"Package entry is too large")?;
        total=total.checked_add(size).ok_or("Package size overflow")?;
        if total>MAX_PACKAGE{return Err("Expanded project package exceeds 512 MiB".into());}
        let mut data=Vec::new();
        entry.by_ref().take((size+1)as u64).read_to_end(&mut data).map_err(|e|e.to_string())?;
        if data.len()!=size{return Err("Truncated project package entry".into());}
        files.insert(name,data);
    }
    let manifest=Manifest::parse(files.get("project.ocep").ok_or("Package has no project.ocep")?)?;
    manifest.validate_manifest_location("project.ocep")?;
    for path in std::iter::once(&manifest.logical).chain(manifest.sheets.iter().map(|s|&s.path)).chain(manifest.catalogs.iter().filter(|c|!c.external).map(|c|&c.path)).chain(manifest.dependencies.iter()) {
        if !files.contains_key(path){return Err(format!("Required package file is missing: {path}"));}
    }
    Ok(files)
}

impl Repository {
    pub async fn copy_independent(self,bytes:&[u8],name:String)->Result<Session> {
        let mut files=decode(bytes)?;
        let mut manifest=Manifest::parse(files.get("project.ocep").ok_or("Missing project manifest")?)?;
        let previous=manifest.id.clone();let original_logical=manifest.logical.clone();manifest.id=crate::guid()?;manifest.name=name;manifest.revision=0;
        manifest.logical=format!("{}.data.db",manifest.id);manifest.index=format!("{}.index.db",manifest.id);
        #[cfg(not(target_arch="wasm32"))] let lease=self.acquire()?;
        manifest.validate()?;
        self.preflight_new(&manifest).await?;
        let bytes=files.remove(&original_logical).ok_or("Missing permanent database")?;
        self.database(json!({"op":"import","path":manifest.logical,"kind":"logical","bytes":bytes})).await?;
        self.database(json!({"op":"reidentify","path":manifest.logical,"expected":previous,"owner":manifest.id})).await?;
        for catalog in manifest.catalogs.iter().filter(|c|!c.external){self.database(json!({"op":"import","path":catalog.path,"kind":"catalog","bytes":files.remove(&catalog.path).ok_or("Missing catalog")?})).await?;let info=self.database(json!({"op":"catalog","path":catalog.path,"command":{"op":"info"}})).await?;if info["catalog_id"]!=json!(catalog.id){return Err("Package catalog identity mismatch".into());}}
        for path in manifest.sheets.iter().map(|s|&s.path).chain(manifest.dependencies.iter()) {self.write(path,files.get(path).ok_or("Missing project file")?,None,true).await?;}
        self.write(self.filename()?,&manifest.bytes()?,None,true).await?;self.load(#[cfg(not(target_arch="wasm32"))] lease).await
    }
    /// Restaura num destino vazio, preservando a identidade da origem. Uma cópia
    /// pode depois receber explicitamente um novo ID de projeto via copy_independent.
    pub async fn restore(self,bytes:&[u8])->Result<Session> {
        let mut files=decode(bytes)?;
        let manifest=Manifest::parse(files.get("project.ocep").ok_or("Missing project manifest")?)?;
        #[cfg(not(target_arch="wasm32"))] let lease=self.acquire()?;
        // Não sobrescreve um projeto, nem mesmo um cujo BD permanente esteja ausente.
        self.preflight_new(&manifest).await?;
        let logical=files.remove(&manifest.logical).ok_or("Missing permanent database")?;
        self.database(json!({"op":"import","path":manifest.logical,"kind":"logical","bytes":logical})).await?;
        let owner=self.logical(&manifest,json!({"op":"project_id"})).await?;
        if owner!=json!(manifest.id){return Err("Package database owner does not match its manifest; retained for recovery".into());}
        for catalog in manifest.catalogs.iter().filter(|c|!c.external) {
            let bytes=files.remove(&catalog.path).ok_or("Missing project catalog")?;
            self.database(json!({"op":"import","path":catalog.path,"kind":"catalog","bytes":bytes})).await?;
            let info=self.database(json!({"op":"catalog","path":catalog.path,"command":{"op":"info"}})).await?;
            if info["catalog_id"]!=json!(catalog.id){return Err("Package catalog identity mismatch".into());}
        }
        // Só os arquivos declarados no manifesto são publicados; nunca extrai entradas
        // extras desconhecidas, arquivos de trava nem um índice derivado não confiável.
        for path in manifest.sheets.iter().map(|s|&s.path).chain(manifest.dependencies.iter()) {
            self.write(path,files.get(path).ok_or("Missing project dependency")?,None,true).await?;
        }
        self.write(self.filename()?,&manifest.bytes()?,None,true).await?;
        self.load(#[cfg(not(target_arch="wasm32"))] lease).await
    }
}
