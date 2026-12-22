//! The nodes `clone` adds: entities, brushes and groups copied into the
//! container that holds their source, with the group and link ids
//! TrenchBroom's Duplicate gives them. Every other key is copied as it is.
//! What the run removed is not copied.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::Session;
use super::add::last_child;
use super::remove::group_entities;
use super::rigid::{Part, Parts, Work};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::report::objects;
use crate::map::index::LABEL_KEY;
use crate::map::meta::{NAME_KEY, REGION_CLASS};
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY, parse_id};
use crate::map::view::{Container, ObjectId, Owner};

/// The copies one run makes. Each stands at the end of the working tree
/// until [`Copier::settle`], so that none moves the others.
pub(super) struct Copier {
    /// Each entity and brush as read.
    read: HashMap<NodeId, ObjectId>,
    /// The entities added so far.
    made: Vec<Made>,
    /// Each container's last child as read, for a container asked of.
    anchors: HashMap<Container, Option<NodeId>>,
    /// Per last child as read, the last entity settled after it.
    tails: HashMap<NodeId, NodeId>,
    /// Each entity not settled yet, and the one it goes after.
    waiting: HashMap<NodeId, NodeId>,
    /// `tails` once those settle.
    next_tails: HashMap<NodeId, NodeId>,
    /// The members of each group copied since the last settling. No copy
    /// made in between lands in a group copied then.
    members: HashMap<usize, Rc<[Member]>>,
    ids: GroupIds,
    /// What each node added is a copy of.
    pub(super) copies: HashMap<NodeId, Copied>,
    /// The copy of each selected object and of its linked copies, in the
    /// order made; for a selected brush of a brush entity, its entity's.
    pub(super) outermost: Vec<NodeId>,
    /// The copies of those brushes.
    brushes: Vec<NodeId>,
}

/// Which copy a node added is, and of what.
#[derive(Debug, Clone, Copy)]
pub(super) struct Copied {
    pub(super) number: u32,
    /// The object as read.
    pub(super) source: ObjectId,
    /// The object the run copied, which holds `source` or is it.
    within: ObjectId,
}

impl Copied {
    /// As a refusal names it.
    pub(super) fn named(&self, session: &Session<'_>) -> String {
        let source = session.describe(self.source);
        let number = self.number;
        if self.source == self.within {
            return format!("copy {number} of {source}");
        }
        let holder = session.describe(self.within);
        format!("the copy of {source} in copy {number} of {holder}")
    }
}

/// An entity a run added.
struct Made {
    id: NodeId,
    kind: Kind,
    /// The entity of the group directly holding it.
    parent: Option<NodeId>,
    /// The groups as read (view index) it sits inside.
    within: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Point,
    Solid,
    Group,
}

/// One entity of a group to copy.
struct Member {
    id: NodeId,
    kind: Kind,
    parent: Option<NodeId>,
}

impl Copier {
    pub(super) fn new(session: &mut Session<'_>) -> Self {
        // The run may have removed a note.
        session.run.locate();
        Self {
            read: objects(&session.index.view),
            made: Vec::new(),
            anchors: HashMap::new(),
            tails: HashMap::new(),
            waiting: HashMap::new(),
            next_tails: HashMap::new(),
            members: HashMap::new(),
            ids: GroupIds::of(&session.run.doc, &session.opening.opened.text),
            copies: HashMap::new(),
            outermost: Vec::new(),
            brushes: Vec::new(),
        }
    }

    /// The copies the report names a source for.
    pub(super) fn sourced(&self) -> impl Iterator<Item = (NodeId, ObjectId)> {
        let nodes = self.outermost.iter().chain(&self.brushes);
        nodes.map(|node| (*node, self.copies[node].source))
    }

    /// Add copy `number` of each object of `work` where its source stands.
    /// Returns the parts that carry them to their places.
    pub(super) fn copy(&mut self, session: &mut Session<'_>, work: &[Work], number: u32) -> Parts {
        let mut parts = Parts::default();
        let mut taken = HashSet::new();
        let of: HashMap<ObjectId, Work> = work.iter().map(|held| (held.object, *held)).collect();
        for held in work {
            match held.object {
                ObjectId::Entity(entity) => {
                    self.entity(session, held, number, entity, None, &mut parts);
                }
                ObjectId::Brush(brush) => match session.index.view.brushes[brush].owner {
                    Owner::World => self.world_brush(session, held, number, brush, &mut parts),
                    // The copy brings its entity, once, with every brush the
                    // run copies from it.
                    Owner::Entity(entity) => {
                        if taken.insert(entity) {
                            self.entity(session, held, number, entity, Some(&of), &mut parts);
                        }
                    }
                },
                ObjectId::Group(group) => {
                    if let Err(reason) = self.group(session, held, number, group, &mut parts) {
                        session.problems.push(reason);
                    }
                }
                // Refused before anything is copied; a region goes as its
                // entities.
                ObjectId::Worldspawn
                | ObjectId::Layer(_)
                | ObjectId::Face(_)
                | ObjectId::Region(_) => {}
            }
        }
        parts
    }

