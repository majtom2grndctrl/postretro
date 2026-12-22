//! `move`: point entities, brush entities, brushes and groups, by a vector,
//! with texture lock always on. A moved group's `_tb_transformation`, and
//! every nested group's, composes the translation. A texture whose size the
//! lock cannot find warns. Inside a linked instance each copy's faces take
//! the moved face carried into the copy's frame, as TrenchBroom's sync
//! writes them.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::face_carry::{self, BrushIndex, Difference};
use super::linked::Links;
use super::remove::{mirrored, outermost};
use super::{Seams, Session, entity_node, open, path_and_rest};
use crate::map::document::{Brush, NodeId};
use crate::map::edit::lock::shape_of;
use crate::map::edit::ops::{parse_vector, typed_vector};
use crate::map::edit::translate::centres;
use crate::map::edit::uv;
use crate::map::index::Index;
use crate::map::merge::linked::Motion;
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};
use crate::map::view::{ObjectId, Owner};
use crate::map::vm;

pub(super) fn move_(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "move")?;
    // The vector is the last word, `x,y,z`; its commas tell it from a
    // selection term.
    let delta = match terms.pop() {
        Some(text) if text.contains(',') => {
            typed_vector(&text).map_err(|reason| usage(format!("move: {reason}")))?
        }
        Some(text) => {
            return Err(usage(format!(
                "move needs a selection and a vector x,y,z last, not `{text}`"
            )));
        }
        None => return Err(usage("move needs a selection and a vector x,y,z")),
    };
    if terms.is_empty() {
        return Err(usage("move needs a selection and a vector x,y,z"));
    }
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;
    let objects = outermost(&session.index, &selected);

    // Each selected object by the vector, then its copy in every other
    // instance of a link it sits inside, by the vector turned into that
    // instance's frame. A whole instance moves alone.
    let mut work: Vec<(ObjectId, DVec3)> = Vec::new();
    let mut as_copies: HashSet<ObjectId> = HashSet::new();
    for object in objects {
        if work.iter().any(|&(done, _)| done == object) {
            continue;
        }
        work.push((object, delta));
        match mirrored(&session, object) {
            Ok(copies) => {
                for (copy, motion) in copies {
                    if !work.iter().any(|&(done, _)| done == copy) {
                        work.push((copy, motion.vector(delta)));
                        as_copies.insert(copy);
                    }
                }
            }
            Err(reason) => session.problems.push(reason),
        }
    }
    let work = once_each(&session.index, &session.links, work);

    // What each object moves: point entities, brushes and groups by node.
    let mut points: Vec<(ObjectId, NodeId, DVec3)> = Vec::new();
    let mut brushes: Vec<(NodeId, DVec3)> = Vec::new();
    let mut groups: Vec<(NodeId, DVec3)> = Vec::new();
    // Brushes moved as a linked copy of a moved brush.
    let mut copy_brushes: HashSet<NodeId> = HashSet::new();
    for (object, delta) in work {
        let first = brushes.len();
        let index = &session.index;
        let view = &index.view;
        let brush_node = |brush: usize| {
            let (entity, held) = view.brushes[brush].source;
            view.document.entities[entity].brushes[held].id
        };
        let entity_parts = |entity: usize, points: &mut Vec<_>, brushes: &mut Vec<_>| {
            let held = &view.entities[entity];
            if held.is_brush_entity() {
                brushes.extend(held.brushes.clone().map(|brush| (brush_node(brush), delta)));
            } else {
                let id = entity_node(index, ObjectId::Entity(entity)).expect("an entity");
                points.push((ObjectId::Entity(entity), id, delta));
            }
        };
        match object {
            ObjectId::Worldspawn | ObjectId::Layer(_) | ObjectId::Face(_) => {
                let problem = format!(
                    "{} cannot move; move entities, brushes or groups",
                    session.describe(object)
                );
                session.problems.push(problem);
                continue;
            }
            ObjectId::Entity(entity) => entity_parts(entity, &mut points, &mut brushes),
            ObjectId::Region(region) => {
                for &entity in &index.meta.regions[region].entities {
                    entity_parts(entity, &mut points, &mut brushes);
                }
            }
            ObjectId::Brush(brush) => brushes.push((brush_node(brush), delta)),
            ObjectId::Group(group) => {
                if session.links.is_instance(group)
                    && let Err(reason) = session.links.touch_instance(view.document, group)
                {
                    session.problems.push(reason);
                }
                groups.push((view.document.entities[view.groups[group].source].id, delta));
                for (other, held) in view.groups.iter().enumerate() {
                    if index.contains(group, ObjectId::Group(other)) {
                        groups.push((view.document.entities[held.source].id, delta));
                    }
                }
                for entity in 0..view.entities.len() {
                    if index.contains(group, ObjectId::Entity(entity)) {
                        entity_parts(entity, &mut points, &mut brushes);
                    }
                }
                for (brush, held) in view.brushes.iter().enumerate() {
                    if held.owner == Owner::World && index.contains(group, ObjectId::Brush(brush)) {
                        brushes.push((brush_node(brush), delta));
                    }
                }
            }
        }
        if as_copies.contains(&object) {
            copy_brushes.extend(brushes[first..].iter().map(|&(id, _)| id));
        }
        session.lock(object);
    }

    warn_of_unsized_wraps(&mut session, &sizes, &brushes);
    let size = |texture: &str| sizes.size(texture);
    for (object, id, delta) in points {
        if let Err(reason) = session.run.translate_origin(id, delta) {
            let problem = format!("{}: {reason}", session.describe(object));
            session.problems.push(problem);
            continue;
        }
        let origin = session
            .run
            .entity(id)
            .and_then(|entity| entity.property("origin"))
            .and_then(parse_vector);
        if let Some(origin) = origin {
            let hits = session.locks.point(origin);
            to_place(&mut session, object, hits);
        }
    }
    for &(id, delta) in &brushes {
        if let Err(reason) = session.run.translate_brush(id, delta, size) {
            session.problems.push(reason);
            continue;
        }
        let shape = session
            .run
            .doc
            .brush_position(id)
            .and_then(|(entity, held)| shape_of(&session.run.doc.entities[entity].brushes[held]));
        if let Some(shape) = shape {
            let hits = session.locks.solid(&shape);
            let object = brush_object(&session, id);
            to_place(&mut session, object, hits);
        }
    }
    sync_copies(&mut session, &sizes, &brushes, &copy_brushes);
    for (id, delta) in groups {
        if let Err(reason) = session.run.translate_group(id, delta) {
            session.problems.push(reason);
        }
    }
    session.finish(seams)
}

