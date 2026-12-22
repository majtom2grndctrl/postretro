//! What the verbs that carry whole objects by a rigid motion share: the
//! selection with its copies in every linked instance, the order motions
//! compose in, the operations on each entity, brush and group, and the lock
//! test. The faces a linked copy takes from its source are `linked_sync`'s,
//! its facing `linked_facing`'s; the grid test is `grid_test`'s.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use super::linked::Links;
use super::linked_sync::sync_copies;
use super::remove::{linked_copies, outermost};
use super::{Session, linked_facing};
use crate::map::document::NodeId;
use crate::map::edit::lock::{Hit, shape_of};
use crate::map::edit::ops::parse_vector;
use crate::map::edit::uv;
use crate::map::index::Index;
use crate::map::merge::linked::Motion;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::{ObjectId, Owner};

/// The verb a run carries objects for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verb {
    Move,
    Rotate,
    Mirror,
    Clone,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Rotate => "rotate",
            Self::Mirror => "mirror",
            Self::Clone => "clone",
        }
    }
}

/// One object to carry, and by what.
#[derive(Debug, Clone, Copy)]
pub(super) struct Work {
    pub(super) object: ObjectId,
    pub(super) motion: Motion,
    /// What it follows, when it goes as the copy, in another linked
    /// instance, of an object that goes.
    pub(super) copy: Option<Lead>,
}

/// What a linked copy follows.
#[derive(Debug, Clone, Copy)]
pub(super) struct Lead {
    /// The object it is a copy of, and that one's motion.
    pub(super) object: ObjectId,
    pub(super) motion: Motion,
    /// From that object's instance into the copy's, as read.
    pub(super) frame: Motion,
}

impl Work {
    /// The same object carried by `motion` instead, turned into its frame
    /// where it goes as a copy.
    pub(super) fn by(&self, motion: &Motion) -> Self {
        Self {
            motion: self.copy.map_or(*motion, |lead| motion.within(&lead.frame)),
            copy: self.copy.map(|lead| Lead {
                motion: *motion,
                ..lead
            }),
            ..*self
        }
    }
}

