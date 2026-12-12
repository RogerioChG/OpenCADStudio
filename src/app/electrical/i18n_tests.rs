//! Anti-regressão do i18n da Elétrica: nenhum texto de interface em inglês
//! pode chegar à tela sem passar pelo catálogo.
//!
//! O teste lê o código-fonte da Elétrica (aba, painel, Gerenciador de
//! projetos, importação de `.wdp`) e das crates do projeto elétrico, separa
//! os literais que parecem frases e exige, para cada um, que:
//! - esteja no catálogo (`locale_catalog.rs`) com tradução pt-BR diferente do
//!   inglês (salvo [`SAME_IN_PT`]); ou
//! - seja só comparado (braço de `match`, `strip_prefix`, `==`…) ou vá para
//!   log/`expect`/`assert`; ou
//! - esteja em [`ALLOWED`], a lista curta e justificada de exceções.
//!
//! Os modelos `format!` das crates do projeto também têm de estar em
//! [`super::messages::TEMPLATES`], senão a tradução não os reconhece.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Literais legítimos fora do catálogo: (texto, motivo).
const ALLOWED: &[(&str, &str)] = &[
    ("Continuous", "nome de tipo de linha gravado no DWG"),
    (
        "Simulated interruption: {phase}",
        "só existe nos testes (cfg(test))",
    ),
    (
        "manifest={}, owner={}, logical={}",
        "contexto técnico (valores) de uma mensagem traduzida",
    ),
    (
        "initial logical project schema",
        "descrição interna de migração do banco",
    ),
    (
        "initial catalog schema",
        "descrição interna de migração do banco",
    ),
    (
        "initial index schema",
        "descrição interna de migração do banco",
    ),
    ("String", "atributo serde (tipo), não é texto de interface"),
    (
        "Electrical",
        "título do módulo; a aba é traduzida por ribbon_module_title pelo id",
    ),
    (
        " (restored from backup)",
        "pedaço de mensagem composta; traduzido pelo modelo \"{} (restored from backup)\"",
    ),
    (
        "; backup kept at {}",
        "pedaço de mensagem composta; traduzido pelo modelo \"backup kept at {}\"",
    ),
];

/// Traduções que são iguais ao inglês de propósito (valor em inglês).
const SAME_IN_PT: &[&str] = &[
    "OK",
    "Tag",
    "Horizontal",
    "Vertical",
    "Motor",
    "Resistor",
    "ITEM",
    "TAGS",
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Os arquivos `.rs` de `dir` (recursivo), sem os arquivos de teste.
fn sources(dir: &str, prefix: &str) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root().join(dir), &mut out);
    out.retain(|p| {
        let name = p.file_name().unwrap().to_string_lossy();
        // `independent_*.rs` entram por include! em project/tests.rs; `*_bench.rs`
        // são medições ignoradas, incluídas por `#[path]` nos testes.
        name.starts_with(prefix)
            && !name.contains("test")
            && !name.contains("bench")
            && !name.starts_with("independent_")
    });
    out.sort();
    out
}

/// O texto sem o módulo de testes do fim do arquivo.
fn production(text: &str) -> &str {
    let mut cut = text.len();
    let mut from = 0;
    while let Some(at) = text[from..].find("#[cfg(test)]") {
        let at = from + at;
        let rest = text[at + "#[cfg(test)]".len()..].trim_start();
        if rest.starts_with("mod ") && rest.split('\n').next().is_some_and(|l| l.contains('{')) {
            cut = at;
            break;
        }
        from = at + 1;
    }
    &text[..cut]
}

struct Literal {
    start: usize,
    end: usize,
    value: String,
}

