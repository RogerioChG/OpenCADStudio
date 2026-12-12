//! As configurações elétricas do desenho — o AutoCAD Electrical as guarda nos
//! atributos do bloco invisível `WD_M`; aqui elas são uma lista plana KEY=VALUE
//! que o hospedeiro armazena no desenho (veja `record`).

use std::fmt::Write as _;

/// Como as tags de componente são numeradas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagMode {
    /// A partir da referência de linha em que o componente está (`CR105`).
    LineRef,
    /// Um número sequencial por família (`CR1`, `CR2`, ...).
    Sequential,
}

/// Como os números de fio são numerados.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireMode {
    /// A partir da referência de linha do início do fio (`105`, `105A`).
    LineRef,
    /// Um número sequencial (`1`, `2`, ...).
    Sequential,
}

/// Onde o número de fio é posicionado em relação ao seu fio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WirePlacement {
    Above,
    InLine,
    Below,
}

/// O padrão de símbolos que o menu de ícones oferece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standard {
    Iec,
    Jic,
}

/// Propriedades do desenho + padrões do projeto (a caixa de diálogo Propriedades
/// do desenho do ACADE e o bloco `WD_M`).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    // ── Desenho ─────────────────────────────────────────────────────────
    /// Valor da folha, `%S` nos formatos.
    pub sheet: String,
    /// Número do desenho, `%D` nos formatos.
    pub drawing: String,
    /// Instalação IEC, `%I`.
    pub installation: String,
    /// Localização IEC, `%L`.
    pub location: String,
    pub standard: Standard,
    // ── Padrões da escada ──────────────────────────────────────────────
    /// Distância entre degraus.
    pub rung_spacing: f64,
    /// Distância entre os dois trilhos.
    pub ladder_width: f64,
    pub rungs: u32,
    /// O primeiro número de referência de linha.
    pub first_ref: u32,
    /// Incremento entre referências de linha consecutivas.
    pub ref_increment: u32,
    /// Desenha as linhas dos degraus quando uma escada é inserida.
    pub draw_rungs: bool,
    // ── Componentes ────────────────────────────────────────────────────
    pub tag_mode: TagMode,
    /// `%F` família, `%N` número (sequencial ou referência de linha), `%S`, `%D`,
    /// `%I`, `%L`. Precisa conter `%N`.
    pub tag_format: String,
    /// Sufixos acrescentados quando dois componentes de uma família compartilham
    /// uma referência de linha.
    pub tag_suffixes: Vec<String>,
    /// Escala aplicada a todo símbolo inserido.
    pub symbol_scale: f64,
    // ── Fios ───────────────────────────────────────────────────────────
    pub wire_mode: WireMode,
    /// `%N` o número, `%S`, `%D`.
    pub wire_format: String,
    pub wire_start: u32,
    pub wire_increment: u32,
    pub wire_suffixes: Vec<String>,
    pub wire_placement: WirePlacement,
    /// Camadas cujas linhas são fios (`WIRELAYS`).
    pub wire_layers: Vec<String>,
    // ── Referências cruzadas ───────────────────────────────────────────
    /// `%N` a referência de linha do componente relacionado, `%S` a sua folha.
    pub xref_format: String,
    // ── Texto ──────────────────────────────────────────────────────────
    pub text_height: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            sheet: "1".into(),
            drawing: String::new(),
            installation: String::new(),
            location: String::new(),
            standard: Standard::Iec,
            rung_spacing: 20.0,
            ladder_width: 200.0,
            rungs: 12,
            first_ref: 100,
            ref_increment: 1,
            // Como no AutoCAD Electrical, a escada nova sai com os degraus desenhados.
            draw_rungs: true,
            tag_mode: TagMode::LineRef,
            tag_format: "%F%N".into(),
            tag_suffixes: "A B C D E F G H J K L M N P Q R S T U V W X Y Z"
                .split(' ')
                .map(String::from)
                .collect(),
            symbol_scale: 1.0,
            wire_mode: WireMode::LineRef,
            wire_format: "%N".into(),
            wire_start: 1,
            wire_increment: 1,
            wire_suffixes: "A B C D E F G H J K L M N P Q R S T U V W X Y Z"
                .split(' ')
                .map(String::from)
                .collect(),
            wire_placement: WirePlacement::Above,
            wire_layers: vec!["WIRES".into()],
            xref_format: "%N".into(),
            text_height: 2.5,
        }
    }
}

fn yes(b: bool) -> &'static str {
    if b {
        "1"
    } else {
        "0"
    }
}