    /// Copy entity `entity`: whole, or with only the brushes `of` names.
    fn entity(
        &mut self,
        session: &mut Session<'_>,
        work: &Work,
        number: u32,
        entity: usize,
        of: Option<&HashMap<ObjectId, Work>>,
        parts: &mut Parts,
    ) {
        let view = &session.index.view;
        let object = ObjectId::Entity(entity);
        let held = &view.entities[entity];
        let source = &view.document.entities[held.source];
        if session.run.entity(source.id).is_none() {
            if number == 1 {
                note_removed(session, object);
            }
            return;
        }
        let container = held.container;
        let kind = kind_of(held.is_brush_entity());
        let within: Vec<usize> = view.enclosing_groups(object).collect();
        // Each copied brush's own work, by its place in the entity.
        let brushes: Vec<Option<Work>> = held
            .brushes
            .clone()
            .map(|brush| match of {
                None => Some(*work),
                Some(of) => of.get(&ObjectId::Brush(brush)).copied(),
            })
            .collect();
        if number == 1 {
            warn_of_names(session, source);
        }

        let mut copy = session.run.doc.copy_entity(source);
        let new: Vec<NodeId> = copy.brushes.iter().map(|brush| brush.id).collect();
        let dropped: Vec<bool> = brushes.iter().map(Option::is_none).collect();
        copy.remove_brushes(&dropped);
        let part = self.part(work, number, object, source.id, copy.id);
        match kind {
            Kind::Point => parts.points.push(part),
            _ => parts.entities.push(part),
        }
        for ((brush, work), new) in source.brushes.iter().zip(brushes).zip(new) {
            if let Some(work) = work {
                let object = self.read[&brush.id];
                parts
                    .brushes
                    .push(self.part(&work, number, object, brush.id, new));
                if of.is_some() {
                    self.brushes.push(new);
                }
            }
        }
        self.made.push(Made {
            id: copy.id,
            kind,
            parent: group_node(session, container),
            within,
        });
        self.outermost.push(copy.id);
        self.insert(session, container, vec![copy]);
    }

    /// Copy world brush `brush` into the entity that holds it.
    fn world_brush(
        &mut self,
        session: &mut Session<'_>,
        work: &Work,
        number: u32,
        brush: usize,
        parts: &mut Parts,
    ) {
        let (entity, held) = session.index.view.brushes[brush].source;
        let holder = &session.index.view.document.entities[entity];
        let source = &holder.brushes[held];
        match session.run.copy_brush(holder.id, source) {
            Ok(new) => {
                let object = ObjectId::Brush(brush);
                parts
                    .brushes
                    .push(self.part(work, number, object, source.id, new));
                self.outermost.push(new);
            }
            Err(reason) => session.problems.push(reason),
        }
    }

    /// Copy group `group` with everything in it now, what this run added
    /// included.
    fn group(
        &mut self,
        session: &mut Session<'_>,
        work: &Work,
        number: u32,
        group: usize,
        parts: &mut Parts,
    ) -> Result<(), String> {
        let object = ObjectId::Group(group);
        let container = session.index.view.groups[group].parent;
        let within: Vec<usize> = session.index.view.enclosing_groups(object).collect();
        let root = group_node(session, Container::Group(group)).expect("a group has an entity");
        let members = self.members(session, group);
        // The view reads a group whose parents loop at the top level.
        let looped = matches!(container, Container::Layer(_)) && names_group(session, root);
        let mut numbers = HashMap::new();
        self.ids.number(&members, root, &mut numbers)?;

        let mut new_ids: HashMap<NodeId, NodeId> = HashMap::new();
        let mut block = Vec::with_capacity(members.len());
        for member in members.iter() {
            let source = session
                .run
                .entity(member.id)
                .expect("a group's member is there")
                .clone();
            let mut copy = session.run.doc.copy_entity(&source);
            new_ids.insert(member.id, copy.id);
            if member.kind == Kind::Group {
                copy.set_property(ID_KEY, &numbers[&member.id].to_string());
                let kept = source
                    .property(LINK_KEY)
                    .is_some_and(|id| session.links.links.iter().any(|link| link.id == id));
                if !kept {
                    copy.set_property(LINK_KEY, &self.ids.link());
                }
            } else if number == 1 {
                warn_of_names(session, &source);
            }
            if member.id == root {
                if looped {
                    copy.remove_property(GROUP_KEY);
                    copy.remove_property(LAYER_KEY);
                }
            } else if let Some(parent) = member.parent {
                copy.set_property(GROUP_KEY, &numbers[&parent].to_string());
            }
            // What this run added has no name as read; the group stands for it.
            let as_read = |id: &NodeId| self.read.get(id).copied().unwrap_or(object);
            let named = as_read(&member.id);
            let brushes: Vec<_> = source
                .brushes
                .iter()
                .zip(&copy.brushes)
                .map(|(old, new)| (as_read(&old.id), old.id, new.id))
                .collect();
            let part = self.part(work, number, named, member.id, copy.id);
            match member.kind {
                Kind::Point => parts.points.push(part),
                Kind::Solid => parts.entities.push(part),
                Kind::Group => parts.groups.push(part),
            }
            for (named, read, new) in brushes {
                parts
                    .brushes
                    .push(self.part(work, number, named, read, new));
            }
            block.push(copy);
        }
        for member in members.iter() {
            let parent = if member.id == root {
                group_node(session, container)
            } else {
                member.parent.map(|parent| new_ids[&parent])
            };
            self.made.push(Made {
                id: new_ids[&member.id],
                kind: member.kind,
                parent,
                within: within.clone(),
            });
        }
        self.outermost.push(new_ids[&root]);
        self.insert(session, container, block);
        Ok(())
    }

