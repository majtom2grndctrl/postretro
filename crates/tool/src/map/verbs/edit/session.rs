//! One edit run's shared state: the selection as read, the working tree, the
//! lock test, `--resolve`, and the run's notes and refusals. `ending` closes
//! it into a step of the run's `chain`.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::face::FaceReport;
use super::linked::Links;
use super::{Opening, entity_node, select};
use crate::map::blocked::Blocked;
use crate::map::document::NodeId;
use crate::map::edit::Transaction;
use crate::map::edit::lock::{Hit, Locks};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::meta::NOTE_CLASS;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::Refusal;
use crate::map::view::{ObjectId, View};

/// One edit run: the map as read and its index, the working tree, the
/// locked regions, and what the run has to say so far.
pub(super) struct Session<'a> {
    pub(super) opening: &'a Opening,
    /// The map as read; every selection resolves against it.
    pub(super) index: Index<'a>,
    pub(super) run: Transaction<'a>,
    pub(super) locks: Locks,
    /// The map's linked groups as read.
    pub(super) links: Links,
    pub(super) notes: Notes,
    /// Each refuses the run; all are reported together.
    pub(super) problems: Vec<String>,
    pub(super) common: Common,
    /// What the run was asked, but the map and the switches.
    pub(super) words: String,
    /// `--resolve`'s note, as typed.
    resolve: Option<String>,
    /// Objects the lock test has run on, so each says its refusal or its
    /// `--force-lock` flag once however many operations reach it.
    lock_tested: HashSet<ObjectId>,
    /// Each brush a cut made and each object `clone` added, with its source.
    pub(super) pieces: Vec<(NodeId, NodeId)>,
    /// Each entity and brush a run added, with the one it is a copy of.
    pub(super) copied: HashMap<NodeId, NodeId>,
    /// The prefab instance the run placed, by its group.
    pub(super) placed: Option<NodeId>,
    /// A face verb's faces changed, counted for the report.
    pub(super) face_report: Option<FaceReport>,
    /// What the run's selections and options named, `--resolve` aside.
    named: RefCell<Vec<ObjectId>>,
    /// A note for each `not:` term of its selection that left nothing out.
    pub(super) idle: RefCell<Vec<String>>,
}

impl<'a> Session<'a> {
    pub(super) fn new(opening: &'a Opening, args: &Args) -> Self {
        let document = &opening.input.maps[0].document;
        let mut index = Index::build(document);
        index.bound = opening.names.as_ref();
        index.unread = opening.unread;
        let locks = Locks::of(&index);
        let links = Links::of(&index.view, &opening.definitions, |object| {
            shell_word(index.descriptor(object)).into_owned()
        });
        Self {
            opening,
            index,
            run: Transaction::new(document),
            locks,
            links,
            notes: Notes::default(),
            problems: Vec::new(),
            common: Common::of(args),
            words: words(args),
            resolve: args.value("--resolve").map(str::to_string),
            lock_tested: HashSet::new(),
            pieces: Vec::new(),
            copied: HashMap::new(),
            placed: None,
            face_report: None,
            named: RefCell::default(),
            idle: RefCell::default(),
        }
    }

    /// The objects `terms` select as read: one, or any number with `--all`
    /// or by descriptors that each name one.
    pub(super) fn select(&self, terms: &[String], all: bool) -> Result<Vec<ObjectId>, Refusal> {
        self.selected(terms, Some(all))
    }

    /// The one object the verb takes, for a verb with no `--all`.
    pub(super) fn select_one(&self, terms: &[String]) -> Result<ObjectId, Refusal> {
        Ok(self.selected(terms, None)?[0])
    }

    fn selected(&self, terms: &[String], all: Option<bool>) -> Result<Vec<ObjectId>, Refusal> {
        let (selected, idle) = select(&self.opening.input, &self.index, terms, all)?;
        self.named.borrow_mut().extend(&selected);
        self.idle.borrow_mut().extend(idle);
        Ok(selected)
    }

    /// The one object an option's value selects as read (`--resolve`,
    /// `--into`); `--all` does not reach it. A selection that names nothing
    /// or several joins the run's problems, so it is reported with every
    /// other refusal; `None` then. A word the grammar cannot read still
    /// fails the run at once, exit status 2.
    pub(super) fn select_option(
        &mut self,
        option: &str,
        typed: &str,
    ) -> Result<Option<ObjectId>, Refusal> {
        let terms = [typed.to_string()];
        match select(&self.opening.input, &self.index, &terms, None) {
            Ok((objects, _)) => {
                if option != "--resolve" {
                    self.named.borrow_mut().extend(&objects);
                }
                Ok(objects.first().copied())
            }
            Err(refusal) => match refusal.as_problem() {
                Some(problem) => {
                    self.problems.push(format!("{option}: {problem}"));
                    Ok(None)
                }
                None => Err(refusal),
            },
        }
    }