/// Decodifica o conteúdo de um literal de string comum do Rust.
fn unescape(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('u') => {
                let code: String = chars
                    .by_ref()
                    .skip(1)
                    .take_while(|c| *c != '}')
                    .filter(|c| *c != '_')
                    .collect();
                out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
            }
            Some('\n') => {
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Os literais de string do código (sem comentários, chars e byte strings).
fn literals(text: &str) -> Vec<Literal> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let ident = |k: usize| k > 0 && (b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_');
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            i = text[i..].find('\n').map_or(b.len(), |n| i + n);
        } else if b[i..].starts_with(b"/*") {
            i = text[i..].find("*/").map_or(b.len(), |n| i + n + 2);
        } else if (b[i] == b'r' || b[i..].starts_with(b"br")) && !ident(i) && {
            let s = if b[i] == b'b' { i + 2 } else { i + 1 };
            let h = b[s..].iter().take_while(|c| **c == b'#').count();
            b.get(s + h) == Some(&b'"')
        } {
            let byte = b[i] == b'b';
            let s = if byte { i + 2 } else { i + 1 };
            let h = b[s..].iter().take_while(|c| **c == b'#').count();
            let close = format!("\"{}", "#".repeat(h));
            let body = s + h + 1;
            let end = text[body..].find(&close).map_or(b.len(), |n| body + n);
            if !byte {
                out.push(Literal {
                    start: i,
                    end: end + close.len(),
                    value: text[body..end].to_string(),
                });
            }
            i = end + close.len();
        } else if b[i] == b'"' {
            let byte = i > 0 && b[i - 1] == b'b' && !ident(i - 1);
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            if !byte {
                out.push(Literal {
                    start: i,
                    end: j + 1,
                    value: unescape(&text[i + 1..j]),
                });
            }
            i = j + 1;
        } else if b[i] == b'\'' {
            // 'x', '\n', '\u{..}'; um tempo de vida ('a) não fecha logo.
            let close = if b.get(i + 1) == Some(&b'\\') {
                text[i + 3..].find('\'').map(|n| i + 3 + n)
            } else {
                text[i + 1..]
                    .char_indices()
                    .nth(1)
                    .filter(|(_, c)| *c == '\'')
                    .map(|(n, _)| i + 1 + n)
            };
            i = close.map_or(i + 1, |c| c + 1);
        } else {
            i += 1;
        }
    }
    out
}

/// Parece texto de interface: tem palavra (≥3 letras, com minúscula) e é
/// uma frase ou uma palavra com inicial maiúscula. Os `{valores}` não contam;
/// SQL e listas de colunas também não.
fn is_prose(s: &str) -> bool {
    let mut plain = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let t = plain.trim();
    let word = t
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|w| w.len() >= 3 && w.chars().any(|c| c.is_ascii_lowercase()));
    if !word {
        return false;
    }
    let first = t.split_whitespace().next().unwrap_or("");
    if [
        "SELECT", "INSERT", "UPDATE", "DELETE", "PRAGMA", "CREATE", "DROP", "WITH",
    ]
    .contains(&first)
    {
        return false;
    }
    if t.contains(',')
        && t.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | ',' | ' '))
    {
        return false;
    }
    let mut cs = t.chars();
    t.contains(' ')
        || (cs.next().is_some_and(|c| c.is_ascii_uppercase())
            && cs.next().is_some_and(|c| c.is_ascii_lowercase()))
}

/// O literal só é comparado, ou vai para log/expect/assert.
fn not_shown(text: &str, l: &Literal) -> bool {
    let before = text[..l.start].trim_end();
    let after = text[l.end..]
        .trim_start()
        .trim_start_matches(')')
        .trim_start();
    if after.starts_with("=>") || after.starts_with('|') {
        return true;
    }
    const CALLS: &[&str] = &[
        "strip_prefix(",
        "strip_suffix(",
        "starts_with(",
        "ends_with(",
        "contains(",
        "find(",
        "split_once(",
        "rsplit_once(",
        "eq_ignore_ascii_case(",
        "==",
        "!=",
        ".expect(",
        "panic!(",
        "unreachable!(",
        "debug!(",
        "info!(",
        "warn!(",
        "trace!(",
        "error!(",
        "eprintln!(",
        "println!(",
        "assert!(",
        "assert_eq!(",
        "assert_ne!(",
        "debug_assert!(",
    ];
    CALLS.iter().any(|c| before.ends_with(c))
}

