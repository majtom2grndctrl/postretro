//! What the verbs that carry whole objects by a rigid motion share: the
//! selection with its copies in every linked instance, the order motions
//! compose in, the operations on each entity, brush and group, the faces a
//! linked copy takes from its source, and the grid and lock tests.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use super::Session;
use super::exact_args::point_text;
use super::face_carry::{self, BrushIndex, Difference};
use super::linked::Links;
use super::remove::{mirrored, outermost};
use crate::map::document::{Brush, NodeId};
use crate::map::edit::lock::{Hit, shape_of};
use crate::map::edit::ops::parse_vector;
use crate::map::edit::transform::{centres, moved_points};
use crate::map::edit::uv;
use crate::map::exact::{ExactMotion, Point, Q, Solid, on_grid, printed};
use crate::map::geometry::{Hull, Plane};
use crate::map::index::Index;
use crate::map::merge::linked::Motion;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::{ObjectId, Owner};

/// The verb a run carries objects for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verb {
    Move,
    Clone,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Clone => "clone",
        }
    }
}

/// One object to carry, and by what.
#[derive(Debug, Clone, Copy)]
pub(super) struct Work {
    pub(super) object: ObjectId,
    pub(super) motion: Motion,
    /// It goes as the copy, in another linked instance, of an object that
    /// goes.
    pub(super) copy: bool,
}

/// Each selected object by `motion`, then its copy in every other instance
/// of a link it sits inside, by the motion turned into that instance's
/// frame; a whole instance goes alone. Each object once, with the outermost
/// container that takes it along. A member that also goes with a whole
/// instance comes before that instance: its own motion stands in the frame
/// as read, and the instance's then carries the frame.
pub(super) fn expand(
    session: &mut Session<'_>,
    selected: &[ObjectId],
    motion: &Motion,
) -> Vec<Work> {
    let mut work: Vec<Work> = Vec::new();
    for object in outermost(&session.index, selected) {
        let held = |work: &[Work], object| work.iter().any(|done| done.object == object);
        if held(&work, object) {
            continue;
        }
        work.push(Work {
            object,
            motion: *motion,
            copy: false,
        });
        match mirrored(session, object) {
            Ok(copies) => {
                for (copy, frame) in copies {
                    if !held(&work, copy) {
                        work.push(Work {
                            object: copy,
                            motion: motion.within(&frame),
                            copy: true,
                        });
                    }
                }
            }
            Err(reason) => session.problems.push(reason),
        }
    }
    let work = once_each(&session.index, &session.links, work);
    let (inside, outside): (Vec<Work>, Vec<Work>) = work
        .iter()
        .partition(|held| goes_within(&session.index, &work, held.object));
    [inside, outside].concat()
}

/// Whether `object` lies inside a group that is itself in `work`: a member
/// of a linked instance the run carries whole as well.
pub(super) fn goes_within(index: &Index<'_>, work: &[Work], object: ObjectId) -> bool {
    work.iter().any(|held| match held.object {
        ObjectId::Group(group) => index.contains(group, object),
        _ => false,
    })
}

/// `work` without each object a container in it takes along, directly or
/// as a mirrored copy, so that object moves once, with the container: a
/// member of a group, and a brush of a brush entity. A whole linked
/// instance between a group and its member keeps the member: the
/// instance's motion carries its frame, and the member still takes its own
/// motion inside that frame. No group sits between an entity and its brush.
pub(super) fn once_each(index: &Index<'_>, links: &Links, work: Vec<Work>) -> Vec<Work> {
    let frames: Vec<usize> = links
        .links
        .iter()
        .flat_map(|link| &link.instances)
        .map(|instance| instance.group)
        .collect();
    let groups: Vec<usize> = work
        .iter()
        .filter_map(|held| match held.object {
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
                .any(|other| other.object == ObjectId::Entity(entity)),
            Owner::World => false,
        },
        _ => false,
    };
    work.iter()
        .copied()
        .filter(|held| !in_group(held.object) && !with_entity(held.object))
        .collect()
}

