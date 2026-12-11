//! Armazenamento dos projetos da Elétrica do OpenCAD Studio (plano F0.7, §5.1, §5.3).
//!
//! Três bancos de dados, três contratos ([`store`]):
//!
//! - [`LogicalStore`]: o banco de dados lógico **permanente** do projeto
//!   (`<project>.ocep.data.db`) — dispositivos e funções com GUIDs estáveis,
//!   funções não inseridas, atribuições de peças, tarefas recuperáveis entre arquivos,
//!   decisões sobre mensagens, propriedades do projeto. Fonte da verdade; nunca um cache.
//! - [`CatalogStore`]: um catálogo de peças **permanente** (`catalogo.db`) —
//!   fabricante, número de catálogo, descrição, atributos (base para a F4).
//! - [`IndexStore`]: o índice **derivado** do projeto (`<project>.ocep.db`) —
//!   reconstruível a partir do manifesto, dos desenhos, do banco de dados lógico e
//!   dos catálogos; pode ser descartado a qualquer momento.
//!
//! Cada armazenamento informa sua [`DataClass`] e sua [`Durability`] via
//! [`Store`], e cada campo armazenado tem uma autoridade declarada
//! ([`model::FIELD_AUTHORITY`]).
//!
//! Backends:
//!
//! - [`sqlite`] (desktop e wasm32): `rusqlite` com SQLite,
//!   esquemas versionados, migrações com cópia de segurança, transação e reversão.
//! - [`memory`]: testes e sessões temporárias, com instantâneos versionados.
//! - `web` (gerado por `web/sqlite-worker`): o VFS OPFS do SQLite num worker dedicado. Nenhum
//!   banco de dados do navegador abre antes da inicialização do OPFS, e não há alternativa em memória.
//!
//! O crate não tem interface nem dependência de CAD; o app o liga aos projetos
//! na F1.

pub mod error;
pub mod guid;
pub mod memory;
pub mod model;
#[cfg(not(target_arch = "wasm32"))]
pub mod protocol;
pub mod schema;
#[cfg(not(target_arch = "wasm32"))]
pub mod sqlite;
pub mod store;

pub use error::{Result, StoreError};
pub use guid::Guid;
pub use memory::{MemoryCatalogStore, MemoryIndexStore, MemoryLogicalStore};
pub use model::{
    authority_of, Authority, CatalogInfo, CatalogOp, DecisionState, Device, Function, FunctionRole,
    IndexState, IndexStatus, IndexedObject, LogicalOp, MessageDecision, Part, PartQuery, PartRef,
    PendingTask, Placement, Properties, SheetIndex, SheetSource, TaskState,
};
pub use store::{CatalogStore, DataClass, DbKind, Durability, IndexStore, LogicalStore, Store};

#[cfg(not(target_arch = "wasm32"))]
pub use sqlite::{MigrationReport, SqliteCatalogStore, SqliteIndexStore, SqliteLogicalStore};
