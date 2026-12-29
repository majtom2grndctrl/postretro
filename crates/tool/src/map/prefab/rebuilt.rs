//! An instance as `update-prefabs` would leave it, for what its protected
//! values then do to be read before anything is written.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;

use super::values::{Comparison, Held, Labelled, Value, read_keys};
use crate::map::document::{Document, Entity, NodeId};
use crate::map::fgd::Definitions;
use crate::map::references::{References, members};
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY};
use crate::map::view::{Container, View};

/// A map with one instance holding what its prefab holds now, and values of
/// its own that differ from the prefab's. Only what a lookup reads is so:
/// nothing stands where a rebuild would put it.
pub(crate) struct Rebuilt {
    pub(crate) document: Document,
    /// An entity the instance keeps a value for has the node it has in the
    /// map, so a mend found here names what to set there.
    pub(crate) held: Held,
}

impl Rebuilt {
    /// Group `group` of `view` rebuilt from `prefab`. A key keeps its value
    /// where the prefab still protects it on an entity of the same label.
    pub(crate) fn of(view: &View<'_>, group: usize, prefab: &View<'_>) -> Self {
        let mut document = view.document.clone();
        let marker = &view.document.entities[view.groups[group].source];
        let (id, marker) = (view.groups[group].id, marker.id);
        let gone = members(&document, &[marker]).remove(0);
        let labelled = Labelled::of(prefab);
        let mut kept: HashMap<NodeId, &Entity> = HashMap::new();
        for entity in &view.document.entities {
            if gone.contains(&entity.id)
                && !read_keys(entity).is_empty()
                && let Some(own) = labelled.get(entity)
            {
                kept.insert(own.id, entity);
            }
        }
        document.entities.retain(|held| !gone.contains(&held.id));

        let first = view.groups.iter().map(|group| group.id).max();
        let first = first.unwrap_or_default() + 1;
        let inner = |group: usize| first + group as u64;
        let parent = |container: Container| match container {
            Container::Group(group) => inner(group),
            Container::Layer(_) => id,
        };
        let mut values = Vec::new();
        for held in &prefab.entities {
            let source = &prefab.document.entities[held.source];
            let mut entity = document.copy_entity(source);
            contain(&mut entity, parent(held.container));
            if let Some(kept) = kept.get(&source.id) {
                entity.id = kept.id;
                values.extend(keep(&mut entity, kept));
            }
            document.entities.push(entity);
        }
        for (at, group) in prefab.groups.iter().enumerate() {
            let source = &prefab.document.entities[group.source];
            let mut entity = document.copy_entity(source);
            contain(&mut entity, parent(group.parent));
            entity.edit().set_property(ID_KEY, &inner(at).to_string());
            // The link a rebuild gives it is its own.
            entity.edit().remove_property(LINK_KEY);
            document.entities.push(entity);
        }
        Self {
            document,
            held: Held { marker, values },
        }
    }

    /// The rebuilt instance beside one with the prefab's own values, as
    /// [`Comparison::of`].
    pub(crate) fn compared<'c>(&'c self, definitions: &'c Definitions) -> Option<Comparison<'c>> {
        let now = References::of(&self.document, definitions);
        let instances = std::slice::from_ref(&self.held);
        Comparison::of(&self.document, &now, instances, definitions, &|_| false)
    }
}

fn contain(entity: &mut Entity, parent: u64) {
    entity.edit().remove_property(LAYER_KEY);
    entity.edit().set_property(GROUP_KEY, &parent.to_string());
}

/// Give `entity`, as the prefab holds it, the values `kept` protects too.
fn keep(entity: &mut Entity, kept: &Entity) -> Vec<Value> {
    let mut keys = read_keys(entity);
    keys.retain(|key| read_keys(kept).contains(key));
    let mut values = Vec::new();
    for key in keys {
        let held = kept.property(&key).map(str::to_string);
        let other = match &held {
            Some(held) => entity.edit().set_property(&key, held),
            None => entity.edit().remove_property(&key),
        };
        if held != other {
            values.push(Value {
                entity: kept.id,
                key,
                held,
                other,
            });
        }
    }
    values
}
