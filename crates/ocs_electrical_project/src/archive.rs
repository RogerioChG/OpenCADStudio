//! Remoção explícita e recuperável de projeto. Só o manifesto original é
//! apagado, depois que um novo ZIP de recuperação foi gravado, lido e verificado.

use crate::{guid, hash, Manifest, Result, Session, SheetRenames};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ArchiveReceipt {
    /// Caminho do ZIP relativo ao projeto; passe-o a Repository::read para exportar/restaurar.
    pub archive_path: String,
    pub archive_hash: String,
    pub project_id: crate::db::Guid,
    pub retained_files: Vec<String>,
    pub message: String,
}

impl Session {
    /// Cria um novo caminho privado de recuperação e remove só o manifesto.
    /// A confirmação do hospedeiro é obrigatória antes da chamada. Este método não
    /// fecha o worker: termine a E/S, guarde o recibo e então feche/descarte a
    /// sessão no hospedeiro (e remova sua entrada de recentes).
    pub async fn remove_project(&self) -> Result<ArchiveReceipt> {
        self.archive(&format!("trash/{}/project.zip", guid()?))
            .await
    }

    /// A mesma operação com um caminho .zip novo, explícito e relativo ao projeto.
    /// O hospedeiro precisa suspender todas as mutações do projeto enquanto a captura/remoção roda.
    pub async fn archive(&self, archive_path: &str) -> Result<ArchiveReceipt> {
        crate::manifest::relative(archive_path)?;
        if !archive_path.to_ascii_lowercase().ends_with(".zip") {
            return Err("Recovery archive must be a new .zip file".into());
        }
        let mut retained_files = vec![self.manifest.logical.clone()];
        retained_files.extend(self.manifest.sheets.iter().map(|s| s.path.clone()));
        retained_files.extend(
            self.manifest
                .catalogs
                .iter()
                .filter(|c| !c.external)
                .map(|c| c.path.clone()),
        );
        retained_files.extend(self.manifest.dependencies.iter().cloned());
        // O índice derivado pode existir ou não; ele também é mantido.
        let protected = retained_files
            .iter()
            .map(String::as_str)
            .chain([self.repo.filename()?, self.manifest.index.as_str()]);
        let target = archive_path.to_lowercase();
        for path in protected {
            let path = path.to_lowercase();
            if path == target
                || path.starts_with(&format!("{target}/"))
                || target.starts_with(&format!("{path}/"))
            {
                return Err("Recovery archive conflicts with an existing project source".into());
            }
        }
        if self.repo.exists(archive_path).await? {
            return Err("Recovery archive destination already exists".into());
        }
        let captured = self
            .capture_project(&SheetRenames::new(), &mut |_, bytes, _| Ok(bytes.to_vec()))
            .await?;
        self.repo
            .write(archive_path, &captured.bytes, None, true)
            .await?;
        let archive_hash = hash(&captured.bytes);
        let checked = async {
            let bytes = self.repo.read(archive_path).await?;
            if hash(&bytes) != archive_hash {
                return Err("Recovery ZIP verification failed".into());
            }
            let files = crate::package::decode(&bytes)?;
            let manifest = Manifest::parse(
                files
                    .get("project.ocep")
                    .ok_or("Missing recovery manifest")?,
            )?;
            if manifest != self.manifest {
                return Err("Recovery ZIP does not match the active project".into());
            }
            self.verify_capture(&captured.stamp).await?;
            self.repo
                .remove(self.repo.filename()?, &captured.stamp.manifest_hash)
                .await
        }
        .await;
        if let Err(error) = checked {
            return Err(format!("{error}; recovery ZIP retained at {archive_path}; project files were not deliberately removed"));
        }
        retained_files.push(self.manifest.index.clone());
        Ok(ArchiveReceipt {
            archive_path:archive_path.into(),archive_hash,project_id:self.manifest.id.clone(),retained_files,
            message:format!("Project manifest removed. Recovery ZIP: {archive_path}. Drawings, permanent SQLite databases, catalogs and dependencies were retained in place; external files were not touched."),
        })
    }
}
