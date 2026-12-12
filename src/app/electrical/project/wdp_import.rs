//! O seletor e os oráculos do hospedeiro compartilham esta fronteira de preparação/publicação.
//! Os caminhos de origem autorizados não têm relação com os caminhos de destino recém-alocados.
use super::*;
use crate::io::transmit;
use document::Document;
use project::{Manifest, Repository};
use std::collections::{BTreeMap, BTreeSet};

const WDP_LIMIT: usize = 512 * 1024;
const RAW_LIMIT: usize = 64 * 1024 * 1024;
const SOURCE_LIMIT: usize = 256;

pub(super) struct WdpSelection {
    pub name: String,
    pub bytes: Vec<u8>,
    pub sources: SourceSet,
}
enum Backend {
    Native(std::path::PathBuf),
    #[cfg(test)]
    Memory(BTreeMap<String, Vec<u8>>),
}
pub(super) struct SourceSet {
    backend: Backend,
    captured: BTreeMap<String, Vec<u8>>,
    total: usize,
    released: bool,
}
pub(super) struct PreparedWdp {
    pub manifest: Manifest,
    pub files: BTreeMap<String, Vec<u8>>,
    pub warnings: Vec<String>,
    base: Option<Manifest>,
}
fn path(path: &str) -> Result<(), String> {
    project::manifest::relative(path)?;
    if path.len() > 4096 || path.chars().any(char::is_control) {
        return Err(crate::tf!("Invalid WDP source path: {path}").into_owned());
    }
    Ok(())
}
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}
fn resolve(owner: &str, reference: &str) -> Result<String, String> {
    let reference = reference.trim().replace('\\', "/");
    if reference.is_empty() || reference.starts_with('/') || reference.contains([':', '\0']) {
        return Err(crate::tf!(
            "Unauthorized external WDP reference ({owner}): {reference}"
        ).into_owned());
    }
    let mut parts: Vec<&str> = parent(owner).split('/').filter(|s| !s.is_empty()).collect();
    for component in reference.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(crate::tf!(
                        "WDP reference escapes the selected directory ({owner}): {reference}"
                    ).into_owned());
                }
            }
            other => parts.push(other),
        }
    }
    let result = parts.join("/");
    path(&result)?;
    Ok(result)
}
fn relative(owner: &str, target: &str) -> String {
    let from: Vec<_> = parent(owner).split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<_> = target.split('/').collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    std::iter::repeat_n("..", from.len() - shared)
        .chain(to[shared..].iter().copied())
        .collect::<Vec<_>>()
        .join("/")
}
fn cad(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".dwg") || p.ends_with(".dxf")
}
fn extension(path: &str) -> Result<&str, String> {
    let ext = path.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("bin");
    if ext.is_empty() || ext.len() > 16 || !ext.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(crate::tf!("Unsupported WDP dependency extension: {path}").into_owned());
    }
    Ok(ext)
}
#[cfg(test)]
thread_local! {static SOURCE_OPEN_ATTEMPTS: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};}

fn native_file(root: &std::path::Path, source: &str, max: usize) -> Result<Vec<u8>, String> {
    native_file_if_present(root, source, max)?
        .ok_or_else(|| crate::tf!("Authorized WDP source is missing: {source}").into_owned())
}
fn native_file_if_present(
    root: &std::path::Path,
    source: &str,
    max: usize,
) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    path(source)?;
    let mut target = root.to_path_buf();
    for component in source.split('/') {
        target.push(component);
        let entry = match std::fs::symlink_metadata(&target) {
            Ok(entry) => entry,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(crate::tf!("WDP source {source}: {error}").into_owned()),
        };
        if entry.file_type().is_symlink() {
            return Err(crate::tf!(
                "WDP sources may not traverse symbolic links: {source}"
            ).into_owned());
        }
    }
    // Abrir um FIFO/dispositivo pode bloquear antes que os metadados do FD possam recusá-lo.
    // Preserve também as verificações de FD abaixo: esta verificação prévia não garante
    // identidade atômica de caminho/descritor contra gravadores concorrentes no sistema de arquivos.
    let entry =
        std::fs::symlink_metadata(&target).map_err(|e| crate::tf!("WDP source {source}: {e}").into_owned())?;
    if !entry.is_file() {
        return Err(crate::tf!("WDP source is not a regular file: {source}").into_owned());
    }
    let canonical =
        std::fs::canonicalize(&target).map_err(|e| crate::tf!("WDP source {source}: {e}").into_owned())?;
    if !canonical.starts_with(root) {
        return Err(crate::tf!(
            "WDP source is outside the authorized directory: {source}"
        ).into_owned());
    }
    #[cfg(test)]
    SOURCE_OPEN_ATTEMPTS.with(|counter| counter.set(counter.get() + 1));
    let mut file = std::fs::File::open(&target).map_err(|e| crate::tf!("WDP source {source}: {e}").into_owned())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(crate::tf!(
            "WDP source exceeds byte budget or is not a file: {source}"
        ).into_owned());
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| crate::tf!("WDP source {source}: {e}").into_owned())?;
    let after = file.metadata().map_err(|e| e.to_string())?;
    if bytes.len() > max
        || bytes.len() as u64 != metadata.len()
        || after.len() != metadata.len()
        || after.modified().ok() != metadata.modified().ok()
        || std::fs::canonicalize(&target).ok().as_ref() != Some(&canonical)
    {
        return Err(crate::tf!(
            "WDP source changed or exceeded byte budget: {source}"
        ).into_owned());
    }
    Ok(Some(bytes))
}
pub(super) fn acquire_native(wdp_path: &std::path::Path) -> Result<WdpSelection, String> {
    let root = std::fs::canonicalize(wdp_path.parent().ok_or(crate::t!("Missing WDP directory").into_owned())?)
        .map_err(|e| e.to_string())?;
    let filename = wdp_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(crate::t!("WDP filename must be Unicode").into_owned())?;
    if !filename.to_ascii_lowercase().ends_with(".wdp") {
        return Err(crate::t!("Select a WDP file").into_owned());
    }
    let bytes = native_file(&root, filename, WDP_LIMIT)?;
    let (root, bytes) = rebase_sheets(&root, &bytes)?;
    Ok(WdpSelection {
        name: filename[..filename.len() - 4].into(),
        sources: SourceSet::native_root(&root, bytes.len())?,
        bytes,
    })
}

