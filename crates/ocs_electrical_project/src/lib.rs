//! Modelo de projeto elétrico e ciclo de vida durável, independente de CAD/interface.
//! O hospedeiro fornece desenhos salvos e projeções da sessão. Os dados permanentes
//! continuam no SQLite; reconstruir o índice nunca os grava.

pub mod manifest;
pub mod repository;
mod lease;
pub mod create_sources;
pub mod package;
pub mod wdp;
pub mod updates;
pub mod capture;
pub mod archive;
pub use manifest::*;
pub use repository::{Repository, Session};
pub use capture::{SheetRenames,SheetRename,RewriteContext,DrawingVersion};
pub use archive::ArchiveReceipt;
pub use ocs_electrical_db as db;
pub type Result<T> = std::result::Result<T, String>;

pub fn guid() -> Result<db::Guid> {
    let mut bytes=[0u8;16];
    getrandom::fill(&mut bytes).map_err(|error|error.to_string())?;
    bytes[6]=(bytes[6]&15)|64; bytes[8]=(bytes[8]&63)|128;
    db::Guid::parse(&bytes.iter().enumerate().map(|(i,b)|format!("{}{b:02x}",if [4,6,8,10].contains(&i){"-"}else{""})).collect::<String>()).map_err(|error|error.to_string())
}

pub fn hash(bytes:&[u8])->String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|byte|format!("{byte:02x}")).collect()
}
