use super::*;
use iced_test::selector::{Bounded, Candidate};
use iced_test::simulator::Simulator;
use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

fn import_count(ui: &mut Simulator<'_, Message>) -> usize {
    let count=Arc::new(AtomicUsize::new(0));let seen=count.clone();
    // None faz o seletor percorrer toda a árvore de widgets ao vivo.
    let _=ui.find(move |candidate:Candidate<'_>| -> Option<()> {
        if matches!(candidate,Candidate::Text{content,..} if content=="Import WDP") {
            seen.fetch_add(1,Ordering::Relaxed);
        }
        None
    });
    count.load(Ordering::Relaxed)
}

#[test]
fn import_wdp_without_project_is_readable_in_existing_header_and_emits_command() {
    let state=State::default();
    for width in [320.0,480.0] {
        let mut ui=Simulator::with_size(iced::Settings::default(),(width,720.0),
            view(71,&state,Model::default(),width,Chrome::default()));
        assert_eq!(import_count(&mut ui),1,"duplicate import entry");
        let new=ui.find("New").expect("existing header").bounds();
        let import=ui.find("Import WDP").expect("import without project");
        let bounds=import.bounds();let visible=import.visible_bounds().expect("visible label");
        assert!((bounds.center().y-new.center().y).abs()<1.0,"new toolbar row");
        assert!(bounds.height<=new.height*1.25,"label wrapped into another line");
        assert!(visible.width+0.5>=bounds.width,"label clipped at {width}px");
        ui.click("Import WDP").expect("enabled import");
        let messages:Vec<_>=ui.into_messages().collect();
        assert_eq!(messages.len(),1,"{messages:?}");
        assert!(matches!(&messages[0],Message::ElectricalProject(ProjectMsg::Command{epoch:71,name}) if name=="AEIMPORTWDP"));
    }
}

#[test]
fn import_wdp_without_project_is_visible_but_disabled_while_busy() {
    let state=State::default();
    let mut ui=Simulator::with_size(iced::Settings::default(),(480.0,720.0),
        view(72,&state,Model{busy:true,..Default::default()},480.0,Chrome::default()));
    assert_eq!(import_count(&mut ui),1);
    ui.click("Import WDP").expect("visible disabled import");
    assert!(ui.into_messages().next().is_none(),"busy import emitted a command");
}

#[test]
fn import_wdp_with_active_project_keeps_one_existing_footer_entry() {
    let state=State::default();
    let mut ui=Simulator::with_size(iced::Settings::default(),(600.0,900.0),
        view(73,&state,Model{name:Some("Painel ação".into()),..Default::default()},580.0,Chrome::default()));
    assert_eq!(import_count(&mut ui),1,"active project import duplicated");
    let new=ui.find("New").unwrap().bounds();
    let import=ui.find("Import WDP").expect("existing active toolbar").bounds();
    assert!(import.y>new.y+new.height*2.0,"active import moved to header");
    ui.click("Import WDP").expect("existing import action");
    let messages:Vec<_>=ui.into_messages().collect();
    assert_eq!(messages.len(),1,"{messages:?}");
    assert!(matches!(&messages[0],Message::ElectricalProject(ProjectMsg::Command{epoch:73,name}) if name=="AEIMPORTWDP"));
}
