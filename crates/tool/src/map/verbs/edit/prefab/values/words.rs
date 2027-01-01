//! What a run is told of the protected values it gave: the references they
//! change, and the commands that leave each reaching what it did.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;
use std::path::Path;

use glam::DVec3;

use super::super::super::redirects::listed;
use super::super::steps::{Steps, address};
use super::{Given, Prefab, Run};
use crate::map::document::NodeId;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::merge_brushes::linked::{Motion, parse_placement};
use crate::map::prefab::{
    Changed, Cut, LABEL, Library, Mend, Reason, State, Value, instance_links_with, mends,
};
use crate::map::references::{Reach, Reads};
use crate::map::style;
use crate::map::view::ObjectId;

/// What stands for a name the run has not said.
const A_TAG: &str = "<tag>";

/// The label the steps before give an entity of the map.
type Renamed = HashMap<NodeId, String>;

pub(super) struct Words<'w> {
    run: &'w Run<'w>,
    given: &'w Given<'w>,
    prefab: Option<&'w Prefab<'w>>,
}

impl<'w> Words<'w> {
    pub(super) fn new(
        run: &'w Run<'w>,
        given: &'w Given<'w>,
        prefab: Option<&'w Prefab<'w>>,
    ) -> Self {
        Self { run, given, prefab }
    }

