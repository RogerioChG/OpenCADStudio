//! Entradas de geração resolvidas pelos mesmos auxiliares do Model que a renderização direta
//! de TABLE. Isto é só a projection4; a projection3 é mantida à parte.
use super::*;
use document::objects::{ObjectType, RowCellStyle, NamedTableCellStyle};
use serde_json::{json,Value};

pub(super) fn named_row<'a>(t:&Table,style:Option<&'a document::objects::TableStyle>,row:usize)->Option<&'a NamedTableCellStyle> {
    let style=style?;
    let role=super::super::row_role_kind(t,super::super::resolved_title_suppressed(t,Some(style)),super::super::resolved_header_suppressed(t,Some(style)),row);
    let name=match role {0=>document::objects::TITLE_CELL_STYLE,1=>document::objects::HEADER_CELL_STYLE,_=>document::objects::DATA_CELL_STYLE};
    (t.rows[row].style_id!=0).then(||style.cell_style_by_id(t.rows[row].style_id)).flatten().or_else(||style.cell_style(name))
}
pub(super) fn row_style(t:&Table,doc:&Document,row:usize,col:usize)->Option<RowCellStyle> {
    let style=super::super::effective_table_style(t,doc)?;
    let id=if t.rows[row].cells[col].style_id!=0 {t.rows[row].cells[col].style_id} else {t.columns[col].style_id};
    if let Some(named)=(id!=0).then(||style.cell_style_by_id(id)).flatten() {return Some(named.cell_style.to_row_style());}
    if let Some(named)=named_row(t,Some(style),row) {return Some(named.cell_style.to_row_style());}
    let role=super::super::row_role_kind(t,super::super::resolved_title_suppressed(t,Some(style)),super::super::resolved_header_suppressed(t,Some(style)),row);
    Some(match role {0=>style.title_row_style.clone(),1=>style.header_row_style.clone(),_=>style.data_row_style.clone()})
}
pub(super) fn common(t:&Table,doc:&Document)->Value {
    let style=super::super::effective_table_style(t,doc);
    json!({"engine":"F1-effective-layout-v1","horizontal":t.horizontal_direction,"normal":t.normal,
        "columns":t.columns.iter().map(|c|c.width).collect::<Vec<_>>(),"merges":t.merged_ranges,
        "flow_up":super::super::resolved_flow_up(t,style),"title":super::super::resolved_title_suppressed(t,style),
        "header":super::super::resolved_header_suppressed(t,style),"break_options":t.break_options,
        "break_flow":t.break_flow_direction,"break_spacing":super::super::resolved_break_spacing(t,doc),
        "breaks":t.break_data,"break_ranges":t.break_ranges,
        "legacy_borders":[t.legacy_border_colors,t.legacy_border_line_weights,t.legacy_border_visibility],
        "style_conservative":style.map(|s|style_conservative(s,doc))})
}
pub(super) fn row_image(t:&Table,doc:&Document,row:usize,col:usize)->Value {
    let style=super::super::effective_table_style(t,doc);
    let selected=row_style(t,doc,row,col);
    let mut image=serde_json::to_value(&selected).unwrap_or(Value::Null);
    if let Some(obj)=image.as_object_mut() {
        let handle=super::super::row_style_text_style(doc,selected.as_ref());
        let text=handle.and_then(|h|doc.text_styles.iter().find(|s|s.handle==h)).map(|s|(s.handle,&s.name));
        // O resolvedor, não uma grafia ausente/bruta da referência, é dono da identidade.
        obj.insert("text_style_handle".into(),json!(text));
        obj.remove("text_style_name");
    }
    let margins=margins(t,doc,row);
    let unresolved=|id:i32| if id!=0 && style.and_then(|s|s.cell_style_by_id(id)).is_none() {Some(id)}else{None};
    json!({"format":image,"margins":margins,"edges":edges(t,doc,row,col),
        "unresolved_ids":[unresolved(t.rows[row].style_id),unresolved(t.columns[col].style_id),unresolved(t.rows[row].cells[col].style_id)],
        "opaque_overrides":[opaque_override(t.base_style.as_ref()),opaque_override(t.rows[row].style.as_ref()),
            opaque_override(t.columns[col].style.as_ref()),opaque_override(t.rows[row].cells[col].style.as_ref())]})
}
// Mantém distintas as palavras não suportadas mesmo quando o renderizador hoje
// passa direto por elas. As propriedades conhecidas já estão resolvidas na imagem de geração.
fn opaque_override(style:Option<&CellStyle>)->Value {
    let Some(s)=style else {return json!(null);};
    let property_unknown=s.property_flags.bits() & !P::all().bits();
    let override_unknown=if s.legacy_override_bits {s.override_flags & !0x3f}else{s.override_flags & !(P::all().bits() as i32)};
    let words=(property_unknown,override_unknown,s.content_format_override_flags,s.content_property_flags,
        s.layout_flags.bits(),s.margin_override_flags & !1);
    if words==(0,0,0,0,0,0) {json!(null)} else {json!(words)}
}
fn style_conservative(style:&document::objects::TableStyle,doc:&Document)->Value {
    use document::objects::{TableCellStyleData,TableContentFormat};
    // O write_table_style do objects.rs do DWG remove explicitamente STALE_TABLE_STYLE_FLAG
    // (8). Bits1/2 e FLOW_UP têm efeitos resolvidos acima. Nenhum outro bit é alias.
    let flags=style.flags.bits() & !(1|2|8);
    let shadow_flags=style.modern_unknown_long1 & !(1|2|8);
    let factory_base=NamedTableCellStyle {id:4,style_type:2,name:"Table".into(),cell_style:TableCellStyleData {
        style_type:5,data_flags:1,merge_flags:if style.flow_direction==document::objects::TableFlowDirection::Up {TableCellStyleData::FLOW_UP}else{0},
        background_color:document::Color::None,content_layout:1,
        content_format:TableContentFormat {value_data_type:512,block_scale:1.,cell_alignment:1,content_color:document::Color::ByBlock,text_height:0.18,..TableContentFormat::default()},
        margin_override_flags:1,vertical_margin:style.vertical_margin,horizontal_margin:style.horizontal_margin,
        bottom_margin:style.vertical_margin,right_margin:style.horizontal_margin,horizontal_spacing:0.18,vertical_spacing:0.18,
        ..TableCellStyleData::default()}};
    // Uma base moderna ausente é sintetizada pelo gravador com esta imagem de fábrica
    // exata. Só essa imagem é um alias; todos os dados personalizados sobrevivem.
    let base=style.modern_style.as_ref().filter(|s|**s!=factory_base);
    let mut factory_rows=style.clone();factory_rows.modern_overrides.clear();
    factory_rows.ensure_cell_styles(|row|super::super::row_style_text_style(doc,Some(row))
        .or_else(||doc.text_styles.iter().find(|s|s.name.eq_ignore_ascii_case("Standard")).map(|s|s.handle)).unwrap_or(Handle::NULL));
    let rows=if style.modern_overrides.is_empty() || style.modern_overrides==factory_rows.modern_overrides {None}else{Some(&style.modern_overrides)};
    json!({"identity":(style.handle,style.owner_handle,&style.name),"flags":flags,"shadow_flags":shadow_flags,
        "byte":style.modern_unknown_byte,"long2":style.modern_unknown_long2,"template":style.modern_cell_style_handle,
        "annotative":style.annotative,"custom_base":base,"custom_named":rows})
}
pub(super) fn margins(t:&Table,doc:&Document,row:usize)->(f64,f64) {
    let style=super::super::effective_table_style(t,doc);
    named_row(t,style,row).and_then(|n|n.cell_style.margins()).unwrap_or_else(||super::super::resolved_table_margins(t,style))
}
// Escolhas semânticas de borda não quantizadas da cadeia de quatro arestas do tessellate_table.
fn edges(t:&Table,doc:&Document,row:usize,col:usize)->Vec<Value> {
    use document::entities::table::{CellEdgeFlags as E,BorderType};
    let style=super::super::effective_table_style(t,doc);let named=named_row(t,style,row);
    let selected=row_style(t,doc,row,col);let cell=&t.rows[row].cells[col];
    let span=super::super::merged_owner_and_span(t,row,col).unwrap_or((row,col,row,col));
    let above=row>0&&named_row(t,style,row-1).map(|n|n.id)==named.map(|n|n.id);
    let below=span.2+1<t.rows.len()&&named_row(t,style,span.2+1).map(|n|n.id)==named.map(|n|n.id);
    (0..4).map(|edge|{
        let flag=match edge {0=>E::TOP,1=>E::RIGHT,2=>E::BOTTOM,_=>E::LEFT};
        if let Some(s)=super::super::style_for_border(t,&t.rows[row],col,cell,flag) {
            let b=match edge {0=>&s.top_border,1=>&s.right_border,2=>&s.bottom_border,_=>&s.left_border};
            return json!({"visible":!b.invisible,"color":picture_fill_color(b.color),"weight":weight(b.line_weight),
                "spacing":if b.border_type==BorderType::Double {b.double_spacing}else{0.0},"line":line(doc,b.line_type_handle)});
        }
        if let Some(n)=named {
            let mask=match edge {0 if above=>2,0=>1,2 if below=>2,2=>4,1 if span.3+1<t.columns.len()=>16,1=>32,_ if col>0=>16,_=>8};
            let g=n.cell_style.grid(mask);
            return json!({"visible":!n.cell_style.edge_hidden(mask),"color":g.map_or(document::Color::ByBlock,|g|picture_fill_color(g.border.color)),
                "weight":g.map_or(json!("entity"),|g|weight(g.border.line_weight)),
                "spacing":g.filter(|g|g.border.border_type==document::objects::TableBorderType::Double).map_or(0.0,|g|g.border.double_line_spacing),
                "line":line(doc,g.map(|g|g.line_type).filter(|h|!h.is_null()))});
        }
        if let Some(s)=selected.as_ref() {
            let b=match edge {0=>&s.top_border,1=>&s.right_border,2=>&s.bottom_border,_=>&s.left_border};
            return json!({"visible":!b.is_invisible,"color":picture_fill_color(b.color),"weight":weight(b.line_weight),"spacing":0.0,"line":line(doc,None)});
        }
        json!({"visible":true,"color":document::Color::ByBlock,"weight":"entity","spacing":0.0,"line":line(doc,None)})
    }).collect()
}
fn weight(w:document::types::LineWeight)->Value {
    match w {document::types::LineWeight::Value(v) if v>=0=>json!(v),_=>json!("entity")}
}
fn line(doc:&Document,h:Option<Handle>)->Value {
    match h.filter(|h|!h.is_null()) {Some(h)=>json!({"handle":h,"definition":doc.line_types.iter().find(|l|l.handle==h)}),None=>json!(null)}
}
pub(super) fn layer_image(doc:&Document,layer:&document::tables::Layer)->Option<Value> {
    let mut image=serde_json::to_value(layer).ok()?;
    let map=image.as_object_mut()?;
    // O plot_occurrence_style resolve nulo e a entrada Normal do dicionário
    // para o mesmo estilo nomeado; referências não nulas não resolvidas continuam distintas.
    let h=layer.plotstyle_handle;
    let entries=|h|match doc.objects.get(&h)? {
        ObjectType::Dictionary(d)=>Some(d.entries.as_slice()),ObjectType::DictionaryWithDefault(d)=>Some(d.entries.as_slice()),_=>None,
    };
    let root=match doc.objects.get(&doc.header.named_objects_dict_handle) {Some(ObjectType::Dictionary(d))=>Some(d),_=>None};
    let dictionary=root.and_then(|d|d.get("ACAD_PLOTSTYLENAME"));
    let name=dictionary.and_then(entries).or_else(||entries(doc.header.acad_plotstylename_dict_handle))
        .and_then(|e|e.iter().find(|(_,handle)|*handle==h)).map(|(name,_)|name.as_str());
    map.insert("plotstyle_handle".into(),if h.is_null(){json!({"name":"Normal"})}else if let Some(name)=name {json!({"name":name})}else{json!({"unresolved":h})});
    map.insert("material_resource".into(),json!(doc.objects.get(&layer.material)));
    Some(image)
}
