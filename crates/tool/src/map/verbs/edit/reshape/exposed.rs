//! The faces a cut exposes: the points a blade may state them by, the
//! texture, alignment and dialect they take, and in a linked copy, the
//! selected brush's faces carried there.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeMap;

use glam::DVec3;
use num_traits::ToPrimitive;

use super::cut::{Blade, Tool};
use super::{Held, planed};
use crate::map::dialect::Dialect;
use crate::map::document::{Brush, Surface};
use crate::map::exact::{ExactMotion, Plane, Point, Solid, as_printed, faces_with, new_surface};
use crate::map::verbs::edit::linked_exact::Carried;
use crate::map::verbs::edit::{Opening, Session};

/// How one brush's cut surfaces the faces it exposes.
pub(super) struct Exposed<'a> {
    /// The run's map, for the new-face rule.
    opening: &'a Opening,
    texture: Option<&'a str>,
    blades: &'a [Blade],
    /// The texture covering most of the source brush.
    fallback: String,
    dialect: Dialect,
}

impl<'a> Exposed<'a> {
    /// For a cut of `brush`, read as `source`, by `blades`.
    pub(super) fn of(
        opening: &'a Opening,
        brush: &Brush,
        source: &Solid,
        blades: &'a [Blade],
        texture: Option<&'a str>,
    ) -> Self {
        Self {
            opening,
            texture,
            blades,
            fallback: most_area(brush, source),
            dialect: dialect_of(brush),
        }
    }

    /// A new face's surface: `--texture`; else, on a cutter face's plane,
    /// that face's texture; else the fallback. The new-face rule's
    /// alignment for that texture, in the brush's dialect.
    pub(super) fn surface(&self, plane: &Plane, points: &[DVec3; 3]) -> Surface {
        let name = self
            .texture
            .map(str::to_string)
            .or_else(|| {
                self.blades
                    .iter()
                    .find(|blade| &blade.plane.flipped() == plane || &blade.plane == plane)
                    .and_then(|blade| blade.texture.clone())
            })
            .unwrap_or_else(|| self.fallback.clone());
        let alignment = self.opening.new_face(&name).attributes;
        new_surface(&name, self.dialect, points, &alignment)
    }
}

/// For a linked copy's cut, the selected brush's own lines for each piece,
/// to carry into the copy by `motion`. `pieces` are the copy's, and `tool` is
/// the selected brush's, unmoved. `None` for a piece the selected brush
/// cannot write: its own cut then refuses the run.
pub(super) fn carried(
    session: &Session<'_>,
    original: Held,
    motion: &ExactMotion,
    pieces: &[Solid],
    tool: &Tool,
    texture: Option<&str>,
) -> Vec<Option<Carried>> {
    let brush = original.brush(session);
    let Ok(source) = Solid::of_brush(brush) else {
        return Vec::new();
    };
    let kept = planed(brush);
    let given = given(tool.blades());
    let fresh = Exposed::of(session.opening, brush, &source, tool.blades(), texture);
    let back = motion.inverse();
    pieces
        .iter()
        .map(|piece| {
            let selected = piece.moved(&back);
            let surface = |plane: &Plane, points: &[DVec3; 3]| fresh.surface(plane, points);
            let lines = faces_with(&selected, &kept, &given, surface).ok()?;
            Some(Carried::new(lines, motion))
        })
        .collect()
}

/// Each blade's points as a new face on its plane, or on its plane turned
/// round, may state them.
pub(super) fn given(blades: &[Blade]) -> Vec<(Plane, [DVec3; 3])> {
    let mut given = Vec::new();
    for blade in blades {
        let printed: Option<Vec<DVec3>> = blade.points.iter().map(as_printed).collect();
        let Some([a, b, c]) = printed.and_then(|points| <[DVec3; 3]>::try_from(points).ok()) else {
            continue;
        };
        given.push((blade.plane.clone(), [a, b, c]));
        given.push((blade.plane.flipped(), [a, c, b]));
    }
    given
}

/// The dialect most of `brush`'s faces use, Standard on a tie.
fn dialect_of(brush: &Brush) -> Dialect {
    let valve = brush
        .faces
        .iter()
        .filter(|face| face.surface.states_axes())
        .count();
    if 2 * valve > brush.faces.len() {
        Dialect::Valve
    } else {
        Dialect::Standard
    }
}

/// The texture covering most of `brush`'s face area, as the brush spells
/// it. Areas compare rounded to 1/1000 of a square unit; equal areas go to
/// the first name in byte order.
fn most_area(brush: &Brush, solid: &Solid) -> String {
    let faces = planed(brush);
    let mut areas: BTreeMap<&str, f64> = BTreeMap::new();
    for (plane, face) in &faces {
        let Some(at) = solid.planes.iter().position(|held| held == plane) else {
            continue;
        };
        let polygon: Vec<DVec3> = solid.faces[at].iter().map(Point::approx).collect();
        let mut twice = DVec3::ZERO;
        for (i, &vertex) in polygon.iter().enumerate() {
            twice += vertex.cross(polygon[(i + 1) % polygon.len()]);
        }
        *areas.entry(face.surface.texture.as_str()).or_default() += twice.length() / 2.0;
    }
    let mut best: Option<(&str, i64)> = None;
    for (name, area) in areas {
        let rounded = (area * 1000.0).round().to_i64().unwrap_or(i64::MAX);
        if best.is_none_or(|(_, most)| rounded > most) {
            best = Some((name, rounded));
        }
    }
    best.map_or_else(String::new, |(name, _)| name.to_string())
}