    /// `object`'s descriptor as read, quoted for a shell.
    pub(super) fn describe(&self, object: ObjectId) -> String {
        shell_word(self.index.descriptor(object)).into_owned()
    }

    /// The object document entity `entity` is as read: an entity or a
    /// group.
    pub(super) fn object_of(&self, entity: usize) -> Option<ObjectId> {
        let view = &self.index.view;
        if let Some(found) = view.entities.iter().position(|held| held.source == entity) {
            return Some(ObjectId::Entity(found));
        }
        view.groups
            .iter()
            .position(|held| held.source == entity)
            .map(ObjectId::Group)
    }

    /// Brush `held` of document entity `entity` as read.
    pub(super) fn brush_object(&self, entity: usize, held: usize) -> ObjectId {
        let view = &self.index.view;
        let brush = view
            .brushes
            .iter()
            .position(|brush| brush.source == (entity, held))
            .expect("every document brush is in the view");
        ObjectId::Brush(brush)
    }

    /// The lock test on `object` as read, once per object per run. One of a
    /// locked region's own objects always refuses; one inside a locked
    /// region refuses unless forced, and is flagged then.
    pub(super) fn lock(&mut self, object: ObjectId) {
        if !self.lock_tested.insert(object) {
            return;
        }
        let descriptor = self.describe(object);
        if let Some(region) = self.locks.own(&self.index, object) {
            let object = descriptor;
            let blocked = Blocked::LockedRegion { object, region };
            self.problems.push(blocked.to_string());
            return;
        }
        for hit in self.locks.object(&self.index, object) {
            if self.common.force_lock {
                let note = format!("{descriptor}: changed inside {hit} (--force-lock)");
                self.notes.notes.push(note);
            } else {
                self.problems.push(inside_lock(&descriptor, "is in", &hit));
            }
        }
    }

    /// The outermost objects the run added so far, in file order. Of those
    /// in a linked instance, which every other instance gained alike, only
    /// the ones in an instance the run's own words named.
    pub(super) fn made(&self) -> Vec<NodeId> {
        let first_new = self.run.before.next_id();
        let view = View::of(&self.run.doc);
        let is_new = |object| view.node_of(object).is_some_and(|id| id >= first_new);
        view.objects()
            .filter(|&object| object != ObjectId::Worldspawn && is_new(object))
            .filter(|&object| {
                let in_new_entity = view.owner_of(object).is_some_and(is_new);
                !in_new_entity
                    && view.enclosing_groups(object).all(|group| {
                        let group = ObjectId::Group(group);
                        !is_new(group) && self.names_instance(&view, group)
                    })
            })
            .filter_map(|object| view.node_of(object))
            .collect()
    }

    /// The nodes of the entities and groups the run's words chose to change,
    /// with what a container holds. A brush or a face counts for the entity
    /// that owns it, or the group it lies in.
    pub(super) fn chosen(&self) -> HashSet<NodeId> {
        let view = &self.index.view;
        let named = self.named.borrow();
        let named = super::remove::without_regions(&self.index, &named);
        if named.is_empty() {
            return HashSet::new();
        }
        let around = |object| view.enclosing_groups(object).next().map(ObjectId::Group);
        // `clone` leaves what it copies as it was, and adds to what holds it.
        let sources: HashSet<NodeId> = self.copied.values().copied().collect();
        let (copied, named): (Vec<ObjectId>, Vec<ObjectId>) = named
            .into_iter()
            .partition(|&object| view.node_of(object).is_some_and(|id| sources.contains(&id)));
        let owners = named.iter().filter_map(|&object| {
            let brush = match object {
                ObjectId::Face(face) => ObjectId::Brush(view.faces[face].brush),
                brush @ ObjectId::Brush(_) => brush,
                _ => return None,
            };
            view.owner_of(brush).or_else(|| around(brush))
        });
        let holders = copied.iter().filter_map(|&object| around(object));
        let owners: HashSet<ObjectId> = owners.chain(holders).collect();
        let named: HashSet<ObjectId> = named.into_iter().collect();
        let objects = view.whole_objects().filter(|object| {
            let mut around = view.enclosing_groups(*object).map(ObjectId::Group);
            let layer = || self.index.layer_of(*object).map(ObjectId::Layer);
            matches!(object, ObjectId::Entity(_) | ObjectId::Group(_))
                && (named.contains(object)
                    || owners.contains(object)
                    || around.any(|group| named.contains(&group))
                    || layer().is_some_and(|layer| named.contains(&layer)))
        });
        objects.filter_map(|object| view.node_of(object)).collect()
    }

