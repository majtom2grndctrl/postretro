//! `rotate` and `mirror`: point entities, brush entities, brushes and
//! groups turned by quarter turns about the vertical, or flipped across an
//! axis plane, about `--about` or where TrenchBroom puts the pivot. Texture
//! lock, facing, linked copies, locks and the grid test are the rigid path's
//! (`rigid`).
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::{DMat3, DVec3};
use num_traits::Zero;

use super::exact_args::{coordinate_text, grid, number, point, point_text};
use super::grid_test::grid_test;
use super::rigid::{Parts, Verb, carry, expand};
use super::{Seams, Session, open, path_and_rest, pivot, reach};
use crate::map::exact::{ExactMotion, Point, Q};
use crate::map::index::Index;
use crate::map::merge::linked::Motion;
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::ObjectId;

const AXES: [&str; 3] = ["x", "y", "z"];

pub(super) fn rotate(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "rotate")?;
    let linear = last_word(
        &mut terms,
        "rotate needs a selection, then 90, 180 or 270",
        |word| {
            Some(match word {
                "90" => DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z),
                "180" => DMat3::from_cols(DVec3::NEG_X, DVec3::NEG_Y, DVec3::Z),
                "270" => DMat3::from_cols(DVec3::NEG_Y, DVec3::X, DVec3::Z),
                _ => return None,
            })
        },
    )?;
    let about = args
        .value("--about")
        .map(|typed| point("rotate: --about", typed))
        .transpose()?;
    let turn = Turn {
        verb: Verb::Rotate,
        linear,
        about,
        grid: grid("rotate", args.value("--grid"))?,
    };
    turn.run(args, seams, &path, &terms, |index, selected, grid| {
        let pivot = pivot::of_rotate(index, selected, grid)?;
        let note = format!(
            "turned about {} (TrenchBroom's default pivot); --about sets another",
            point_text(&pivot)
        );
        Some((pivot, note))
    })
}

pub(super) fn mirror(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "mirror")?;
    let axis = last_word(
        &mut terms,
        "mirror needs a selection, then an axis x, y or z",
        |word| AXES.iter().position(|&axis| axis == word),
    )?;
    let about = args
        .value("--about")
        .map(|typed| number("mirror: --about", typed))
        .transpose()?
        .map(|coordinate| {
            let mut on_plane = Point([Q::zero(), Q::zero(), Q::zero()]);
            on_plane.0[axis] = coordinate;
            on_plane
        });
    let mut flip = DVec3::ONE;
    flip[axis] = -1.0;
    let turn = Turn {
        verb: Verb::Mirror,
        linear: DMat3::from_diagonal(flip),
        about,
        grid: grid("mirror", args.value("--grid"))?,
    };
    turn.run(args, seams, &path, &terms, |index, selected, grid| {
        let on_plane = pivot::of_mirror(index, selected, grid)?;
        let note = format!(
            "mirrored across {} = {} (TrenchBroom's default plane); --about sets another",
            AXES[axis],
            coordinate_text(&on_plane.0[axis])
        );
        Some((on_plane, note))
    })
}

/// What `read` makes of the last word, taken off `terms`, which must leave
/// a selection.
fn last_word<T>(
    terms: &mut Vec<String>,
    needs: &str,
    read: impl Fn(&str) -> Option<T>,
) -> Result<T, Refusal> {
    let word = terms.pop().ok_or_else(|| usage(needs))?;
    let found = read(&word).ok_or_else(|| usage(format!("{needs}, not `{word}`")))?;
    if terms.is_empty() {
        return Err(usage(needs));
    }
    Ok(found)
}

/// One turn or flip, as typed.
struct Turn {
    verb: Verb,
    linear: DMat3,
    /// `None` takes TrenchBroom's.
    about: Option<Point>,
    grid: Option<Q>,
}

impl Turn {
    /// Carry the selection. `default` gives the pivot a run without
    /// `--about` takes, from the whole selection as read, and the note that
    /// states it.
    fn run(
        self,
        args: &Args,
        seams: &Seams<'_>,
        path: &str,
        terms: &[String],
        default: impl Fn(&Index<'_>, &[ObjectId], &Option<Q>) -> Option<(Point, String)>,
    ) -> Result<Output, Refusal> {
        let opening = open(path)?;
        let sizes = TextureSizes::for_map(std::path::Path::new(path));
        let mut session = Session::new(&opening, args);
        let selected = session.select(terms, args.all)?;
        let pivot = match self.about {
            Some(about) => about,
            None => match default(&session.index, &selected, &self.grid) {
                Some((pivot, note)) => {
                    session.notes.notes.push(note);
                    pivot
                }
                None => {
                    // An object no motion carries says so itself.
                    let work = expand(&mut session, &selected, &Motion::shift(DVec3::ZERO));
                    Parts::of(&mut session, &selected, &work, self.verb);
                    if session.problems.is_empty() {
                        session.problems.push(
                            "the selection holds nothing to take a pivot from; pass --about"
                                .to_string(),
                        );
                    }
                    return session.finish(seams);
                }
            },
        };
        let turning = ExactMotion::turning(&self.linear).expect("a turn between axes");
        let shift = pivot.sub(&turning.vector(&pivot));
        let motion = turning.shifted_by(shift);

        let work = expand(&mut session, &selected, &motion.approx());
        let parts = Parts::of(&mut session, &selected, &work, self.verb);
        grid_test(&mut session, &parts, &motion, &self.grid);
        reach::refuse_landing(&mut session, &parts);
        carry(&mut session, &work, &parts, &sizes);
        session.finish(seams)
    }
}
