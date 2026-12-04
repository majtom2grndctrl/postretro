//! Checking a merged map against its plan before anything reaches the disk.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::Plan;
use super::linked::{self, FaceOrder, Match};
use super::pool::Fate;
use super::rewrite::written_order;
use super::rule::Shape;
use crate::map::document::{Brush, Document, Entity};
use crate::map::geometry::{ON_PLANE_EPSILON, area, perimeter};
use crate::map::selection::{LinkSet, Selection};

/// Re-read the edited `text` and check it against `plan`: the same entities
/// and keys; every brush the plan removes gone and no other; every brush it
/// leaves alone the same bytes; every brush it rewrites built from exactly
/// the planned lines and bounding the planned solid; and linked instances
/// still the copies they were proved to be. Returns the new brush count.
pub(super) fn verify(before: &Document, plan: &Plan, text: &str) -> Result<usize, String> {
    let wrong = |what: &str| format!("internal error: the merged map {what}");
    let after = Document::parse(text.to_string())
        .map_err(|error| wrong(&format!("does not parse ({error})")))?;
    if after.entities.len() != before.entities.len() {
        return Err(wrong("lost or gained an entity"));
    }
    let entities = before.entities.iter().zip(&after.entities).zip(&plan.fates);
    for (index, ((old, new), fates)) in entities.enumerate() {
        if old.properties != new.properties {
            return Err(wrong("changed an entity's keys"));
        }
        let fates = fates.as_deref().unwrap_or_default();
        let removed = fates.iter().filter(|fate| fate.is_removed()).count();
        if new.brushes.len() + removed != old.brushes.len() {
            return Err(wrong("has an unplanned brush count"));
        }
        let mut survivors = new.brushes.iter();
        for (brush_index, brush) in old.brushes.iter().enumerate() {
            let fate = fates.get(brush_index).unwrap_or(&Fate::Unchanged);
            if fate.is_removed() {
                continue;
            }
            let written = survivors.next().ok_or_else(|| wrong("lost a brush"))?;
            let fault = match fate {
                Fate::Rewritten(shape) => {
                    rewritten_fault(before, old, brush_index, shape, &after, written)
                }
                _ => (before.text()[brush.block.clone()] != after.text()[written.block.clone()])
                    .then_some("is not the bytes it was"),
            };
            if let Some(fault) = fault {
                return Err(wrong(&format!(
                    "has a brush that {fault} (entity {index}, brush {brush_index})"
                )));
            }
        }
    }

    if Selection::of(&after).link_sets != plan.selection.link_sets {
        return Err(wrong("regrouped its linked groups"));
    }
    for (set, matches) in plan.selection.link_sets.iter().zip(&plan.matches) {
        // A set that did not match was left alone, bytes and all.
        let Some(matches) = matches else {
            continue;
        };
        let still = planned_orders(before, plan, set, matches)
            .is_some_and(|orders| linked::still_match(&after, set, matches, &orders));
        if !still {
            return Err(wrong("has linked instances that no longer match"));
        }
    }
    Ok(after.brush_count())
}

/// What is wrong with `written`, the brush on disk that the plan says is
/// `shape`: old brush `index` of `entity` after absorbing others.
fn rewritten_fault(
    before: &Document,
    entity: &Entity,
    index: usize,
    shape: &Shape,
    after: &Document,
    written: &Brush,
) -> Option<&'static str> {
    let order = written_order(index, entity.brushes[index].faces.len(), &shape.sources);
    if written.faces.len() != order.len() {
        return Some("has an unplanned face count");
    }
    // The solid the written lines bound, against the planned one. Slack is
    // scaled to this brush: an error the size of a brush must not hide in
    // the size of a level.
    let Some(rebuilt) = Shape::from_brush(index, written) else {
        return Some("is no longer a closed convex solid");
    };
    let planned = &shape.solid;
    let slack = ON_PLANE_EPSILON * planned.surface_area() + 1e-9 * planned.volume;
    if (rebuilt.solid.volume - planned.volume).abs() > slack {
        return Some("has an unplanned volume");
    }
    let surfaces: Vec<_> = shape.surfaces().collect();
    for (position, source) in order.iter().enumerate() {
        let planned_face = shape.sources.iter().position(|planned| planned == source)?;
        let expected = area(&planned.faces[planned_face]);
        let face = &rebuilt.solid.faces[position];
        if (area(face) - expected).abs() > ON_PLANE_EPSILON * perimeter(face) + 1e-9 * expected {
            return Some("has a face of an unplanned size");
        }
        // The line itself: the planned surface, and not a byte reformatted.
        let line = &written.faces[position];
        let original = &entity.brushes[source.brush].faces[source.face];
        if line.surface != *surfaces[planned_face]
            || after.text()[line.line.clone()] != before.text()[original.line.clone()]
        {
            return Some("has a face line that is not the planned one");
        }
    }
    None
}

/// How each instance's faces correspond to the first instance's once the
/// plan is carried out, per instance. `None` when the plan does not treat
/// the instances alike, which is itself a fault.
///
/// Before the merge `matches` holds the correspondence. A rewritten brush
/// lists its faces in a new order in each instance, but the pool merged the
/// same faces in all of them: face `n` of the planned shape is the same
/// face in every instance.
fn planned_orders(
    before: &Document,
    plan: &Plan,
    set: &LinkSet,
    matches: &[Match],
) -> Option<Vec<FaceOrder>> {
    let first = set.instances.first()?;
    set.instances
        .iter()
        .zip(matches)
        .map(|(members, proof)| {
            members
                .iter()
                .zip(first)
                .zip(&proof.order)
                .map(|((&entity, &first_entity), order)| {
                    let (Some(fates), Some(first_fates)) =
                        (&plan.fates[entity], &plan.fates[first_entity])
                    else {
                        // Untouched in both, or the fault is caught below
                        // as a correspondence that no longer holds.
                        return Some(order.clone());
                    };
                    let face_count = |entity: usize, brush: usize| {
                        before.entities[entity].brushes[brush].faces.len()
                    };
                    let mut orders = Vec::new();
                    for (brush, (fate, first_fate)) in fates.iter().zip(first_fates).enumerate() {
                        match (fate, first_fate) {
                            (Fate::Removed, Fate::Removed) => {}
                            (Fate::Unchanged, Fate::Unchanged) => orders.push(order[brush].clone()),
                            (Fate::Rewritten(shape), Fate::Rewritten(first_shape)) => {
                                let written =
                                    written_order(brush, face_count(entity, brush), &shape.sources);
                                let first_written = written_order(
                                    brush,
                                    face_count(first_entity, brush),
                                    &first_shape.sources,
                                );
                                let position = |sources: &[_], source| {
                                    sources.iter().position(|candidate| *candidate == source)
                                };
                                let brush_order = first_written
                                    .iter()
                                    .map(|&source| {
                                        let planned = position(&first_shape.sources, source)?;
                                        position(&written, *shape.sources.get(planned)?)
                                    })
                                    .collect::<Option<Vec<usize>>>()?;
                                orders.push(brush_order);
                            }
                            _ => return None,
                        }
                    }
                    Some(orders)
                })
                .collect()
        })
        .collect()
}
