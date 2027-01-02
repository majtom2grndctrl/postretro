//! `map merge-brushes`: merge brushes that are one convex brush split by
//! accident of authoring, in place, changing no visible face.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;
use std::fmt::Write as _;

use super::document::{Document, Entity};
use super::editor;
use super::lost_write;
use super::output::{Failure, Output};
use super::save;
use super::scope::{Scope, Selection};
use super::verbs::edit::{Seams, record_write};

mod args;
#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod golden;
pub(crate) mod linked;
mod pool;
mod report;
mod rewrite;
mod rule;
#[cfg(test)]
mod tests;
mod verify;

use args::{Command, MergeArgs};
use pool::{Fate, Pool};
use report::Report;
use rule::Shape;

pub(super) fn execute(args: Vec<OsString>) -> Output {
    execute_with(args, &Seams::system())
}

/// [`execute`] with the run's reach outside the map given. A write replaces
/// the map's lost-write record, as an edit verb's does: the old record would
/// read the brushes this merge removed as lost to an editor save. Like an
/// edit verb, a run warns first about a lost earlier write, then where git is
/// stopped over the map, and a write warns when TrenchBroom may hold the map
/// open.
pub(crate) fn execute_with(args: Vec<OsString>, seams: &Seams<'_>) -> Output {
    // A caller that asked for JSON gets JSON whatever happens, bad
    // arguments included.
    let json = args.iter().any(|arg| arg == "--json");
    let args = match args::parse_args(args) {
        Ok(Command::Help) => return Output::help(),
        Ok(Command::Merge(args)) => args,
        Err(message) => return Output::failure(None, &Failure::Usage(message), json),
    };
    // The path as typed: what the user will recognise, and what an agent
    // passed in.
    let file = args.map.display().to_string();
    // Read before the run, so a refusal carries it and the write cannot
    // hide it.
    let loss = seams
        .cache
        .as_deref()
        .and_then(|root| lost_write::lost_on_disk(root, &args.map));
    seams.stops.forget();
    let mut output = match merge_file(&args, &file, seams, loss.as_ref()) {
        Ok(output) => output,
        Err(failure) => Output::failure(Some(&file), &failure, json),
    };
    let lost = loss.map(|loss| loss.warning(&file)).unwrap_or_default();
    let stopped = seams.stops.warning(&args.map, &file);
    output.stderr.insert_str(0, &(lost + &stopped));
    output
}

/// Run the merge on the file: the exit status, what to print, and the
/// warnings a write raised, already on stderr.
fn merge_file(
    args: &MergeArgs,
    file: &str,
    seams: &Seams<'_>,
    loss: Option<&lost_write::Loss>,
) -> Result<Output, Failure> {
    let opened = save::open(&args.map).map_err(Failure::Input)?;
    let document =
        Document::parse(opened.text.clone()).map_err(|error| Failure::Input(error.to_string()))?;
    let merged = merge(&document, args.linked_groups)
        .map_err(|error| Failure::Refused(format!("{error}; nothing written")))?;

    let changed = merged.text != opened.text;
    let write = changed && !args.check;
    let mut warnings = Vec::new();
    if write {
        opened
            .replace_with(&merged.text)
            .map_err(Failure::Refused)?;
        if let Some(notice) = editor::write_notice(seams.detector.detect()) {
            warnings.push(notice);
        }
        // The record must describe this write, or the next run would read
        // the merged-away brushes as an editor's lost write. The edited tree
        // keeps the file's node ids, so each object pairs with itself.
        if let Some(root) = &seams.cache {
            record_write(root, &args.map, &document, &merged.edited);
        }
    }
    let mut stderr = String::new();
    for warning in &warnings {
        let _ = writeln!(stderr, "postretro map: {file}: {warning}");
    }
    let mut stdout = if args.json {
        // The lost-write lines lead, then git's stop, as on stderr.
        let mut all: Vec<String> = loss.map(|loss| loss.messages(file)).unwrap_or_default();
        all.extend(seams.stops.messages(&args.map, file));
        all.extend(warnings);
        merged.report.json(file, write, &all)
    } else {
        merged.report.text(file, args.check)
    };
    if !args.json {
        if write {
            // TrenchBroom does not reload a map changed on disk; its next
            // save would put the old brushes back.
            let _ = writeln!(
                stdout,
                "Wrote {file}. Reopen it in TrenchBroom before saving there."
            );
        } else if !changed {
            let _ = writeln!(stdout, "Nothing to merge; {file} is unchanged.");
        }
    }
    Ok(Output {
        code: if args.check && changed { 1 } else { 0 },
        stdout,
        stderr,
    })
}

