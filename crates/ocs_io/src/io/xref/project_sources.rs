//! Fontes de projeto em mundo fechado. Sem acesso a sistema de arquivos/rede e sem
//! alternativa legada por nome base. O namespace é fornecido pelo hospedeiro (hash da raiz
//! OPFS, NÃO o GUID do projeto). Conjuntos são só metadados; limpar/substituir revoga chaves antigas.
//!
//! Os orçamentos cobram a capacidade dos Vec, conservadoramente uma vez por caminho mesmo para
//! Arcs compartilhados. Entradas analisadas movem (nunca clonam) o ReadOutcome e cobram a
//! capacidade da sua origem como PESO DE CACHE, não heap decodificado. Alocações transitórias
//! de worker/analisador/mesclagem e detentores externos de Arc não são um teto de alocador/RSS.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

const PREFIX: &str = "/__ocs_project_xref__";
const MAX_NAMESPACES: usize = 8;
const MAX_GLOBAL_BYTES: usize = 256 * 1024 * 1024;
const MAX_GLOBAL_PARSED_WEIGHT: usize = 128 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub struct ProjectSourceLimits {
    pub max_sources: usize,
    pub max_bytes: usize,
    pub max_parsed: usize,
    pub max_parsed_weight: usize,
}
impl Default for ProjectSourceLimits {
    fn default() -> Self {
        Self {
            max_sources: 256,
            max_bytes: 64 * 1024 * 1024,
            max_parsed: 256,
            max_parsed_weight: 64 * 1024 * 1024,
        }
    }
}
impl ProjectSourceLimits {
    fn validate(self) -> Result<(), String> {
        let hard = Self::default();
        if self.max_sources == 0
            || self.max_sources > hard.max_sources
            || self.max_bytes == 0
            || self.max_bytes > hard.max_bytes
            || self.max_parsed == 0
            || self.max_parsed > hard.max_parsed
            || self.max_parsed_weight == 0
            || self.max_parsed_weight > hard.max_parsed_weight
        {
            return Err("Project XREF limits exceed supported bounds".into());
        }
        Ok(())
    }
}

pub struct ProjectSource {
    pub path: String,
    pub bytes: Arc<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProjectSourceKey {
    namespace: String,
    generation: u64,
    path: String,
}
impl ProjectSourceKey {
    pub fn relative_path(&self) -> &str {
        &self.path
    }
    pub fn virtual_path(&self) -> String {
        format!(
            "{PREFIX}/{}/{}/{}",
            self.namespace, self.generation, self.path
        )
    }
    pub fn virtual_base_dir(&self) -> String {
        self.virtual_path().rsplit_once('/').unwrap().0.to_owned()
    }
}

/// Não contém bytes/documentos de origem; manter um conjunto não pode prender um lote antigo.
#[derive(Clone, Debug)]
pub struct ProjectSourceSet {
    namespace: String,
    generation: u64,
    display_root: String,
}
impl ProjectSourceSet {
    pub fn key(&self, relative: &str) -> Result<ProjectSourceKey, String> {
        Ok(ProjectSourceKey {
            namespace: self.namespace.clone(),
            generation: self.generation,
            path: relative_path("", relative, false)?,
        })
    }
    pub fn display_path(&self, key: &ProjectSourceKey) -> Result<String, String> {
        if self.namespace != key.namespace || self.generation != key.generation {
            return Err("Project XREF key belongs to another source set".into());
        }
        Ok(format!("{}/{}", self.display_root, key.path))
    }
}

#[derive(Clone)]
pub struct ProjectSourceSnapshot {
    pub key: ProjectSourceKey,
    pub bytes: Arc<Vec<u8>>,
}
struct Parsed {
    outcome: document::ReadOutcome,
    weight: usize,
}
struct Namespace {
    set: ProjectSourceSet,
    sources: HashMap<String, Arc<Vec<u8>>>,
    bytes: usize,
    parsed: HashMap<String, Parsed>,
    parsed_weight: usize,
    limits: ProjectSourceLimits,
}
struct Registry {
    namespaces: HashMap<String, Namespace>,
    generation: u64,
    max_namespaces: usize,
    max_global_bytes: usize,
    max_global_parsed_weight: usize,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            namespaces: HashMap::new(),
            generation: 0,
            max_namespaces: MAX_NAMESPACES,
            max_global_bytes: MAX_GLOBAL_BYTES,
            max_global_parsed_weight: MAX_GLOBAL_PARSED_WEIGHT,
        }
    }
}
fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

