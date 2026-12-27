//! The check on a prefab saved over: a key it protects keeps the prefab's own
//! value, so what the instance's own value drew together can come apart in
//! the file, and in every instance made of it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeSet, HashMap, HashSet};

use super::super::super::Session;
use super::super::super::redirects::listed;
use super::super::saved::Saved;
use super::super::steps::Steps;
use super::Plan;
use crate::map::document::{Document, Entity, NodeId};
use crate::map::index::descriptor::shell_word;
use crate::map::meta::NAME_KEY;
use crate::map::prefab::{Reason, is_read};
use crate::map::protected;
use crate::map::query::refs::{SPAWNED_TAGS_KEY, TAGS_KEY, holds_token};
use crate::map::references::{Id, Reads, Reference, References, members};
use crate::map::view::ObjectId;

/// How many references a refusal names.
const NAMED: usize = 3;

/// A key of an entity of the selected copy, by the entity's place in the
/// document.
type Key = (usize, String);

/// The keys a prefab protects.
type Keys = BTreeSet<Key>;

/// A reference and the members of the instance it reaches.
type Severed<'c> = (&'c Reference, Vec<NodeId>);

/// The instance beside itself with the prefab's own values, which is what an
/// instance made of the prefab holds. The file itself has no group for a
/// lookup to go by.
struct Check<'c> {
    plan: &'c Plan,
    session: &'c Session<'c>,
    document: &'c Document,
    now: &'c References,
    /// All the instance holds.
    inside: HashSet<NodeId>,
    /// The place of each entity in the document.
    places: HashMap<NodeId, usize>,
    saved: &'c Saved,
    /// The prefab as read, by entity: one keeps its node.
    stood: HashMap<NodeId, &'c Entity>,
    /// The references there, by entity and key, that reach anything.
    reached: HashSet<(NodeId, String)>,
}

impl Plan {
    /// Refuse a save that leaves a reference of the prefab with nothing where
    /// it reaches a member of the instance.
    pub(super) fn refuse_severed(
        &self,
        session: &Session<'_>,
        read: &Document,
        saved: &Saved,
    ) -> Result<(), Reason> {
        let protected = self.protected.iter();
        let protected: Keys = protected
            .flat_map(|(&at, keys)| keys.iter().map(move |key| (at, key.clone())))
            .filter(|(_, key)| is_read(key))
            .collect();
        // With no parameter the prefab holds just what the instance does.
        if self.over.is_none() || protected.is_empty() {
            return Ok(());
        }
        let opening = session.opening;
        let document = opening.document();
        let places = document.entities.iter().enumerate();
        let marker = ObjectId::Group(self.twins[0].group);
        let marker = session.index.view.node_of(marker);
        let inside = members(document, marker.as_slice()).into_iter().next();
        let of_read = References::of(read, &opening.definitions);
        let reached = of_read
            .iter()
            .filter(|held| !held.reach.targets().is_empty());
        let check = Check {
            plan: self,
            session,
            document,
            now: &opening.references(),
            inside: inside.unwrap_or_default(),
            places: places.map(|(at, held)| (held.id, at)).collect(),
            saved,
            stood: read.entities.iter().map(|held| (held.id, held)).collect(),
            reached: reached
                .map(|held| (held.id.from, held.id.key.clone()))
                .collect(),
        };
        let severed = check.severed(&protected);
        match severed.is_empty() {
            true => Ok(()),
            false => Err(check.refusal(&protected, &severed)),
        }
    }
}

