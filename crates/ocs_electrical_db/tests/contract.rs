//! Uma bateria de contrato, executada contra todo backend.
//!
//! Cada backend fornece um [`Harness`] que cria armazenamentos e os
//! "reabre": o harness de memória faz ida e volta por um instantâneo, o
//! harness SQLite fecha o arquivo e o abre de novo. Um teste só passa em um
//! backend se passar em todos eles.

use ocs_electrical_db::*;

fn g(n: u128) -> Guid {
    Guid::from_u128(n)
}

fn props(pairs: &[(&str, &str)]) -> Properties {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

trait Harness {
    type L: LogicalStore;
    type C: CatalogStore;
    type I: IndexStore;

    fn durability(&self) -> Durability;
    fn logical(&mut self, project: &Guid) -> Self::L;
    fn reopen_logical(&mut self, store: Self::L) -> Self::L;
    fn catalog(&mut self, catalog: &Guid, name: &str) -> Self::C;
    fn reopen_catalog(&mut self, store: Self::C) -> Self::C;
    fn index(&mut self, project: &Guid) -> Self::I;
    fn reopen_index(&mut self, store: Self::I) -> Self::I;
}

struct MemoryHarness;

impl Harness for MemoryHarness {
    type L = MemoryLogicalStore;
    type C = MemoryCatalogStore;
    type I = MemoryIndexStore;

    fn durability(&self) -> Durability {
        Durability::Session
    }
    fn logical(&mut self, project: &Guid) -> Self::L {
        MemoryLogicalStore::new(project.clone())
    }
    fn reopen_logical(&mut self, store: Self::L) -> Self::L {
        MemoryLogicalStore::from_snapshot(&store.to_snapshot()).unwrap()
    }
    fn catalog(&mut self, catalog: &Guid, name: &str) -> Self::C {
        MemoryCatalogStore::new(catalog.clone(), name)
    }
    fn reopen_catalog(&mut self, store: Self::C) -> Self::C {
        MemoryCatalogStore::from_snapshot(&store.to_snapshot()).unwrap()
    }
    fn index(&mut self, project: &Guid) -> Self::I {
        MemoryIndexStore::new(project.clone())
    }
    fn reopen_index(&mut self, store: Self::I) -> Self::I {
        MemoryIndexStore::from_snapshot(&store.to_snapshot()).unwrap()
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct SqliteHarness {
    dir: tempfile::TempDir,
    project: Option<Guid>,
}

#[cfg(not(target_arch = "wasm32"))]
impl SqliteHarness {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            project: None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Harness for SqliteHarness {
    type L = SqliteLogicalStore;
    type C = SqliteCatalogStore;
    type I = SqliteIndexStore;

    fn durability(&self) -> Durability {
        Durability::Durable
    }
    fn logical(&mut self, project: &Guid) -> Self::L {
        SqliteLogicalStore::create(self.dir.path().join("p.ocep.data.db"), project).unwrap()
    }
    fn reopen_logical(&mut self, store: Self::L) -> Self::L {
        let path = store.path().to_owned();
        store.close().unwrap();
        SqliteLogicalStore::open(path).unwrap()
    }
    fn catalog(&mut self, catalog: &Guid, name: &str) -> Self::C {
        SqliteCatalogStore::create(self.dir.path().join("catalogo.db"), catalog, name).unwrap()
    }
    fn reopen_catalog(&mut self, store: Self::C) -> Self::C {
        let path = store.path().to_owned();
        store.close().unwrap();
        SqliteCatalogStore::open(path).unwrap()
    }
    fn index(&mut self, project: &Guid) -> Self::I {
        self.project = Some(project.clone());
        SqliteIndexStore::open(self.dir.path().join("p.ocep.db"), project).unwrap()
    }
    fn reopen_index(&mut self, store: Self::I) -> Self::I {
        let path = store.path().to_owned();
        store.close().unwrap();
        SqliteIndexStore::open(path, self.project.as_ref().unwrap()).unwrap()
    }
}

// ---------------------------------------------------------------------------
// Fixtures (dados de teste)
// ---------------------------------------------------------------------------

fn device(n: u128, refdes: &str, main: Option<u128>) -> Device {
    Device {
        guid: g(n),
        refdes: refdes.into(),
        main_function: main.map(g),
        properties: props(&[("note", "spare coil")]),
    }
}

fn function(n: u128, device: Option<u128>, placement: Placement) -> Function {
    Function {
        guid: g(n),
        device: device.map(g),
        definition: "coil".into(),
        role: FunctionRole::Main,
        placement,
        properties: Properties::new(),
    }
}

fn part(n: u128, manufacturer: &str, catalog: &str, family: &str, description: &str) -> Part {
    Part {
        guid: g(n),
        family: family.into(),
        manufacturer: manufacturer.into(),
        catalog: catalog.into(),
        assembly_code: String::new(),
        description: description.into(),
        attributes: props(&[("RATING", "24VDC")]),
    }
}

fn object(n: u128, sheet: u128, function: Option<u128>, tag: &str) -> IndexedObject {
    IndexedObject {
        guid: g(n),
        sheet: g(sheet),
        function: function.map(g),
        kind: "component".into(),
        tag: tag.into(),
        attributes: props(&[("DESC1", "MOTOR")]),
    }
}

fn sheet(n: u128, hash: &str, objects: Vec<IndexedObject>) -> SheetIndex {
    SheetIndex {
        source: SheetSource {
            sheet: g(n),
            content_hash: hash.into(),
            mtime_ms: 1_700_000_000_000 + n as i64,
        },
        objects,
    }
}

fn logical_snapshot(store: &impl LogicalStore) -> String {
    format!(
        "{:?}",
        (
            store.properties().unwrap(),
            store.devices().unwrap(),
            store.functions().unwrap(),
            store.tasks().unwrap(),
            store.decisions().unwrap(),
            store
                .devices()
                .unwrap()
                .iter()
                .map(|d| store.part_assignments(&d.guid).unwrap())
                .collect::<Vec<_>>(),
        )
    )
}

// ---------------------------------------------------------------------------
// Armazenamento lógico
// ---------------------------------------------------------------------------

fn logical_round_trip_survives_reopen<H: Harness>(h: &mut H) {
    let project = g(100);
    let mut store = h.logical(&project);
    assert_eq!(store.kind(), DbKind::Logical);
    assert_eq!(store.data_class(), DataClass::Permanent);
    assert_eq!(store.durability(), h.durability());
    assert_eq!(store.schema_version(), 1);

    let placed = Placement::Placed {
        sheet: g(500),
        representation: g(501),
    };
    let task = PendingTask {
        op_id: g(900),
        kind: "place_function".into(),
        state: TaskState::DrawingApplied,
        objects: vec![g(2), g(501)],
        expected_revisions: props(&[(g(500).as_str(), "rev-7")]),
        payload: r#"{"at":[10,20]}"#.into(),
    };
    let decision = MessageDecision {
        code: "AUD001".into(),
        object: g(2),
        state: DecisionState::Accepted,
        justification: "spare by design".into(),
    };
    store
        .apply(&[
            LogicalOp::SetProperty {
                key: "title".into(),
                value: Some("Planta Á".into()),
            },
            // Dispositivo antes da sua função principal, num mesmo lote.
            LogicalOp::PutDevice(device(1, "-K1", Some(2))),
            LogicalOp::PutFunction(function(2, Some(1), Placement::Unplaced)),
            LogicalOp::PutFunction(Function {
                role: FunctionRole::Aux,
                definition: "contact.no".into(),
                ..function(3, Some(1), placed.clone())
            }),
            LogicalOp::PutFunction(function(4, None, Placement::Unplaced)),
            LogicalOp::SetPartAssignments {
                device: g(1),
                parts: vec![
                    PartRef {
                        catalog_id: g(700),
                        part_id: g(701),
                        quantity: 1,
                    },
                    PartRef {
                        catalog_id: g(700),
                        part_id: g(702),
                        quantity: 3,
                    },
                ],
            },
            LogicalOp::PutTask(task.clone()),
            LogicalOp::PutDecision(decision.clone()),
        ])
        .unwrap();
    let before = logical_snapshot(&store);

    let store = h.reopen_logical(store);
    assert_eq!(store.project_id().unwrap(), project);
    assert_eq!(logical_snapshot(&store), before);
    assert_eq!(store.property("title").unwrap().as_deref(), Some("Planta Á"));
    assert_eq!(store.device(&g(1)).unwrap(), Some(device(1, "-K1", Some(2))));
    assert_eq!(store.function(&g(3)).unwrap().unwrap().placement, placed);
    assert_eq!(
        store
            .functions_of_device(&g(1))
            .unwrap()
            .iter()
            .map(|f| f.guid.clone())
            .collect::<Vec<_>>(),
        vec![g(2), g(3)]
    );
    assert_eq!(store.part_assignments(&g(1)).unwrap()[1].quantity, 3);
    assert_eq!(store.task(&g(900)).unwrap(), Some(task));
    assert_eq!(store.decisions().unwrap(), vec![decision]);
    assert!(store.part_assignments(&g(4)).unwrap().is_empty());
}

fn logical_batch_is_all_or_nothing<H: Harness>(h: &mut H) {
    let mut store = h.logical(&g(100));
    store.apply(&[LogicalOp::PutDevice(device(1, "-K1", None))]).unwrap();
    let before = logical_snapshot(&store);
    let error = store
        .apply(&[
            LogicalOp::SetProperty {
                key: "title".into(),
                value: Some("x".into()),
            },
            LogicalOp::PutDevice(device(5, "-K5", None)),
            LogicalOp::PutFunction(function(6, Some(1), Placement::Unplaced)),
            LogicalOp::DeleteTask(g(999)),
        ])
        .unwrap_err();
    assert!(matches!(error, StoreError::NotFound { what: "task", .. }), "{error:?}");
    assert_eq!(logical_snapshot(&store), before);
    let store = h.reopen_logical(store);
    assert_eq!(logical_snapshot(&store), before);
}

fn logical_dependents_are_explicit<H: Harness>(h: &mut H) {
    let mut store = h.logical(&g(100));
    store
        .apply(&[
            LogicalOp::PutDevice(device(1, "-K1", None)),
            LogicalOp::PutFunction(function(2, Some(1), Placement::Unplaced)),
            LogicalOp::SetPartAssignments {
                device: g(1),
                parts: vec![PartRef {
                    catalog_id: g(700),
                    part_id: g(701),
                    quantity: 1,
                }],
            },
        ])
        .unwrap();

    // A função aponta para um dispositivo inexistente.
    assert!(matches!(
        store.apply(&[LogicalOp::PutFunction(function(3, Some(77), Placement::Unplaced))]),
        Err(StoreError::Conflict(_))
    ));
    // Um dispositivo com funções não pode sair.
    assert!(matches!(store.apply(&[LogicalOp::DeleteDevice(g(1))]), Err(StoreError::Conflict(_))));
    // Apagar a função antes, no mesmo lote, é permitido; as peças saem junto com o dispositivo.
    store
        .apply(&[LogicalOp::DeleteFunction(g(2)), LogicalOp::DeleteDevice(g(1))])
        .unwrap();
    assert!(store.device(&g(1)).unwrap().is_none());
    assert!(store.part_assignments(&g(1)).unwrap().is_empty());

    for op in [
        LogicalOp::DeleteDevice(g(1)),
        LogicalOp::DeleteFunction(g(2)),
        LogicalOp::DeleteTask(g(3)),
        LogicalOp::DeleteDecision {
            code: "AUD001".into(),
            object: g(2),
        },
    ] {
        assert!(matches!(store.apply(&[op]), Err(StoreError::NotFound { .. })));
    }
    // Remover uma propriedade ausente não é erro.
    store
        .apply(&[LogicalOp::SetProperty {
            key: "absent".into(),
            value: None,
        }])
        .unwrap();
}

fn part_assignments_are_validated<H: Harness>(h: &mut H) {
    let mut store = h.logical(&g(100));
    store.apply(&[LogicalOp::PutDevice(device(1, "-K1", None))]).unwrap();
    let one = |quantity| PartRef {
        catalog_id: g(700),
        part_id: g(701),
        quantity,
    };
    assert!(matches!(
        store.apply(&[LogicalOp::SetPartAssignments {
            device: g(1),
            parts: vec![one(0)],
        }]),
        Err(StoreError::Invalid(_))
    ));
    assert!(matches!(
        store.apply(&[LogicalOp::SetPartAssignments {
            device: g(1),
            parts: vec![one(1); 51],
        }]),
        Err(StoreError::Invalid(_))
    ));
    assert!(matches!(
        store.apply(&[LogicalOp::SetPartAssignments {
            device: g(2),
            parts: vec![one(1)],
        }]),
        Err(StoreError::NotFound { .. })
    ));
    store
        .apply(&[LogicalOp::SetPartAssignments {
            device: g(1),
            parts: vec![one(1); 50],
        }])
        .unwrap();
    store
        .apply(&[LogicalOp::SetPartAssignments {
            device: g(1),
            parts: vec![],
        }])
        .unwrap();
    assert!(store.part_assignments(&g(1)).unwrap().is_empty());
}

/// Reprodução 1 do revisor: um dispositivo que aponta uma função principal inexistente.
fn main_function_must_exist<H: Harness>(h: &mut H) {
    let mut store = h.logical(&g(100));
    let error = store
        .apply(&[LogicalOp::PutDevice(device(1, "-K1", Some(999)))])
        .unwrap_err();
    assert!(matches!(error, StoreError::Conflict(_)), "{error:?}");
    assert!(store.devices().unwrap().is_empty(), "the batch must leave nothing behind");

    // Uma função principal de outro dispositivo também é recusada.
    store
        .apply(&[
            LogicalOp::PutDevice(device(1, "-K1", None)),
            LogicalOp::PutDevice(device(5, "-K5", None)),
            LogicalOp::PutFunction(function(6, Some(5), Placement::Unplaced)),
        ])
        .unwrap();
    assert!(matches!(
        store.apply(&[LogicalOp::PutDevice(device(1, "-K1", Some(6)))]),
        Err(StoreError::Conflict(_))
    ));
    assert_eq!(store.device(&g(1)).unwrap().unwrap().main_function, None);
}

/// Reprodução 2 do revisor: a função principal deixa seu dispositivo sem
/// que outra seja eleita.
fn main_function_cannot_leave_its_device<H: Harness>(h: &mut H) {
    let mut store = h.logical(&g(100));
    // A função antes de ser eleita como principal do seu dispositivo, num mesmo lote.
    store
        .apply(&[
            LogicalOp::PutDevice(device(1, "-K1", None)),
            LogicalOp::PutFunction(function(2, Some(1), Placement::Unplaced)),
            LogicalOp::PutDevice(device(1, "-K1", Some(2))),
            LogicalOp::PutDevice(device(5, "-K5", None)),
        ])
        .unwrap();
    let before = logical_snapshot(&store);

    for moved in [None, Some(5)] {
        let error = store
            .apply(&[LogicalOp::PutFunction(function(2, moved, Placement::Unplaced))])
            .unwrap_err();
        assert!(matches!(error, StoreError::Conflict(_)), "{error:?}");
        assert_eq!(logical_snapshot(&store), before);
    }
    assert!(matches!(store.apply(&[LogicalOp::DeleteFunction(g(2))]), Err(StoreError::Conflict(_))));
    assert_eq!(logical_snapshot(&store), before);

    // Eleger outra função principal no mesmo lote torna ambas válidas.
    store
        .apply(&[
            LogicalOp::PutFunction(function(3, Some(1), Placement::Unplaced)),
            LogicalOp::PutFunction(function(2, None, Placement::Unplaced)),
            LogicalOp::PutDevice(device(1, "-K1", Some(3))),
        ])
        .unwrap();
    store
        .apply(&[LogicalOp::PutDevice(device(1, "-K1", None)), LogicalOp::DeleteFunction(g(3))])
        .unwrap();
    let store = h.reopen_logical(store);
    assert_eq!(store.device(&g(1)).unwrap().unwrap().main_function, None);
    assert_eq!(store.function(&g(2)).unwrap().unwrap().device, None);
}

// ---------------------------------------------------------------------------
// Catálogo
// ---------------------------------------------------------------------------

fn catalog_round_trip_and_revision<H: Harness>(h: &mut H) {
    let mut catalog = h.catalog(&g(700), "Generic");
    assert_eq!(catalog.data_class(), DataClass::Permanent);
    assert_eq!(catalog.durability(), h.durability());
    assert_eq!(catalog.catalog_info().unwrap().revision, 0);
    catalog
        .apply(&[
            CatalogOp::PutPart(part(1, "ACME", "CR-24", "CR", "Relay 24 V coil")),
            CatalogOp::PutPart(part(2, "ACME", "CR-120", "CR", "Relay 120 V coil")),
            CatalogOp::PutPart(part(3, "Zeta", "PB-1", "PB", "Push button, green")),
        ])
        .unwrap();
    catalog.apply(&[CatalogOp::SetName("Genérico".into())]).unwrap();
    catalog.apply(&[]).unwrap(); // lote vazio: sem incremento de revisão

    let mut catalog = h.reopen_catalog(catalog);
    let info = catalog.catalog_info().unwrap();
    assert_eq!((info.catalog_id, info.name.as_str(), info.revision), (g(700), "Genérico", 2));
    assert_eq!(catalog.part_count().unwrap(), 3);
    assert_eq!(catalog.part(&g(3)).unwrap(), Some(part(3, "Zeta", "PB-1", "PB", "Push button, green")));

    // Duplicata (fabricante, catálogo, código de montagem) sob outro GUID.
    let error = catalog
        .apply(&[
            CatalogOp::PutPart(part(4, "Other", "X", "CR", "")),
            CatalogOp::PutPart(part(5, "ACME", "CR-24", "CR", "dup")),
        ])
        .unwrap_err();
    assert!(matches!(error, StoreError::Conflict(_)), "{error:?}");
    assert_eq!(catalog.part_count().unwrap(), 3);
    assert_eq!(catalog.catalog_info().unwrap().revision, 2);

    // Substituir uma peça sob o próprio GUID é permitido.
    catalog
        .apply(&[CatalogOp::PutPart(part(1, "ACME", "CR-24", "CR", "Relay 24 VDC coil"))])
        .unwrap();
    assert!(matches!(
        catalog.apply(&[CatalogOp::DeletePart(g(99))]),
        Err(StoreError::NotFound { .. })
    ));
    catalog.apply(&[CatalogOp::DeletePart(g(2))]).unwrap();
    assert_eq!(catalog.part_count().unwrap(), 2);
    assert_eq!(catalog.catalog_info().unwrap().revision, 4);
}

fn catalog_queries_fold_ascii_case<H: Harness>(h: &mut H) {
    let mut catalog = h.catalog(&g(700), "Generic");
    catalog
        .apply(&[
            CatalogOp::PutPart(part(1, "ACME", "CR-24", "CR", "Relay 24 V coil")),
            CatalogOp::PutPart(part(2, "ACME", "CR-120", "CR", "Relay 120 V coil")),
            CatalogOp::PutPart(part(3, "Zeta", "PB-1", "PB", "Push button, green")),
            CatalogOp::PutPart(part(4, "acme", "PB-9", "PB", "Push button, red")),
        ])
        .unwrap();
    let ids = |query: PartQuery| -> Vec<Guid> {
        catalog
            .find_parts(&query)
            .unwrap()
            .into_iter()
            .map(|p| p.guid)
            .collect()
    };
    // Reprodução do revisor: fabricante gravado como ACME, consultado como acme.
    assert_eq!(
        ids(PartQuery {
            manufacturer: Some("acme".into()),
            ..Default::default()
        }),
        vec![g(2), g(1), g(4)]
    );
    assert_eq!(
        ids(PartQuery {
            family: Some("cr".into()),
            ..Default::default()
        }),
        vec![g(2), g(1)]
    );
    assert_eq!(
        ids(PartQuery {
            text: Some("PUSH".into()),
            ..Default::default()
        }),
        vec![g(3), g(4)]
    );
    assert_eq!(
        ids(PartQuery {
            manufacturer: Some("Acme".into()),
            family: Some("Pb".into()),
            ..Default::default()
        }),
        vec![g(4)]
    );
    assert_eq!(
        ids(PartQuery {
            text: Some("coil".into()),
            limit: Some(1),
            ..Default::default()
        }),
        vec![g(2)]
    );
    // Ordenação: fabricante (binária), catálogo, código de montagem, GUID.
    assert_eq!(ids(PartQuery::default()), vec![g(2), g(1), g(3), g(4)]);
    assert!(ids(PartQuery {
        manufacturer: Some("acm".into()),
        ..Default::default()
    })
    .is_empty());
}

// ---------------------------------------------------------------------------
// Índice
// ---------------------------------------------------------------------------

fn index_is_derived_and_rebuildable<H: Harness>(h: &mut H) {
    let project = g(100);
    let mut index = h.index(&project);
    assert_eq!(index.data_class(), DataClass::Derived);
    assert_eq!(index.durability(), h.durability());
    let status = index.index_status().unwrap();
    assert_eq!((status.project_id, status.state, status.sheet_count), (project.clone(), IndexState::Empty, 0));

    index
        .replace_all(&[
            sheet(10, "h10", vec![object(1, 10, Some(50), "-K1"), object(2, 10, Some(51), "-S1")]),
            sheet(11, "h11", vec![object(3, 11, Some(50), "-K1")]),
        ])
        .unwrap();
    let mut index = h.reopen_index(index);
    assert_eq!(index.index_status().unwrap().state, IndexState::Fresh);
    assert_eq!(index.index_status().unwrap().sheet_count, 2);
    assert_eq!(index.sheet_source(&g(11)).unwrap().unwrap().content_hash, "h11");
    assert_eq!(index.object(&g(2)).unwrap(), Some(object(2, 10, Some(51), "-S1")));
    let guids = |objects: Vec<IndexedObject>| objects.into_iter().map(|o| o.guid).collect::<Vec<_>>();
    assert_eq!(guids(index.objects_of_function(&g(50)).unwrap()), vec![g(1), g(3)]);
    assert_eq!(guids(index.objects_with_tag("-K1").unwrap()), vec![g(1), g(3)]);
    assert_eq!(guids(index.objects_on_sheet(&g(10)).unwrap()), vec![g(1), g(2)]);

    // Atualização incremental de uma folha.
    index
        .replace_sheet(&sheet(10, "h10b", vec![object(4, 10, None, "-X1")]))
        .unwrap();
    assert_eq!(guids(index.objects_on_sheet(&g(10)).unwrap()), vec![g(4)]);
    assert!(index.object(&g(1)).unwrap().is_none());
    assert_eq!(index.index_status().unwrap().state, IndexState::Fresh);

    // Um objeto já indexado em outra folha é recusado, de forma atômica.
    let error = index
        .replace_sheet(&sheet(10, "h10c", vec![object(5, 10, None, ""), object(3, 10, None, "")]))
        .unwrap_err();
    assert!(matches!(error, StoreError::Conflict(_)), "{error:?}");
    assert_eq!(index.sheet_source(&g(10)).unwrap().unwrap().content_hash, "h10b");
    // Os objetos precisam apontar a folha para a qual foram montados; montagens completas precisam ser coerentes.
    assert!(matches!(
        index.replace_sheet(&sheet(12, "h12", vec![object(6, 10, None, "")])),
        Err(StoreError::Invalid(_))
    ));
    assert!(index
        .replace_all(&[
            sheet(10, "a", vec![object(7, 10, None, "")]),
            sheet(11, "b", vec![object(7, 11, None, "")]),
        ])
        .is_err());
    assert_eq!(index.index_status().unwrap().sheet_count, 2);

    index.mark_stale("sheet 11 missing").unwrap();
    let mut index = h.reopen_index(index);
    assert_eq!(
        index.index_status().unwrap().state,
        IndexState::Stale {
            reason: "sheet 11 missing".into()
        }
    );
    index.remove_sheet(&g(11)).unwrap();
    index.remove_sheet(&g(11)).unwrap();
    assert!(index.object(&g(3)).unwrap().is_none());
    assert_eq!(index.sheets().unwrap().len(), 1);

    index.clear().unwrap();
    let index = h.reopen_index(index);
    let status = index.index_status().unwrap();
    assert_eq!((status.state, status.sheet_count), (IndexState::Empty, 0));
}

/// Limpar ou reconstruir o índice nunca toca nos dados permanentes.
fn index_reset_leaves_permanent_data<H: Harness>(h: &mut H) {
    let project = g(100);
    let mut logical = h.logical(&project);
    logical
        .apply(&[
            LogicalOp::PutDevice(device(1, "-K1", Some(2))),
            LogicalOp::PutFunction(function(2, Some(1), Placement::Unplaced)),
            LogicalOp::PutTask(PendingTask {
                op_id: g(900),
                kind: "renumber".into(),
                state: TaskState::Pending,
                objects: vec![],
                expected_revisions: Properties::new(),
                payload: String::new(),
            }),
        ])
        .unwrap();
    let before = logical_snapshot(&logical);
    let mut index = h.index(&project);
    index
        .replace_all(&[sheet(10, "h", vec![object(1, 10, Some(2), "-K1")])])
        .unwrap();
    index.clear().unwrap();
    drop(index);
    let logical = h.reopen_logical(logical);
    assert_eq!(logical_snapshot(&logical), before);
    assert_eq!(logical.function(&g(2)).unwrap().unwrap().placement, Placement::Unplaced);
    assert!(logical.task(&g(900)).unwrap().is_some());
}

macro_rules! battery {
    ($module:ident, $harness:expr) => {
        mod $module {
            use super::*;

            #[test]
            fn logical_round_trip_survives_reopen() {
                super::logical_round_trip_survives_reopen(&mut $harness);
            }
            #[test]
            fn logical_batch_is_all_or_nothing() {
                super::logical_batch_is_all_or_nothing(&mut $harness);
            }
            #[test]
            fn logical_dependents_are_explicit() {
                super::logical_dependents_are_explicit(&mut $harness);
            }
            #[test]
            fn part_assignments_are_validated() {
                super::part_assignments_are_validated(&mut $harness);
            }
            #[test]
            fn main_function_must_exist() {
                super::main_function_must_exist(&mut $harness);
            }
            #[test]
            fn main_function_cannot_leave_its_device() {
                super::main_function_cannot_leave_its_device(&mut $harness);
            }
            #[test]
            fn catalog_round_trip_and_revision() {
                super::catalog_round_trip_and_revision(&mut $harness);
            }
            #[test]
            fn catalog_queries_fold_ascii_case() {
                super::catalog_queries_fold_ascii_case(&mut $harness);
            }
            #[test]
            fn index_is_derived_and_rebuildable() {
                super::index_is_derived_and_rebuildable(&mut $harness);
            }
            #[test]
            fn index_reset_leaves_permanent_data() {
                super::index_reset_leaves_permanent_data(&mut $harness);
            }
        }
    };
}

battery!(memory, MemoryHarness);
#[cfg(not(target_arch = "wasm32"))]
battery!(sqlite, SqliteHarness::new());