    /// The entities of group `group`, its own among them, in file order.
    fn members(&mut self, session: &mut Session<'_>, group: usize) -> Rc<[Member]> {
        if let Some(members) = self.members.get(&group) {
            return Rc::clone(members);
        }
        let (there, removed): (Vec<NodeId>, Vec<NodeId>) = group_entities(&session.index, group)
            .into_iter()
            .partition(|&id| session.run.entity(id).is_some());
        for id in removed {
            note_removed(session, self.read[&id]);
        }
        let view = &session.index.view;
        let read = there.into_iter().map(|id| {
            let object = self.read[&id];
            Member {
                id,
                kind: match object {
                    ObjectId::Entity(entity) => kind_of(view.entities[entity].is_brush_entity()),
                    _ => Kind::Group,
                },
                parent: view
                    .container_of(object)
                    .and_then(|container| group_node(session, container)),
            }
        });
        let made = self
            .made
            .iter()
            .filter(|made| made.within.contains(&group))
            .map(|made| Member {
                id: made.id,
                kind: made.kind,
                parent: made.parent,
            });
        let mut members: Vec<Member> = read.chain(made).collect();
        members.sort_by_cached_key(|member| session.run.entity_position(member.id));
        let members: Rc<[Member]> = members.into();
        self.members.insert(group, Rc::clone(&members));
        members
    }

    /// The object as read that `node` is.
    pub(super) fn read_object(&self, node: NodeId) -> ObjectId {
        self.read[&node]
    }

    fn part(
        &mut self,
        work: &Work,
        number: u32,
        object: ObjectId,
        read: NodeId,
        id: NodeId,
    ) -> Part {
        self.copies.insert(
            id,
            Copied {
                number,
                source: object,
                within: work.object,
            },
        );
        Part {
            object,
            read,
            id,
            motion: work.motion,
            copy: work.copy,
            number: Some(number),
        }
    }

    /// Add `block`, to settle after `container`'s last child and what this
    /// run put there, so every instance of a link gains its copies in one
    /// order.
    fn insert(&mut self, session: &mut Session<'_>, container: Container, block: Vec<Entity>) {
        let anchor = *self.anchors.entry(container).or_insert_with(|| {
            let there = |id| session.run.entity(id).is_some();
            last_child(&session.index, container, there)
        });
        if let (Some(anchor), Some(last)) = (anchor, block.last()) {
            let after = self.tails.get(&anchor).copied().unwrap_or(anchor);
            self.waiting
                .extend(block.iter().map(|entity| (entity.id, after)));
            self.next_tails.insert(anchor, last.id);
        }
        for entity in block {
            session.run.insert_entity(usize::MAX, entity);
        }
    }

    /// Put each copy made since the last call in its container's place.
    pub(super) fn settle(&mut self, session: &mut Session<'_>) {
        self.members.clear();
        self.tails.extend(self.next_tails.drain());
        let waiting = std::mem::take(&mut self.waiting);
        session.run.reorder(|entities| {
            let count = entities.len();
            let mut blocks: HashMap<NodeId, Vec<Entity>> = HashMap::new();
            let mut settled = Vec::with_capacity(count);
            for entity in entities {
                match waiting.get(&entity.id) {
                    Some(after) => blocks.entry(*after).or_default().push(entity),
                    None => settled.push(entity),
                }
            }
            let mut order = Vec::with_capacity(count);
            for entity in settled {
                let block = blocks.remove(&entity.id);
                order.push(entity);
                order.extend(block.into_iter().flatten());
            }
            order
        });
    }
}