fn namespace_valid(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace.len() <= 128
        && namespace
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// Maiúsculas/Unicode são exatos (OPFS); sem normalização Unicode nem decodificação de porcentagem.
/// Barras invertidas em caminhos CAD RELATIVOS viram separadores. Caminhos absolutos/de unidade/UNC/URI,
/// caracteres de controle e escapes da raiz são erros, nunca palpites por nome base.
fn relative_path(base: &str, raw: &str, allow_empty: bool) -> Result<String, String> {
    if raw.len() > MAX_PATH_BYTES
        || base.len() > MAX_PATH_BYTES
        || raw.chars().any(char::is_control)
        || raw.contains(':')
        || raw.starts_with(['/', '\\'])
    {
        return Err(
            "Project XREF requires a bounded relative path (no drive, URI or controls)".into(),
        );
    }
    let slash = raw.replace('\\', "/");
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for part in slash.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("Project XREF escapes its root".into());
                }
            }
            value => parts.push(value),
        }
    }
    let path = parts.join("/");
    if path.len() > MAX_PATH_BYTES || (!allow_empty && path.is_empty()) {
        return Err("Project XREF path is empty or too long".into());
    }
    Ok(path)
}

pub fn is_project_path(raw: &str) -> bool {
    raw.replace('\\', "/")
        .trim_start_matches('/')
        .starts_with("__ocs_project_xref__")
}

fn decode_virtual(raw: &str, directory: bool) -> Result<ProjectSourceKey, String> {
    let tail = raw
        .strip_prefix(&format!("{PREFIX}/"))
        .ok_or("Invalid qualified project XREF path")?;
    let mut parts = tail.splitn(3, '/');
    let namespace = parts.next().unwrap_or_default();
    let revision = parts.next().ok_or("Missing project XREF generation")?;
    let generation: u64 = revision
        .parse()
        .map_err(|_| "Invalid project XREF generation")?;
    if !namespace_valid(namespace) || generation == 0 || revision != generation.to_string() {
        return Err("Invalid project XREF namespace or generation".into());
    }
    let stored = parts.next().unwrap_or_default();
    let path = relative_path("", stored, directory)?;
    if path != stored {
        return Err("Qualified project XREF path must be canonical".into());
    }
    Ok(ProjectSourceKey {
        namespace: namespace.into(),
        generation,
        path,
    })
}

/// Auxiliar puro usado pelo wasm. None indica só o modo LEGADO. Err no modo qualificado
/// é terminal; o chamador nunca deve tentar de novo o registro legado por nome base.
pub fn resolve_key(raw: &str, base_dir: &str) -> Result<Option<ProjectSourceKey>, String> {
    if !is_project_path(raw) && !is_project_path(base_dir) {
        return Ok(None);
    }
    let base = if is_project_path(base_dir) {
        Some(decode_virtual(base_dir, true)?)
    } else {
        None
    };
    if is_project_path(raw) {
        let key = decode_virtual(raw, false)?;
        if base.as_ref().is_some_and(|base| {
            base.namespace != key.namespace || base.generation != key.generation
        }) {
            return Err("Project XREF cannot cross a namespace or generation".into());
        }
        return Ok(Some(key));
    }
    let base = base.ok_or("Missing project XREF base directory")?;
    Ok(Some(ProjectSourceKey {
        path: relative_path(&base.path, raw, false)?,
        ..base
    }))
}

