//! What an author is told of a unit an update rebuilt: the values it did not
//! keep, those now each instance's to give, the links it cut, and where a
//! copy whose edit it dropped stood and stands.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use postretro_level_compiler::name_scope::authored_group_name;

use super::super::super::Opening;
use super::super::contents::Contents;
use super::super::instance::Keeps;
use super::attempt::Job;
use crate::map::dialect::Dialect;
use crate::map::document::{Entity, NodeId};
use crate::map::edit::facing::{is_facing_key, rounds_to};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{Fit, InstanceName, LABEL, State, protected_keys};
use crate::map::query::diff::content::bounds_text;
use crate::map::view::reading::parse_origin;
use crate::map::view::{Bounds, ObjectId, View};

/// Told by node, as a map written since has other descriptors.
#[derive(Default)]
pub(super) struct Told {
    /// What an instance held that it no longer does.
    lost: Vec<Lost>,
    /// What the prefab protects that the instance did not.
    gained: Vec<Value>,
    /// Whether what an instance lost was the prefab's to protect until now.
    was_protected: bool,
    /// Each instance inside a copy that went with what it was rebuilt from,
    /// and the prefab it is of.
    dropped: Vec<(NodeId, NodeId, String)>,
    /// The copies that hold what they did, their faces stated anew.
    restated: Vec<NodeId>,
    /// Each copy whose edit was dropped, with its bounds before and after.
    moved: Vec<(NodeId, Option<Bounds>, Option<Bounds>)>,
    /// What each copy lacks of holding all its prefab does.
    fits: Vec<(NodeId, Fit)>,
    /// Each name a group lost, and the one it has now.
    pub(super) names: Vec<(String, Option<String>)>,
    pub(super) cuts: Vec<Cut>,
}

/// A key the prefab protects that its instance did not.
struct Value {
    copy: NodeId,
    label: String,
    key: String,
    /// What the instance holds for it now.
    value: Option<String>,
}

/// Each key an entity held, or lacked, with its value.
type Values = Vec<(String, Option<String>)>;

/// Values one entity of an instance held, lost for one reason.
struct Lost {
    copy: NodeId,
    /// The label its entity had, or the class of one with none.
    holder: Result<String, String>,
    values: Values,
    why: Why,
}

#[derive(Clone, Copy, PartialEq)]
enum Why {
    /// The prefab does not protect the key.
    Unprotected,
    /// The instance did not, and this tool made it.
    Unmarked,
    /// The prefab gives another label to what stands there.
    OtherLabel,
    /// The prefab holds nothing like the entity.
    Gone,
}

/// A link id the update took from groups inside a unit's copies.
pub(super) struct Cut {
    pub(super) link: String,
    pub(super) inside: Vec<NodeId>,
    /// Whether it tied them to a group outside every copy.
    pub(super) outside: bool,
}

/// What rebuilding the copies `nodes` for `job` changed between `before` and
/// `after`, the map `last` holds.
pub(super) fn of(
    before: &View<'_>,
    after: &View<'_>,
    nodes: &[NodeId],
    job: &Job<'_>,
    last: &Opening,
) -> Told {
    let state = job.unit.state();
    let mut told = Told {
        // One held what its version did, that version's protected keys too.
        was_protected: state == State::Outdated,
        ..Told::default()
    };
    let group = |view: &View<'_>, node: NodeId| match view.object_at(node) {
        Some(ObjectId::Group(group)) => Some(group),
        _ => None,
    };
    let mut now = Vec::new();
    for &node in nodes {
        let (Some(old), Some(new)) = (group(before, node), group(after, node)) else {
            continue;
        };
        now.push((node, new));
        let held = (&entities(before, old)[..], &entities(after, new)[..]);
        told.lost(node, held, state == State::Edited);
        told.gained(node, held, Keeps::of(&before.groups[old].name));
        told.names(before, old, after);
        told.dropped(node, before, old, after);
        if state == State::Edited {
            let bounds = |view: &View<'_>, group: usize| view.groups[group].bounds;
            told.moved
                .push((node, bounds(before, old), bounds(after, new)));
        }
    }
    let file = Path::new(&last.input.typed);
    let groups: Vec<usize> = now.iter().map(|&(_, group)| group).collect();
    let source = job.source;
    let fits = source.as_rebuilt(after, &groups, file, &last.definitions);
    told.fits = now.iter().map(|&(node, _)| node).zip(fits).collect();
    if state == State::Current {
        let sound = told.fits.iter().filter(|(_, fit)| fit.sound);
        told.restated = sound.map(|&(node, _)| node).collect();
    }
    told
}

