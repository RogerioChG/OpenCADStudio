use std::collections::{BTreeMap, BTreeSet};

use crate::*;

fn next_id(ids: impl Iterator<Item = u64>) -> Result<u64, MechanicalError> {
    ids.max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(MechanicalError::IdExhausted)
}

fn entities(mut ids: Vec<EntityId>) -> Vec<EntityId> {
    ids.sort_unstable();
    ids.dedup();
    ids
}

impl MechanicalDocument {
    pub fn apply_metric_profile(&mut self) {
        self.profile = Some(MechanicalProfile::metric());
    }

    /// Cada operação que pode falhar prepara um candidato antes de substituir self.
    pub fn create_part(
        &mut self,
        properties: PartProperties,
        entity_ids: Vec<EntityId>,
    ) -> Result<(DefinitionId, OccurrenceId), MechanicalError> {
        let definition_id = DefinitionId(next_id(self.definitions.iter().map(|d| d.id.0))?);
        let occurrence_id = OccurrenceId(next_id(self.occurrences.iter().map(|o| o.id.0))?);
        let mut candidate = self.clone();
        candidate.definitions.push(PartDefinition {
            id: definition_id,
            properties,
        });
        candidate.occurrences.push(PartOccurrence {
            id: occurrence_id,
            definition_id,
            entity_ids: entities(entity_ids),
            parent_id: None,
        });
        candidate.refresh_bom()?;
        *self = candidate;
        Ok((definition_id, occurrence_id))
    }

    pub fn edit_part(
        &mut self,
        id: DefinitionId,
        properties: PartProperties,
    ) -> Result<(), MechanicalError> {
        let mut candidate = self.clone();
        let part = candidate
            .definitions
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or(MechanicalError::MissingDefinition(id))?;
        part.properties = properties;
        candidate.refresh_bom()?;
        *self = candidate;
        Ok(())
    }

    pub fn add_occurrence(
        &mut self,
        definition_id: DefinitionId,
        entity_ids: Vec<EntityId>,
    ) -> Result<OccurrenceId, MechanicalError> {
        if !self.definitions.iter().any(|d| d.id == definition_id) {
            return Err(MechanicalError::MissingDefinition(definition_id));
        }
        let id = OccurrenceId(next_id(self.occurrences.iter().map(|o| o.id.0))?);
        let mut candidate = self.clone();
        candidate.occurrences.push(PartOccurrence {
            id,
            definition_id,
            entity_ids: entities(entity_ids),
            parent_id: None,
        });
        candidate.refresh_bom()?;
        *self = candidate;
        Ok(id)
    }

    pub fn add_view(
        &mut self,
        occurrence_id: OccurrenceId,
        entity_ids: Vec<EntityId>,
    ) -> Result<ViewId, MechanicalError> {
        if !self.occurrences.iter().any(|o| o.id == occurrence_id) {
            return Err(MechanicalError::MissingOccurrence(occurrence_id));
        }
        let id = ViewId(next_id(self.views.iter().map(|v| v.id.0))?);
        self.views.push(PartView {
            id,
            occurrence_id,
            entity_ids: entities(entity_ids),
        });
        Ok(id)
    }

