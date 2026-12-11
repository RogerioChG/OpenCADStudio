//! Guarda do codec vendorizado (`vendor/acadrust`).
//!
//! Quando o workspace aponta `acadrust` para a cópia local, `build.rs` declara
//! como fonte do codec do hospedeiro o commit do upstream indicado em
//! `vendor/acadrust/OCS_UPSTREAM_SHA256.json`, para que plugins das APIs v4..v13 compilados
//! contra aquele commit continuem carregando. Isso só é honesto enquanto a cópia local
//! mantiver os tipos e as assinaturas do upstream. Estes testes a obrigam a isso:
//!
//! - todo arquivo do upstream está presente, e um que difere do upstream está
//!   listado em `production_changes` com seu SHA-256 do upstream e local (um
//!   hash desatualizado falha, forçando a revisão da nova mudança);
//! - cada mudança listada diz `api_surface_unchanged: true` com uma
//!   justificativa, e a *superfície de itens* do arquivo (o arquivo sem comentários,
//!   sem o conteúdo dos literais e sem o corpo de cada `fn`: itens, campos, variantes,
//!   assinaturas, constantes, visibilidade) tem o mesmo hash registrado para o upstream;
//! - um arquivo que o upstream não tem é um arquivo de teste ou de metadados listado;
//! - a fonte do hospedeiro embutida é a que o lock ou o manifesto indicam.
//!
//! Com `OCS_ACADRUST_UPSTREAM_DIR` apontando para um checkout do commit do
//! upstream, os hashes e superfícies registrados do upstream são recalculados a partir dele.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

const MANIFEST: &str = "OCS_UPSTREAM_SHA256.json";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("Cargo.lock").is_file())
        .expect("Cargo.lock in workspace ancestors")
        .to_path_buf()
}

fn vendor_dir() -> PathBuf {
    workspace_root().join("vendor/acadrust")
}

fn manifest() -> Value {
    let text = std::fs::read_to_string(vendor_dir().join(MANIFEST)).expect("vendor manifest");
    serde_json::from_str(&text).expect("vendor manifest is JSON")
}

/// A linha `source` do pacote `acadrust` no lock, se houver.
fn lock_acadrust_source() -> Option<String> {
    let lock = std::fs::read_to_string(workspace_root().join("Cargo.lock")).unwrap();
    let block = lock
        .split("[[package]]")
        .find(|block| block.lines().any(|line| line.trim() == r#"name = "acadrust""#))
        .expect("acadrust in Cargo.lock");
    block.lines().find_map(|line| {
        line.trim()
            .strip_prefix("source = \"")
            .and_then(|rest| rest.strip_suffix('"'))
            .map(str::to_string)
    })
}

fn files_under(root: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(root).unwrap();
            // Uma compilação local do crate vendorizado não faz parte da cópia.
            if relative == Path::new("target") || relative == Path::new(".git") {
                continue;
            }
            let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
            if kind.is_dir() {
                stack.push(path);
            } else {
                let name = relative.to_str().expect("UTF-8 path").replace('\\', "/");
                files.insert(name);
            }
        }
    }
    files
}

fn file_sha256(path: &Path) -> String {
    hex(&sha256(&std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))))
}

fn surface_sha256(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    hex(&sha256(item_surface(&text).as_bytes()))
}

