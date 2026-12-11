//! Os contratos de armazenamento.
//!
//! Um projeto da Elétrica mantém três bancos de dados, cada um com seu próprio
//! arquivo, sua própria versão de esquema e seu próprio trait (plano §5.3,
//! decisão D8):
//!
//! | Trait            | Arquivo (provisório, D6) | Classe de dados             |
//! |------------------|--------------------------|-----------------------------|
//! | [`LogicalStore`] | `<project>.ocep.data.db` | [`DataClass::Permanent`]    |
//! | [`CatalogStore`] | `catalogo.db`            | [`DataClass::Permanent`]    |
//! | [`IndexStore`]   | `<project>.ocep.db`      | [`DataClass::Derived`]      |
//!
//! Dados permanentes são a fonte da verdade: nunca são recriados em silêncio,
//! suas migrações fazem backup antes e revertem em caso de falha, e uma
//! reconstrução do projeto nunca os toca. Dados derivados são reconstruídos a
//! partir do manifesto, dos desenhos, do banco lógico e dos catálogos; podem
//! ser descartados a qualquer momento e seu esquema muda por reconstrução, não
//! por migração.

use std::fmt;

use crate::error::Result;
use crate::guid::Guid;
use crate::model::{
    CatalogInfo, CatalogOp, Device, Function, IndexStatus, IndexedObject, LogicalOp,
    MessageDecision, Part, PartQuery, PartRef, PendingTask, SheetIndex, SheetSource,
};

/// Se um banco de dados é a fonte da verdade ou uma projeção reconstruível.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataClass {
    /// Fonte da verdade: deve ser mantida, ter backup e ser copiada com o projeto.
    Permanent,
    /// Reconstruível a partir das fontes permanentes; opcional em cópias e backups.
    Derived,
}

/// Se um armazenamento sobrevive ao processo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Durability {
    /// Gravações confirmadas sobrevivem a um reinício (arquivo SQLite, armazenamento do navegador).
    Durable,
    /// Vive em memória: testes e sessões temporárias. Persisti-lo exige uma
    /// exportação explícita de instantâneo (veja [`crate::memory`]).
    Session,
}

/// Os três tipos de banco de dados.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DbKind {
    Logical,
    Catalog,
    Index,
}

impl DbKind {
    /// Permanente ou derivado.
    pub fn data_class(self) -> DataClass {
        match self {
            Self::Logical | Self::Catalog => DataClass::Permanent,
            Self::Index => DataClass::Derived,
        }
    }

    /// Versão de esquema que esta compilação lê e grava.
    pub fn current_schema_version(self) -> u32 {
        match self {
            Self::Logical => crate::schema::LOGICAL_SCHEMA_VERSION,
            Self::Catalog => crate::schema::CATALOG_SCHEMA_VERSION,
            Self::Index => crate::schema::INDEX_SCHEMA_VERSION,
        }
    }

    /// `application_id` do SQLite gravado no cabeçalho do arquivo, para que um
    /// arquivo de um tipo nunca seja aberto como outro ("OCEL", "OCEC", "OCEI").
    pub fn application_id(self) -> i32 {
        match self {
            Self::Logical => 0x4F43_454C,
            Self::Catalog => 0x4F43_4543,
            Self::Index => 0x4F43_4549,
        }
    }

    /// Tipo gravado com `application_id`, se houver.
    pub fn from_application_id(id: i32) -> Option<Self> {
        [Self::Logical, Self::Catalog, Self::Index]
            .into_iter()
            .find(|kind| kind.application_id() == id)
    }

    /// Nome estável em minúsculas (envelopes de instantâneo, chaves de armazenamento do navegador).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Logical => "logical",
            Self::Catalog => "catalog",
            Self::Index => "index",
        }
    }
}

impl fmt::Display for DbKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// O que todo armazenamento informa sobre si mesmo.
pub trait Store {
    /// Qual dos três bancos de dados este é.
    fn kind(&self) -> DbKind;

    /// Se gravações confirmadas sobrevivem ao processo.
    fn durability(&self) -> Durability;

    /// Versão de esquema do banco aberto.
    fn schema_version(&self) -> u32 {
        self.kind().current_schema_version()
    }

    /// Permanente ou derivado; decorre de [`Store::kind`].
    fn data_class(&self) -> DataClass {
        self.kind().data_class()
    }
}

/// O banco de dados lógico permanente do projeto: dados que os desenhos não
/// carregam (funções não posicionadas, atribuições de peças, tarefas
/// recuperáveis, decisões sobre mensagens, propriedades do projeto). **Nunca
/// um cache.**
///
/// As gravações passam por [`LogicalStore::apply`], que confirma um lote
/// inteiro ou nada; um comando de projeto corresponde a um lote, o que mantém
/// desfazer/refazer e a recuperação após falha em comandos inteiros.
pub trait LogicalStore: Store {
    /// GUID do projeto ao qual este banco pertence.
    fn project_id(&self) -> Result<Guid>;

