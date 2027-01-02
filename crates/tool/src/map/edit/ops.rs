//! The operations a run applies to its tree. Each reads the state earlier
//! operations left and records what the result must hold.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::{Post, Transaction};
use super::{facing, transform, uv};
use crate::map::document::{Brush, Entity, Face, NodeId, SurfaceField};
use crate::map::fgd::Definitions;
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::textures::Size;
use crate::map::style;
use crate::map::vm;

/// A group's transformation since it was made or last unlinked.
pub(crate) const TRANSFORMATION_KEY: &str = "_tb_transformation";

/// Why a move whose result overflows refuses: no map can hold `inf`.
const PAST_LIMIT: &str = "would pass the largest number a map can hold";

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
        let old = entity.edit().set_property(key, value);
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
        let old = entity.edit().remove_property(key);
        self.require(Post::Key {
            entity: id,
            key: key.to_string(),
            value: None,
        });
        Ok(old)
    }

    /// Remove entity `id`, with its brushes. Removing it again is nothing.
    pub(crate) fn remove_entity(&mut self, id: NodeId) -> Result<(), Refused> {
        if let Some(position) = self.entity_position(id) {
            let brushes: Vec<NodeId> = self.doc.entities[position]
                .brushes
                .iter()
                .map(|brush| brush.id)
                .collect();
            self.doc.remove_entity(position);
            // Its brushes go with it, and so does what earlier operations
            // required of them (a move's presence).
            for brush in brushes {
                self.require(Post::Absent(brush));
            }
        }
        self.require(Post::Absent(id));
        Ok(())
    }

    /// Take brush `id` out of its entity, its bytes intact, to place it
    /// elsewhere or drop it. `None` when the run took it already.
    pub(crate) fn take_brush(&mut self, id: NodeId) -> Option<Brush> {
        let (entity, held) = self.brush_position(id)?;
        let owner = &mut self.doc.entities[entity];
        let mut mask = vec![false; owner.brushes.len()];
        mask[held] = true;
        owner.edit().remove_brushes(&mask).pop()
    }

    /// Move brush `id`, its bytes intact, after the last brush of entity
    /// `holder`.
    pub(crate) fn move_brush(&mut self, id: NodeId, holder: NodeId) -> Result<(), Refused> {
        let brush = self.take_brush(id).ok_or("the brush is gone")?;
        let position = self
            .entity_position(holder)
            .ok_or("the entity the brush goes into is gone")?;
        let held = &mut self.doc.entities[position];
        self.places.brush_added(id, (position, held.brushes.len()));
        held.edit().push_brush(brush);
        self.require(Post::Present(id));
        Ok(())
    }

    /// Move entities `ids`, in that order and with their brushes, to follow
    /// entity `after`, or to the end for `None`.
    pub(crate) fn move_entities(&mut self, ids: &[NodeId], after: Option<NodeId>) {
        self.doc.move_entities(ids, after);
        self.locate();
        for &id in ids {
            self.require(Post::Present(id));
        }
    }

    /// Give face line `line` of brush `id` texture `name`, every other byte
    /// of the line kept. Returns the old name.
    pub(crate) fn retexture_face(
        &mut self,
        id: NodeId,
        line: usize,
        name: &str,
    ) -> Result<String, Refused> {
        let (entity, held) = self.brush_position(id).ok_or("the brush is gone")?;
        let face = self.doc.entities[entity].edit().brushes[held]
            .edit()
            .faces
            .get_mut(line)
            .ok_or("the face is gone")?;
        let old = face.surface.texture.clone();
        face.set_texture(name);
        self.require(Post::Texture {
            brush: id,
            line,
            texture: name.to_string(),
        });
        Ok(old)
    }

    /// Put `face` at face line `line` of brush `id`: a face edit's result,
    /// the line's points unchanged. A face whose line text the edit kept
    /// prints that text; one whose text it dropped prints through `style`.
    /// The lead text before the line, comments and blank lines, stays.
    /// Returns the face it replaced.
    pub(crate) fn replace_face(
        &mut self,
        id: NodeId,
        line: usize,
        face: Face,
    ) -> Result<Face, Refused> {
        let (entity, held) = self.brush_position(id).ok_or("the brush is gone")?;
        let slot = self.doc.entities[entity].edit().brushes[held]
            .edit()
            .faces
            .get_mut(line)
            .ok_or("the face is gone")?;
        let surface = Box::new(face.surface.clone());
        let old = std::mem::replace(slot, face);
        slot.source.lead.clone_from(&old.source.lead);
        self.require(Post::Surface {
            brush: id,
            line,
            surface,
        });
        Ok(old)
    }

    /// Give brush `id` the faces of `other`, as it prints them.
    pub(crate) fn hold_brush(&mut self, id: NodeId, other: &Brush) -> Result<(), Refused> {
        let (entity, held) = self.brush_position(id).ok_or("the brush is gone")?;
        self.doc.entities[entity].edit().brushes[held].hold(other);
        self.require(Post::Present(id));
        Ok(())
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
        self.places.added(position, &entity);
        self.doc.entities.insert(position, entity);
        self.require(Post::Present(id));
    }

    /// Append a copy of `source` after entity `entity`'s last brush. Returns
    /// the copy's id.
    pub(crate) fn copy_brush(&mut self, entity: NodeId, source: &Brush) -> Result<NodeId, Refused> {
        self.copy_brush_as(None, entity, source)
    }

    /// [`Transaction::copy_brush`], the copy taking the place of brush `kept`,
    /// which the run removed.
    pub(crate) fn copy_brush_as(
        &mut self,
        kept: Option<NodeId>,
        entity: NodeId,
        source: &Brush,
    ) -> Result<NodeId, Refused> {
        let mut copy = self.doc.copy_brush(source);
        copy.id = kept.unwrap_or(copy.id);
        let id = copy.id;
        let position = self
            .entity_position(entity)
            .ok_or("the entity the brush goes into is gone")?;
        let holder = &mut self.doc.entities[position];
        self.places
            .brush_added(id, (position, holder.brushes.len()));
        holder.edit().push_brush(copy);
        self.require(Post::Present(id));
        Ok(id)
    }

    /// Print brush `id` as `kept` does where the two have the same faces, or
    /// are `alike`, so that writing one again changes no byte of it.
    pub(crate) fn keep_brush(
        &mut self,
        id: NodeId,
        kept: &Brush,
        alike: impl Fn(&Brush, &Brush) -> bool,
    ) {
        let Some((entity, held)) = self.brush_position(id) else {
            return;
        };
        let brush = &self.doc.entities[entity].brushes[held];
        if brush.same_faces(kept) || alike(brush, kept) {
            self.doc.entities[entity].edit().brushes[held] = kept.clone();
        }
    }

    /// Print entity `id` as `kept` does where the two hold the same keys, in
    /// any order, and brushes with the same faces, or are `alike`.
    pub(crate) fn keep_entity(
        &mut self,
        id: NodeId,
        kept: &Entity,
        alike: impl Fn(&Entity, &Entity) -> bool,
    ) {
        let sorted = |entity: &Entity| {
            let mut keys = entity.properties.clone();
            keys.sort_unstable();
            keys
        };
        let Some(position) = self.entity_position(id) else {
            return;
        };
        let held = &self.doc.entities[position];
        let brushes = held.brushes.iter().zip(&kept.brushes);
        let same = held.brushes.len() == kept.brushes.len()
            && brushes
                .into_iter()
                .all(|(a, b)| a.id == b.id && a.same_faces(b))
            && (sorted(held) == sorted(kept) || alike(held, kept));
        if same {
            self.doc.entities[position] = kept.clone();
        }
    }

    /// Carry brush `id` by `motion` with texture lock; `size` gives each
    /// texture's size as TrenchBroom finds it.
    pub(crate) fn transform_brush(
        &mut self,
        id: NodeId,
        motion: &Motion,
        size: impl Fn(&str) -> Size,
    ) -> Result<(), Refused> {
        let (entity, held) = self.brush_position(id).ok_or("the brush is gone")?;
        // A motion that moves nothing would still reprint, re-sort and turn
        // every face.
        if !motion.is_still() {
            let mut moved = self.doc.entities[entity].brushes[held].clone();
            transform::transform_brush(&mut moved, motion, size);
            // Texture coordinates are `f32`, so a far move can overflow
            // them before the points overflow `f64`. A rotation that is not
            // a number is the face's, not the move's (one TrenchBroom never
            // turns into `[0, 360)`): the run's last check names the face,
            // by its normal, which only a shift keeps.
            let finite = moved.faces.iter().all(|face| {
                let rotation = uv::rotation_field(&face.surface);
                face.points.iter().all(|point| point.is_finite())
                    && face
                        .surface
                        .fields
                        .iter()
                        .enumerate()
                        .all(|(at, field)| match field {
                            SurfaceField::Number(value) => {
                                (at == rotation && motion.is_shift()) || value.is_finite()
                            }
                            SurfaceField::Word(_) => true,
                        })
            });
            if !finite {
                return Err(format!("the brush {PAST_LIMIT}"));
            }
            self.doc.entities[entity].edit().brushes[held] = moved;
        }
        self.require(Post::Present(id));
        Ok(())
    }

    /// Compose `motion` into group `id`'s `_tb_transformation`, a row-major
    /// 4×4 matrix; a result within [`vm::CORRECT_EPSILON`] of identity drops
    /// the key, as TrenchBroom writes only a non-identity one. A motion that
    /// moves nothing leaves the key's text alone.
    pub(crate) fn transform_group(&mut self, id: NodeId, motion: &Motion) -> Result<(), Refused> {
        let entity = self.entity(id).ok_or("the group is gone")?;
        if motion.is_still() {
            return Ok(());
        }
        let mut matrix: [f64; 16] = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        if let Some(text) = entity.property(TRANSFORMATION_KEY) {
            let numbers: Vec<f64> = text
                .split_whitespace()
                .map(|token| token.parse().ok().filter(|value: &f64| value.is_finite()))
                .collect::<Option<_>>()
                .filter(|numbers: &Vec<f64>| numbers.len() == 16)
                .ok_or("its _tb_transformation is not sixteen finite numbers")?;
            matrix.copy_from_slice(&numbers);
        }
        // `motion` on the left: its rotation turns each column's first three
        // rows, then its translation adds to them by the last row.
        if !motion.is_shift() {
            for column in 0..4 {
                let turned = motion.rotation
                    * DVec3::new(matrix[column], matrix[4 + column], matrix[8 + column]);
                for (row, value) in turned.to_array().into_iter().enumerate() {
                    // `-0` prints its sign, which no placement means.
                    matrix[row * 4 + column] = value + 0.0;
                }
            }
        }
        for (row, by) in motion.translation.to_array().into_iter().enumerate() {
            for column in 0..4 {
                matrix[row * 4 + column] += by * matrix[12 + column];
            }
        }
        // Motions that cancel leave float residue (`0.1 + 0.2 - 0.3`), which
        // the moved brushes' own snap already absorbs.
        let identity = matrix.iter().enumerate().all(|(at, &value)| {
            let unit = if at % 5 == 0 { 1.0 } else { 0.0 };
            (value - unit).abs() < vm::CORRECT_EPSILON
        });
        if matrix.iter().any(|value| !value.is_finite()) {
            return Err(format!("the group's {TRANSFORMATION_KEY} {PAST_LIMIT}"));
        }
        if identity {
            if self
                .entity(id)
                .and_then(|e| e.property(TRANSFORMATION_KEY))
                .is_some()
            {
                self.unset_key(id, TRANSFORMATION_KEY)?;
            }
        } else {
            let text = matrix.map(style::number).join(" ");
            self.set_key(id, TRANSFORMATION_KEY, &text)?;
        }
        Ok(())
    }

    /// Carry the `origin` of point entity `id` by `motion`: it changes in
    /// place, or is added when absent. Its facing is
    /// [`Transaction::turned_facing`]'s.
    pub(crate) fn carry_origin(
        &mut self,
        id: NodeId,
        motion: &Motion,
        definitions: &Definitions,
    ) -> Result<(), Refused> {
        let entity = self.entity(id).ok_or("the object is gone")?;
        let origin = match entity.property("origin") {
            Some(text) => parse_vector(text).ok_or("its origin is not three finite numbers")?,
            None => DVec3::ZERO,
        };
        let class = definitions.of_entity(entity);
        let moved = facing::carried_origin(motion, &class, origin)
            .ok_or_else(|| class.undeclared_since())?;
        if !moved.is_finite() {
            return Err(format!("its origin {PAST_LIMIT}"));
        }
        if moved != origin {
            self.set_key(id, "origin", &style::origin_value(moved))?;
        }
        Ok(())
    }

    /// The facing key `motion` turns on entity `id`, and the value
    /// TrenchBroom writes there; `None` when it turns none.
    pub(crate) fn turned_facing(
        &self,
        id: NodeId,
        motion: &Motion,
        definitions: &Definitions,
    ) -> Result<Option<(String, String)>, Refused> {
        let entity = self.entity(id).ok_or("the object is gone")?;
        let class = definitions.of_entity(entity);
        facing::turned(&class, &entity.properties, motion.rotation)
    }
}

