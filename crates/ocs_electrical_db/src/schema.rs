//! Versões de esquema e as regras de valor que todo backend aplica do mesmo jeito.
//!
//! Histórico de versões (incremente junto com um novo passo de migração do
//! SQLite e, para os instantâneos de memória, uma conversão em [`crate::memory`]):
//!
//! - Lógico v1: identidade do projeto, propriedades, dispositivos, funções,
//!   atribuições de peças, tarefas recuperáveis, decisões de mensagens.
//! - Catálogo v1: identidade/revisão do catálogo, peças.
//! - Índice v1: estado do índice, fontes das folhas, objetos indexados.

use std::collections::BTreeSet;

use crate::error::{Result, StoreError};
use crate::guid::Guid;
use crate::model::{PartRef, SheetIndex, MAX_PARTS_PER_DEVICE};

/// Versão atual do esquema do banco de dados lógico.
pub const LOGICAL_SCHEMA_VERSION: u32 = 1;
/// Versão atual do esquema do banco de dados de catálogo.
pub const CATALOG_SCHEMA_VERSION: u32 = 1;
/// Versão atual do esquema do banco de dados de índice.
pub const INDEX_SCHEMA_VERSION: u32 = 1;

pub(crate) fn validate_part_refs(parts: &[PartRef]) -> Result<()> {
    if parts.len() > MAX_PARTS_PER_DEVICE {
        return Err(StoreError::Invalid(format!(
            "{} parts assigned, at most {MAX_PARTS_PER_DEVICE} allowed",
            parts.len()
        )));
    }
    if let Some(part) = parts.iter().find(|part| part.quantity == 0) {
        return Err(StoreError::Invalid(format!(
            "part {} has quantity 0",
            part.part_id
        )));
    }
    Ok(())
}

/// Verifica a montagem de uma folha isoladamente: todo objeto aponta esta
/// folha e nenhum GUID de objeto se repete.
pub(crate) fn validate_sheet_index(sheet: &SheetIndex) -> Result<()> {
    let mut seen = BTreeSet::new();
    for object in &sheet.objects {
        if object.sheet != sheet.source.sheet {
            return Err(StoreError::Invalid(format!(
                "object {} names sheet {} inside the build of sheet {}",
                object.guid, object.sheet, sheet.source.sheet
            )));
        }
        if !seen.insert(&object.guid) {
            return Err(StoreError::Invalid(format!(
                "object {} appears twice",
                object.guid
            )));
        }
    }
    Ok(())
}

/// Verifica uma montagem completa: cada folha válida, GUIDs de folha únicos e
/// cada objeto em uma única folha.
pub(crate) fn validate_full_build(sheets: &[SheetIndex]) -> Result<()> {
    let mut sheet_ids = BTreeSet::new();
    let mut object_ids = BTreeSet::new();
    for sheet in sheets {
        validate_sheet_index(sheet)?;
        if !sheet_ids.insert(&sheet.source.sheet) {
            return Err(StoreError::Invalid(format!(
                "sheet {} appears twice",
                sheet.source.sheet
            )));
        }
        for object in &sheet.objects {
            if !object_ids.insert(&object.guid) {
                return Err(StoreError::Conflict(format!(
                    "object {} is indexed on more than one sheet",
                    object.guid
                )));
            }
        }
    }
    Ok(())
}

/// Erro para um dispositivo cuja função principal falta ou não é dele,
/// detectado quando um lote lógico fecha.
pub(crate) fn main_function_conflict(device: &Guid, function: &Guid) -> StoreError {
    StoreError::Conflict(format!(
        "device {device} names main function {function}, which does not exist or belongs to another device; \
         elect another main function in the same batch"
    ))
}

/// Teste de substring sem distinção de maiúsculas ASCII, a mesma regra que
/// `instr(lower(a), lower(b))` do SQLite aplica.
pub(crate) fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}
