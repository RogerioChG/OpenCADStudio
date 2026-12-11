//! Planeja a numeração em todo o projeto antes de publicar qualquer tarefa.
use super::{drawings, super::drawing};
use document::{EntityType, Handle};
use ocs_electrical::{ladder::Ladder, record::Record, signals::{Arrow,SignalKind}, settings::{Settings,TagMode,WireMode}};
use std::collections::{BTreeMap, HashMap};

pub(super) fn ladders(docs: &mut [drawings::SheetDocument], first: u32, increment: u32) -> Result<(), String> {
    if increment == 0 { return Err(crate::t!("Ladder reference increment must be positive").into_owned()); }
    let mut next = Some(first);
    for source in docs {
        let settings = drawing::read(&source.doc).schematic.settings;
        let (slots, handles, ambiguous) = drawing::id_slots_checked(&source.doc, &settings);
        if !ambiguous.is_empty() { return Err(crate::t!("Ambiguous ladder parts must be repaired before project renumbering").into_owned()); }
        let mut groups: Vec<(Record, u32, Vec<(Handle, Record)>)> = vec![];
        for (slot, handle) in slots.into_iter().zip(handles) {
            let Some(record) = slot.record.filter(|r| r.kind == "LADDER") else { continue };
            let mut identity = record.clone(); identity.remove(ocs_electrical::record::NAME);
            if let Some((_, _, parts)) = groups.iter_mut().find(|(r, instance, _)| *r == identity && *instance == slot.instance) {
                parts.push((handle, record));
            } else { groups.push((identity, slot.instance, vec![(handle, record)])); }
        }
        // Ordem CAD estável dentro da ordem de folhas do manifesto.
        groups.sort_by_key(|(_, _, parts)| parts.iter().map(|(h, _)| h.value()).min().unwrap_or(0));
        for (record, _, parts) in groups {
            let ladder = Ladder::from_record(&record).ok_or_else(|| crate::t!("Invalid ladder record in project drawing").into_owned())?;
            let first = next.ok_or_else(|| crate::t!("Ladder reference numbering overflow").into_owned())?;
            let last = increment.checked_mul(ladder.rungs.saturating_sub(1)).and_then(|n| first.checked_add(n))
                .ok_or_else(|| crate::t!("Ladder reference numbering overflow").into_owned())?;
            next = last.checked_add(increment);
            for (handle, mut record) in parts {
                let entity = source.doc.get_entity_mut(handle).ok_or_else(|| crate::t!("Ladder part disappeared during preparation").into_owned())?;
                if let EntityType::Text(text) = entity {
                    let old = text.value.parse::<u32>().map_err(|_| crate::t!("Invalid ladder reference text").into_owned())?;
                    let delta = old.checked_sub(ladder.first_ref).filter(|d| d % ladder.increment == 0)
                        .ok_or_else(|| crate::t!("Ladder reference text disagrees with its record").into_owned())?;
                    let rung = delta / ladder.increment;
                    if rung >= ladder.rungs { return Err(crate::t!("Ladder reference text disagrees with its record").into_owned()); }
                    text.value = (first + rung * increment).to_string();
                }
                // Mantém inalterados o GUID, os campos do autor, os nomes e a geometria.
                record.set("REF", first.to_string()); record.set("INC", increment.to_string());
                drawing::set_record(entity, &record);
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct WirePlan {
    pub networks: HashMap<(usize, usize), String>,
    pub signals: HashMap<(usize, u64), String>,
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i { parent[i] = parent[parent[i]]; i = parent[i]; } i
}

/// Reserva primeiro todo valor fixo, incluindo redes em folhas posteriores.
/// Códigos de sinal unem redes transitivamente; potenciais diferentes não podem
/// reivindicar o mesmo número, mesmo quando os dois números foram definidos como fixos pelo autor.
pub(super) fn wires(snapshots: &[drawing::Snapshot], arrows: &[(usize, Arrow)], start: u32) -> Result<WirePlan, String> {
    plan_wires(snapshots,arrows,start,false)
}

pub(super) fn wires_inherited(snapshots: &[drawing::Snapshot], arrows: &[(usize, Arrow)], start: u32) -> Result<WirePlan,String> {
    plan_wires(snapshots,arrows,start,true)
}

/// A operação pública respeita o modo de tag efetivo. Inícios sequenciais são
/// acompanhados por família/formato expandido; a alocação R usa o motor literalmente.
pub(super) fn tag(settings:&Settings,family:&str,reference:Option<u32>,taken:&std::collections::HashSet<String>,start:u32,counters:&mut HashMap<(String,String),Option<u32>>)->Result<String,String>{
    if settings.tag_mode==TagMode::LineRef{return Ok(ocs_electrical::tags::allocate(settings,family,reference,taken));}
    let key=(settings.tag_format.clone(),settings.expand(&settings.tag_format,family,"").to_ascii_uppercase());
    let next=counters.entry(key).or_insert(Some(start));
    loop{let n=next.ok_or_else(||crate::t!("Component numbering overflow").into_owned())?;
        *next=n.checked_add(1);let text=settings.expand(&settings.tag_format,family,&n.to_string());
        if !taken.contains(&text.to_ascii_uppercase()){return Ok(text);}
    }
}

fn plan_wires(snapshots: &[drawing::Snapshot], arrows: &[(usize, Arrow)], start: u32, inherited:bool) -> Result<WirePlan, String> {
    struct Net { sheet: usize, index: usize, fixed: Vec<String>, arrows: Vec<usize>, allocate:bool, anchor:(Option<u32>,ocs_electrical::geom::P2) }
    let mut nets = vec![];
    for (sheet, snapshot) in snapshots.iter().enumerate() {
        for (index, net) in snapshot.schematic.networks().iter().enumerate() {
            let contains = |at| net.wires.iter().any(|w| {
                let wire = &snapshot.schematic.wires[*w];
                ocs_electrical::geom::on_segment(at, wire.a, wire.b, 0.05)
            });
            let mut fixed: Vec<_> = snapshot.wire_numbers.iter().filter(|m| m.fixed && contains(m.at)).map(|m| m.text.clone()).collect();
            fixed.extend(net.wires.iter().filter_map(|w| snapshot.schematic.wires[*w].fixed.clone()));
            let numbered=snapshot.schematic.numbered(net);
            if !numbered&&fixed.is_empty(){continue;}
            let attached=arrows.iter().enumerate().filter(|(_, (i,a))|numbered&&*i==sheet&&!a.code.trim().is_empty()&&contains(a.at)).map(|(i,_)|i).collect();
            // Valores fixos continuam reservas mesmo em fios não alocados.
            nets.push(Net { sheet, index, fixed, arrows:attached, allocate:numbered&&(inherited||!net.pins.is_empty()),anchor:snapshot.schematic.anchor(net) });
        }
    }
    let mut parent: Vec<_> = (0..nets.len()).collect();
    let mut codes = BTreeMap::<String,Vec<(usize,usize)>>::new();
    for (i, net) in nets.iter().enumerate() {
        for &a in &net.arrows { codes.entry(arrows[a].1.code.trim().to_ascii_uppercase()).or_default().push((i,a)); }
    }
    for (code,entries) in codes {
        let sources:Vec<_>=entries.iter().copied().filter(|(_,a)|arrows[*a].1.kind==SignalKind::Source).collect();
        let identities:std::collections::BTreeSet<_>=sources.iter().map(|(_,a)|(arrows[*a].0,arrows[*a].1.key)).collect();
        if identities.len()>1{return Err(crate::tf!("Multiple signal sources for {}",code).into_owned());}
        if let Some(&(source,_))=sources.first(){
            if sources.iter().any(|(n,_)|*n!=source){return Err(crate::tf!("Signal {code} touches multiple unrelated wire networks").into_owned());}
            for (dest,a) in entries{if arrows[a].1.kind==SignalKind::Destination{
                let from=root(&mut parent,source);let to=root(&mut parent,dest);parent[to]=from;
            }}
        }
        // Destinos sem correspondência não são ligações elétricas (contrato do motor).
    }
    let mut assigned = HashMap::<usize, String>::new();
    let mut reserved = HashMap::<String, usize>::new();
    for (i, net) in nets.iter().enumerate() {
        let owner = root(&mut parent, i);
        for text in &net.fixed {
            if text.trim().is_empty() { return Err(crate::t!("Fixed wire number must not be empty").into_owned()); }
            let key = text.to_ascii_uppercase();
            if assigned.get(&owner).is_some_and(|v| !v.eq_ignore_ascii_case(text)) {
                return Err(crate::t!("Connected signal networks have conflicting fixed wire numbers").into_owned());
            }
            if reserved.get(&key).is_some_and(|previous| *previous != owner) {
                return Err(crate::tf!("Fixed wire number {text} is used by unrelated project networks").into_owned());
            }
            assigned.entry(owner).or_insert_with(|| text.clone()); reserved.insert(key, owner);
        }
    }
    let mut next = Some(start);
    let mut counters=HashMap::<(String,String,u32,u32),Option<u32>>::new();
    let mut plan = WirePlan::default();
    let mut order:Vec<_>=(0..nets.len()).filter(|i|nets[*i].allocate).collect();
    if inherited{order.sort_by(|a,b|{let a=&nets[*a];let b=&nets[*b];a.sheet.cmp(&b.sheet).then(a.anchor.0.unwrap_or(u32::MAX).cmp(&b.anchor.0.unwrap_or(u32::MAX))).then((-a.anchor.1.y).total_cmp(&-b.anchor.1.y)).then(a.anchor.1.x.total_cmp(&b.anchor.1.x))});}
    for i in order {
        let net=&nets[i];
        let owner = root(&mut parent, i);
        if !assigned.contains_key(&owner) {
            let canonical=if inherited{&nets[owner]}else{net};
            let settings = &snapshots[canonical.sheet].schematic.settings;
            if !settings.wire_format.contains("%N") { return Err(crate::t!("Wire number format must contain %N").into_owned()); }
            let mut chosen=None;
            if inherited&&settings.wire_mode==WireMode::LineRef{if let Some(reference)=canonical.anchor.0{
                let plain=settings.expand(&settings.wire_format,"",&reference.to_string());
                if !reserved.contains_key(&plain.to_ascii_uppercase()){chosen=Some(plain);}else{
                    chosen=settings.wire_suffixes.iter().map(|suffix|settings.expand(&settings.wire_format,"",&format!("{reference}{suffix}"))).find(|text|!reserved.contains_key(&text.to_ascii_uppercase()));
                }
            }}
            if chosen.is_none(){
                let first=if inherited&&settings.wire_mode==WireMode::LineRef{settings.wire_start}else{start};
                let increment=if inherited{settings.wire_increment}else{1};
                if increment==0{let key="WINC";return Err(crate::tf!("Invalid project update option: {key}").into_owned());}
                let key=(settings.wire_format.clone(),settings.expand(&settings.wire_format,"","").to_ascii_uppercase(),first,increment);
                let counter=if inherited{counters.entry(key).or_insert(Some(first))}else{&mut next};
                loop{let number=counter.ok_or_else(||crate::t!("Wire numbering overflow").into_owned())?;
                    *counter=number.checked_add(increment);let text=settings.expand(&settings.wire_format,"",&number.to_string());
                    if !reserved.contains_key(&text.to_ascii_uppercase()){chosen=Some(text);break;}
                }
            }
            let text=chosen.expect("reference or sequential allocation");reserved.insert(text.to_ascii_uppercase(),owner);assigned.insert(owner,text);
        }
        let text = assigned[&owner].clone();
        plan.networks.insert((net.sheet, net.index), text.clone());
    }
    for (i,net) in nets.iter().enumerate(){
        let owner=root(&mut parent,i);let Some(text)=assigned.get(&owner)else{continue;};
        for &a in &net.arrows{let (sheet,arrow)=&arrows[a];
            if plan.signals.insert((*sheet,arrow.key),text.clone()).is_some_and(|old|old!=*text){
                let code=arrow.code.trim();return Err(crate::tf!("Signal {code} touches multiple unrelated wire networks").into_owned());
            }
        }
    }
    Ok(plan)
}
