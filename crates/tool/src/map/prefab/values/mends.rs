//! What gives a reference back what a protected value took from it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use super::{Changed, Cut, Value};
use crate::map::document::NodeId;
use crate::map::meta::NAME_KEY;
use crate::map::query::refs::{SPAWNED_TAGS_KEY, TAGS_KEY};

/// A value to give a key, `None` to take the key away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mend {
    pub(crate) entity: NodeId,
    pub(crate) key: String,
    pub(crate) value: Option<String>,
}

/// For each value among `cuts`, all of an instance's, the one that changes
/// none of them. Over a pool's tag it is no way out: see
/// [`Changed::is_pools`].
pub(crate) fn mends(cuts: &[Cut<'_>]) -> Vec<Mend> {
    let mut values: Vec<&Value> = Vec::new();
    for value in cuts.iter().flat_map(|cut| &cut.causes) {
        if !values.contains(value) {
            values.push(value);
        }
    }
    let mend = |value: &Value| {
        let cut = cuts.iter().filter(|cut| cut.causes.contains(&value));
        let changed: Vec<&Changed> = cut.map(|cut| cut.changed).collect();
        Mend {
            entity: value.entity,
            key: value.key.clone(),
            value: mended(value, &changed),
        }
    };
    values.into_iter().map(mend).collect()
}

impl Changed {
    /// What the reference would have to state for `value` to leave it what
    /// it reached, `None` where that is no matter of the name or tag `value`
    /// gives.
    pub(crate) fn restated<'v>(&self, value: &'v Value) -> Option<&'v str> {
        // One that reached nothing and now finds a value states it already.
        let of = if self.lost.is_empty() && (self.reads.names_one() || self.anew) {
            &self.gained
        } else {
            &self.lost
        };
        let own = of.contains(&value.entity).then(|| own_name(value));
        own.flatten()
    }
}

/// What `value` should be for each of `changed`, all of which it changes, to
/// reach what it did: a tag they look for beside the value's own tags, less
/// one that draws them to its entity; the name they look for; else the value
/// it was held against. `None` for no such key.
fn mended(value: &Value, changed: &[&Changed]) -> Option<String> {
    let held = value.held.as_deref().unwrap_or_default();
    let tokens = |of: fn(&Changed) -> &Vec<NodeId>| -> Vec<&str> {
        let looked_for = changed
            .iter()
            .filter(|held| of(held).contains(&value.entity));
        let tokens = looked_for.map(|held| held.id.token.as_str());
        tokens.filter(|token| !token.is_empty()).collect()
    };
    let lost = tokens(|changed| &changed.lost);
    match value.key.as_str() {
        NAME_KEY if !lost.is_empty() => Some(lost[0].to_string()),
        TAGS_KEY | SPAWNED_TAGS_KEY => {
            let gained = tokens(|changed| &changed.gained);
            let anew = changed.iter().all(|held| held.anew);
            if lost.is_empty() && (gained.is_empty() || anew) {
                return value.other.clone();
            }
            let mut mended: Vec<&str> = Vec::new();
            let own = held.split_whitespace().filter(|tag| !gained.contains(tag));
            for tag in lost.into_iter().chain(own) {
                if !mended.contains(&tag) {
                    mended.push(tag);
                }
            }
            Some(mended.join(" "))
        }
        _ => value.other.clone(),
    }
}

/// The name or tag `value` gives its entity in place of what a reference to
/// it looked for: what that reference would have to state.
fn own_name(value: &Value) -> Option<&str> {
    let held = value.held.as_deref()?.trim();
    match value.key.as_str() {
        NAME_KEY => Some(held).filter(|name| !name.is_empty()),
        TAGS_KEY | SPAWNED_TAGS_KEY => {
            let other = value.other.as_deref().unwrap_or_default();
            let new = |tag: &&str| !other.split_whitespace().any(|other| other == *tag);
            let mut tags = held.split_whitespace();
            tags.clone().find(new).or_else(|| tags.next())
        }
        _ => None,
    }
}