/// One entity, brush or group a run carries.
#[derive(Debug, Clone, Copy)]
pub(super) struct Part {
    /// How the run names it: the object, or for a brush of a carried
    /// container, the brush.
    pub(super) object: ObjectId,
    /// The node as read.
    pub(super) read: NodeId,
    /// The node the motion lands on.
    pub(super) id: NodeId,
    pub(super) motion: Motion,
    /// It goes as a linked copy of another part.
    pub(super) copy: bool,
    /// Which copy of `object` it is, where the run copies.
    pub(super) number: Option<u32>,
}

/// What a run carries, by the operation each part takes.
#[derive(Debug, Default)]
pub(super) struct Parts {
    pub(super) points: Vec<Part>,
    pub(super) brushes: Vec<Part>,
    /// Brush entities every brush of which goes by one motion: their facing
    /// turns.
    pub(super) entities: Vec<Part>,
    pub(super) groups: Vec<Part>,
}

impl Parts {
    /// The parts of `work`, in its order. An object no motion carries is a problem, and so is an instance
    /// inside another link's.
    pub(super) fn of(session: &mut Session<'_>, work: &[Work], verb: Verb) -> Self {
        let mut parts = Self::default();
        for held in work {
            match held.object {
                ObjectId::Worldspawn | ObjectId::Layer(_) | ObjectId::Face(_) => {
                    let name = verb.name();
                    let problem = format!(
                        "{} cannot {name}; {name} entities, brushes or groups",
                        session.describe(held.object)
                    );
                    session.problems.push(problem);
                }
                ObjectId::Entity(entity) => parts.entity(&session.index, held, entity),
                ObjectId::Region(region) => {
                    for &entity in &session.index.meta.regions[region].entities {
                        parts.entity(&session.index, held, entity);
                    }
                }
                ObjectId::Brush(brush) => parts.brush(&session.index, held, brush),
                ObjectId::Group(group) => {
                    let document = session.index.view.document;
                    if session.links.is_instance(group)
                        && let Err(reason) = session.links.touch_instance(document, group)
                    {
                        session.problems.push(reason);
                    }
                    parts.group(&session.index, held, group);
                }
            }
        }
        parts.whole_entities(&session.index, work);
        parts
    }

    fn entity(&mut self, index: &Index<'_>, work: &Work, entity: usize) {
        let view = &index.view;
        let held = &view.entities[entity];
        let object = ObjectId::Entity(entity);
        let part = Part::new(work, object, view.document.entities[held.source].id);
        if held.is_brush_entity() {
            self.entities.push(part);
            for brush in held.brushes.clone() {
                self.brush(index, work, brush);
            }
        } else {
            self.points.push(part);
        }
    }

    fn brush(&mut self, index: &Index<'_>, work: &Work, brush: usize) {
        let (entity, held) = index.view.brushes[brush].source;
        let id = index.view.document.entities[entity].brushes[held].id;
        self.brushes
            .push(Part::new(work, ObjectId::Brush(brush), id));
    }

    fn group(&mut self, index: &Index<'_>, work: &Work, group: usize) {
        let view = &index.view;
        let node = |group: usize| view.document.entities[view.groups[group].source].id;
        self.groups
            .push(Part::new(work, ObjectId::Group(group), node(group)));
        for other in 0..view.groups.len() {
            let object = ObjectId::Group(other);
            if index.contains(group, object) {
                self.groups.push(Part::new(work, object, node(other)));
            }
        }
        for entity in 0..view.entities.len() {
            if index.contains(group, ObjectId::Entity(entity)) {
                self.entity(index, work, entity);
            }
        }
        for (brush, held) in view.brushes.iter().enumerate() {
            if held.owner == Owner::World && index.contains(group, ObjectId::Brush(brush)) {
                self.brush(index, work, brush);
            }
        }
    }

    /// The brush entities `work` carries brush by brush, but whole.
    fn whole_entities(&mut self, index: &Index<'_>, work: &[Work]) {
        let view = &index.view;
        let mut held: HashMap<usize, (usize, Work)> = HashMap::new();
        let mut order = Vec::new();
        for work in work {
            if let ObjectId::Brush(brush) = work.object
                && let Owner::Entity(entity) = view.brushes[brush].owner
            {
                held.entry(entity)
                    .or_insert_with(|| {
                        order.push(entity);
                        (0, *work)
                    })
                    .0 += 1;
            }
        }
        let whole = order.into_iter().filter_map(|entity| {
            let (count, work) = held[&entity];
            let id = view.document.entities[view.entities[entity].source].id;
            (count == view.entities[entity].brushes.len())
                .then(|| Part::new(&work, ObjectId::Entity(entity), id))
        });
        // Before an instance that carries the entity again.
        self.entities.splice(0..0, whole);
    }
}