    /// Aplica `ops` atomicamente, em ordem. Em caso de erro nada é gravado.
    fn apply(&mut self, ops: &[LogicalOp]) -> Result<()>;

    fn property(&self, key: &str) -> Result<Option<String>>;
    fn properties(&self) -> Result<Vec<(String, String)>>;

    fn device(&self, guid: &Guid) -> Result<Option<Device>>;
    /// Todos os dispositivos, ordenados por GUID.
    fn devices(&self) -> Result<Vec<Device>>;

    fn function(&self, guid: &Guid) -> Result<Option<Function>>;
    /// Todas as funções, ordenadas por GUID.
    fn functions(&self) -> Result<Vec<Function>>;
    /// Funções de um dispositivo, ordenadas por GUID.
    fn functions_of_device(&self, device: &Guid) -> Result<Vec<Function>>;

    /// Peças atribuídas a um dispositivo, na ordem de atribuição.
    fn part_assignments(&self, device: &Guid) -> Result<Vec<PartRef>>;

    fn task(&self, op_id: &Guid) -> Result<Option<PendingTask>>;
    /// Todas as tarefas, ordenadas por id de operação.
    fn tasks(&self) -> Result<Vec<PendingTask>>;

    /// Todas as decisões sobre mensagens, ordenadas por código e depois por objeto.
    fn decisions(&self) -> Result<Vec<MessageDecision>>;
}

/// Um catálogo permanente de peças (catálogo da empresa ou do projeto, plano F4).
pub trait CatalogStore: Store {
    fn catalog_info(&self) -> Result<CatalogInfo>;

    /// Aplica `ops` atomicamente. Um lote não vazio confirmado aumenta a
    /// revisão do catálogo em um.
    fn apply(&mut self, ops: &[CatalogOp]) -> Result<()>;

    fn part(&self, guid: &Guid) -> Result<Option<Part>>;

    /// Peças que correspondem a `query`, ordenadas por fabricante, número de
    /// catálogo, código de montagem e GUID.
    fn find_parts(&self, query: &PartQuery) -> Result<Vec<Part>>;

    fn part_count(&self) -> Result<usize>;
}

/// O índice derivado do projeto: cópias consolidadas e consultáveis do que os
/// desenhos e os bancos permanentes guardam. **Pode ser descartado**; nada
/// gravado aqui é jamais a única cópia de alguma coisa.
pub trait IndexStore: Store {
    fn index_status(&self) -> Result<IndexStatus>;

    /// Marca o índice como não confiável até a próxima reconstrução completa.
    fn mark_stale(&mut self, reason: &str) -> Result<()>;

    /// Substitui o índice inteiro por uma construção completa e o marca como
    /// atualizado. Atômico: em caso de erro o índice anterior fica como
    /// estava. Quem chama só passa construções completas; com uma fonte
    /// faltando, mantém o índice anterior e chama [`IndexStore::mark_stale`]
    /// em vez disso (§5.3.2).
    fn replace_all(&mut self, sheets: &[SheetIndex]) -> Result<()>;

    /// Substitui a contribuição de uma folha (atualização incremental depois
    /// que sua fonte foi confirmada). Atômico. Deixa o estado do índice inalterado.
    fn replace_sheet(&mut self, sheet: &SheetIndex) -> Result<()>;

    /// Descarta a contribuição de uma folha. Remover uma folha ausente não faz nada.
    fn remove_sheet(&mut self, sheet: &Guid) -> Result<()>;

    /// Descarta tudo; o estado passa a ser [`crate::IndexState::Empty`].
    fn clear(&mut self) -> Result<()>;

    fn sheet_source(&self, sheet: &Guid) -> Result<Option<SheetSource>>;
    /// Todas as fontes de folhas, ordenadas por GUID da folha.
    fn sheets(&self) -> Result<Vec<SheetSource>>;

    fn object(&self, guid: &Guid) -> Result<Option<IndexedObject>>;
    /// Objetos de uma folha, ordenados por GUID.
    fn objects_on_sheet(&self, sheet: &Guid) -> Result<Vec<IndexedObject>>;
    /// Representações de uma função, ordenadas por GUID.
    fn objects_of_function(&self, function: &Guid) -> Result<Vec<IndexedObject>>;
    /// Objetos com exatamente esta tag, ordenados por GUID.
    fn objects_with_tag(&self, tag: &str) -> Result<Vec<IndexedObject>>;
}
