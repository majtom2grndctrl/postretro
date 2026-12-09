//! The operations a run applies to its tree. Each reads the state earlier
//! operations left and records what the result must hold.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::translate;
use super::{Post, Transaction};
use crate::map::document::{Brush, Entity, NodeId};
use crate::map::query::diff::textures::Size;

/// A group's transformation since it was made or last unlinked.
const TRANSFORMATION_KEY: &str = "_tb_transformation";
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

    /// Move brush `id` by `delta` with texture lock; `size` gives each
    /// texture's size as TrenchBroom finds it.
    pub(crate) fn translate_brush(
        &mut self,
        id: NodeId,
        delta: DVec3,
        size: impl Fn(&str) -> Size,
    ) -> Result<(), Refused> {
        let (entity, held) = self.doc.brush_position(id).ok_or("the brush is gone")?;
        translate::translate_brush(&mut self.doc.entities[entity].brushes[held], delta, size);
        self.require(Post::Present(id));
        Ok(())
    }

    /// Compose a translation by `delta` into group `id`'s
    /// `_tb_transformation`, a row-major 4×4 matrix; an identity result
    /// drops the key, as TrenchBroom writes only a non-identity one.
    pub(crate) fn translate_group(&mut self, id: NodeId, delta: DVec3) -> Result<(), Refused> {
        let entity = self.entity(id).ok_or("the group is gone")?;
        let mut matrix: [f64; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        if let Some(text) = entity.property(TRANSFORMATION_KEY) {
            let numbers: Vec<f64> = text
                .split_whitespace()
                .map(|token| token.parse().ok())
                .collect::<Option<_>>()
                .filter(|numbers: &Vec<f64>| numbers.len() == 16)
                .ok_or("its _tb_transformation is not sixteen numbers")?;
            matrix.copy_from_slice(&numbers);
        }
        // Translation by `delta` on the left adds it to the last column.
        for (row, by) in [delta.x, delta.y, delta.z].into_iter().enumerate() {
            for column in 0..4 {
                matrix[row * 4 + column] += by * matrix[12 + column];
            }
        }
        let identity = matrix
            .iter()
            .enumerate()
            .all(|(at, &value)| value == if at % 5 == 0 { 1.0 } else { 0.0 });
        if identity {
            if self
                .entity(id)
                .and_then(|e| e.property(TRANSFORMATION_KEY))
                .is_some()
            {
                self.unset_key(id, TRANSFORMATION_KEY)?;
            }
        } else {
            let text = matrix.map(style::stream_number).join(" ");
            self.set_key(id, TRANSFORMATION_KEY, &text)?;
        }
        Ok(())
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
