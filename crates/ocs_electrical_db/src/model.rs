//! Registros mantidos pelos três armazenamentos e as operações de escrita sobre eles.
//!
//! Cada campo tem uma única fonte com autoridade (plano §5.3.1), declarada em
//! [`FIELD_AUTHORITY`]. Valores livres ficam em mapas [`Properties`], para que
//! fases posteriores (F1, F4, F6) ampliem o conteúdo sem mudar o esquema a cada
//! novo atributo; colunas são promovidas para fora desses mapas por migrações
//! quando uma consulta precisa delas.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::guid::Guid;

/// Pares nome → valor livres e ordenados (armazenados como um objeto JSON).
pub type Properties = BTreeMap<String, String>;

/// Máximo de peças de catálogo que um dispositivo pode referenciar (plano §5.2, `part_refs[≤50]`).
pub const MAX_PARTS_PER_DEVICE: usize = 50;

// ---------------------------------------------------------------------------
// Banco de dados lógico do projeto (permanente)
// ---------------------------------------------------------------------------

/// Um dispositivo ("Gerät" do EPLAN): o agrupamento de funções que compartilham
/// uma designação de referência e um conjunto de peças de catálogo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub guid: Guid,
    /// Designação de referência (tag), p. ex. `-K1`. Não é chave: tags mudam na
    /// renumeração, o GUID não.
    pub refdes: String,
    /// A função que carrega os campos compartilhados do dispositivo. Quando um lote
    /// lógico é fechado, ela precisa existir e pertencer a este dispositivo: apagá-la ou
    /// movê-la para outro dispositivo é recusado, a menos que o mesmo lote eleja
    /// outra função principal (ou limpe esta) (plano §5.3.1).
    pub main_function: Option<Guid>,
    pub properties: Properties,
}

/// Papel de uma função dentro do seu dispositivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionRole {
    Main,
    Aux,
    Standalone,
}

/// Forma textual gravada pelo SQLite no desktop e no worker OPFS.
impl FunctionRole {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Aux => "aux",
            Self::Standalone => "standalone",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "main" => Some(Self::Main),
            "aux" => Some(Self::Aux),
            "standalone" => Some(Self::Standalone),
            _ => None,
        }
    }
}

/// Se uma função tem representação gráfica.
///
/// Enquanto `Unplaced`, o banco de dados lógico é a autoridade de todos os campos
/// da função. Depois de `Placed`, o desenho é dono dos campos representados
/// (atributos, XDATA) e [`Function::properties`] guarda só os dados extras
/// para os quais o desenho não tem lugar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Placement {
    Unplaced,
    Placed {
        /// GUID da folha (do manifesto do projeto).
        sheet: Guid,
        /// GUID da representação principal (XDATA `ID=` do bloco).
        representation: Guid,
    },
}

/// Uma função (bobina, contato, borne, ponto de CLP...) de um dispositivo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Function {
    pub guid: Guid,
    /// Dispositivo dono; `None` para uma função livre ainda não agrupada.
    pub device: Option<Guid>,
    /// Chave de definição da função (p. ex. `coil`, `contact.no`).
    pub definition: String,
    pub role: FunctionRole,
    pub placement: Placement,
    pub properties: Properties,
}

/// Uma peça de catálogo atribuída a um dispositivo. A peça é identificada pelo
/// GUID do catálogo e pelo GUID da peça, ambos preservados quando um catálogo é copiado.
/// Uma peça ausente do seu catálogo é relatada, nunca removida (§5.3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartRef {
    pub catalog_id: Guid,
    pub part_id: Guid,
    pub quantity: u32,
}

/// Estado de aplicação de uma operação recuperável entre arquivos (§5.3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Registrada, nada aplicado ainda.
    Pending,
    /// O lado do desenho foi gravado; o lado lógico ainda precisa acompanhar.
    DrawingApplied,
    /// Totalmente aplicada; mantida até que quem chamou a remova.
    Done,
    /// Abandonada; mantida para o usuário resolver.
    Failed,
}

/// Forma textual gravada pelo SQLite no desktop e no worker OPFS.
impl TaskState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::DrawingApplied => "drawing_applied",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "pending" => Some(Self::Pending),
            "drawing_applied" => Some(Self::DrawingApplied),
            "done" => Some(Self::Done),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Uma operação recuperável que abrange desenhos e o banco de dados lógico, ou uma
