//! `leaks`: run `prl-build`'s leak-only mode on one map and report each seed
//! the outside reaches, by descriptor or point, with its regions, its path
//! out and the see-through brushes on it; `--pointfile` writes the first
//! path for TrenchBroom.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::path::Path;

use glam::DVec3;

use super::args::Args;
use super::edit::Seams;
use super::input::{loaded, path_and_terms};
use super::json::{Fields, Json};
use super::printed;
use super::prl_build::{self, Outcome, SeeThroughBrush, SeedOutcome, Source};
use super::refusal::{Refusal, usage};
use crate::map::index::Index;
use crate::map::index::number;
use crate::map::output::{Failure, Output};
use crate::map::query::regions_json;
use crate::map::view::ObjectId;

/// What one seed is: an entity of the map, by view index, or a `--from`
/// point.
enum Seed {
    Entity(usize),
    From(DVec3),
}

/// One seed the outside reaches.
struct Leak {
    seed: Seed,
    /// Where a point file starts: the entity's origin, or the point.
    at: DVec3,
    /// The seed lies outside the map's brush bounds, so it has no path.
    outside: bool,
    path: Vec<DVec3>,
    /// The see-through brushes the way out crosses, nearest the seed first.
    see_through: Vec<SeeThroughBrush>,
}

pub(super) fn leaks(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, rest) = path_and_terms(args, "leaks", false)?;
    if !rest.is_empty() {
        return Err(usage("leaks takes one map and no selection"));
    }
    let from: Vec<DVec3> = args
        .valued
        .iter()
        .filter(|(name, _)| *name == "--from")
        .map(|(_, value)| {
            parse_point(value).ok_or_else(|| {
                usage(format!(
                    "--from takes a point x,y,z of three numbers, not `{value}`"
                ))
            })
        })
        .collect::<Result<_, _>>()?;
    let input = loaded(&path, false)?;
    let map = &input.maps[0];
    let failure = |failure: Failure| Refusal::failure(Some(map.file.clone()), failure);
    let prl_build =
        prl_build::resolve(args, seams).map_err(|message| failure(Failure::Input(message)))?;
    let index = Index::build(&map.document);
    let run = prl_build::run(&prl_build, map, &index.view, &from, "leaks")
        .map_err(|message| failure(Failure::Input(message)))?;
    let report = match run.outcome {
        Outcome::Report(report) => report,
        Outcome::Rejected(message) => {
            return Err(failure(Failure::Input(format!(
                "the compiler rejects the map: {message}"
            ))));
        }
    };
    if report.probe_in_solid {
        return Err(failure(Failure::Refused(
            "the map's outside probe lands in solid, so it cannot be tested for leaks: the \
             compiler probes a point past the corner of the map's bounds"
                .to_string(),
        )));
    }

    let mut leaks = Vec::new();
    let mut skipped = Vec::new();
    let tested = report
        .seeds
        .iter()
        .filter(|seed| seed.outcome != SeedOutcome::Solid)
        .count();
    let has_seeds = !report.seeds.is_empty();
    for record in report.seeds {
        let seed = match record.source {
            Source::Entity(entity) => Seed::Entity(entity),
            Source::From(argument) => Seed::From(from[argument]),
        };
        match record.outcome {
            SeedOutcome::Sealed => continue,
            SeedOutcome::Solid => {
                skipped.push(
                    seed_fields(&index, &seed)
                        .with("reason", "lies in solid")
                        .build(),
                );
                continue;
            }
            SeedOutcome::Leaks | SeedOutcome::Outside => {}
        }
        let at = match &seed {
            Seed::Entity(entity) => index.view.entities[*entity].origin.unwrap_or_default(),
            Seed::From(point) => *point,
        };
        leaks.push(Leak {
            seed,
            at,
            outside: record.outcome == SeedOutcome::Outside,
            path: record.path,
            see_through: record.see_through,
        });
    }
    if tested == 0 {
        let why = if has_seeds {
            "every seed lies in solid"
        } else {
            "the map holds no point entity to test from"
        };
        return Err(failure(Failure::Refused(format!(
            "{why}; pass --from x,y,z inside each room to test"
        ))));
    }

    let mut notes = Vec::new();
    let pointfile = if args.switch("--pointfile") {
        write_pointfile(Path::new(&map.file), &leaks, &mut notes)
    } else {
        None
    };

    let out = Fields::new()
        .with("file", map.file.as_str())
        .with(
            "leaks",
            Json::Array(leaks.iter().map(|leak| leak_json(&index, leak)).collect()),
        )
        .with("skipped", Json::Array(skipped))
        .with("pointfile", pointfile)
        .with("notes", notes)
        .build();
    let code = i32::from(!leaks.is_empty());
    if args.json {
        return Ok(printed(code, out.to_json(), String::new()));
    }
    Ok(printed(code, out.to_text(), String::new()))
}

