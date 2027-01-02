//! Real git, stopped over maps in temp repositories.
//!
//! See: context/lib/testing_guide.md

pub(crate) mod bench;
mod commands;
mod common;
mod notice;
mod refusals;
mod stops;

use std::collections::BTreeMap;
use std::path::Path;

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
    refused_at(bench, KEEP)
}

/// Why `file` cannot be merged, after a check that `merge` over it says so
/// and changes neither a map nor git's index.
fn refused_at(bench: &Bench, file: &str) -> String {
    let held = || {
        let folder = std::fs::read_dir(bench.path("mod/maps")).expect("the maps");
        let maps = folder.map(|entry| {
            let path = entry.expect("a map").path();
            let bytes = std::fs::read(&path).expect("a map reads");
            (path, bytes)
        });
        (bench.state(), maps.collect::<BTreeMap<_, _>>())
    };
    let before = held();
    let refusal = match stop(&bench.path(file)) {
        Ok(_) => panic!("git stopped over the map, and the merge can go on"),
        Err(refusal) => refusal,
    };
    merge_refuses(&bench.path(file), &refusal);
    assert_eq!(held(), before, "a refused merge wrote");
    refusal
}

/// `merge` over `map` prints `refusal` and exits 1.
fn merge_refuses(map: &Path, refusal: &str) {
    let output = crate::map::execute(vec!["merge".into(), map.into()]);
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(output.stdout, "");
    let said = format!("postretro map: {}: {refusal}", map.display());
    assert!(output.stderr.starts_with(&said), "{refusal}: {output:?}");
}

/// The common versions, by name and text.
fn bases(stop: &Stop) -> Vec<(&str, Option<&str>)> {
    (stop.bases.iter())
        .map(|base| (base.name.as_str(), base.text.as_deref()))
        .collect()
}
