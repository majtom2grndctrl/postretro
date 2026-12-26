//! Which link ids link groups on their own, where one linked group sits
//! inside another. TrenchBroom gives every group an id, and gives the groups
//! inside a linked duplicate the ids of the groups they copy, so an inner
//! group follows its outer link and is no link of its own.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{BTreeMap, BTreeSet, HashSet};

/// One group: its link id, and the group directly around it by position in
/// the same list.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Held<'a> {
    pub(crate) link: Option<&'a str>,
    pub(crate) parent: Option<usize>,
}

/// The ids of `groups`, in file order, that link groups on their own: held
/// by more than one, and not belonging to an outer link. An id belongs to an
/// outer one, at any depth, when each copy of the outer holds it once, at
/// the same place among the groups inside, and nothing else holds it.
pub(crate) fn links<'a>(groups: &[Held<'a>]) -> BTreeSet<&'a str> {
    let mut holders: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (group, held) in groups.iter().enumerate() {
        if let Some(link) = held.link {
            holders.entry(link).or_default().push(group);
        }
    }
    holders.retain(|_, holders| holders.len() > 1);

    let around: Vec<Vec<usize>> = (0..groups.len())
        .map(|group| enclosing(groups, group))
        .collect();
    let mut inside: Vec<Vec<usize>> = vec![Vec::new(); groups.len()];
    for (group, around) in around.iter().enumerate() {
        for &outer in around {
            inside[outer].push(group);
        }
    }

    // The place of `inner` among the groups inside the one copy of `outer`
    // around it, and that copy.
    let place = |outer: &str, inner: usize| -> Option<(usize, usize)> {
        let mut copies = around[inner]
            .iter()
            .filter(|&&group| groups[group].link == Some(outer));
        let (Some(&copy), None) = (copies.next(), copies.next()) else {
            return None;
        };
        let place = inside[copy].binary_search(&inner).ok()?;
        Some((copy, place))
    };
    let belongs = |inner: &[usize], outer: &str| {
        let Some((_, first)) = place(outer, inner[0]) else {
            return false;
        };
        let mut copies = HashSet::new();
        inner.iter().all(|&group| {
            place(outer, group).is_some_and(|(copy, place)| place == first && copies.insert(copy))
        })
    };
    holders
        .iter()
        .filter(|&(&id, inner)| {
            !around[inner[0]]
                .iter()
                .filter_map(|&group| groups[group].link)
                .any(|outer| {
                    outer != id
                        && holders
                            .get(outer)
                            .is_some_and(|copies| copies.len() == inner.len())
                        && belongs(inner, outer)
                })
        })
        .map(|(&id, _)| id)
        .collect()
}

/// The groups around `group`, innermost first, `group` itself excluded. A
/// chain that loops ends where it would repeat.
fn enclosing(groups: &[Held<'_>], group: usize) -> Vec<usize> {
    let mut around = Vec::new();
    let mut cursor = groups[group].parent;
    while let Some(outer) = cursor {
        if outer == group || around.contains(&outer) {
            break;
        }
        around.push(outer);
        cursor = groups[outer].parent;
    }
    around
}