    pub fn set_parent(
        &mut self,
        occurrence: OccurrenceId,
        parent: Option<OccurrenceId>,
    ) -> Result<(), MechanicalError> {
        let index = self
            .occurrences
            .iter()
            .position(|o| o.id == occurrence)
            .ok_or(MechanicalError::MissingOccurrence(occurrence))?;
        let mut seen = BTreeSet::from([occurrence]);
        let mut cursor = parent;
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return Err(MechanicalError::Cycle);
            }
            cursor = self
                .occurrences
                .iter()
                .find(|o| o.id == id)
                .ok_or(MechanicalError::MissingOccurrence(id))?
                .parent_id;
        }
        self.occurrences[index].parent_id = parent;
        Ok(())
    }

    /// Contagem física plana. Vistas, listas e balões nunca contribuem.
    /// IDs de ocorrência duplicados por corrupção contam uma vez; a auditoria relata a corrupção.
    pub fn bom(&self) -> Result<Vec<BomRow>, MechanicalError> {
        self.try_bom()
    }

    /// Consulta a BOM com autoridade sem fabricar linhas quando a numeração é inválida.
    /// Quem chama precisa manter sua última representação válida se isto devolver Err.
    pub fn try_bom(&self) -> Result<Vec<BomRow>, MechanicalError> {
        self.computed_bom()
    }

    fn grouped_rows(&self) -> BTreeMap<BomKey, BomRow> {
        let mut definitions = BTreeMap::new();
        for definition in &self.definitions {
            definitions.entry(definition.id).or_insert(definition);
        }
        let mut seen = BTreeSet::new();
        let mut grouped = BTreeMap::<BomKey, BomRow>::new();
        for occurrence in &self.occurrences {
            if !seen.insert(occurrence.id) {
                continue;
            }
            let Some(definition) = definitions.get(&occurrence.definition_id) else {
                continue;
            };
            let key = BomKey::from(&definition.properties);
            let row = grouped.entry(key.clone()).or_insert_with(|| BomRow {
                key,
                item_number: 0,
                properties: definition.properties.clone(),
                quantity: 0,
                occurrence_ids: vec![],
            });
            row.quantity = row.quantity.saturating_add(1);
            row.occurrence_ids.push(occurrence.id);
        }
        for row in grouped.values_mut() {
            row.occurrence_ids.sort_unstable();
        }
        grouped
    }

    fn computed_bom(&self) -> Result<Vec<BomRow>, MechanicalError> {
        let mut keys = BTreeSet::new();
        let mut numbers = BTreeSet::new();
        for binding in &self.bom.item_numbers {
            if binding.item_number == 0 {
                return Err(MechanicalError::InvalidItemNumber);
            }
            if !numbers.insert(binding.item_number) {
                return Err(MechanicalError::ItemNumberCollision(binding.item_number));
            }
            if !keys.insert(&binding.key) {
                return Err(MechanicalError::InvalidItemNumber);
            }
        }
        let mut grouped = self.grouped_rows();
        let mut used = BTreeSet::new();
        let mut assigned = BTreeMap::new();
        // Números fixos têm prioridade e colisões nunca são reparadas em silêncio.
        for binding in self.bom.item_numbers.iter().filter(|b| b.fixed) {
            if binding.item_number == 0 {
                return Err(MechanicalError::InvalidItemNumber);
            }
            if assigned.contains_key(&binding.key) || !used.insert(binding.item_number) {
                return Err(MechanicalError::ItemNumberCollision(binding.item_number));
            }
            assigned.insert(binding.key.clone(), binding.item_number);
        }
        // Mantém números inativos, para que adições posteriores não os reutilizem em silêncio.
        for binding in self.bom.item_numbers.iter().filter(|b| !b.fixed) {
            if binding.item_number > 0
                && !assigned.contains_key(&binding.key)
                && used.insert(binding.item_number)
            {
                assigned.insert(binding.key.clone(), binding.item_number);
            }
        }
        let mut next = used.last().copied().unwrap_or(0).checked_add(1);
        for (key, row) in &mut grouped {
            if let Some(number) = assigned.get(key) {
                row.item_number = *number;
                continue;
            }
            // No MAX, usa um número livre em uma lacuna para evitar transbordamento ou falha de execução (panic).
            let number = if let Some(number) = next {
                number
            } else {
                let mut number = 1u32;
                while used.contains(&number) {
                    number = number
                        .checked_add(1)
                        .ok_or(MechanicalError::ItemNumberExhausted)?;
                }
                number
            };
            row.item_number = number;
            used.insert(number);
            next = number.checked_add(1).filter(|n| !used.contains(n));
        }
        let mut rows: Vec<_> = grouped.into_values().collect();
        rows.sort_by(|a, b| (a.item_number, &a.key).cmp(&(b.item_number, &b.key)));
        Ok(rows)
    }

    /// Preserva os números de item atribuídos e segue a âncora física de cada balão.
    /// Os instantâneos de lista ficam inalterados de propósito até serem atualizados explicitamente.
    pub fn refresh_bom(&mut self) -> Result<(), MechanicalError> {
        let rows = self.try_bom()?;
        for row in &rows {
            if let Some(binding) = self.bom.item_numbers.iter_mut().find(|b| b.key == row.key) {
                binding.item_number = row.item_number;
            } else {
                self.bom.item_numbers.push(BomItemNumber {
                    key: row.key.clone(),
                    item_number: row.item_number,
                    fixed: false,
                });
            }
        }
        for balloon in &mut self.balloons {
            if balloon.bom_id != self.bom.id {
                continue;
            }
            if let Some(row) = rows
                .iter()
                .find(|r| r.occurrence_ids.contains(&balloon.occurrence_id))
            {
                balloon.item_key = row.key.clone();
                balloon.item_number = row.item_number;
            }
        }
        Ok(())
    }

    /// Define um número explicitamente, rejeitando colisões com itens ativos ou reservados.
    /// O adaptador precisa atualizar as anotações renderizadas na mesma transação.
    pub fn set_item_number(
        &mut self,
        key: BomKey,
        item_number: u32,
        fixed: bool,
    ) -> Result<(), MechanicalError> {
        if item_number == 0 {
            return Err(MechanicalError::InvalidItemNumber);
        }
        if !self.try_bom()?.iter().any(|row| row.key == key) {
            return Err(MechanicalError::MissingBomItem);
        }
        if self
            .bom
            .item_numbers
            .iter()
            .any(|b| b.key != key && b.item_number == item_number)
        {
            return Err(MechanicalError::ItemNumberCollision(item_number));
        }
        let mut candidate = self.clone();
        candidate.bom.item_numbers.retain(|b| b.key != key);
        candidate.bom.item_numbers.push(BomItemNumber {
            key,
            item_number,
            fixed,
        });
        candidate.refresh_bom()?;
        candidate.update_parts_lists()?;
        *self = candidate;
        Ok(())
    }

    pub fn pin_item_number(
        &mut self,
        key: BomKey,
        item_number: u32,
    ) -> Result<(), MechanicalError> {
        self.set_item_number(key, item_number, true)
    }

    /// Renumera a BOM plana ativa, seus balões e seus instantâneos de lista.
    /// Números fixos continuam reservados; números automáticos os pulam.
    /// Um adaptador precisa atualizar as anotações renderizadas na mesma transação CAD.
    pub fn renumber(&mut self, start: u32) -> Result<(), MechanicalError> {
        if start == 0 {
            return Err(MechanicalError::InvalidItemNumber);
        }
        let rows = self.try_bom()?;
        let mut reserved = BTreeSet::new();
        let mut pinned = BTreeMap::new();
        for binding in self.bom.item_numbers.iter().filter(|b| b.fixed) {
            if binding.item_number == 0 {
                return Err(MechanicalError::InvalidItemNumber);
            }
            if !reserved.insert(binding.item_number)
                || pinned
                    .insert(binding.key.clone(), binding.item_number)
                    .is_some()
            {
                return Err(MechanicalError::ItemNumberCollision(binding.item_number));
            }
        }
        let mut bindings = Vec::new();
        let mut next = Some(start);
        for row in rows {
            if let Some(number) = pinned.remove(&row.key) {
                bindings.push(BomItemNumber {
                    key: row.key,
                    item_number: number,
                    fixed: true,
                });
                continue;
            }
            let mut number = next.ok_or(MechanicalError::ItemNumberExhausted)?;
            while reserved.contains(&number) {
                number = number
                    .checked_add(1)
                    .ok_or(MechanicalError::ItemNumberExhausted)?;
            }
            reserved.insert(number);
            next = number.checked_add(1);
            bindings.push(BomItemNumber {
                key: row.key,
                item_number: number,
                fixed: false,
            });
        }
        // Números fixos inativos continuam reservados para um grupo que volte.
        bindings.extend(pinned.into_iter().map(|(key, item_number)| BomItemNumber {
            key,
            item_number,
            fixed: true,
        }));
        let mut candidate = self.clone();
        candidate.bom.item_numbers = bindings;
        candidate.refresh_bom()?;
        candidate.update_parts_lists()?;
        *self = candidate;
        Ok(())
    }

    pub fn create_parts_list(
        &mut self,
        entity_id: EntityId,
    ) -> Result<PartsListId, MechanicalError> {
        let id = PartsListId(next_id(self.parts_lists.iter().map(|l| l.id.0))?);
        let rows = self.try_bom()?;
        self.parts_lists.push(PartsList {
            id,
            bom_id: self.bom.id,
            entity_id,
            rows,
        });
        Ok(id)
    }

    /// Calcula antes de alterar qualquer instantâneo; uma falha preserva todas as listas.
    pub fn update_parts_lists(&mut self) -> Result<(), MechanicalError> {
        let rows = self.try_bom()?;
        for list in &mut self.parts_lists {
            if list.bom_id == self.bom.id {
                list.rows = rows.clone();
            }
        }
        Ok(())
    }

    pub fn create_balloon(
        &mut self,
        item_key: BomKey,
        entity_id: EntityId,
    ) -> Result<BalloonId, MechanicalError> {
        let occurrence = self
            .try_bom()?
            .into_iter()
            .find(|r| r.key == item_key)
            .and_then(|r| r.occurrence_ids.first().copied())
            .ok_or(MechanicalError::MissingBomItem)?;
        self.create_balloon_for_occurrence(occurrence, entity_id)
    }

    pub fn create_balloon_for_occurrence(
        &mut self,
        occurrence: OccurrenceId,
        entity_id: EntityId,
    ) -> Result<BalloonId, MechanicalError> {
        let row = self
            .try_bom()?
            .into_iter()
            .find(|r| r.occurrence_ids.contains(&occurrence))
            .ok_or(MechanicalError::MissingOccurrence(occurrence))?;
        let id = BalloonId(next_id(self.balloons.iter().map(|b| b.id.0))?);
        self.balloons.push(Balloon {
            id,
            bom_id: self.bom.id,
            occurrence_id: occurrence,
            item_key: row.key,
            entity_id,
            item_number: row.item_number,
        });
        Ok(id)
    }

    pub fn remove_balloon(&mut self, id: BalloonId) -> bool {
        let before = self.balloons.len();
        self.balloons.retain(|b| b.id != id);
        self.balloons.len() != before
    }
}