impl Settings {
    /// As configurações como pares `(attribute, value)`, nomeados como os
    /// atributos do bloco `WD_M` do AutoCAD Electrical quando existe um (`OCS_*`
    /// para os que ele não tem), para que as configurações de um desenho sejam lidas nos dois sentidos.
    pub fn to_pairs(&self) -> Vec<(String, String)> {
        let v: Vec<(&str, String)> = vec![
            ("SHEET", self.sheet.clone()),
            ("SHEETDWGNAME", self.drawing.clone()),
            ("IEC_INST", self.installation.clone()),
            ("IEC_LOC", self.location.clone()),
            ("OCS_STANDARD", match self.standard { Standard::Iec => "IEC", Standard::Jic => "JIC" }.into()),
            ("RUNGDIST", fmt_num(self.rung_spacing)),
            ("DLADW", fmt_num(self.ladder_width)),
            ("OCS_RUNGS", self.rungs.to_string()),
            ("OCS_FIRSTREF", self.first_ref.to_string()),
            ("RUNGINC", self.ref_increment.to_string()),
            ("DRWRUNG", yes(self.draw_rungs).into()),
            ("TAGMODE", match self.tag_mode { TagMode::LineRef => "R", TagMode::Sequential => "S" }.into()),
            ("TAGFMT", self.tag_format.clone()),
            ("TAG-RSUF", self.tag_suffixes.join(",")),
            ("FEATURE_SCL", fmt_num(self.symbol_scale)),
            ("WIREMODE", match self.wire_mode { WireMode::LineRef => "R", WireMode::Sequential => "S" }.into()),
            ("WIREFMT", self.wire_format.clone()),
            ("WIRE-START", self.wire_start.to_string()),
            ("WINC", self.wire_increment.to_string()),
            ("WIRE-RSUF", self.wire_suffixes.join(",")),
            (
                "OCS_WNUM_PLACE",
                match self.wire_placement {
                    WirePlacement::Above => "ABOVE",
                    WirePlacement::InLine => "INLINE",
                    WirePlacement::Below => "BELOW",
                }
                .into(),
            ),
            ("WIRELAYS", self.wire_layers.join(",")),
            ("XREFFMT", self.xref_format.clone()),
            ("OCS_TEXTH", fmt_num(self.text_height)),
        ];
        v.into_iter().map(|(k, val)| (k.to_string(), val)).collect()
    }

    /// Configurações lidas de volta de `pairs`; chaves desconhecidas são
    /// ignoradas, as ausentes mantêm seus padrões.
    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Settings {
        let mut s = Settings::default();
        for (k, v) in pairs {
            // Um valor inválido deixa o padrão: um desenho nunca deixa de abrir
            // por causa das suas configurações elétricas.
            let _ = s.set(k, v);
        }
        s
    }

