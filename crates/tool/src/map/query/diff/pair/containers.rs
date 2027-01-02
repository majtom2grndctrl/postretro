//! The steps that pair layers and groups.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::{Pairing, by_key};
use crate::map::query::diff::content;

pub(super) fn pair_containers(pairing: &mut Pairing<'_, '_>) {
    let (a, b) = (&pairing.a.view, &pairing.b.view);
    // The default layer pairs with itself; a layer pairs on its id.
    pairing.pairs.layers.join(0, 0);
    for (at, layer) in a.layers.iter().enumerate().skip(1) {
        if let Some(other) = b
            .layers
            .iter()
            .position(|other| other.id.is_some() && other.id == layer.id)
        {
            pairing.pairs.layers.join(at, other);
        }
    }
    // A group with no linked ancestor pairs on its id with another such.
    for (at, group) in a.groups.iter().enumerate() {
        if group.linked_root.is_some() {
            continue;
        }
        if let Some(other) = b
            .groups
            .iter()
            .position(|other| other.linked_root.is_none() && other.id == group.id)
        {
            pairing.pairs.groups.join(at, other);
        }
    }
    // Top-down inside paired groups that are or sit inside a linked
    // instance in either file.
    let in_link_a = |group: usize| a.groups[group].linked || a.groups[group].linked_root.is_some();
    let in_link_b = |group: usize| b.groups[group].linked || b.groups[group].linked_root.is_some();
    let mut queue: Vec<(usize, usize)> = (0..a.groups.len())
        .filter_map(|at| pairing.pairs.groups.forward[at].map(|other| (at, other)))
        .collect();
    let mut next = 0;
    while next < queue.len() {
        let (parent_a, parent_b) = queue[next];
        next += 1;
        if !in_link_a(parent_a) && !in_link_b(parent_b) {
            continue;
        }
        let bounds = |view: &crate::map::view::View<'_>, group: usize| {
            view.groups[group]
                .bounds
                .as_ref()
                .map(content::bounds_text)
                .unwrap_or_default()
        };
        type Key = (Option<u64>, Option<String>, Option<String>);
        type Rule<'r> = (
            &'r dyn Fn(&crate::map::view::Group, String) -> Option<Key>,
            bool,
        );
        let rules: [Rule<'_>; 4] = [
            (
                &|group, _| {
                    group
                        .link_id
                        .clone()
                        .map(|link| (Some(group.id), Some(link), None))
                },
                false,
            ),
            (
                &|group, bounds| {
                    group
                        .link_id
                        .clone()
                        .map(|link| (None, Some(link), Some(bounds)))
                },
                true,
            ),
            (
                &|group, _| group.link_id.clone().map(|link| (None, Some(link), None)),
                false,
            ),
            (&|group, _| Some((Some(group.id), None, None)), false),
        ];
        for (rule, ties) in rules {
            let children_a: Vec<usize> = a.groups[parent_a]
                .children
                .iter()
                .copied()
                .filter(|&child| pairing.pairs.groups.forward[child].is_none())
                .collect();
            let children_b: Vec<usize> = b.groups[parent_b]
                .children
                .iter()
                .copied()
                .filter(|&child| pairing.pairs.groups.back[child].is_none())
                .collect();
            let found = by_key(
                &children_a,
                &children_b,
                |child| rule(&a.groups[child], bounds(a, child)),
                |child| rule(&b.groups[child], bounds(b, child)),
                ties,
            );
            for (x, y) in found {
                pairing.pairs.groups.join(x, y);
                queue.push((x, y));
            }
        }
    }
    // Last, groups still unpaired pair on equal id and link id wherever
    // they sit.
    let found = by_key(
        &pairing.pairs.groups.unpaired_a(),
        &pairing.pairs.groups.unpaired_b(),
        |group| {
            a.groups[group]
                .link_id
                .clone()
                .map(|link| (a.groups[group].id, link))
        },
        |group| {
            b.groups[group]
                .link_id
                .clone()
                .map(|link| (b.groups[group].id, link))
        },
        false,
    );
    for (x, y) in found {
        pairing.pairs.groups.join(x, y);
    }
}