/// atualização entre folhas ainda por aplicar (plano §5.3.2, F1.6). Reaplicar uma tarefa
/// precisa ser idempotente; o armazenamento apenas a guarda.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingTask {
    /// ID da operação.
    pub op_id: Guid,
    /// Chave do tipo de operação (p. ex. `place_function`, `renumber_project`).
    pub kind: String,
    pub state: TaskState,
    /// GUIDs dos objetos que a operação toca.
    pub objects: Vec<Guid>,
    /// Revisão esperada por fonte (GUID da folha ou outra chave de fonte) antes
    /// de a operação ser aplicada.
    pub expected_revisions: Properties,
    /// Dados específicos da operação, como um documento JSON.
    pub payload: String,
}

/// A decisão do autor sobre uma mensagem de auditoria para um objeto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionState {
    /// Aceita como intencional; a justificativa explica o porquê.
    Accepted,
    /// Reconhecida, para ser corrigida depois.
    Deferred,
}

/// Forma textual gravada pelo SQLite no desktop e no worker OPFS.
impl DecisionState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Deferred => "deferred",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text {
            "accepted" => Some(Self::Accepted),
            "deferred" => Some(Self::Deferred),
            _ => None,
        }
    }
}

/// Uma decisão registrada sobre uma mensagem de auditoria (código `CCCNNN`) para um objeto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDecision {
    pub code: String,
    pub object: Guid,
    pub state: DecisionState,
    pub justification: String,
}

/// Uma escrita no banco de dados lógico. Um lote de operações é aplicado
/// atomicamente por [`crate::LogicalStore::apply`]: tudo ou nada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogicalOp {
    /// Define (`Some`) ou remove (`None`) uma propriedade do projeto. Remover uma
    /// propriedade ausente não é erro.
    SetProperty { key: String, value: Option<String> },
    /// Insere ou substitui um dispositivo.
    PutDevice(Device),
    /// Apaga um dispositivo e suas atribuições de peças. Recusado enquanto funções
    /// ainda pertencem a ele: apagar um dispositivo é uma operação explícita sobre
    /// seus dependentes, nunca uma cascata.
    DeleteDevice(Guid),
    /// Insere ou substitui uma função. Seu dispositivo precisa existir, e uma função
    /// ainda nomeada como função principal de um dispositivo precisa continuar nesse
    /// dispositivo quando o lote é fechado.
    PutFunction(Function),
    /// Apaga uma função. O lote é recusado se, ao ser fechado, a
    /// função ainda for a função principal de algum dispositivo.
    DeleteFunction(Guid),
    /// Substitui as peças atribuídas a um dispositivo (uma lista vazia as limpa).
    SetPartAssignments { device: Guid, parts: Vec<PartRef> },
    /// Insere ou substitui uma tarefa recuperável.
    PutTask(PendingTask),
    /// Apaga uma tarefa.
    DeleteTask(Guid),
    /// Insere ou substitui uma decisão sobre mensagem.
    PutDecision(MessageDecision),
    /// Apaga uma decisão sobre mensagem.
    DeleteDecision { code: String, object: Guid },
}

// ---------------------------------------------------------------------------
// Catálogo (permanente, compartilhado pelos projetos)
// ---------------------------------------------------------------------------

/// Identidade e revisão de um banco de dados de catálogo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogInfo {
    pub catalog_id: Guid,
    pub name: String,
    /// Aumenta em um a cada lote de escrita confirmado; os projetos o registram
    /// para saber se o seu índice está atualizado.
    pub revision: u64,
}

/// Um modelo comercial de peça (não um dispositivo usado num projeto).
///
/// As colunas `default_cat` do ACADE correspondem a: `MANUFACTURER` → `manufacturer`,
/// `CATALOG` → `catalog`, `ASSEMBLYCODE` → `assembly_code`, o nome da tabela
/// → `family`, `DESCRIPTION` → `description`; `TYPE`, `RATING`,
/// `MISCELLANEOUS1-2`, `WDBLKNAM`... vão para `attributes` até que a F4 os
/// promova a colunas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub guid: Guid,
    pub family: String,
    pub manufacturer: String,
    pub catalog: String,
    pub assembly_code: String,
    pub description: String,
    pub attributes: Properties,
}

/// Uma escrita num catálogo, aplicada atomicamente por lote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatalogOp {
    /// Insere ou substitui uma peça. `(manufacturer, catalog, assembly_code)`
    /// precisa continuar único.
    PutPart(Part),
    /// Apaga uma peça.
    DeletePart(Guid),
    /// Renomeia o catálogo.
    SetName(String),
}

