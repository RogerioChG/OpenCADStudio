//! Relatórios (AEREPORTS): cada um é um cabeçalho e linhas, gravados como CSV ou
//! desenhados como tabela pelo hospedeiro.

use crate::model::{Network, Schematic};
use crate::symbols::Role;

/// Os tipos de relatório.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    BillOfMaterials,
    Component,
    WireFromTo,
    Terminal,
    MissingCatalog,
}

impl ReportKind {
    pub const ALL: [ReportKind; 5] = [ReportKind::BillOfMaterials, ReportKind::Component, ReportKind::WireFromTo, ReportKind::Terminal, ReportKind::MissingCatalog];

    pub fn key(self) -> &'static str {
        match self {
            ReportKind::BillOfMaterials => "BOM",
            ReportKind::Component => "COMPONENT",
            ReportKind::WireFromTo => "WIREFROMTO",
            ReportKind::Terminal => "TERMINAL",
            ReportKind::MissingCatalog => "MISSINGCATALOG",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ReportKind::BillOfMaterials => "Bill of Materials",
            ReportKind::Component => "Component Report",
            ReportKind::WireFromTo => "Wire From/To Report",
            ReportKind::Terminal => "Terminal Plan Report",
            ReportKind::MissingCatalog => "Missing Catalog Data",
        }
    }

    pub fn parse(s: &str) -> Option<ReportKind> {
        let u = s.trim().to_ascii_uppercase();
        ReportKind::ALL.into_iter().find(|k| k.key() == u || (u == "WIRES" && *k == ReportKind::WireFromTo) || (u == "COMPONENTS" && *k == ReportKind::Component) || (u == "TERMINALS" && *k == ReportKind::Terminal))
    }
}

/// Um relatório: títulos das colunas e linhas.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub kind: ReportKind,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

