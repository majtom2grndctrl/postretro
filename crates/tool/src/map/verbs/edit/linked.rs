//! Linked groups as the edit verbs see them: each link's instances, their
//! members by child position, and the motion that carries one instance onto
//! another. An operation on an object inside an instance runs in every
//! instance, carried by that motion, as TrenchBroom's sync would leave it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::{DMat3, DVec3};

use crate::map::document::{Document, Entity};
use crate::map::edit::facing;
use crate::map::edit::ops::parse_vector;
use crate::map::fgd;
use crate::map::merge::linked::{FaceOrder, match_instances_where};
use crate::map::scope::LinkSet;
use crate::map::view::containers::GROUP_CLASS;
use crate::map::view::{ObjectId, View};

/// Slack on an origin carried from one instance to another.
const ORIGIN_EPSILON: f64 = 0.01;

/// `p → linear * p + translation`, a rotation or mirror and a shift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Rigid {
    pub(super) linear: DMat3,
    pub(super) translation: DVec3,
}

impl Rigid {
    pub(super) fn point(&self, point: DVec3) -> DVec3 {
        self.linear * point + self.translation
    }

    pub(super) fn vector(&self, vector: DVec3) -> DVec3 {
        self.linear * vector
    }

    pub(super) fn inverse(&self) -> Self {
        let linear = self.linear.inverse();
        Self {
            linear,
            translation: -(linear * self.translation),
        }
    }

    /// `self` after `first`.
    pub(super) fn after(&self, first: &Self) -> Self {
        Self {
            linear: self.linear * first.linear,
            translation: self.point(first.translation),
        }
    }

    /// The linear part with float noise below 1e-9 snapped off, so a quarter
    /// turn reads as exact.
    fn tidy(mut self) -> Self {
        let mut columns = self.linear.to_cols_array();
        for value in &mut columns {
            let rounded = value.round();
            if (*value - rounded).abs() < 1e-9 {
                *value = rounded;
            }
        }
        self.linear = DMat3::from_cols_array(&columns);
        self
    }
}

/// One instance: its group (view index) and every document entity inside
/// it, the group first, in file order. A member's index in `members` is its
/// child position.
#[derive(Debug)]
pub(super) struct Instance {
    pub(super) group: usize,
    pub(super) members: Vec<usize>,
    /// This instance sits inside another link's instance.
    inside: bool,
}

#[derive(Debug)]
pub(super) struct Link {
    pub(super) id: String,
    /// Some instance sits inside another link, or holds one.
    nested: bool,
    pub(super) instances: Vec<Instance>,
    /// Solved when first asked.
    proof: OnceCell<Result<Proof, String>>,
}

/// Proof that a link's instances are copies, from the map as read.
#[derive(Debug)]
struct Proof {
    /// Per instance, the motion onto the first.
    motions: Vec<Rigid>,
    /// Per instance, which of its faces is each face of the first's.
    orders: Vec<FaceOrder>,
}

/// Where a document entity sits: link, instance, child position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) link: usize,
    pub(super) instance: usize,
    pub(super) position: usize,
}

/// The same child in another instance, and the motion from the source
/// instance's frame into that one's.
#[derive(Debug, Clone, Copy)]
pub(super) struct Counterpart {
    pub(super) instance: usize,
    /// Document entity index.
    pub(super) entity: usize,
    pub(super) motion: Rigid,
}

/// The same face in another instance: its brush's index in the copy
/// entity and its line among that brush's face lines.
#[derive(Debug, Clone, Copy)]
pub(super) struct FaceCounterpart {
    pub(super) copy: Counterpart,
    pub(super) brush: usize,
    pub(super) line: usize,
}

pub(super) struct Links {
    pub(super) links: Vec<Link>,
    /// Document entity → its place in the innermost link holding it, and
    /// that instance group's depth.
    places: HashMap<usize, (Place, usize)>,
    /// Links an operation reached, to prove again on the result.
    touched: RefCell<BTreeSet<usize>>,
}

