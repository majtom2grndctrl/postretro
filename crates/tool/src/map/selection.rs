//! Which entities a brush edit may touch, and which of them are TrenchBroom
//! linked-group instances that must change together.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::{BTreeMap, HashMap, HashSet};

use super::document::{Document, Entity};

/// How a brush edit treats one entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Static world brushwork with no link: worldspawn, or a `func_group`
    /// outside every linked group.
    World,
    /// A `func_group` inside one linked group; the index names its
    /// [`LinkSet`].
    Linked(usize),
    /// A `func_group` whose links cannot be kept consistent: inside nested
    /// linked groups, or under a group id the file does not resolve to one
    /// group. Never edited.
    Tangled,
    /// Any other entity. Its brushes carry per-brush meaning (fluid, fog,
    /// trigger and mover volumes) and are never edited.
    Other,
}

/// Every instance of one `_tb_linked_group_id`.
#[derive(Debug, PartialEq)]
pub(crate) struct LinkSet {
    pub(crate) link_id: String,
    /// Per instance, in file order: the group entity and every `func_group`
    /// nested inside it, as entity indices in file order.
    pub(crate) instances: Vec<Vec<usize>>,
}

#[derive(Debug)]
pub(crate) struct Selection {
    /// One per entity.
    pub(crate) scopes: Vec<Scope>,
    pub(crate) link_sets: Vec<LinkSet>,
}

const WORLDSPAWN: &str = "worldspawn";
const GROUP_CLASS: &str = "func_group";
const LINK_KEY: &str = "_tb_linked_group_id";

fn link_id(entity: &Entity) -> Option<&str> {
    entity.property(LINK_KEY).filter(|id| !id.is_empty())
}

/// The linked groups `entity` sits in, itself included, innermost first.
/// `None` when a `_tb_group` parent is ambiguous or the chain loops.
fn linked_ancestors(
    document: &Document,
    groups: &HashMap<&str, Vec<usize>>,
    index: usize,
) -> Option<Vec<usize>> {
    let mut linked = Vec::new();
    let mut visited = HashSet::new();
    let mut current = index;
    loop {
        if !visited.insert(current) {
            return None;
        }
        let entity = &document.entities[current];
        if link_id(entity).is_some() {
            linked.push(current);
        }
        let Some(parent) = entity.property("_tb_group") else {
            return Some(linked);
        };
        match groups.get(parent).map(Vec::as_slice) {
            Some([only]) => current = *only,
            // A parent the file lacks: TrenchBroom drops the entity into
            // the default layer.
            None => return Some(linked),
            Some(_) => return None,
        }
    }
}

impl Selection {
    pub(crate) fn of(document: &Document) -> Self {
        let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, entity) in document.entities.iter().enumerate() {
            if entity.classname() == GROUP_CLASS
                && entity.property("_tb_type") == Some("_tb_group")
                && let Some(id) = entity.property("_tb_id")
            {
                groups.entry(id).or_default().push(index);
            }
        }

        // Link roots per entity; `None` for an entity that is not a group or
        // whose ancestry cannot be read.
        let chains: Vec<Option<Vec<usize>>> = document
            .entities
            .iter()
            .enumerate()
            .map(|(index, entity)| {
                (entity.classname() == GROUP_CLASS)
                    .then(|| linked_ancestors(document, &groups, index))
                    .flatten()
            })
            .collect();

        // A link id seen in a nested chain is spoiled everywhere: merging
        // its free-standing instances would part them from the nested ones.
        let spoiled: HashSet<&str> = chains
            .iter()
            .flatten()
            .filter(|chain| chain.len() > 1)
            .flatten()
            .filter_map(|&root| link_id(&document.entities[root]))
            .collect();

        // Link id → root entity → members, both in file order.
        let mut sets: BTreeMap<&str, BTreeMap<usize, Vec<usize>>> = BTreeMap::new();
        let mut scopes = Vec::with_capacity(document.entities.len());
        for (index, entity) in document.entities.iter().enumerate() {
            let scope = match entity.classname() {
                WORLDSPAWN => Scope::World,
                GROUP_CLASS => match chains[index].as_deref() {
                    Some([]) => Scope::World,
                    Some(&[root]) => match link_id(&document.entities[root]) {
                        Some(id) if !spoiled.contains(id) => {
                            sets.entry(id)
                                .or_default()
                                .entry(root)
                                .or_default()
                                .push(index);
                            // The set's index is known once all are found.
                            Scope::Linked(usize::MAX)
                        }
                        _ => Scope::Tangled,
                    },
                    _ => Scope::Tangled,
                },
                _ => Scope::Other,
            };
            scopes.push(scope);
        }

        let link_sets: Vec<LinkSet> = sets
            .into_iter()
            .map(|(id, instances)| LinkSet {
                link_id: id.to_string(),
                instances: instances.into_values().collect(),
            })
            .collect();
        for (set_index, set) in link_sets.iter().enumerate() {
            for &member in set.instances.iter().flatten() {
                scopes[member] = Scope::Linked(set_index);
            }
        }
        Self { scopes, link_sets }
    }
}
