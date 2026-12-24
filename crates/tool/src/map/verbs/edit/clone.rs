//! `clone`: copies of entities, brushes and groups, copy `i` moved by `i`
//! steps. Group and link ids follow TrenchBroom's Duplicate, or with
//! `--linked` its Create Linked Duplicate. A copy inside a
//! linked instance lands in every instance. A copy of a locked region, one
//! that nests a link, and one that exactly duplicates another object refuse.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod linked;

use super::copies::Copier;
use super::grid_test::grid_test;
use super::rigid::{Parts, Verb, Work, expand, land};
use super::{Seams, Session, exact_args, open, path_and_rest, reach, stacked};
use crate::map::blocked::Blocked;
use crate::map::exact::{ExactMotion, Point, Q};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::ObjectId;

/// The most copies of its selection one run makes: a longer row is a slip.
const MOST_COPIES: u32 = 100_000;

pub(super) fn clone(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, terms) = path_and_rest(args, "clone")?;
    if terms.is_empty() {
        return Err(usage("clone needs a selection"));
    }
    let step = args
        .value("--by")
        .ok_or_else(|| usage("clone needs --by x,y,z, the step from each copy to the next"))?;
    let step = exact_args::point("clone", step)?;
    let count = match args.value("--count") {
        None => 1,
        Some(text) => text
            .parse::<u32>()
            .ok()
            .filter(|&count| count > 0)
            .ok_or_else(|| {
                usage(format!(
                    "clone: --count takes a whole number of copies above 0, not `{text}`"
                ))
            })?,
    };
    let grid = exact_args::grid("clone", args.value("--grid"))?;

    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;
    // A resolved note is not copied.
    session.resolve()?;

    let motion = |number: u32| {
        let times = Q::from_integer(number.into());
        ExactMotion::translation(Point(step.0.clone().map(|value| value * &times)))
    };
    let work = expand(&mut session, &selected, &motion(1).approx());
    refuse_locked_regions(&mut session, &work);
    refuse_nested_links(&mut session, &work);
    let linked = args.switch("--linked");
    if linked {
        linked::refuse(&mut session, &work);
    }
    let mut parts = Parts::of(&mut session, &selected, &work, Verb::Clone);
    let run = &session.run;
    parts.points.retain(|part| run.entity(part.id).is_some());
    parts.brushes.retain(|part| run.brush(part.id).is_some());
    // The first copy answers for all: a step that keeps one vertex on the
    // grid is a multiple of it.
    if session.problems.is_empty() {
        grid_test(&mut session, &parts, &motion(1), &grid);
        reach::refuse_row(&mut session, &parts, &step, count);
    }
    if !session.problems.is_empty() {
        return session.finish(seams);
    }
    // Copies that do not step stack on each other, the first two as the rest.
    let count = if step.is_zero() { count.min(2) } else { count };
    if count > MOST_COPIES {
        session.problems.push(format!(
            "--count {count} is past {MOST_COPIES}, the most copies one clone makes"
        ));
        return session.finish(seams);
    }

    // What lies inside an instance comes first, with its counterparts, every
    // copy of it: a copied instance then holds what every instance gains.
    let view = &session.index.view;
    let inside = |held: &Work| {
        let mut around = view.enclosing_groups(held.object);
        around.any(|group| session.links.is_instance(group))
    };
    let (members, others): (Vec<Work>, Vec<Work>) = work.iter().partition(|held| inside(held));
    if !linked {
        linked::note_unlinked(&mut session, &work);
    }
    let mut copier = Copier::new(&mut session, linked);
    for work in [members, others] {
        if work.is_empty() {
            continue;
        }
        for number in 1..=count {
            let motion = motion(number).approx();
            let work: Vec<Work> = work.iter().map(|held| held.by(&motion)).collect();
            let parts = copier.copy(&mut session, &work, number);
            reach::refuse_gained(&mut session, &parts);
            land(&mut session, &parts, &sizes);
            // The first copy to refuse answers for the row.
            if !session.problems.is_empty() {
                break;
            }
        }
        copier.settle(&mut session);
    }
    if session.problems.is_empty() {
        stacked::refuse(&mut session, &copier, &sizes);
    }
    for (node, source) in copier.sourced() {
        let source = session.index.descriptor(source);
        session.pieces.push((node, source.to_string()));
    }
    let copies = copier.copies.iter();
    session.copied = copies.map(|(&node, copy)| (node, copy.source)).collect();
    session.finish(seams)
}

/// A locked region is its author's; a copy of it would lock more of the map
/// than the author did.
fn refuse_locked_regions(session: &mut Session<'_>, work: &[Work]) {
    for held in work {
        if let Some(region) = session.locks.own(&session.index, held.object) {
            let object = session.describe(held.object);
            let blocked = Blocked::CopiesLockedRegion { object, region };
            session.problems.push(blocked.to_string());
        }
    }
}

/// Refuse a copy that holds an instance of a link inside an instance of
/// another: the tool cannot prove nested links. Every other instance copied
/// must still prove a copy on the result.
fn refuse_nested_links(session: &mut Session<'_>, work: &[Work]) {
    let view = &session.index.view;
    let mut problems = Vec::new();
    for held in work {
        let ObjectId::Group(group) = held.object else {
            continue;
        };
        for inner in 0..view.groups.len() {
            let object = ObjectId::Group(inner);
            let copied = inner == group || session.index.contains(group, object);
            if !copied || !session.links.is_instance(inner) {
                continue;
            }
            let nested = view
                .enclosing_groups(object)
                .any(|outer| session.links.is_instance(outer));
            if nested {
                let link = view.groups[inner].link_id.clone().unwrap_or_default();
                let (object, inner) = (session.describe(held.object), session.describe(object));
                let blocked = Blocked::CopyNests {
                    object,
                    link,
                    inner,
                };
                problems.push(blocked.to_string());
            } else if let Err(reason) = session.links.touch_instance(view.document, inner) {
                problems.push(reason);
            }
        }
    }
    session.problems.append(&mut problems);
}
