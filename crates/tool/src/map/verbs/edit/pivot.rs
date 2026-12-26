//! The pivot `rotate` and the plane `mirror` take with no `--about`: where
//! TrenchBroom 2026.2 puts them (`RotateTool::resetRotationCenter`,
//! `MapViewBase::flip`), in exact decimals so that a snapped one is a true
//! multiple of the grid.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use num_traits::{Signed, ToPrimitive};

use super::grid_test::vertices;
use super::linked_exact::origin;
use crate::map::exact::{Point, Q, decimal, face_points, printed};
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::style;
use crate::map::view::{ObjectId, Owner};

/// How far the box of a point entity whose class gives none reaches from
/// its origin (`EntityNode::DefaultBounds`).
const DEFAULT_REACH: f64 = 8.0;

/// TrenchBroom's smallest grid, 1/8. Its flip snaps to half the grid but
/// never below this one.
fn smallest_grid() -> Q {
    Q::new(1.into(), 8.into())
}

/// What a pivot is read from: the map, and the boxes of its point entities.
#[derive(Clone, Copy)]
pub(super) struct Measured<'a> {
    pub(super) index: &'a Index<'a>,
    pub(super) definitions: &'a Definitions,
}

/// Where `rotate` turns `selected`: the centre of its bounds snapped to
/// `grid`, unsnapped without one. A point entity alone turns about its own
/// origin. `None` when the selection has no bounds.
pub(super) fn of_rotate(
    map: Measured<'_>,
    selected: &[ObjectId],
    grid: &Option<Q>,
) -> Option<Point> {
    if let [ObjectId::Entity(entity)] = *selected
        && !map.index.view.entities[entity].is_brush_entity()
    {
        return Some(stated(&origin_of(map.index, entity)?));
    }
    let centre = centre(map, selected)?;
    Some(match grid {
        Some(step) => snapped(&centre, step),
        None => stated(&centre),
    })
}

/// Where `mirror` flips `selected`, a point on the plane: the centre of its
/// bounds snapped to half of `grid`, so that a selection an odd number of
/// steps wide flips in place; to `grid` itself when that is TrenchBroom's
/// smallest or finer, and to its smallest without one. `None` when the
/// selection has no bounds.
pub(super) fn of_mirror(
    map: Measured<'_>,
    selected: &[ObjectId],
    grid: &Option<Q>,
) -> Option<Point> {
    let step = match grid {
        Some(step) if *step > smallest_grid() => step / Q::from_integer(2.into()),
        Some(step) => step.clone(),
        None => smallest_grid(),
    };
    Some(snapped(&centre(map, selected)?, &step))
}

/// `point` with each coordinate at the nearest multiple of `step`, halves
/// away from zero, as `vm::snap` rounds.
fn snapped(point: &Point, step: &Q) -> Point {
    Point(std::array::from_fn(|axis| {
        (&point.0[axis] / step).round() * step
    }))
}

/// `point` as the nearest numbers a map can state, so that the pivot the
/// run reports, typed after `--about`, gives the same turn.
fn stated(point: &Point) -> Point {
    Point(std::array::from_fn(|axis| {
        let value = &point.0[axis];
        if printed(value).is_some() {
            return value.clone();
        }
        value
            .to_f64()
            .and_then(|near| decimal(&style::number(near), true))
            .unwrap_or_else(|| value.clone())
    }))
}

fn centre(map: Measured<'_>, selected: &[ObjectId]) -> Option<Point> {
    let mut held = selected.iter().flat_map(|&object| corners(map, object));
    let first = held.next()?;
    let (low, high) = held.fold((first.clone(), first), |(low, high), point| {
        let pick = |a: Point, greatest: bool| {
            Point(std::array::from_fn(|axis| {
                let (a, b) = (&a.0[axis], &point.0[axis]);
                if greatest { a.max(b) } else { a.min(b) }.clone()
            }))
        };
        (pick(low, false), pick(high, true))
    });
    let two = Q::from_integer(2.into());
    Some(Point(low.add(&high).0.map(|sum| sum / &two)))
}

/// Points whose bounds are `object`'s logical bounds in TrenchBroom: a
/// point entity's definition box, a brush's vertices, and the members of a
/// brush entity or a group. None for what no motion carries.
fn corners(map: Measured<'_>, object: ObjectId) -> Vec<Point> {
    let index = map.index;
    let view = &index.view;
    match object {
        ObjectId::Worldspawn | ObjectId::Layer(_) | ObjectId::Face(_) => Vec::new(),
        ObjectId::Brush(brush) => {
            let (entity, held) = view.brushes[brush].source;
            let brush = &view.document.entities[entity].brushes[held];
            let solid = vertices(brush);
            if !solid.is_empty() {
                return solid.iter().map(corrected).collect();
            }
            // Not a closed solid: it counts by its face points, as the lock
            // test counts it.
            brush
                .faces
                .iter()
                .filter_map(face_points)
                .flatten()
                .collect()
        }
        ObjectId::Entity(entity) if view.entities[entity].is_brush_entity() => view.entities
            [entity]
            .brushes
            .clone()
            .flat_map(|brush| corners(map, ObjectId::Brush(brush)))
            .collect(),
        ObjectId::Entity(entity) => box_corners(map, entity),
        ObjectId::Region(region) => index.meta.regions[region]
            .entities
            .iter()
            .flat_map(|&entity| corners(map, ObjectId::Entity(entity)))
            .collect(),
        ObjectId::Group(group) => {
            let entities = (0..view.entities.len()).map(ObjectId::Entity);
            let brushes = (0..view.brushes.len())
                .filter(|&brush| view.brushes[brush].owner == Owner::World)
                .map(ObjectId::Brush);
            entities
                .chain(brushes)
                .filter(|&member| index.contains(group, member))
                .flat_map(|member| corners(map, member))
                .collect()
        }
    }
}

/// `vertex` with each coordinate within 0.001 of a whole number at that
/// number, as TrenchBroom keeps a brush's vertices
/// (`Brush::updateGeometryFromFaces`).
fn corrected(vertex: &Point) -> Point {
    let near = Q::new(1.into(), 1000.into());
    Point(std::array::from_fn(|axis| {
        let value = &vertex.0[axis];
        let whole = value.round();
        if (value - &whole).abs() < near {
            whole
        } else {
            value.clone()
        }
    }))
}

/// The least and greatest corner of a point entity's box.
fn box_corners(map: Measured<'_>, entity: usize) -> Vec<Point> {
    let held = map.index.view.entity(entity);
    let (low, high) = map
        .definitions
        .of_entity(held)
        .found
        .and_then(|class| class.size)
        .unwrap_or(([-DEFAULT_REACH; 3], [DEFAULT_REACH; 3]));
    let Some(origin) = origin_of(map.index, entity) else {
        return Vec::new();
    };
    [low, high]
        .into_iter()
        .filter_map(|corner| {
            let [x, y, z] = corner.map(Q::from_float);
            Some(origin.add(&Point([x?, y?, z?])))
        })
        .collect()
}

/// A point entity's origin as the decimals written, zero when it has none.
/// `None` for one that does not read, which the run refuses.
fn origin_of(index: &Index<'_>, entity: usize) -> Option<Point> {
    let held = index.view.entity(entity);
    if held.property("origin").is_none() {
        let zero = || Q::from_integer(0.into());
        return Some(Point([zero(), zero(), zero()]));
    }
    origin(held)
}
