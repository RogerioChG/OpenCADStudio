use super::*;

// Usa registros de tabela reais. As expectativas abaixo são valores literais do cabeçalho, não
// resultados do resolvedor de equivalência do produtor.
fn fixture() -> (Document, DimStyle, Handle, String, Handle, String) {
    let mut doc = Document::new();
    let standard = doc.text_styles.iter()
        .find(|record| record.name.eq_ignore_ascii_case("Standard"))
        .expect("Document::new supplies Standard").clone();
    assert!(!standard.handle.is_null());
    let mut other = standard.clone();
    other.handle = doc.allocate_handle();
    other.name = "IndependentOtherTextStyle".into();
    assert_ne!(other.handle, standard.handle);
    doc.text_styles.add(other.clone()).unwrap();
    assert!(!doc.text_styles.iter().any(|record| record.handle == Handle::new(u64::MAX)));
    let mut style = doc.dim_styles.iter().next().unwrap().clone();
    style.dimtxsty_handle = standard.handle;
    style.dimtxsty = standard.name.clone();
    // Estabiliza as outras variáveis de cota antes de selecionar um par literal.
    write_header_dim_vars(&mut doc, &style);
    (doc, style, standard.handle, standard.name, other.handle, other.name)
}

#[test]
fn equivalent_textstyle_literal_survives_while_real_or_invalid_references_take_write_path() {
    // Mesmo registro real, representação literal NULL/Standard do cabeçalho.
    let (mut doc, style, _, name, _, _) = fixture();
    doc.header.dim_text_style_handle = Handle::NULL;
    doc.header.dim_text_style_name = name.clone();
    let before = doc.header.clone();
    write_header_dim_vars(&mut doc, &style);
    assert_eq!(doc.header, before, "equivalent resolved style must preserve the whole header");

    // A representação válida inversa também nomeia o mesmo registro de tabela.
    let (mut doc, mut style, standard_again, name_again, _, _) = fixture();
    doc.header.dim_text_style_handle = standard_again;
    doc.header.dim_text_style_name = name_again.clone();
    style.dimtxsty_handle = Handle::NULL;
    style.dimtxsty = name_again;
    let before = doc.header.clone();
    write_header_dim_vars(&mut doc, &style);
    assert_eq!(doc.header, before, "a named desired reference to the same record is a no-op");

    // Um registro válido e realmente diferente precisa substituir o par literal.
    let (mut doc, mut style, _, name, other, other_name) = fixture();
    doc.header.dim_text_style_handle = Handle::NULL;
    doc.header.dim_text_style_name = name;
    let mut expected = doc.header.clone();
    expected.dim_text_style_handle = other;
    expected.dim_text_style_name = other_name.clone();
    style.dimtxsty_handle = other;
    style.dimtxsty = other_name;
    write_header_dim_vars(&mut doc, &style);
    assert_eq!(doc.header, expected, "real override changes only the intended text-style pair");

    // Pares inválidos do cabeçalho não podem obter equivalência de mesmo registro nem só
    // pelo nome nem só pelo identificador. Um estilo desejado válido os substitui.
    for arm in 0..4 {
        let (mut doc, style, standard, standard_name, other, other_name) = fixture();
        let (handle, literal_name) = match arm {
            0 => (Handle::new(u64::MAX), standard_name.clone()),
            1 => (standard, other_name),
            2 => (Handle::NULL, "MissingIndependentTextStyle".into()),
            _ => (other, standard_name.clone()),
        };
        doc.header.dim_text_style_handle = handle;
        doc.header.dim_text_style_name = literal_name;
        let mut expected = doc.header.clone();
        expected.dim_text_style_handle = standard;
        expected.dim_text_style_name = standard_name;
        write_header_dim_vars(&mut doc, &style);
        assert_eq!(doc.header, expected, "invalid header pair arm {arm} must take the write path");
    }

    // Se o par desejado for conflitante, ele não pode autorizar a preservação de um
    // literal válido do cabeçalho. Isto afirma a busca por identificador do gravador existente;
    // não prescreve uma nova política de reparo de referências inválidas.
    let (mut doc, mut style, standard, name, _, other_name) = fixture();
    doc.header.dim_text_style_handle = Handle::NULL;
    doc.header.dim_text_style_name = name.clone();
    let mut expected = doc.header.clone();
    expected.dim_text_style_handle = standard;
    expected.dim_text_style_name = name;
    style.dimtxsty_handle = standard;
    style.dimtxsty = other_name;
    write_header_dim_vars(&mut doc, &style);
    assert_eq!(doc.header, expected, "conflicting desired name cannot grant equivalence");

    // Verifica a mesma restrição para um identificador desejado órfão. Preserva o
    // comportamento de gravação anterior em vez de inventar semântica de formato/zero.
    let (mut doc, mut style, _, name, _, _) = fixture();
    doc.header.dim_text_style_handle = Handle::NULL;
    doc.header.dim_text_style_name = name.clone();
    let orphan = Handle::new(u64::MAX);
    let mut expected = doc.header.clone();
    expected.dim_text_style_handle = orphan;
    expected.dim_text_style_name = name.clone();
    style.dimtxsty_handle = orphan;
    style.dimtxsty = name;
    write_header_dim_vars(&mut doc, &style);
    assert_eq!(doc.header, expected, "orphan desired handle cannot grant equivalence");
}
