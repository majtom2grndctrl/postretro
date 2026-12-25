//! `leaks`: run `prl-build`'s leak-only mode on one map and report each seed
//! the outside reaches, by descriptor or point, with its regions, its path
//! out and the see-through brushes on it; `--pointfile` writes the first
//! path for TrenchBroom.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use glam::DVec3;
use serde_json::Value;

use super::args::Args;
use super::edit::Seams;
use super::json::{Fields, Json};
use super::{Refusal, loaded, path_and_terms, printed, usage};
use crate::binaries::{Helper, Overrides};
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

/// A brush that closes nothing, by view index, and the texture that makes it
/// see-through.
struct SeeThroughBrush {
    brush: usize,
    texture: String,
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
        resolve_prl_build(args, seams).map_err(|message| failure(Failure::Input(message)))?;
    let report = run_prl_build(&prl_build, Path::new(&map.file), &from);
    // The compiler read the file again; a save in between would pair its
    // entity numbers with the wrong objects, or explain its rejection.
    let unchanged =
        std::fs::read(&map.file).is_ok_and(|bytes| bytes == map.document.source().as_bytes());
    if !unchanged {
        return Err(failure(Failure::Input(
            "the map changed while the compiler read it; run leaks again".to_string(),
        )));
    }
    let report = report.map_err(|message| failure(Failure::Input(message)))?;
    if report["probe"] == "solid" {
        return Err(failure(Failure::Refused(
            "the map's outside probe lands in solid, so it cannot be tested for leaks: the \
             compiler probes a point past the corner of the map's bounds"
                .to_string(),
        )));
    }

    let index = Index::build(&map.document);
    let seeds = report["seeds"]
        .as_array()
        .ok_or_else(|| failure(Failure::Input(malformed("no seeds"))))?;
    let mut leaks = Vec::new();
    let mut skipped = Vec::new();
    let mut tested = 0;
    for record in seeds {
        let seed = match (record["entity"].as_u64(), record["from"].as_u64()) {
            (Some(entity), _) => entity_seed(&index, entity, record).map_err(failure)?,
            (None, Some(argument)) => Seed::From(
                *from
                    .get(argument as usize)
                    .ok_or_else(|| failure(Failure::Input(malformed("a --from out of range"))))?,
            ),
            (None, None) => {
                return Err(failure(Failure::Input(malformed("a seed with no source"))));
            }
        };
        let outcome = record["outcome"].as_str().unwrap_or_default();
        if !matches!(outcome, "sealed" | "leaks" | "outside" | "solid") {
            return Err(failure(Failure::Input(malformed(&format!(
                "a seed with outcome `{outcome}`"
            )))));
        }
        if outcome == "solid" {
            skipped.push(
                seed_fields(&index, &seed)
                    .with("reason", "lies in solid")
                    .build(),
            );
            continue;
        }
        tested += 1;
        if outcome == "sealed" {
            continue;
        }
        let at = match &seed {
            Seed::Entity(entity) => index.view.entities[*entity].origin.unwrap_or_default(),
            Seed::From(point) => *point,
        };
        let path = record["path"]
            .as_array()
            .map(|points| points.iter().filter_map(point_of).collect())
            .unwrap_or_default();
        let see_through = see_through_brushes(&index, record).map_err(failure)?;
        leaks.push(Leak {
            seed,
            at,
            outside: outcome == "outside",
            path,
            see_through,
        });
    }
    if tested == 0 {
        let why = if seeds.is_empty() {
            "the map holds no point entity to test from"
        } else {
            "every seed lies in solid"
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

fn point_of(value: &Value) -> Option<DVec3> {
    let array = value.as_array()?;
    match array.as_slice() {
        [x, y, z] => Some(DVec3::new(x.as_f64()?, y.as_f64()?, z.as_f64()?)),
        _ => None,
    }
}

fn malformed(what: &str) -> String {
    format!("prl-build's leak report is malformed: {what}; is it a prl-build from this SDK?")
}

/// `--prl-build`, else a test's seam, else the binary beside this tool.
fn resolve_prl_build(args: &Args, seams: &Seams<'_>) -> Result<PathBuf, String> {
    let mut overrides = Overrides::default();
    if let Some(path) = args.value("--prl-build") {
        overrides.absorb_only(
            Helper::PrlBuild.flag(),
            Some(&OsString::from(path)),
            &[Helper::PrlBuild],
        )?;
    } else if let Some(path) = &seams.prl_build {
        return Ok(path.clone());
    }
    overrides.resolve(Helper::PrlBuild)
}

/// Run the leak-only mode, with no stdin, and read its one JSON object. A
/// map the compiler rejects fails with the compiler's own message.
fn run_prl_build(prl_build: &Path, map: &Path, from: &[DVec3]) -> Result<Value, String> {
    let mut command = Command::new(prl_build);
    command.arg(map).arg("--leaks");
    for point in from {
        command
            .arg("--leak-from")
            .arg(format!("{},{},{}", point.x, point.y, point.z));
    }
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("run {}: {error}", prl_build.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("Error: "))
            .unwrap_or(stderr.trim());
        return Err(format!("the compiler rejects the map: {message}"));
    }
    serde_json::from_slice(&output.stdout).map_err(|error| malformed(&error.to_string()))
}

/// The map's entity a record names: the compiler numbers entities in file
/// order, as the document does, and names an entity with no classname
/// `unknown`. Any other disagreement is a compiler from another SDK.
fn entity_seed(index: &Index<'_>, entity: u64, record: &Value) -> Result<Seed, Failure> {
    let view = &index.view;
    let found = (0..view.entities.len())
        .find(|&candidate| view.entities[candidate].source as u64 == entity)
        .filter(|&candidate| {
            record["classname"]
                == view
                    .entity(candidate)
                    .property("classname")
                    .unwrap_or("unknown")
        });
    found
        .map(Seed::Entity)
        .ok_or_else(|| Failure::Input(malformed(&format!("no entity {entity} of its class"))))
}

/// The see-through brushes a record lists, none when it has no such list.
/// Both programs number brushes in file order within their entity, so one the
/// map does not hold is a compiler from another SDK.
fn see_through_brushes(index: &Index<'_>, record: &Value) -> Result<Vec<SeeThroughBrush>, Failure> {
    let Some(listed) = record["see_through"].as_array() else {
        return Ok(Vec::new());
    };
    listed
        .iter()
        .map(|entry| {
            let brush = index.view.brushes.iter().position(|brush| {
                let (entity, within) = brush.source;
                entry["entity"] == entity as u64 && entry["brush"] == within as u64
            });
            match (brush, entry["texture"].as_str()) {
                (Some(brush), Some(texture)) => Ok(SeeThroughBrush {
                    brush,
                    texture: texture.to_string(),
                }),
                _ => Err(Failure::Input(malformed(&format!(
                    "no see-through brush {entry}"
                )))),
            }
        })
        .collect()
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
