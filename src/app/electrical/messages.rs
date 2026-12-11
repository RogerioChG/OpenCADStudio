//! Tradução, na hora de mostrar, das mensagens que as crates do projeto
//! elétrico (`ocs_electrical_project`, `ocs_electrical_db`) devolvem em
//! inglês. Essas crates não dependem do i18n; o texto delas chega pronto
//! (`String`) e é traduzido aqui antes de ir para o painel ou a linha de
//! comando.
//!
//! Cada linha passa por: busca exata no catálogo; um dos [`TEMPLATES`]
//! (os valores — caminhos, GUIDs, códigos — continuam como vieram, e os que
//! também são mensagens são traduzidos de novo); ou a divisão em partes
//! separadas por "; ". O que não for reconhecido aparece como veio.

/// Os modelos `format!` das crates do projeto, como estão no catálogo. O teste
/// `electrical_ui_texts_pass_through_the_catalog` confere que todo modelo com
/// valores dessas crates está aqui.
pub(crate) const TEMPLATES: &[&str] = &[
    // ocs_electrical_db
    "database not found: {}",
    "database already exists: {}",
    "expected a {expected} database, found a {found} database",
    "expected a {expected} database, found a file of another application",
    "database is damaged: {message}",
    "{kind} database schema version {found} is newer than the supported version {supported}",
    "index belongs to project {found}, expected {expected}",
    "{kind} database migration {from} -> {to} failed: {message}",
    "{} (restored from backup)",
    "backup kept at {}",
    "{what} not found: {key}",
    "database {} requires recovery from {}: {message}",
    "conflict: {message}",
    "invalid value: {message}",
    "invalid GUID: {text:?}",
    "I/O error: {error}",
    "storage backend error: {message}",
    "unknown snapshot format {:?}",
    "device {guid} still has function {}",
    "device {guid} still has function {function}",
    "function {} names missing device {device}",
    "part {} duplicates {other} ({} / {} / {:?})",
    "object {} is already indexed on sheet {}",
    "object {} is already indexed on sheet {other}",
    "{} parts assigned, at most {MAX_PARTS_PER_DEVICE} allowed",
    "part {} has quantity 0",
    "object {} names sheet {} inside the build of sheet {}",
    "object {} appears twice",
    "sheet {} appears twice",
    "object {} is indexed on more than one sheet",
    "device {device} names main function {function}, which does not exist or belongs to another device; elect another main function in the same batch",
    "catalog revision is negative: {revision}",
    "part count out of range: {count}",
    "sheet count out of range: {sheet_count}",
    "path is not valid UTF-8: {}",
    "{} is empty",
    "step to version {} ended the migration transaction",
    "step to version {}: {error}",
    "{violations} foreign-key violations after migration",
    "backup {} failed verification ({check}, version {found})",
    "unexpected value {text:?}",
    // ocs_electrical_project
    "{error}; recovery ZIP retained at {archive_path}; project files were not deliberately removed",
    "Project manifest removed. Recovery ZIP: {archive_path}. Drawings, permanent SQLite databases, catalogs and dependencies were retained in place; external files were not touched.",
    "{}; private capture cleanup failed for {name}: {cleanup}",
    "Capture source identity mismatch: {path}",
    "Pending task {} ({}) has an unknown payload; sheet rename cannot remap it",
    "Pending task {} has unknown Update fields; cannot rename safely",
    "Task {} contains nested task effects which cannot be renamed",
    "Task {} refers to an unknown sheet/path",
    "Task {} repeats a sheet",
    "Project source changed during capture: {path}",
    "Project database changed during capture: {path}",
    "Project source set must exactly match sheets and dependencies; missing {:?}; extra {:?}",
    "SQLite source cannot be published as an ordinary project file: {path}",
    "Project publication requires explicit recovery; no automatic rollback: {context}; manifest_published={manifest_published}; completed/retained={completed:?}; attempted (verify whether retained)={attempted}; {error}",
    "Unsafe project-relative path: {path}",
    "Unsupported project version {}",
    "Required package file is missing: {path}",
    "Removal requires a valid project manifest: {e}",
    "File already exists: {}",
    "Database request: {e}",
    "{e}; permanent database retained: {}",
    "Project requires recovery; permanent data was not recreated: {e}",
    "Permanent project data was preserved; derived index could not be invalidated on reopen: {e}",
    "Project is in use: {e}",
    "derived index invalidation failed: {error}",
    "refreshing its tasks failed: {error}",
    // `format!("{}: {}", cabeçalho, falhas)` de `Session::apply`.
    "Permanent project change committed (no rollback): {}",
    "Project task refresh failed: {}",
    "Project update task not found: {e}",
    "Invalid project update: {e}",
    "{} changed since the operation; task and drawing were preserved",
    "Unsupported WDP entry: {line}",
    "Project source exceeds remaining byte budget: {path}",
    "Project destination already exists: {path}",
    // ocs_electrical (`Settings::set`), mostradas pelas Propriedades do projeto
    "{key}: a positive number is expected, got '{v}'",
    "{key}: a whole number is expected, got '{v}'",
    "{key}: IEC or JIC",
    "{key}: R (line reference) or S (sequential)",
    "{key}: the format must contain %N",
    "{key}: ABOVE, INLINE or BELOW",
    "unknown setting '{other}'",
    // ocs_io (desenho modelo de uma folha nova)
    "Unsupported file format: .{ext}",
];

