//! `clone`: copies of entities, brushes and groups, copy `i` moved by `i`
//! steps. Group and link ids follow TrenchBroom's Duplicate. A copy inside a
//! linked instance lands in every instance. A copy of a locked region, one
//! that nests a link, and one that exactly duplicates another object refuse.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::copies::Copier;
use super::grid_test::grid_test;
use super::rigid::{Parts, Verb, Work, expand, goes_within, land};
use super::{Seams, Session, exact_args, open, path_and_rest, stacked};
use crate::map::exact::{ExactMotion, Point, Q};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};
use crate::map::view::ObjectId;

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

    let motion = |number: u32| {
        let times = Q::from_integer(number.into());
        ExactMotion::translation(Point(step.0.clone().map(|value| value * &times)))
    };
    let work = expand(&mut session, &selected, &motion(1).approx());
    refuse_locked_regions(&mut session, &work);
    refuse_nested_links(&mut session, &work);
    let parts = Parts::of(&mut session, &work, Verb::Clone);
    // The first copy answers for all: a step that keeps one vertex on the
    // grid is a multiple of it.
    if session.problems.is_empty() {
        grid_test(&mut session, &parts, &motion(1), &grid);
    }
    if !session.problems.is_empty() {
        return session.finish(seams);
    }

    // What lies inside a whole instance that is copied too comes first, every
    // copy of it, so the instance's copy holds what every instance gains.
    let mut copier = Copier::new(&session);
    for inside in [true, false] {
        for number in 1..=count {
            let work = expand(&mut session, &selected, &motion(number).approx());
            let work: Vec<Work> = work
                .iter()
                .filter(|held| goes_within(&session.index, &work, held.object) == inside)
                .copied()
                .collect();
            let parts = copier.copy(&mut session, &work, number);
            land(&mut session, &parts, &sizes);
        }
    }
    if session.problems.is_empty() {
        stacked::refuse(&mut session, &copier, &sizes);
    }
    for node in &copier.outermost {
        let source = session.index.descriptor(copier.copies[node].source);
        session.pieces.push((*node, source.to_string()));
    }
    session.finish(seams)
}

/// A locked region is its author's; a copy of it would lock more of the map
/// than the author did.
fn refuse_locked_regions(session: &mut Session<'_>, work: &[Work]) {
    for held in work {
        if let Some(region) = session.locks.own(&session.index, held.object) {
            let problem = format!(
                "cloning {} would copy locked region `{region}`; no flag copies a locked region",
                session.describe(held.object)
            );
            session.problems.push(problem);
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
                let link = view.groups[inner].link_id.as_deref().unwrap_or_default();
                problems.push(format!(
                    "cloning {} would nest another instance of `link:{link}` in a linked group; \
                     clone it in TrenchBroom",
                    session.describe(held.object)
                ));
            } else if let Err(reason) = session.links.touch_instance(view.document, inner) {
                problems.push(reason);
            }
        }
    }
    session.problems.append(&mut problems);
}
