//! Rótulo das abas de desenho que são folhas do projeto elétrico aberto.
//!
//! As folhas ficam em `sheets/<GUID>.dwg`; mostrar esse nome na aba não diz nada
//! ao usuário. A aba passa a mostrar o número e a descrição da folha, como o
//! Gerenciador de projetos ("Folha 2 – Comando 2"); o nome real do arquivo fica
//! na dica da aba e na barra de título.
use super::*;

/// O rótulo de uma folha: "Folha N – descrição", ou só "Folha N" sem descrição.
pub(super) fn caption(number: &str, description: &str) -> String {
    let (number, description) = (number.trim(), description.trim());
    if description.is_empty() {
        crate::t!("Sheet %{number}", number = number).into_owned()
    } else {
        crate::t!("Sheet %{number} – %{description}", number = number, description = description).into_owned()
    }
}

impl OpenCADStudio {
    /// Para cada aba (na ordem de `self.tabs`), o rótulo de folha do projeto
    /// elétrico aberto, ou `None` quando a aba não é uma folha dele.
    pub(in crate::app) fn electrical_tab_captions(&self) -> Vec<Option<String>> {
        let Some(session) = &self.palettes.electrical.project.session else {
            return vec![None; self.tabs.len()];
        };
        let sheets: Vec<(String, String)> = session
            .manifest
            .sheets
            .iter()
            .map(|sheet| (drawings::source(session, sheet), caption(&sheet.number, &sheet.description)))
            .collect();
        self.tabs
            .iter()
            .map(|tab| {
                let path = tab.current_path.as_ref()?.to_string_lossy().into_owned();
                sheets.iter().find(|(source, _)| *source == path).map(|(_, caption)| caption.clone())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn caption_shows_number_and_description() {
        assert_eq!(super::caption("2", "Comando 2"), "Sheet 2 – Comando 2");
        assert_eq!(super::caption(" 7 ", "  "), "Sheet 7");
    }
}
