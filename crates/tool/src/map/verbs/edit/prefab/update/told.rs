//! What an author is told of a unit an update rebuilt: the values it did not
//! keep, those now each instance's to give, the links it cut, and where a
//! copy whose edit it dropped stood and stands.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use postretro_level_compiler::name_scope::authored_group_name;

use super::super::super::Opening;
use super::super::contents::Contents;
use super::attempt::Job;
use crate::map::document::{Entity, NodeId};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{InstanceName, LABEL, State, protected_keys};
use crate::map::query::diff::content::bounds_text;
use crate::map::view::{Bounds, ObjectId, View};

/// Told by node, as a map written since has other descriptors.
#[derive(Default)]
pub(super) struct Told {
    /// What an instance held that it no longer does.
    lost: Vec<Value>,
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
    /// The copies whose faces their format could not state exactly.
    misaligned: Vec<NodeId>,
    /// Each name a group lost, and the one it has now.
    pub(super) names: Vec<(String, Option<String>)>,
    pub(super) cuts: Vec<Cut>,
}

/// A value of a protected key.
struct Value {
    copy: NodeId,
    /// The label its entity is found by, or the class of one with none.
    holder: Result<String, String>,
    key: String,
    value: Option<String>,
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
        told.values(node, &entities(before, old), &entities(after, new));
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
    let sound = job
        .source
        .as_rebuilt(after, &groups, file, &last.definitions)
        .into_iter();
    let loose = now.iter().zip(sound).filter(|(_, sound)| !sound);
    told.misaligned = loose.map(|(&(node, _), _)| node).collect();
    if state == State::Current {
        let restated = now.iter().map(|&(node, _)| node);
        let restated = restated.filter(|node| !told.misaligned.contains(node));
        told.restated = restated.collect();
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

impl Told {
    fn values(&mut self, copy: NodeId, old: &[&Entity], new: &[&Entity]) {
        let of = |held: &[&Entity],
                  other: &[&Entity],
                  kept: &dyn Fn(&Entity, &Entity, &str) -> bool| {
            let mut values = Vec::new();
            for entity in held {
                let own = label(entity);
                let twin = own.and_then(|own| other.iter().find(|other| label(other) == Some(own)));
                for key in protected_keys(entity) {
                    if twin.is_some_and(|twin| kept(entity, twin, &key)) {
                        continue;
                    }
                    values.push(Value {
                        copy,
                        holder: match own {
                            Some(label) => Ok(label.to_string()),
                            None => Err(entity.classname().to_string()),
                        },
                        value: entity.property(&key).map(str::to_string),
                        key,
                    });
                }
            }
            values
        };
        self.lost.extend(of(old, new, &|old, new, key| {
            old.property(key) == new.property(key)
        }));
        self.gained.extend(of(new, old, &|_, old, key| {
            protected_keys(old).iter().any(|held| held == key)
        }));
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
        for value in &self.lost {
            let copy = shell(value.copy);
            let given = value.value.as_deref().unwrap_or("<none>");
            notes.push(match &value.holder {
                Ok(label) => format!(
                    "{copy}: its own `{label}.{}={given}` was not kept: the prefab {protects} \
                     that key on an entity of that label",
                    value.key
                ),
                Err(class) => format!(
                    "{copy}: its own `{}={given}` was not kept: the `{class}` that held it has \
                     no `{LABEL}` to be found by",
                    value.key
                ),
            });
        }
        for value in &self.gained {
            let Ok(label) = &value.holder else {
                continue;
            };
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
        for &node in &self.misaligned {
            notes.push(format!(
                "{} loses a texture alignment that a Standard map cannot state off the quarter \
                 turns, so it may read as edited once the prefab changes",
                shell(node)
            ));
        }
        notes
    }
}
