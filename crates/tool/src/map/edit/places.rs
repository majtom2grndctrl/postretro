//! Where each node of a working tree stands, so that finding one does not
//! read the whole tree: a run that adds thousands of nodes finds each.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use crate::map::document::{Document, Entity, NodeId};

/// The places of a document's nodes when last read. A lookup checks the
/// place it finds, and reads the tree through for a node that moved since.
pub(super) struct Places {
    entities: HashMap<NodeId, usize>,
    brushes: HashMap<NodeId, (usize, usize)>,
}

impl Places {
    pub(super) fn of(document: &Document) -> Self {
        let mut places = Self {
            entities: HashMap::with_capacity(document.entities.len()),
            brushes: HashMap::with_capacity(document.brush_count()),
        };
        for (position, entity) in document.entities.iter().enumerate() {
            places.added(position, entity);
        }
        places
    }

    /// `entity` now stands at `position`, with its brushes.
    pub(super) fn added(&mut self, position: usize, entity: &Entity) {
        self.entities.insert(entity.id, position);
        for (held, brush) in entity.brushes.iter().enumerate() {
            self.brushes.insert(brush.id, (position, held));
        }
    }

    /// Brush `id` now stands at `place`.
    pub(super) fn brush_added(&mut self, id: NodeId, place: (usize, usize)) {
        self.brushes.insert(id, place);
    }

    pub(super) fn entity(&self, document: &Document, id: NodeId) -> Option<usize> {
        let held = self.entities.get(&id).copied();
        held.filter(|&position| {
            let entity = document.entities.get(position);
            entity.is_some_and(|entity| entity.id == id)
        })
        .or_else(|| document.entity_position(id))
    }

    pub(super) fn brush(&self, document: &Document, id: NodeId) -> Option<(usize, usize)> {
        let held = self.brushes.get(&id).copied();
        held.filter(|&(position, held)| {
            let entity = document.entities.get(position);
            let brush = entity.and_then(|entity| entity.brushes.get(held));
            brush.is_some_and(|brush| brush.id == id)
        })
        .or_else(|| document.brush_position(id))
    }
}