impl Links {
    pub(super) fn of(view: &View<'_>) -> Self {
        let mut by_id: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (group, held) in view.groups.iter().enumerate() {
            if let Some(id) = held.link_id.as_deref() {
                by_id.entry(id).or_default().push(group);
            }
        }
        // TrenchBroom 2026.2 writes a link id of its own on every group; an
        // id only one group holds links nothing.
        by_id.retain(|_, roots| roots.len() > 1);
        let linked: BTreeSet<&str> = by_id.keys().copied().collect();
        let has_link = |group: usize| {
            view.groups[group]
                .link_id
                .as_deref()
                .is_some_and(|id| linked.contains(id))
        };
        let mut links = Vec::new();
        let mut places = HashMap::new();
        for (id, roots) in by_id {
            let mut nested = false;
            let mut instances = Vec::new();
            for root in roots {
                let source = view.groups[root].source;
                let inside = view.enclosing_groups(ObjectId::Group(root)).any(has_link);
                nested |= inside;
                let mut members = vec![source];
                for (entity, held) in view.entities.iter().enumerate() {
                    if view
                        .enclosing_groups(ObjectId::Entity(entity))
                        .any(|above| above == root)
                    {
                        members.push(held.source);
                    }
                }
                for (group, held) in view.groups.iter().enumerate() {
                    if group != root
                        && view
                            .enclosing_groups(ObjectId::Group(group))
                            .any(|above| above == root)
                    {
                        nested |= has_link(group);
                        members.push(held.source);
                    }
                }
                members.sort_unstable();
                instances.push(Instance {
                    group: root,
                    members,
                    inside,
                });
            }
            let link = links.len();
            for (instance, held) in instances.iter().enumerate() {
                let deep = view.enclosing_groups(ObjectId::Group(held.group)).count();
                for (position, &member) in held.members.iter().enumerate() {
                    // A member of a nested link is in both; keep the inner.
                    if places
                        .get(&member)
                        .is_none_or(|&(_, other): &(Place, usize)| deep > other)
                    {
                        let place = Place {
                            link,
                            instance,
                            position,
                        };
                        places.insert(member, (place, deep));
                    }
                }
            }
            links.push(Link {
                id: id.to_string(),
                nested,
                instances,
                proof: OnceCell::new(),
            });
        }
        Self {
            links,
            places,
            touched: RefCell::new(BTreeSet::new()),
        }
    }

    /// Where document entity `entity` sits, when inside an instance.
    pub(super) fn place(&self, entity: usize) -> Option<Place> {
        self.places.get(&entity).map(|&(place, _)| place)
    }

    /// Whether `group` (view index) is a whole instance.
    pub(super) fn is_instance(&self, group: usize) -> bool {
        self.links
            .iter()
            .flat_map(|link| &link.instances)
            .any(|instance| instance.group == group)
    }

    /// The link a whole-instance operation on `group` reaches, to prove on
    /// the result when it proves now. `Err` names the link when this
    /// instance sits inside another link's instance: the operation is then
    /// an edit inside that outer link, which the tool does not mirror. A
    /// nested link's instance outside every other link moves or goes alone.
    pub(super) fn touch_instance(&self, document: &Document, group: usize) -> Result<(), String> {
        let Some((link, inside)) = self.links.iter().enumerate().find_map(|(link, held)| {
            held.instances
                .iter()
                .find(|instance| instance.group == group)
                .map(|instance| (link, instance.inside))
        }) else {
            return Ok(());
        };
        match self.proof(document, link) {
            Ok(_) => {
                self.touched.borrow_mut().insert(link);
                Ok(())
            }
            Err(reason) if inside => Err(reason),
            Err(_) => Ok(()),
        }
    }

    /// The other instances' copies of the child at `place`, each with the
    /// motion from `place`'s instance into its own. `Err` names the link
    /// when it nests or its instances do not prove copies.
    pub(super) fn counterparts(
        &self,
        document: &Document,
        place: Place,
    ) -> Result<Vec<Counterpart>, String> {
        let motions = &self.proof(document, place.link)?.motions;
        self.touched.borrow_mut().insert(place.link);
        let link = &self.links[place.link];
        let source = motions[place.instance];
        Ok(link
            .instances
            .iter()
            .enumerate()
            .filter(|&(instance, _)| instance != place.instance)
            .map(|(instance, held)| Counterpart {
                instance,
                entity: held.members[place.position],
                motion: motions[instance].inverse().after(&source).tidy(),
            })
            .collect())
    }

