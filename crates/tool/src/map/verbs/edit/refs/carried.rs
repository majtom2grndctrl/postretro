//! Who carries each name and tag a run took, and what still states it: one
//! pass over a map, however many the run took.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use crate::map::document::{Document, Entity, NodeId};
use crate::map::query::refs::{name, tags};

/// The entities that carry each of `wanted` by name or by tag, in file order.
pub(super) fn carriers<'w>(
    document: &Document,
    wanted: &HashSet<&'w str>,
) -> HashMap<&'w str, Vec<NodeId>> {
    let mut carriers: HashMap<&str, Vec<NodeId>> = HashMap::new();
    for entity in &document.entities {
        for token in name(entity).map(str::trim).into_iter().chain(tags(entity)) {
            let Some(&token) = wanted.get(token) else {
                continue;
            };
            let held = carriers.entry(token).or_default();
            if held.last() != Some(&entity.id) {
                held.push(entity.id);
            }
        }
    }
    carriers
}

/// A key and what it holds.
type Value<'d> = (&'d Entity, &'d str, &'d str);

/// Each value of `document` that holds one of `wanted`, as a whole or as one
/// of the words in it, by what it holds and in file order.
pub(super) fn values<'d, 'w>(
    document: &'d Document,
    wanted: &HashSet<&'w str>,
) -> HashMap<&'w str, Vec<Value<'d>>> {
    let mut values: HashMap<&str, Vec<Value<'_>>> = HashMap::new();
    for entity in &document.entities {
        for (key, value) in &entity.properties {
            let whole = value.trim();
            let words = value.split_whitespace().filter(|word| *word != whole);
            let mut held: Vec<&str> = Vec::new();
            for token in std::iter::once(whole).chain(words) {
                if let Some(&token) = wanted.get(token)
                    && !held.contains(&token)
                {
                    held.push(token);
                    let value = (entity, key.as_str(), value.as_str());
                    values.entry(token).or_default().push(value);
                }
            }
        }
    }
    values
}