impl Registry {
    fn replace(
        &mut self,
        namespace: &str,
        display_root: &str,
        sources: Vec<ProjectSource>,
        limits: ProjectSourceLimits,
    ) -> Result<ProjectSourceSet, String> {
        limits.validate()?;
        if !namespace_valid(namespace) {
            return Err("Invalid project XREF namespace".into());
        }
        let display_root = relative_path("", display_root, false)?;
        if !display_root.starts_with("opfs/") {
            return Err("Project display root must begin with opfs/".into());
        }
        if self.namespaces.iter().any(|(id, ns)| {
            id != namespace
                && (ns.set.display_root == display_root
                    || ns.set.display_root.starts_with(&format!("{display_root}/"))
                    || display_root.starts_with(&format!("{}/", ns.set.display_root)))
        }) {
            return Err("Project XREF display roots cannot overlap".into());
        }
        if is_project_path(&format!("/{display_root}")) {
            return Err("Display root cannot be a private XREF path".into());
        }
        if sources.is_empty() || sources.len() > limits.max_sources {
            return Err("Project XREF source-count limit exceeded".into());
        }
        let mut map = HashMap::new();
        let mut bytes = 0usize;
        for source in sources {
            let path = relative_path("", &source.path, false)?;
            bytes = bytes
                .checked_add(source.bytes.capacity())
                .ok_or("Project XREF byte limit exceeded")?;
            if bytes > limits.max_bytes {
                return Err("Project XREF byte-capacity limit exceeded".into());
            }
            if map.insert(path, source.bytes).is_some() {
                return Err("Duplicate normalized project XREF path".into());
            }
        }
        let old_bytes = self.namespaces.get(namespace).map_or(0, |ns| ns.bytes);
        let total: usize = self.namespaces.values().map(|ns| ns.bytes).sum();
        if total - old_bytes + bytes > self.max_global_bytes {
            return Err("Global project XREF byte-capacity limit exceeded".into());
        }
        if !self.namespaces.contains_key(namespace) && self.namespaces.len() >= self.max_namespaces
        {
            return Err("Project XREF namespace-count limit exceeded".into());
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or("Project XREF generation exhausted")?;
        let set = ProjectSourceSet {
            namespace: namespace.into(),
            generation,
            display_root,
        };
        // Sem mutação, despejo, invalidação de analisados ou mudança de geração até que
        // TODAS as validações acima tenham passado. A substituição revoga o lote antigo.
        self.generation = generation;
        self.namespaces.insert(
            namespace.into(),
            Namespace {
                set: set.clone(),
                sources: map,
                bytes,
                parsed: HashMap::new(),
                parsed_weight: 0,
                limits,
            },
        );
        Ok(set)
    }
    fn clear(&mut self, namespace: &str) {
        self.namespaces.remove(namespace);
    }
    fn namespace(&self, key: &ProjectSourceKey) -> Result<&Namespace, String> {
        self.namespaces
            .get(&key.namespace)
            .filter(|ns| ns.set.generation == key.generation)
            .ok_or_else(|| {
                "Project XREF source set changed or was closed; reopen explicitly".into()
            })
    }
    fn snapshot(&self, key: &ProjectSourceKey) -> Result<ProjectSourceSnapshot, String> {
        let ns = self.namespace(key)?;
        let bytes = ns.sources.get(&key.path).ok_or_else(|| {
            format!(
                "Project XREF source not registered: {}/{}",
                ns.set.display_root, key.path
            )
        })?;
        Ok(ProjectSourceSnapshot {
            key: key.clone(),
            bytes: Arc::clone(bytes),
        })
    }
    fn cache_parsed(
        &mut self,
        snapshot: &ProjectSourceSnapshot,
        outcome: document::ReadOutcome,
    ) -> Result<(), String> {
        let fresh = self.snapshot(&snapshot.key)?;
        if !Arc::ptr_eq(&fresh.bytes, &snapshot.bytes) {
            return Err("Project XREF bytes changed during parse".into());
        }
        let ns = self.namespace(&snapshot.key)?;
        let previous = ns
            .parsed
            .get(&snapshot.key.path)
            .map_or(0, |entry| entry.weight);
        let weight = fresh.bytes.capacity();
        if (!ns.parsed.contains_key(&snapshot.key.path) && ns.parsed.len() >= ns.limits.max_parsed)
            || ns.parsed_weight - previous + weight > ns.limits.max_parsed_weight
        {
            return Err("Project XREF parsed-cache count/weight limit exceeded".into());
        }
        let total: usize = self.namespaces.values().map(|ns| ns.parsed_weight).sum();
        if total - previous + weight > self.max_global_parsed_weight {
            return Err("Global project XREF parsed-cache weight limit exceeded".into());
        }
        let ns = self.namespaces.get_mut(&snapshot.key.namespace).unwrap();
        ns.parsed_weight = ns.parsed_weight - previous + weight;
        ns.parsed
            .insert(snapshot.key.path.clone(), Parsed { outcome, weight });
        Ok(())
    }
    fn take_parsed(
        &mut self,
        key: &ProjectSourceKey,
    ) -> Result<Option<document::ReadOutcome>, String> {
        self.snapshot(key)?;
        let ns = self.namespaces.get_mut(&key.namespace).unwrap();
        Ok(ns.parsed.remove(&key.path).map(|entry| {
            ns.parsed_weight -= entry.weight;
            entry.outcome
        }))
    }
}

pub fn replace_project_sources(
    namespace: &str,
    display_root: &str,
    sources: Vec<ProjectSource>,
    limits: ProjectSourceLimits,
) -> Result<ProjectSourceSet, String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .replace(namespace, display_root, sources, limits)
}
pub fn clear_project_sources(namespace: &str) -> Result<(), String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .clear(namespace);
    Ok(())
}
pub fn project_source(key: &ProjectSourceKey) -> Result<ProjectSourceSnapshot, String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .snapshot(key)
}
pub fn display_path(key: &ProjectSourceKey) -> Result<String, String> {
    let registry = registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?;
    let ns = registry.namespace(key)?;
    ns.set.display_path(key)
}
pub fn validate_display_path(key: &ProjectSourceKey, display: &str) -> Result<(), String> {
    // Vínculo exato ao caminho canônico; keyA/displayB nunca é aceito.
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .validate_display(key, display)
}
pub fn cache_project_parsed(
    snapshot: &ProjectSourceSnapshot,
    outcome: document::ReadOutcome,
) -> Result<(), String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .cache_parsed(snapshot, outcome)
}
/// O OPFS é explicitamente qualificado mesmo quando seu namespace foi fechado.
pub fn is_project_display_path(raw: &str) -> bool {
    raw.replace('\\', "/").starts_with("opfs/") || raw.starts_with("opfs:")
}
impl Registry {
    fn qualify_display(&self, raw: &str, directory: bool) -> Result<String, String> {
        let ns = self
            .namespaces
            .values()
            .find(|ns| {
                raw == ns.set.display_root || raw.starts_with(&format!("{}/", ns.set.display_root))
            })
            .ok_or("No active project XREF namespace owns this OPFS path")?;
        let relative = raw
            .strip_prefix(&ns.set.display_root)
            .unwrap()
            .strip_prefix('/')
            .unwrap_or("");
        let path = relative_path("", relative, directory)?;
        Ok(format!(
            "{PREFIX}/{}/{}/{}",
            ns.set.namespace, ns.set.generation, path
        )
        .trim_end_matches('/')
        .to_owned())
    }
    fn resolve_registered(&self, raw: &str, base: &str) -> Result<Option<String>, String> {
        let qualified = is_project_path(raw)
            || is_project_path(base)
            || is_project_display_path(raw)
            || is_project_display_path(base);
        if !qualified {
            return Ok(None);
        }
        let raw = if is_project_display_path(raw) {
            self.qualify_display(raw, false)?
        } else {
            raw.to_owned()
        };
        let base = if is_project_display_path(base) {
            self.qualify_display(base, true)?
        } else {
            base.to_owned()
        };
        let key = resolve_key(&raw, &base)?.ok_or("Project XREF has no qualified context")?;
        self.snapshot(&key)?;
        Ok(Some(key.virtual_path()))
    }
    fn display_virtual(&self, raw: &str) -> Result<String, String> {
        let key = decode_virtual(raw, false)?;
        self.namespace(&key)?.set.display_path(&key)
    }
    fn display_message(&self, raw: &str, message: &str) -> Result<String, String> {
        let key = decode_virtual(raw, false)?;
        let ns = self.namespace(&key)?;
        Ok(message.replace(
            &format!("{PREFIX}/{}/{}/", key.namespace, key.generation),
            &format!("{}/", ns.set.display_root),
        ))
    }
    fn validate_display(&self, key: &ProjectSourceKey, display: &str) -> Result<(), String> {
        let ns = self.namespace(key)?;
        if ns.set.display_path(key)? != display {
            return Err("Project drawing path does not match its registered source".into());
        }
        self.snapshot(key)?;
        Ok(())
    }
}
pub(super) fn display_virtual(raw: &str) -> Result<String, String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .display_virtual(raw)
}
pub(super) fn display_message(raw: &str, message: &str) -> Result<String, String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .display_message(raw, message)
}
pub(super) fn registered_bytes(raw: &str) -> Result<Arc<Vec<u8>>, String> {
    let registry = registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?;
    let key = registry
        .resolve_registered(raw, "")?
        .ok_or("Not a project XREF path")?;
    Ok(registry.snapshot(&decode_virtual(&key, false)?)?.bytes)
}
pub(super) fn take_parsed(raw: &str) -> Result<Option<document::ReadOutcome>, String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .take_parsed(&decode_virtual(raw, false)?)
}
pub(super) fn resolve_registered(raw: &str, base: &str) -> Result<Option<String>, String> {
    registry()
        .lock()
        .map_err(|_| "Project XREF registry unavailable")?
        .resolve_registered(raw, base)
}

