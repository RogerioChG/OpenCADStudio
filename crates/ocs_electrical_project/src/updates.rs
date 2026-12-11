//! Commits explícitos e reexecutáveis de desenho/SQLite. Cada arquivo só é aceito
//! no seu digest de antes ou de depois. Um commit parcial continua como tarefa pendente.
use crate::{db,Session,Result,hash,guid};
use serde::{Serialize,Deserialize};

#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct FileChange {pub sheet:db::Guid,pub path:String,pub before:Vec<u8>,pub after:Vec<u8>}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Update {pub files:Vec<FileChange>,pub forward:Vec<db::LogicalOp>,pub reverse:Vec<db::LogicalOp>}
impl Update {
 pub fn reversed(&self)->Self {Self{files:self.files.iter().map(|f|FileChange{sheet:f.sheet.clone(),path:f.path.clone(),before:f.after.clone(),after:f.before.clone()}).collect(),forward:self.reverse.clone(),reverse:self.forward.clone()}}
}
impl Session {
 pub async fn queue_update(&mut self,kind:&str,update:Update)->Result<db::Guid>{
  self.validate_update(&update)?;
  let id=guid()?;
  let task=db::PendingTask{op_id:id.clone(),kind:kind.into(),state:db::TaskState::Pending,objects:vec![],expected_revisions:update.files.iter().map(|f|(f.sheet.to_string(),hash(&f.before))).collect(),payload:serde_json::to_string(&update).map_err(|e|e.to_string())?};
  self.apply(vec![db::LogicalOp::PutTask(task)]).await?;Ok(id)
 }
 fn validate_update(&self,update:&Update)->Result<()> {
  let mut seen=std::collections::HashSet::new();
  for file in &update.files {
   if !self.manifest.sheets.iter().any(|s|s.id==file.sheet&&s.path==file.path)||!seen.insert(file.sheet.clone()){return Err("Update does not match the active project sheets".into());}
  }Ok(())
 }
 pub async fn recover_update(&mut self,id:&db::Guid)->Result<Update>{
  let task:db::PendingTask=serde_json::from_value(self.repo.logical(&self.manifest,serde_json::json!({"op":"task","guid":id})).await?).map_err(|e|format!("Project update task not found: {e}"))?;
  let update:Update=serde_json::from_str(&task.payload).map_err(|e|format!("Invalid project update: {e}"))?;
  self.validate_update(&update)?;
  if task.state==db::TaskState::Done{self.refresh().await?;return Ok(update);}
  // Invalida ANTES de publicar arquivos. Uma falha SQL posterior pode deixar uma
  // operação parcial recuperável e nunca pode deixar uma projeção Fresh.
  self.stale("Project update is pending; source files may change").await?;
  // Confere todas as fontes antes de publicar a primeira substituição. Dados
  // conflitantes são mantidos; a recuperação explícita nunca sobrescreve um desenho mais novo.
  for file in &update.files {let current=self.repo.read(&file.path).await?;if current!=file.before&&current!=file.after{return Err(format!("{} changed since the operation; task and drawing were preserved",file.path));}}
  for file in &update.files {let current=self.repo.read(&file.path).await?;if current!=file.after{self.repo.write(&file.path,&file.after,Some(&hash(&file.before)),false).await?;}}
  self.repo.logical(&self.manifest,serde_json::json!({"op":"advance_task","guid":id,"payload":task.payload,"complete":false})).await?;
  self.repo.logical(&self.manifest,serde_json::json!({"op":"advance_task","guid":id,"payload":task.payload,"complete":true})).await?;
  self.refresh().await?;
  Ok(update)
 }
}
