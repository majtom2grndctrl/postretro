//! What `place` refuses in a prefab: contents whose instances no verb could
//! keep in step.

use std::collections::{BTreeMap, BTreeSet};

use super::content::protected_keys;
use super::name::InstanceName;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::view::ObjectId;

/// The key `place` and `update-prefabs` find a protected entity by.
pub(crate) const LABEL: &str = "label";

/// One thing no prefab may hold, and what takes it away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub(crate) objects: Vec<ObjectId>,
    pub(crate) message: String,
}

/// All that `place` refuses in the prefab file `file`.
pub(crate) fn refused(index: &Index<'_>, file: &str) -> Vec<Refused> {
    refused_within(index, file, &|_| true)
}

/// All that `place` would refuse in a prefab made of group `group` of the map
/// `file`.
pub(crate) fn refused_in(index: &Index<'_>, file: &str, group: usize) -> Vec<Refused> {
    refused_within(index, file, &|object| index.contains(group, object))
}

fn refused_within(
    index: &Index<'_>,
    file: &str,
    within: &dyn Fn(ObjectId) -> bool,
) -> Vec<Refused> {
    let view = &index.view;
    let entities = || (0..view.entities.len()).filter(|&at| within(ObjectId::Entity(at)));
    let file = shell_word(file);
    let named = |object| index.shell_descriptor(object).to_string();
    let mut refused = Vec::new();
    let mut labels: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for at in entities() {
        if let Some(label) = label(index, at) {
            labels.entry(label).or_default().push(at);
        }
    }
    let protects = |at: usize| !protected_keys(view.entity(at)).is_empty();
    for at in entities().filter(|&at| protects(at)) {
        let object = ObjectId::Entity(at);
        let descriptor = named(object);
        let keys = protected_keys(view.entity(at));
        if keys.iter().any(|key| key == LABEL) {
            refused.push(Refused {
                objects: vec![object],
                message: format!(
                    "{descriptor} protects `{LABEL}`, the key that `place` and `update-prefabs` \
                     find it by; `unprotect {file} {descriptor} {LABEL}`"
                ),
            });
        }
        if label(index, at).is_none() {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            refused.push(Refused {
                objects: vec![object],
                message: format!(
                    "{descriptor} protects {}",
                    no_label(&file, &descriptor, &keys)
                ),
            });
        }
    }
    for (label, held) in labels {
        if held.len() > 1 && held.iter().any(|&at| protects(at)) {
            refused.push(shared_label(index, &file, label, &held));
        }
    }
    for (at, group) in view.groups.iter().enumerate() {
        let object = ObjectId::Group(at);
        if InstanceName::read(&group.name).is_some() && within(object) {
            let descriptor = named(object);
            refused.push(Refused {
                objects: vec![object],
                message: format!(
                    "{descriptor} is a prefab instance, and no prefab holds one; `ungroup {file} \
                     {descriptor}` leaves what it holds"
                ),
            });
        }
    }
    let holds = |entities: &[usize]| entities.iter().any(|&at| within(ObjectId::Entity(at)));
    let regions = index.meta.regions.iter();
    for region in regions.filter(|region| region.locked && holds(&region.entities)) {
        refused.push(Refused {
            objects: vec![region.object],
            message: format!(
                "{} is a locked region, which no verb copies; only the author can unlock it",
                named(region.object)
            ),
        });
    }
    refused
}

/// Why an entity can protect no key before it has a label of its own.
pub(crate) struct LabelWanted {
    /// The reason, with the commands that give it one.
    pub(crate) message: String,
    /// The groups to `unlink` before the `set`: linked to one that shares the
    /// label, each would take the new one too.
    pub(crate) unlink: Vec<usize>,
}

/// Why entity `at` of the map `file` cannot protect `keys` before it has a
/// label of its own among the entities `scope`.
pub(crate) fn label_wanted(
    index: &Index<'_>,
    file: &str,
    at: usize,
    keys: &[&str],
    scope: &[usize],
) -> Option<LabelWanted> {
    let file = shell_word(file);
    let Some(own) = label(index, at) else {
        let descriptor = index.shell_descriptor(ObjectId::Entity(at));
        let wanted = no_label(&file, &descriptor, keys);
        return Some(LabelWanted {
            message: format!("{descriptor}: cannot protect {wanted}"),
            unlink: Vec::new(),
        });
    };
    let mut held = scope.to_vec();
    held.retain(|&other| label(index, other) == Some(own));
    (held.len() > 1).then(|| LabelWanted {
        message: shared_label(index, &file, own, &held).message,
        unlink: apart(index, &held),
    })
}

fn no_label(file: &str, descriptor: &str, keys: &[&str]) -> String {
    format!(
        "`{}` with no `{LABEL}`, which `place` and `update-prefabs` find it by; `set {file} \
         {descriptor} {LABEL}=<name>` with a name nothing else in the prefab has",
        keys.join("`, `")
    )
}

/// The label of entity `at`; `None` for a blank one.
fn label<'d>(index: &Index<'d>, at: usize) -> Option<&'d str> {
    let label = index.view.entity(at).property(LABEL)?;
    (!label.trim().is_empty()).then_some(label)
}

fn shared_label(index: &Index<'_>, file: &str, label: &str, held: &[usize]) -> Refused {
    let objects: Vec<_> = held.iter().map(|&at| ObjectId::Entity(at)).collect();
    let named = |object: &ObjectId| index.shell_descriptor(*object).to_string();
    let descriptors: Vec<_> = objects.iter().map(named).collect();
    let groups = apart(index, held).into_iter();
    let groups: Vec<String> = groups.map(|group| named(&ObjectId::Group(group))).collect();
    let first = match groups.is_empty() {
        true => String::new(),
        false => format!("`unlink {file} {}` first, then ", groups.join(" ")),
    };
    Refused {
        message: format!(
            "{} share the `{LABEL}` `{label}`, and a protected entity needs one of its own; \
             {first}`set {file} <one of them> {LABEL}=<name>`",
            descriptors.join(" and ")
        ),
        objects,
    }
}

/// The linked groups to part so that a `set` on one of the entities `held`
/// leaves the others: of those on one link, all but the first.
fn apart(index: &Index<'_>, held: &[usize]) -> Vec<usize> {
    let groups = &index.view.groups;
    let around = held.iter().filter_map(|&at| {
        let mut around = index.view.enclosing_groups(ObjectId::Entity(at));
        around.find(|&group| groups[group].linked)
    });
    let around: BTreeSet<usize> = around.collect();
    let mut links = BTreeSet::new();
    let again = |group: &usize| !links.insert(groups[*group].link_id.as_deref());
    around.into_iter().filter(again).collect()
}
