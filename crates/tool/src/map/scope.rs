//! Which entities a brush edit may touch, and which of them are TrenchBroom
//! linked-group instances that must change together.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::document::{Document, Entity};
use super::nesting::{self, Held};
use super::view::WORLDSPAWN;
use super::view::containers::{ContainerTable, GROUP_CLASS, GROUP_KEY, LINK_KEY, parse_id};

/// How a brush edit treats one entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Static world brushwork with no link: worldspawn, or a `func_group`
    /// outside every linked group.
    World,
    /// A `func_group` inside one linked group; the index names its
    /// [`LinkSet`].
    Linked(usize),
    /// A `func_group` that is never edited, because the file does not say
    /// plainly what it belongs to: its `_tb_group` chain reaches a group id
    /// that two groups claim (ids compare as TrenchBroom parses them, so `05`
    /// and `5` are one id), or loops; it sits inside nested linked groups;
    /// or it is an instance of a link id that some other entity meets in one
    /// of those ways.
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

fn link_id(entity: &Entity) -> Option<&str> {
    entity.property(LINK_KEY).filter(|id| !id.is_empty())
}

/// The groups with a link id an entity sits in, itself included, innermost
/// first.
struct Chain {
    held: Vec<usize>,
    /// Whether the chain reached its top. It does not when a `_tb_group`
    /// parent is ambiguous or the chain loops; `held` then holds only the
    /// groups met before that.
    resolved: bool,
}

fn linked_ancestors(document: &Document, groups: &HashMap<u64, Vec<usize>>, index: usize) -> Chain {
    let mut held = Vec::new();
    let mut visited = HashSet::new();
    let mut current = index;
    let resolved = loop {
        if !visited.insert(current) {
            break false;
        }
        let entity = &document.entities[current];
        if link_id(entity).is_some() {
            held.push(current);
        }
        let Some(parent) = entity.property(GROUP_KEY) else {
            break true;
        };
        match parse_id(parent)
            .and_then(|id| groups.get(&id))
            .map(Vec::as_slice)
        {
            Some([only]) => current = *only,
            // A parent the file lacks: TrenchBroom drops the entity into
            // the default layer.
            None => break true,
            Some(_) => break false,
        }
    };
    Chain { held, resolved }
}

/// The ids of `document`'s groups that link on their own. A group whose
/// parent the file does not name plainly counts as at the top.
fn links_of<'d>(document: &'d Document, groups: &HashMap<u64, Vec<usize>>) -> BTreeSet<&'d str> {
    let sources: Vec<usize> = (0..document.entities.len())
        .filter(|&index| document.entities[index].classname() == GROUP_CLASS)
        .collect();
    let held: Vec<Held> = sources
        .iter()
        .map(|&source| {
            let entity = &document.entities[source];
            let parent = entity
                .property(GROUP_KEY)
                .and_then(parse_id)
                .and_then(|id| groups.get(&id));
            Held {
                link: link_id(entity),
                parent: match parent.map(Vec::as_slice) {
                    Some([only]) => sources.binary_search(only).ok(),
                    _ => None,
                },
            }
        })
        .collect();
    nesting::links(&held)
}

impl Selection {
    pub(crate) fn of(document: &Document) -> Self {
        // Every group the file writes with an id, loaded by TrenchBroom
        // or not: merging guesses at no claim two groups share.
        let groups = ContainerTable::of(document).group_claims;

        // `None` for an entity that is not a group.
        let chains: Vec<Option<Chain>> = document
            .entities
            .iter()
            .enumerate()
            .map(|(index, entity)| {
                (entity.classname() == GROUP_CLASS)
                    .then(|| linked_ancestors(document, &groups, index))
            })
            .collect();

        let links = links_of(document, &groups);
        // The groups a chain meets that link on their own. Where none does,
        // the outermost with an id, which TrenchBroom gives every group.
        let roots = |chain: &Chain| -> Vec<usize> {
            let linking: Vec<usize> = chain
                .held
                .iter()
                .copied()
                .filter(|&group| {
                    link_id(&document.entities[group]).is_some_and(|id| links.contains(id))
                })
                .collect();
            if linking.is_empty() {
                chain.held.last().copied().into_iter().collect()
            } else {
                linking
            }
        };

        // A link id met in a nested chain, or in one that does not resolve,
        // is spoiled everywhere: merging its other instances would part
        // them from the one left alone.
        let spoiled: HashSet<&str> = chains
            .iter()
            .flatten()
            .flat_map(|chain| {
                if !chain.resolved {
                    return chain.held.clone();
                }
                let roots = roots(chain);
                if roots.len() > 1 { roots } else { Vec::new() }
            })
            .filter_map(|root| link_id(&document.entities[root]))
            .collect();

        // Link id → root entity → members, both in file order.
        let mut sets: BTreeMap<&str, BTreeMap<usize, Vec<usize>>> = BTreeMap::new();
        let mut scopes = Vec::with_capacity(document.entities.len());
        for (index, entity) in document.entities.iter().enumerate() {
            let scope = match entity.classname() {
                WORLDSPAWN => Scope::World,
                GROUP_CLASS => {
                    let chain = chains[index].as_ref().filter(|chain| chain.resolved);
                    match chain.map(roots).as_deref() {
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
                    }
                }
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
