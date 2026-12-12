//! The faces a cut exposes: the points a blade may state them by, the
//! dialect they take, and the texture covering most of the source brush.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeMap;

use glam::DVec3;
use num_traits::ToPrimitive;

use super::cut::Blade;
use super::planed;
use crate::map::document::Brush;
use crate::map::exact::{Dialect, Plane, Point, Solid, as_printed};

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
pub(super) fn dialect_of(brush: &Brush) -> Dialect {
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
pub(super) fn most_area(brush: &Brush, solid: &Solid) -> String {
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