/// Three whitespace-separated finite numbers, as a key value such as
/// `origin` holds them.
pub(crate) fn parse_vector(text: &str) -> Option<DVec3> {
    vector_of(text.split_whitespace()).ok()
}

/// A vector typed on the command line: `x,y,z`, or `x y z` as one word.
/// A comma separates parts, as does a run of spaces or tabs; a comma with
/// nothing before or after it (`1,,2,3`) leaves a part out and refuses.
/// `Err` says why it is not one, for the caller's refusal.
pub(crate) fn typed_vector(text: &str) -> Result<DVec3, String> {
    let pieces: Vec<&str> = text
        .split(',')
        .map(|piece| piece.trim_matches([' ', '\t']))
        .collect();
    if pieces.len() > 1 && pieces.contains(&"") {
        return Err(format!("`{text}` has an empty part; a vector takes x,y,z"));
    }
    let parts = pieces
        .into_iter()
        .flat_map(|piece| piece.split([' ', '\t']))
        .filter(|part| !part.is_empty());
    vector_of(parts).map_err(|fault| match fault {
        Fault::NotFinite(part) => {
            format!("`{text}`: `{part}` is not a finite number; a vector takes x,y,z")
        }
        Fault::Shape => format!("`{text}` is not a vector x,y,z"),
    })
}

enum Fault<'a> {
    /// Not three numbers.
    Shape,
    /// A part that reads as a number but is NaN or infinite (`nan`, `inf`,
    /// `1e999`): no map can hold it.
    NotFinite(&'a str),
}

fn vector_of<'a>(parts: impl Iterator<Item = &'a str>) -> Result<DVec3, Fault<'a>> {
    let mut numbers = Vec::with_capacity(3);
    for part in parts {
        let value: f64 = part.parse().map_err(|_| Fault::Shape)?;
        if !value.is_finite() {
            return Err(Fault::NotFinite(part));
        }
        numbers.push(value);
    }
    match numbers[..] {
        [x, y, z] => Ok(DVec3::new(x, y, z)),
        _ => Err(Fault::Shape),
    }
}