/// Profundidade máxima das mensagens dentro de mensagens.
const DEPTH: usize = 4;

/// A mensagem `text` no idioma ativo (linha a linha).
pub(crate) fn localize(text: &str) -> String {
    text.split('\n')
        .map(|line| line_at(line, DEPTH))
        .collect::<Vec<_>>()
        .join("\n")
}

fn line_at(line: &str, depth: usize) -> String {
    if depth == 0 || line.trim().is_empty() {
        return line.to_string();
    }
    let exact = crate::t!(line);
    if exact != line {
        return exact.into_owned();
    }
    // Os modelos com mais texto fixo primeiro: o mais específico vence.
    let mut templates: Vec<&str> = TEMPLATES.to_vec();
    templates.sort_by_key(|t| std::cmp::Reverse(fixed_len(t)));
    for template in templates {
        let Some(values) = values(template, line) else {
            continue;
        };
        let translated = crate::t!(template);
        if !translated.contains("__ocs_fmt_") {
            continue;
        }
        let mut out = translated.into_owned();
        for (index, value) in values.iter().enumerate() {
            out = out.replace(&format!("__ocs_fmt_{index}__"), &line_at(value, depth - 1));
        }
        return out;
    }
    if line.contains("; ") {
        let parts: Vec<String> = line
            .split("; ")
            .map(|part| line_at(part, depth - 1))
            .collect();
        return parts.join("; ");
    }
    line.to_string()
}

/// Quantos caracteres fixos (fora dos `{}`) o modelo tem.
fn fixed_len(template: &str) -> usize {
    pieces(template)
        .map(|p| p.iter().map(String::len).sum())
        .unwrap_or(0)
}

/// Os trechos fixos do modelo, entre os valores (`{}`, `{nome}`, `{:?}`).
fn pieces(template: &str) -> Option<Vec<String>> {
    let mut out = vec![String::new()];
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        match (ch, chars.peek().copied()) {
            ('{', Some('{')) | ('}', Some('}')) => {
                chars.next();
                out.last_mut()?.push(ch);
            }
            ('{', _) => {
                chars.by_ref().find(|c| *c == '}')?;
                out.push(String::new());
            }
            ('}', _) => return None,
            _ => out.last_mut()?.push(ch),
        }
    }
    Some(out)
}

/// Os valores que `template` pôs em `text`, se `text` saiu dele.
fn values(template: &str, text: &str) -> Option<Vec<String>> {
    let pieces = pieces(template)?;
    if pieces.len() < 2 {
        return None;
    }
    let mut rest = text.strip_prefix(pieces[0].as_str())?;
    let mut out = Vec::with_capacity(pieces.len() - 1);
    for (index, piece) in pieces.iter().enumerate().skip(1) {
        if index + 1 == pieces.len() {
            // O último trecho fecha a linha.
            out.push(rest.strip_suffix(piece.as_str())?.to_string());
            rest = "";
        } else {
            let at = rest.find(piece.as_str())?;
            out.push(rest[..at].to_string());
            rest = &rest[at + piece.len()..];
        }
    }
    rest.is_empty().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_follow_the_template() {
        assert_eq!(
            values(
                "Project is in use: {e}",
                "Project is in use: busy; try later"
            )
            .unwrap(),
            ["busy; try later"]
        );
        assert_eq!(
            values(
                "{e}; permanent database retained: {}",
                "boom; permanent database retained: a/b.db"
            )
            .unwrap(),
            ["boom", "a/b.db"]
        );
        assert!(values("Project is in use: {e}", "Project is idle").is_none());
        assert!(values("{} is empty", "x is not empty").is_none());
    }

    #[test]
    fn unknown_text_is_shown_as_it_came() {
        assert_eq!(
            localize("pasta/ação.dwg: Permission denied (os error 13)"),
            "pasta/ação.dwg: Permission denied (os error 13)"
        );
    }

    #[test]
    fn every_template_is_in_the_catalog() {
        for template in TEMPLATES {
            assert!(
                crate::t!(*template).contains("__ocs_fmt_"),
                "{template} has no catalog entry"
            );
        }
    }
}