/// Planeja a mesma preparação qualificada de dependências em todos os alvos. O wasm a usa
/// para conduzir as análises nos workers. Recursos visitados quebram ciclos durante a pré-análise;
/// a finalização recusa ciclos antes da mesclagem; o grafo existente mantém as regras de exibição de sobreposição.
/// Uma verificação prévia conservadora de ocorrências/profundidade evita expansão explosiva do DAG.
pub struct ProjectPreparation {
    root: ProjectSourceKey,
    queue: std::collections::VecDeque<ProjectSourceKey>,
    seen: HashSet<ProjectSourceKey>,
    edges: HashMap<ProjectSourceKey, Vec<ProjectSourceKey>>,
    edge_count: usize,
}
impl ProjectPreparation {
    pub fn new(root: ProjectSourceKey) -> Self {
        Self {
            seen: [root.clone()].into(),
            root,
            queue: Default::default(),
            edges: HashMap::new(),
            edge_count: 0,
        }
    }
    pub fn add_document(
        &mut self,
        key: &ProjectSourceKey,
        doc: &document::Document,
    ) -> Result<(), String> {
        if key.namespace != self.root.namespace
            || key.generation != self.root.generation
            || self.edges.contains_key(key)
        {
            return Err("Project XREF preparation has an invalid or duplicate owner".into());
        }
        let paths = doc
            .block_records
            .iter()
            .filter(|br| {
                (br.flags.is_xref || br.flags.is_xref_overlay)
                    && !br.flags.is_xref_unloaded
                    && !br.xref_path.is_empty()
            })
            .map(|br| br.xref_path.as_str());
        let mut edges = Vec::new();
        for path in paths {
            let child = resolve_key(path, &key.virtual_base_dir())?
                .ok_or("Missing project XREF context")?;
            let ext = child.path.rsplit('.').next().unwrap_or_default();
            if !ext.eq_ignore_ascii_case("dwg") && !ext.eq_ignore_ascii_case("dxf") {
                return Err(format!(
                    "Project XREF preparation supports DWG/DXF only: {}",
                    child.path
                ));
            }
            self.edge_count += 1;
            if self.edge_count > 1024 {
                return Err("Project XREF edge limit exceeded".into());
            }
            if self.seen.insert(child.clone()) {
                if self.seen.len() > 256 {
                    return Err("Project XREF dependency-count limit exceeded".into());
                }
                self.queue.push_back(child.clone());
            }
            edges.push(child);
        }
        self.edges.insert(key.clone(), edges);
        Ok(())
    }
    pub fn next_source(&mut self) -> Option<ProjectSourceKey> {
        self.queue.pop_front()
    }
    pub fn finish(&self) -> Result<(), String> {
        let mut stack = vec![(self.root.clone(), Vec::<ProjectSourceKey>::new())];
        let mut occurrences = 0usize;
        while let Some((key, mut ancestors)) = stack.pop() {
            occurrences += 1;
            if occurrences > 1024 || ancestors.len() > 16 {
                return Err("Project XREF expansion count/depth limit exceeded".into());
            }
            if ancestors.contains(&key) {
                return Err("Circular project XREF requires an explicit source correction".into());
            }
            ancestors.push(key.clone());
            if let Some(edges) = self.edges.get(&key) {
                for child in edges {
                    stack.push((child.clone(), ancestors.clone()));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "project_sources/tests.rs"]
mod tests;
