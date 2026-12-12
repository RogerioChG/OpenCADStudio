//! Rótulo das abas de desenho que são folhas do projeto elétrico aberto.
//!
//! As folhas ficam em `sheets/<GUID>.dwg`; mostrar esse nome na aba não diz nada
//! ao usuário. A aba passa a mostrar o número e a descrição da folha, como o
//! Gerenciador de projetos ("Folha 2 – Comando 2"); o nome real do arquivo fica
//! na dica da aba e na barra de título.
use super::*;

/// Onde abre a dica (o nome do arquivo) da aba de uma folha: acima da aba.
/// Abaixo dela, depois de um instante parado sobre a aba, abre a lista de
/// layouts do desenho ("Model", "Layout1"), que a dica cobria.
pub(in crate::app) const SHEET_TAB_TIP: crate::ui::kit::TipPosition = crate::ui::kit::TipPosition::Top;

/// O rótulo de uma folha: "Folha N – descrição", ou só "Folha N" sem descrição.
pub(super) fn caption(number: &str, description: &str) -> String {
    let (number, description) = (number.trim(), description.trim());
    if description.is_empty() {
        crate::t!("Sheet %{number}", number = number).into_owned()
    } else {
        crate::t!("Sheet %{number} – %{description}", number = number, description = description).into_owned()
    }
}

/// Projetos conhecidos (o aberto e os recentes): caminho do manifesto →
/// nome do projeto e, para cada folha, o caminho do desenho e seu rótulo.
///
/// É global porque a tela inicial (código do upstream) desenha os documentos
/// recentes fora do estado do aplicativo; ela só consulta [`document_name`].
static KNOWN: std::sync::LazyLock<std::sync::RwLock<BTreeMap<String, Known>>> =
    std::sync::LazyLock::new(Default::default);

#[derive(Clone, Debug, Default)]
struct Known {
    name: String,
    sheets: Vec<(String, String)>,
}

/// Registra (ou atualiza) o projeto do manifesto em `path`.
pub(super) fn learn(path: &str, manifest: &project::Manifest) {
    let root = std::path::Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| std::path::Path::new("."));
    let sheets = manifest
        .sheets
        .iter()
        .map(|sheet| (root.join(&sheet.path).to_string_lossy().into_owned(), caption(&sheet.number, &sheet.description)))
        .collect();
    if let Ok(mut known) = KNOWN.write() {
        known.insert(path.to_string(), Known { name: manifest.name.clone(), sheets });
    }
}

/// Esquece o projeto do manifesto em `path` (projeto excluído).
pub(super) fn forget(path: &str) {
    if let Ok(mut known) = KNOWN.write() {
        known.remove(path);
    }
}

/// Lê o manifesto de um projeto recente que ainda não foi aberto nesta sessão.
/// Um arquivo ausente ou ilegível só deixa o recente sem nome.
pub(super) fn learn_from_disk(path: &str) {
    if let Some(manifest) = std::fs::read(path).ok().and_then(|bytes| project::Manifest::parse(&bytes).ok()) {
        learn(path, &manifest);
    }
}

/// O nome do projeto do manifesto em `path`, se ele é conhecido.
pub(super) fn project_name(path: &str) -> Option<String> {
    KNOWN.read().ok()?.get(path).map(|known| known.name.clone()).filter(|name| !name.trim().is_empty())
}

/// O rótulo "Folha N – descrição" do desenho em `path`, quando ele é a folha
/// de um projeto conhecido (aberto ou recente); `None` para outros desenhos.
pub(in crate::app) fn sheet_caption(path: &std::path::Path) -> Option<String> {
    let path = path.to_string_lossy();
    let known = KNOWN.read().ok()?;
    known.values().find_map(|project| project.sheets.iter().find(|(source, _)| *source == path).map(|(_, caption)| caption.clone()))
}

/// O nome de um documento recente da tela inicial: a folha de um projeto
/// conhecido aparece como "Folha N – descrição (Projeto)", em vez do nome
/// GUID do arquivo; os outros documentos não têm nome próprio (`None`).
pub(in crate::app) fn document_name(path: &std::path::Path) -> Option<String> {
    let text = path.to_string_lossy();
    let known = KNOWN.read().ok()?;
    known.values().find_map(|project| {
        let (_, sheet) = project.sheets.iter().find(|(source, _)| *source == text)?;
        Some(if project.name.trim().is_empty() {
            sheet.clone()
        } else {
            crate::t!("%{sheet} (%{project})", sheet = sheet.as_str(), project = project.name.as_str()).into_owned()
        })
    })
}

impl OpenCADStudio {
    /// O rótulo de folha do desenho em `path`: o projeto aberto vale primeiro;
    /// depois, os projetos conhecidos (recentes ou já fechados).
    ///
    /// Depois de fechar o projeto, as abas das folhas que continuam abertas
    /// mantêm o rótulo, como no AutoCAD Electrical, em que fechar o projeto
    /// não fecha os desenhos já abertos.
    fn sheet_label(&self, path: &std::path::Path) -> Option<String> {
        let text = path.to_string_lossy();
        self.palettes
            .electrical
            .project
            .session
            .as_ref()
            .and_then(|session| {
                session
                    .manifest
                    .sheets
                    .iter()
                    .find(|sheet| drawings::source(session, sheet) == text)
                    .map(|sheet| caption(&sheet.number, &sheet.description))
            })
            .or_else(|| sheet_caption(path))
    }

    /// Para cada aba (na ordem de `self.tabs`), o rótulo de folha de projeto
    /// elétrico, ou `None` quando a aba não é uma folha de projeto conhecido.
    pub(in crate::app) fn electrical_tab_captions(&self) -> Vec<Option<String>> {
        self.tabs.iter().map(|tab| self.sheet_label(tab.current_path.as_ref()?)).collect()
    }

    /// O nome que a aba `index` mostra: o rótulo de folha do projeto, ou o
    /// nome do arquivo. Usado também no título da janela.
    pub(in crate::app) fn tab_caption(&self, index: usize) -> String {
        let tab = &self.tabs[index];
        tab.current_path.as_ref().and_then(|path| self.sheet_label(path)).unwrap_or_else(|| tab.tab_display_name())
    }

    /// Lê os manifestos dos projetos recentes ainda não lidos, para mostrar o
    /// nome do projeto (e não o do arquivo) e reconhecer suas folhas.
    pub(in crate::app) fn project_learn_recents(&mut self) {
        let host = &mut self.palettes.electrical.project;
        if host.learned.len() >= host.recents.len() && host.recents.iter().all(|path| host.learned.contains(path)) {
            return;
        }
        for path in &host.recents {
            if host.learned.insert(path.clone()) {
                learn_from_disk(path);
            }
        }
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