#[test]
fn vendored_codec_differs_from_upstream_only_where_listed() {
    let vendor = vendor_dir();
    if !vendor.is_dir() {
        assert!(
            lock_acadrust_source().is_some(),
            "no vendored codec and no codec source in Cargo.lock"
        );
        return;
    }
    let manifest = manifest();
    let upstream: BTreeMap<String, String> = manifest["upstream_tracked_files"]
        .as_array()
        .expect("upstream_tracked_files")
        .iter()
        .map(|file| {
            assert_eq!(file["symlink"], false, "{file}");
            (
                file["path"].as_str().unwrap().to_string(),
                file["sha256"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let changes = manifest["production_changes"]
        .as_object()
        .expect("production_changes");
    let tests = manifest["additional_test"].as_object().expect("additional_test");
    let metadata: BTreeSet<&str> = manifest["additional_metadata"]
        .as_array()
        .expect("additional_metadata")
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();

    let mut problems = Vec::new();
    let present = files_under(&vendor);
    for (path, upstream_sha) in &upstream {
        if !present.contains(path) {
            problems.push(format!("{path}: upstream file missing from the vendored copy"));
            continue;
        }
        let local_sha = file_sha256(&vendor.join(path));
        if &local_sha != upstream_sha && !changes.contains_key(path) {
            problems.push(format!(
                "{path}: differs from upstream ({local_sha}) and is not in production_changes"
            ));
        }
    }
    for (path, change) in changes {
        let Some(upstream_sha) = upstream.get(path) else {
            problems.push(format!("{path}: listed change of a file the upstream does not have"));
            continue;
        };
        if change["before_sha256"].as_str() != Some(upstream_sha.as_str()) {
            problems.push(format!("{path}: before_sha256 is not the upstream file's hash"));
        }
        let local_sha = file_sha256(&vendor.join(path));
        if change["after_sha256"].as_str() != Some(local_sha.as_str()) {
            problems.push(format!(
                "{path}: after_sha256 is stale (file is {local_sha}); review the change and record it"
            ));
        }
        if change["api_surface_unchanged"] != true {
            problems.push(format!("{path}: api_surface_unchanged is not true"));
        }
        if change["justification"].as_str().is_none_or(|text| text.trim().is_empty()) {
            problems.push(format!("{path}: no justification"));
        }
        let surface = surface_sha256(&vendor.join(path));
        if change["item_surface_sha256"].as_str() != Some(surface.as_str()) {
            problems.push(format!(
                "{path}: item surface ({surface}) differs from the upstream's recorded one; \
                 a change outside fn bodies can change the types plugins share"
            ));
        }
    }
    for path in &present {
        if upstream.contains_key(path) || metadata.contains(path.as_str()) {
            continue;
        }
        match tests.get(path).and_then(Value::as_str) {
            Some(sha) if sha == file_sha256(&vendor.join(path)) => {}
            Some(_) => problems.push(format!("{path}: additional_test hash is stale")),
            None => problems.push(format!("{path}: not an upstream, test or metadata file")),
        }
    }
    assert!(problems.is_empty(), "vendor/acadrust:\n{}", problems.join("\n"));
}

/// Recalcula o lado registrado do upstream a partir de um checkout do commit
/// do upstream, quando um é fornecido.
#[test]
fn recorded_upstream_side_matches_an_upstream_checkout() {
    let Some(dir) = std::env::var_os("OCS_ACADRUST_UPSTREAM_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let manifest = manifest();
    let mut problems = Vec::new();
    for file in manifest["upstream_tracked_files"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        if file["sha256"].as_str() != Some(file_sha256(&dir.join(path)).as_str()) {
            problems.push(format!("{path}: recorded upstream hash differs from the checkout"));
        }
    }
    for (path, change) in manifest["production_changes"].as_object().unwrap() {
        let surface = surface_sha256(&dir.join(path));
        if change["item_surface_sha256"].as_str() != Some(surface.as_str()) {
            problems.push(format!("{path}: upstream item surface is {surface}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn host_codec_source_is_the_lock_or_the_vendored_upstream() {
    let expected = match lock_acadrust_source() {
        Some(source) => source,
        None => {
            let manifest = manifest();
            let url = manifest["source_url"].as_str().unwrap();
            let rev = manifest["source_rev"].as_str().unwrap();
            format!("git+{url}?rev={rev}#{rev}")
        }
    };
    assert_eq!(
        ocs_plugin_api::version_info::host_acadrust_source(),
        expected
    );
    assert!(ocs_plugin_api::version_info::acadrust_source_hash(&expected).is_some());
}

#[test]
fn item_surface_ignores_bodies_comments_and_layout_only() {
    let upstream = "/// Doc.\npub struct A { pub x: u8, y: [u8; 4] }\n\
        impl A {\n    pub fn get(&self) -> u8 { self.x }\n    fn f(&self, g: fn(u8) -> u8) -> &'static str { \"}\" }\n}\n";
    let body_edit = "pub struct A {\n    pub x: u8,\n    y: [u8; 4],\n}\n\
        impl A {\n    // Comment.\n    pub fn get(&self) -> u8 {\n        let _ = '{';\n        self.x + 0\n    }\n    \
        fn f(&self, g: fn(u8) -> u8) -> &'static str { r#\"{\"# }\n}\n";
    assert_eq!(item_surface(upstream), item_surface(body_edit));
    for changed in [
        upstream.replace("pub x: u8", "pub x: u16"),
        upstream.replace("y: [u8; 4]", "y: [u8; 4], z: u8"),
        upstream.replace("pub fn get(&self) -> u8", "pub fn get(&self) -> u16"),
        upstream.replace("fn f(&self,", "pub fn f(&self,"),
        upstream.replace("pub struct A", "pub(crate) struct A"),
    ] {
        assert_ne!(item_surface(upstream), item_surface(&changed), "{changed}");
    }
}

#[test]
fn sha256_matches_known_vectors() {
    assert_eq!(
        hex(&sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex(&sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        hex(&sha256(&[b'a'; 1000])),
        "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
    );
}

// ── Superfície de itens ─────────────────────────────────────────────────────

fn is_ident(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// O arquivo sem comentários, sem o conteúdo dos literais de string/char e sem os corpos de `fn`,
/// com espaços mantidos só onde separam duas palavras e sem vírgulas finais.
/// Declarações de itens, campos de struct, variantes de enum,
/// visibilidade, assinaturas e constantes ficam, inclusive as privadas, pois um
/// campo privado também muda o layout de um tipo compartilhado.
fn item_surface(source: &str) -> String {
    normalize_space(&drop_fn_bodies(&strip_comments_and_literals(source)))
}

fn strip_comments_and_literals(source: &str) -> Vec<char> {
    let c: Vec<char> = source.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let mut out = Vec::with_capacity(c.len());
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let after_word = i > 0 && is_ident(c[i - 1]);
        if ch == '/' && at(i + 1) == '/' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && at(i + 1) == '*' {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && at(i + 1) == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else if !after_word
            && (ch == 'r' || (ch == 'b' && at(i + 1) == 'r'))
            && {
                let mut j = i + if ch == 'b' { 2 } else { 1 };
                while at(j) == '#' {
                    j += 1;
                }
                at(j) == '"'
            }
        {
            let start = i + if ch == 'b' { 2 } else { 1 };
            let mut j = start;
            while at(j) == '#' {
                j += 1;
            }
            let hashes = j - start;
            j += 1;
            while j < c.len() && !(c[j] == '"' && (1..=hashes).all(|k| at(j + k) == '#')) {
                j += 1;
            }
            out.extend(['"', '"']);
            i = j + 1 + hashes;
        } else if ch == '"' {
            let mut j = i + 1;
            while j < c.len() && c[j] != '"' {
                j += if c[j] == '\\' { 2 } else { 1 };
            }
            out.extend(['"', '"']);
            i = j + 1;
        } else if ch == '\'' && at(i + 1) == '\\' {
            let mut j = i + 3;
            while j < c.len() && c[j] != '\'' {
                j += 1;
            }
            out.extend(['\'', '\'']);
            i = j + 1;
        } else if ch == '\'' && at(i + 2) == '\'' {
            out.extend(['\'', '\'']);
            i += 3;
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

fn drop_fn_bodies(c: &[char]) -> Vec<char> {
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let mut out = Vec::with_capacity(c.len());
    let mut i = 0;
    while i < c.len() {
        let is_item_fn = c[i] == 'f'
            && at(i + 1) == 'n'
            && (i == 0 || !is_ident(c[i - 1]))
            && at(i + 2).is_whitespace()
            && {
                let mut j = i + 2;
                while at(j).is_whitespace() {
                    j += 1;
                }
                at(j).is_alphabetic() || at(j) == '_'
            };
        if !is_item_fn {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let mut j = i;
        let mut depth = 0i32;
        while j < c.len() {
            match c[j] {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '{' | ';' if depth == 0 => break,
                _ => {}
            }
            j += 1;
        }
        out.extend_from_slice(&c[i..j]);
        if at(j) == '{' {
            let mut braces = 0;
            while j < c.len() {
                match c[j] {
                    '{' => braces += 1,
                    '}' => {
                        braces -= 1;
                        if braces == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            out.extend(['{', '}']);
            i = j + 1;
        } else {
            i = j;
        }
    }
    out
}

fn normalize_space(c: &[char]) -> String {
    let mut out = String::with_capacity(c.len());
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() {
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            let joins_words = out.chars().last().is_some_and(is_ident)
                && c.get(i).copied().is_some_and(is_ident);
            if joins_words {
                out.push(' ');
            }
        } else {
            // Uma vírgula final é layout (o rustfmt a acrescenta ou remove).
            if matches!(c[i], '}' | ')' | ']') && out.ends_with(',') {
                out.pop();
            }
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

// ── SHA-256 (FIPS 180-4), para que a guarda não precise de nova dependência ──

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (t, word) in block.chunks_exact(4).enumerate() {
            w[t] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for t in 16..64 {
            let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
            let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
            w[t] = w[t - 16]
                .wrapping_add(s0)
                .wrapping_add(w[t - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for t in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[t])
                .wrapping_add(w[t]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (state, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *state = state.wrapping_add(value);
        }
    }
    let mut digest = [0u8; 32];
    for (bytes, word) in digest.chunks_exact_mut(4).zip(h) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
