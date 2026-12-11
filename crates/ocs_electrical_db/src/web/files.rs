//! Gerenciamento de imagens SQLite fechadas no namespace do VFS OPFS.

use super::{backend, pool};
use crate::{Result, StoreError};
use rsqlite_vfs::{transfer::DbTransfer, VfsFilesManager};
use std::path::Path;

fn name(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| StoreError::Invalid("OPFS filename is not UTF-8".into()))
}

pub(crate) fn exists(path: &Path) -> Result<bool> {
    pool()?.contains(name(path)?).map_err(backend)
}

pub(crate) fn remove(path: &Path) -> Result<()> {
    pool()?.remove(name(path)?).map_err(backend)?;
    Ok(())
}

pub(crate) fn export(path: &Path) -> Result<Vec<u8>> {
    pool()?.export_db(name(path)?).map_err(backend)
}

pub(crate) fn import(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(feature = "browser-tests")]
    if IMPORT_TEST_FAILURE.with(|flag| flag.replace(false)) {
        return Err(backend("test-only restore import failure after remove"));
    }
    pool()?.import_db(name(path)?, bytes).map_err(backend)
}

pub(crate) fn restore(backup: &Path, path: &Path) -> Result<()> {
    // As duas conexões estão fechadas. Preserva o backup verificado mesmo que o
    // destino não possa ser restaurado (cota/E/S), para que a recuperação continue possível.
    let bytes = export(backup)?;
    remove(path)?;
    #[cfg(feature = "browser-tests")]
    restore_test_checkpoint(backup, path)?;
    import(path, &bytes)
}

// Limite de restauração de diagnóstico, compilado só no worker de teste isolado.
#[cfg(feature = "browser-tests")]
thread_local! {
    static RESTORE_TEST_FAULT: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    static IMPORT_TEST_FAILURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(feature = "browser-tests")]
pub(crate) fn arm_restore_test_fault(mode: u8) -> Result<()> {
    if !(1..=2).contains(&mode) {
        return Err(StoreError::Invalid("unknown restore test fault".into()));
    }
    IMPORT_TEST_FAILURE.with(|flag| flag.set(false));
    RESTORE_TEST_FAULT.with(|flag| flag.set(mode));
    Ok(())
}

#[cfg(feature = "browser-tests")]
fn restore_test_checkpoint(backup: &Path, path: &Path) -> Result<()> {
    use wasm_bindgen::{JsCast, JsValue};
    let mode = RESTORE_TEST_FAULT.with(|flag| flag.replace(0));
    if mode == 0 { return Ok(()); }
    let notice = js_sys::Object::new();
    for (key, value) in [
        ("type", "restore-checkpoint"),
        ("phase", "after-remove-before-import"),
        ("path", name(path)?),
        ("backup", name(backup)?),
        ("action", if mode == 1 { "import-error" } else { "trap" }),
    ] {
        js_sys::Reflect::set(&notice, &JsValue::from_str(key), &JsValue::from_str(value))
            .map_err(|error| backend(format!("{error:?}")))?;
    }
    let global = js_sys::global();
    let post: js_sys::Function = js_sys::Reflect::get(&global, &JsValue::from_str("postMessage"))
        .map_err(|error| backend(format!("{error:?}")))?
        .dyn_into().map_err(|_| backend("worker postMessage unavailable"))?;
    post.call1(&global, &notice).map_err(|error| backend(format!("{error:?}")))?;
    if mode == 1 {
        // Consome isto dentro de import(), depois que o remove() real retornou.
        IMPORT_TEST_FAILURE.with(|flag| flag.set(true));
        Ok(())
    } else {
        // Só postar/fechar não basta: o chamador síncrono poderia
        // seguir para o import antes de o pai receber o evento. Uma trap
        // impede qualquer import; o pai então encerra este worker de teste.
        core::arch::wasm32::unreachable()
    }
}
