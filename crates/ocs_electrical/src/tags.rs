//! Alocação de tags de componentes (formato de tag e modos de tag do ACADE).

use std::collections::HashSet;

use crate::settings::{Settings, TagMode};

/// A tag que um novo componente da `family` recebe na referência de linha
/// `line_ref`, evitando toda tag em `taken` (comparação sem distinção de maiúsculas).
///
/// O modo referência de linha usa a referência na tag (`CR105`), depois um
/// sufixo (`CR105A`) quando a tag simples já está em uso; fora de qualquer
/// escada recai na numeração sequencial. O modo sequencial pega o menor
/// número livre da família a partir de 1.
pub fn allocate(settings: &Settings, family: &str, line_ref: Option<u32>, taken: &HashSet<String>) -> String {
    let free = |tag: &str| !taken.contains(&tag.to_ascii_uppercase());
    if let (TagMode::LineRef, Some(r)) = (settings.tag_mode, line_ref) {
        let plain = settings.expand(&settings.tag_format, family, &r.to_string());
        if free(&plain) {
            return plain;
        }
        for s in &settings.tag_suffixes {
            let t = settings.expand(&settings.tag_format, family, &format!("{r}{s}"));
            if free(&t) {
                return t;
            }
        }
    }
    let mut n = 1u32;
    loop {
        let t = settings.expand(&settings.tag_format, family, &n.to_string());
        if free(&t) {
            return t;
        }
        n += 1;
    }
}

/// Tags em maiúsculas, para o `taken` de [`allocate`].
pub fn taken<'a>(tags: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
    tags.into_iter().filter(|t| !t.is_empty()).map(|t| t.to_ascii_uppercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_reference_tags() {
        let s = Settings::default();
        let mut used = taken([]);
        assert_eq!(allocate(&s, "K", Some(105), &used), "K105");
        used.insert("K105".into());
        assert_eq!(allocate(&s, "K", Some(105), &used), "K105A");
        used.insert("K105A".into());
        assert_eq!(allocate(&s, "K", Some(105), &used), "K105B");
        // Fora da escada: sequencial.
        assert_eq!(allocate(&s, "K", None, &used), "K1");
    }

    #[test]
    fn sequential_tags() {
        let mut s = Settings::default();
        s.set("TAG_MODE", "S").unwrap();
        let used = taken(["S1", "s2"]);
        assert_eq!(allocate(&s, "S", Some(105), &used), "S3");
    }

    #[test]
    fn format_with_sheet() {
        let mut s = Settings::default();
        s.set("TAG_FORMAT", "%S-%F%N").unwrap();
        s.set("SHEET", "3").unwrap();
        assert_eq!(allocate(&s, "CR", Some(310), &taken([])), "3-CR310");
    }
}