/// One face of a moved brush and its copy in another linked instance.
struct Sync<'d> {
    /// The source brush as read, and how far it moved.
    source: (&'d Brush, DVec3),
    line: usize,
    /// The copy brush as read, how far it moved, and the face's line in it.
    copy: (&'d Brush, DVec3, usize),
    /// From the source's instance into the copy's.
    motion: Motion,
    /// The copy's face and the source's, as read, and what the copy held
    /// otherwise than the source's carried, for the run's note.
    differed: Option<(usize, usize, Difference)>,
}

/// Give each face of a brush moved as a linked copy the moved source face
/// carried into its frame with texture lock, as TrenchBroom's linked sync
/// writes it: the sync re-clones the moved source instance into each other
/// instance through `brush.transform(…, true)` (`LinkedGroupUtils.cpp`).
/// The copy's own move by its vector keeps the texture where it lies, but
/// turns a Valve 220 rotation field by the angle from the copy's own `u` to
/// `v`, which a mirror reverses, where the sync turns the source's. The
/// points stay as the copy's move left them. A copy brush the run moves
/// some other way as well, inside a whole instance it moves, keeps its
/// moves. A copy face that, as read, drew its texture differently from the
/// source's carried, or held other flags, is noted, as a face verb's carry notes it.
fn sync_copies(
    session: &mut Session<'_>,
    sizes: &TextureSizes,
    brushes: &[(NodeId, DVec3)],
    copies: &HashSet<NodeId>,
) {
    if copies.is_empty() {
        return;
    }
    let document = &session.opening.input.maps[0].document;
    // Each moved brush's move, and whether it moves once.
    let mut moves: HashMap<NodeId, (DVec3, bool)> = HashMap::new();
    for &(id, delta) in brushes {
        moves
            .entry(id)
            .and_modify(|(_, once)| *once = false)
            .or_insert((delta, true));
    }
    let moved_once = |id: NodeId| {
        moves
            .get(&id)
            .filter(|&&(_, once)| once)
            .map(|&(delta, _)| delta)
    };
    let mut syncs: Vec<Sync<'_>> = Vec::new();
    let mut faces = BrushIndex::default();
    for &(id, delta) in brushes {
        if delta == DVec3::ZERO || copies.contains(&id) || moved_once(id).is_none() {
            continue;
        }
        let Some((entity, at)) = document.brush_position(id) else {
            continue;
        };
        let Some(place) = session.links.place(entity) else {
            continue;
        };
        let source = &document.entities[entity].brushes[at];
        for line in 0..source.faces.len() {
            // A link that does not prove copies has refused the run already.
            let Ok(counterparts) = session.links.face_counterparts(document, place, at, line)
            else {
                continue;
            };
            let held = faces.face(&session.index, (entity, at), line);
            let differing =
                face_carry::differing(&session.index, &mut faces, held, &counterparts, sizes);
            for (counterpart, differed) in counterparts.iter().zip(differing) {
                let copy = &document.entities[counterpart.copy.entity].brushes[counterpart.brush];
                let Some(copy_delta) = moved_once(copy.id).filter(|_| copies.contains(&copy.id))
                else {
                    continue;
                };
                let differed = differed.map(|difference| {
                    let copy = faces.held_face(&session.index, counterpart);
                    (copy.face, held.face, difference)
                });
                syncs.push(Sync {
                    source: (source, delta),
                    line,
                    copy: (copy, copy_delta, counterpart.line),
                    motion: Motion {
                        rotation: counterpart.copy.motion.linear,
                        translation: counterpart.copy.motion.translation,
                    },
                    differed,
                });
            }
        }
    }
    for sync in syncs {
        let (source_read, source_delta) = sync.source;
        let (copy_read, copy_delta, copy_line) = sync.copy;
        let moved = |read: &Brush| {
            let (entity, held) = session.run.doc.brush_position(read.id)?;
            Some(session.run.doc.entities[entity].brushes[held].clone())
        };
        let (Some(source), Some(copy)) = (moved(source_read), moved(copy_read)) else {
            continue;
        };
        let (Some(line), Some(copy_line)) = (
            moved_line(source_read, &source, sync.line, source_delta),
            moved_line(copy_read, &copy, copy_line, copy_delta),
        ) else {
            continue;
        };
        let face = &source.faces[line];
        let centre = centres(&source.faces)[line];
        let size = sizes.size(&face.surface.texture);
        let mut synced = copy.faces[copy_line].clone();
        let surface = uv::transform_onto(face, centre, &sync.motion, &synced.points, size);
        if synced.surface == surface {
            continue;
        }
        synced.surface = surface;
        synced.source.text = None;
        if let Err(reason) = session.run.replace_face(copy.id, copy_line, synced) {
            session.problems.push(reason);
            continue;
        }
        if let Some((copy, source, difference)) = sync.differed {
            let note = face_carry::differed(session, copy, source, difference);
            session.notes.notes.push(note);
        }
    }
}

/// Where face `line` of `read` lands in `moved`, the brush moved by `delta`
/// and its faces re-sorted: the line whose points are its points moved and
/// snapped within 0.001, as the move snaps them.
fn moved_line(read: &Brush, moved: &Brush, line: usize, delta: DVec3) -> Option<usize> {
    let points = read.faces[line].points.map(|point| {
        let shifted = point + delta;
        DVec3::new(
            vm::correct(shifted.x, 0),
            vm::correct(shifted.y, 0),
            vm::correct(shifted.z, 0),
        )
    });
    moved.faces.iter().position(|face| face.points == points)
}

/// `work` without each object a container in it takes along, directly or
/// as a mirrored copy, so that object moves once, with the container: a
/// member of a group, and a brush of a brush entity. A whole linked
/// instance between a group and its member keeps the member: the
/// instance's move shifts its frame, and the member still takes its own
/// move inside that frame. No group sits between an entity and its brush.
pub(super) fn once_each(
    index: &Index<'_>,
    links: &Links,
    work: Vec<(ObjectId, DVec3)>,
) -> Vec<(ObjectId, DVec3)> {
    let frames: Vec<usize> = links
        .links
        .iter()
        .flat_map(|link| &link.instances)
        .map(|instance| instance.group)
        .collect();
    let groups: Vec<usize> = work
        .iter()
        .filter_map(|&(object, _)| match object {
            ObjectId::Group(group) => Some(group),
            _ => None,
        })
        .collect();
    let in_group = |object: ObjectId| {
        groups.iter().any(|&group| {
            ObjectId::Group(group) != object
                && index.contains(group, object)
                && !frames.iter().any(|&frame| {
                    (frame == group || index.contains(group, ObjectId::Group(frame)))
                        && index.contains(frame, object)
                })
        })
    };
    let with_entity = |object: ObjectId| match object {
        ObjectId::Brush(brush) => match index.view.brushes[brush].owner {
            Owner::Entity(entity) => work
                .iter()
                .any(|&(other, _)| other == ObjectId::Entity(entity)),
            Owner::World => false,
        },
        _ => false,
    };
    work.iter()
        .copied()
        .filter(|&(object, _)| !in_group(object) && !with_entity(object))
        .collect()
}

/// Texture lock wraps a moved face's offsets by its texture's size, and by
/// one texel when that texture is not found or its PNG cannot be read; each
/// such texture warns once, as a linked face carry warns.
fn warn_of_unsized_wraps(
    session: &mut Session<'_>,
    sizes: &TextureSizes,
    brushes: &[(NodeId, DVec3)],
) {
    let document = &session.opening.input.maps[0].document;
    let mut warnings = Vec::new();
    for &(id, delta) in brushes {
        // A zero move leaves the brush as it is.
        let Some((entity, held)) = document.brush_position(id).filter(|_| delta != DVec3::ZERO)
        else {
            continue;
        };
        for face in &document.entities[entity].brushes[held].faces {
            let texture = &face.surface.texture;
            if uv::wraps(&face.surface)
                && let Some(warning) = sizes.lookup(texture).wrap_warning(texture)
            {
                warnings.push(warning);
            }
        }
    }
    for warning in warnings {
        session.notes.warn_once(warning);
    }
}

/// The brush `id` as read.
fn brush_object(session: &Session<'_>, id: NodeId) -> ObjectId {
    let view = &session.index.view;
    (0..view.brushes.len())
        .find(|&brush| {
            let (entity, held) = view.brushes[brush].source;
            view.document.entities[entity].brushes[held].id == id
        })
        .map_or(ObjectId::Worldspawn, ObjectId::Brush)
}

/// The lock test at an object's new place.
fn to_place(session: &mut Session<'_>, object: ObjectId, hits: Vec<crate::map::edit::lock::Hit>) {
    let descriptor = session.describe(object);
    for hit in hits {
        if session.common.force_lock {
            session
                .notes
                .notes
                .push(format!("{descriptor}: moved into {hit} (--force-lock)"));
        } else {
            session.problems.push(format!(
                "{descriptor} would move into {hit}; pass --force-lock only when the author asks for it"
            ));
        }
    }
}
