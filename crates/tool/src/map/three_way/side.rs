//! One side of a merge read against the base: which of its objects is which
//! of the base's, what it moved whole, and the side as it would stand had it
//! moved nothing whole. There the two sides and the base compare as they are.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::carry::{Carrier, carried};
use super::contents::Contents;
use super::motion::{self, Moved, Parts, STILL};
use super::moved::moved_groups;
use super::pair;
use super::regrouped::{Regrouped, regrouped};
use super::strangers::{maybe_others, part_instances};
use crate::map::document::{Document, Entity, Surface};
use crate::map::edit::facing::FACING_KEYS;
use crate::map::index::Index;
use crate::map::merge_brushes::linked::Motion;
use crate::map::prefab::{ORIGIN, Reads, may_be_wrapped, same_brush, same_facing};
use crate::map::query::diff::content::brush_faces;
use crate::map::query::diff::lock::{Alignment, same_in_place};
use crate::map::query::diff::pair::{Pairs, with_brushes, with_entities};
use crate::map::query::diff::textures::NOT_FOUND;
use crate::map::view::{Container, ObjectId, View};

/// A face: its normal, how far out it stands, and its surface.
type Line<'d> = (DVec3, f64, &'d Surface);

pub(super) struct Framed {
    /// The side, with each group and brush entity it moved whole back where
    /// the base has it. Its nodes stand in the same order.
    pub(super) document: Document,
    /// From the base to the side.
    pub(super) pairs: Pairs,
    /// Per group of the side, the motion from [`Framed::document`] to where
    /// it stands. One the base lacks goes with what holds it.
    pub(super) groups: Vec<Motion>,
    /// Likewise per entity.
    pub(super) entities: Vec<Motion>,
    /// Groups and brush entities of the base that may have moved whole, or
    /// piece by piece.
    pub(super) unsure: Vec<ObjectId>,
    /// Linked copies of the base mixed up with each other.
    pub(super) mixed: Vec<pair::Mixed>,
    /// Entities of the base that the side may have moved to another group or
    /// layer, or taken out and made one like it there.
    pub(super) others: Vec<usize>,
}

impl Framed {
    /// The motion of what `container` holds.
    pub(super) fn of(&self, container: Container) -> Motion {
        around(&self.groups, container)
    }
}

pub(super) fn around(groups: &[Motion], container: Container) -> Motion {
    match container {
        Container::Group(group) => groups[group],
        Container::Layer(_) => STILL,
    }
}

/// Read `side` against `base`, of which `base_held` is the contents. The base
/// has none of what is in `new`.
pub(super) fn frame(
    base: &Index<'_>,
    side: &Index<'_>,
    base_held: &Contents,
    carrier: &Carrier<'_>,
    new: &HashSet<ObjectId>,
) -> Framed {
    let side_held = Contents::of(side);
    let pair::Containers { pairs, doubts } = pair::containers(base, side, (base_held, &side_held));
    let (groups, unsure) = moved_groups(base, side, (base_held, &side_held), &pairs);
    let mut document = {
        let view = &side.view;
        let mut motions = vec![STILL; view.document.entities.len()];
        for (at, group) in view.groups.iter().enumerate() {
            motions[group.source] = groups[at].inverse();
        }
        for entity in &view.entities {
            motions[entity.source] = around(&groups, entity.container).inverse();
        }
        carried(view.document, carrier, |at| motions[at])
    };
    for (at, group) in pairs.groups.back.iter().enumerate() {
        if let Some(from) = *group
            && !groups[at].is_still()
        {
            let from = (&base.view, base.view.document, &base_held.inside[from][..]);
            let to = (&side.view, &side_held.inside[at][..]);
            snap(from, to, &mut document, carrier);
        }
    }
    let mut framed = Framed {
        document,
        pairs,
        entities: side
            .view
            .entities
            .iter()
            .map(|entity| around(&groups, entity.container))
            .collect(),
        groups,
        unsure: unsure.into_iter().map(ObjectId::Group).collect(),
        mixed: doubts,
        others: Vec::new(),
    };
    let regrouped = framed.pair_entities((base, base_held), side, new, carrier);
    let index = Index::build(&framed.document);
    framed.pairs = with_brushes(base, &index, framed.pairs);
    part_instances(
        base,
        &index,
        &mut framed.pairs,
        |pairs| &mut pairs.brushes,
        ObjectId::Brush,
    );
    for &object in new {
        if let ObjectId::Brush(brush) = object {
            framed.pairs.brushes.part(brush);
        }
    }
    framed.others = maybe_others(base, side, &framed.groups, &framed.pairs, regrouped);
    let redrawn = redrawn(base, &index, &framed.pairs);
    for ((entity, at), (from, held)) in redrawn {
        let like = &base.view.document.entities[from].brushes[held];
        framed.document.entities[entity].edit().brushes[at].hold(like);
    }
    framed
}

