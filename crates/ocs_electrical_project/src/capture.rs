//! Instantâneos SQL consistentes e reescrita opcional dos caminhos de folha para o F1.8.
//! Nenhum codec de CAD fica aqui. O hospedeiro fornece um callback de reescrita
//! síncrono e determinístico e segura as edições do projeto enquanto uma captura está em andamento.

use crate::{db, guid, hash, updates::Update, Manifest, Repository, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// Só as entradas presentes neste mapa mudam de caminho; todos os GUIDs de folha continuam estáveis.
pub type SheetRenames = BTreeMap<db::Guid, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetRename {
    pub sheet: db::Guid,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawingVersion {
    Current,
    TaskBefore(db::Guid),
    TaskAfter(db::Guid),
}

/// O callback recebe todos os desenhos, mesmo um cujo próprio caminho não mudou:
/// ele pode referenciar outra folha que foi movida. Ele precisa preservar os GUIDs de CAD.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RewriteContext {
    pub sheet: db::Guid,
    pub before_path: String,
    pub after_path: String,
    pub version: DrawingVersion,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CaptureStamp {
    pub manifest_hash: String,
    pub sources: BTreeMap<String, String>,
    pub databases: Vec<(String, String, String)>,
}

pub(crate) struct CapturedProject {
    pub bytes: Vec<u8>,
    pub stamp: CaptureStamp,
}

impl Repository {
    async fn capture_name(&self) -> Result<String> {
        for _ in 0..16 {
            let name = format!("ocs-capture-{}.bak", guid()?);
            if self.database(json!({"op":"exists","path":name})).await? != json!(true) {
                return Ok(name);
            }
        }
        Err("Cannot reserve a unique SQL capture image".into())
    }

    async fn finish_capture<T>(&self, name: &str, result: Result<T>) -> Result<T> {
        let cleanup = self
            .database(json!({"op":"remove_capture","path":name}))
            .await;
        match (result, cleanup) {
            (Ok(value), Ok(_)) => Ok(value),
            (Err(error), Ok(_)) => Err(error),
            (result, Err(cleanup)) => Err(format!(
                "{}; private capture cleanup failed for {name}: {cleanup}",
                result.err().unwrap_or_else(|| "Capture completed".into())
            )),
        }
    }

    /// O VACUUM captura uma imagem avulsa fechada, inclusive de uma origem em WAL.
    pub(crate) async fn capture_image(
        &self,
        path: &str,
        kind: &str,
        owner: &db::Guid,
    ) -> Result<Vec<u8>> {
        let name = self.capture_name().await?;
        let result = async {
            self.database(json!({"op":"backup","path":path,"kind":kind,"dest":name}))
                .await?;
            let found = match kind {
                "logical" => {
                    self.database(json!({"op":"logical","path":name,"command":{"op":"project_id"}}))
                        .await?
                }
                "catalog" => self
                    .database(json!({"op":"catalog","path":name,"command":{"op":"info"}}))
                    .await?["catalog_id"]
                    .clone(),
                _ => return Err("Only permanent sources can be captured".into()),
            };
            if found != json!(owner) {
                return Err(format!("Capture source identity mismatch: {path}"));
            }
            serde_json::from_value(
                self.database(json!({"op":"export","path":name,"kind":kind}))
                    .await?,
            )
            .map_err(|e| e.to_string())
        }
        .await;
        self.finish_capture(&name, result).await
    }

    async fn rewrite_logical_image<F>(
        &self,
        bytes: &[u8],
        manifest: &Manifest,
        changes: &[SheetRename],
        rewrite_unchanged: bool,
        rewrite: &mut F,
    ) -> Result<Vec<u8>>
    where
        F: FnMut(&RewriteContext, &[u8], &[SheetRename]) -> Result<Vec<u8>>,
    {
        let name = self.capture_name().await?;
        let result = async {
            self.database(json!({"op":"import","path":name,"kind":"logical","bytes":bytes}))
                .await?;
            let owner = self
                .database(json!({"op":"logical","path":name,"command":{"op":"project_id"}}))
                .await?;
            if owner != json!(manifest.id) {
                return Err("Capture database belongs to another project".into());
            }
            let tasks: Vec<db::PendingTask> = serde_json::from_value(
                self.database(json!({"op":"logical","path":name,"command":{"op":"tasks"}}))
                    .await?,
            )
            .map_err(|e| e.to_string())?;
            let ops = remap_tasks(tasks, manifest, changes, rewrite_unchanged, rewrite)?;
            if !ops.is_empty() {
                self.database(
                    json!({"op":"logical","path":name,"command":{"op":"apply","ops":ops}}),
                )
                .await?;
            }
            serde_json::from_value(
                self.database(json!({"op":"export","path":name,"kind":"logical"}))
                    .await?,
            )
            .map_err(|e| e.to_string())
        }
        .await;
        self.finish_capture(&name, result).await
    }
}

fn remap_tasks<F>(
    tasks: Vec<db::PendingTask>,
    manifest: &Manifest,
    changes: &[SheetRename],
    rewrite_unchanged: bool,
    rewrite: &mut F,
) -> Result<Vec<db::LogicalOp>>
where
    F: FnMut(&RewriteContext, &[u8], &[SheetRename]) -> Result<Vec<u8>>,
{
    let mut ops = Vec::new();
    for mut task in tasks {
        if task.kind == "manifest" && task.state != db::TaskState::Done {
            return Err("Recover pending manifest edits before creating a package".into());
        }
        if changes.is_empty() && !rewrite_unchanged {
            continue;
        }
        let mut update = match serde_json::from_str::<Update>(&task.payload) {
            Ok(update) => update,
            Err(_) if task.state == db::TaskState::Done || changes.is_empty() => continue,
            Err(_) => {
                return Err(format!(
                    "Pending task {} ({}) has an unknown payload; sheet rename cannot remap it",
                    task.op_id, task.kind
                ))
            }
        };
        if task.state == db::TaskState::Done
            && update.files.iter().any(|file| {
                !manifest
                    .sheets
                    .iter()
                    .any(|s| s.id == file.sheet && s.path == file.path)
            })
        {
            // O histórico concluído de uma folha removida depois é mantido opaco;
            // ele não é uma operação inacabada do manifesto atual.
            continue;
        }
        // Uma forma com campos extras/desconhecidos não é um Update conhecido. A
        // decodificação permissiva do Serde não pode descartar em silêncio dados do autor numa cópia.
        if serde_json::to_value(&update).map_err(|e| e.to_string())?
            != serde_json::from_str::<serde_json::Value>(&task.payload)
                .map_err(|e| e.to_string())?
        {
            if task.state == db::TaskState::Done || changes.is_empty() {
                continue;
            }
            return Err(format!(
                "Pending task {} has unknown Update fields; cannot rename safely",
                task.op_id
            ));
        }
        if update
            .forward
            .iter()
            .chain(&update.reverse)
            .any(|op| matches!(op, db::LogicalOp::PutTask(_) | db::LogicalOp::DeleteTask(_)))
        {
            return Err(format!(
                "Task {} contains nested task effects which cannot be renamed",
                task.op_id
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for file in &mut update.files {
            let sheet = manifest
                .sheets
                .iter()
                .find(|s| s.id == file.sheet && s.path == file.path)
                .ok_or_else(|| format!("Task {} refers to an unknown sheet/path", task.op_id))?;
            if !seen.insert(file.sheet.clone()) {
                return Err(format!("Task {} repeats a sheet", task.op_id));
            }
            let after_path = changes
                .iter()
                .find(|r| r.sheet == file.sheet)
                .map(|r| r.after.clone())
                .unwrap_or_else(|| sheet.path.clone());
            let mut context = RewriteContext {
                sheet: file.sheet.clone(),
                before_path: file.path.clone(),
                after_path: after_path.clone(),
                version: DrawingVersion::TaskBefore(task.op_id.clone()),
            };
            file.before = rewrite(&context, &file.before, changes)?;
            context.version = DrawingVersion::TaskAfter(task.op_id.clone());
            file.after = rewrite(&context, &file.after, changes)?;
            file.path = after_path;
            task.expected_revisions
                .insert(file.sheet.to_string(), hash(&file.before));
        }
        task.payload = serde_json::to_string(&update).map_err(|e| e.to_string())?;
        ops.push(db::LogicalOp::PutTask(task));
    }
    Ok(ops)
}

impl Session {
    /// Captura um pacote portátil sem alterar nenhum desenho de origem nem o
    /// banco de dados permanente. Payloads de tarefa desconhecidos são mantidos sem renomear.
    pub async fn package(&self) -> Result<Vec<u8>> {
        self.package_with_renames(&SheetRenames::new(), |_, bytes, _| Ok(bytes.to_vec()))
            .await
    }

    /// Captura com caminhos de folha personalizados. O hospedeiro precisa serializar as
    /// edições do projeto durante esta operação. O callback reescreve as referências em TODOS
    /// os desenhos atuais e nas duas versões de cada tarefa Update conhecida. Nenhum destino
    /// é publicado aqui: passe os bytes devolvidos a copy_independent/restore.
    /// Payloads inacabados desconhecidos falham explicitamente quando um caminho muda.
    /// Sem mudanças efetivas de caminho, isto mantém o comportamento do pacote bruto;
    /// use package_with_cad_rewrite para normalizar as referências nesse caso.
    pub async fn package_with_renames<F>(
        &self,
        renames: &SheetRenames,
        mut rewrite: F,
    ) -> Result<Vec<u8>>
    where
        F: FnMut(&RewriteContext, &[u8], &[SheetRename]) -> Result<Vec<u8>>,
    {
        Ok(self.capture_project(renames, &mut rewrite).await?.bytes)
    }

    /// Normaliza as referências de CAD mesmo quando os caminhos das folhas não mudam (por
    /// exemplo, transforma referências absolutas ao projeto de origem em referências
    /// relativas). Chama o codec para cada desenho Current e para as duas imagens
    /// de cada Update conhecido, inclusive atualizações concluídas ainda neste projeto.
    /// Payloads desconhecidos mantêm a política comum do pacote: opacos sem mudança
    /// de caminho, recusados quando uma tarefa inacabada precisaria remapear caminhos.
    /// O hospedeiro precisa informar explicitamente qualquer limitação dos tipos de tarefa opacos.
    pub async fn package_with_cad_rewrite<F>(
        &self,
        renames: &SheetRenames,
        mut rewrite: F,
    ) -> Result<Vec<u8>>
    where
        F: FnMut(&RewriteContext, &[u8], &[SheetRename]) -> Result<Vec<u8>>,
    {
        Ok(self.capture_project_mode(renames, true, &mut rewrite).await?.bytes)
    }

    pub(crate) async fn capture_project<F>(
        &self,
        renames: &SheetRenames,
        rewrite: &mut F,
    ) -> Result<CapturedProject>
    where
        F: FnMut(&RewriteContext, &[u8], &[SheetRename]) -> Result<Vec<u8>>,
    {
        self.capture_project_mode(renames, false, rewrite).await
    }

    async fn capture_project_mode<F>(
        &self,
        renames: &SheetRenames,
        rewrite_unchanged: bool,
        rewrite: &mut F,
    ) -> Result<CapturedProject>
    where
        F: FnMut(&RewriteContext, &[u8], &[SheetRename]) -> Result<Vec<u8>>,
    {
        self.manifest.validate()?;
        let mut next = self.manifest.clone();
        let mut changes = Vec::new();
        for (id, path) in renames {
            let sheet = next
                .sheets
                .iter_mut()
                .find(|s| &s.id == id)
                .ok_or("Rename names an unknown sheet GUID")?;
            if sheet.path != *path {
                changes.push(SheetRename {
                    sheet: id.clone(),
                    before: sheet.path.clone(),
                    after: path.clone(),
                });
                sheet.path = path.clone();
            }
        }
        next.validate()?;
        next.validate_manifest_location("project.ocep")?;
        // Imagens de entrada iguais de uma folha precisam continuar iguais após a reescrita,
        // mesmo vistas como Current vs TaskBefore/TaskAfter. Caso contrário, a recuperação de
        // uma transação parcial entraria em conflito com o seu próprio desenho copiado.
        let mut versions = BTreeMap::new();
        let mut checked_rewrite = |context: &RewriteContext,
                                   bytes: &[u8],
                                   changes: &[SheetRename]| {
            let rewritten = rewrite(context, bytes, changes)?;
            let key = (context.sheet.clone(), hash(bytes));
            let output = hash(&rewritten);
            if versions
                .get(&key)
                .is_some_and(|expected| expected != &output)
            {
                return Err(
                    "CAD rewrite callback produced inconsistent versions of the same image".into(),
                );
            }
            versions.insert(key, output);
            Ok(rewritten)
        };
        let original = self.repo.read(self.repo.filename()?).await?;
        if hash(&original) != self.manifest_hash || Manifest::parse(&original)? != self.manifest {
            return Err("Project manifest changed outside the active session".into());
        }
        let mut stamp = CaptureStamp {
            manifest_hash: self.manifest_hash.clone(),
            sources: BTreeMap::new(),
            databases: Vec::new(),
        };
        let logical = self
            .repo
            .capture_image(&self.manifest.logical, "logical", &self.manifest.id)
            .await?;
        stamp.databases.push((
            self.manifest.logical.clone(),
            "logical".into(),
            hash(&logical),
        ));
        let rewritten = self
            .repo
            .rewrite_logical_image(&logical, &self.manifest, &changes, rewrite_unchanged, &mut checked_rewrite)
            .await?;
        let mut files = BTreeMap::from([
            ("project.ocep".into(), next.bytes()?),
            (self.manifest.logical.clone(), rewritten),
        ]);
        for catalog in self.manifest.catalogs.iter().filter(|c| !c.external) {
            let bytes = self
                .repo
                .capture_image(&catalog.path, "catalog", &catalog.id)
                .await?;
            stamp
                .databases
                .push((catalog.path.clone(), "catalog".into(), hash(&bytes)));
            files.insert(catalog.path.clone(), bytes);
        }
        for sheet in &self.manifest.sheets {
            let bytes = self.repo.read(&sheet.path).await?;
            stamp.sources.insert(sheet.path.clone(), hash(&bytes));
            let target = next
                .sheets
                .iter()
                .find(|s| s.id == sheet.id)
                .ok_or("Missing renamed sheet")?;
            let rewritten = if changes.is_empty() && !rewrite_unchanged {
                bytes
            } else {
                checked_rewrite(
                    &RewriteContext {
                        sheet: sheet.id.clone(),
                        before_path: sheet.path.clone(),
                        after_path: target.path.clone(),
                        version: DrawingVersion::Current,
                    },
                    &bytes,
                    &changes,
                )?
            };
            files.insert(target.path.clone(), rewritten);
        }
        for path in &self.manifest.dependencies {
            let bytes = self.repo.read(path).await?;
            stamp.sources.insert(path.clone(), hash(&bytes));
            files.insert(path.clone(), bytes);
        }
        self.verify_capture(&stamp).await?;
        let bytes = crate::package::encode(&files)?;
        // O mesmo decodificador limitado usado pelo restore verifica nomes/completude.
        crate::package::decode(&bytes)?;
        Ok(CapturedProject { bytes, stamp })
    }

    pub(crate) async fn verify_capture(&self, stamp: &CaptureStamp) -> Result<()> {
        if hash(&self.repo.read(self.repo.filename()?).await?) != stamp.manifest_hash {
            return Err("Project manifest changed during capture".into());
        }
        for (path, expected) in &stamp.sources {
            if hash(&self.repo.read(path).await?) != *expected {
                return Err(format!("Project source changed during capture: {path}"));
            }
        }
        for (path, kind, expected) in &stamp.databases {
            let owner = if kind == "logical" {
                &self.manifest.id
            } else {
                &self
                    .manifest
                    .catalogs
                    .iter()
                    .find(|c| &c.path == path)
                    .ok_or("Capture catalog no longer referenced")?
                    .id
            };
            if hash(&self.repo.capture_image(path, kind, owner).await?) != *expected {
                return Err(format!("Project database changed during capture: {path}"));
            }
        }
        Ok(())
    }
}
