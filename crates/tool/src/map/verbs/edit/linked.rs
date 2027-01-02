//! Linked groups as the edit verbs see them: each link's instances, their
//! members by child position, and the motion that carries one instance onto
//! another. An operation on an object inside an instance runs in every
//! instance, carried by that motion, as TrenchBroom's sync would leave it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::linked_proof::{Odd, Undeclared, odd, prove};
use crate::map::blocked::Blocked;
use crate::map::document::Document;
use crate::map::fgd::Definitions;
use crate::map::merge_brushes::linked::{FaceOrder, Motion};
use crate::map::nesting::{self, Held};
use crate::map::view::{Container, ObjectId, View};

/// One instance: its group (view index) and every document entity inside
/// it, the group first, in file order. A member's index in `members` is its
/// child position.
#[derive(Debug)]
pub(super) struct Instance {
    pub(super) group: usize,
    /// Its descriptor, for a refusal to name.
    pub(super) name: String,
    pub(super) members: Vec<usize>,
    /// This instance sits inside another link's instance.
    inside: bool,
}

#[derive(Debug)]
pub(super) struct Link {
    pub(super) id: String,
    /// When an instance sits inside another link, or holds one: the inner
    /// group, whose unlinking ends that.
    nested: Option<String>,
    pub(super) instances: Vec<Instance>,
    /// Solved when first asked.
    proof: OnceCell<Result<Proof, String>>,
}

/// A linked copy that is not the same as the others on its link.
pub(in crate::map::verbs) struct OddCopy<'l> {
    pub(in crate::map::verbs) link: &'l str,
    /// Its group (view index).
    pub(in crate::map::verbs) group: usize,
    /// It is scaled or sheared, and nothing else.
    pub(in crate::map::verbs) scaled: bool,
}

/// Proof that a link's instances are copies, from the map as read.
#[derive(Debug)]
pub(super) struct Proof {
    /// Per instance, the motion onto the first.
    pub(super) motions: Vec<Motion>,
    /// Per instance, which of its faces is each face of the first's.
    pub(super) orders: Vec<FaceOrder>,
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
    pub(super) motion: Motion,
}

/// The same members in one copy on a link.
#[derive(Debug, Clone)]
pub(super) struct InCopy {
    /// The copy's group (view index).
    pub(super) group: usize,
    /// From the copy asked about onto this one.
    pub(super) motion: Motion,
    /// Document entities, in the order asked.
    pub(super) members: Vec<usize>,
}

/// The same face in another instance: its brush's index in the copy
/// entity and its line among that brush's face lines.
#[derive(Debug, Clone, Copy)]
pub(super) struct FaceCounterpart {
    pub(super) copy: Counterpart,
    pub(super) brush: usize,
    pub(super) line: usize,
}

pub(in crate::map::verbs) struct Links {
    pub(super) links: Vec<Link>,
    /// Document entity → its place in the innermost link holding it, and
    /// that instance group's depth.
    places: HashMap<usize, (Place, usize)>,
    /// Links an operation reached, to prove again on the result, and the
    /// name of the instance it reached each at.
    touched: RefCell<BTreeMap<usize, String>>,
    /// The classes whose boxes and facing a proof reads.
    pub(super) definitions: Rc<Definitions>,
}