/// The brushes of `side` that stand as the base's do but for the rotation that
/// a Valve face states, each by where it lies in its document, with the base's.
/// A move with textures locked, there and back, turns that rotation, and so
/// does `extract`; nothing draws by it, and `diff` does not tell it.
fn redrawn(
    base: &Index<'_>,
    side: &Index<'_>,
    pairs: &Pairs,
) -> Vec<((usize, usize), (usize, usize))> {
    let pairs = pairs.brushes.forward.iter().enumerate();
    let pairs = pairs.filter_map(|(from, to)| Some((from, (*to)?)));
    let redrawn = pairs.filter(|&(from, to)| {
        let (from, to) = (brush_faces(base, from), brush_faces(side, to));
        let is_same = |((normal, at, was), (facing, stands, is)): (&Line<'_>, &Line<'_>)| {
            let [was, is] = [was, is].map(|surface| (&surface.texture, surface));
            (normal, at, was.0) == (facing, stands, is.0)
                && match (Alignment::of(was.1, *normal), Alignment::of(is.1, *normal)) {
                    (Some(was), Some(is)) => same_in_place(&was, &is, *normal),
                    _ => was.1 == is.1,
                }
        };
        from.len() == to.len()
            && from.iter().zip(&to).any(|(was, is)| was.2 != is.2)
            && from.iter().zip(&to).all(is_same)
    });
    let source = |index: &Index<'_>, brush: usize| index.view.brushes[brush].source;
    redrawn
        .map(|(from, to)| (source(side, to), source(base, from)))
        .collect()
}

