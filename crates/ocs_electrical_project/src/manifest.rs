use std::collections::{BTreeMap, HashSet};
use serde::{Serialize,Deserialize};
use crate::{db::Guid,Result};

pub const VERSION:u32=1;

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version:u32,
    pub id:Guid,
    pub revision:u64,
    pub name:String,
    pub description:String,
    pub logical:String,
    pub index:String,
    #[serde(default)] pub catalogs:Vec<CatalogRef>,
    #[serde(default)] pub folders:Vec<String>,
    #[serde(default)] pub sheets:Vec<Sheet>,
    #[serde(default)] pub defaults:BTreeMap<String,String>,
    #[serde(default)] pub title_block:BTreeMap<String,String>,
    #[serde(default)] pub dependencies:Vec<String>,
}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
pub struct CatalogRef { pub id:Guid,pub path:String,#[serde(default)] pub external:bool }

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
pub struct Sheet {
    pub id:Guid,pub path:String,pub number:String,pub drawing:String,pub description:String,
    #[serde(default)] pub folder:String,
    #[serde(default)] pub section:String,
    #[serde(default)] pub subsection:String,
    #[serde(default)] pub overrides:BTreeMap<String,String>,
}

pub fn relative(path:&str)->Result<()> {
    if path.is_empty() || path.contains(['\\',':','\0']) || path.starts_with('/') ||
       path.split('/').any(|part|part.is_empty()||matches!(part,"."|"..")) {
        return Err(format!("Unsafe project-relative path: {path}"));
    }
    if path.split('/').any(|part| {let part=part.to_ascii_lowercase(); part.ends_with("-journal")||part.ends_with("-wal")||part.ends_with("-shm")||part.contains("-mj")}) {
        return Err("SQLite sidecar names are reserved".into());
    }
    Ok(())
}

impl Manifest {
    pub fn new(name:String)->Result<Self> {
        let id=crate::guid()?;
        let stem=id.to_string();
        let manifest=Self {version:VERSION,id,revision:0,name,description:String::new(),
            logical:format!("{stem}.data.db"),index:format!("{stem}.index.db"),catalogs:vec![],
            folders:vec![],sheets:vec![],defaults:BTreeMap::new(),title_block:BTreeMap::new(),dependencies:vec![]};
        manifest.validate()?; Ok(manifest)
    }
    pub fn validate(&self)->Result<()> {
        if self.version!=VERSION {return Err(format!("Unsupported project version {}",self.version));}
        if self.name.trim().is_empty(){return Err("Project name is required".into());}
        relative(&self.logical)?;relative(&self.index)?;
        if self.logical.contains('/')||self.index.contains('/')||!self.logical.ends_with(".db")||!self.index.ends_with(".db")||self.logical.eq_ignore_ascii_case(&self.index) {
            return Err("Logical database and index must have distinct .db filenames".into());
        }
        let mut ids=HashSet::new();let mut paths=HashSet::from([self.logical.to_lowercase(),self.index.to_lowercase()]);
        let mut numbers=HashSet::new();
        for sheet in &self.sheets {
            relative(&sheet.path)?;
            if !["dwg","dxf"].iter().any(|ext|sheet.path.to_ascii_lowercase().ends_with(&format!(".{ext}"))){return Err("Project sheets must be DWG or DXF".into());}
            if !ids.insert(sheet.id.clone())||!paths.insert(sheet.path.to_lowercase())||sheet.number.trim().is_empty()||!numbers.insert(sheet.number.to_lowercase()) {
                return Err("Sheet identity, path and nonempty sheet number must be unique".into());
            }
            if !sheet.folder.is_empty()&&!self.folders.contains(&sheet.folder){return Err("Sheet references an unknown folder".into());}
        }
        for catalog in &self.catalogs {
            if !catalog.external {relative(&catalog.path)?; if catalog.path.contains('/')||!catalog.path.ends_with(".db")||!paths.insert(catalog.path.to_lowercase()){return Err("Invalid or conflicting catalog path".into());}}
        }
        for path in &self.dependencies {relative(path)?; if path.to_ascii_lowercase().ends_with(".ocep")||!paths.insert(path.to_lowercase()){return Err("Dependency conflicts with the project manifest or another source".into());}}
        for path in &paths{if paths.iter().any(|other|other!=path&&other.starts_with(&format!("{path}/"))){return Err("Project file and directory paths conflict".into());}}
        Ok(())
    }
    pub fn bytes(&self)->Result<Vec<u8>> {self.validate()?;serde_json::to_vec_pretty(self).map_err(|e|e.to_string())}
    /// O próprio manifesto também é um arquivo, nunca uma pasta-pai de uma
    /// origem declarada. Verifica tanto o nome de destino portátil quanto o real.
    pub(crate) fn validate_manifest_location(&self,filename:&str)->Result<()> {
        relative(filename)?;
        let filename=filename.to_lowercase();
        for path in std::iter::once(&self.logical).chain(std::iter::once(&self.index))
            .chain(self.catalogs.iter().filter(|c|!c.external).map(|c|&c.path))
            .chain(self.sheets.iter().map(|s|&s.path)).chain(self.dependencies.iter()) {
            let path=path.to_lowercase();
            if path==filename||path.starts_with(&format!("{filename}/"))||filename.starts_with(&format!("{path}/")) {
                return Err("Project source conflicts with the manifest file location".into());
            }
        }
        Ok(())
    }
    pub fn parse(bytes:&[u8])->Result<Self> {let out:Self=serde_json::from_slice(bytes).map_err(|e|e.to_string())?;out.validate()?;Ok(out)}
    pub fn effective(&self,sheet:&Sheet)->BTreeMap<String,String> {
        let mut values=self.defaults.clone();values.extend(sheet.overrides.clone());
        values.insert("SHEET".into(),sheet.number.clone());values.insert("SHEETDWGNAME".into(),sheet.drawing.clone());values
    }
    pub fn move_sheet(&mut self,id:&Guid,offset:isize)->Result<()> {
        let from=self.sheets.iter().position(|sheet|&sheet.id==id).ok_or("Sheet no longer exists")?;
        let to=from.saturating_add_signed(offset).min(self.sheets.len()-1);self.sheets.swap(from,to);Ok(())
    }
}
