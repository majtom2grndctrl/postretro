//! `face set`: a selected face's `offset`, `scale` and `rotation`, by
//! `=`, `+=` and `*=` as entity `set` reads them, computed in `f32` as
//! TrenchBroom's face attributes update computes them
//! (`UpdateBrushFaceAttributes.cpp` `evaluate`). A rotation lands in
//! `[0, 360)` as TrenchBroom's does, and on a Valve 220 face turns the axes
//! from the old field to the new (`ParallelUVCoordSystem::setRotation`); on
//! a Standard face it sets the field. A scale the map holds within 0.001 of
//! zero reads as 1 where a relative op reads it, as TrenchBroom draws it,
//! and the edit never writes one there.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::super::faces;
use super::super::set::{Assignment, Op, assignment};
use super::super::{Session, open};
use super::{path_and_rest, realign};
use crate::map::document::Face;
use crate::map::edit::uv::{self, Alignment, parallel};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::edit::Seams;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::{style, vm};

pub(super) fn set(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, rest) = path_and_rest(args, "set")?;
    let (assignments, terms): (Vec<String>, Vec<String>) = rest
        .into_iter()
        .partition(|word| assignment(word).is_some());
    if assignments.is_empty() {
        return Err(usage(
            "face set needs at least one field=value: offset, scale or rotation",
        ));
    }
    if terms.is_empty() {
        return Err(usage("face set needs a selection"));
    }
    let edits = assignments
        .iter()
        .filter_map(|word| assignment(word))
        .map(|typed| FieldEdit::parse(&typed))
        .collect::<Result<Vec<_>, _>>()?;

    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let selected = faces::select(&session, &terms, args.all)?;
    realign(&mut session, &selected, &sizes, "face set", |_, read| {
        edited(read, &edits)
    });
    session.finish(seams)
}

/// A face line's alignment field `face set` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Offset,
    Scale,
    Rotation,
}

/// One typed assignment: a field, how it changes, and the numbers typed,
/// one per axis (a rotation's in the first).
#[derive(Debug, Clone, Copy, PartialEq)]
struct FieldEdit {
    field: Field,
    op: Op,
    values: [f32; 2],
}

impl FieldEdit {
    /// `offset` and `scale` take one number for both axes, or `u,v`;
    /// `rotation` takes one. A typed scale within 0.001 of 0, or a `*=`
    /// factor of 0 on it, is a bad argument: TrenchBroom draws such a scale
    /// as 1 (`safeScale`). So is a typed rotation TrenchBroom never brings
    /// into `[0, 360)` ([`uv::unturnable`]), and any typed number past the
    /// largest `f32`.
    fn parse(typed: &Assignment) -> Result<Self, Refusal> {
        let words = typed.typed();
        let bad = |reason: &str| usage(format!("face set: `{words}`: {reason}"));
        let field = match typed.key.as_str() {
            "offset" => Field::Offset,
            "scale" => Field::Scale,
            "rotation" => Field::Rotation,
            other => {
                return Err(usage(format!(
                    "face set: unknown field `{other}`; one of offset, scale, rotation"
                )));
            }
        };
        // Read wide first, so a finite number past the largest `f32`, which
        // TrenchBroom would hold as `inf`, says so rather than that it is
        // not finite.
        let typed_numbers = typed
            .value
            .split(',')
            .map(|part| {
                let part = part.trim();
                let wide = part.parse::<f64>().ok().filter(|n| n.is_finite())?;
                Some((wide, part.parse::<f32>().ok()?))
            })
            .collect::<Option<Vec<(f64, f32)>>>()
            .ok_or_else(|| bad("takes finite numbers"))?;
        if let Some(&(wide, _)) = typed_numbers.iter().find(|(_, n)| !n.is_finite()) {
            return Err(bad(&format!(
                "{} {}",
                style::number(wide),
                uv::PAST_LARGEST
            )));
        }
        let numbers: Vec<f32> = typed_numbers.iter().map(|&(_, n)| n).collect();
        let values = match (field, numbers.as_slice()) {
            (Field::Rotation, &[angle]) => [angle, 0.0],
            (Field::Rotation, _) => return Err(bad("rotation takes one number, in degrees")),
            (_, &[both]) => [both, both],
            (_, &[u, v]) => [u, v],
            _ => return Err(bad("takes one number for both axes, or u,v")),
        };
        let near_zero = match typed.op {
            Op::Set => values.iter().any(|&value| uv::draws_as_one(value)),
            Op::Scale => values.contains(&0.0),
            Op::Add => false,
        };
        if field == Field::Scale && near_zero {
            return Err(bad(
                "a scale within 0.001 of 0 draws as 1 in TrenchBroom; give one further from 0",
            ));
        }
        if field == Field::Rotation
            && typed.op == Op::Set
            && let Some(reason) = uv::unturnable(values[0])
        {
            return Err(bad(&reason));
        }
        Ok(Self {
            field,
            op: typed.op,
            values,
        })
    }

    /// `held` after this edit, per axis.
    fn apply(&self, held: [f32; 2]) -> [f32; 2] {
        let [a, b] = held;
        let [x, y] = self.values;
        match self.op {
            Op::Set => [x, y],
            Op::Add => [a + x, b + y],
            Op::Scale => [a * x, b * y],
        }
    }
}

/// `read` with `edits` applied in order, each reading what the last left.
fn edited(read: &Face, edits: &[FieldEdit]) -> Result<Face, String> {
    let mut alignment = Alignment::read(&read.surface)
        .ok_or("its alignment fields are not all numbers, so the edit cannot read them")?;
    for edit in edits {
        let attributes = &mut alignment.attributes;
        match edit.field {
            Field::Offset => attributes.offset = edit.apply(attributes.offset),
            Field::Scale => attributes.scale = edit.apply(attributes.scale.map(uv::drawn_scale)),
            Field::Rotation => {
                let old = attributes.rotation;
                let turned = edit.apply([old, 0.0])[0];
                if let Some(reason) = uv::unturnable(turned) {
                    return Err(format!("after the edit, its {reason}"));
                }
                let new = vm::normalize_degrees(turned);
                if let Some(axes) = &mut alignment.axes {
                    *axes = parallel::set_rotation(*axes, old, new);
                }
                attributes.rotation = new;
            }
        }
    }
    let scaled = edits.iter().any(|edit| edit.field == Field::Scale);
    if let Some(&scale) = alignment
        .attributes
        .scale
        .iter()
        .find(|&&scale| uv::draws_as_one(scale))
        && scaled
    {
        return Err(format!(
            "the edit leaves scale {}, within 0.001 of 0, which TrenchBroom draws as 1",
            style::number(uv::from_f32(scale))
        ));
    }
    Ok(uv::realigned(read, &alignment))
}