impl Part {
    fn named(&self, session: &Session<'_>) -> String {
        let object = session.describe(self.object);
        match self.number {
            Some(number) => format!("copy {number} of {object}"),
            None => object,
        }
    }

    fn new(work: &Work, object: ObjectId, id: NodeId) -> Self {
        Self {
            object,
            read: id,
            id,
            motion: work.motion,
            copy: work.copy,
            number: None,
        }
    }
}

/// Carry the parts of `work`, each object passing the lock test where it
/// stands and where it lands.
pub(super) fn carry(session: &mut Session<'_>, work: &[Work], parts: &Parts, sizes: &TextureSizes) {
    for held in work {
        // `Parts::of` refused these.
        if !matches!(
            held.object,
            ObjectId::Worldspawn | ObjectId::Layer(_) | ObjectId::Face(_)
        ) {
            session.lock(held.object);
        }
    }
    land(session, parts, sizes);
}

/// Carry `parts`, each point entity and brush passing the lock test where
/// it lands.
pub(super) fn land(session: &mut Session<'_>, parts: &Parts, sizes: &TextureSizes) {
    warn_of_unsized_wraps(session, sizes, &parts.brushes);
    for part in &parts.points {
        if let Err(reason) = session.run.transform_point_entity(part.id, &part.motion) {
            let problem = format!("{}: {reason}", part.named(session));
            session.problems.push(problem);
        }
    }
    for part in once(&parts.points) {
        let origin = session
            .run
            .entity(part.id)
            .and_then(|entity| entity.property("origin"))
            .and_then(parse_vector);
        if let Some(origin) = origin {
            let hits = session.locks.point(origin);
            to_place(session, part, hits);
        }
    }
    let size = |texture: &str| sizes.size(texture);
    for part in &parts.brushes {
        if let Err(reason) = session.run.transform_brush(part.id, &part.motion, size) {
            session.problems.push(reason);
        }
    }
    for part in once(&parts.brushes) {
        let shape = session
            .run
            .doc
            .brush_position(part.id)
            .and_then(|(entity, held)| shape_of(&session.run.doc.entities[entity].brushes[held]));
        if let Some(shape) = shape {
            let hits = session.locks.solid(&shape);
            to_place(session, part, hits);
        }
    }
    sync_copies(session, sizes, &parts.brushes);
    for part in &parts.entities {
        if let Err(reason) = session.run.turn_brush_entity(part.id, &part.motion) {
            let problem = format!("{}: {reason}", part.named(session));
            session.problems.push(problem);
        }
    }
    for part in &parts.groups {
        if let Err(reason) = session.run.transform_group(part.id, &part.motion) {
            session.problems.push(reason);
        }
    }
}