/// Say that `object`, which the run removed, has no copy.
fn note_removed(session: &mut Session<'_>, object: ObjectId) {
    let note = format!(
        "{}: resolved by this run, so not copied",
        session.describe(object)
    );
    session.notes.notes.push(note);
}

/// Whether the group `node` is names a group of the map as its parent.
fn names_group(session: &Session<'_>, node: NodeId) -> bool {
    let parent = session
        .run
        .entity(node)
        .and_then(|group| group.property(GROUP_KEY))
        .and_then(parse_id);
    let mut groups = session.index.view.groups.iter();
    parent.is_some_and(|parent| groups.any(|group| group.id == parent))
}

fn kind_of(solid: bool) -> Kind {
    if solid { Kind::Solid } else { Kind::Point }
}

/// The entity of a container that is a group.
fn group_node(session: &Session<'_>, container: Container) -> Option<NodeId> {
    let view = &session.index.view;
    match container {
        Container::Group(group) => Some(view.document.entities[view.groups[group].source].id),
        Container::Layer(_) => None,
    }
}

/// Warn of each name a copy of `source` shares with it.
fn warn_of_names(session: &mut Session<'_>, source: &Entity) {
    let held = |key: &str| source.property(key).filter(|value| !value.is_empty());
    if let Some(label) = held(LABEL_KEY) {
        session.notes.warn_once(format!(
            "warning: more than one entity now holds label `{label}`; the report gives each \
             one's own address"
        ));
    }
    if let Some(name) = held(NAME_KEY) {
        session
            .notes
            .warn_once(if source.classname() == REGION_CLASS {
                format!(
                    "warning: the copied map_region is named `{name}` too, so it joins that \
                     region; `set` its name to part them"
                )
            } else {
                format!(
                    "warning: more than one entity now holds name `{name}`; what targets it \
                     reaches them all"
                )
            });
    }
}

/// The ids TrenchBroom gives the groups it duplicates (`WorldNode.cpp`
/// `doDescendantWasAdded`, `LinkedGroupUtils.cpp`
/// `copyAndSetLinkIdsBeforeAddingNodes`).
struct GroupIds {
    /// The highest id in the map: one a group or layer holds, or one a
    /// member names though nothing holds it, which a new group would adopt.
    highest: u64,
    /// Every link id in the map.
    links: HashSet<String>,
    /// What minted link ids derive from: the map's text.
    seed: blake3::Hash,
    minted: u64,
}

impl GroupIds {
    fn of(document: &Document, text: &str) -> Self {
        let values = |key: &'static str| {
            document
                .entities
                .iter()
                .filter_map(move |entity| entity.property(key))
        };
        Self {
            highest: [ID_KEY, GROUP_KEY, LAYER_KEY]
                .into_iter()
                .flat_map(values)
                .filter_map(parse_id)
                .max()
                .unwrap_or(0),
            links: values(LINK_KEY).map(str::to_string).collect(),
            seed: blake3::hash(text.as_bytes()),
            minted: 0,
        }
    }

    /// Give group `group` of `members`, and each group in it first, the next
    /// `_tb_id`.
    fn number(
        &mut self,
        members: &[Member],
        group: NodeId,
        numbers: &mut HashMap<NodeId, u64>,
    ) -> Result<(), String> {
        for member in members {
            if member.kind == Kind::Group && member.id != group && member.parent == Some(group) {
                self.number(members, member.id, numbers)?;
            }
        }
        self.highest = self.highest.checked_add(1).ok_or(
            "the map holds or names the highest _tb_id there is; no copied group can take the next",
        )?;
        numbers.insert(group, self.highest);
        Ok(())
    }

    /// A link id no group holds, in TrenchBroom's form: a version 4 UUID.
    /// It derives from the map, so a dry run gives the ids the run writes.
    fn link(&mut self) -> String {
        loop {
            let mut hasher = blake3::Hasher::new_keyed(self.seed.as_bytes());
            hasher.update(&self.minted.to_le_bytes());
            self.minted += 1;
            let mut id = [0; 16];
            id.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
            id[6] = id[6] & 0x0f | 0x40;
            id[8] = id[8] & 0x3f | 0x80;
            let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
            let text = [
                &hex[..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..],
            ]
            .join("-");
            if self.links.insert(text.clone()) {
                return text;
            }
        }
    }
}
