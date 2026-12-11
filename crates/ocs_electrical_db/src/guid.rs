//! Identificadores estáveis de projetos, catálogos, dispositivos, funções, folhas e
//! representações no desenho.
//!
//! O armazenamento nunca inventa GUIDs: os chamadores os geram (o lado do desenho
//! já grava `ID=<GUID>` no XDATA, plano F0.2) e o armazenamento os mantém
//! inalterados. Identificadores e tags nunca são chaves (plano §5.3.1).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::StoreError;

/// Um identificador de 128 bits guardado na forma de texto canônica: hexa minúsculo
/// com hífens `8-4-4-4-12`. A análise aceita maiúsculas e chaves ao redor
/// (`{...}`, a forma que o ACADE e as ferramentas do Windows gravam), de modo que o
/// mesmo identificador sempre compara igual e ordena igual em todo backend.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Guid(String);

impl Guid {
    /// Analisa e normaliza `text`.
    pub fn parse(text: &str) -> Result<Self, StoreError> {
        let trimmed = text.trim();
        let inner = trimmed
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .unwrap_or(trimmed);
        let bytes = inner.as_bytes();
        let well_formed = bytes.len() == 36
            && bytes.iter().enumerate().all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => *byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            });
        if !well_formed {
            return Err(StoreError::InvalidGuid(text.to_owned()));
        }
        Ok(Self(inner.to_ascii_lowercase()))
    }

    /// Monta um GUID a partir do seu valor de 128 bits (ordem de texto big-endian).
    pub fn from_u128(value: u128) -> Self {
        let hex = format!("{value:032x}");
        Self(format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        ))
    }

    /// A forma de texto canônica.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Guid {
    type Err = StoreError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl TryFrom<String> for Guid {
    type Error = StoreError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<Guid> for String {
    fn from(guid: Guid) -> Self {
        guid.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_normalizes_case_and_braces() {
        let a = Guid::parse("{6F9619FF-8B86-D011-B42D-00CF4FC964FF}").unwrap();
        let b = Guid::parse("6f9619ff-8b86-d011-b42d-00cf4fc964ff").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.as_str(), "6f9619ff-8b86-d011-b42d-00cf4fc964ff");
    }

    #[test]
    fn parse_rejects_malformed_text() {
        for bad in [
            "",
            "1234",
            "6f9619ff8b86d011b42d00cf4fc964ff",
            "6f9619ff-8b86-d011-b42d-00cf4fc964fg",
        ] {
            assert!(Guid::parse(bad).is_err(), "{bad:?} accepted");
        }
    }

    #[test]
    fn from_u128_round_trips_through_parse() {
        let guid = Guid::from_u128(0x0123_4567_89ab_cdef_0011_2233_4455_6677);
        assert_eq!(guid.as_str(), "01234567-89ab-cdef-0011-223344556677");
        assert_eq!(Guid::parse(guid.as_str()).unwrap(), guid);
    }
}