    /// The other instances' copies of face `line` of brush `brush` of the
    /// child at `place`, as the proof pairs faces in the map as read: by
    /// moved plane and equal texture name, whatever order each instance
    /// lists them in. `Err` as [`Links::counterparts`].
    pub(super) fn face_counterparts(
        &self,
        document: &Document,
        place: Place,
        brush: usize,
        line: usize,
    ) -> Result<Vec<FaceCounterpart>, String> {
        let copies = self.counterparts(document, place)?;
        let orders = &self.proof(document, place.link)?.orders;
        let lines = |instance: usize| &orders[instance][place.position][brush];
        // The face of the first instance this one is.
        let first = lines(place.instance)
            .iter()
            .position(|&held| held == line)
            .expect("a proved instance pairs every face");
        Ok(copies
            .into_iter()
            .map(|copy| FaceCounterpart {
                copy,
                brush,
                line: lines(copy.instance)[first],
            })
            .collect())
    }

    /// The motion of every instance of `link` onto its first, and their
    /// faces' correspondence.
    fn proof(&self, document: &Document, link: usize) -> Result<&Proof, String> {
        let held = &self.links[link];
        held.proof
            .get_or_init(|| prove(document, held))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The group (view index) of `place`'s instance.
    pub(super) fn instance_group(&self, place: Place) -> usize {
        self.links[place.link].instances[place.instance].group
    }

    /// Each link an operation reached that proved copies before, when the
    /// result no longer does: the run would part the link. A link the run
    /// left with one instance or none links nothing, so parts nothing.
    pub(super) fn parted(&self, after: &Document) -> Vec<String> {
        let touched = self.touched.borrow();
        if touched.is_empty() {
            return Vec::new();
        }
        let view = View::of(after);
        let now = Links::of(&view);
        touched
            .iter()
            .filter_map(|&link| {
                let id = &self.links[link].id;
                let proved = now
                    .links
                    .iter()
                    .position(|held| &held.id == id)
                    .is_none_or(|again| now.proof(after, again).is_ok());
                (!proved).then(|| {
                    format!(
                        "the edit would leave the instances of `link:{id}` no longer copies of \
                         each other; TrenchBroom would unlink them"
                    )
                })
            })
            .collect()
    }
}

fn prove(document: &Document, link: &Link) -> Result<Proof, String> {
    if link.nested {
        return Err(format!(
            "linked group `link:{}` nests in another link or holds one; edit it in TrenchBroom",
            link.id
        ));
    }
    let set = LinkSet {
        link_id: link.id.clone(),
        instances: link
            .instances
            .iter()
            .map(|instance| instance.members.clone())
            .collect(),
    };
    let reference = &link.instances[0].members;
    let brushless = link
        .instances
        .iter()
        .flat_map(|instance| &instance.members)
        .all(|&member| document.entities[member].brushes.is_empty());
    let accept = |place: usize, motion: &crate::map::merge::linked::Motion| {
        // Tidied as `counterparts` tidies, so a quarter turn from a product
        // of placements meets the exact identity tests downstream.
        let rigid = Rigid {
            linear: motion.rotation,
            translation: motion.translation,
        }
        .tidy();
        let members = &link.instances[place].members;
        members.len() == reference.len()
            && members.iter().zip(reference).all(|(&copy, &original)| {
                carries(
                    &rigid,
                    &document.entities[copy],
                    &document.entities[original],
                    brushless,
                )
            })
    };
    match_instances_where(document, &set, accept)
        .map(|matches| Proof {
            motions: matches
                .iter()
                .map(|found| Rigid {
                    linear: found.motion.rotation,
                    translation: found.motion.translation,
                })
                .collect(),
            orders: matches.into_iter().map(|found| found.order).collect(),
        })
        .ok_or_else(|| {
            format!(
                "the instances of `link:{}` are not proved copies of each other, so an edit \
                 cannot reach each one alike; edit them in TrenchBroom",
                link.id
            )
        })
}

/// Whether `motion` carries `copy` onto `original`: the same class, and a
/// point entity's origin onto the other's. In a link with no brush to
/// prove its placements, the facing too.
fn carries(motion: &Rigid, copy: &Entity, original: &Entity, brushless: bool) -> bool {
    if copy.classname() != original.classname() {
        return false;
    }
    if !copy.brushes.is_empty() || copy.classname() == GROUP_CLASS {
        return true;
    }
    let origin = |entity: &Entity| {
        entity
            .property("origin")
            .and_then(parse_vector)
            .unwrap_or(DVec3::ZERO)
    };
    let Some(carried) = carried_origin(motion, copy.classname(), origin(copy)) else {
        return false;
    };
    if (carried - origin(original)).abs().max_element() > ORIGIN_EPSILON {
        return false;
    }
    !brushless || faces_alike(motion, copy, original)
}

/// Whether `motion` turns `copy`'s facing onto `original`'s. A facing key
/// either side lacks reads as unturned on both, so the answer does not
/// hang on which instance comes first in the file. The key TrenchBroom
/// turns is compared after the turn; any other facing key stays as it is.
fn faces_alike(motion: &Rigid, copy: &Entity, original: &Entity) -> bool {
    let classname = copy.classname();
    let mut keys: Vec<String> = [copy, original]
        .into_iter()
        .flat_map(facing_keys)
        .map(str::to_string)
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut filled = copy.properties.clone();
    for key in &keys {
        if copy.property(key).is_none() {
            filled.push((key.clone(), facing::unturned(key).to_string()));
        }
    }
    let Ok(turned) = facing::turned(classname, &filled, motion.linear) else {
        return false;
    };
    if let Some((key, _)) = &turned
        && !keys.contains(key)
    {
        keys.push(key.clone());
    }
    let held = |entity: &Entity, key: &str| -> String {
        entity
            .property(key)
            .unwrap_or_else(|| facing::unturned(key))
            .to_string()
    };
    keys.iter().all(|key| {
        let carried = match &turned {
            Some((turned_key, value)) if turned_key == key => value.clone(),
            _ => held(copy, key),
        };
        let wanted = held(original, key);
        wanted == carried || close_angles(classname, key, &wanted, &carried)
    })
}

fn facing_keys(entity: &Entity) -> impl Iterator<Item = &str> {
    entity
        .properties
        .iter()
        .map(|(key, _)| key.as_str())
        .filter(|key| facing::is_facing_key(key))
}

/// Two values of facing key `key` on class `classname` within a degree,
/// each number, yaw taken round the circle. Where the class reads an
/// `angle` of -1 or -2 as up or down, not a yaw, that value matches only
/// itself; a light's `angle` is a yaw, so its -1 is 359.
fn close_angles(classname: &str, key: &str, a: &str, b: &str) -> bool {
    let numbers = |text: &str| -> Option<Vec<f64>> {
        text.split_whitespace().map(|t| t.parse().ok()).collect()
    };
    let up_down = key == "angle" && facing::angle_reads_up_or_down(classname);
    let up_or_down = |value: f64| up_down && (value == -1.0 || value == -2.0);
    match (numbers(a), numbers(b)) {
        (Some(a), Some(b)) if a.len() == b.len() => a.iter().zip(&b).all(|(&x, &y)| {
            if up_or_down(x) || up_or_down(y) {
                return x == y;
            }
            let gap = (x - y).rem_euclid(360.0);
            gap.min(360.0 - gap) <= 1.0
        }),
        _ => false,
    }
}

/// Where `motion` puts a point entity of `classname` at `origin`: as its
/// definition box's centre, as `Entity::transform` does. `None` when the
/// motion turns it and the class's box is unknown.
pub(super) fn carried_origin(motion: &Rigid, classname: &str, origin: DVec3) -> Option<DVec3> {
    if motion.linear == DMat3::IDENTITY {
        return Some(origin + motion.translation);
    }
    let class = fgd::engine().class(classname)?;
    let centre = class.size.map_or(DVec3::ZERO, |(min, max)| {
        (DVec3::from_array(min) + DVec3::from_array(max)) / 2.0
    });
    Some(motion.point(origin + centre) - centre)
}
