//! SQLite/WebAssembly com arquivos OPFS duráveis, confinado a um worker dedicado.
//!
//! Inicialize antes de usar qualquer Sqlite*Store. Um VFS OPFS ausente/indisponível
//! é erro: o VFS em memória padrão do SQLite nunca é usado por estes armazenamentos.
//! Os pools SAH são donos exclusivos de sua pasta; um segundo worker não consegue
//! obtê-la. As requisições em `ocs-electrical-db-worker.js` são serializadas, e
//! cada requisição fecha sua conexão antes de a próxima começar.

use crate::{Result, StoreError};
use rsqlite_vfs::VfsFilesManager;
use sqlite_wasm_vfs::sahpool::{install, OpfsSAHPoolCfgBuilder, OpfsSAHPoolUtil};
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;

#[path = "web/files.rs"]
pub(crate) mod files;

pub const VFS_NAME: &str = "ocs-electrical-opfs";
pub const OPFS_DIRECTORY: &str = ".opencad-electrical-sqlite";

thread_local! {
    static POOL: RefCell<Option<OpfsSAHPoolUtil>> = const { RefCell::new(None) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn backend(error: impl std::fmt::Display) -> StoreError {
    StoreError::Backend(error.to_string())
}

pub(crate) fn pool() -> Result<OpfsSAHPoolUtil> {
    POOL.with(|pool| pool.borrow().clone())
        .ok_or_else(|| backend("SQLite OPFS is not initialized in this worker"))
}

pub(crate) fn ensure_ready() -> Result<()> {
    let pool = pool()?;
    // Consultar o namespace também recusa os estados pausado/desinstalado/recuperação.
    pool.len().map_err(backend)?;
    Ok(())
}

struct BusyGuard;
impl BusyGuard {
    fn acquire() -> Result<Self> {
        if BUSY.with(|busy| busy.replace(true)) {
            return Err(backend("another SQLite OPFS operation is in progress"));
        }
        Ok(Self)
    }
}
impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.with(|busy| busy.set(false));
    }
}

/// Instala o OPFS sem apagar dados existentes. Exige um contexto seguro e
/// FileSystemSyncAccessHandle num Worker dedicado; não exige SAB/COOP.
pub async fn initialize() -> Result<()> {
    let _guard = BusyGuard::acquire()?;
    if POOL.with(|pool| pool.borrow().is_some()) {
        return ensure_ready();
    }
    let config = OpfsSAHPoolCfgBuilder::new()
        .vfs_name(VFS_NAME)
        .directory(OPFS_DIRECTORY)
        .initial_capacity(16)
        .clear_on_init(false)
        .build();
    let pool = install::<sqlite_wasm_rs::WasmOsCallback>(&config, true)
        .await
        .map_err(backend)?;
    POOL.with(|slot| *slot.borrow_mut() = Some(pool));
    Ok(())
}

#[wasm_bindgen]
pub async fn ocs_db_init() -> std::result::Result<(), JsValue> {
    initialize()
        .await
        .map_err(|error| JsValue::from_str(&error.to_string()))
}

/// Chamado depois que a fila do worker esvazia. Fecha todos os armazenamentos
/// antes de liberar a concessão do pool, para que outra aba/worker possa obtê-la de imediato.
#[wasm_bindgen]
pub fn ocs_db_shutdown() -> std::result::Result<(), JsValue> {
    let result = (|| {
        let _guard = BusyGuard::acquire()?;
        pool()?.pause().map_err(backend)
    })();
    result.map_err(|error: StoreError| JsValue::from_str(&error.to_string()))
}

/// Envelope de RPC JSON. Falhas de banco mantêm seu código de erro do contrato;
/// falhas de inicialização/capacidade também são retornadas como falhas, nunca RAM.
#[wasm_bindgen]
pub async fn ocs_db_request(request: &str) -> String {
    let outcome = async {
        let _guard = BusyGuard::acquire()?;
        let pool = pool()?;
        let used = pool.len().map_err(backend)?;
        // Reserva slots para um BD novo, o journal de rollback, o backup da
        // migração e os arquivos temporários do VACUUM. Arquivos/backups permanentes nunca são removidos.
        pool.ensure_capacity(used + 8).await.map_err(backend)?;
        let request = serde_json::from_str(request)
            .map_err(|error| StoreError::Invalid(error.to_string()))?;
        crate::protocol::execute(request)
    }
    .await;
    crate::protocol::response(outcome).to_string()
}
