use std::path::{Path,PathBuf};
use std::sync::Arc;
use serde::{Serialize,Deserialize};
use serde_json::{json,Value};
use crate::{db::{self,LogicalOp},Manifest,Result};

#[derive(Debug,Clone,Serialize,Deserialize,PartialEq,Eq)]
pub struct Repository { pub manifest:String }

#[derive(Debug,Clone)]
pub struct Session {
    pub repo:Repository,
    pub manifest:Manifest,
    pub manifest_hash:String,
    pub tasks:Vec<db::PendingTask>,
    #[cfg(not(target_arch="wasm32"))]
    _lease:Arc<std::fs::File>,
}

impl Repository {
    /// Enumera os manifestos OPFS existentes sem abrir nem consultar o SQLite.
    #[cfg(target_arch="wasm32")]
    pub async fn stored_projects()->Result<Vec<(String,String)>> {
        serde_json::from_value(bridge(json!({"op":"list_projects"})).await?)
            .map_err(|e|format!("Invalid stored project list: {e}"))
    }

    pub fn new(manifest:String)->Result<Self> {
        if !manifest.to_ascii_lowercase().ends_with(".ocep"){return Err("Select an .ocep project".into());}
        #[cfg(not(target_arch="wasm32"))]
        let manifest={let path=Path::new(&manifest);let parent=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));let root=std::fs::canonicalize(parent).map_err(|e|e.to_string())?;root.join(path.file_name().ok_or("Missing manifest filename")?).to_string_lossy().into_owned()};
        Ok(Self{manifest})
    }
    pub fn filename(&self)->Result<&str> {self.manifest.rsplit(['/', '\\']).next().filter(|s|!s.is_empty()).ok_or("Missing manifest filename".into())}
    #[cfg(not(target_arch="wasm32"))]
    pub fn root(&self)->&Path {Path::new(&self.manifest).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."))}
    #[cfg(not(target_arch="wasm32"))]
    fn checked(&self,path:&str)->Result<PathBuf> {
        crate::manifest::relative(path)?;
        let mut resolved=self.root().to_path_buf();
        for part in path.split('/') {
            resolved.push(part);
            if std::fs::symlink_metadata(&resolved).is_ok_and(|m|m.file_type().is_symlink()){return Err("Project paths may not traverse symbolic links".into());}
        }
        Ok(resolved)
    }
    pub async fn read(&self,path:&str)->Result<Vec<u8>> {
        crate::manifest::relative(path)?;
        #[cfg(not(target_arch="wasm32"))] {std::fs::read(self.checked(path)?).map_err(|e|format!("{path}: {e}"))}
        #[cfg(target_arch="wasm32")] {let value=bridge(json!({"op":"read","manifest":self.manifest,"path":path})).await?;serde_json::from_value(value).map_err(|e|e.to_string())}
    }
    /// Lê uma fonte do navegador dentro do orçamento restante de bytes brutos
    /// de quem chama. A verificação precede a alocação; um crescimento
    /// concorrente do arquivo também é verificado. Isso limita os bytes da
    /// fonte, não o heap do documento CAD decodificado.
    pub async fn read_limited(&self,path:&str,max_bytes:usize)->Result<Vec<u8>> {
        crate::manifest::relative(path)?;
        if max_bytes>64*1024*1024{return Err("Project source read limit exceeds 64 MiB".into());}
        #[cfg(not(target_arch="wasm32"))] {
            use std::io::Read;
            let file=std::fs::File::open(self.checked(path)?).map_err(|e|format!("{path}: {e}"))?;
            if file.metadata().map_err(|e|e.to_string())?.len()>max_bytes as u64{return Err(format!("Project source exceeds remaining byte budget: {path}"));}
            let mut bytes=Vec::new();file.take(max_bytes as u64+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
            if bytes.len()>max_bytes{return Err(format!("Project source exceeds remaining byte budget: {path}"));}Ok(bytes)
        }
        #[cfg(target_arch="wasm32")] {
            let value=bridge(json!({"op":"read_limited","manifest":self.manifest,"path":path,"max_bytes":max_bytes})).await?;
            let bytes:Vec<u8>=serde_json::from_value(value).map_err(|e|e.to_string())?;
            if bytes.len()>max_bytes{return Err(format!("Project source exceeds remaining byte budget: {path}"));}Ok(bytes)
        }
    }
    pub async fn exists(&self,path:&str)->Result<bool> {
        crate::manifest::relative(path)?;
        #[cfg(not(target_arch="wasm32"))] {match std::fs::symlink_metadata(self.checked(path)?){Ok(_)=>Ok(true),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),Err(e)=>Err(e.to_string())}}
        #[cfg(target_arch="wasm32")] {serde_json::from_value(bridge(json!({"op":"exists","manifest":self.manifest,"path":path})).await?).map_err(|e|e.to_string())}
    }
    /// Calcula o hash de uma fonte salva sem transferir o desenho inteiro para fora do OPFS.
    pub async fn content_hash(&self,path:&str)->Result<String> {
        crate::manifest::relative(path)?;
        #[cfg(not(target_arch="wasm32"))] {Ok(crate::hash(&self.read(path).await?))}
        #[cfg(target_arch="wasm32")] {
            let value=bridge(json!({"op":"hash","manifest":self.manifest,"path":path})).await?;
            let hash=value.as_str().filter(|hash|hash.len()==64&&hash.bytes().all(|b|b.is_ascii_hexdigit())).ok_or("Invalid saved source digest")?;Ok(hash.to_ascii_lowercase())
        }
    }
    /// Verifica de novo uma fonte sem alocar bytes além do tamanho capturado.
    pub async fn content_hash_limited(&self,path:&str,max_bytes:usize)->Result<String>{
        crate::manifest::relative(path)?;
        if max_bytes>64*1024*1024{return Err("Project source read limit exceeds 64 MiB".into());}
        #[cfg(not(target_arch="wasm32"))] {Ok(crate::hash(&self.read_limited(path,max_bytes).await?))}
        #[cfg(target_arch="wasm32")] {
            let value=bridge(json!({"op":"hash_limited","manifest":self.manifest,"path":path,"max_bytes":max_bytes})).await?;
            let hash=value.as_str().filter(|hash|hash.len()==64&&hash.bytes().all(|b|b.is_ascii_hexdigit())).ok_or("Invalid saved source digest")?;Ok(hash.to_ascii_lowercase())
        }
    }
    pub(crate) async fn preflight_new(&self,manifest:&Manifest)->Result<()> {
        manifest.validate()?;
        manifest.validate_manifest_location(self.filename()?)?;
        let paths:Vec<_>=std::iter::once(self.filename()?).chain(std::iter::once(manifest.logical.as_str())).chain(std::iter::once(manifest.index.as_str())).chain(manifest.catalogs.iter().filter(|c|!c.external).map(|c|c.path.as_str())).chain(manifest.sheets.iter().map(|s|s.path.as_str())).chain(manifest.dependencies.iter().map(String::as_str)).collect();
        for path in paths {if self.exists(path).await?{return Err(format!("Project destination already exists: {path}"));}}
        #[cfg(target_arch="wasm32")]
        for path in std::iter::once(&manifest.logical).chain(std::iter::once(&manifest.index)).chain(manifest.catalogs.iter().filter(|c|!c.external).map(|c|&c.path)) {
            if self.database(json!({"op":"exists","path":path})).await?==json!(true){return Err(format!("Project database destination already exists: {path}"));}
        }
        Ok(())
    }
    /// Remove só o manifesto deste repositório, no hash de conteúdo esperado.
    /// Nenhum desenho, arquivo SQLite, catálogo, pasta ou caminho externo é
    /// removido. Quem chama mantém a concessão (lease) da sessão e serializa as
    /// edições do projeto até o fim.
    pub async fn remove(&self,path:&str,expected:&str)->Result<()> {
        crate::manifest::relative(path)?;
        if !self.manifest.to_ascii_lowercase().ends_with(".ocep")||!path.to_ascii_lowercase().ends_with(".ocep")||path!=self.filename()?||expected.len()!=64||!expected.bytes().all(|b|b.is_ascii_hexdigit()) {
            return Err("Only the original manifest with an expected SHA-256 may be removed".into());
        }
        let original=self.read(path).await?;
        if crate::hash(&original)!=expected{return Err("Project manifest changed; removal refused and recovery ZIP retained".into());}
        Manifest::parse(&original).map_err(|e|format!("Removal requires a valid project manifest: {e}"))?.validate_manifest_location(path)?;
        #[cfg(not(target_arch="wasm32"))] {
            let target=self.checked(path)?;
            let bytes=std::fs::read(&target).map_err(|e|e.to_string())?;
            if crate::hash(&bytes)!=expected{return Err("Project manifest changed; removal refused and recovery ZIP retained".into());}
            std::fs::remove_file(target).map_err(|e|e.to_string())
        }
        #[cfg(target_arch="wasm32")] {
            bridge(json!({"op":"remove","manifest":self.manifest,"path":path,"expected":expected})).await?;Ok(())
        }
    }
    /// Substituição atômica em arquivos nativos; no OPFS, writable.close confirma
    /// uma substituição completa. O digest esperado detecta mudanças fora da sessão.
    pub async fn write(&self,path:&str,bytes:&[u8],expected:Option<&str>,create:bool)->Result<()> {
        crate::manifest::relative(path)?;
        #[cfg(not(target_arch="wasm32"))] {
            use std::io::Write;
            let path=self.checked(path)?;
            if create&&path.exists(){return Err(format!("File already exists: {}",path.display()));}
            if let Some(expected)=expected {
                let current=std::fs::read(&path).map_err(|e|e.to_string())?;
                if crate::hash(&current)!=expected{return Err("File changed outside this project session; reload before writing".into());}
            }
            let parent=path.parent().ok_or("Missing project directory")?;
            std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;
            let temp=parent.join(format!(".{}.tmp",crate::guid()?));
            let outcome=(||{let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|e|e.to_string())?;
                file.write_all(bytes).and_then(|()|file.sync_all()).map_err(|e|e.to_string())?;
                if create { // publica sem substituir um destino existente
                    std::fs::hard_link(&temp,&path).map_err(|e|e.to_string())?;
                    std::fs::remove_file(&temp).map_err(|e|e.to_string())?;
                } else {std::fs::rename(&temp,&path).map_err(|e|e.to_string())?;}
                Ok(())})();
            if outcome.is_err(){let _=std::fs::remove_file(&temp);} outcome
        }
        #[cfg(target_arch="wasm32")] {bridge(json!({"op":"write","manifest":self.manifest,"path":path,"bytes":bytes,"expected":expected,"create":create})).await?;Ok(())}
    }
    pub async fn database(&self,request:Value)->Result<Value> {
        #[cfg(not(target_arch="wasm32"))] {
            for key in ["path","dest"] {if let Some(path)=request[key].as_str(){self.checked(path)?;}}
            let request=serde_json::from_value(request).map_err(|e|format!("Database request: {e}"))?;
            db::protocol::execute_at(self.root(),request).map_err(|e|e.to_string())
        }
        #[cfg(target_arch="wasm32")] {bridge(json!({"op":"database","manifest":self.manifest,"request":request})).await}
    }
    pub async fn logical(&self,manifest:&Manifest,command:Value)->Result<Value> {
        if command["op"]!="project_id" {
            let owner=self.database(json!({"op":"logical","path":manifest.logical,"command":{"op":"project_id"}})).await?;
            if owner!=json!(manifest.id){return Err("Permanent database belongs to another project".into());}
        }
        self.database(json!({"op":"logical","path":manifest.logical,"command":command})).await
    }

    pub async fn create(self,manifest:Manifest)->Result<Session> {
        manifest.validate()?;
        #[cfg(not(target_arch="wasm32"))] let lease=self.acquire()?;
        self.preflight_new(&manifest).await?;
        self.database(json!({"op":"create_logical","path":manifest.logical,"owner":manifest.id})).await?;
        // Se interrompido depois da criação do SQLite, nunca o apague nem declare
        // um projeto vazio bem-sucedido: o erro cita o arquivo de dados mantido.
        let bytes=manifest.bytes()?;
        self.write(self.filename()?,&bytes,None,true).await.map_err(|e|format!("{e}; permanent database retained: {}",manifest.logical))?;
        let mut session=Session{repo:self,manifest,manifest_hash:crate::hash(&bytes),tasks:vec![],#[cfg(not(target_arch="wasm32"))] _lease:lease};
        session.refresh().await?;Ok(session)
    }
    pub async fn open(self)->Result<Session> {
        #[cfg(not(target_arch="wasm32"))] let lease=self.acquire()?;
        self.load(#[cfg(not(target_arch="wasm32"))] lease).await
    }
    pub(crate) async fn load(self,#[cfg(not(target_arch="wasm32"))] lease:Arc<std::fs::File>)->Result<Session> {
        let bytes=self.read(self.filename()?).await?;
        let manifest=Manifest::parse(&bytes)?;
        let owner=self.logical(&manifest,json!({"op":"project_id"})).await.map_err(|e|format!("Project requires recovery; permanent data was not recreated: {e}"))?;
        if owner!=json!(manifest.id){return Err("Permanent database belongs to another project".into());}
        let mut session=Session{repo:self,manifest,manifest_hash:crate::hash(&bytes),tasks:vec![],#[cfg(not(target_arch="wasm32"))] _lease:lease};
        session.refresh().await?;
        session.invalidate_existing_index("Project reopened; confirm source revisions before using the index").await
            .map_err(|e|format!("Permanent project data was preserved; derived index could not be invalidated on reopen: {e}"))?;
        Ok(session)
    }
    #[cfg(not(target_arch="wasm32"))]
    pub(crate) fn acquire(&self)->Result<Arc<std::fs::File>> {
        if !self.root().is_dir(){return Err("Project directory does not exist".into());}
        let lock=PathBuf::from(format!("{}.lock",self.manifest));
        if std::fs::symlink_metadata(&lock).is_ok_and(|m|m.file_type().is_symlink()){return Err("Project lock may not be a symlink".into());}
        let file=std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(lock).map_err(|e|e.to_string())?;
        file.try_lock().map_err(|e|format!("Project is in use: {e}"))?;
        Ok(Arc::new(file))
    }
}

impl Session {
    pub async fn close(&self)->Result<()> {
        #[cfg(target_arch="wasm32")] {bridge(json!({"op":"close"})).await?;}
        Ok(())
    }
    pub async fn refresh(&mut self)->Result<()> {
        self.tasks=serde_json::from_value(self.repo.logical(&self.manifest,json!({"op":"tasks"})).await?).map_err(|e|e.to_string())?;
        Ok(())
    }
    pub async fn apply(&mut self,ops:Vec<LogicalOp>)->Result<()> {
        let changed=!ops.is_empty();
        self.repo.logical(&self.manifest,json!({"op":"apply","ops":ops})).await?;
        // Invalida antes de decodificar as linhas atualizadas: um dano externo a
        // uma tarefa não pode manter um índice Fresh antigo após um commit bem-sucedido.
        let mut failures=Vec::new();
        if changed {
            if let Err(error)=self.invalidate_existing_index("Permanent project data changed; rebuild the derived index").await{failures.push(format!("derived index invalidation failed: {error}"));}
        }
        if let Err(error)=self.refresh().await{failures.push(format!("refreshing its tasks failed: {error}"));}
        if failures.is_empty(){Ok(())}else{Err(format!("{}: {}",if changed{"Permanent project change committed (no rollback)"}else{"Project task refresh failed"},failures.join("; ")))}
    }
    pub(crate) async fn invalidate_existing_index(&self,reason:&str)->Result<()> {
        if self.repo.database(json!({"op":"exists","path":self.manifest.index})).await?==json!(true) {
            self.stale(reason).await?;
        }
        Ok(())
    }
    /// A tarefa de escrita antecipada (write-ahead) cobre os commits distintos
    /// do JSON e do SQLite. Uma tarefa inacabada continua visível e só é
    /// retomada por recuperação explícita.
    pub async fn save_manifest(&mut self,mut next:Manifest)->Result<()> {
        if next.id!=self.manifest.id{return Err("Project identity cannot change during editing".into());}
        if next.logical!=self.manifest.logical||next.index!=self.manifest.index {
            return Err("Project database paths cannot change during editing; use an explicit project copy".into());
        }
        next.revision=self.manifest.revision.checked_add(1).ok_or("Project revision overflow")?;
        let after=next.bytes()?;
        let mut task=db::PendingTask{op_id:crate::guid()?,kind:"manifest".into(),state:db::TaskState::Pending,objects:vec![],expected_revisions:std::collections::BTreeMap::new(),payload:serde_json::to_string(&json!({"before":self.manifest_hash,"after":next})).map_err(|e|e.to_string())?};
        self.apply(vec![LogicalOp::PutTask(task.clone())]).await?;
        self.repo.write(self.repo.filename()?,&after,Some(&self.manifest_hash),false).await?;
        self.manifest=next;self.manifest_hash=crate::hash(&after);
        task.state=db::TaskState::Done;self.apply(vec![LogicalOp::PutTask(task)]).await
    }
    pub async fn recover_manifest(&mut self,id:&db::Guid)->Result<()> {
        self.refresh().await?;
        let mut task=self.tasks.iter().find(|task|&task.op_id==id&&task.kind=="manifest").cloned().ok_or("Recovery task not found")?;
        if task.state==db::TaskState::Done{return Ok(());}
        let payload:Value=serde_json::from_str(&task.payload).map_err(|e|e.to_string())?;
        let next:Manifest=serde_json::from_value(payload["after"].clone()).map_err(|e|e.to_string())?;
        if next.id!=self.manifest.id{return Err("Recovery belongs to another project".into());}
        if next.logical!=self.manifest.logical||next.index!=self.manifest.index{return Err("Recovery cannot redirect the project databases".into());}
        let bytes=next.bytes()?;let hash=crate::hash(&bytes);
        let current=self.repo.read(self.repo.filename()?).await?;let current_hash=crate::hash(&current);
        if current_hash!=hash {
            if payload["before"].as_str()!=Some(current_hash.as_str()){return Err("Recovery conflicts with a newer manifest; original and task were preserved".into());}
            self.repo.write(self.repo.filename()?,&bytes,Some(&current_hash),false).await?;
        }
        self.manifest=next;self.manifest_hash=hash;task.state=db::TaskState::Done;
        self.apply(vec![LogicalOp::PutTask(task)]).await
    }
    pub async fn rebuild(&self,sheets:Vec<db::SheetIndex>)->Result<()> {
        let wanted:std::collections::HashSet<_>=self.manifest.sheets.iter().map(|s|s.id.clone()).collect();
        let actual:std::collections::HashSet<_>=sheets.iter().map(|s|s.source.sheet.clone()).collect();
        if wanted!=actual||sheets.len()!=wanted.len(){return self.stale("Required project source is missing; previous index retained").await.and(Err("Incomplete project index".into()));}
        self.repo.database(json!({"op":"index","path":self.manifest.index,"owner":self.manifest.id,"command":{"op":"replace_all","sheets":sheets}})).await?;Ok(())
    }
    pub async fn stale(&self,reason:&str)->Result<()> {
        self.repo.database(json!({"op":"index","path":self.manifest.index,"owner":self.manifest.id,"command":{"op":"mark_stale","reason":reason}})).await?;Ok(())
    }
}

#[cfg(target_arch="wasm32")]
async fn bridge(value:Value)->Result<Value> {
    use wasm_bindgen::prelude::*;
    #[wasm_bindgen(inline_js="export async function ocsElectricalProjectIo(request) { const api = await import(new URL('ocs-electrical-project.js', document.baseURI).href); return JSON.stringify(await api.projectRequest(JSON.parse(request))); }")]
    extern "C" {#[wasm_bindgen(catch)] fn ocsElectricalProjectIo(request:&str)->std::result::Result<js_sys::Promise,JsValue>;}
    let promise=ocsElectricalProjectIo(&value.to_string()).map_err(|e|format!("{e:?}"))?;
    let value=wasm_bindgen_futures::JsFuture::from(promise).await.map_err(|e|format!("{e:?}"))?;
    serde_json::from_str(&value.as_string().ok_or("Invalid project storage reply")?).map_err(|e|e.to_string())
}