/// O AutoCAD Electrical grava com o caminho completo (ou com `..`) a folha que fica
/// fora da pasta do WDP. A pasta autorizada passa a ser a pasta comum ao WDP e às
/// folhas, e cada folha vira um caminho relativo a ela; o resto da importação segue
/// igual. Um WDP só com caminhos relativos simples não muda.
fn rebase_sheets(folder: &std::path::Path, bytes: &[u8]) -> Result<(std::path::PathBuf, Vec<u8>), String> {
    use std::path::{Component, Path, PathBuf};
    let text = project::wdp::text(bytes)?;
    let sheet = |line: &str| {
        let line = line.trim();
        !line.is_empty() && !["*[", "?[", "+[", "="].iter().any(|prefix| line.starts_with(prefix)) && cad(line)
    };
    let simple = |path: &str| !path.starts_with('/') && !path.contains(':') && path.split('/').all(|part| part != ".." && part != ".");
    if text.lines().filter(|line| sheet(line)).all(|line| simple(&line.trim().replace('\\', "/"))) {
        return Ok((folder.to_path_buf(), bytes.to_vec()));
    }
    // Resolve sem tocar o disco: `..` sobe uma pasta, `.` é ignorado.
    let normal = |path: &Path| {
        let mut out = PathBuf::new();
        for part in path.components() {
            match part {
                Component::ParentDir => { out.pop(); }
                Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        out
    };
    let mut targets = Vec::new();
    for line in text.lines().filter(|line| sheet(line)) {
        let path = line.trim().replace('\\', "/");
        if path.as_bytes().get(1) == Some(&b':') {
            return Err(crate::tf!("WDP drawing path is not available on this system: {path}").into_owned());
        }
        targets.push(normal(&folder.join(&path)));
    }
    let mut root: Vec<Component> = folder.components().collect();
    for target in &targets {
        let parent: Vec<Component> = target.parent().map(|p| p.components().collect()).unwrap_or_default();
        let shared = root.iter().zip(&parent).take_while(|(a, b)| a == b).count();
        root.truncate(shared);
    }
    let root: PathBuf = root.iter().map(|part| part.as_os_str()).collect();
    let mut targets = targets.into_iter();
    let mut out = Vec::new();
    for line in text.lines() {
        if !sheet(line) {
            out.push(line.to_string());
            continue;
        }
        let target = targets.next().ok_or(crate::t!("Missing prepared WDP destination").into_owned())?;
        let relative = target.strip_prefix(&root).map_err(|e| e.to_string())?;
        out.push(relative.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"));
    }
    Ok((root, (out.join("\r\n") + "\r\n").into_bytes()))
}

impl SourceSet {
    pub(super) fn native_root(root: &std::path::Path, wdp_bytes: usize) -> Result<Self, String> {
        if wdp_bytes > WDP_LIMIT {
            return Err(crate::t!("WDP exceeds 512 KiB").into_owned());
        }
        let root = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
        if !root.is_dir() {
            return Err(crate::t!("Select a WDP source directory").into_owned());
        }
        Ok(Self {
            backend: Backend::Native(root),
            captured: BTreeMap::new(),
            total: wdp_bytes,
            released: false,
        })
    }
    async fn read(&mut self, source: &str) -> Result<Vec<u8>, String> {
        self.read_if_present(source)
            .await?
            .ok_or_else(|| crate::tf!("Authorized WDP source is missing: {source}").into_owned())
    }
    async fn read_if_present(&mut self, source: &str) -> Result<Option<Vec<u8>>, String> {
        path(source)?;
        if self.released {
            return Err(crate::t!("WDP source selection was released").into_owned());
        }
        if let Some(bytes) = self.captured.get(source) {
            return Ok(Some(bytes.clone()));
        }
        if self.captured.len() >= SOURCE_LIMIT {
            return Err(crate::t!("WDP source count exceeds 256").into_owned());
        }
        if self
            .captured
            .keys()
            .any(|key| key.to_lowercase() == source.to_lowercase() && key != source)
        {
            return Err(crate::tf!("Ambiguous WDP source path: {source}").into_owned());
        }
        let remaining = RAW_LIMIT
            .checked_sub(self.total)
            .ok_or(crate::t!("WDP sources exceed 64 MiB").into_owned())?;
        let bytes = self.read_raw(source, remaining).await?;
        let Some(bytes) = bytes else {
            return Ok(None);
        };
        if bytes.len() > remaining {
            return Err(crate::tf!(
                "WDP source exceeds remaining byte budget: {source}"
            ).into_owned());
        }
        self.total += bytes.len();
        self.captured.insert(source.into(), bytes.clone());
        Ok(Some(bytes))
    }
    async fn read_raw(&self, source: &str, remaining: usize) -> Result<Option<Vec<u8>>, String> {
        Ok(match &self.backend {
            Backend::Native(root) => native_file_if_present(root, source, remaining)?,
            #[cfg(test)]
            Backend::Memory(files) => files.get(source).cloned(),
        })
    }
    async fn verify_captured(&self) -> Result<(), String> {
        for (source, expected) in &self.captured {
            let current = self
                .read_raw(source, expected.len())
                .await?
                .ok_or_else(|| crate::tf!("Captured WDP source disappeared: {source}").into_owned())?;
            if current.len() != expected.len() || project::hash(&current) != project::hash(expected)
            {
                return Err(crate::tf!("Captured WDP source changed: {source}").into_owned());
            }
        }
        Ok(())
    }
    fn release(&mut self) {
        if self.released {
            return;
        }
        self.captured.clear();
        self.released = true;
    }
}
impl Drop for SourceSet {
    fn drop(&mut self) {
        self.release();
    }
}

pub(super) async fn prepare_wdp(
    name: &str,
    bytes: &[u8],
    sources: &mut SourceSet,
    merge: Option<&Manifest>,
) -> Result<PreparedWdp, String> {
    let result = prepare_inner(name, bytes, sources, merge).await;
    sources.release();
    result
}
async fn prepare_inner(
    name: &str,
    bytes: &[u8],
    sources: &mut SourceSet,
    merge: Option<&Manifest>,
) -> Result<PreparedWdp, String> {
    if bytes.len() > WDP_LIMIT {
        return Err(crate::t!("WDP exceeds 512 KiB").into_owned());
    }
    let parsed = project::wdp::parse(name.into(), bytes)?;
    let mut manifest = if let Some(base) = merge {
        base.validate()?;
        let mut next = base.clone();
        next.description = parsed.description.clone();
        next.defaults.extend(parsed.defaults.clone());
        for folder in &parsed.folders {
            if !next.folders.contains(folder) {
                next.folders.push(folder.clone());
            }
        }
        next
    } else {
        let mut next = parsed.clone();
        next.sheets.clear();
        next
    };
    let mut targets = BTreeMap::<String, String>::new();
    let mut docs = Vec::<(String, Document)>::new();
    let mut files = BTreeMap::new();
    let mut warnings = BTreeSet::new();
    let mut retained_fonts = BTreeSet::<(String, String)>::new();
    for mut sheet in parsed.sheets {
        let origin = sheet.path.clone();
        path(&origin)?;
        let bytes = sources.read(&origin).await?;
        let mut doc = drawings::parse(&origin, bytes).await?;
        drawings::fresh_copy(&mut doc)?;
        sheet.path = format!(
            "sheets/{}.{}",
            sheet.id,
            extension(&origin)?.to_ascii_lowercase()
        );
        while manifest
            .sheets
            .iter()
            .any(|s| s.number.eq_ignore_ascii_case(&sheet.number))
        {
            sheet.number = (sheet
                .number
                .parse::<usize>()
                .unwrap_or(manifest.sheets.len())
                .checked_add(1)
                .ok_or(crate::t!("Sheet number overflow").into_owned())?)
            .to_string();
        }
        drawings::apply_settings(&mut doc, &manifest.effective(&sheet));
        targets.insert(origin.clone(), sheet.path.clone());
        docs.push((origin, doc));
        manifest.sheets.push(sheet);
    }
    let mut cursor = 0;
    while cursor < docs.len() {
        let (owner, doc) = &docs[cursor];
        let mut discovered = vec![];
        for dependency in transmit::direct_dependencies(doc, None) {
            let optional_font = dependency.kind == transmit::DependencyKind::Font;
            let builtin = transmit::built_in_resource(&dependency);
            if !optional_font && builtin {
                continue;
            }
            let source = resolve(owner, &dependency.reference)?;
            if targets.contains_key(&source) {
                continue;
            }
            let lower = source.to_ascii_lowercase();
            if lower.ends_with(".db")
                || lower.ends_with(".bak")
                || lower.ends_with(".ocep")
                || lower.ends_with(".wdp")
            {
                return Err(crate::tf!(
                    "WDP CAD reference targets a protected project file: {source}"
                ).into_owned());
            }
            let provided = sources
                .read_if_present(&source)
                .await
                .map_err(|e| crate::tf!("WDP dependency unavailable ({owner} -> {source}): {e}").into_owned())?;
            let Some(bytes) = provided else {
                if optional_font {
                    retained_fonts.insert((owner.clone(), dependency.reference.clone()));
                    if !builtin {
                        let reference = &dependency.reference;
                        warnings.insert(crate::tf!("Font resource not provided: {reference} (drawing: {owner}). Original reference retained; font availability for rendering is not guaranteed.").into_owned());
                    }
                    continue;
                }
                return Err(crate::tf!("WDP dependency unavailable ({owner} -> {source}): authorized source is missing").into_owned());
            };
            if bytes.starts_with(b"SQLite format 3\0") {
                return Err(crate::tf!("WDP dependency is a SQLite database: {source}").into_owned());
            }
            let target = format!(
                "resources/{}.{}",
                project::guid()?,
                extension(&source)?.to_ascii_lowercase()
            );
            targets.insert(source.clone(), target.clone());
            manifest.dependencies.push(target.clone());
            if cad(&source) {
                let mut doc = drawings::parse(&source, bytes).await?;
                drawings::fresh_copy(&mut doc)?;
                discovered.push((source, doc));
            } else {
                files.insert(target, bytes);
            }
        }
        docs.extend(discovered);
        cursor += 1;
    }
    manifest.validate()?;
    for (owner, mut doc) in docs {
        let target = targets
            .get(&owner)
            .ok_or(crate::t!("Missing prepared WDP destination").into_owned())?;
        for dependency in transmit::direct_dependencies(&doc, None) {
            if dependency.kind == transmit::DependencyKind::Font {
                if retained_fonts.contains(&(owner.clone(), dependency.reference.clone())) {
                    continue;
                }
            } else if transmit::built_in_resource(&dependency) {
                continue;
            }
            let source = resolve(&owner, &dependency.reference)?;
            let destination = targets
                .get(&source)
                .ok_or_else(|| crate::tf!("Unresolved WDP dependency ({owner} -> {source})").into_owned())?;
            transmit::rewrite_reference(&mut doc, &dependency, &relative(target, destination));
        }
        files.insert(
            target.clone(),
            ocs_save::serialize_document(&doc, extension(target)?)?,
        );
    }
    sources.verify_captured().await?;
    Ok(PreparedWdp {
        manifest,
        files,
        warnings: warnings.into_iter().collect(),
        base: merge.cloned(),
    })
}
pub(super) async fn import_new(repo: Repository, prepared: PreparedWdp) -> Result<Session, String> {
    if prepared.base.is_some() {
        return Err(crate::t!("A prepared WDP merge cannot create a new project").into_owned());
    }
    repo.create_with_sources(prepared.manifest, prepared.files)
        .await.map_err(|error|crate::tf!("Could not create a project from WDP: {error}").into_owned())
}
pub(super) async fn import_merge(
    mut session: Session,
    prepared: PreparedWdp,
) -> Result<Session, String> {
    if prepared.base.as_ref() != Some(&session.manifest) {
        return Err(crate::t!("WDP merge base changed; prepare the import again").into_owned());
    }
    prepared.manifest.validate()?;
    let base = &session.manifest;
    if prepared.manifest.id != base.id
        || prepared.manifest.logical != base.logical
        || prepared.manifest.index != base.index
        || prepared.manifest.catalogs != base.catalogs
        || prepared.manifest.name != base.name
        || prepared.manifest.revision != base.revision
        || base
            .sheets
            .iter()
            .any(|sheet| !prepared.manifest.sheets.contains(sheet))
        || base
            .dependencies
            .iter()
            .any(|path| !prepared.manifest.dependencies.contains(path))
    {
        return Err(
            crate::t!("Prepared WDP merge changed permanent identity or existing project sources").into_owned(),
        );
    }
    let expected: std::collections::BTreeSet<_> = prepared
        .manifest
        .sheets
        .iter()
        .filter(|sheet| !base.sheets.iter().any(|old| old.id == sheet.id))
        .map(|sheet| sheet.path.clone())
        .chain(
            prepared
                .manifest
                .dependencies
                .iter()
                .filter(|path| !base.dependencies.contains(path))
                .cloned(),
        )
        .collect();
    if prepared
        .files
        .keys()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        != expected
    {
        return Err(
            crate::t!("Prepared WDP merge source set does not match new sheets and dependencies").into_owned(),
        );
    }
    // Compara os bytes reais do autor com o digest capturado pela Session, não com o JSON serializado.
    if project::hash(&session.repo.read(session.repo.filename()?).await?) != session.manifest_hash {
        return Err(crate::t!("WDP merge manifest changed outside this session; import refused").into_owned());
    }
    for path in prepared.files.keys() {
        if session.repo.exists(path).await? {
            return Err(crate::tf!("WDP project destination already exists: {path}").into_owned());
        }
    }
    let mut retained = vec![];
    let mut attempted = String::new();
    let result: Result<(), String> = async {
        for (path, bytes) in prepared.files {
            attempted = path.clone();
            session.repo.write(&path, &bytes, None, true).await?;
            retained.push(path);
        }
        attempted = session.repo.filename()?.into();
        session.save_manifest(prepared.manifest).await
    }
    .await;
    result.map_err(|e|crate::tf!("WDP merge requires explicit recovery; no automatic rollback: manifest={}, owner={}, logical={}; completed/retained={retained:?}; attempted (verify whether retained)={attempted}; {e}",session.repo.manifest,session.manifest.id,session.manifest.logical).into_owned())?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::electrical::drawing;
    fn run<F: std::future::Future>(future: F) -> F::Output {
        iced::futures::executor::block_on(future)
    }
    fn drawing(label: &str, id: &db::Guid) -> Document {
        let mut doc = Document::new();
        let mut app = document::tables::AppId::new(ocs_electrical::record::APP);
        app.handle = doc.allocate_handle();
        doc.app_ids.add(app).unwrap();
        let mut text = document::EntityType::Text(
            document::entities::Text::with_value(label, document::types::Vector3::ZERO)
                .with_height(2.0),
        );
        drawing::set_record(
            &mut text,
            &ocs_electrical::record::Record::new("COMP", id.as_str()),
        );
        doc.add_entity(text).unwrap();
        doc
    }
    fn xref(doc: &mut Document, name: &str, path: &str) {
        let mut record = document::tables::BlockRecord::new(name);
        record.flags.is_xref = true;
        record.xref_path = path.into();
        doc.block_records.add(record).unwrap();
    }
    fn bytes(doc: &Document, path: &str) -> Vec<u8> {
        ocs_save::serialize_document(doc, extension(path).unwrap()).unwrap()
    }
    fn ids(doc: &Document) -> std::collections::BTreeSet<String> {
        doc.entities()
            .filter_map(drawing::record_of)
            .filter_map(|r| r.guid())
            .map(|id| id.to_string())
            .collect()
    }
    fn unicode(text: &str) -> Vec<u8> {
        [
            vec![255, 254],
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ]
        .concat()
    }
    fn fixture() -> (
        Vec<u8>,
        BTreeMap<String, Vec<u8>>,
        std::collections::BTreeSet<String>,
    ) {
        let first = project::guid().unwrap();
        let second = project::guid().unwrap();
        let nested = project::guid().unwrap();
        let mut a = drawing("first", &first);
        xref(&mut a, "SECOND", "../b/homônimo.dxf");
        let mut b = drawing("second", &second);
        xref(&mut b, "NESTED", "../refs/nested.dwg");
        let mut n = drawing("nested", &nested);
        xref(&mut n, "CYCLE", "../a/homônimo.dwg");
        let image = n.allocate_handle();
        let mut definition =
            document::objects::ImageDefinition::with_dimensions("../assets/pixel.png", 1, 1);
        definition.handle = image;
        n.objects.insert(
            image,
            document::objects::ObjectType::ImageDefinition(definition),
        );
        let mut raster = document::entities::RasterImage::new(
            "../assets/pixel.png",
            document::types::Vector3::ZERO,
            1.0,
            1.0,
        );
        raster.definition_handle = Some(image);
        n.add_entity(document::EntityType::RasterImage(raster))
            .unwrap();
        let files = BTreeMap::from([
            ("a/homônimo.dwg".into(), bytes(&a, "a.dwg")),
            ("b/homônimo.dxf".into(), bytes(&b, "b.dxf")),
            ("refs/nested.dwg".into(), bytes(&n, "n.dwg")),
            ("assets/pixel.png".into(), vec![1, 2, 3]),
        ]);
        (unicode("*[1]Importação Unicode\r\n?[7]Pergunta\r\n+[2]Adicional\r\n=====SUB=Controle ação\r\n=SEC\r\n==SUB\r\n===Primeira\r\na\\homônimo.dwg\r\n===Segunda\r\nb\\homônimo.dxf\r\n"),files,[first.to_string(),second.to_string(),nested.to_string()].into_iter().collect())
    }
    fn memory(files: BTreeMap<String, Vec<u8>>, wdp_bytes: usize) -> SourceSet {
        SourceSet {
            backend: Backend::Memory(files),
            captured: BTreeMap::new(),
            total: wdp_bytes,
            released: false,
        }
    }
    fn write_inputs(root: &std::path::Path, files: &BTreeMap<String, Vec<u8>>) {
        for (name, bytes) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }
    #[test]
    fn new_native_unicode_homonyms_nested_dependencies_and_cycle_publish_then_reopen() {
        let input = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let (wdp, files, original_ids) = fixture();
        write_inputs(input.path(), &files);
        let wdp_path = input.path().join("ação.wdp");
        std::fs::write(&wdp_path, &wdp).unwrap();
        let mut selection = acquire_native(&wdp_path).unwrap();
        let prepared = run(prepare_wdp(
            &selection.name,
            &selection.bytes,
            &mut selection.sources,
            None,
        ))
        .unwrap();
        assert!(selection.sources.released);
        assert_eq!(prepared.manifest.sheets.len(), 2);
        assert_eq!(prepared.manifest.dependencies.len(), 2);
        let mut imported_ids = std::collections::BTreeSet::new();
        for (name, bytes) in &prepared.files {
            if cad(name) {
                let doc = crate::io::load_bytes(name, bytes.clone()).unwrap();
                let current = ids(&doc);
                assert!(!current.is_empty());
                assert!(current.is_disjoint(&original_ids));
                assert!(current.is_disjoint(&imported_ids));
                imported_ids.extend(current);
                for dependency in transmit::direct_dependencies(&doc, None) {
                    if !transmit::built_in_resource(&dependency) {
                        let target = resolve(name, &dependency.reference).unwrap();
                        assert!(prepared.files.contains_key(&target), "{name} -> {target}");
                    }
                }
            }
        }
        let owner = prepared.manifest.id.clone();
        let logical = prepared.manifest.logical.clone();
        let repo = Repository::new(
            output
                .path()
                .join("imported.ocep")
                .to_string_lossy()
                .into_owned(),
        )
        .unwrap();
        let session = run(import_new(repo.clone(), prepared)).unwrap();
        assert_eq!(
            run(session
                .repo
                .database(json!({"op":"logical","path":logical,"command":{"op":"project_id"}})))
            .unwrap(),
            json!(owner)
        );
        let (export, _) = project::wdp::export(&session.manifest).unwrap();
        let roundtrip = project::wdp::parse("round trip".into(), &export).unwrap();
        assert_eq!(
            roundtrip.defaults.get("WDP:?[7]").map(String::as_str),
            Some("Pergunta")
        );
        assert_eq!(
            roundtrip.defaults.get("WDP:+[2]").map(String::as_str),
            Some("Adicional")
        );
        assert_eq!(roundtrip.sheets[0].section, "SEC");
        assert_eq!(roundtrip.sheets[0].subsection, "SUB");
        drop(session);
        let reopened = run(repo.open()).unwrap();
        assert_eq!(reopened.manifest.id, owner);
        assert_eq!(reopened.manifest.description, "Importação Unicode");
        for (name, bytes) in files {
            assert_eq!(std::fs::read(input.path().join(name)).unwrap(), bytes);
        }
        assert_eq!(std::fs::read(wdp_path).unwrap(), wdp);
    }
    #[test]
    fn authored_wdp_example_missing_twenty_drawings_fails_before_creating_anything() {
        let bytes = include_bytes!("../../../../docs/electrical/demo/f1-20-sheet-import.wdp");
        let input = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let wdp_path = input.path().join("exemplo.wdp");
        std::fs::write(&wdp_path, bytes).unwrap();
        let mut selection = acquire_native(&wdp_path).unwrap();
        let repo = Repository::new(output.path().join("exemplo.ocep").to_string_lossy().into_owned()).unwrap();
        // Mesmo encadeamento do aplicativo: a preparação deve falhar antes
        // de publicar manifesto, desenhos, bancos SQL ou lock de projeto.
        let error = run(async {
            let prepared = prepare_wdp("Exemplo F1", &selection.bytes, &mut selection.sources, None).await?;
            import_new(repo, prepared).await
        }).err().expect("desenhos ausentes devem impedir a importação");
        let source = "folhas/folha-01.dwg";
        assert_eq!(error, crate::tf!("Authorized WDP source is missing: {source}").into_owned());
        assert!(selection.sources.released);
        assert!(selection.sources.captured.is_empty());
        assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(input.path()).unwrap().count(), 1);
        assert_eq!(std::fs::read(wdp_path).unwrap(), bytes);
    }

    #[test]
    fn missing_final_corrupt_external_and_ambiguous_sources_fail_during_pure_preparation() {
        for mode in 0..4 {
            let (wdp, mut files, _) = fixture();
            match mode {
                0 => {
                    files.remove("b/homônimo.dxf");
                }
                1 => {
                    files.insert("b/homônimo.dxf".into(), b"corrupt".to_vec());
                }
                2 => {
                    files.remove("assets/pixel.png");
                }
                _ => {
                    files.remove("a/homônimo.dwg");
                    files.insert("other/homônimo.dwg".into(), vec![]);
                }
            }
            let mut sources = memory(files, wdp.len());
            assert!(run(prepare_wdp("new", &wdp, &mut sources, None)).is_err());
            assert!(sources.released);
            assert!(sources.captured.is_empty());
        }
        assert!(resolve("a/file.dwg", "../../outside.dwg").is_err());
        assert!(resolve("a/file.dwg", "C:\\outside.dwg").is_err());
        let wdp = unicode("a/x.dwg\r\nA/X.dwg\r\n");
        let mut sources = memory(BTreeMap::new(), wdp.len());
        assert!(run(prepare_wdp("collision", &wdp, &mut sources, None)).is_err());
        assert!(sources.released);
    }
    #[test]
    fn merge_keeps_permanent_identity_and_uses_author_byte_cas_without_json_reserialization() {
        let dir = tempfile::tempdir().unwrap();
        let repo =
            Repository::new(dir.path().join("merge.ocep").to_string_lossy().into_owned()).unwrap();
        let mut session = run(repo.create(Manifest::new("Existing".into()).unwrap())).unwrap();
        let function = db::Function {
            guid: project::guid().unwrap(),
            device: None,
            definition: "unplaced".into(),
            role: db::FunctionRole::Standalone,
            placement: db::Placement::Unplaced,
            properties: Default::default(),
        };
        run(session.apply(vec![
            db::LogicalOp::SetProperty {
                key: "permanent".into(),
                value: Some("keep".into()),
            },
            db::LogicalOp::PutFunction(function.clone()),
        ]))
        .unwrap();
        let catalog = project::guid().unwrap();
        run(session.repo.database(
            json!({"op":"create_catalog","path":"keep.cat.db","owner":catalog,"name":"Keep"}),
        ))
        .unwrap();
        let mut next = session.manifest.clone();
        next.catalogs.push(project::CatalogRef {
            id: catalog,
            path: "keep.cat.db".into(),
            external: false,
        });
        run(session.save_manifest(next)).unwrap();
        let catalog_before = std::fs::read(dir.path().join("keep.cat.db")).unwrap();
        let pending = run(session.queue_update(
            "preserve pending",
            project::updates::Update {
                files: vec![],
                forward: vec![],
                reverse: vec![],
            },
        ))
        .unwrap();
        let owner = session.manifest.id.clone();
        let logical = session.manifest.logical.clone();
        // Bytes JSON válidos do autor diferem deliberadamente dos bytes canônicos.
        let json = serde_json::to_string(&session.manifest).unwrap() + " \n";
        std::fs::write(dir.path().join("merge.ocep"), json.as_bytes()).unwrap();
        session.manifest_hash = project::hash(json.as_bytes());
        let (wdp, files, _) = fixture();
        let mut sources = memory(files, wdp.len());
        let prepared = run(prepare_wdp(
            "ignored name",
            &wdp,
            &mut sources,
            Some(&session.manifest),
        ))
        .unwrap();
        let session = run(import_merge(session, prepared)).unwrap();
        assert_eq!(session.manifest.id, owner);
        assert_eq!(session.manifest.logical, logical);
        assert_eq!(session.manifest.name, "Existing");
        assert!(session
            .tasks
            .iter()
            .any(|task| task.op_id == pending && task.state == db::TaskState::Pending));
        assert_eq!(
            run(session.repo.logical(
                &session.manifest,
                json!({"op":"property","key":"permanent"})
            ))
            .unwrap(),
            json!("keep")
        );
        assert_eq!(
            run(session.repo.logical(
                &session.manifest,
                json!({"op":"function","guid":function.guid})
            ))
            .unwrap(),
            serde_json::to_value(function).unwrap()
        );
        assert_eq!(
            std::fs::read(dir.path().join("keep.cat.db")).unwrap(),
            catalog_before
        );
    }
    #[test]
    fn merge_compares_complete_base_and_refuses_external_cas_change_before_writes() {
        for external in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let repo =
                Repository::new(dir.path().join("merge.ocep").to_string_lossy().into_owned())
                    .unwrap();
            let mut session = run(repo.create(Manifest::new("Existing".into()).unwrap())).unwrap();
            let (wdp, files, _) = fixture();
            let mut sources = memory(files, wdp.len());
            let prepared = run(prepare_wdp(
                "merge",
                &wdp,
                &mut sources,
                Some(&session.manifest),
            ))
            .unwrap();
            if external {
                std::fs::write(dir.path().join("merge.ocep"), b"external").unwrap();
            } else {
                session
                    .manifest
                    .defaults
                    .insert("changed-with-same-revision".into(), "true".into());
            }
            assert!(run(import_merge(session, prepared)).is_err());
            assert!(!dir.path().join("sheets").exists());
            assert!(!dir.path().join("resources").exists());
        }
    }
    #[test]
    fn prepared_merge_cannot_redirect_sources_or_catalog_identity() {
        for mode in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let session = run(Repository::new(
                dir.path().join("merge.ocep").to_string_lossy().into_owned(),
            )
            .unwrap()
            .create(Manifest::new("Existing".into()).unwrap()))
            .unwrap();
            let (wdp, files, _) = fixture();
            let mut sources = memory(files, wdp.len());
            let mut prepared = run(prepare_wdp(
                "merge",
                &wdp,
                &mut sources,
                Some(&session.manifest),
            ))
            .unwrap();
            match mode {
                0 => {
                    prepared.files.insert("arbitrary.bin".into(), vec![1]);
                }
                1 => {
                    prepared.manifest.logical = "redirect.db".into();
                }
                _ => {
                    prepared.manifest.catalogs.push(project::CatalogRef {
                        id: project::guid().unwrap(),
                        path: "unknown.db".into(),
                        external: false,
                    });
                }
            }
            assert!(run(import_merge(session, prepared)).is_err());
            assert!(!dir.path().join("sheets").exists());
            assert!(!dir.path().join("arbitrary.bin").exists());
            assert!(!dir.path().join("redirect.db").exists());
        }
    }
    #[cfg(unix)]
    #[test]
    fn native_resource_symlinks_are_refused_before_reading_the_external_source() {
        let input = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let (wdp, files, _) = fixture();
        write_inputs(input.path(), &files);
        std::fs::remove_file(input.path().join("a/homônimo.dwg")).unwrap();
        std::fs::write(external.path().join("real.dwg"), &files["a/homônimo.dwg"]).unwrap();
        std::os::unix::fs::symlink(
            external.path().join("real.dwg"),
            input.path().join("a/homônimo.dwg"),
        )
        .unwrap();
        let mut sources = SourceSet::native_root(input.path(), wdp.len()).unwrap();
        let error = run(prepare_wdp("reject", &wdp, &mut sources, None))
            .err()
            .unwrap();
        assert!(error.contains("symbolic links"));
        assert!(sources.released);
    }
    #[test]
    fn command_entry_without_session_prepares_form_and_with_session_requires_explicit_mode() {
        let mut app = OpenCADStudio::new_for_test();
        let task = app.project_command("AEIMPORTWDP", "");
        assert_eq!(
            task.units(),
            0,
            "Opening the WDP form must not schedule a picker or publication"
        );
        drop(task);
        assert!(app.palettes.electrical.project.session.is_none());
        assert!(!app.palettes.electrical.project.busy);
        let form = app.palettes.electrical.project.state.form.as_ref().unwrap();
        assert_eq!(form.command, "AEIMPORTWDP");
        assert_eq!(
            form.fields
                .iter()
                .find(|field| field.key == "mode")
                .unwrap()
                .value,
            "new"
        );
        assert!(app.palettes.electrical.project.recents.is_empty());
        let dir = tempfile::tempdir().unwrap();
        app.palettes.electrical.project.session = Some(
            run(Repository::new(
                dir.path()
                    .join("existing.ocep")
                    .to_string_lossy()
                    .into_owned(),
            )
            .unwrap()
            .create(Manifest::new("Existing".into()).unwrap()))
            .unwrap(),
        );
        let original_manifest = app
            .palettes
            .electrical
            .project
            .session
            .as_ref()
            .unwrap()
            .manifest
            .clone();
        let original_hash = app
            .palettes
            .electrical
            .project
            .session
            .as_ref()
            .unwrap()
            .manifest_hash
            .clone();
        let recents = app.palettes.electrical.project.recents.clone();
        let active = app.active_tab;
        let marker = "WDP mode selection must retain this draft";
        let tab = &mut app.tabs[active];
        tab.scene
            .session
            .document
            .add_entity(document::EntityType::Text(
                document::entities::Text::with_value(marker, document::types::Vector3::ZERO)
                    .with_height(2.0),
            ))
            .unwrap();
        tab.dirty = true;
        tab.edit_revision += 1;
        let draft = (
            tab.id,
            tab.document_generation,
            tab.edit_revision,
            tab.dirty,
        );
        let entries = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| {
                let path = e.unwrap().path();
                (
                    path.file_name().unwrap().to_owned(),
                    project::hash(&std::fs::read(&path).unwrap()),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let task = app.project_command("AEIMPORTWDP", "");
        assert_eq!(
            task.units(),
            0,
            "Active project must choose a mode before any picker"
        );
        drop(task);
        let form = app.palettes.electrical.project.state.form.as_ref().unwrap();
        assert_eq!(
            form.fields
                .iter()
                .find(|field| field.key == "mode")
                .unwrap()
                .value,
            ""
        );
        let task = app.project_submit();
        assert_eq!(
            task.units(),
            0,
            "Empty mode must refuse before opening any picker"
        );
        drop(task);
        assert!(app
            .command_line
            .last_error
            .as_ref()
            .unwrap()
            .contains("Choose the import mode"));
        assert!(!app.palettes.electrical.project.busy);
        let session = app.palettes.electrical.project.session.as_ref().unwrap();
        assert_eq!(session.manifest, original_manifest);
        assert_eq!(session.manifest_hash, original_hash);
        assert_eq!(app.palettes.electrical.project.recents, recents);
        assert_eq!(app.active_tab, active);
        let tab = &app.tabs[active];
        assert_eq!(
            (
                tab.id,
                tab.document_generation,
                tab.edit_revision,
                tab.dirty
            ),
            draft
        );
        assert!(tab
            .scene
            .session
            .document
            .entities()
            .any(|entity| matches!(entity,document::EntityType::Text(text) if text.value==marker)));
        assert_eq!(
            std::fs::read_dir(dir.path())
                .unwrap()
                .map(|e| {
                    let path = e.unwrap().path();
                    (
                        path.file_name().unwrap().to_owned(),
                        project::hash(&std::fs::read(&path).unwrap()),
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            entries,
            "Mode selection must not publish any project files"
        );
    }
    #[cfg(unix)]
    #[test]
    fn native_fifo_is_rejected_before_open_with_bounded_child_cleanup() {
        use std::os::unix::fs::FileTypeExt;
        const CHILD: &str = "OCS_WDP_FIFO_REVIEW_CHILD";
        if let Some(fifo) = std::env::var_os(CHILD) {
            let fifo = std::path::PathBuf::from(fifo);
            assert!(
                std::fs::symlink_metadata(&fifo)
                    .unwrap()
                    .file_type()
                    .is_fifo(),
                "fixture must be a real FIFO"
            );
            SOURCE_OPEN_ATTEMPTS.with(|counter| counter.set(0));
            let error = native_file(
                fifo.parent().unwrap(),
                fifo.file_name().unwrap().to_str().unwrap(),
                16,
            )
            .unwrap_err();
            assert!(error.contains("not a regular file"), "{error}");
            assert_eq!(
                SOURCE_OPEN_ATTEMPTS.with(|counter| counter.get()),
                0,
                "regular-file preflight must precede File::open"
            );
            std::fs::write(
                fifo.with_extension("result"),
                b"fifo-rejected;open-attempts=0",
            )
            .unwrap();
            return;
        }
        // Roda a linha de base/regressão perigosa num subprocesso que pode ser morto,
        // nunca numa thread do Rust, que poderia sobreviver a um teste que falha.
        let dir = tempfile::Builder::new()
            .prefix("ocs-wdp-fifo-review-")
            .tempdir()
            .unwrap();
        let fifo = dir.path().join("source.dwg");
        assert!(std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());
        assert!(std::fs::symlink_metadata(&fifo)
            .unwrap()
            .file_type()
            .is_fifo());
        struct ChildGuard(Option<std::process::Child>);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                if let Some(child) = &mut self.0 {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
        let module = module_path!().split_once("::").unwrap().1;
        let test =
            format!("{module}::native_fifo_is_rejected_before_open_with_bounded_child_cleanup");
        let mut child = ChildGuard(Some(
            std::process::Command::new(std::env::current_exe().unwrap())
                .args([test.as_str(), "--exact", "--nocapture", "--test-threads=1"])
                .env(CHILD, &fifo)
                .spawn()
                .unwrap(),
        ));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(status) = child.0.as_mut().unwrap().try_wait().unwrap() {
                child.0.take();
                assert!(status.success(), "FIFO child failed: {status}");
                break;
            }
            if std::time::Instant::now() >= deadline {
                // O Drop sempre mata e recolhe o processo, inclusive em assert/unwind.
                drop(child);
                panic!("FIFO source blocked; child was killed and reaped after 5 seconds");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read(fifo.with_extension("result")).unwrap(),
            b"fifo-rejected;open-attempts=0",
            "child oracle must actually execute, not merely exit with zero tests"
        );
        // O TempDir remove o FIFO privado e as evidências em todo retorno.
    }
    fn font_document(reference: &str) -> Document {
        let mut doc = drawing("font fixture", &project::guid().unwrap());
        let mut style = document::tables::TextStyle::new("WDPFont");
        style.font_file = reference.into();
        doc.text_styles.add(style).unwrap();
        for entity in doc.entities_mut() {
            if let document::EntityType::Text(text) = entity {
                text.style = "WDPFont".into();
            }
        }
        doc
    }
    #[test]
    fn missing_font_warns_retains_authored_reference_and_reaches_host_status() {
        let reference = "not-selected-author-font.ttf";
        let doc = font_document(reference);
        let source = bytes(&doc, "source.dwg");
        let wdp = b"source.dwg\n";
        let mut sources = memory(
            BTreeMap::from([("source.dwg".into(), source.clone())]),
            wdp.len(),
        );
        let prepared = run(prepare_wdp("warning", wdp, &mut sources, None)).unwrap();
        assert!(prepared
            .warnings
            .iter()
            .any(|warning| warning.contains(reference) && warning.contains("source.dwg")));
        let sheet = &prepared.manifest.sheets[0];
        let copied =
            crate::io::load_bytes(&sheet.path, prepared.files[&sheet.path].clone()).unwrap();
        assert_eq!(
            copied.text_styles.get("WDPFont").unwrap().font_file,
            reference
        );
        assert!(prepared.manifest.dependencies.is_empty());
        let input = tempfile::tempdir().unwrap();
        std::fs::write(input.path().join("source.dwg"), &source).unwrap();
        let destination = tempfile::tempdir().unwrap();
        let mut app = OpenCADStudio::new_for_test();
        app.palettes.electrical.project.session = Some(
            run(Repository::new(
                destination
                    .path()
                    .join("project.ocep")
                    .to_string_lossy()
                    .into_owned(),
            )
            .unwrap()
            .create(Manifest::new("Existing".into()).unwrap()))
            .unwrap(),
        );
        let task = app.project_import_wdp_data(wdp.to_vec(), input.path().to_path_buf());
        app.drive_headless_task(task).unwrap();
        assert!(
            app.palettes.electrical.project.error.is_none(),
            "{:?}",
            app.palettes.electrical.project.error
        );
        assert!(
            app.palettes.electrical.project.status.contains(reference),
            "warning must reach the actual host consumer"
        );
        assert_eq!(
            std::fs::read(input.path().join("source.dwg")).unwrap(),
            source
        );
    }
    #[test]
    fn supplied_font_bytes_are_transported_opaquely_and_other_classes_remain_required() {
        let wdp = b"source.dwg\n";
        for ext in ["ttf", "otf", "ttc", "shx"] {
            let reference = format!("author.{ext}");
            let doc = font_document(&reference);
            let font = vec![0xfa, 0xce, 0x04];
            let mut sources = memory(
                BTreeMap::from([
                    ("source.dwg".into(), bytes(&doc, "source.dwg")),
                    (reference.clone(), font.clone()),
                ]),
                wdp.len(),
            );
            let prepared = run(prepare_wdp("opaque transport", wdp, &mut sources, None)).unwrap();
            assert!(!prepared
                .warnings
                .iter()
                .any(|warning| warning.contains(&reference)));
            let target = &prepared.manifest.dependencies[0];
            assert!(target.ends_with(&format!(".{ext}")));
            assert_eq!(prepared.files[target], font);
            assert_eq!(project::hash(&prepared.files[target]), project::hash(&font));
            let sheet = &prepared.manifest.sheets[0];
            let copy =
                crate::io::load_bytes(&sheet.path, prepared.files[&sheet.path].clone()).unwrap();
            assert_eq!(
                resolve(
                    &sheet.path,
                    &copy.text_styles.get("WDPFont").unwrap().font_file
                )
                .unwrap(),
                *target
            );
        }
        let mut unsafe_doc = font_document("../outside.ttf");
        let mut sources = memory(
            BTreeMap::from([("source.dwg".into(), bytes(&unsafe_doc, "source.dwg"))]),
            wdp.len(),
        );
        assert!(run(prepare_wdp("unsafe", wdp, &mut sources, None)).is_err());
        unsafe_doc.text_styles.get_mut("WDPFont").unwrap().font_file = "txt".into();
        unsafe_doc
            .text_styles
            .get_mut("WDPFont")
            .unwrap()
            .big_font_file = "required-bigfont.shx".into();
        let mut sources = memory(
            BTreeMap::from([("source.dwg".into(), bytes(&unsafe_doc, "source.dwg"))]),
            wdp.len(),
        );
        assert!(run(prepare_wdp(
            "big font remains required",
            wdp,
            &mut sources,
            None
        ))
        .is_err());
        let doc = font_document("author.shx");
        let input = tempfile::tempdir().unwrap();
        std::fs::write(input.path().join("source.dwg"), bytes(&doc, "source.dwg")).unwrap();
        std::fs::create_dir(input.path().join("author.shx")).unwrap();
        let mut sources = SourceSet::native_root(input.path(), wdp.len()).unwrap();
        assert!(
            run(prepare_wdp("not a regular font", wdp, &mut sources, None))
                .err()
                .unwrap()
                .contains("not a regular file")
        );
        // O missing_final... existente mantém fatais as falhas obrigatórias de CAD/imagem.
    }
    #[test]
    fn provided_opaque_font_changed_after_capture_is_an_integrity_error() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("author.shx");
        std::fs::write(&source, [1, 2]).unwrap();
        let mut sources = SourceSet::native_root(dir.path(), 0).unwrap();
        assert_eq!(run(sources.read("author.shx")).unwrap(), vec![1, 2]);
        std::fs::write(&source, [3, 4]).unwrap();
        let error = run(sources.verify_captured()).unwrap_err();
        assert!(error.contains("changed") && error.contains("author.shx"));
        std::fs::remove_file(source).unwrap();
        assert!(run(sources.verify_captured())
            .unwrap_err()
            .contains("disappeared"));
    }
}