/// Write what both sides add to one place, or edit there, alike: where one
/// side then moved it whole, its numbers, carried back, say the same
/// otherwise, and so does the rotation of a face that a locked move or
/// `extract` turned.
pub(super) fn write_alike(
    base: &Index<'_>,
    framed: &mut [Framed; 2],
    files: &[Index<'_>; 2],
    carrier: &Carrier<'_>,
) {
    for at in [1, 0] {
        let (first, second) = framed.split_at_mut(1);
        let (moved, other) = match at {
            0 => (&mut first[0], &second[0]),
            _ => (&mut second[0], &first[0]),
        };
        let (file, others) = (&files[at], &files[1 - at]);
        // Of what neither moved, a brush of theirs is written as ours has it.
        let is_told = |&object: &ObjectId| {
            at == 1 && matches!(object, ObjectId::Brush(_))
                || !moved.carried(file, object).is_still()
        };
        let to: Vec<ObjectId> = moved.touched(base, file).filter(is_told).collect();
        if to.is_empty() {
            continue;
        }
        let from: Vec<ObjectId> = other.touched(base, others).collect();
        let from = (&others.view, &other.document, &from[..]);
        snap(from, (&file.view, &to), &mut moved.document, carrier);
    }
}

impl Framed {
    /// The entities and brushes of `side`, which this reads, that the base
    /// lacks or that do not stand here as the base has them.
    fn touched<'f>(
        &'f self,
        base: &'f Index<'_>,
        side: &'f Index<'_>,
    ) -> impl Iterator<Item = ObjectId> + 'f {
        let base = &base.view;
        let is_as = |from: usize, to: usize| {
            let (from, to) = (base.brushes[from].source, side.view.brushes[to].source);
            let held = &self.document.entities[to.0].brushes[to.1];
            base.document.entities[from.0].brushes[from.1].reads_as(held)
        };
        side.view
            .whole_objects()
            .filter(move |&object| match object {
                ObjectId::Entity(entity) => self.pairs.entities.back[entity].is_none_or(|from| {
                    let to = side.view.entities[entity].source;
                    let from = base.entities[from].source;
                    base.document.entities[from].properties != self.document.entities[to].properties
                }),
                ObjectId::Brush(brush) => {
                    let from = self.pairs.brushes.back[brush];
                    from.is_none_or(|from| !is_as(from, brush))
                }
                _ => false,
            })
    }

    /// The motion of what `object`, in no brush entity, stands in.
    fn carried(&self, side: &Index<'_>, object: ObjectId) -> Motion {
        match object {
            ObjectId::Entity(entity) => self.entities[entity],
            ObjectId::Brush(brush) => self.of(side.view.brushes[brush].container),
            _ => STILL,
        }
    }

    /// Pair the entities, and put each brush entity that moved whole back. What
    /// went along with others from one container into another is told.
    fn pair_entities(
        &mut self,
        (base, base_held): (&Index<'_>, &Contents),
        side: &Index<'_>,
        new: &HashSet<ObjectId>,
        carrier: &Carrier<'_>,
    ) -> Regrouped {
        let index = Index::build(&self.document);
        let none = Pairs::none(base, &index);
        let mut pairs = std::mem::replace(&mut self.pairs, none);
        let regrouped = regrouped((base, base_held), &index, &pairs, new);
        for &(from, to, _) in &regrouped.went {
            pairs.entities.join(from, to);
        }
        let mut pairs = with_entities(base, &index, pairs);
        pair_lone(base, &index, &mut pairs);
        part_instances(
            base,
            &index,
            &mut pairs,
            |pairs| &mut pairs.entities,
            ObjectId::Entity,
        );
        for &object in new {
            if let ObjectId::Entity(entity) = object {
                pairs.entities.part(entity);
            }
        }
        let along: HashMap<usize, Motion> = regrouped
            .went
            .iter()
            .map(|&(_, to, motion)| (to, motion))
            .collect();
        let mut back: HashMap<usize, Motion> = HashMap::new();
        for (from, to) in pairs.entities.forward.iter().enumerate() {
            let Some(to) = *to else {
                continue;
            };
            let (old, new) = (&base.view.entities[from], &index.view.entities[to]);
            if !old.is_brush_entity() || !new.is_brush_entity() {
                continue;
            }
            let parts = [(base, from), (&index, to)]
                .map(|(index, entity)| Parts::of(index, &[ObjectId::Entity(entity)]));
            let along = along.get(&to).unwrap_or(&STILL);
            match motion::of(&parts[0], &parts[1], None, along, true) {
                Moved::Not => {}
                Moved::Unsure => self.unsure.push(ObjectId::Entity(from)),
                Moved::By(motion) => {
                    back.insert(to, motion);
                }
            }
        }
        self.pairs = pairs;
        if back.is_empty() {
            return regrouped;
        }
        let sources: HashMap<usize, Motion> = back
            .iter()
            .map(|(&entity, motion)| (side.view.entities[entity].source, motion.inverse()))
            .collect();
        let mut document = carried(&self.document, carrier, |at| {
            sources.get(&at).copied().unwrap_or(STILL)
        });
        for (&entity, motion) in &back {
            let from = self.pairs.entities.back[entity].expect("it is paired");
            let from = (
                &base.view,
                base.view.document,
                &[ObjectId::Entity(from)][..],
            );
            let to = (&side.view, &[ObjectId::Entity(entity)][..]);
            snap(from, to, &mut document, carrier);
            self.entities[entity] = self.entities[entity].after(motion).tidy();
        }
        self.document = document;
        regrouped
    }
}

/// Pair the one brush entity of a class that nothing else paired in either
/// version, where most brushes of it are still there: one without a name that
/// was mirrored. Another name or label says that it is another door.
fn pair_lone(base: &Index<'_>, side: &Index<'_>, pairs: &mut Pairs) {
    let lone = |index: &Index<'_>, pairs: &[Option<usize>]| {
        let mut found: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, entity) in index.view.entities.iter().enumerate() {
            if entity.is_brush_entity() && pairs[at].is_none() {
                let class = index.view.entity(at).classname().to_string();
                found.entry(class).or_default().push(at);
            }
        }
        found
    };
    let stands = lone(side, &pairs.entities.back);
    for (class, from) in lone(base, &pairs.entities.forward) {
        let to = stands.get(&class).map(Vec::as_slice);
        let (&[from], Some(&[to])) = (from.as_slice(), to) else {
            continue;
        };
        let named = |index: &Index<'_>, entity: usize| {
            let entity = index.view.entity(entity);
            ["name", "label"].map(|key| entity.property(key).map(str::to_string))
        };
        let [stood, stands] = [(base, from), (side, to)]
            .map(|(index, entity)| Parts::of(index, &[ObjectId::Entity(entity)]));
        if named(base, from) == named(side, to) && stood.is_mostly_like(&stands) {
            pairs.entities.join(from, to);
        }
    }
}

/// A brush by its document entity and its place in it, or an entity by its
/// document index.
struct Stands<K> {
    at: Vec<(DVec3, K)>,
}

