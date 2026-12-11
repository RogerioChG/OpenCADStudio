//! Electrical audit (AEAUDIT): what is wrong with the schematic.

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

/// One finding, with the drawing location to zoom to.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub severity: Severity,
    /// Stable code (`DUP_TAG`, `NO_PARENT`, ...).
    pub code: &'static str,
    pub message: String,
    pub at: Option<P2>,
    /// The entity handle concerned.
    pub key: Option<u64>,
}

pub fn run(s: &Schematic) -> Vec<Issue> {
    run_with_networks(s, &s.networks())
}

/// Usa as redes já calculadas pelo índice vivo do aplicativo.
pub fn run_with_networks(s: &Schematic, nets: &[crate::model::Network]) -> Vec<Issue> {
    let mut out = Vec::new();
    // Duplicate parent tags.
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
    // Children without a parent; parents without children (coils only).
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
    // Terminal numbers duplicated on one strip.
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
    // Unconnected component pins.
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
    // Dangling wire ends and zero-length wires.
    for (w, at) in s.dangling_ends() {
        out.push(Issue { severity: Severity::Warning, code: "DANGLING_WIRE", message: "Wire end connects to nothing".into(), at: Some(at), key: Some(s.wires[w].key) });
    }
    for w in &s.wires {
        if w.a.dist(w.b) <= crate::model::TOL {
            out.push(Issue { severity: Severity::Warning, code: "ZERO_WIRE", message: "Zero-length wire".into(), at: Some(w.a), key: Some(w.key) });
        }
    }
    // Duplicate wire numbers: a number pinned, or drawn unpinned, on
    // several networks.
    // Number → (networks carrying it, whether every one has it pinned).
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
            // An unpinned network carries the number drawn on it.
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

/// Whether a parent is a coil whose contacts are drawn as children (relay,
/// timer and motor-starter coils), so that having none is worth a note.
///
/// Decided by the symbol, never by the family code: family letters collide
/// across standards (IEC `M` is a motor, JIC `M` a motor starter; IEC `Q`
/// is both a starter and a circuit breaker).
fn expects_children(c: &crate::model::Component) -> bool {
    match crate::symbols::find(&c.symbol) {
        Some((sym, _)) => sym.is_coil(),
        // A block drawn in AutoCAD Electrical: its name's type code.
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
        // A pinned network's own drawn label is not a second number.
        assert!(dups(vec![w(1, 0.0, Some("7"), Some("7"))]).is_empty());
    }

    fn lib_comp(key: u64, symbol: &str, family: &str, tag: &str) -> Component {
        let (sym, _) = crate::symbols::find(symbol).unwrap();
        Component { symbol: symbol.into(), family: family.into(), role: sym.role, contact: sym.contact, ..comp(key, tag, sym.role) }
    }

    fn no_child(s: &Schematic) -> Vec<String> {
        run(s).into_iter().filter(|i| i.code == "NO_CHILD").map(|i| i.message).collect()
    }

    /// Regression: an IEC motor (`HMO1`, family `M`) is not a coil, even
    /// though JIC's motor-starter family is also `M`.
    #[test]
    fn an_iec_motor_is_not_a_coil_without_contacts() {
        let s = Schematic { components: vec![lib_comp(1, "HMO1", "M", "M1"), lib_comp(2, "VMO1", "MTR", "MTR2")], ..Default::default() };
        assert!(no_child(&s).is_empty(), "{:?}", no_child(&s));
        // Neither are a circuit breaker (IEC `Q`), a pilot light or a fuse.
        let s = Schematic {
            components: vec![lib_comp(1, "HCB1", "Q", "Q1"), lib_comp(2, "HLT1", "P", "P1"), lib_comp(3, "HFU1", "F", "F1"), lib_comp(4, "HPB11", "S", "S1")],
            ..Default::default()
        };
        assert!(no_child(&s).is_empty(), "{:?}", no_child(&s));
    }

    #[test]
    fn coils_without_contacts_are_noted_in_both_standards() {
        // IEC: relay K1 has a contact; timer K2 and starter Q3 have none.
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
        // JIC: the motor starter M1 is a coil, the motor MTR1 is not.
        let s = Schematic { components: vec![lib_comp(1, "HMS1", "M", "M1"), lib_comp(2, "HMO1", "MTR", "MTR1")], ..Default::default() };
        assert_eq!(no_child(&s), vec!["M1 has no contacts".to_string()]);
        // Blocks drawn in AutoCAD Electrical: a relay coil is, a motor is not.
        let s = Schematic { components: vec![lib_comp(1, "HCR1", "CR", "CR1"), Component { symbol: "VCR1X".into(), ..lib_comp(2, "HCR1", "CR", "CR2") }, Component { symbol: "HMO2".into(), ..lib_comp(3, "HMO1", "M", "M3") }], ..Default::default() };
        let mut found = no_child(&s);
        found.sort();
        assert_eq!(found, vec!["CR1 has no contacts".to_string(), "CR2 has no contacts".to_string()]);
    }
}
