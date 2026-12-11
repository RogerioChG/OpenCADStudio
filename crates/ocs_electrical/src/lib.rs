//! O motor por trás da guia **Elétrica** da faixa de opções do OpenCAD Studio:
//! esquemas de comando à maneira do AutoCAD Electrical — escadas com
//! referências de linha, uma biblioteca de símbolos de blocos com atributos,
//! tags de componentes, fios e números de fio, referências cruzadas pai/filho,
//! relatórios e a auditoria elétrica.
//!
//! O crate não sabe nada do codec de desenho nem da interface: a aplicação lê
//! o desenho para um [`model::Schematic`], consulta o motor e grava a resposta
//! de volta como entidades. Isso mantém toda regra daqui testável com um
//! simples `cargo test -p ocs_electrical`.

pub mod audit;
pub mod connectivity;
pub mod geom;
pub mod ladder;
pub mod model;
pub mod record;
pub mod reports;
pub mod settings;
pub mod signals;
pub mod svg;
pub mod symbols;
pub mod tags;
pub mod xref;

/// Nomes de camada, como os padrões do AutoCAD Electrical.
pub mod layers {
    /// Fios são linhas nesta camada (e em qualquer camada que os tipos de fio acrescentem).
    pub const WIRES: &str = "WIRES";
    pub const LADDER: &str = "LADDER";
    pub const LINE_REF: &str = "LINEREF";
    pub const WIRE_NUMBERS: &str = "WIRENO";
    pub const SYMBOLS: &str = "SYMS";
    pub const TAGS: &str = "TAGS";
    pub const DESC: &str = "DESC";
    pub const XREF: &str = "XREF";
    pub const TERMINALS: &str = "TERMS";
    pub const DOTS: &str = "WIRES";
    pub const REPORTS: &str = "REPORTS";
}

/// Comparação com curingas no estilo do AutoCAD, sem diferenciar maiúsculas:
/// `*` qualquer sequência, `?` um caractere, `#` um dígito, `@` uma letra.
pub fn wildcard(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') => (0..=t.len()).any(|k| go(&p[1..], &t[k..])),
            Some(c) => match t.first() {
                None => false,
                Some(x) => {
                    let ok = match c {
                        '?' => true,
                        '#' => x.is_ascii_digit(),
                        '@' => x.is_alphabetic(),
                        c => c.eq_ignore_ascii_case(x),
                    };
                    ok && go(&p[1..], &t[1..])
                }
            },
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    go(&p, &t)
}

#[cfg(test)]
mod tests {
    #[test]
    fn wildcards() {
        assert!(super::wildcard("WIRES", "wires"));
        assert!(super::wildcard("RED_*", "RED_1MM"));
        assert!(!super::wildcard("RED_*", "BLU_1MM"));
        assert!(super::wildcard("W?RE#", "WIRE1"));
    }
}
