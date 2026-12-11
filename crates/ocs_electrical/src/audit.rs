//! Auditoria elétrica (AEAUDIT): o que está errado no esquema.

use std::collections::HashMap;

use crate::geom::P2;
use crate::model::Schematic;
use crate::symbols::Role;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Uma constatação, com o local do desenho para onde aplicar zoom.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    /// Código estável (`DUP_TAG`, `NO_PARENT`, ...).
    pub code: &'static str,
    pub message: String,
    pub at: Option<P2>,
    /// O identificador (handle) da entidade em questão.
    pub key: Option<u64>,
}

pub fn run(s: &Schematic) -> Vec<Issue> {
    run_with_networks(s, &s.networks())
}

/// Usa as redes já calculadas pelo índice vivo do aplicativo.
pub fn run_with_networks(s: &Schematic, nets: &[crate::model::Network]) -> Vec<Issue> {
    let mut out = Vec::new();
    // Tags de pai duplicadas.
    let mut seen: HashMap<String, usize> = HashMap::new();
    for c in s.components.iter().filter(|c| c.role == Role::Parent && !c.is_terminal()) {
        if c.tag.trim().is_empty() {
            out.push(Issue { severity: Severity::Error, code: "NO_TAG", message: format!("{} has no tag", c.symbol), at: Some(c.at), key: Some(c.key) });
            continue;
        }
        *seen.entry(c.tag.to_ascii_uppercase()).or_default() += 1;
    }
    for c in s.components.iter().filter(|c| c.role == Role::Parent && !c.is_terminal()) {
        if seen.get(&c.tag.to_ascii_uppercase()).copied().unwrap_or(0) > 1 {
            out.push(Issue { severity: Severity::Error, code: "DUP_TAG", message: format!("Duplicate tag {}", c.tag), at: Some(c.at), key: Some(c.key) });
        }
    }
    // Filhos sem pai; pais sem filhos (só bobinas).
    for c in s.components.iter().filter(|c| c.role == Role::Child) {
        if c.tag.trim().is_empty() || !seen.contains_key(&c.tag.to_ascii_uppercase()) {
            out.push(Issue {
                severity: Severity::Warning,
                code: "NO_PARENT",
                message: format!("{} {} has no parent", c.symbol, if c.tag.is_empty() { "(untagged)" } else { &c.tag }),
                at: Some(c.at),
                key: Some(c.key),
            });
        }
    }
    for c in s.components.iter().filter(|c| c.role == Role::Parent && c.contact.is_none() && !c.is_terminal()) {
        let has_child = s.components.iter().any(|k| k.role == Role::Child && k.tag.eq_ignore_ascii_case(&c.tag));
        if expects_children(c) && !has_child {
            out.push(Issue { severity: Severity::Info, code: "NO_CHILD", message: format!("{} has no contacts", c.tag), at: Some(c.at), key: Some(c.key) });
        }
    }
    // Números de borne duplicados numa mesma régua.
    let mut terms: HashMap<(String, String), usize> = HashMap::new();
    for c in s.components.iter().filter(|c| c.is_terminal()) {
        let n = c.pin_numbers.first().cloned().unwrap_or_default();
        *terms.entry((c.strip.to_ascii_uppercase(), n.to_ascii_uppercase())).or_default() += 1;
    }
    for c in s.components.iter().filter(|c| c.is_terminal()) {
        let n = c.pin_numbers.first().cloned().unwrap_or_default();
        if terms.get(&(c.strip.to_ascii_uppercase(), n.to_ascii_uppercase())).copied().unwrap_or(0) > 1 {
            out.push(Issue { severity: Severity::Error, code: "DUP_TERMINAL", message: format!("Duplicate terminal {}:{}", c.strip, n), at: Some(c.at), key: Some(c.key) });
        }
    }
    // Pinos de componente não conectados.
    for c in &s.components {
        for (k, pin) in c.pins.iter().enumerate() {
            if s.wires_at(*pin).is_empty() && !s.components.iter().any(|o| o.key != c.key && o.pins.iter().any(|q| q.approx(*pin, crate::model::TOL))) {
                out.push(Issue {
                    severity: Severity::Info,
                    code: "OPEN_PIN",
                    message: format!("{} pin {} is not connected", c.pin_name(k), k + 1),
                    at: Some(*pin),
                    key: Some(c.key),
                });
            }
        }
    }
    // Pontas de fio soltas e fios de comprimento zero.
    for (w, at) in s.dangling_ends() {
        out.push(Issue { severity: Severity::Warning, code: "DANGLING_WIRE", message: "Wire end connects to nothing".into(), at: Some(at), key: Some(s.wires[w].key) });
    }
    for w in &s.wires {
        if w.a.dist(w.b) <= crate::model::TOL {
            out.push(Issue { severity: Severity::Warning, code: "ZERO_WIRE", message: "Zero-length wire".into(), at: Some(w.a), key: Some(w.key) });
        }
    }
    // Números de fio duplicados: um número fixado, ou desenhado sem fixar, em
    // várias redes.
    // Número → (redes que o carregam, se todas o têm fixado).
    let mut used: HashMap<String, (usize, bool)> = HashMap::new();
    for n in nets {
        let mut nums: Vec<String> = n.wires.iter().filter_map(|w| s.wires[*w].fixed.clone()).map(|f| f.to_ascii_uppercase()).collect();
        nums.sort();
        nums.dedup();
        if nums.len() > 1 {
            let at = s.wires[n.wires[0]].a;
            out.push(Issue { severity: Severity::Error, code: "MIXED_WIRENO", message: format!("One wire network carries several fixed numbers: {}", nums.join(", ")), at: Some(at), key: None });
        }
        let pinned = !nums.is_empty();
        if !pinned {
            // Uma rede não fixada carrega o número desenhado nela.
            nums.extend(n.wires.iter().find_map(|w| s.wires[*w].label.as_ref()).map(|l| l.to_ascii_uppercase()));
        }
        for f in nums {
            let e = used.entry(f).or_insert((0, true));
            e.0 += 1;
            e.1 &= pinned;
        }
    }
    let mut used: Vec<_> = used.into_iter().collect();
    used.sort();
    for (f, (count, all_pinned)) in used {
        if count > 1 {
            let message = if all_pinned { format!("Wire number {f} is fixed on {count} networks") } else { format!("Wire number {f} is on {count} networks") };
            out.push(Issue { severity: Severity::Error, code: "DUP_WIRENO", message, at: None, key: None });
        }
    }
    out.sort_by(|a, b| a.severity.cmp(&b.severity).then(a.code.cmp(b.code)));
    out
}