    /// Muda uma configuração pela chave. Os erros dizem o que estava errado.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let value = value.trim();
        let num = |v: &str| v.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0).ok_or_else(|| format!("{key}: a positive number is expected, got '{v}'"));
        let int = |v: &str| v.parse::<u32>().map_err(|_| format!("{key}: a whole number is expected, got '{v}'"));
        let list = |v: &str| v.split([',', ' ', ';']).filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>();
        match key.trim().to_ascii_uppercase().as_str() {
            "SHEET" | "SHEET_" => self.sheet = value.into(),
            "DRAWING" | "SHEETDWGNAME" => self.drawing = value.into(),
            "INST" | "INSTALLATION" | "IEC_INST" => self.installation = value.into(),
            "LOC" | "LOCATION" | "IEC_LOC" => self.location = value.into(),
            "STANDARD" | "OCS_STANDARD" => {
                self.standard = match value.to_ascii_uppercase().as_str() {
                    "IEC" => Standard::Iec,
                    "JIC" | "NFPA" => Standard::Jic,
                    _ => return Err(format!("{key}: IEC or JIC")),
                }
            }
            "RUNG_SPACING" | "SPACING" | "RUNGDIST" => self.rung_spacing = num(value)?,
            "LADDER_WIDTH" | "WIDTH" | "DLADW" => self.ladder_width = num(value)?,
            "RUNGS" | "OCS_RUNGS" => self.rungs = int(value)?.max(1),
            "FIRST_REF" | "REF" | "OCS_FIRSTREF" => self.first_ref = int(value)?,
            "REF_INCREMENT" | "INC" | "RUNGINC" => self.ref_increment = int(value)?.max(1),
            "DRAW_RUNGS" | "DRWRUNG" => self.draw_rungs = matches!(value, "1" | "Y" | "YES" | "y" | "yes" | "S" | "SIM"),
            "TAG_MODE" | "TAGMODE" => {
                self.tag_mode = match value.to_ascii_uppercase().as_str() {
                    "R" | "REF" | "LINEREF" => TagMode::LineRef,
                    "S" | "SEQ" | "SEQUENTIAL" => TagMode::Sequential,
                    _ => return Err(format!("{key}: R (line reference) or S (sequential)")),
                }
            }
            "TAG_FORMAT" | "TAGFMT" => {
                if !value.contains("%N") {
                    return Err(format!("{key}: the format must contain %N"));
                }
                self.tag_format = value.into()
            }
            "TAG_SUFFIXES" | "TAG-RSUF" => self.tag_suffixes = list(value),
            "SYMBOL_SCALE" | "SCALE" | "FEATURE_SCL" => self.symbol_scale = num(value)?,
            "WIRE_MODE" | "WIREMODE" => {
                self.wire_mode = match value.to_ascii_uppercase().as_str() {
                    "R" | "REF" | "LINEREF" => WireMode::LineRef,
                    "S" | "SEQ" | "SEQUENTIAL" => WireMode::Sequential,
                    _ => return Err(format!("{key}: R (line reference) or S (sequential)")),
                }
            }
            "WIRE_FORMAT" | "WIREFMT" => {
                if !value.contains("%N") {
                    return Err(format!("{key}: the format must contain %N"));
                }
                self.wire_format = value.into()
            }
            "WIRE_START" | "WIRE-START" => self.wire_start = int(value)?,
            "WIRE_INCREMENT" | "WINC" => self.wire_increment = int(value)?.max(1),
            "WIRE_SUFFIXES" | "WIRE-RSUF" => self.wire_suffixes = list(value),
            "WIRE_PLACEMENT" | "OCS_WNUM_PLACE" => {
                self.wire_placement = match value.to_ascii_uppercase().as_str() {
                    "ABOVE" | "A" => WirePlacement::Above,
                    "INLINE" | "I" => WirePlacement::InLine,
                    "BELOW" | "B" => WirePlacement::Below,
                    _ => return Err(format!("{key}: ABOVE, INLINE or BELOW")),
                }
            }
            "WIRELAYS" | "WIRE_LAYERS" => {
                let l = list(value);
                self.wire_layers = if l.is_empty() { vec!["WIRES".into()] } else { l };
            }
            "XREF_FORMAT" | "XREFFMT" => self.xref_format = value.into(),
            "TEXT_HEIGHT" | "OCS_TEXTH" => self.text_height = num(value)?,
            other => return Err(format!("unknown setting '{other}'")),
        }
        Ok(())
    }

    /// Se as linhas na camada `layer` são fios.
    pub fn is_wire_layer(&self, layer: &str) -> bool {
        self.wire_layers.iter().any(|l| crate::wildcard(l, layer))
    }

    /// Uma listagem legível para a linha de comando.
    pub fn describe(&self) -> String {
        let mut out = String::new();
        for (k, v) in self.to_pairs() {
            let _ = writeln!(out, "  {k:<16} {v}");
        }
        out
    }

    /// Expande um formato de tag/fio: `%N` número, `%F` família, `%S` folha,
    /// `%D` desenho, `%I` instalação, `%L` localização.
    pub fn expand(&self, format: &str, family: &str, number: &str) -> String {
        format
            .replace("%F", family)
            .replace("%N", number)
            .replace("%S", &self.sheet)
            .replace("%D", &self.drawing)
            .replace("%I", &self.installation)
            .replace("%L", &self.location)
    }
}

/// Um número sem zeros à direita.
pub fn fmt_num(n: f64) -> String {
    let s = format!("{n:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.set("TAG_MODE", "S").unwrap();
        s.set("SHEET", "02").unwrap();
        s.set("RUNGDIST", "12.5").unwrap();
        s.set("WIRELAYS", "WIRES,RED_1MM").unwrap();
        let pairs = s.to_pairs();
        let back = Settings::from_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        assert_eq!(back, s);
    }

    #[test]
    fn format_needs_number() {
        let mut s = Settings::default();
        assert!(s.set("TAG_FORMAT", "%F").is_err());
        assert!(s.set("TAG_FORMAT", "%S-%F%N").is_ok());
        assert_eq!(s.expand(&s.tag_format, "CR", "105"), "1-CR105");
    }

    #[test]
    fn numbers_print_short() {
        assert_eq!(fmt_num(10.0), "10");
        assert_eq!(fmt_num(2.5), "2.5");
    }
}
