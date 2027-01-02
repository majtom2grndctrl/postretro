//! Carrying one object by a motion, as `move`, `rotate` and `mirror` write it,
//! texture lock on.
//!
//! See: context/lib/build_pipeline.md §Merge

use crate::map::document::{Brush, Document, Entity};
use crate::map::edit::facing;
use crate::map::edit::ops::parse_vector;
use crate::map::edit::transform;
use crate::map::fgd::Definitions;
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::textures::{Lookup, Size, TextureSizes, UNKNOWN};
use crate::map::style;
use crate::map::view::containers::container_kind;

/// What a carry reads beside the map.
#[derive(Clone, Copy)]
pub(super) struct Carrier<'r> {
    pub(super) definitions: &'r Definitions,
    pub(super) sizes: &'r TextureSizes,
}

const PAST_LIMIT: &str = "would pass the largest number a map can hold";

impl Carrier<'_> {
    /// What a carried face's offsets wrap by: nothing where no file is found,
    /// so that the face draws as it did once the file is back.
    fn size(&self, texture: &str) -> Size {
        match self.sizes.lookup(texture) {
            Lookup::Found(size) => size,
            Lookup::Missing | Lookup::Unreadable(_) => UNKNOWN,
        }
    }

    pub(super) fn brush(&self, brush: &Brush, motion: &Motion) -> Result<Brush, String> {
        let mut moved = brush.clone();
        if motion.is_still() {
            return Ok(moved);
        }
        transform::transform_brush(&mut moved, motion, |texture| self.size(texture));
        let finite = moved.faces.iter().all(|face| {
            face.points.iter().all(|point| point.is_finite())
                && crate::map::edit::uv::non_finite(&face.surface).is_none()
        });
        match finite {
            true => Ok(moved),
            false => Err(format!("the brush {PAST_LIMIT}")),
        }
    }

    /// The keys of `entity` carried, its brushes left alone.
    pub(super) fn keys(&self, entity: &Entity, motion: &Motion) -> Result<Entity, String> {
        let mut moved = entity.clone();
        if motion.is_still() {
            return Ok(moved);
        }
        let class = self.definitions.of_entity(entity);
        let facing = facing::turned(&class, &entity.properties, motion.rotation)?;
        if entity.brushes.is_empty() {
            let origin = match entity.property("origin") {
                Some(text) => parse_vector(text).ok_or("its origin is not three finite numbers")?,
                None => glam::DVec3::ZERO,
            };
            let to = facing::carried_origin(motion, &class, origin)
                .ok_or_else(|| class.undeclared_since())?;
            if !to.is_finite() {
                return Err(format!("its origin {PAST_LIMIT}"));
            }
            if to != origin {
                moved
                    .edit()
                    .set_property("origin", &style::origin_value(to));
            }
        }
        if let Some((key, value)) = facing {
            moved.edit().set_property(&key, &value);
        }
        Ok(moved)
    }
}

/// `document` with what `of` names a motion for carried by it: each entity's
/// keys, by its document index, and each of its brushes. What cannot be
/// carried stays where it is, and reads as changed.
pub(super) fn carried(
    document: &Document,
    carrier: &Carrier<'_>,
    of: impl Fn(usize) -> Motion,
) -> Document {
    let mut moved = document.clone();
    for (at, entity) in document.entities.iter().enumerate() {
        let motion = of(at);
        if motion.is_still() {
            continue;
        }
        // A group stands nowhere itself.
        if container_kind(entity).is_none()
            && let Ok(keys) = carrier.keys(entity, &motion)
        {
            moved.entities[at] = keys;
        }
        for (held, brush) in entity.brushes.iter().enumerate() {
            if let Ok(brush) = carrier.brush(brush, &motion) {
                moved.entities[at].edit().brushes[held] = brush;
            }
        }
    }
    moved
}
