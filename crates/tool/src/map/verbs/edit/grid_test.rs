//! The grid test of the verbs that carry whole objects: a vertex on the grid
//! stays on it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::Session;
use super::exact_args::point_text;
use super::rigid::Parts;
use crate::map::document::Brush;
use crate::map::exact::{ExactMotion, Point, Q, Solid, decimal, on_grid, printed};
use crate::map::geometry::{Hull, Plane};
use crate::map::style;
use crate::map::vm;

/// Refuse each vertex on `grid` that `motion`, the selected objects' own,
/// takes off it. A vertex already off the grid may stay off it. A brush that
/// goes as a linked copy is not tested: its instance may stand anywhere.
pub(super) fn grid_test(
    session: &mut Session<'_>,
    parts: &Parts,
    motion: &ExactMotion,
    grid: &Option<Q>,
) {
    let Some(step) = grid else {
        return;
    };
    let lies = |point: &Point| point.0.iter().all(|value| on_grid(value, step));
    let document = session.index.view.document;
    for part in parts.brushes.iter().filter(|part| part.copy.is_none()) {
        let Some((entity, held)) = part.brush_as_read(session) else {
            continue;
        };
        let off = vertices(&document.entities[entity].brushes[held])
            .into_iter()
            .filter(lies)
            .map(|vertex| (motion.point(&vertex), vertex))
            .find(|(landed, _)| !lies(landed));
        if let Some((landed, vertex)) = off {
            let problem = format!(
                "{}: vertex {} would land on {}, off grid {}; pass a finer --grid, or --grid none",
                session.describe(part.object),
                point_text(&vertex),
                point_text(&landed),
                printed(step).unwrap_or_default(),
            );
            session.problems.push(problem);
        }
    }
}

/// The vertices of `brush`, read exactly where it is a sound solid so read,
/// else as the lock test reads them and as TrenchBroom corrects them: whole
/// where within 0.001 of a whole number (`Brush::updateGeometryFromFaces`).
pub(super) fn vertices(brush: &Brush) -> Vec<Point> {
    if let Ok(solid) = Solid::of_brush(brush) {
        return solid.vertices().into_iter().cloned().collect();
    }
    let planes: Vec<Option<Plane>> = brush
        .faces
        .iter()
        .map(|face| Plane::from_points(&face.points))
        .collect();
    let read = |value: f64| decimal(&style::number(vm::correct(value, 0)), true);
    Hull::of(&planes)
        .iter()
        .flat_map(|hull| &hull.faces)
        .flat_map(|face| &face.polygon)
        .filter_map(|point| Some(Point([read(point.x)?, read(point.y)?, read(point.z)?])))
        .collect()
}
