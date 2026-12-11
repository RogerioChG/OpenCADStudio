//! Empacotamento ciente de CAD. O domínio cuida dos instantâneos SQL e do remapeamento de tarefas;
//! esta camada prepara imagens de CAD determinísticas, decodificadas pelo worker, para os callbacks.
use super::*;
use crate::io::transmit;
use document::Document;
use project::{RewriteContext, SheetRenames};

#[cfg(test)]
#[path = "copy_tests.rs"]
mod copy_tests;

pub(super) async fn restore_as_new(repo: project::Repository, bytes: &[u8]) -> Result<Session, String> {
    let name = std::path::Path::new(repo.filename()?).file_stem()
        .and_then(|stem| stem.to_str()).unwrap_or_default().to_owned();
    repo.copy_independent(bytes, name).await
}

fn token(value: &str) -> String {
    let value: String = value
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let value = value.trim_matches([' ', '.']);
    if value.is_empty() {
        "sheet".into()
    } else {
        value.into()
    }
}
/// Uma cópia pode ser restaurada em outro sistema operacional de desktop. Recusa nomes que a
/// guarda de caminho relativo sozinha permite, mas que Windows/Unix não conseguem publicar com segurança.
fn validate_output_path(path: &str) -> Result<(), String> {
    project::manifest::relative(path)?;
    if path.to_lowercase().starts_with("project.ocep/") {
        return Err(crate::t!("Sheet filename conflicts with the portable project manifest").into_owned());
    }
    for part in path.split('/') {
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end_matches(' ')
            .to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(prefix)
                    .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
            });
        if part.len() > 255
            || part.ends_with([' ', '.'])
            || part
                .chars()
                .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
            || reserved
        {
            return Err(crate::tf!(
                "Sheet filename is not portable to desktop filesystems: {path}"
            ).into_owned());
        }
    }
    Ok(())
}
pub(super) fn renamed_paths(session: &Session, pattern: &str) -> Result<SheetRenames, String> {
    let mut renames = SheetRenames::new();
    if pattern.trim().is_empty() {
        return Ok(renames);
    }
    for (index, sheet) in session.manifest.sheets.iter().enumerate() {
        let mut rest = pattern;
        let mut output = String::new();
        while let Some(start) = rest.find('{') {
            output.push_str(&rest[..start]);
            let tail = &rest[start + 1..];
            let end = tail
                .find('}')
                .ok_or(crate::t!("Unclosed sheet filename pattern token").into_owned())?;
            let value = match &tail[..end] {
                "number" => token(&sheet.number),
                "drawing" => token(&sheet.drawing),
                "description" => token(&sheet.description),
                "name" => token(
                    sheet
                        .path
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .rsplit_once('.')
                        .map(|(stem, _)| stem)
                        .unwrap_or("sheet"),
                ),
                "index" => format!("{:03}", index + 1),
                _ => return Err(
                    crate::t!("Unknown sheet filename token; use number, drawing, description, name or index").into_owned(),
                ),
            };
            output.push_str(&value);
            rest = &tail[end + 1..];
        }
        output.push_str(rest);
        if output.contains(['{', '}']) {
            return Err(crate::t!("Invalid sheet filename pattern").into_owned());
        }
        let ext = sheet
            .path
            .rsplit('.')
            .next()
            .unwrap_or("dwg")
            .to_ascii_lowercase();
        let lower = output.to_ascii_lowercase();
        if lower.ends_with(".dwg") || lower.ends_with(".dxf") {
            if !lower.ends_with(&format!(".{ext}")) {
                return Err(crate::t!("Sheet filename pattern cannot change the drawing format").into_owned());
            }
        } else {
            output.push_str(&format!(".{ext}"));
        }
        validate_output_path(&output)?;
        renames.insert(sheet.id.clone(), output);
    }
    let mut next = session.manifest.clone();
    for sheet in &mut next.sheets {
        sheet.path = renames[&sheet.id].clone();
    }
    next.validate()?;
    Ok(renames)
}
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}
fn resolve(session: &Session, owner: &str, reference: &str) -> Option<String> {
    let raw = reference.trim().replace('\\', "/");
    let root = session.repo.root().to_string_lossy().replace('\\', "/");
    let raw =
        if let Some(relative) = raw.strip_prefix(&(root.trim_end_matches('/').to_string() + "/")) {
            relative.to_string()
        } else {
            if raw.starts_with('/') || raw.contains(':') || raw.starts_with("opfs/") {
                return None;
            }
            format!("{}/{}", parent(owner), raw)
        };
    let mut parts = vec![];
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    let path = parts.join("/");
    project::manifest::relative(&path).ok()?;
    Some(path)
}
fn relative(owner: &str, target: &str) -> String {
    let from: Vec<_> = parent(owner).split('/').filter(|p| !p.is_empty()).collect();
    let to: Vec<_> = target.split('/').collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    std::iter::repeat_n("..", from.len() - shared)
        .chain(to[shared..].iter().copied())
        .collect::<Vec<_>>()
        .join("/")
}
fn rewrite(
    session: &Session,
    doc: &mut Document,
    before: &str,
    after: &str,
    targets: &BTreeMap<String, String>,
) {
    for dependency in transmit::direct_dependencies(doc, None) {
        if transmit::built_in_resource(&dependency) {
            continue;
        }
        if let Some(path) = resolve(session, before, &dependency.reference) {
            if let Some(target) = targets.get(&path.to_ascii_lowercase()) {
                transmit::rewrite_reference(doc, &dependency, &relative(after, target));
            }
        }
    }
}
struct Image {
    sheet: db::Guid,
    path: String,
    hash: String,
    doc: Document,
}

