//! What a cut takes: the brushes a selection stands for, and a `--cutter`
//! brush with its blades, its checks and its removal.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::cut::{Blade, Tool, axial_rank};
use super::{Held, copies, planed, sound};
use crate::map::exact::{Point, face_points};
use crate::map::verbs::Refusal;
use crate::map::verbs::edit::Session;
use crate::map::verbs::edit::remove::outermost;
use crate::map::view::{ObjectId, Owner};

/// A `--cutter` brush: what cuts, read as written, and every brush the run
/// removes with it.
pub(super) struct Cutter {
    held: Held,
    /// The cutter and its copies in the other instances of its link.
    pub(super) removed: Vec<Held>,
}

/// The brush `--cutter` names, as a tool and as brushes to remove. A
/// selection that names no single sound brush joins the run's problems; a
/// word the grammar cannot read fails the run, exit status 2.
pub(super) fn brush_cutter(
    session: &mut Session<'_>,
    typed: &str,
) -> Result<Option<(Tool, Cutter)>, Refusal> {
    let Some(object) = session.select_option("--cutter", typed)? else {
        return Ok(None);
    };
    let ObjectId::Brush(brush) = object else {
        let problem = format!("--cutter names {}, not one brush", session.describe(object));
        session.problems.push(problem);
        return Ok(None);
    };
    let held = Held::of_view(session, brush);
    let Some(solid) = sound(session, held) else {
        return Ok(None);
    };
    let mut blades: Vec<Blade> = planed(held.brush(session))
        .into_iter()
        .filter_map(|(plane, face)| {
            Some(Blade {
                points: face_points(&face)?,
                texture: Some(face.surface.texture.clone()),
                plane,
            })
        })
        .collect();
    // Stable: oblique planes keep their line order.
    blades.sort_by_key(|blade| axial_rank(&blade.plane));
    let mut removed = vec![held];
    match copies(session, held) {
        Ok(found) => removed.extend(found.into_iter().map(|(copy, _)| copy)),
        Err(reason) => push_once(session, reason),
    }
    Ok(Some((
        Tool::Cutter { solid, blades },
        Cutter { held, removed },
    )))
}

/// Whether the cutter stays out of the work: a cutter that is also
/// selected, or is a selected brush's copy, refuses.
pub(super) fn unselected(
    session: &mut Session<'_>,
    cutter: &Cutter,
    work: &[(Held, Option<Point>)],
) -> bool {
    let Some((held, by)) = work.iter().find(|(held, _)| cutter.removed.contains(held)) else {
        return true;
    };
    let problem = match by {
        None if *held == cutter.held => format!(
            "the --cutter {} is also selected; a cutter cuts the selection and goes",
            session.describe(cutter.held.object)
        ),
        _ => format!(
            "the --cutter {} is also selected: {} is its copy in another instance of `{}`",
            session.describe(cutter.held.object),
            session.describe(held.object),
            link_of(session, cutter.held)
        ),
    };
    session.problems.push(problem);
    false
}

/// Remove the cutter and its copies: left in place, a brush cutter would
/// fill the hole a carve opens or duplicate what an intersect keeps. One
/// that cut nothing goes too, and the run notes it. A removal must leave
/// no brush entity empty.
pub(super) fn remove_cutter(session: &mut Session<'_>, cutter: &Cutter, cut: bool) {
    if !cut {
        let note = format!(
            "{}: the cutter cut nothing; removed as every brush cutter is",
            session.describe(cutter.held.object)
        );
        session.notes.notes.push(note);
    }
    for &held in &cutter.removed {
        let view = &session.index.view;
        let entity = view
            .entities
            .iter()
            .position(|entity| entity.source == held.entity);
        if let Some(entity) = entity
            && view.entities[entity].is_brush_entity()
            && view.entities[entity].brushes.len() == 1
        {
            let problem = format!(
                "removing the --cutter {} leaves {} with no brush; remove the entity instead, \
                 or cut with a box",
                session.describe(held.object),
                session.describe(ObjectId::Entity(entity))
            );
            session.problems.push(problem);
            continue;
        }
        session.lock(held.object);
        if let Err(reason) = session.run.remove_brush(held.id) {
            session.problems.push(reason);
        }
    }
}

/// Push `problem` unless the run already holds it: a link that cannot be
/// mirrored refuses once, however many of its brushes the run reaches.
pub(super) fn push_once(session: &mut Session<'_>, problem: String) {
    if !session.problems.contains(&problem) {
        session.problems.push(problem);
    }
}

/// `link:<id>` for the link `held` sits inside.
pub(super) fn link_of(session: &Session<'_>, held: Held) -> String {
    session
        .links
        .place(held.entity)
        .map(|place| format!("link:{}", session.links.links[place.link].id))
        .unwrap_or_default()
}

/// The brushes the selection stands for: a brush itself, a brush entity's
/// brushes, every brush in a group at any depth, a region's brush entities'
/// brushes. Each once, in selection order.
pub(super) fn brushes_of(session: &mut Session<'_>, selected: &[ObjectId]) -> Vec<Held> {
    let objects = outermost(&session.index, selected);
    let mut found: Vec<usize> = Vec::new();
    for object in objects {
        let index = &session.index;
        let view = &index.view;
        let entity_brushes = |entity: usize, found: &mut Vec<usize>| {
            found.extend(view.entities[entity].brushes.clone());
        };
        match object {
            ObjectId::Brush(brush) => found.push(brush),
            ObjectId::Entity(entity) if view.entities[entity].is_brush_entity() => {
                entity_brushes(entity, &mut found);
            }
            ObjectId::Region(region) => {
                for &entity in &index.meta.regions[region].entities {
                    entity_brushes(entity, &mut found);
                }
            }
            ObjectId::Group(group) => {
                for (brush, held) in view.brushes.iter().enumerate() {
                    let inside = match held.owner {
                        Owner::World => index.contains(group, ObjectId::Brush(brush)),
                        Owner::Entity(entity) => index.contains(group, ObjectId::Entity(entity)),
                    };
                    if inside {
                        found.push(brush);
                    }
                }
            }
            _ => {
                let problem = format!(
                    "{} holds no brush to cut; select brushes, or a group or brush entity \
                     holding them",
                    session.describe(object)
                );
                session.problems.push(problem);
            }
        }
    }
    let mut seen = Vec::new();
    found.retain(|brush| {
        let fresh = !seen.contains(brush);
        seen.push(*brush);
        fresh
    });
    found
        .into_iter()
        .map(|brush| Held::of_view(session, brush))
        .collect()
}