fn entities<'d>(view: &View<'d>, group: usize) -> Vec<&'d Entity> {
    let contents = Contents {
        view,
        group: Some(group),
    };
    contents.entities().map(|at| view.entity(at)).collect()
}

fn label(entity: &Entity) -> Option<&str> {
    let label = entity.property(LABEL)?;
    (!label.trim().is_empty()).then_some(label)
}

/// Whether `now` is `was`, but for what a turn rounds or `origin` is saved by.
fn is_kept(key: &str, was: Option<&str>, now: Option<&str>) -> bool {
    const ORIGIN: f64 = 0.05;
    let (Some(was), Some(now)) = (was, now) else {
        return was == now;
    };
    let near = || parse_origin(Some(was)).abs_diff_eq(parse_origin(Some(now)), ORIGIN);
    was == now || is_facing_key(key) && rounds_to(now, was) || key == "origin" && near()
}

impl Told {
    /// What each entity of `old` held and its counterpart in `new` does not:
    /// a rebuild leaves each the node it was. Of an instance that was not
    /// edited only its protected values were its own.
    fn lost(&mut self, copy: NodeId, (old, new): (&[&Entity], &[&Entity]), edited: bool) {
        for entity in old {
            let now = new.iter().find(|now| now.id == entity.id);
            let own = protected_keys(entity);
            let mut keys = own.clone();
            if edited {
                let held = entity.properties.iter().map(|(key, _)| key);
                let held = held.filter(|key| !key.starts_with("_tb_") && *key != "classname");
                keys.extend(held.filter(|key| !own.contains(key)).cloned());
            }
            let protects = now.map(|now| protected_keys(now)).unwrap_or_default();
            let mut by_why: Vec<(Why, Values)> = Vec::new();
            for key in keys {
                let value = entity.property(&key);
                if now.is_some_and(|now| is_kept(&key, value, now.property(&key))) {
                    continue;
                }
                let why = match now {
                    None => Why::Gone,
                    Some(_) if !protects.contains(&key) => Why::Unprotected,
                    Some(now) if label(entity).is_some() && label(entity) != label(now) => {
                        Why::OtherLabel
                    }
                    Some(_) => Why::Unmarked,
                };
                let value = (key, value.map(str::to_string));
                match by_why.iter_mut().find(|(held, _)| *held == why) {
                    Some((_, values)) => values.push(value),
                    None => by_why.push((why, vec![value])),
                }
            }
            self.lost.extend(by_why.into_iter().map(|(why, values)| {
                Lost {
                    copy,
                    holder: label(entity)
                        .map(str::to_string)
                        .ok_or_else(|| entity.classname().to_string()),
                    values,
                    why,
                }
            }));
        }
    }

    /// What the prefab protects on an entity that its instance, of which an
    /// update `keeps` so much, did not. A value it kept is no news.
    fn gained(&mut self, copy: NodeId, (old, new): (&[&Entity], &[&Entity]), keeps: Keeps) {
        for entity in new {
            let Some(label) = label(entity) else {
                continue;
            };
            let was = old.iter().find(|was| was.id == entity.id);
            let own = was.map(|was| protected_keys(was)).unwrap_or_default();
            for key in protected_keys(entity) {
                let value = entity.property(&key);
                let kept = was.is_some_and(|was| was.property(&key) == value);
                if own.contains(&key) || keeps == Keeps::Every && kept {
                    continue;
                }
                self.gained.push(Value {
                    copy,
                    label: label.to_string(),
                    value: value.map(str::to_string),
                    key,
                });
            }
        }
    }

    /// The names scripts could find in the copy `old` and cannot now.
    fn names(&mut self, before: &View<'_>, old: usize, after: &View<'_>) {
        let contents = Contents {
            view: before,
            group: Some(old),
        };
        for group in std::iter::once(old).chain(contents.groups()) {
            let held = &before.groups[group];
            let node = before.document.entities[held.source].id;
            let now = match after.object_at(node) {
                Some(ObjectId::Group(now)) => authored_group_name(&after.groups[now].name),
                _ => None,
            };
            let was = authored_group_name(&held.name);
            if let Some(was) = was.filter(|was| Some(was) != now.as_ref())
                && !self.names.iter().any(|(held, _)| *held == was)
            {
                self.names.push((was, now));
            }
        }
    }