/// Acompanha o reconhecimento sem perdas de Update do domínio. Um payload futuro pode ter
/// campos conhecidos contendo bytes que não são imagens de CAD: não decodifique
/// nem descarte em silêncio esses campos ao preservar a tarefa dele como opaca.
fn known_update(session: &Session, task: &db::PendingTask) -> Option<project::updates::Update> {
    let update: project::updates::Update = serde_json::from_str(&task.payload).ok()?;
    if serde_json::to_value(&update).ok()?
        != serde_json::from_str::<serde_json::Value>(&task.payload).ok()?
    {
        return None;
    }
    if task.state == db::TaskState::Done
        && update.files.iter().any(|file| {
            !session
                .manifest
                .sheets
                .iter()
                .any(|sheet| sheet.id == file.sheet && sheet.path == file.path)
        })
    {
        return None;
    }
    Some(update)
}
/// Os avisos de uma captura como o usuário deve vê-los. As linhas técnicas de
/// "tarefa opaca" (uma por tarefa, com GUID) viram um resumo só; o detalhe fica
/// no log e no relatório `reports/` dentro do pacote.
pub(super) fn user_warnings(warnings: &[String]) -> Vec<String> {
    // O modelo traduzido, com marcadores no lugar dos valores, separa o texto fixo.
    let marker = '\u{1}';
    let model = crate::tf!("Opaque project task {} ({}) preserved; CAD links in its payload could not be verified", marker, marker).into_owned();
    let fixed: Vec<&str> = model.split(marker).collect();
    let opaque = |w: &String| fixed.len() == 3 && w.starts_with(fixed[0]) && w.ends_with(fixed[2]) && w.contains(fixed[1]);
    let count = warnings.iter().filter(|w| opaque(w)).count();
    let mut out: Vec<String> = warnings.iter().filter(|w| !opaque(w)).cloned().collect();
    if count > 0 {
        out.push(crate::t!("%{count} recorded project operation(s) were kept in the package unchanged; their drawing links could not be checked. No action is needed; the details are in the log.", count = count).into_owned());
    }
    out
}

