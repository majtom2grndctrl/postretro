//! Entities of an instance that nothing tells from each other, where a
//! rebuild would have to guess which of the prefab's each one is, and the
//! guess would decide whose value goes where.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, BTreeSet};

use crate::map::document::Entity;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{Keeps, LABEL, Pairs, Reason, protected_keys};
use crate::map::view::View;

/// What an entity of the prefab may hold once rebuilt, by protected key.
type Values = BTreeMap<String, Option<String>>;

/// Each key an entity holds, or lacks, with its value, and whether a rebuild
/// that knows which the entity is keeps that.
type Held = Vec<(String, Option<String>, bool)>;

/// One set of entities in doubt.
pub(super) struct Doubt {
    /// Each entity of the instance, by view index, with the values it stands
    /// to lose or give to another.
    holders: Vec<(usize, Held)>,
    /// The labels of the prefab's that they may be.
    labels: Vec<String>,
    by_class: bool,
}

/// What `pairs`, of `prefab` and the instance in `held`, leaves to a guess
/// that matters.
pub(super) fn doubts(
    pairs: &Pairs,
    prefab: &View<'_>,
    held: &View<'_>,
    keeps: Keeps,
) -> Vec<Doubt> {
    let sets = pairs.unsettled.iter().filter_map(|set| {
        let theirs = || set.theirs.iter().map(|&at| held.entity(at));
        // Where one of the prefab's gets none of them, it keeps its own.
        let short = set.by_class || set.ours.len() > set.theirs.len();
        let mut stake: BTreeSet<String> = BTreeSet::new();
        for &at in &set.ours {
            let own = prefab.entity(at);
            let mut may: Vec<Values> = theirs().map(|stood| values(own, stood, keeps)).collect();
            may.extend(short.then(|| values(own, own, Keeps::Every)));
            let first = may[0].clone();
            stake.extend(first.into_iter().filter_map(|(key, value)| {
                let differs = may.iter().any(|other| other[&key] != value);
                differs.then_some(key)
            }));
        }
        let holders = set.theirs.iter().map(|&at| {
            let stood = held.entity(at);
            let marked = protected_keys(stood);
            let value = |key: &String| {
                let value = stood.property(key).map(str::to_string);
                (key.clone(), value, keeps.takes(marked.contains(key)))
            };
            (at, stake.iter().map(value).collect())
        });
        let labels = set.ours.iter();
        let labels = labels.filter_map(|&at| prefab.entity(at).property(LABEL));
        (!stake.is_empty()).then(|| Doubt {
            holders: holders.collect(),
            labels: labels.map(str::to_string).collect(),
            by_class: set.by_class,
        })
    });
    sets.collect()
}

/// What `own` holds once `stood` is taken for it.
fn values(own: &Entity, stood: &Entity, keeps: Keeps) -> Values {
    let marked = protected_keys(stood);
    let value = |key: String| {
        let from = match keeps.takes(marked.contains(&key)) {
            true => stood,
            false => own,
        };
        let value = from.property(&key).map(str::to_string);
        (key, value)
    };
    protected_keys(own).into_iter().map(value).collect()
}

impl Doubt {
    /// Why the instance `named` is left, and what settles it. `describe`
    /// names an entity of the instance.
    pub(super) fn reason(&self, named: &str, describe: &dyn Fn(usize) -> String) -> String {
        let quoted = |label: &String| format!("`{label}`");
        let labels: Vec<String> = self.labels.iter().map(quoted).collect();
        let told = |(at, values): &(usize, Held)| {
            let values: Vec<String> = values
                .iter()
                .map(|(key, value, is_kept)| {
                    let value = match value {
                        Some(value) => format!("`{key}={value}`"),
                        None => format!("no `{key}`"),
                    };
                    match is_kept {
                        true => value,
                        false => format!("{value}, which it does not protect"),
                    }
                })
                .collect();
            format!("{} holds {}", describe(*at), values.join(", "))
        };
        let holders: Vec<String> = self.holders.iter().map(told).collect();
        let label = match self.labels.as_slice() {
            [label] => shell_word(label).into_owned(),
            labels => format!("<{}>", labels.join(" or ")),
        };
        let sets = self.holders.iter();
        let sets: Vec<String> = sets
            .map(|(at, _)| format!("`set {} label={label}`", describe(*at)))
            .collect();
        let why = match self.by_class {
            true => "it stands and is keyed as none of them",
            false => "place and keys do not settle it",
        };
        let mut values = self.holders.iter().flat_map(|(_, values)| values);
        let each = match values.all(|(.., is_kept)| *is_kept) {
            true => "each value",
            false => "each value they protect",
        };
        let (places, count) = (self.labels.len(), sets.len());
        let settle = match count <= places {
            true => format!(
                "{} {} it, and the update then keeps {each}. A label the prefab does not have says \
                 it is none of its own, and then no value of it is kept",
                sets.join(" and "),
                if count == 1 { "settles" } else { "settle" }
            ),
            // One takes each label, and the prefab has nothing for the rest.
            false => format!(
                "The prefab has room for {places} of these {count}, so an update can keep the \
                 values of no more. Say which: {}{}. The update then drops what the others hold, \
                 as the prefab has nothing there to hold it. To keep that too, first add to the \
                 prefab one more for each, with a label of its own and the same keys protected",
                sets.join(" or "),
                if places == 1 { "" } else { ", each label once" }
            ),
        };
        let reason = Reason::Unsettled {
            labels: labels.join(" and "),
            instance: named.to_string(),
            why: why.to_string(),
            held: holders.join("; "),
            settle,
        };
        reason.to_string()
    }
}