#[derive(Debug)]
pub(crate) struct Merged {
    pub(crate) text: String,
    /// The tree `text` prints: the document as read with the merge carried
    /// out, every surviving node keeping its id.
    pub(crate) edited: Document,
    pub(crate) report: Report,
}

/// Merge every mergeable pair in `document` to a fixpoint and verify the
/// result. Worldspawn and unlinked `func_group` brushes always take part;
/// linked groups only with `linked_groups`, and then every instance of a
/// link id changes alike or none does.
pub(crate) fn merge(document: &Document, linked_groups: bool) -> Result<Merged, String> {
    let result = merge_unobserved(document, linked_groups);
    #[cfg(test)]
    golden::observe(
        &document.print(),
        linked_groups,
        &result
            .as_ref()
            .map(|merged| merged.text.clone())
            .map_err(Clone::clone),
    );
    result
}

fn merge_unobserved(document: &Document, linked_groups: bool) -> Result<Merged, String> {
    let plan = Plan::of(document, linked_groups);
    let edited = plan.apply(document);
    let text = edited.print();
    let mut report = plan.report.clone();
    report.brushes_after = verify::verify(document, &plan, &text)?;
    Ok(Merged {
        text,
        edited,
        report,
    })
}

/// What a merge will do to a document, decided before any text changes.
struct Plan<'a> {
    selection: Selection,
    /// One list per entity that changes, one fate per brush.
    fates: Vec<Option<Vec<Fate<'a>>>>,
    /// Per link set of `selection`: the proof that its instances are copies
    /// of each other, when they are.
    matches: Vec<Option<Vec<linked::Match>>>,
    /// Everything but the brush count after, which verification supplies.
    report: Report,
}

impl<'a> Plan<'a> {
    fn of(document: &'a Document, linked_groups: bool) -> Self {
        let selection = Selection::of(document);
        let mut report = Report {
            brushes_before: document.brush_count(),
            ..Report::default()
        };
        report.linked.requested = linked_groups;
        let mut fates: Vec<Option<Vec<Fate>>> = vec![None; document.entities.len()];
        let removed = |fates: &[Fate]| fates.iter().filter(|fate| fate.is_removed()).count();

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

        let mut matches = Vec::with_capacity(selection.link_sets.len());
        for set in &selection.link_sets {
            let brushes: usize = set
                .instances
                .iter()
                .flatten()
                .map(|&member| document.entities[member].brushes.len())
                .sum();
            let Some(proofs) = linked::match_instances(document, set) else {
                report.linked.irregular_brushes += brushes;
                matches.push(None);
                continue;
            };
            report.linked.link_ids += 1;
            report.linked.brushes += brushes;
            // Matching instances have equally many members; member `n` of
            // each is the same entity of the group.
            for member in 0..set.instances[0].len() {
                let entities: Vec<usize> = set
                    .instances
                    .iter()
                    .map(|instance| instance[member])
                    .collect();
                let shapes: Vec<Vec<Option<Shape>>> = entities
                    .iter()
                    .zip(&proofs)
                    .map(|(&entity, proof)| {
                        let brushes = document.entities[entity].brushes.iter().enumerate();
                        brushes
                            .zip(&proof.order[member])
                            .map(|((index, brush), order)| {
                                Shape::from_brush_ordered(index, brush, order)
                            })
                            .collect()
                    })
                    .collect();
                if linked_groups {
                    // Without the flag these brushes are out of this run's
                    // reach, solid or not.
                    report.not_solid += shapes
                        .iter()
                        .flatten()
                        .filter(|shape| shape.is_none())
                        .count();
                }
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
            matches.push(Some(proofs));
        }
        Self {
            selection,
            fates,
            matches,
            report,
        }
    }

    /// The document with the plan carried out. Nodes keep their ids, so
    /// the result pairs object for object with the document as read.
    fn apply(&self, document: &Document) -> Document {
        let mut edited = document.clone();
        for (entity, entity_fates) in edited.entities.iter_mut().zip(&self.fates) {
            if let Some(entity_fates) = entity_fates {
                rewrite::rewrite(entity, entity_fates);
            }
        }
        edited
    }
}

fn shapes_of(entity: &Entity) -> Vec<Option<Shape<'_>>> {
    entity
        .brushes
        .iter()
        .enumerate()
        .map(|(index, brush)| Shape::from_brush(index, brush))
        .collect()
}