/// Filtros para [`crate::CatalogStore::find_parts`]. Todos os filtros definidos precisam
/// casar. Toda comparação (as igualdades de `family` e `manufacturer` e a
/// substring `text`) ignora maiúsculas/minúsculas só em ASCII, igual em todo backend
/// (`NOCASE`/`lower()` do SQLite também só tratam ASCII).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartQuery {
    pub family: Option<String>,
    pub manufacturer: Option<String>,
    /// Substring do número de catálogo, do fabricante ou da descrição.
    pub text: Option<String>,
    pub limit: Option<usize>,
}

// ---------------------------------------------------------------------------
// Índice do projeto (derivado, reconstruível)
// ---------------------------------------------------------------------------

/// Chave de atualização da contribuição de uma folha para o índice (hash + mtime).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetSource {
    pub sheet: Guid,
    pub content_hash: String,
    pub mtime_ms: i64,
}

/// Um objeto extraído de um desenho. Todo campo é uma cópia: o desenho
/// (ou o banco de dados lógico, para `function`) continua sendo a autoridade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedObject {
    /// GUID da representação (XDATA `ID=`).
    pub guid: Guid,
    pub sheet: Guid,
    /// Função a que esta representação pertence, quando há uma.
    pub function: Option<Guid>,
    /// Chave do tipo de objeto (p. ex. `component`, `wire`, `terminal`).
    pub kind: String,
    pub tag: String,
    pub attributes: Properties,
}

/// Tudo o que o índice guarda de uma folha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetIndex {
    pub source: SheetSource,
    pub objects: Vec<IndexedObject>,
}

/// Estado do índice derivado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum IndexState {
    /// Nunca construído (novo, limpo ou zerado após uma mudança de esquema).
    Empty,
    /// Construído a partir de todas as fontes e mantido atualizado desde então.
    Fresh,
    /// Precisa ser reconstruído antes de ser confiável (uma falha de indexação, uma
    /// fonte ausente, uma edição ainda não indexada).
    Stale { reason: String },
}

/// O que [`crate::IndexStore::index_status`] relata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStatus {
    pub project_id: Guid,
    pub state: IndexState,
    pub sheet_count: usize,
}

// ---------------------------------------------------------------------------
// Autoridade dos campos
// ---------------------------------------------------------------------------

/// Onde fica o valor com autoridade de um campo (plano §5.3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authority {
    /// O banco de dados lógico permanente do projeto.
    LogicalStore,
    /// O desenho (atributos/XDATA do DWG) enquanto a função está inserida; o
    /// banco de dados lógico enquanto não está. Inserir transfere a posse;
    /// retirar copia os valores de volta antes de a representação sair.
    DrawingWhenPlaced,
    /// O banco de dados de catálogo.
    Catalog,
    /// O desenho; o índice apenas o copia.
    Drawing,
}

/// `(record, field, authority)` para cada campo armazenado. Campos de
/// [`IndexedObject`] e [`SheetSource`] são cópias cuja autoridade é o
/// desenho (ou o registro para o qual apontam).
pub const FIELD_AUTHORITY: &[(&str, &str, Authority)] = &[
    ("project", "project_id", Authority::LogicalStore),
    ("project", "properties", Authority::LogicalStore),
    ("device", "guid", Authority::LogicalStore),
    ("device", "refdes", Authority::DrawingWhenPlaced),
    ("device", "main_function", Authority::LogicalStore),
    ("device", "properties", Authority::LogicalStore),
    ("device", "part_assignments", Authority::LogicalStore),
    ("function", "guid", Authority::LogicalStore),
    ("function", "device", Authority::LogicalStore),
    ("function", "definition", Authority::DrawingWhenPlaced),
    ("function", "role", Authority::LogicalStore),
    ("function", "placement", Authority::LogicalStore),
    ("function", "properties", Authority::LogicalStore),
    ("pending_task", "*", Authority::LogicalStore),
    ("message_decision", "*", Authority::LogicalStore),
    ("catalog", "*", Authority::Catalog),
    ("part", "*", Authority::Catalog),
    ("sheet_source", "*", Authority::Drawing),
    ("indexed_object", "*", Authority::Drawing),
];

/// Autoridade de `record.field`, recorrendo à entrada `*` do registro.
pub fn authority_of(record: &str, field: &str) -> Option<Authority> {
    let exact = FIELD_AUTHORITY
        .iter()
        .find(|(r, f, _)| *r == record && *f == field);
    let any = || {
        FIELD_AUTHORITY
            .iter()
            .find(|(r, f, _)| *r == record && *f == "*")
    };
    exact.or_else(any).map(|(_, _, authority)| *authority)
}
