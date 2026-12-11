//! Storage for OpenCAD Studio's Electrical projects (plan F0.7, §5.1, §5.3).
//!
//! Three databases, three contracts ([`store`]):
//!
//! - [`LogicalStore`]: the **permanent** logical project database
//!   (`<project>.ocep.data.db`) — devices and functions with stable GUIDs,
//!   unplaced functions, part assignments, recoverable cross-file tasks,
//!   message decisions, project properties. Source of truth; never a cache.
//! - [`CatalogStore`]: a **permanent** part catalog (`catalogo.db`) —
//!   manufacturer, catalog number, description, attributes (base for F4).
//! - [`IndexStore`]: the **derived** project index (`<project>.ocep.db`) —
//!   rebuildable from the manifest, the drawings, the logical database and
//!   the catalogs; may be discarded at any time.
//!
//! Every store reports its [`DataClass`] and [`Durability`] through
//! [`Store`], and every stored field has one declared authority
//! ([`model::FIELD_AUTHORITY`]).
//!
//! Backends:
//!
//! - [`sqlite`] (desktop and wasm32): `rusqlite` with SQLite,
//!   versioned schemas, migrations with backup, transaction and rollback.
//! - [`memory`]: tests and temporary sessions, with versioned snapshots.
//!
//! The crate has no UI and no CAD dependency; the app wires it into projects
//! in F1.

pub mod error;
pub mod guid;
pub mod memory;
pub mod model;
pub mod protocol;
pub mod schema;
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

pub use sqlite::{MigrationReport, SqliteCatalogStore, SqliteIndexStore, SqliteLogicalStore};