/// `x,y,z`: three finite numbers.
fn parse_point(value: &str) -> Option<DVec3> {
    let parts: Vec<f64> = value
        .split(',')
        .map(|part| part.trim().parse::<f64>().ok().filter(|n| n.is_finite()))
        .collect::<Option<_>>()?;
    match parts.as_slice() {
        &[x, y, z] => Some(DVec3::new(x, y, z)),
        _ => None,
    }
}

/// How a record names its seed: `seed`, the entity's descriptor, or `from`,
/// the point.
fn seed_fields(index: &Index<'_>, seed: &Seed) -> Fields {
    match seed {
        Seed::Entity(entity) => Fields::new()
            .with(
                "seed",
                Json::descriptor(index.descriptor(ObjectId::Entity(*entity))),
            )
            .with("from", Json::Null),
        Seed::From(point) => Fields::new()
            .with("seed", Json::Null)
            .with("from", Json::point(*point)),
    }
}

fn leak_json(index: &Index<'_>, leak: &Leak) -> Json {
    let regions = match leak.seed {
        Seed::Entity(entity) => regions_json(index, ObjectId::Entity(entity)),
        Seed::From(point) => Json::Array(
            index
                .meta
                .regions_holding(&index.view, point)
                .into_iter()
                .map(|region| Json::descriptor(index.descriptor(index.meta.regions[region].object)))
                .collect(),
        ),
    };
    let mut fields = seed_fields(index, &leak.seed);
    fields.push("regions", regions);
    fields.push("outside", leak.outside);
    fields.push(
        "path",
        Json::Array(leak.path.iter().map(|&point| Json::point(point)).collect()),
    );
    if !leak.see_through.is_empty() {
        let brushes = leak.see_through.iter().map(|crossed| {
            Fields::new()
                .with(
                    "brush",
                    Json::descriptor(index.descriptor(ObjectId::Brush(crossed.brush))),
                )
                .with("texture", crossed.texture.as_str())
                .build()
        });
        fields.push("see_through", Json::Array(brushes.collect()));
    }
    fields.build()
}

/// Write `<map>.pts` beside the map: the first leak that has a path, from
/// its seed out, one `x y z` line per point, as TrenchBroom's Load Point
/// File reads. With no path it writes none, and notes why. A write that
/// fails is noted too: the leaks still report.
fn write_pointfile(map: &Path, leaks: &[Leak], notes: &mut Vec<String>) -> Option<String> {
    let pointfile = map.with_extension("pts");
    let shown = pointfile.display().to_string();
    let Some(leak) = leaks.iter().find(|leak| !leak.path.is_empty()) else {
        let kept = if pointfile.exists() {
            format!("; {shown} is left in place from an earlier run")
        } else {
            String::new()
        };
        if !leaks.is_empty() {
            notes.push(format!(
                "no leak has a path to write: each leaking seed lies in the void or at its edge, or no brush of the map is solid{kept}"
            ));
        } else if !kept.is_empty() {
            notes.push(format!("no leak has a path to write{kept}"));
        }
        return None;
    };
    let mut text = String::new();
    for point in std::iter::once(&leak.at).chain(&leak.path) {
        text.push_str(&format!(
            "{} {} {}\n",
            number::coordinate(point.x),
            number::coordinate(point.y),
            number::coordinate(point.z)
        ));
    }
    match std::fs::write(&pointfile, text) {
        Ok(()) => Some(shown),
        Err(error) => {
            let kept = if pointfile.is_file() {
                format!("; {shown} still holds an earlier run's path")
            } else {
                String::new()
            };
            notes.push(format!("could not write {shown}: {error}{kept}"));
            None
        }
    }
}
