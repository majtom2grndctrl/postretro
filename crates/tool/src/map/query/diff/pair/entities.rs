//! The steps that pair entities.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashMap;

use super::{Pairing, Parent, by_key, entity_parent, run_schedule, translated};
use crate::map::index::Index;
use crate::map::query::diff::content;

/// How many entities hold each value of `key`: in the whole file, and
/// under each parent.
struct Holders {
    file: HashMap<String, usize>,
    under: HashMap<(Parent, String), usize>,
}

impl Holders {
    fn of(index: &Index<'_>, key: &str) -> Self {
        let mut holders = Self {
            file: HashMap::new(),
            under: HashMap::new(),
        };
        for entity in 0..index.view.entities.len() {
            if let Some(value) = index
                .view
                .entity(entity)
                .property(key)
                .filter(|value| !value.is_empty())
            {
                *holders.file.entry(value.to_string()).or_default() += 1;
                *holders
                    .under
                    .entry((entity_parent(index, entity), value.to_string()))
                    .or_default() += 1;
            }
        }
        holders
    }

    fn count(&self, scope: Option<Parent>, value: &str) -> usize {
        match scope {
            None => self.file.get(value).copied().unwrap_or(0),
            Some(parent) => self
                .under
                .get(&(parent, value.to_string()))
                .copied()
                .unwrap_or(0),
        }
    }
}

pub(super) fn pair_entities(pairing: &mut Pairing<'_, '_>) {
    let (a, b) = (pairing.a, pairing.b);
    let parent_a = |entity: usize| entity_parent(a, entity);
    let parent_b = |entity: usize| entity_parent(b, entity);
    let kind = |index: &Index<'_>, entity: usize| index.view.entities[entity].is_brush_entity();

    type Run<'r> =
        Box<dyn Fn(&[usize], &[usize], Option<(Parent, Parent)>) -> Vec<(usize, usize)> + 'r>;
    let content_a: Vec<String> = (0..a.view.entities.len())
        .map(|e| content::entity_content(a, e, &[]))
        .collect();
    let content_b: Vec<String> = (0..b.view.entities.len())
        .map(|e| content::entity_content(b, e, &[]))
        .collect();
    let keys_a: Vec<String> = (0..a.view.entities.len())
        .map(|e| content::entity_keys(a, e))
        .collect();
    let keys_b: Vec<String> = (0..b.view.entities.len())
        .map(|e| content::entity_keys(b, e))
        .collect();
    let unnamed_a: Vec<String> = (0..a.view.entities.len())
        .map(|e| content::entity_content(a, e, &["label", "name"]))
        .collect();
    let unnamed_b: Vec<String> = (0..b.view.entities.len())
        .map(|e| content::entity_content(b, e, &["label", "name"]))
        .collect();
    // A unique `label` or `name`: unique under the parent (first run) or
    // in the file (second run), and on both sides.
    let holders = [
        (Holders::of(a, "label"), Holders::of(b, "label")),
        (Holders::of(a, "name"), Holders::of(b, "name")),
    ];
    let identity = |key: &'static str, slot: usize| -> Run<'_> {
        let (holders_a, holders_b) = &holders[slot];
        Box::new(
            move |left: &[usize], right: &[usize], parents: Option<(Parent, Parent)>| {
                let value =
                    |index: &Index<'_>, holders: &Holders, entity: usize, scope: Option<Parent>| {
                        let value = index
                            .view
                            .entity(entity)
                            .property(key)
                            .filter(|value| !value.is_empty())?;
                        (holders.count(scope, value) == 1)
                            .then(|| (kind(index, entity), value.to_string()))
                    };
                by_key(
                    left,
                    right,
                    |entity| value(a, holders_a, entity, parents.map(|(parent, _)| parent)),
                    |entity| value(b, holders_b, entity, parents.map(|(_, parent)| parent)),
                    false,
                )
            },
        )
    };
    let steps: Vec<Run<'_>> = vec![
        Box::new(|left: &[usize], right: &[usize], _| {
            by_key(
                left,
                right,
                |e| Some(content_a[e].clone()),
                |e| Some(content_b[e].clone()),
                true,
            )
        }),
        Box::new(|left: &[usize], right: &[usize], _| {
            by_key(
                left,
                right,
                |e| Some(unnamed_a[e].clone()),
                |e| Some(unnamed_b[e].clone()),
                true,
            )
        }),
        identity("label", 0),
        identity("name", 1),
        Box::new(|left: &[usize], right: &[usize], _| {
            by_key(
                left,
                right,
                |e| Some(content::entity_place(a, e)),
                |e| Some(content::entity_place(b, e)),
                false,
            )
        }),
        Box::new(|left: &[usize], right: &[usize], _| {
            translated(
                left,
                right,
                |e| content::entity_shape(a, e),
                |e| content::entity_shape(b, e),
                |e| content::entity_position(a, e),
                |e| content::entity_position(b, e),
            )
        }),
        Box::new(|left: &[usize], right: &[usize], _| {
            overlapping_volumes(a, b, &keys_a, &keys_b, left, right)
        }),
    ];
    run_schedule(
        pairing,
        4,
        &steps,
        &parent_a,
        &parent_b,
        |pairs| &pairs.entities,
        |pairs| &mut pairs.entities,
    );
}

/// Brush entities of equal classname and keys whose bounds overlap with
/// positive volume, each the other's only such match.
fn overlapping_volumes(
    a: &Index<'_>,
    b: &Index<'_>,
    keys_a: &[String],
    keys_b: &[String],
    left: &[usize],
    right: &[usize],
) -> Vec<(usize, usize)> {
    let overlap = |x: &crate::map::view::Bounds, y: &crate::map::view::Bounds| {
        (0..3).all(|axis| x.max[axis] > y.min[axis] + 1e-4 && y.max[axis] > x.min[axis] + 1e-4)
    };
    let brush = |index: &Index<'_>, entity: usize| index.view.entities[entity].is_brush_entity();
    let forward = |x: usize| -> Vec<usize> {
        right
            .iter()
            .copied()
            .filter(|&y| brush(a, x) && brush(b, y) && keys_a[x] == keys_b[y])
            .filter(|&y| overlap(&a.view.entities[x].bounds, &b.view.entities[y].bounds))
            .collect()
    };
    let back = |y: usize| -> Vec<usize> {
        left.iter()
            .copied()
            .filter(|&x| brush(a, x) && brush(b, y) && keys_a[x] == keys_b[y])
            .filter(|&x| overlap(&a.view.entities[x].bounds, &b.view.entities[y].bounds))
            .collect()
    };
    let mut pairs = Vec::new();
    for &x in left {
        if let [y] = forward(x)[..]
            && back(y) == [x]
        {
            pairs.push((x, y));
        }
    }
    pairs
}
