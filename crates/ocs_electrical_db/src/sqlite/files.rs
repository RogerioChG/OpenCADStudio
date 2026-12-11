//! File operations around SQLite. OPFS paths belong to the installed VFS;
//! std::fs cannot see them on wasm32-unknown-unknown.

use crate::Result;
use std::path::Path;

/// SQLite owns sidecar names. A caller must never use a journal/WAL/shared
/// memory/super-journal name as a database or backup: SQLite can delete it.
pub(crate) fn validate_database_path(path: &Path) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| crate::StoreError::Invalid("invalid database filename".into()))?;
    let name = name.to_ascii_lowercase();
    if name.ends_with("-journal")
        || name.ends_with("-wal")
        || name.ends_with("-shm")
        || name.contains("-mj")
    {
        return Err(crate::StoreError::Invalid(
            "SQLite sidecar names are reserved".into(),
        ));
    }
    Ok(())
}

pub(crate) fn exists(path: &Path) -> Result<bool> {
    match std::fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn len(path: &Path) -> Result<u64> {
    Ok(std::fs::metadata(path)?.len())
}

pub(crate) fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn restore(backup: &Path, path: &Path) -> Result<()> {
    std::fs::copy(backup, path)?;
    Ok(())
}

pub(crate) fn export(path: &Path) -> Result<Vec<u8>> {
    Ok(std::fs::read(path)?)
}

pub(crate) fn import(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result {
        let _ = std::fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}
