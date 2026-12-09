//! The operations a run applies to its tree. Each reads the state earlier
//! operations left and records what the result must hold.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::{Post, Transaction};
use crate::map::document::{Brush, Entity, NodeId};
use crate::map::style;

/// Why an operation cannot run; the run refuses and writes nothing.
pub(crate) type Refused = String;

impl Transaction<'_> {
    /// Set `key` on entity `id`; returns the old value.
    pub(crate) fn set_key(
        &mut self,
        id: NodeId,
        key: &str,
        value: &str,
    ) -> Result<Option<String>, Refused> {
        let entity = self.entity_mut(id).ok_or("the object is gone")?;
        let old = entity.set_property(key, value);
        self.require(Post::Key {
            entity: id,
            key: key.to_string(),
            value: Some(value.to_string()),
        });
        Ok(old)
    }

    /// Remove `key` from entity `id`; returns the old value.
    pub(crate) fn unset_key(&mut self, id: NodeId, key: &str) -> Result<Option<String>, Refused> {
        let entity = self.entity_mut(id).ok_or("the object is gone")?;
        let old = entity.remove_property(key);
        self.require(Post::Key {
            entity: id,
            key: key.to_string(),
            value: None,
        });
        Ok(old)
    }

    /// Remove entity `id`, with its brushes. Removing it again is nothing.
    pub(crate) fn remove_entity(&mut self, id: NodeId) -> Result<(), Refused> {
        if let Some(position) = self.doc.entity_position(id) {
            self.doc.remove_entity(position);
        }
        self.require(Post::Absent(id));
        Ok(())
    }

    /// Take brush `id` out of its entity, its bytes intact, to place it
    /// elsewhere or drop it. `None` when the run took it already.
    pub(crate) fn take_brush(&mut self, id: NodeId) -> Option<Brush> {
        let (entity, held) = self.doc.brush_position(id)?;
        let owner = &mut self.doc.entities[entity];
        let mut mask = vec![false; owner.brushes.len()];
        mask[held] = true;
        owner.remove_brushes(&mask).pop()
    }

    /// Remove brush `id` from its entity.
    pub(crate) fn remove_brush(&mut self, id: NodeId) -> Result<(), Refused> {
        self.take_brush(id);
        self.require(Post::Absent(id));
        Ok(())
    }

    /// Insert `entity` at `position` among the working tree's entities.
    pub(crate) fn insert_entity(&mut self, position: usize, entity: Entity) {
        let id = entity.id;
        for brush in &entity.brushes {
            self.require(Post::Present(brush.id));
        }
        let position = position.min(self.doc.entities.len());
        self.doc.entities.insert(position, entity);
        self.require(Post::Present(id));
    }

    /// Move point entity `id` by `delta`: its `origin` changes in place, or
    /// is added when absent, as TrenchBroom writes it.
    pub(crate) fn translate_origin(&mut self, id: NodeId, delta: DVec3) -> Result<(), Refused> {
        let entity = self.entity(id).ok_or("the object is gone")?;
        let origin = match entity.property("origin") {
            Some(text) => parse_vector(text).ok_or("its origin is not three numbers")?,
            None => DVec3::ZERO,
        };
        let moved = origin + delta;
        if moved != origin {
            self.set_key(id, "origin", &style::origin_value(moved))?;
        }
        Ok(())
    }
}

/// Three whitespace-separated numbers.
pub(crate) fn parse_vector(text: &str) -> Option<DVec3> {
    let numbers: Vec<f64> = text
        .split_whitespace()
        .map(|token| token.parse().ok())
        .collect::<Option<_>>()?;
    let [x, y, z] = numbers[..] else {
        return None;
    };
    Some(DVec3::new(x, y, z))
}