impl Links {
    /// The linked groups of `view`, each named as `describe` does.
    pub(in crate::map::verbs) fn of(
        view: &View<'_>,
        definitions: &Rc<Definitions>,
        describe: impl Fn(ObjectId) -> String,
    ) -> Self {
        // An inner group that follows an outer link is a member like any
        // other; TrenchBroom also writes an id on every group that links
        // nothing.
        let held: Vec<Held> = view
            .groups
            .iter()
            .map(|group| Held {
                link: group.link_id.as_deref(),
                parent: match group.parent {
                    Container::Group(parent) => Some(parent),
                    Container::Layer(_) => None,
                },
            })
            .collect();
        let linked = nesting::links(&held);
        let mut by_id: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (group, held) in held.iter().enumerate() {
            if let Some(id) = held.link.filter(|id| linked.contains(id)) {
                by_id.entry(id).or_default().push(group);
            }
        }
        let has_link = |group: usize| held[group].link.is_some_and(|id| linked.contains(id));
        let mut links = Vec::new();
        let mut places = HashMap::new();
        for (id, roots) in by_id {
            let mut nested = None;
            let mut instances = Vec::new();
            for root in roots {
                let source = view.groups[root].source;
                let inside = view.enclosing_groups(ObjectId::Group(root)).any(has_link);
                let name = describe(ObjectId::Group(root));
                if inside && nested.is_none() {
                    nested = Some(name.clone());
                }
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
                        if has_link(group) && nested.is_none() {
                            nested = Some(describe(ObjectId::Group(group)));
                        }
                        members.push(held.source);
                    }
                }
                members.sort_unstable();
                instances.push(Instance {
                    group: root,
                    name,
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
            touched: RefCell::new(BTreeMap::new()),
            definitions: Rc::clone(definitions),
        }
    }

    /// Where document entity `entity` sits, when inside an instance.
    pub(super) fn place(&self, entity: usize) -> Option<Place> {
        self.places.get(&entity).map(|&(place, _)| place)
    }

    /// Where group `inner` sits in the innermost linked instance around
    /// group `group`, which holds `inner` or is it (view indices).
    pub(super) fn place_around(
        &self,
        view: &View<'_>,
        group: usize,
        inner: usize,
    ) -> Option<Place> {
        let source = view.groups[inner].source;
        view.enclosing_groups(ObjectId::Group(group))
            .find_map(|around| {
                self.links.iter().enumerate().find_map(|(link, held)| {
                    let instance = held.instances.iter().position(|i| i.group == around)?;
                    let position = held.instances[instance]
                        .members
                        .binary_search(&source)
                        .ok()?;
                    Some(Place {
                        link,
                        instance,
                        position,
                    })
                })
            })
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
        let Some((link, held)) = self.links.iter().enumerate().find_map(|(link, held)| {
            let mut instances = held.instances.iter();
            Some((link, instances.find(|instance| instance.group == group)?))
        }) else {
            return Ok(());
        };
        match self.proof(document, link) {
            Ok(_) => {
                self.touched.borrow_mut().insert(link, held.name.clone());
                Ok(())
            }
            Err(reason) if held.inside => Err(reason),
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
        let link = &self.links[place.link];
        let name = link.instances[place.instance].name.clone();
        self.touched.borrow_mut().insert(place.link, name);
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

    /// The same members in each copy on group `group`'s link, `group`'s own
    /// among them: each copy with its entities that stand where `sources` do.
    /// A link inside does not matter here. `Err` when the copies do not prove.
    pub(super) fn in_each_copy(
        &self,
        document: &Document,
        group: usize,
        sources: &[usize],
    ) -> Result<Vec<InCopy>, String> {
        let (link, from) = self
            .links
            .iter()
            .enumerate()
            .find_map(|(link, held)| {
                let from = held.instances.iter().position(|held| held.group == group)?;
                Some((link, from))
            })
            .expect("a copy on a link");
        let motions = &self.matched(document, link)?.motions;
        let instance = &self.links[link].instances[from];
        let name = instance.name.clone();
        self.touched.borrow_mut().insert(link, name);
        let positions: Vec<usize> = sources
            .iter()
            .map(|source| {
                let found = instance.members.binary_search(source);
                found.expect("a member of the copy")
            })
            .collect();
        Ok(self.links[link]
            .instances
            .iter()
            .zip(motions)
            .map(|(copy, motion)| InCopy {
                group: copy.group,
                motion: motion.inverse().after(&motions[from]).tidy(),
                members: positions.iter().map(|&at| copy.members[at]).collect(),
            })
            .collect())
    }

    /// The motion of every instance of `link` onto its first, and their
    /// faces' correspondence. `Err` for a link that nests, too: the tool
    /// edits one link at a time.
    fn proof(&self, document: &Document, link: usize) -> Result<&Proof, String> {
        let held = &self.links[link];
        if let Some(inner) = &held.nested {
            return Err(Blocked::NestedLink {
                link: held.id.clone(),
                inner: inner.clone(),
            }
            .to_string());
        }
        self.matched(document, link)
    }

    fn matched(&self, document: &Document, link: usize) -> Result<&Proof, String> {
        let held = &self.links[link];
        held.proof
            .get_or_init(|| prove(document, held, &self.definitions))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Each link's instances that are no copies of the rest, with the link's
    /// id. One that only an undeclared class keeps from being proved is no
    /// difference. A link inside another counts as any other here: it is
    /// judged, not edited.
    pub(in crate::map::verbs) fn odd_copies(&self, document: &Document) -> Vec<OddCopy<'_>> {
        let mut found = Vec::new();
        for (at, link) in self.links.iter().enumerate() {
            if self.matched(document, at).is_ok() {
                continue;
            }
            let odd = odd(document, link, &self.definitions, Undeclared::Passes);
            found.extend(odd.iter().map(|Odd { instance, scaled }| OddCopy {
                link: &link.id,
                group: instance.group,
                scaled: *scaled,
            }));
        }
        found
    }

    /// Which of `link`'s instances to unlink so that the rest can take an
    /// edit made in instance `from`, where those in `apart` cannot: them, or
    /// `from` alone where they are the most.
    pub(super) fn to_part(&self, link: usize, from: usize, apart: &[usize]) -> String {
        let instances = &self.links[link].instances;
        if apart.len() * 2 > instances.len() {
            return instances[from].name.clone();
        }
        let names: Vec<&str> = apart
            .iter()
            .map(|&at| instances[at].name.as_str())
            .collect();
        names.join(" ")
    }

    /// The name of `place`'s instance.
    pub(super) fn name(&self, place: Place) -> &str {
        &self.links[place.link].instances[place.instance].name
    }

    /// The group (view index) of `place`'s instance.
    pub(super) fn instance_group(&self, place: Place) -> usize {
        self.links[place.link].instances[place.instance].group
    }

    /// Each link an operation reached that proved copies before, when the
    /// result no longer does: the run would part the link. A link the run
    /// left with one instance or none links nothing, so parts nothing. One
    /// that nests was judged as copies alone, and is again.
    pub(super) fn parted(&self, after: &Document) -> Vec<String> {
        let touched = self.touched.borrow();
        if touched.is_empty() {
            return Vec::new();
        }
        let view = View::of(after);
        let now = Links::of(&view, &self.definitions, |_| String::new());
        touched
            .iter()
            .filter_map(|(&link, copy)| {
                let id = &self.links[link].id;
                let proved =
                    now.links.iter().position(|held| &held.id == id).is_none_or(
                        |again| match &self.links[link].nested {
                            Some(_) => now.matched(after, again).is_ok(),
                            None => now.proof(after, again).is_ok(),
                        },
                    );
                let (link, copy) = (id.clone(), copy.clone());
                (!proved).then(|| Blocked::PartsLink { link, copy }.to_string())
            })
            .collect()
    }
}