    /// The instances in the copy `old` that `after` holds none of.
    fn dropped(&mut self, copy: NodeId, before: &View<'_>, old: usize, after: &View<'_>) {
        let contents = Contents {
            view: before,
            group: Some(old),
        };
        for group in contents.groups() {
            let held = &before.groups[group];
            let node = before.document.entities[held.source].id;
            if let Some(name) = InstanceName::read(&held.name)
                && after.object_at(node).is_none()
            {
                self.dropped.push((copy, node, name.prefab));
            }
        }
    }

    /// Each thing to tell, as the map `file` that `index` reads names it, and
    /// `was`, the map the run read, names what is gone.
    pub(super) fn notes(&self, index: &Index<'_>, was: &Index<'_>, file: &str) -> Vec<String> {
        let named = |node: NodeId| {
            let object = index.view.object_at(node);
            object.map(|object| index.descriptor(object))
        };
        let shell = |node: NodeId| shell_word(named(node).unwrap_or("the instance")).into_owned();
        let mut notes = Vec::new();
        for (copy, node, prefab) in &self.dropped {
            let inner = was.view.object_at(*node);
            let inner = inner.map_or(String::new(), |inner| {
                format!("{}, ", was.shell_descriptor(inner))
            });
            notes.push(format!(
                "{} was rebuilt without {inner}an instance of `{prefab}`, which its own prefab does \
                 not hold",
                shell(*copy)
            ));
        }
        for &copy in &self.restated {
            notes.push(format!(
                "{} holds what it did; its faces are stated by the prefab's own points now, or it \
                 would read as edited once the prefab changes",
                shell(copy)
            ));
        }
        let protects = match self.was_protected {
            true => "no longer protects",
            false => "does not protect",
        };
        for lost in &self.lost {
            let told = |(key, value): &(String, Option<String>)| {
                let given = value.as_deref().unwrap_or("<none>");
                match &lost.holder {
                    Ok(label) => format!("`{label}.{key}={given}`"),
                    Err(_) => format!("`{key}={given}`"),
                }
            };
            let values: Vec<String> = lost.values.iter().map(told).collect();
            let of = match &lost.holder {
                Ok(_) => String::new(),
                Err(class) => format!(", of a `{class}` with no label,"),
            };
            let (was, that) = match lost.values.len() {
                1 => ("was", "that key"),
                _ => ("were", "those keys"),
            };
            let why = match lost.why {
                Why::Unprotected => format!("the prefab {protects} {that} there"),
                Why::Unmarked => {
                    format!("the instance did not protect {that}, so the prefab's value stands")
                }
                Why::OtherLabel => "the prefab has nothing of that label".to_string(),
                Why::Gone => "the prefab has nothing there to hold it".to_string(),
            };
            notes.push(format!(
                "{}: its own {}{of} {was} not kept: {why}",
                shell(lost.copy),
                values.join(", ")
            ));
        }
        for value in &self.gained {
            let label = &value.label;
            let copy = named(value.copy).unwrap_or_default();
            let held = value.value.as_deref();
            let holds = held.map_or("holds none, as the prefab does".to_string(), |held| {
                format!("holds the prefab's {held}")
            });
            notes.push(format!(
                "{}: `{label}.{key}` is the instance's own to give now, and {holds}; `set {} {} \
                 {key}=<value>` gives it another",
                shell(value.copy),
                shell_word(file),
                shell_word(&format!("{copy}/label:{label}")),
                key = value.key,
            ));
        }
        for cut in &self.cuts {
            let groups: Vec<String> = cut
                .inside
                .iter()
                .filter_map(|&node| Some(shell_word(named(node)?).into_owned()))
                .collect();
            let link = &cut.link;
            let groups = groups.join(" and ");
            notes.push(match cut.outside {
                true => format!(
                    "`link:{link}` was cut at {groups}, which no longer follow the groups \
                     outside: a group inside an instance follows only its counterparts in the \
                     instance's own copies"
                ),
                false => format!(
                    "`link:{link}` was cut: it tied {groups} to each other, and a group inside \
                     an instance follows only its counterparts in the instance's own copies"
                ),
            });
        }
        let text = |bounds: &Option<Bounds>| {
            let bounds = bounds.as_ref();
            bounds.map_or("nothing".to_string(), bounds_text)
        };
        for (node, was, now) in &self.moved {
            let (was, now) = (text(was), text(now));
            notes.push(match was == now {
                true => format!("{} spans {now}, as before", shell(*node)),
                false => format!("{} spanned {was} and now spans {now}", shell(*node)),
            });
        }
        let dialect = Dialect::of(index.view.document).ok();
        for (node, fit) in &self.fits {
            notes.extend(fit.notes(&shell(*node), dialect, &shell));
        }
        notes
    }
}