/// Catálogo: texto-fonte -> (grupo, chave).
fn catalog() -> BTreeMap<String, (String, String)> {
    let text =
        std::fs::read_to_string(root().join("crates/ocs_base/src/locale_catalog.rs")).unwrap();
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some(at) = line.find("\" => Some((") else {
            continue;
        };
        let lits = literals(line);
        if lits.len() >= 3 && lits[0].end == at + 1 {
            out.insert(
                lits[0].value.clone(),
                (lits[1].value.clone(), lits[2].value.clone()),
            );
        }
    }
    assert!(out.len() > 3000, "catálogo não lido");
    out
}

/// Arquivo Fluent: (grupo, chave) -> valor.
fn fluent(locale: &str) -> BTreeMap<(String, String), String> {
    let text = std::fs::read_to_string(root().join(format!("locales/{locale}/opencadstudio.ftl")))
        .unwrap();
    let mut out = BTreeMap::new();
    let mut group = String::new();
    for line in text.lines() {
        if let Some((key, value)) = line.strip_prefix("    .").and_then(|l| l.split_once(" = ")) {
            out.insert((group.clone(), key.to_string()), value.to_string());
        } else if let Some(name) = line.strip_suffix(" =") {
            if !name.starts_with(' ') {
                group = name.to_string();
            }
        }
    }
    out
}