    /// Whether `group` of the working tree is no linked instance as read, or
    /// one the run's words named: itself, what it holds, or what holds it.
    fn names_instance(&self, view: &View<'_>, group: ObjectId) -> bool {
        let read = view
            .node_of(group)
            .and_then(|id| self.index.view.object_at(id));
        let Some(ObjectId::Group(read)) = read else {
            return true;
        };
        if !self.links.is_instance(read) {
            return true;
        }
        let instance = ObjectId::Group(read);
        self.named.borrow().iter().any(|&named| {
            named == instance
                || self.index.contains(read, named)
                || match named {
                    ObjectId::Group(outer) => self.index.contains(outer, instance),
                    ObjectId::Layer(layer) => self.index.layer_of(instance) == Some(layer),
                    _ => false,
                }
        })
    }

    /// The session of a run whose step before removed `--resolve`'s note.
    pub(super) fn resolved(mut self) -> Self {
        self.resolve = None;
        self
    }

    /// Remove `--resolve`'s note, once: [`Session::close`] does it for a
    /// verb that did not.
    pub(super) fn resolve(&mut self) -> Result<(), Refusal> {
        match self.resolve.take() {
            Some(typed) => self.resolve_note(&typed),
            None => Ok(()),
        }
    }

    /// `--resolve <note>`: one `map_note`, removed in the same write. A
    /// note inside a linked instance goes from every instance, as `remove`
    /// takes it, even when the run's own operation already took the named
    /// copy, as removing its whole instance does. A note the run also sets
    /// or moves goes all the same: the removal replaces the run's earlier
    /// postconditions on it, and the report lists it once, as removed.
    fn resolve_note(&mut self, typed: &str) -> Result<(), Refusal> {
        let Some(object) = self.select_option("--resolve", typed)? else {
            return Ok(());
        };
        let is_note = matches!(object, ObjectId::Entity(entity)
            if self.index.view.entity(entity).classname() == NOTE_CLASS);
        if !is_note {
            self.problems.push(format!(
                "--resolve takes a map_note; {} is not one",
                self.describe(object)
            ));
            return Ok(());
        }
        let id = entity_node(&self.index, object).expect("a note is an entity");
        let copies = match super::remove::linked_copies(self, object) {
            Ok(copies) => copies,
            // A note the run removed already is resolved; a link that
            // cannot be mirrored holds no copy of it to take.
            Err(_) if self.run.entity(id).is_none() => return Ok(()),
            Err(reason) => {
                self.problems.push(reason);
                return Ok(());
            }
        };
        let notes: Vec<ObjectId> = std::iter::once(object)
            .chain(copies.into_iter().map(|(copy, _)| copy))
            .collect();
        for object in notes {
            let id = entity_node(&self.index, object).expect("a note's copy is an entity");
            if self.run.entity(id).is_some() {
                self.lock(object);
                if let Err(reason) = self.run.remove_entity(id) {
                    self.problems.push(reason);
                }
            }
        }
        Ok(())
    }
}

/// The refusal of `object`, which `stands` in a locked region, as in "is in".
pub(super) fn inside_lock(object: &str, stands: &str, hit: &Hit) -> String {
    let blocked = Blocked::InsideLock {
        object: object.to_string(),
        stands: stands.to_string(),
        hit: hit.to_string(),
    };
    blocked.to_string()
}

/// What a run says besides its changes.
#[derive(Default)]
pub(super) struct Notes {
    /// Facts about the edit, such as a rounding.
    pub(super) notes: Vec<String>,
    /// Things the author may want to know before going on, without the
    /// `postretro map: <file>: ` prefix. Repeats print once.
    pub(super) warnings: Vec<String>,
}

impl Notes {
    /// Add `warning` unless the run said it already, so `--json` lists it
    /// once too.
    pub(super) fn warn_once(&mut self, warning: String) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }
}

/// The words and option values of `args`, each apart from the next.
fn words(args: &Args) -> String {
    let second = args.second.iter().flatten();
    let typed = args.positionals.iter().chain(second);
    let options = args
        .valued
        .iter()
        .map(|(name, value)| format!("{name}={value}"));
    let words: Vec<String> = typed.cloned().chain(options).collect();
    words.join("\0")
}

/// Flags every edit verb reads for itself, one line of a recipe included.
pub(super) struct Common {
    /// Edit objects inside locked regions, flagging each.
    pub(super) force_lock: bool,
    /// Rewrite the map references a rename leaves.
    pub(super) with_refs: bool,
    /// Whether the verb takes `--with-refs`.
    pub(super) takes_refs: bool,
    /// The run is an update's: it takes no `--with-refs`, and no line beside
    /// it mends what it breaks.
    pub(super) rebuilds: bool,
}

impl Common {
    pub(super) fn of(args: &Args) -> Self {
        Self {
            force_lock: args.switch("--force-lock"),
            with_refs: args.switch("--with-refs"),
            takes_refs: false,
            rebuilds: false,
        }
    }
}
