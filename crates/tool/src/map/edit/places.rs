//! Where each node of a working tree stands, so that finding one does not
//! read the whole tree: a run that adds thousands of nodes finds each.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use crate::map::document::{Document, Entity, NodeId};

/// The places of a document's nodes when last read, by node id: ids count up
/// from 0. A lookup checks the place it finds, and reads the tree through
/// for a node that moved since.
pub(super) struct Places(Vec<Place>);

#[derive(Clone, Copy)]
enum Place {
    Unknown,
    Entity(usize),
    Brush(usize, usize),
}

impl Places {
    pub(super) fn of(document: &Document) -> Self {
        let mut places = Self(vec![Place::Unknown; document.next_id().0 as usize]);
        for (position, entity) in document.entities.iter().enumerate() {
            places.added(position, entity);
        }
        places
    }

    /// `entity` now stands at `position`, with its brushes.
    pub(super) fn added(&mut self, position: usize, entity: &Entity) {
        self.set(entity.id, Place::Entity(position));
        for (held, brush) in entity.brushes.iter().enumerate() {
            self.set(brush.id, Place::Brush(position, held));
        }
    }

    /// Brush `id` now stands at `place`.
    pub(super) fn brush_added(&mut self, id: NodeId, (entity, held): (usize, usize)) {
        self.set(id, Place::Brush(entity, held));
    }

    fn set(&mut self, id: NodeId, place: Place) {
        let at = id.0 as usize;
        if at >= self.0.len() {
            self.0.resize(at + 1, Place::Unknown);
        }
        self.0[at] = place;
    }

    pub(super) fn entity(&self, document: &Document, id: NodeId) -> Option<usize> {
        match self.0.get(id.0 as usize) {
            Some(&Place::Entity(position))
                if document
                    .entities
                    .get(position)
                    .is_some_and(|entity| entity.id == id) =>
            {
                Some(position)
            }
            _ => document.entity_position(id),
        }
    }

    pub(super) fn brush(&self, document: &Document, id: NodeId) -> Option<(usize, usize)> {
        match self.0.get(id.0 as usize) {
            Some(&Place::Brush(position, held))
                if document
                    .entities
                    .get(position)
                    .and_then(|entity| entity.brushes.get(held))
                    .is_some_and(|brush| brush.id == id) =>
            {
                Some((position, held))
            }
            _ => document.brush_position(id),
        }
    }
}