    /// A refusal for each set of values that changes references together.
    pub(super) fn refusals(&self, cuts: &[Cut<'_>]) -> Vec<String> {
        let mut sets: Vec<(&[&Value], Vec<&Changed>)> = Vec::new();
        for Cut { changed, causes } in cuts {
            match sets.iter_mut().find(|(held, _)| *held == &causes[..]) {
                Some((_, together)) => together.push(changed),
                None => sets.push((causes, vec![changed])),
            }
        }
        let sets = sets.into_iter();
        sets.map(|(causes, changed)| self.refusal(cuts, causes, &changed).to_string())
            .collect()
    }

    fn refusal(&self, cuts: &[Cut<'_>], causes: &[&Value], changed: &[&Changed]) -> Reason {
        let instance = self.instance();
        let values: Vec<String> = causes.iter().map(|value| self.value(value)).collect();
        let values = values.join(" and ");
        let clauses: Vec<String> = changed.iter().map(|held| self.clause(held)).collect();
        let cuts_said = clauses.join("; ");
        let document = self.run.after.view.document;
        if changed.iter().any(|held| held.is_pools(document)) {
            return Reason::CutsPool {
                instance,
                values,
                cuts: cuts_said,
                both: self.both(causes, changed),
            };
        }
        let mut mends = mends(cuts);
        mends.retain(|mend| {
            let mut causes = causes.iter();
            causes.any(|value| (value.entity, &value.key) == (mend.entity, &mend.key))
        });
        let keep = self.keep(&mends);
        let renamed = |value: &&Value| changed.iter().any(|held| held.restated(value).is_some());
        let named = |held: &&Changed| causes.iter().any(|value| held.restated(value).is_some());
        if causes.iter().all(renamed) && changed.iter().all(named) {
            Reason::CutsReference {
                instance,
                values,
                cuts: cuts_said,
                keep,
                both: self.both(causes, changed),
            }
        } else {
            Reason::TurnsReference {
                instance,
                values,
                cuts: cuts_said,
                keep,
            }
        }
    }

    /// The warning on a reference whose own key is the instance's to give.
    pub(super) fn to_give(&self, changed: &Changed) -> String {
        let id = &changed.id;
        let from = self.written(id.from);
        let lost = listed(&changed.lost, |node| self.written(node));
        let map = self.map();
        let mut values = self.given.run.values.iter();
        let give = match values.find_map(|value| changed.restated(value)) {
            Some(name) => {
                let value = self.restated(changed, name);
                let word = format!("{}={value}", id.key);
                format!("`set {map} {from} {}`", shell_word(&word))
            }
            None => format!("`set {map} {from} {}=<name>`", id.key),
        };
        format!(
            "warning: {from}: {} = {} no longer reaches {lost}, and `{}` is a key this instance \
             gives a value of its own: {give} names what it should reach",
            id.key, id.token, id.key
        )
    }

    /// The warning on references that an update of the instance will bring
    /// back.
    pub(super) fn until_rebuilt(&self, cuts: &[Cut<'_>]) -> String {
        let clauses: Vec<String> = cuts
            .iter()
            .map(|cut| {
                let changed = cut.changed;
                let lost = listed(&changed.lost, |node| self.written(node));
                format!(
                    "{} no longer reaches {lost}",
                    self.reference(changed, &|node| self.written(node))
                )
            })
            .collect();
        let (map, prefab) = (self.map(), &self.given.prefab);
        let update = match self.state() {
            State::Edited => format!(
                "`check {map}` says how to keep the edits in this instance, which `update-prefabs \
                 {prefab} {map} --overwrite` drops as it rebuilds it"
            ),
            _ => format!("`update-prefabs {prefab} {map}` rebuilds it"),
        };
        format!(
            "warning: {} until {} is rebuilt: prefab `{prefab}` has changed since it was made, and \
             every reference inside then reaches what it does there. {update}",
            clauses.join("; "),
            self.after(ObjectId::Group(self.given.group))
        )
    }

    /// The instance, as the reader of a refusal finds it.
    fn instance(&self) -> String {
        if !self.given.placed {
            return self.read(self.given.marker);
        }
        let at = self.frame().map_or(DVec3::ZERO, |frame| frame.translation);
        let at = at.to_array().map(style::number).join(" ");
        format!("the new instance of `{}` at {at}", self.given.prefab)
    }

    /// A value the instance cannot hold.
    fn value(&self, value: &Value) -> String {
        let key = &value.key;
        match (&value.held, self.given.placed) {
            (Some(held), true) => {
                let name = self.parameter(value.entity, key, &Renamed::new());
                let word = format!("{name}={held}");
                format!("`{}`", shell_word(&word))
            }
            (Some(held), false) => format!("{key} = {held} on {}", self.read(value.entity)),
            (None, _) => format!("no `{key}` on {}", self.read(value.entity)),
        }
    }

    /// A reference the values change, and how.
    fn clause(&self, changed: &Changed) -> String {
        let named = |node: NodeId| self.read(node);
        let reference = self.reference(changed, &named);
        // An entity of the prefab's and one of the map's can have one address.
        let found = match &changed.finds {
            Reach::Several(found) | Reach::All(found) => found.as_slice(),
            finds => finds.targets(),
        };
        let own = |&node: &NodeId| self.counterpart(node).is_some();
        let two = self.given.placed && !found.iter().all(own);
        let named = |node: NodeId| match (two, own(&node)) {
            (false, _) => self.read(node),
            (_, true) => format!("{} of prefab `{}`", self.read(node), self.given.prefab),
            (_, false) => format!("{} of {}", self.read(node), self.map()),
        };
        let list = |nodes: &[NodeId]| listed(nodes, named);
        let (lost, gained) = (&changed.lost, &changed.gained);
        let how = match &changed.finds {
            Reach::Several(found) if !lost.is_empty() && !changed.reads.names_seam() => format!(
                "would find {} equally close, and so reach none of them",
                list(found)
            ),
            Reach::One(found) if !lost.is_empty() => {
                format!("would reach {}, not {}", named(*found), list(lost))
            }
            _ if gained.is_empty() => format!("would no longer reach {}", list(lost)),
            _ if !lost.is_empty() => format!("would reach {}, not {}", list(gained), list(lost)),
            _ if changed.reads.names_one() || changed.anew => {
                let gained = list(gained);
                format!("would reach {gained}, which it does not with the prefab's own value")
            }
            _ => format!("would reach {} too", list(gained)),
        };
        format!("{reference} {how}")
    }

    fn reference(&self, changed: &Changed, named: &dyn Fn(NodeId) -> String) -> String {
        let id = &changed.id;
        let from = named(id.from);
        if id.token.is_empty() {
            return format!("{from}, which rides the one mover of its group,");
        }
        let node = id.mover.map_or_else(String::new, |mover| {
            format!(", a node of {},", named(mover))
        });
        format!("{from}: {} = {}{node}", id.key, id.token)
    }

    /// The values that change no reference, and how to give them.
    fn keep(&self, mends: &[Mend]) -> String {
        if self.given.placed {
            let prefab = self.prefab.map(|prefab| &prefab.labelled);
            let own = |mend: &Mend| {
                let entity = self.run.after.view.document;
                let entity = &entity.entities[entity.entity_position(mend.entity)?];
                prefab?.get(entity)?.property(&mend.key)
            };
            let given = mends.iter().map(|mend| {
                let name = self.parameter(mend.entity, &mend.key, &Renamed::new());
                match &mend.value {
                    Some(value) if own(mend) != Some(value) => {
                        format!("give `{}`", shell_word(&format!("{name}={value}")))
                    }
                    _ => format!("leave `{}` out", shell_word(&name)),
                }
            });
            return given.collect::<Vec<_>>().join(" and ");
        }
        let sets = mends.iter().map(|mend| self.set(mend, &Renamed::new()));
        let sets: Vec<String> = sets.collect();
        format!("{} keeps what it reaches", sets.join(" and "))
    }

    /// The `set` or `unset` that gives a key its value.
    fn set(&self, Mend { entity, key, value }: &Mend, renamed: &Renamed) -> String {
        let named = match (self.site(*entity), renamed.get(entity)) {
            ((index, Some(ObjectId::Entity(at))), Some(label)) => address(index, at, Some(label)),
            _ => self.read(*entity),
        };
        let map = self.map();
        match value {
            Some(value) => format!(
                "`set {map} {named} {}`",
                shell_word(&format!("{key}={value}"))
            ),
            None => format!("`unset {map} {named} {}`", shell_word(key)),
        }
    }

    /// The steps that protect the keys of `changed` too and give each side
    /// the new name.
    fn both(&self, causes: &[&Value], changed: &[&Changed]) -> String {
        let mut given: Vec<Mend> = causes
            .iter()
            .map(|value| Mend {
                entity: value.entity,
                key: value.key.clone(),
                value: Some(value.held.clone().unwrap_or_else(|| A_TAG.to_string())),
            })
            .collect();
        let mut steps = Steps::new(&self.run.first.definitions);
        // An instance takes the label its prefab's entity is given.
        let mut renamed = Renamed::new();
        let in_prefab = self.given.placed || self.state() != State::Edited;
        for changed in changed {
            let id = &changed.id;
            let name = causes.iter().find_map(|value| changed.restated(value));
            let name = name.unwrap_or(A_TAG);
            let known = given
                .iter()
                .any(|held| (held.entity, &held.key) == (id.from, &id.key));
            if known {
                continue;
            }
            let prefab = self.prefab.filter(|_| in_prefab);
            let counterpart = prefab.and_then(|prefab| Some((prefab, self.counterpart(id.from)?)));
            let label = match counterpart {
                Some((prefab, at)) => {
                    let path = self.library().shown(&self.given.prefab);
                    steps.protect(&prefab.index, &path, at, &id.key)
                }
                None => {
                    let file = self.run.first.input.typed.as_str();
                    match self.site(id.from) {
                        (index, Some(ObjectId::Entity(at))) => {
                            steps.protect(index, file, at, &id.key)
                        }
                        _ => None,
                    }
                }
            };
            renamed.extend(label.map(|label| (id.from, label)));
            given.push(Mend {
                entity: id.from,
                key: id.key.clone(),
                value: Some(self.restated(changed, name)),
            });
        }
        if self.given.placed {
            let given = given.iter().map(|held| {
                let name = self.parameter(held.entity, &held.key, &renamed);
                let value = held.value.as_deref().unwrap_or_default();
                format!("`{}`", shell_word(&format!("{name}={value}")))
            });
            let given: Vec<String> = given.collect();
            return format!(
                "{}, then `place` it with {}",
                steps.text(),
                given.join(" and ")
            );
        }
        if in_prefab && self.prefab.is_some() {
            let prefab = &self.given.prefab;
            steps.push(format!("`update-prefabs {prefab} {}`", self.map()));
        }
        let sets: Vec<String> = given.iter().map(|held| self.set(held, &renamed)).collect();
        format!("{}, then {}", steps.text(), sets.join(" and "))
    }

    /// The value of the key of `changed` that looks for `name` in place of
    /// what it did.
    fn restated(&self, changed: &Changed, name: &str) -> String {
        if changed.reads != Reads::Ghosted {
            return name.to_string();
        }
        let document = self.run.after.view.document;
        let at = document.entity_position(changed.id.from);
        let value = at.and_then(|at| document.entities[at].property(&changed.id.key));
        let tags = value.unwrap_or_default().split_whitespace();
        let tags = tags.map(|tag| if tag == changed.id.token { name } else { tag });
        tags.collect::<Vec<_>>().join(" ")
    }

    /// How `place` takes `key` of `entity`: by its label, which the steps
    /// before give one with none.
    fn parameter(&self, entity: NodeId, key: &str, renamed: &Renamed) -> String {
        if let Some(label) = renamed.get(&entity) {
            return format!("{label}.{key}");
        }
        let document = self.run.after.view.document;
        let at = document.entity_position(entity);
        let label = at.and_then(|at| document.entities[at].property(LABEL));
        let label = label.filter(|label| !label.trim().is_empty());
        format!("{}.{key}", label.unwrap_or("<name>"))
    }

    /// `node` by its address before the run, since a refusal writes nothing;
    /// for one the run placed, in the prefab's file.
    fn read(&self, node: NodeId) -> String {
        let own = self
            .given
            .placed
            .then(|| self.prefab.zip(self.counterpart(node)));
        if let Some((prefab, at)) = own.flatten() {
            let object = ObjectId::Entity(at);
            return prefab.index.shell_descriptor(object).into_owned();
        }
        let (index, object) = self.site(node);
        object.map_or_else(
            || "an entity".to_string(),
            |object| index.shell_descriptor(object).into_owned(),
        )
    }

    /// `node` as the map the run writes addresses it.
    fn written(&self, node: NodeId) -> String {
        let object = self.run.after.view.object_at(node);
        object.map_or_else(|| "an entity".to_string(), |object| self.after(object))
    }

    fn after(&self, object: ObjectId) -> String {
        self.run.after.shell_descriptor(object).into_owned()
    }

    /// Where the reader finds `node`: in the map as read, or where the run
    /// made it, in the last.
    fn site(&self, node: NodeId) -> (&'w Index<'w>, Option<ObjectId>) {
        let before = self.run.before;
        match before.view.object_at(node) {
            Some(object) => (before, Some(object)),
            None => (self.run.after, self.run.after.view.object_at(node)),
        }
    }

    /// The entity of the prefab that `node`, one of the instance's, is a
    /// copy of: of those of its class and label, the nearest in the
    /// prefab's frame.
    pub(super) fn counterpart(&self, node: NodeId) -> Option<usize> {
        let prefab = &self.prefab?.index.view;
        let after = self.run.after;
        let object @ ObjectId::Entity(at) = after.view.object_at(node)? else {
            return None;
        };
        if !after.contains(self.given.group, object) {
            return None;
        }
        let entity = after.view.entity(at);
        let back = self.frame()?.inverse();
        let place = back.point(after.view.entities[at].bounds.center());
        let apart = |at: usize| prefab.entities[at].bounds.center().distance(place);
        (0..prefab.entities.len())
            .filter(|&own| {
                let own = prefab.entity(own);
                own.classname() == entity.classname()
                    && own.property(LABEL) == entity.property(LABEL)
            })
            .min_by(|&one, &other| apart(one).total_cmp(&apart(other)))
    }

    /// The prefab's frame onto the map.
    fn frame(&self) -> Option<Motion> {
        let view = &self.run.after.view;
        let marker = &view.document.entities[view.groups[self.given.group].source];
        match marker.property("_tb_transformation") {
            Some(text) => Motion::placed(&parse_placement(text)?),
            None => Some(Motion::shift(DVec3::ZERO)),
        }
    }

    fn state(&self) -> State {
        let group = self.given.group;
        let path = Path::new(self.run.first.input.typed.as_str());
        let links = instance_links_with(self.run.after, path, &self.run.first.definitions, &|at| {
            at == group
        });
        let state = links.first().map(|link| link.state);
        state.unwrap_or(State::NoUsablePrefab)
    }

    fn map(&self) -> String {
        shell_word(&self.run.first.input.typed).into_owned()
    }

    fn library(&self) -> Library {
        Library::of_map(Path::new(self.run.first.input.typed.as_str()))
    }
}