pub(super) async fn capture(
    session: &Session,
    pattern: &str,
) -> Result<(Vec<u8>, Vec<String>), String> {
    let renames = renamed_paths(session, pattern)?;
    let mut targets: BTreeMap<String, String> = session
        .manifest
        .sheets
        .iter()
        .map(|s| {
            (
                s.path.to_ascii_lowercase(),
                renames
                    .get(&s.id)
                    .cloned()
                    .unwrap_or_else(|| s.path.clone()),
            )
        })
        .chain(
            session
                .manifest
                .dependencies
                .iter()
                .map(|p| (p.to_ascii_lowercase(), p.clone())),
        )
        .collect();
    let tasks: Vec<db::PendingTask> = serde_json::from_value(
        session
            .repo
            .logical(&session.manifest, json!({"op":"tasks"}))
            .await?,
    )
    .map_err(|e| e.to_string())?;
    let mut inputs = vec![];
    let mut warnings = std::collections::BTreeSet::new();
    for sheet in &session.manifest.sheets {
        inputs.push((
            sheet.id.clone(),
            sheet.path.clone(),
            session.repo.read(&sheet.path).await?,
        ));
    }
    for task in tasks {
        if let Some(update) = known_update(session, &task) {
            for file in update.files {
                if session
                    .manifest
                    .sheets
                    .iter()
                    .any(|s| s.id == file.sheet && s.path == file.path)
                {
                    inputs.push((file.sheet.clone(), file.path.clone(), file.before));
                    inputs.push((file.sheet, file.path, file.after));
                }
            }
        } else {
            // O detalhe técnico vai para o relatório do pacote e para o log; a tela
            // recebe só o resumo (ver `user_warnings`).
            let detail = crate::tf!("Opaque project task {} ({}) preserved; CAD links in its payload could not be verified", task.op_id, task.kind).into_owned();
            log::info!("{detail}");
            warnings.insert(detail);
        }
    }
    let mut images = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut pending = vec![];
    for (sheet, path, bytes) in inputs {
        let hash = project::hash(&bytes);
        if seen.insert((sheet.clone(), hash.clone())) {
            let doc = drawings::parse(&path, bytes).await?;
            pending.push((path.clone(), doc.clone()));
            images.push(Image {
                sheet,
                path,
                hash,
                doc,
            });
        }
    }
    let mut declared = BTreeMap::new();
    for path in &session.manifest.dependencies {
        let bytes = session
            .repo
            .read(path)
            .await
            .map_err(|e| crate::tf!("Declared project dependency unavailable: {path}: {e}").into_owned())?;
        if bytes.starts_with(b"SQLite format 3\0") {
            return Err(
                crate::t!("SQLite dependencies must be declared as project catalogs for consistent capture").into_owned(),
            );
        }
        if path.to_ascii_lowercase().ends_with(".dwg")
            || path.to_ascii_lowercase().ends_with(".dxf")
        {
            pending.push((
                path.clone(),
                drawings::parse(path, bytes.clone())
                    .await
                    .map_err(|e| crate::tf!("Invalid project CAD dependency {path}: {e}").into_owned())?,
            ));
        }
        declared.insert(path.clone(), bytes);
    }
    let mut extras = BTreeMap::<String, Vec<u8>>::new();
    let protected: std::collections::HashSet<_> = std::iter::once(&session.manifest.logical)
        .chain(std::iter::once(&session.manifest.index))
        .chain(
            session
                .manifest
                .catalogs
                .iter()
                .filter(|c| !c.external)
                .map(|c| &c.path),
        )
        .map(|p| p.to_ascii_lowercase())
        .collect();
    let mut cursor = 0;
    while cursor < pending.len() {
        if pending.len() > 256 {
            return Err(crate::t!("Project has too many nested CAD dependency images").into_owned());
        }
        let (owner, doc) = &pending[cursor];
        let mut nested = vec![];
        for dependency in transmit::direct_dependencies(doc, None) {
            if transmit::built_in_resource(&dependency) {
                continue;
            }
            let Some(path) = resolve(session, owner, &dependency.reference) else {
                warnings.insert(crate::tf!(
                    "External dependency not included: {}",
                    dependency.reference
                ).into_owned());
                continue;
            };
            let lower = path.to_ascii_lowercase();
            if protected.contains(&lower)
                || lower.ends_with(".db")
                || lower.ends_with(".bak")
                || lower.ends_with(".ocep")
            {
                return Err(crate::tf!(
                    "CAD reference targets a protected project database or manifest: {path}"
                ).into_owned());
            }
            if targets.contains_key(&lower) {
                continue;
            }
            if !session.repo.exists(&path).await? {
                warnings.insert(crate::tf!(
                    "Project dependency unavailable ({owner} -> {path}): {}",
                    dependency.reference
                ).into_owned());
                continue;
            }
            if std::fs::metadata(session.repo.root().join(&path))
                .map_err(|e| e.to_string())?
                .len()
                > project::package::MAX_PACKAGE as u64
            {
                return Err(crate::tf!(
                    "Project dependency exceeds the package limit: {path}"
                ).into_owned());
            }
            let bytes = session.repo.read(&path).await?;
            if extras
                .values()
                .map(Vec::len)
                .sum::<usize>()
                .saturating_add(bytes.len())
                > project::package::MAX_PACKAGE
            {
                return Err(crate::t!("Project dependencies exceed the package limit").into_owned());
            }
            if bytes.starts_with(b"SQLite format 3\0") {
                return Err(crate::t!("SQLite dependencies must be declared as project catalogs for consistent capture").into_owned());
            }
            if lower.ends_with(".dwg") || lower.ends_with(".dxf") {
                nested.push((
                    path.clone(),
                    drawings::parse(&path, bytes.clone())
                        .await
                        .map_err(|e| crate::tf!("Invalid project CAD dependency {path}: {e}").into_owned())?,
                ));
            }
            targets.insert(lower, path.clone());
            extras.insert(path, bytes);
        }
        pending.extend(nested);
        cursor += 1;
    }
    for catalog in session.manifest.catalogs.iter().filter(|c| c.external) {
        warnings.insert(crate::tf!(
            "External catalog is referenced but is not included: {}",
            catalog.path
        ).into_owned());
    }
    let mut rewritten = BTreeMap::new();
    for mut image in images {
        let after = renames
            .get(&image.sheet)
            .map(String::as_str)
            .unwrap_or(&image.path);
        rewrite(session, &mut image.doc, &image.path, after, &targets);
        let bytes =
            ocs_save::serialize_document(&image.doc, after.rsplit('.').next().unwrap_or("dwg"))?;
        rewritten.insert((image.sheet, image.hash), bytes);
    }
    let bytes=session.package_with_cad_rewrite(&renames,|context:&RewriteContext,input:&[u8],_|rewritten.get(&(context.sheet.clone(),project::hash(input))).cloned().ok_or_else(||crate::t!("Project drawing or task changed during CAD capture; retry from the current revision").into_owned())).await?;
    let mut files = project::package::decode(&bytes)?;
    let mut manifest = project::Manifest::parse(&files["project.ocep"])?;
    for (path, original) in declared {
        if files.get(&path) != Some(&original) {
            return Err(crate::tf!(
                "Declared dependency changed during CAD capture: {path}"
            ).into_owned());
        }
        if let Some((_, source)) = pending.iter().find(|(name, _)| *name == path) {
            let mut doc = source.clone();
            rewrite(session, &mut doc, &path, &path, &targets);
            files.insert(
                path.clone(),
                ocs_save::serialize_document(&doc, path.rsplit('.').next().unwrap_or("dwg"))?,
            );
        }
    }
    for (path, input) in extras {
        if session.repo.read(&path).await? != input {
            return Err(crate::tf!("Project dependency changed during capture: {path}").into_owned());
        }
        let output = if let Some((_, source)) = pending.iter().find(|(name, _)| *name == path) {
            let mut doc = source.clone();
            rewrite(session, &mut doc, &path, &path, &targets);
            ocs_save::serialize_document(&doc, path.rsplit('.').next().unwrap_or("dwg"))?
        } else {
            input
        };
        if files.insert(path.clone(), output).is_some() {
            return Err(crate::tf!("Project dependency collision: {path}").into_owned());
        }
        manifest.dependencies.push(path);
    }
    if !warnings.is_empty() {
        let path = loop {
            let path = format!("reports/dependencies-{}.txt", project::guid()?);
            if !files.keys().any(|key| key.eq_ignore_ascii_case(&path)) {
                break path;
            }
        };
        files.insert(
            path.clone(),
            warnings
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
                .into_bytes(),
        );
        manifest.dependencies.push(path);
    }
    manifest.validate()?;
    files.insert("project.ocep".into(), manifest.bytes()?);
    let bytes = project::package::encode(&files)?;
    project::package::decode(&bytes)?;
    Ok((bytes, warnings.into_iter().collect()))
}

#[cfg(test)]
mod user_warning_tests {
    #[test]
    fn opaque_task_lines_become_one_summary() {
        let opaque = |id: &str| crate::tf!("Opaque project task {} ({}) preserved; CAD links in its payload could not be verified", id, "manifest").into_owned();
        let shown = super::user_warnings(&[opaque("g-1"), "Font resource not provided: a.shx".into(), opaque("g-2")]);
        assert_eq!(shown.len(), 2, "{shown:?}");
        assert_eq!(shown[0], "Font resource not provided: a.shx");
        assert!(shown[1].starts_with("2 recorded project operation(s)"), "{shown:?}");
        assert!(!shown.iter().any(|w| w.contains("g-1") || w.contains("Opaque")));
        assert!(super::user_warnings(&[]).is_empty());
    }
}
