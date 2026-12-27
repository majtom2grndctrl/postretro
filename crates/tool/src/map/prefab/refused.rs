//! What `place` refuses in a prefab: contents whose instances no verb could
//! keep in step.

use std::collections::BTreeMap;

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
    let view = &index.view;
    let file = shell_word(file);
    let named = |object| index.shell_descriptor(object).to_string();
    let mut refused = Vec::new();
    let mut labels: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for at in 0..view.entities.len() {
        if let Some(label) = label(index, at) {
            labels.entry(label).or_default().push(at);
        }
    }
    let protects = |at: usize| !protected_keys(view.entity(at)).is_empty();
    for at in (0..view.entities.len()).filter(|&at| protects(at)) {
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
        if InstanceName::read(&group.name).is_some() {
            let object = ObjectId::Group(at);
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
    for region in index.meta.regions.iter().filter(|region| region.locked) {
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

/// Why entity `at` of the map `file` cannot protect `keys` before it has a
/// label of its own among the entities `scope`, and the `set` that gives it.
pub(crate) fn label_wanted(
    index: &Index<'_>,
    file: &str,
    at: usize,
    keys: &[&str],
    scope: &[usize],
) -> Option<String> {
    let file = shell_word(file);
    let Some(own) = label(index, at) else {
        let descriptor = index.shell_descriptor(ObjectId::Entity(at));
        let wanted = no_label(&file, &descriptor, keys);
        return Some(format!("{descriptor}: cannot protect {wanted}"));
    };
    let mut held = scope.to_vec();
    held.retain(|&other| label(index, other) == Some(own));
    (held.len() > 1).then(|| shared_label(index, &file, own, &held).message)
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
    // A `set` in one linked group reaches the others.
    let groups = objects
        .iter()
        .filter_map(|&object| {
            let mut around = index.view.enclosing_groups(object);
            around.find(|&group| index.view.groups[group].linked)
        })
        .collect::<std::collections::BTreeSet<_>>();
    let first = if groups.len() > 1 {
        let all_but_one = groups.iter().skip(1);
        let groups: Vec<_> = all_but_one
            .map(|&group| named(&ObjectId::Group(group)))
            .collect();
        format!("`unlink {file} {}` first, then ", groups.join(" "))
    } else {
        String::new()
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