/// Each selected object by `motion`, then its copy in every other instance
/// of a link it sits inside, by the motion turned into that instance's
/// frame; a whole instance goes alone. Each object once, with the outermost
/// container that takes it along. A member that also goes with a whole
/// instance comes before that instance: its own motion stands in the frame
/// as read, and the instance's then carries the frame. A region of several
/// entities goes as its entities: each may be another's linked copy.
pub(super) fn expand(
    session: &mut Session<'_>,
    selected: &[ObjectId],
    motion: &Motion,
) -> Vec<Work> {
    let selected = without_regions(&session.index, selected);
    let mut work: Vec<Work> = Vec::new();
    for object in outermost(&session.index, &selected) {
        let held = |work: &[Work], object| work.iter().any(|done| done.object == object);
        if held(&work, object) {
            continue;
        }
        work.push(Work {
            object,
            motion: *motion,
            copy: None,
        });
        match linked_copies(session, object) {
            Ok(copies) => {
                for (copy, frame) in copies {
                    if !held(&work, copy) {
                        work.push(Work {
                            object: copy,
                            motion: motion.within(&frame),
                            copy: Some(Lead {
                                object,
                                motion: *motion,
                                frame,
                            }),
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

/// `selected` with each region as its entities.
fn without_regions(index: &Index<'_>, selected: &[ObjectId]) -> Vec<ObjectId> {
    let of = |&object: &ObjectId| match object {
        ObjectId::Region(region) => index.meta.regions[region]
            .entities
            .iter()
            .map(|&entity| ObjectId::Entity(entity))
            .collect(),
        _ => vec![object],
    };
    selected.iter().flat_map(of).collect()
}

/// Whether `object` lies inside a group that is itself in `work`: a member
/// of a linked instance the run carries whole as well.
fn goes_within(index: &Index<'_>, work: &[Work], object: ObjectId) -> bool {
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
    /// What it follows, when it goes as a linked copy.
    pub(super) copy: Option<Lead>,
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
    /// What the user selected, but for what a selected group holds and
    /// carries whole.
    chosen: HashSet<ObjectId>,
}

impl Parts {
    /// The parts of `work`, in its order, which `selected` expands to. An
    /// object no motion carries is a problem, and so is an instance inside
    /// another link's.
    pub(super) fn of(
        session: &mut Session<'_>,
        selected: &[ObjectId],
        work: &[Work],
        verb: Verb,
    ) -> Self {
        // What a chosen group carries whole goes with it, chosen or not.
        let whole: Vec<Work> = work
            .iter()
            .filter(|held| held.copy.is_none() && matches!(held.object, ObjectId::Group(_)))
            .copied()
            .collect();
        let mut parts = Self {
            chosen: without_regions(&session.index, selected)
                .into_iter()
                .filter(|&object| !goes_within(&session.index, &whole, object))
                .collect(),
            ..Self::default()
        };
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
                // `expand` gives a region as its entities.
                ObjectId::Region(_) => {}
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

    /// The brush entities `work` carries brush by brush, but whole and by
    /// one motion.
    fn whole_entities(&mut self, index: &Index<'_>, work: &[Work]) {
        let view = &index.view;
        let mut held: HashMap<usize, (usize, Work)> = HashMap::new();
        let mut order = Vec::new();
        for work in work {
            if let ObjectId::Brush(brush) = work.object
                && let Owner::Entity(entity) = view.brushes[brush].owner
            {
                let (count, first) = held.entry(entity).or_insert_with(|| {
                    order.push(entity);
                    (0, *work)
                });
                *count += usize::from(first.motion == work.motion);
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
    /// As a refusal names it.
    pub(super) fn named(&self, session: &Session<'_>) -> String {
        let object = session.describe(self.object);
        match self.number {
            Some(number) => format!("copy {number} of {object}"),
            None => object,
        }
    }

    /// The document entity and place of its brush as read. `None` for no
    /// brush, and for a copy of one the run added.
    pub(super) fn brush_as_read(&self, session: &Session<'_>) -> Option<(usize, usize)> {
        match self.object {
            ObjectId::Brush(brush) => Some(session.index.view.brushes[brush].source),
            _ => None,
        }
    }

    fn refuse(&self, session: &mut Session<'_>, reason: &str) {
        let problem = format!("{}: {reason}", self.named(session));
        session.problems.push(problem);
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
    let mut differing = Vec::new();
    for part in &parts.points {
        let done = linked_facing::of(session, part, &parts.chosen).and_then(|facing| {
            session.run.carry_origin(part.id, &part.motion)?;
            linked_facing::write(session, part.id, facing)
        });
        match done {
            Ok(more) => differing.extend(more),
            Err(reason) => part.refuse(session, &reason),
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
        let held = unturnable_faces(session, part);
        if !held.is_empty() {
            session.problems.extend(held);
        } else if let Err(reason) = session.run.transform_brush(part.id, &part.motion, size) {
            part.refuse(session, &reason);
        }
    }
    for part in once(&parts.brushes) {
        if let Some(shape) = session.run.brush(part.id).and_then(shape_of) {
            let hits = session.locks.solid(&shape);
            to_place(session, part, hits);
        }
    }
    sync_copies(session, sizes, &parts.brushes);
    for part in &parts.entities {
        let done = linked_facing::of(session, part, &parts.chosen)
            .and_then(|facing| linked_facing::write(session, part.id, facing));
        match done {
            Ok(more) => differing.extend(more),
            Err(reason) => part.refuse(session, &reason),
        }
    }
    linked_facing::note(session, &differing);
    for part in &parts.groups {
        if let Err(reason) = session.run.transform_group(part.id, &part.motion) {
            part.refuse(session, &reason);
        }
    }
}

/// A refusal for each face of `part`'s brush whose held rotation field a
/// turn or mirror cannot turn, named as read. None for a shift, whose faces
/// the run's last check names: it finds them by the normals a shift keeps.
/// A face held at scale zero keeps its fields, so its rotation is not read.
fn unturnable_faces(session: &Session<'_>, part: &Part) -> Vec<String> {
    let ObjectId::Brush(brush) = part.object else {
        return Vec::new();
    };
    if part.motion.is_shift() {
        return Vec::new();
    }
    let view = &session.index.view;
    let (entity, held) = view.brushes[brush].source;
    let lines = &view.document.entities[entity].brushes[held].faces;
    view.brushes[brush]
        .faces
        .clone()
        .filter_map(|face| {
            let surface = &lines[view.faces[face].line].surface;
            let alignment = uv::Alignment::read(surface).filter(|_| uv::wraps(surface))?;
            let advice = uv::unturnable_advice(alignment.attributes.rotation)?;
            let named = session.describe(ObjectId::Face(face));
            Some(format!("{named}: {advice}"))
        })
        .collect()
}

/// `parts` without a node's second entry: one that takes two motions lands
/// once.
pub(super) fn once(parts: &[Part]) -> impl Iterator<Item = &Part> {
    let mut seen = HashSet::new();
    parts.iter().filter(move |part| seen.insert(part.id))
}

/// Texture lock wraps a moved face's offsets by its texture's size, and by
/// one texel when that texture is not found or its PNG cannot be read; each
/// such texture warns once, as a linked face carry warns.
fn warn_of_unsized_wraps(session: &mut Session<'_>, sizes: &TextureSizes, brushes: &[Part]) {
    let mut warnings = Vec::new();
    // A motion that moves nothing leaves the brush as it is.
    for part in brushes.iter().filter(|part| !part.motion.is_still()) {
        let Some((entity, held)) = part.brush_as_read(session) else {
            continue;
        };
        let document = session.index.view.document;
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