/// Se um pai é uma bobina cujos contatos são desenhados como filhos (bobinas
/// de relé, temporizador e contator de partida), de modo que não ter nenhum merece nota.
///
/// Decidido pelo símbolo, nunca pelo código de família: as letras de família colidem
/// entre normas (IEC `M` é motor, JIC `M` é contator de partida; IEC `Q`
/// é tanto contator de partida quanto disjuntor).
fn expects_children(c: &crate::model::Component) -> bool {
    match crate::symbols::find(&c.symbol) {
        Some((sym, _)) => sym.is_coil(),
        // Um bloco desenhado no AutoCAD Electrical: o código de tipo do seu nome.
        None => crate::symbols::classify(&c.symbol)
            .is_some_and(|i| i.role == Role::Parent && i.contact.is_none() && crate::symbols::COIL_TYPE_CODES.contains(&i.type_code.as_str())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::p;
    use crate::model::{Component, Wire};
    use crate::symbols::Contact;

    fn comp(key: u64, tag: &str, role: Role) -> Component {
        Component {
            key,
            symbol: "HCR1".into(),
            family: "K".into(),
            role,
            contact: if role == Role::Child { Some(Contact::No) } else { None },
            passthrough: false,
            tag: tag.into(),
            at: p(key as f64 * 20.0, 0.0),
            pins: vec![p(key as f64 * 20.0, 0.0), p(key as f64 * 20.0 + 10.0, 0.0)],
            pin_numbers: vec!["A1".into(), "A2".into()],
            desc: Default::default(),
            mfg: String::new(),
            cat: String::new(),
            loc: String::new(),
            inst: String::new(),
            rating: String::new(),
            xref: String::new(),
            strip: String::new(),
        }
    }

    #[test]
    fn finds_duplicates_and_orphans() {
        let s = Schematic {
            components: vec![comp(1, "K1", Role::Parent), comp(2, "K1", Role::Parent), comp(3, "K9", Role::Child)],
            wires: vec![Wire { key: 50, a: p(0.0, 50.0), b: p(10.0, 50.0), rail: false, fixed: None, label: None, layer: "WIRES".into() }],
            ..Default::default()
        };
        let codes: Vec<&str> = run(&s).iter().map(|i| i.code).collect();
        assert_eq!(codes.iter().filter(|c| **c == "DUP_TAG").count(), 2);
        assert!(codes.contains(&"NO_PARENT"));
        assert!(codes.contains(&"DANGLING_WIRE"));
        assert!(codes.contains(&"OPEN_PIN"));
    }

    #[test]
    fn a_number_on_two_networks_is_a_duplicate_pinned_or_not() {
        let w = |key: u64, y: f64, fixed: Option<&str>, label: Option<&str>| Wire {
            key,
            a: p(0.0, y),
            b: p(10.0, y),
            rail: false,
            fixed: fixed.map(str::to_string),
            label: label.map(str::to_string),
            layer: "WIRES".into(),
        };
        let dups = |wires: Vec<Wire>| -> Vec<String> {
            let s = Schematic { wires, ..Default::default() };
            run(&s).into_iter().filter(|i| i.code == "DUP_WIRENO").map(|i| i.message).collect()
        };
        assert_eq!(dups(vec![w(1, 0.0, Some("7"), None), w(2, 20.0, Some("7"), None)]), ["Wire number 7 is fixed on 2 networks"]);
        assert_eq!(dups(vec![w(1, 0.0, None, Some("7")), w(2, 20.0, Some("7"), None)]), ["Wire number 7 is on 2 networks"]);
        assert_eq!(dups(vec![w(1, 0.0, None, Some("7")), w(2, 20.0, None, Some("7"))]), ["Wire number 7 is on 2 networks"]);
        assert!(dups(vec![w(1, 0.0, None, Some("7")), w(2, 20.0, None, Some("8"))]).is_empty());
        // O rótulo desenhado de uma rede fixada não é um segundo número.
        assert!(dups(vec![w(1, 0.0, Some("7"), Some("7"))]).is_empty());
    }

    fn lib_comp(key: u64, symbol: &str, family: &str, tag: &str) -> Component {
        let (sym, _) = crate::symbols::find(symbol).unwrap();
        Component { symbol: symbol.into(), family: family.into(), role: sym.role, contact: sym.contact, ..comp(key, tag, sym.role) }
    }

    fn no_child(s: &Schematic) -> Vec<String> {
        run(s).into_iter().filter(|i| i.code == "NO_CHILD").map(|i| i.message).collect()
    }

    /// Regressão: um motor IEC (`HMO1`, família `M`) não é bobina, mesmo
    /// que a família de contator de partida da JIC também seja `M`.
    #[test]
    fn an_iec_motor_is_not_a_coil_without_contacts() {
        let s = Schematic { components: vec![lib_comp(1, "HMO1", "M", "M1"), lib_comp(2, "VMO1", "MTR", "MTR2")], ..Default::default() };
        assert!(no_child(&s).is_empty(), "{:?}", no_child(&s));
        // Também não o são um disjuntor (IEC `Q`), um sinaleiro ou um fusível.
        let s = Schematic {
            components: vec![lib_comp(1, "HCB1", "Q", "Q1"), lib_comp(2, "HLT1", "P", "P1"), lib_comp(3, "HFU1", "F", "F1"), lib_comp(4, "HPB11", "S", "S1")],
            ..Default::default()
        };
        assert!(no_child(&s).is_empty(), "{:?}", no_child(&s));
    }

    #[test]
    fn coils_without_contacts_are_noted_in_both_standards() {
        // IEC: o relé K1 tem um contato; o temporizador K2 e o contator de partida Q3 não têm nenhum.
        let s = Schematic {
            components: vec![
                lib_comp(1, "HCR1", "K", "K1"),
                lib_comp(2, "HCR21", "K", "K1"),
                lib_comp(3, "HTD1", "K", "K2"),
                lib_comp(4, "HMS1", "Q", "Q3"),
                lib_comp(5, "HMO1", "M", "M1"),
            ],
            ..Default::default()
        };
        assert_eq!(no_child(&s), vec!["K2 has no contacts".to_string(), "Q3 has no contacts".to_string()]);
        // JIC: o contator de partida M1 é bobina, o motor MTR1 não é.
        let s = Schematic { components: vec![lib_comp(1, "HMS1", "M", "M1"), lib_comp(2, "HMO1", "MTR", "MTR1")], ..Default::default() };
        assert_eq!(no_child(&s), vec!["M1 has no contacts".to_string()]);
        // Blocos desenhados no AutoCAD Electrical: uma bobina de relé é, um motor não é.
        let s = Schematic { components: vec![lib_comp(1, "HCR1", "CR", "CR1"), Component { symbol: "VCR1X".into(), ..lib_comp(2, "HCR1", "CR", "CR2") }, Component { symbol: "HMO2".into(), ..lib_comp(3, "HMO1", "M", "M3") }], ..Default::default() };
        let mut found = no_child(&s);
        found.sort();
        assert_eq!(found, vec!["CR1 has no contacts".to_string(), "CR2 has no contacts".to_string()]);
    }
}
