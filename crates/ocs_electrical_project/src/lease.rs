//! A última referência da sessão remove a trava, mantendo o descritor bloqueado até lá.
use crate::Result;
use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug)]
pub(crate) struct ProjectLease {
    file: File,
    path: PathBuf,
}

impl ProjectLease {
    pub(crate) fn acquire(path: PathBuf) -> Result<Arc<Self>> {
        // Quem abriu o nome antigo durante a liberação precisa tentar o novo
        // arquivo, em vez de considerar a trava de um inode já desvinculado.
        for _ in 0..3 {
            if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err("Project lock may not be a symlink".into());
            }
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&path)
                .map_err(|e| e.to_string())?;
            file.try_lock()
                .map_err(|e| format!("Project is in use: {e}"))?;
            let lease = Self {
                file,
                path: path.clone(),
            };
            if lease.owns_path() {
                return Ok(Arc::new(lease));
            }
        }
        Err("Project source changed while it was being read".into())
    }

    fn owns_path(&self) -> bool {
        same_file(&self.path, &self.file)
    }
}

fn same_file(path: &Path, file: &File) -> bool {
    let Ok(current) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !current.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        file.metadata()
            .is_ok_and(|owned| owned.dev() == current.dev() && owned.ino() == current.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        true
    }
}

impl Drop for ProjectLease {
    fn drop(&mut self) {
        if self.owns_path() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn replacing_a_lock_name_does_not_let_the_old_owner_remove_the_new_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.ocep.lock");
        let old = ProjectLease::acquire(path.clone()).unwrap();
        std::fs::rename(&path, dir.path().join("old.lock")).unwrap();
        let current = ProjectLease::acquire(path.clone()).unwrap();
        drop(old);
        assert!(path.exists());
        assert!(ProjectLease::acquire(path.clone()).is_err());
        drop(current);
        assert!(!path.exists());
    }
}