#[test]
fn electrical_ui_texts_pass_through_the_catalog() {
    let catalog = catalog();
    let (en, pt) = (fluent("en-US"), fluent("pt-BR"));
    let allowed: BTreeSet<&str> = ALLOWED.iter().map(|(text, _)| *text).collect();
    let templates: BTreeSet<&str> = super::messages::TEMPLATES.iter().copied().collect();

    let mut ui = sources("src/app/electrical", "");
    ui.extend(sources("crates/ocs_ui/src/ui/window", "electrical_"));
    ui.extend(sources("crates/ocs_commands/src/modules/electrical", ""));
    let mut crates = sources("crates/ocs_electrical_project/src", "");
    crates.extend(sources("crates/ocs_electrical_db/src", ""));
    // Os erros de `Settings::set` chegam às Propriedades do projeto como vieram.
    crates.extend(sources("crates/ocs_electrical/src", "settings"));
    assert!(
        ui.len() >= 15 && crates.len() >= 15,
        "arquivos da Elétrica não encontrados"
    );

    let mut failures = Vec::new();
    let mut used = BTreeSet::new();
    let mut checked = 0;
    let same = |key: &(String, String), what: &str, failures: &mut Vec<String>| match (
        en.get(key),
        pt.get(key),
    ) {
        (Some(e), Some(p)) if e == p && !SAME_IN_PT.contains(&e.as_str()) => {
            failures.push(format!(
                "{what}: pt-BR igual ao inglês ({}.{} = {p:?})",
                key.0, key.1
            ))
        }
        (Some(_), Some(_)) => {}
        _ => failures.push(format!(
            "{what}: {}.{} falta em en-US ou pt-BR",
            key.0, key.1
        )),
    };
    for (path, is_crate) in ui
        .iter()
        .map(|p| (p, false))
        .chain(crates.iter().map(|p| (p, true)))
    {
        let full = std::fs::read_to_string(path).unwrap();
        let text = production(&full);
        let lits = literals(text);
        let name = path.strip_prefix(root()).unwrap().display().to_string();
        // `DialogDef::new` deixa "OK"/"Cancel" em inglês: as caixas da Elétrica usam
        // `commands::dialog_def`, que põe os botões no idioma da interface.
        if !is_crate {
            let direct = text.matches("DialogDef::new(").count();
            let allowed = usize::from(text.contains("fn dialog_def("));
            if direct > allowed {
                failures.push(format!("{name}: DialogDef::new direto (use commands::dialog_def)"));
            }
        }
        for (k, l) in lits.iter().enumerate() {
            let at = format!("{name}:{}", text[..l.start].lines().count().max(1));
            // Nome de arquivo sugerido num seletor: nada de palavra fixa em inglês
            // ("restored.ocep"); use o nome do projeto ou um texto do catálogo.
            if !is_crate && text[..l.start].trim_end().ends_with("set_file_name(") {
                let stem = l.value.split('{').next().unwrap_or("").rsplit_once('.').map_or(l.value.as_str(), |(stem, _)| stem);
                if stem.chars().filter(|c| c.is_ascii_alphabetic()).count() >= 3 {
                    failures.push(format!("{at}: nome de arquivo fixo {:?} num seletor", l.value));
                }
            }
            // chamada tr! com grupo e chave literais
            if !is_crate && text[..l.start].trim_end().ends_with("tr!(") {
                if let Some(key) = lits.get(k + 1) {
                    same(&(l.value.clone(), key.value.clone()), &at, &mut failures);
                }
                continue;
            }
            if !is_prose(&l.value) {
                continue;
            }
            checked += 1;
            if allowed.contains(l.value.as_str()) {
                used.insert(l.value.clone());
                continue;
            }
            match catalog.get(&l.value) {
                Some(key) => {
                    same(key, &format!("{at}: {:?}", l.value), &mut failures);
                    if is_crate && l.value.contains('{') && !templates.contains(l.value.as_str()) {
                        failures.push(format!("{at}: {:?} falta em messages::TEMPLATES", l.value));
                    }
                }
                None if not_shown(text, l) => {}
                None => failures.push(format!("{at}: {:?} não está no catálogo", l.value)),
            }
        }
    }
    for (text, _) in ALLOWED {
        if !used.contains(*text) {
            failures.push(format!("exceção sem uso em ALLOWED: {text:?}"));
        }
    }
    assert!(
        checked > 500,
        "poucos textos analisados ({checked}); o leitor de literais quebrou?"
    );
    assert!(
        failures.is_empty(),
        "{} texto(s) da Elétrica sem tradução:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn electrical_i18n_reader_finds_literals_and_prose() {
    let code = "let a = t!(\"Hello world\"); // \"no\"\nlet b = 'x'; let c = r#\"raw \"text\"\"#; match s { \"Arm\" => 1 }";
    let lits = literals(code);
    let values: Vec<&str> = lits.iter().map(|l| l.value.as_str()).collect();
    assert_eq!(values, ["Hello world", "raw \"text\"", "Arm"]);
    assert!(not_shown(code, &lits[2]));
    assert!(
        is_prose("Folder") && is_prose("database not found: {}") && is_prose("message decision")
    );
    assert!(
        !is_prose("AEPROJECT")
            && !is_prose("{path}: {e}")
            && !is_prose("electrical-project:{epoch}")
            && !is_prose("guid, device_guid, kind")
    );
    assert!(!is_prose("SELECT guid FROM part"));
}

/// O texto traduzido em pt-BR de um texto-fonte do catálogo.
fn pt_br(catalog: &BTreeMap<String, (String, String)>, pt: &BTreeMap<(String, String), String>, source: &str) -> Option<String> {
    pt.get(catalog.get(source)?).cloned()
}

/// Descrições do autocompletar de comandos (e das dicas da faixa): vêm do
/// `summary:` das páginas da wiki e são traduzidas por `t!` na tela. Antes, só
/// as da Elétrica estavam no catálogo e as outras apareciam em inglês.
#[test]
fn command_summaries_reach_the_catalog_in_pt_br() {
    let catalog = catalog();
    let pt = fluent("pt-BR");
    let mut entries = Vec::new();
    for dir in ["docs/wiki/commands", "docs/wiki/sysvars"] {
        for entry in std::fs::read_dir(root().join(dir)).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "md") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().to_ascii_uppercase();
            let text = std::fs::read_to_string(&path).unwrap();
            // A mesma leitura do build.rs de ocs_commands.
            if let Some(summary) = text
                .lines()
                .skip(1)
                .take_while(|line| *line != "---")
                .find_map(|line| line.strip_prefix("summary:"))
                .map(|s| s.trim().replace('`', ""))
                .filter(|s| !s.is_empty())
            {
                entries.push((name, summary));
            }
        }
    }
    // Como no build.rs: um nome que é comando e variável fica com um só texto.
    entries.sort();
    entries.dedup_by(|a, b| a.0 == b.0);
    let mut missing = Vec::new();
    let mut count = 0;
    for (name, summary) in entries {
        // As páginas dos comandos AE*/OCM* do fork já foram escritas em pt-BR.
        if catalog.contains_key(&summary) {
            count += 1;
            if pt_br(&catalog, &pt, &summary).is_none_or(|value| value == summary) {
                missing.push(format!("{name}: sem tradução pt-BR"));
            }
        } else if !(name.starts_with("AE") || name.starts_with("OCM")) {
            missing.push(format!("{name}: {summary}"));
        }
    }
    assert!(count > 1000, "só {count} descrições no catálogo");
    assert!(missing.is_empty(), "{} descrição(ões) fora do catálogo:\n{}", missing.len(), missing[..missing.len().min(20)].join("\n"));
}