impl<K: Copy> Stands<K> {
    fn of(mut at: Vec<(DVec3, K)>) -> Self {
        at.sort_by(|(a, _), (b, _)| a.x.total_cmp(&b.x));
        Self { at }
    }

    fn near(&self, point: DVec3) -> impl Iterator<Item = K> + '_ {
        let first = self.at.partition_point(|(at, _)| at.x < point.x - ORIGIN);
        self.at[first..]
            .iter()
            .take_while(move |(at, _)| at.x <= point.x + ORIGIN)
            .filter(move |(at, _)| at.abs_diff_eq(point, ORIGIN))
            .map(|&(_, held)| held)
    }
}

/// Write what `document` holds of the objects `to` of the side, carried back,
/// as the document of `from`, which `base` reads, writes its own, where the two
/// are alike but for what rounding a motion leaves.
fn snap(
    (base, stood_in, from): (&View<'_>, &Document, &[ObjectId]),
    (side, to): (&View<'_>, &[ObjectId]),
    document: &mut Document,
    carrier: &Carrier<'_>,
) {
    let wraps = |texture: &str| carrier.sizes.wraps(texture);
    let reads = Reads {
        definitions: carrier.definitions,
        wraps: &wraps,
    };
    // TrenchBroom and the edit verbs wrap a moved face's offsets by one texel
    // where they find no file. Any other offset is the author's.
    let stated = |texture: &str| wraps(texture).stated();
    let as_stated = Reads {
        wraps: &stated,
        ..reads
    };
    let brushes = |view: &View<'_>, objects: &[ObjectId]| -> Vec<(usize, usize)> {
        let of = |object: &ObjectId| match *object {
            ObjectId::Brush(brush) => vec![view.brushes[brush].source],
            ObjectId::Entity(entity) => {
                let held = view.entities[entity].brushes.clone();
                held.map(|brush| view.brushes[brush].source).collect()
            }
            _ => Vec::new(),
        };
        objects.iter().flat_map(of).collect()
    };
    let corner = |document: &Document, (entity, at): (usize, usize)| {
        document.entities[entity].brushes[at].reading().bounds.min
    };
    let stood = Stands::of(
        brushes(base, from)
            .into_iter()
            .map(|at| (corner(stood_in, at), at))
            .collect(),
    );
    for at in brushes(side, to) {
        let brush = &document.entities[at.0].brushes[at.1];
        let file = &side.document.entities[at.0].brushes[at.1];
        let is_wrapped = !file.reads_as(brush)
            && file.faces.iter().all(|face| {
                wraps(&face.surface.texture).locked != NOT_FOUND || may_be_wrapped(face)
            });
        let reads = match is_wrapped {
            true => &reads,
            false => &as_stated,
        };
        let like = stood
            .near(corner(document, at))
            .map(|(entity, held)| &stood_in.entities[entity].brushes[held])
            .find(|held| same_brush(held, brush, reads));
        if let Some(like) = like {
            document.entities[at.0].edit().brushes[at.1].hold(like);
        }
    }
    let entities = |view: &View<'_>, objects: &[ObjectId]| -> Vec<usize> {
        let of = |object: &ObjectId| match *object {
            ObjectId::Entity(entity) => Some(view.entities[entity].source),
            _ => None,
        };
        objects.iter().filter_map(of).collect()
    };
    let corner = |entity: &Entity| entity.reading().bounds.min;
    let stood = Stands::of(
        entities(base, from)
            .into_iter()
            .map(|at| (corner(&stood_in.entities[at]), at))
            .collect(),
    );
    for at in entities(side, to) {
        let entity = &document.entities[at];
        // Of several at one spot, the one that shares most of its keys.
        let like = stood
            .near(corner(entity))
            .map(|held| &stood_in.entities[held])
            .filter(|held| held.classname() == entity.classname())
            .max_by_key(|held| {
                let keys = held.properties.iter();
                keys.filter(|(key, value)| entity.property(key) == Some(value))
                    .count()
            });
        let Some(like) = like else {
            continue;
        };
        let mut keys: Vec<&str> = Vec::new();
        if entity.brushes.is_empty() {
            keys.push("origin");
        }
        if same_facing(like, entity, &reads) {
            keys.extend(FACING_KEYS);
        }
        let keys: Vec<&str> = keys
            .into_iter()
            .filter(|key| like.property(key) != entity.property(key))
            .collect();
        for key in keys {
            let held = document.entities[at].edit();
            match like.property(key) {
                Some(value) => drop(held.set_property(key, value)),
                None => drop(held.remove_property(key)),
            }
        }
    }
}
