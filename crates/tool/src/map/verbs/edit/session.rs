//! One edit run's shared state: the selection as read, the working tree, the
//! lock test, `--resolve`, and the run's notes and refusals. `ending` closes
//! the run.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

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
use crate::map::view::ObjectId;

/// One edit run: the map as read and its index, the working tree, the
/// locked regions, and what the run has to say so far.
pub(in crate::map::verbs) struct Session<'a> {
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
    /// `--resolve`'s note, as typed.
    resolve: Option<String>,
    /// Objects the lock test has run on, so each says its refusal or its
    /// `--force-lock` flag once however many operations reach it.
    lock_tested: HashSet<ObjectId>,
    /// Each brush a cut made and each object `clone` added, with its
    /// source's descriptor as read.
    pub(super) pieces: Vec<(NodeId, String)>,
    /// The object as read each entity and brush a run added is a copy of.
    pub(super) copied: HashMap<NodeId, ObjectId>,
    /// A face verb's faces changed, counted for the report.
    pub(super) face_report: Option<FaceReport>,
}

impl<'a> Session<'a> {
    pub(super) fn new(opening: &'a Opening, args: &Args) -> Self {
        let document = &opening.input.maps[0].document;
        let index = Index::build(document);
        let locks = Locks::of(&index);
        let links = Links::of(&index.view, |object| {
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
            resolve: args.value("--resolve").map(str::to_string),
            lock_tested: HashSet::new(),
            pieces: Vec::new(),
            copied: HashMap::new(),
            face_report: None,
        }
    }

    /// The objects `terms` select as read: one, or any number with `--all`
    /// or by descriptors that each name one.
    pub(super) fn select(&self, terms: &[String], all: bool) -> Result<Vec<ObjectId>, Refusal> {
        select(&self.opening.input, &self.index, terms, Some(all))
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
            Ok(objects) => Ok(objects.first().copied()),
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

    /// The lock test on `object` as read, once per object per run.
    pub(super) fn lock(&mut self, object: ObjectId) {
        if !self.lock_tested.insert(object) {
            return;
        }
        check_lock(
            &self.locks,
            &self.index,
            object,
            &self.common,
            &mut self.notes,
            &mut self.problems,
        );
    }

    /// Remove `--resolve`'s note, once: [`Session::finish`] does it for a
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

/// Refuse, or flag under `--force-lock`, an edit to `object` as read: one
/// of a locked region's own objects always refuses; one inside a locked
/// region refuses unless forced.
pub(super) fn check_lock(
    locks: &Locks,
    index: &Index<'_>,
    object: ObjectId,
    common: &Common,
    notes: &mut Notes,
    problems: &mut Vec<String>,
) {
    let descriptor = shell_word(index.descriptor(object)).into_owned();
    if let Some(region) = locks.own(index, object) {
        let object = descriptor;
        problems.push(Blocked::LockedRegion { object, region }.to_string());
        return;
    }
    for hit in locks.object(index, object) {
        if common.force_lock {
            notes
                .notes
                .push(format!("{descriptor}: changed inside {hit} (--force-lock)"));
        } else {
            problems.push(inside_lock(&descriptor, "is in", &hit));
        }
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
pub(in crate::map::verbs) struct Notes {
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

/// Flags every edit verb reads.
pub(in crate::map::verbs) struct Common {
    pub(super) dry_run: bool,
    pub(super) json: bool,
    /// Edit objects inside locked regions, flagging each.
    pub(super) force_lock: bool,
    /// Rewrite the map references a rename leaves.
    pub(super) with_refs: bool,
}

impl Common {
    pub(super) fn of(args: &Args) -> Self {
        Self {
            dry_run: args.switch("--dry-run"),
            json: args.json,
            force_lock: args.switch("--force-lock"),
            with_refs: args.switch("--with-refs"),
        }
    }
}