/// `parts` without a node's second entry: one that takes two motions lands
/// once.
fn once(parts: &[Part]) -> impl Iterator<Item = &Part> {
    let mut seen = HashSet::new();
    parts.iter().filter(move |part| seen.insert(part.id))
}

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
    for part in parts.brushes.iter().filter(|part| !part.copy) {
        let Some((entity, held)) = document.brush_position(part.read) else {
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
/// else as the lock test reads them.
fn vertices(brush: &Brush) -> Vec<Point> {
    if let Ok(solid) = Solid::of_brush(brush) {
        return solid.vertices().into_iter().cloned().collect();
    }
    let planes: Vec<Option<Plane>> = brush
        .faces
        .iter()
        .map(|face| Plane::from_points(&face.points))
        .collect();
    let read = |value: f64| Q::from_float(value);
    Hull::of(&planes)
        .iter()
        .flat_map(|hull| &hull.faces)
        .flat_map(|face| &face.polygon)
        .filter_map(|point| Some(Point([read(point.x)?, read(point.y)?, read(point.z)?])))
        .collect()
}

/// One face of a moved brush and its copy in another linked instance.
struct Sync<'d> {
    /// The source brush as read, and its part.
    source: (&'d Brush, Part),
    line: usize,
    /// The copy brush as read, its part, and the face's line in it.
    copy: (&'d Brush, Part, usize),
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
/// The copy's own motion keeps the texture where it lies, but
/// turns a Valve 220 rotation field by the angle from the copy's own `u` to
/// `v`, which a mirror reverses, where the sync turns the source's. The
/// points stay as the copy's motion left them. A copy brush the run moves
/// some other way as well, inside a whole instance it moves, keeps its
/// motions. A copy face that, as read, drew its texture differently from the
/// source's carried, or held other flags, is noted, as a face verb's carry notes it.
fn sync_copies(session: &mut Session<'_>, sizes: &TextureSizes, brushes: &[Part]) {
    if !brushes.iter().any(|part| part.copy) {
        return;
    }
    let document = &session.opening.input.maps[0].document;
    // Each brush by its node as read, when it takes one motion.
    let mut single: HashMap<NodeId, Option<Part>> = HashMap::new();
    for &part in brushes {
        single
            .entry(part.read)
            .and_modify(|held| *held = None)
            .or_insert(Some(part));
    }
    let moved_once = |id: NodeId| single.get(&id).copied().flatten();
    let mut syncs: Vec<Sync<'_>> = Vec::new();
    let mut faces = BrushIndex::default();
    for &part in brushes {
        if part.motion.is_still() || part.copy || moved_once(part.read).is_none() {
            continue;
        }
        let Some((entity, at)) = document.brush_position(part.read) else {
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
                let Some(copy_part) = moved_once(copy.id).filter(|part| part.copy) else {
                    continue;
                };
                let differed = differed.map(|difference| {
                    let copy = faces.held_face(&session.index, counterpart);
                    (copy.face, held.face, difference)
                });
                syncs.push(Sync {
                    source: (source, part),
                    line,
                    copy: (copy, copy_part, counterpart.line),
                    motion: counterpart.copy.motion,
                    differed,
                });
            }
        }
    }
    for sync in syncs {
        let (source_read, source_part) = sync.source;
        let (copy_read, copy_part, copy_line) = sync.copy;
        let moved = |part: Part| {
            let (entity, held) = session.run.doc.brush_position(part.id)?;
            Some(session.run.doc.entities[entity].brushes[held].clone())
        };
        let (Some(source), Some(copy)) = (moved(source_part), moved(copy_part)) else {
            continue;
        };
        let (Some(line), Some(copy_line)) = (
            moved_line(source_read, &source, sync.line, &source_part.motion),
            moved_line(copy_read, &copy, copy_line, &copy_part.motion),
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

/// Where face `line` of `read` lands in `moved`, the brush carried by
/// `motion` and its faces re-sorted: the line that holds its points as the
/// motion writes them.
fn moved_line(read: &Brush, moved: &Brush, line: usize, motion: &Motion) -> Option<usize> {
    let points = moved_points(&read.faces[line].points, motion);
    moved.faces.iter().position(|face| face.points == points)
}

/// Texture lock wraps a moved face's offsets by its texture's size, and by
/// one texel when that texture is not found or its PNG cannot be read; each
/// such texture warns once, as a linked face carry warns.
fn warn_of_unsized_wraps(session: &mut Session<'_>, sizes: &TextureSizes, brushes: &[Part]) {
    let document = &session.opening.input.maps[0].document;
    let mut warnings = Vec::new();
    // A motion that moves nothing leaves the brush as it is.
    for part in brushes.iter().filter(|part| !part.motion.is_still()) {
        let Some((entity, held)) = document.brush_position(part.read) else {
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

/// The lock test at an object's new place.
fn to_place(session: &mut Session<'_>, part: &Part, hits: Vec<Hit>) {
    let descriptor = part.named(session);
    let (did, would) = match part.number {
        Some(_) => ("written", "would land"),
        None => ("moved", "would move"),
    };
    for hit in hits {
        if session.common.force_lock {
            session
                .notes
                .notes
                .push(format!("{descriptor}: {did} into {hit} (--force-lock)"));
        } else {
            session.problems.push(format!(
                "{descriptor} {would} into {hit}; pass --force-lock only when the author asks for it"
            ));
        }
    }
}
