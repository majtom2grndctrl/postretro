//! `move`: point entities, brush entities, brushes and groups, by a vector,
//! with texture lock always on. A moved group's `_tb_transformation`, and
//! every nested group's, composes the translation. A texture whose size the
//! lock cannot find warns. Inside a linked instance each copy's faces take
//! the moved face carried into the copy's frame, as TrenchBroom's sync
//! writes them.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::rigid::{Parts, Verb, carry, expand};
use super::{Seams, Session, open, path_and_rest};
use crate::map::edit::ops::typed_vector;
use crate::map::merge::linked::Motion;
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};

pub(super) fn move_(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "move")?;
    // The vector is the last word, `x,y,z`; its commas tell it from a
    // selection term.
    let delta = match terms.pop() {
        Some(text) if text.contains(',') => {
            typed_vector(&text).map_err(|reason| usage(format!("move: {reason}")))?
        }
        Some(text) => {
            return Err(usage(format!(
                "move needs a selection and a vector x,y,z last, not `{text}`"
            )));
        }
        None => return Err(usage("move needs a selection and a vector x,y,z")),
    };
    if terms.is_empty() {
        return Err(usage("move needs a selection and a vector x,y,z"));
    }
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;

    let work = expand(&mut session, &selected, &Motion::shift(delta));
    let parts = Parts::of(&mut session, &selected, &work, Verb::Move);
    carry(&mut session, &work, &parts, &sizes);
    session.finish(seams)
}
