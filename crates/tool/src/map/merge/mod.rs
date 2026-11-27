//! `map merge-brushes`: merge brushes that are one convex brush split by
//! accident of authoring, in place, changing no visible face.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;

use super::Failure;
use super::document::{Document, Entity};
use super::edit;
use super::save;
use super::selection::{Scope, Selection};

mod args;
mod linked;
mod pool;
mod report;
mod rewrite;
mod rule;
#[cfg(test)]
mod tests;

use pool::{Fate, Pool};
use report::Report;
use rule::Shape;

pub(super) const USAGE: &str =
    "postretro-tool map merge-brushes <file.map> [--check] [--linked-groups] [--json]";

pub(super) fn run(args: Vec<OsString>) -> Result<i32, Failure> {
    let args = args::parse_args(args)?;
    let file = args.map.display().to_string();
    let opened = save::open(&args.map).map_err(Failure::Input)?;
    let document = Document::parse(opened.text.clone())
        .map_err(|error| Failure::Input(format!("{file}: {error}")))?;
    let merged = merge(&document, args.linked_groups)
        .map_err(|error| Failure::Refused(format!("{file}: {error}; nothing written")))?;

    let changed = merged.text != document.text();
    let write = changed && !args.check;
    if write {
        opened
            .replace_with(&merged.text)
            .map_err(Failure::Refused)?;
    }
    if args.json {
        print!("{}", merged.report.json(&file, write));
    } else {
        print!("{}", merged.report.text(&file, args.check));
        if write {
            // TrenchBroom does not reload a map changed on disk; its next
            // save would put the old brushes back.
            println!("Wrote {file}. Reopen it in TrenchBroom before saving there.");
        } else if !changed {
            println!("Nothing to merge; {file} is unchanged.");
        }
    }
    Ok(if args.check && changed { 1 } else { 0 })
}

#[derive(Debug)]
pub(crate) struct Merged {
    pub(crate) text: String,
    pub(crate) report: Report,
}

/// Merge every mergeable pair in `document` to a fixpoint and verify the
/// result. Worldspawn and unlinked `func_group` brushes always take part;
/// linked groups only with `linked_groups`, and then every instance of a
/// link id changes alike or none does.
pub(crate) fn merge(document: &Document, linked_groups: bool) -> Result<Merged, String> {
    let selection = Selection::of(document);
    let mut report = Report {
        brushes_before: document.brush_count(),
        ..Report::default()
    };
    report.linked.requested = linked_groups;
    // One list per entity that changes.
    let mut fates: Vec<Option<Vec<Fate>>> = vec![None; document.entities.len()];
    let removed = |fates: &[Fate]| fates.iter().filter(|fate| **fate == Fate::Removed).count();

    for (index, entity) in document.entities.iter().enumerate() {
        match selection.scopes[index] {
            Scope::World => {
                let shapes = shapes_of(entity);
                report.not_solid += shapes.iter().filter(|shape| shape.is_none()).count();
                let entity_fates = Pool::new(vec![shapes]).merge().remove(0);
                let count = removed(&entity_fates);
                if count > 0 {
                    *report
                        .merged
                        .entry(entity.classname().to_string())
                        .or_default() += count;
                    fates[index] = Some(entity_fates);
                }
            }
            Scope::Tangled => report.linked.irregular_brushes += entity.brushes.len(),
            // Linked entities are handled per link set below.
            Scope::Linked(_) | Scope::Other => {}
        }
    }

    for set in &selection.link_sets {
        let brushes: usize = set
            .instances
            .iter()
            .flatten()
            .map(|&member| document.entities[member].brushes.len())
            .sum();
        let Some(face_orders) = linked::match_instances(document, set) else {
            report.linked.irregular_brushes += brushes;
            continue;
        };
        report.linked.link_ids += 1;
        report.linked.brushes += brushes;
        // Matching instances have equally many members; member `n` of each
        // is the same entity of the group.
        for member in 0..set.instances[0].len() {
            let entities: Vec<usize> = set
                .instances
                .iter()
                .map(|instance| instance[member])
                .collect();
            let shapes: Vec<Vec<Option<Shape>>> = entities
                .iter()
                .zip(&face_orders)
                .map(|(&entity, order)| {
                    let brushes = document.entities[entity].brushes.iter().enumerate();
                    brushes
                        .zip(&order[member])
                        .map(|((index, brush), order)| {
                            Shape::from_brush_ordered(index, brush, order)
                        })
                        .collect()
                })
                .collect();
            report.not_solid += shapes
                .iter()
                .flatten()
                .filter(|shape| shape.is_none())
                .count();
            let member_fates = Pool::new(shapes).merge();
            let count = removed(&member_fates[0]) * entities.len();
            report.linked.mergeable += count;
            if linked_groups && count > 0 {
                let class = document.entities[entities[0]].classname().to_string();
                *report.merged.entry(class).or_default() += count;
                for (entity, entity_fates) in entities.into_iter().zip(member_fates) {
                    fates[entity] = Some(entity_fates);
                }
            }
        }
    }

    let mut edits = Vec::new();
    for (entity, entity_fates) in document.entities.iter().zip(&fates) {
        if let Some(entity_fates) = entity_fates {
            edits.extend(rewrite::rewrite(document.text(), entity, entity_fates));
        }
    }
    let text = edit::apply(document.text(), edits)?;
    report.brushes_after = verify(document, &fates, &text, linked_groups)?;
    Ok(Merged { text, report })
}