fn dash(s: &str) -> String {
    if s.trim().is_empty() {
        "-".into()
    } else {
        s.to_string()
    }
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Chave de ordenação que põe `K2` antes de `K10`.
fn natural(s: &str) -> (String, u64, String) {
    let alpha: String = s.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let rest = &s[alpha.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let tail = rest[digits.len()..].to_string();
    (alpha, digits.parse().unwrap_or(0), tail)
}

impl Report {
    pub fn build(kind: ReportKind, s: &Schematic) -> Report {
        match kind {
            ReportKind::BillOfMaterials => bom(s),
            ReportKind::Component => components(s),
            ReportKind::WireFromTo => wires(s, &s.networks()),
            ReportKind::Terminal => terminals(s, &s.networks()),
            ReportKind::MissingCatalog => missing(s),
        }
    }

    /// Usa as redes já calculadas pelo índice vivo do aplicativo.
    pub fn build_with_networks(kind: ReportKind, s: &Schematic, networks: &[Network]) -> Report {
        match kind {
            ReportKind::WireFromTo => wires(s, networks),
            ReportKind::Terminal => terminals(s, networks),
            _ => Self::build(kind, s),
        }
    }

    /// O relatório como CSV (aspas conforme RFC 4180).
    pub fn to_csv(&self) -> String {
        let q = |f: &String| {
            if f.contains([',', '"', '\n']) {
                format!("\"{}\"", f.replace('"', "\"\""))
            } else {
                f.clone()
            }
        };
        let mut out = String::new();
        for row in std::iter::once(&self.header).chain(self.rows.iter()) {
            out.push_str(&row.iter().map(q).collect::<Vec<_>>().join(","));
            out.push_str("\r\n");
        }
        out
    }

    /// O CSV para gravar em arquivo: UTF-8 com BOM, para que as planilhas
    /// (Excel, LibreOffice Calc) reconheçam a codificação e mostrem os acentos.
    pub fn to_csv_file(&self) -> String {
        format!("\u{FEFF}{}", self.to_csv())
    }

    /// O relatório como texto alinhado para a linha de comando.
    pub fn to_text(&self) -> String {
        let cols = self.header.len();
        let mut w = vec![0usize; cols];
        for row in std::iter::once(&self.header).chain(self.rows.iter()) {
            for (i, f) in row.iter().enumerate().take(cols) {
                w[i] = w[i].max(f.chars().count());
            }
        }
        let line = |row: &Vec<String>| row.iter().enumerate().map(|(i, f)| format!("{f:<width$}", width = w[i])).collect::<Vec<_>>().join("  ").trim_end().to_string();
        let mut out = format!("{}\n{}\n", self.kind.title(), line(&self.header));
        for r in &self.rows {
            out.push_str(&line(r));
            out.push('\n');
        }
        out
    }
}

fn bom(s: &Schematic) -> Report {
    // Uma linha de pedido por (fabricante, catálogo); peças sem nenhum dos dois são
    // agrupadas pelo símbolo para ainda aparecerem.
    let mut lines: Vec<(String, String, String, Vec<String>, String)> = Vec::new();
    for c in s.components.iter().filter(|c| c.role == Role::Parent) {
        let key_cat = if c.mfg.is_empty() && c.cat.is_empty() { format!("({})", c.symbol) } else { c.cat.clone() };
        match lines.iter_mut().find(|l| l.0 == c.mfg && l.1 == key_cat) {
            Some(l) => l.3.push(c.tag.clone()),
            None => lines.push((c.mfg.clone(), key_cat, c.desc[0].clone(), vec![c.tag.clone()], c.symbol.clone())),
        }
    }
    lines.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut n = 0;
    let rows = lines
        .into_iter()
        .map(|(mfg, cat, desc, mut tags, _)| {
            n += 1;
            tags.sort_by_key(|t| natural(t));
            vec![n.to_string(), tags.len().to_string(), dash(&mfg), dash(&cat), dash(&desc), tags.join(", ")]
        })
        .collect();
    Report { kind: ReportKind::BillOfMaterials, header: strs(&["ITEM", "QTY", "MFG", "CATALOG", "DESCRIPTION", "TAGS"]), rows }
}

fn components(s: &Schematic) -> Report {
    let mut rows: Vec<Vec<String>> = s
        .components
        .iter()
        .filter(|c| !c.is_terminal())
        .map(|c| {
            vec![
                dash(&c.tag),
                c.symbol.clone(),
                match c.role {
                    Role::Parent => "Parent".into(),
                    Role::Child => "Child".into(),
                },
                s.component_ref(c).map(|r| r.to_string()).unwrap_or_else(|| "-".into()),
                dash(&c.desc[0]),
                dash(&c.mfg),
                dash(&c.cat),
                dash(&c.inst),
                dash(&c.loc),
                dash(&c.xref),
            ]
        })
        .collect();
    rows.sort_by(|a, b| natural(&a[0]).cmp(&natural(&b[0])).then(a[3].cmp(&b[3])));
    Report { kind: ReportKind::Component, header: strs(&["TAG", "SYMBOL", "TYPE", "REF", "DESC1", "MFG", "CATALOG", "INST", "LOC", "XREF"]), rows }
}

fn wires(s: &Schematic, nets: &[Network]) -> Report {
    let numbers = s.current_wire_numbers(nets);
    let mut rows = Vec::new();
    for (k, net) in nets.iter().enumerate() {
        let names = net_ends(s, net);
        let number = numbers[k].clone().unwrap_or_default();
        let layer = net.wires.first().map(|w| s.wires[*w].layer.clone()).unwrap_or_default();
        // Uma cadeia de ligações: cada par consecutivo de pontas é um fio.
        if names.len() < 2 {
            rows.push(vec![dash(&number), names.first().cloned().unwrap_or_else(|| "-".into()), "-".into(), layer]);
            continue;
        }
        for pair in names.windows(2) {
            rows.push(vec![dash(&number), pair[0].clone(), pair[1].clone(), layer.clone()]);
        }
    }
    rows.sort_by(|a, b| natural(&a[0]).cmp(&natural(&b[0])));
    Report { kind: ReportKind::WireFromTo, header: strs(&["WIRENO", "FROM", "TO", "WIRE LAYER"]), rows }
}

/// As pontas de componente de uma rede, da esquerda para a direita e depois de cima para baixo.
fn net_ends(s: &Schematic, net: &Network) -> Vec<String> {
    let mut ends: Vec<(f64, f64, String)> = net
        .pins
        .iter()
        .map(|(c, p)| {
            let comp = &s.components[*c];
            let at = comp.pins[*p];
            (at.x, -at.y, comp.pin_name(*p))
        })
        .collect();
    ends.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    ends.dedup_by(|a, b| a.2 == b.2);
    ends.into_iter().map(|e| e.2).collect()
}

fn terminals(s: &Schematic, nets: &[Network]) -> Report {
    let numbers = s.current_wire_numbers(nets);
    let mut rows = Vec::new();
    for (ci, c) in s.components.iter().enumerate().filter(|(_, c)| c.is_terminal()) {
        let wire_of = |pin: usize| nets.iter().position(|n| n.pins.contains(&(ci, pin)));
        let net = wire_of(0).or_else(|| wire_of(1));
        let others: Vec<String> = net
            .map(|k| net_ends(s, &nets[k]).into_iter().filter(|n| *n != c.pin_name(0)).collect())
            .unwrap_or_default();
        rows.push(vec![
            dash(&c.strip),
            dash(c.pin_numbers.first().map(String::as_str).unwrap_or("")),
            dash(&c.tag),
            net.and_then(|k| numbers[k].clone()).unwrap_or_else(|| "-".into()),
            if others.is_empty() { "-".into() } else { others.join(", ") },
        ]);
    }
    rows.sort_by(|a, b| a[0].cmp(&b[0]).then(natural(&a[1]).cmp(&natural(&b[1]))));
    Report { kind: ReportKind::Terminal, header: strs(&["STRIP", "TERMINAL", "TAG", "WIRENO", "CONNECTS TO"]), rows }
}

fn missing(s: &Schematic) -> Report {
    let mut rows: Vec<Vec<String>> = s
        .components
        .iter()
        .filter(|c| c.role == Role::Parent && (c.mfg.trim().is_empty() || c.cat.trim().is_empty()))
        .map(|c| vec![dash(&c.tag), c.symbol.clone(), dash(&c.mfg), dash(&c.cat), dash(&c.desc[0])])
        .collect();
    rows.sort_by(|a, b| natural(&a[0]).cmp(&natural(&b[0])));
    Report { kind: ReportKind::MissingCatalog, header: strs(&["TAG", "SYMBOL", "MFG", "CATALOG", "DESC1"]), rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["K10", "K2", "K1A", "K1"];
        v.sort_by_key(|s| natural(s));
        assert_eq!(v, vec!["K1", "K1A", "K2", "K10"]);
    }

    #[test]
    fn csv_quotes() {
        let r = Report { kind: ReportKind::Component, header: strs(&["A", "B"]), rows: vec![strs(&["x,y", "say \"hi\""])] };
        assert_eq!(r.to_csv(), "A,B\r\n\"x,y\",\"say \"\"hi\"\"\"\r\n");
    }

    #[test]
    fn csv_keeps_english_header_and_utf8_accents_without_bom() {
        // O cabeçalho fica em inglês (formato de troca do AutoCAD Electrical); os dados
        // saem em UTF-8 como estão. O código não grava BOM.
        let r = Report { kind: ReportKind::WireFromTo, header: strs(&["WIRENO", "FROM", "TO", "WIRE LAYER"]), rows: vec![strs(&["101", "Botoeira ação", "Relé", "FIOS"])] };
        let csv = r.to_csv();
        assert!(csv.starts_with("WIRENO,FROM,TO,WIRE LAYER\r\n"));
        assert!(csv.contains("101,Botoeira ação,Relé,FIOS"));
        assert!(!csv.as_bytes().starts_with(b"\xEF\xBB\xBF"));
    }

    #[test]
    fn csv_file_starts_with_the_utf8_bom_and_keeps_accents() {
        let r = Report { kind: ReportKind::Component, header: strs(&["TAG", "DESC1"]), rows: vec![strs(&["K1", "Relé ação"])] };
        let bytes = r.to_csv_file().into_bytes();
        assert!(bytes.starts_with(b"\xEF\xBB\xBFTAG,DESC1\r\n"), "{bytes:?}");
        assert!(String::from_utf8(bytes).unwrap().contains("K1,Relé ação\r\n"));
    }

    #[test]
    fn parse_kinds() {
        assert_eq!(ReportKind::parse("bom"), Some(ReportKind::BillOfMaterials));
        assert_eq!(ReportKind::parse("wires"), Some(ReportKind::WireFromTo));
        assert_eq!(ReportKind::parse("nope"), None);
    }
}
