//! Prefixos de linha WDP em Unicode. Entradas de propriedade desconhecidas são preservadas
//! literalmente nos padrões do manifesto (`WDP:<prefix>`); a exportação informa os dados exclusivos do formato nativo.
use std::collections::BTreeMap;
use crate::{Manifest,Sheet,Result};

pub fn text(bytes:&[u8])->Result<String> {
    if bytes.starts_with(&[255,254])||bytes.starts_with(&[254,255]) {
        let little=bytes[0]==255;
        if bytes.len()%2!=0{return Err("Truncated UTF-16 WDP".into());}
        let words:Vec<_>=bytes[2..].chunks_exact(2).map(|p|if little{u16::from_le_bytes([p[0],p[1]])}else{u16::from_be_bytes([p[0],p[1]])}).collect();
        String::from_utf16(&words).map_err(|e|e.to_string())
    }else{String::from_utf8(bytes.strip_prefix(&[239,187,191]).unwrap_or(bytes).to_vec()).map_err(|e|e.to_string())}
}

pub fn parse(name:String,bytes:&[u8])->Result<Manifest> {
    let mut project=Manifest::new(name)?;
    let mut section=String::new();let mut subsection=String::new();let mut descriptions=BTreeMap::new();
    let mut folder=String::new();let mut sheet_description=Vec::new();let mut reference=false;
    for raw in text(bytes)?.lines() {
        let line=raw.trim();if line.is_empty(){continue;}
        if ["*[","?[","+["].iter().any(|prefix|line.starts_with(prefix)) {
            let close=line.find(']').ok_or("Malformed WDP property")?;
            if line[2..close].parse::<u32>().is_err(){return Err("Invalid WDP property index".into());}
            if line.starts_with("*["){descriptions.insert(line[2..close].parse::<u32>().map_err(|e|e.to_string())?,line[close+1..].to_string());}
            project.defaults.insert(format!("WDP:{}",&line[..=close]),line[close+1..].to_string());continue;
        }
        if let Some(value)=line.strip_prefix("=====SUB="){folder=value.trim().into();if !folder.is_empty()&&!project.folders.contains(&folder){project.folders.push(folder.clone());}continue;}
        if line=="====REF"{reference=true;continue;}
        if let Some(value)=line.strip_prefix("==="){sheet_description.push(value.to_string());continue;}
        if let Some(value)=line.strip_prefix("=="){subsection=value.trim().into();continue;}
        if let Some(value)=line.strip_prefix('='){section=value.trim().into();subsection.clear();continue;}
        let path=line.replace('\\',"/");
        if path.to_ascii_lowercase().ends_with(".dwg")||path.to_ascii_lowercase().ends_with(".dxf") {
            crate::manifest::relative(&path)?;
            let id=crate::guid()?;
            let mut overrides=BTreeMap::new();if reference{overrides.insert("WDP_REFERENCE_ONLY".into(),"1".into());}
            project.sheets.push(Sheet{id,path,number:(project.sheets.len()+1).to_string(),drawing:String::new(),description:sheet_description.join("\n"),folder:folder.clone(),section:section.clone(),subsection:subsection.clone(),overrides});
            sheet_description.clear();reference=false;
        } else {return Err(format!("Unsupported WDP entry: {line}"));}
    }
    project.description=descriptions.into_values().collect::<Vec<_>>().join("\n");project.validate()?;Ok(project)
}

pub fn export(project:&Manifest)->Result<(Vec<u8>,String)> {
    export_with(project,|sheet|sheet.path.replace('/',"\\"))
}

/// Exporta para um WDP gravado em `wdp`, com o projeto em `root`. Como no AutoCAD
/// Electrical, a folha dentro da pasta do WDP (ou de uma subpasta) é gravada com o
/// caminho relativo ao WDP; fora dela, com o caminho completo. Assim o WDP abre de
/// onde foi salvo, e não só na pasta do projeto. Use caminhos canônicos.
pub fn export_for(project:&Manifest,root:&std::path::Path,wdp:&std::path::Path)->Result<(Vec<u8>,String)> {
    let folder=wdp.parent().ok_or("Missing WDP directory")?;
    export_with(project,|sheet|{
        let full=root.join(&sheet.path);
        match full.strip_prefix(folder){
            Ok(relative)=>relative.components().map(|part|part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("\\"),
            Err(_)=>full.to_string_lossy().into_owned(),
        }
    })
}

fn export_with(project:&Manifest,location:impl Fn(&Sheet)->String)->Result<(Vec<u8>,String)> {
    project.validate()?;
    let mut lines=Vec::new();
    lines.extend(project.description.lines().enumerate().map(|(i,line)|format!("*[{}]{line}",i+1)));
    for (key,value) in &project.defaults {if let Some(key)=key.strip_prefix("WDP:").filter(|key|!key.starts_with("*[")){lines.push(format!("{key}{value}"));}}
    let mut section="";let mut subsection="";let mut folder="";
    for sheet in &project.sheets {
        if section!=sheet.section{lines.push(format!("={}",sheet.section));section=&sheet.section;subsection="";}
        if subsection!=sheet.subsection{lines.push(format!("=={}",sheet.subsection));subsection=&sheet.subsection;}
        if folder!=sheet.folder{lines.push(format!("=====SUB={}",sheet.folder));folder=&sheet.folder;}
        for text in sheet.description.lines(){lines.push(format!("==={text}"));}
        if sheet.overrides.get("WDP_REFERENCE_ONLY").is_some_and(|s|s=="1"){lines.push("====REF".into());}
        lines.push(location(sheet));
    }
    let text=lines.join("\r\n")+"\r\n";
    let bytes=[vec![255,254],text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
    Ok((bytes,"WDP does not contain native logical functions, pending tasks, GUID links or complete catalogs. Keep the native .ocep project/package.".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn drawing_lines(bytes:&[u8])->Vec<String>{
        text(bytes).unwrap().lines().filter(|line|line.to_ascii_lowercase().ends_with(".dwg")).map(String::from).collect()
    }

    #[test]
    fn wdp_paths_are_relative_to_where_the_wdp_is_saved_or_complete(){
        let mut project=Manifest::new("Teste".into()).unwrap();
        project.sheets.push(Sheet{id:crate::guid().unwrap(),path:"sheets/a.dwg".into(),number:"1".into(),drawing:String::new(),description:String::new(),folder:String::new(),section:String::new(),subsection:String::new(),overrides:Default::default()});
        let root=Path::new("/dados/OCD/Teste F1");
        // Na pasta do projeto: igual ao export() de antes.
        let (inside,_)=export_for(&project,root,&root.join("Teste F1.wdp")).unwrap();
        assert_eq!(drawing_lines(&inside),["sheets\\a.dwg"]);
        assert_eq!(inside,export(&project).unwrap().0);
        // Numa pasta acima do projeto: relativo, descendo até a folha.
        let (above,_)=export_for(&project,root,Path::new("/dados/Teste F1.wdp")).unwrap();
        assert_eq!(drawing_lines(&above),["OCD\\Teste F1\\sheets\\a.dwg"]);
        // Em outra pasta: caminho completo.
        let (outside,_)=export_for(&project,root,Path::new("/home/rogerio/Teste F1.wdp")).unwrap();
        assert_eq!(drawing_lines(&outside),["/dados/OCD/Teste F1/sheets/a.dwg"]);
    }
}