fn shapes_of(entity: &Entity) -> Vec<Option<Shape<'_>>> {
    entity
        .brushes
        .iter()
        .enumerate()
        .map(|(index, brush)| Shape::from_brush(index, brush))
        .collect()
}

/// Re-read the edited text and check it against the plan before anything
/// reaches the disk: the same entities and keys, the planned brush counts,
/// the same solid volume in every changed entity, and linked instances
/// still exact copies. Returns the new brush count.
fn verify(
    before: &Document,
    fates: &[Option<Vec<Fate>>],
    text: &str,
    linked_groups: bool,
) -> Result<usize, String> {
    let wrong = |what: &str| format!("internal error: the merged map {what}");
    let after = Document::parse(text.to_string())
        .map_err(|error| wrong(&format!("does not parse ({error})")))?;
    if after.entities.len() != before.entities.len() {
        return Err(wrong("lost or gained an entity"));
    }
    for ((old, new), entity_fates) in before.entities.iter().zip(&after.entities).zip(fates) {
        if old.properties != new.properties {
            return Err(wrong("changed an entity's keys"));
        }
        let removed = entity_fates.as_ref().map_or(0, |fates| {
            fates.iter().filter(|fate| **fate == Fate::Removed).count()
        });
        if new.brushes.len() + removed != old.brushes.len() {
            return Err(wrong("has an unplanned brush count"));
        }
        if entity_fates.is_none() {
            continue;
        }
        let volume = |entity: &Entity| -> (usize, f64, f64) {
            let shapes = shapes_of(entity);
            let solids = shapes.iter().flatten().map(|shape| &shape.solid);
            (
                shapes.iter().filter(|shape| shape.is_none()).count(),
                solids.clone().map(|solid| solid.volume).sum(),
                solids.map(|solid| solid.surface_area()).sum(),
            )
        };
        let (old_open, old_volume, old_area) = volume(old);
        let (new_open, new_volume, _) = volume(new);
        let slack = super::geometry::ON_PLANE_EPSILON * old_area + 1e-9 * old_volume;
        if old_open != new_open || (old_volume - new_volume).abs() > slack {
            return Err(wrong("changed an entity's solid volume"));
        }
    }
    if linked_groups {
        let selection = Selection::of(&after);
        let before_sets = Selection::of(before).link_sets;
        if selection.link_sets != before_sets {
            return Err(wrong("regrouped its linked groups"));
        }
        for set in &selection.link_sets {
            // A set that did not match before was left alone.
            if linked::match_instances(before, set).is_some()
                && linked::match_instances(&after, set).is_none()
            {
                return Err(wrong("has linked instances that no longer match"));
            }
        }
    }
    Ok(after.brush_count())
}
