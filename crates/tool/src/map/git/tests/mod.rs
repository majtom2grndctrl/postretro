//! Real git, stopped over maps in temp repositories.
//!
//! See: context/lib/testing_guide.md

pub(crate) mod bench;
mod commands;
mod common;
mod notice;
mod refusals;
mod stops;

use super::stop;
use super::stop::Stop;
use crate::map::query::diff::tests::fixtures::{cube, light, map, ws};
use bench::Bench;

/// Where the tests keep their map: a project below the repository's root,
/// and a name with a space.
const KEEP: &str = "mod/maps/keep hall.map";

/// A map of one brush and two lights, each light of the brightness given.
fn lit(first: u32, second: u32) -> String {
    let lamp = |x, brightness: u32| light([x, 4.0, 40.0], &[("light", &brightness.to_string())]);
    map(&[
        ws(&[cube([0.0; 3], 16.0)]),
        lamp(4.0, first),
        lamp(8.0, second),
    ])
}

/// The three versions of a stop: each side sets one light.
fn versions() -> [String; 3] {
    [lit(300, 300), lit(200, 300), lit(300, 100)]
}

/// The stop over [`KEEP`], after a check that reading it changed nothing git
/// holds.
fn read(bench: &Bench) -> Result<Stop, String> {
    let before = bench.state();
    let found = stop(&bench.path(KEEP));
    assert_eq!(bench.state(), before, "reading a stop changed the index");
    found
}

fn stopped(bench: &Bench) -> Stop {
    read(bench).unwrap_or_else(|refusal| panic!("{refusal}"))
}

fn refused(bench: &Bench) -> String {
    match read(bench) {
        Ok(_) => panic!("git stopped over the map, and the merge can go on"),
        Err(refusal) => refusal,
    }
}

/// The common versions, by name and text.
fn bases(stop: &Stop) -> Vec<(&str, Option<&str>)> {
    (stop.bases.iter())
        .map(|base| (base.name.as_str(), base.text.as_deref()))
        .collect()
}