/// Textos do upstream que apareciam em inglês: os grupos e campos da paleta
/// Propriedades de uma referência de bloco e a linha "automation run: completed".
/// Exige que passem por `t!`/`tf!` e que tenham tradução pt-BR.
#[test]
fn upstream_block_properties_and_automation_texts_are_translated() {
    let catalog = catalog();
    let pt = fluent("pt-BR");
    let insert = std::fs::read_to_string(root().join("crates/ocs_model/src/entities/insert.rs")).unwrap();
    let start = insert.find("pub fn properties(").unwrap();
    let body = &insert[start..start + insert[start..].find("\n}\n").unwrap()];
    for text in ["Geometry", "Misc", "Position X", "Position Y", "Position Z", "Scale X", "Scale Y", "Scale Z", "Name", "Rotation", "Annotative", "Block Unit", "Unit factor"] {
        let literal = format!("\"{text}\"");
        assert!(body.contains(&format!("t!({literal})")), "{text} sem t! nas propriedades do bloco");
        assert_eq!(body.matches(&literal).count(), body.matches(&format!("t!({literal})")).count(), "{text} fora do t! nas propriedades do bloco");
        assert!(pt_br(&catalog, &pt, text).is_some_and(|value| value != text), "{text} sem tradução pt-BR");
    }
    let control = std::fs::read_to_string(root().join("src/app/update/small_dialogs.rs")).unwrap();
    for template in ["automation {op}: {status}", "automation {op}: {code} — {detail}"] {
        assert!(control.contains(&format!("tf!(\"{template}\")")), "{template} sem tf!");
        assert!(pt_br(&catalog, &pt, template).is_some_and(|value| value.starts_with("automação")), "{template} sem tradução");
    }
    assert!(!control.contains("format!(\n                            \"automation"), "mensagem de automação ainda montada com format!");
    for status in ["completed", "cancelled", "waiting_input"] {
        assert!(pt_br(&catalog, &pt, status).is_some_and(|value| value != status), "{status} sem tradução");
    }
}

/// A entrada "Restored project" ficou sem uso depois do merge do núcleo
/// (restaurar um ZIP sugere "<nome> cópia"); ela não pode voltar sozinha.
#[test]
fn unused_restored_project_entry_is_gone() {
    assert!(!catalog().contains_key("Restored project"));
}