impl Check<'_> {
    /// The references that would come apart in a prefab that protects
    /// `protected`.
    fn severed(&self, protected: &Keys) -> Vec<Severed<'_>> {
        if self.differing(protected).is_empty() {
            return Vec::new();
        }
        let own = self.with_own(protected);
        self.now
            .iter()
            .filter(|held| self.inside.contains(&held.id.from) && !held.reads.by_text())
            .map(|held| (held, held.within(&self.inside)))
            .filter(|(_, reached)| !reached.is_empty())
            .filter(|(held, reached)| self.is_severed(protected, held, reached, &own))
            .collect()
    }

    /// Whether an instance with the prefab's own values has a reference reach
    /// a member that one with this one's values does not, which no instance
    /// may.
    fn draws(&self, protected: &Keys) -> bool {
        let own = self.with_own(protected);
        let mut inside = self.now.iter().filter(|held| {
            let key = |at: &usize| (*at, held.id.key.clone());
            let of = self.places.get(&held.id.from).map(key);
            let free = of.is_some_and(|key| !protected.contains(&key));
            free && self.inside.contains(&held.id.from) && !held.reads.by_text()
        });
        inside.any(|held| {
            let now = held.within(&self.inside);
            let own = own.get(&held.id).map(|own| own.within(&self.inside));
            own.is_some_and(|own| own.iter().any(|own| !now.contains(own)))
        })
    }

    /// The map's references with the prefab's own value for each of
    /// `protected`.
    fn with_own(&self, protected: &Keys) -> References {
        let mut document = self.document.clone();
        for key @ (at, name) in &self.differing(protected) {
            let entity = document.entities[*at].edit();
            match self.own(key) {
                Some(own) => entity.set_property(name, own),
                None => entity.remove_property(name),
            };
        }
        References::of(&document, &self.session.opening.definitions)
    }

    /// Those of `protected` the prefab has another value for.
    fn differing(&self, protected: &Keys) -> Vec<Key> {
        let differs = |key: &&Key| {
            let held = self.document.entities[key.0].property(&key.1);
            self.own(key) != held
        };
        protected.iter().filter(differs).cloned().collect()
    }

    /// The prefab's own value for a key it protects, or would.
    fn own(&self, (at, key): &Key) -> Option<&str> {
        let copy = self.copy(*at)?;
        let protects = self.plan.protected.get(at);
        if !protects.is_some_and(|keys| keys.contains(key)) {
            return self.stood.get(&copy)?.property(key);
        }
        let mut entities = self.saved.finished.doc.entities.iter();
        entities.find(|held| held.id == copy)?.property(key)
    }

    /// The entity of the prefab that entity `at` of the instance becomes.
    fn copy(&self, at: usize) -> Option<NodeId> {
        self.saved.copies.get(&at).copied()
    }

    /// Whether `held`, which reaches `reached` in the instance, comes to none
    /// of its members or to another among `own`, the references with the
    /// prefab's own values.
    fn is_severed(
        &self,
        protected: &Keys,
        held: &Reference,
        reached: &[NodeId],
        own: &References,
    ) -> bool {
        let Id { from, key, .. } = &held.id;
        let at = self.places[from];
        if protected.contains(&(at, key.clone())) {
            let of_key = |own: &&Reference| {
                (own.id.from, &own.id.key, own.id.mover) == (*from, key, held.id.mover)
            };
            let mut of_key = own.iter().filter(of_key).peekable();
            // A value that reached nothing before is there for each instance
            // to replace.
            return (of_key.peek().is_some() || held.reads != Reads::Node)
                && self.did_reach(at, key)
                && of_key.all(|own| own.within(&self.inside).is_empty());
        }
        let one = held.reads.names_one() && held.reads != Reads::Seam;
        let was = self.copy(at).and_then(|copy| self.stood.get(&copy));
        let was = was.and_then(|was| was.property(key));
        // A tag the prefab states already may be for the rest of a map, and
        // the instance's own to answer.
        if !one && was.is_some_and(|was| holds_token(was, &held.id.token)) {
            return false;
        }
        match own.get(&held.id) {
            // A command's node goes by the mover: its switch's tag tells of
            // one it no longer drives.
            None => held.reads != Reads::Node,
            Some(own) => {
                let own = own.within(&self.inside);
                own.is_empty() || one && own != reached
            }
        }
    }

    /// Whether `key` of entity `at` reached anything in the prefab as read.
    fn did_reach(&self, at: usize, key: &str) -> bool {
        let copy = self.copy(at);
        copy.is_some_and(|copy| self.reached.contains(&(copy, key.to_string())))
    }

    fn refusal(&self, protected: &Keys, severed: &[Severed<'_>]) -> Reason {
        let map = shell_word(&self.session.opening.input.typed);
        let group = ObjectId::Group(self.plan.twins[0].group);
        let group = self.session.index.shell_descriptor(group);
        let cuts = severed.iter().take(NAMED).map(|(held, reached)| {
            let id = &held.id;
            let from = self.named(id.from);
            let reached = listed(reached, |node| self.named(node));
            match id.token.is_empty() {
                true => format!("{from}, which rides {reached}"),
                false => format!("{from}: {} = {}, which reaches {reached}", id.key, id.token),
            }
        });
        let mut cuts: Vec<String> = cuts.collect();
        if let more @ 1.. = severed.len().saturating_sub(NAMED) {
            cuts.push(format!("{more} more"));
        }
        let free = self.freed(protected);
        let values = free.iter().map(|key| {
            let named = self.named(self.document.entities[key.0].id);
            let own = self.own(key).unwrap_or("nothing");
            format!("{} = {own} on {named}", key.1)
        });
        let every = format!(
            "{} gives every instance the values this one holds",
            self.unprotect(&map, &free)
        );
        let ways = match self.kept(protected) {
            None => every,
            Some(keep) => {
                let mut steps = Steps::new(&self.session.opening.definitions);
                let index = &self.session.index;
                for (at, key) in &keep {
                    let node = self.document.entities[*at].id;
                    if let Some(ObjectId::Entity(at)) = index.view.object_at(node) {
                        steps.protect(index, &self.session.opening.input.typed, at, key);
                    }
                }
                format!("Either {every}, or {} keeps them to this one", steps.text())
            }
        };
        Reason::Severs {
            prefab: self.plan.prefab.clone(),
            values: values.collect::<Vec<_>>().join(" and "),
            cuts: cuts.join("; "),
            ways,
            extract: format!("extract {map} {group} --overwrite"),
        }
    }

    /// The keys that, protected no more, leave nothing to come apart. One
    /// freed can part others, and with every key free nothing is.
    fn freed(&self, protected: &Keys) -> Keys {
        let (mut left, mut freed) = (protected.clone(), Keys::new());
        loop {
            let severed = self.severed(&left);
            if severed.is_empty() {
                return freed;
            }
            let differing: Keys = self.differing(&left).into_iter().collect();
            let ends = severed.iter().flat_map(|held| self.ends(held));
            let mut free: Keys = ends.filter(|key| differing.contains(key)).collect();
            if free.is_empty() {
                // What parts them lies between: a switch's tag, a path.
                free = differing;
            }
            left.retain(|key| !free.contains(key));
            freed.extend(free);
        }
    }

    /// The keys that, protected too, leave nothing to come apart; `None`
    /// where the prefab as read had nothing there to keep, or no instance
    /// could hold the result.
    fn kept(&self, protected: &Keys) -> Option<Keys> {
        let mut held = protected.clone();
        loop {
            let severed = self.severed(&held);
            if severed.is_empty() {
                let keep = held.difference(protected).cloned().collect();
                return (!self.draws(&held)).then_some(keep);
            }
            let before = held.len();
            for (reference, _) in &severed {
                let from = self.places[&reference.id.from];
                if !self.did_reach(from, &reference.id.key) {
                    return None;
                }
            }
            held.extend(severed.iter().flat_map(|held| self.ends(held)));
            if held.len() == before {
                return None;
            }
        }
    }

    /// The key that states a reference, and those by which it finds what it
    /// does.
    fn ends(&self, (held, reached): &Severed<'_>) -> Vec<Key> {
        let mut ends = vec![(self.places[&held.id.from], held.id.key.clone())];
        for node in reached {
            let at = self.places[node];
            for key in [NAME_KEY, TAGS_KEY, SPAWNED_TAGS_KEY] {
                let value = self.document.entities[at].property(key);
                if value.is_some_and(|value| holds_token(value, &held.id.token)) {
                    ends.push((at, key.to_string()));
                }
            }
        }
        ends
    }

    /// The `unprotect` of each of `keys` in every copy that protects it, the
    /// selected one first, whose value the others then take.
    fn unprotect(&self, map: &str, keys: &Keys) -> String {
        let twins = &self.plan.twins;
        let commands = keys.iter().filter_map(|(at, key)| {
            let place = twins[0].entities.iter().position(|held| held == at)?;
            let entities = twins
                .iter()
                .map(|twin| &self.document.entities[twin.entities[place]]);
            let marked = entities.filter(|held| protected::keys(held).contains(key));
            let named: Vec<String> = marked.map(|held| self.named(held.id)).collect();
            Some(format!(
                "`unprotect {map} {} {}`",
                named.join(" "),
                shell_word(key)
            ))
        });
        commands.collect::<Vec<_>>().join(" and ")
    }

    fn named(&self, node: NodeId) -> String {
        let object = self.session.index.view.object_at(node);
        object.map_or_else(
            || "an entity".to_string(),
            |object| self.session.index.shell_descriptor(object).into_owned(),
        )
    }
}
