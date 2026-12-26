//! Running `prl-build`'s leak-only mode on one map, for `leaks` and `check`:
//! finding the binary, its warnings and refusal in its own words, and its
//! report with each seed as an entity of the map as read.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use glam::DVec3;
use serde_json::Value;

use super::args::Args;
use super::edit::Seams;
use super::input::Loaded;
use crate::binaries::{Helper, Overrides};
use crate::map::view::View;

/// What one run of the compiler said.
pub(super) struct Run {
    /// Each warning line, in order and repeated as printed, without the
    /// logger's own prefix.
    pub(super) warnings: Vec<String>,
    pub(super) outcome: Outcome,
}

pub(super) enum Outcome {
    /// The compiler rejects the map, with this message on one line.
    Rejected(String),
    Report(Report),
}

pub(super) struct Report {
    /// The probe for the map's outside lands in solid, so nothing was tested.
    pub(super) probe_in_solid: bool,
    pub(super) seeds: Vec<Seed>,
}

/// One point the compiler tested.
pub(super) struct Seed {
    pub(super) source: Source,
    pub(super) outcome: SeedOutcome,
    /// The way out, empty unless it leaks.
    pub(super) path: Vec<DVec3>,
    /// The see-through brushes the way out crosses, nearest the seed first.
    pub(super) see_through: Vec<SeeThroughBrush>,
}

/// A brush that closes nothing, by view index, and the texture that makes it
/// see-through.
pub(super) struct SeeThroughBrush {
    pub(super) brush: usize,
    pub(super) texture: String,
}

pub(super) enum Source {
    /// An entity of the map, by view index.
    Entity(usize),
    /// One of the points asked for, by its place among them.
    From(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SeedOutcome {
    Sealed,
    Leaks,
    /// The seed lies outside the map's brush bounds.
    Outside,
    Solid,
}

/// `--prl-build`, else a test's seam, else the binary beside this tool.
pub(super) fn resolve(args: &Args, seams: &Seams<'_>) -> Result<PathBuf, String> {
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

/// Run the leak-only mode on `map`, testing `from` too. `Err` when the
/// compiler could not be asked, or `verb` must ask it again.
pub(super) fn run(
    prl_build: &Path,
    map: &Loaded,
    view: &View<'_>,
    from: &[DVec3],
    verb: &str,
) -> Result<Run, String> {
    let mut command = Command::new(prl_build);
    command.arg(&map.file).arg("--leaks");
    for point in from {
        command
            .arg("--leak-from")
            .arg(format!("{},{},{}", point.x, point.y, point.z));
    }
    let output = command
        // The caller's filter could hide the warnings.
        .env("RUST_LOG", "warn")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("run {}: {error}", prl_build.display()))?;
    // The compiler read the file again; a save in between would pair its
    // entity numbers with the wrong objects, or explain its rejection.
    let unchanged =
        std::fs::read(&map.file).is_ok_and(|bytes| bytes == map.document.print().as_bytes());
    if !unchanged {
        return Err(format!(
            "the map changed while the compiler read it; run {verb} again"
        ));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let outcome = if output.status.success() {
        let report = serde_json::from_slice(&output.stdout)
            .map_err(|error| malformed(&error.to_string()))?;
        Outcome::Report(read(&report, view, from.len())?)
    } else {
        let failed = format!("{} failed ({})", prl_build.display(), output.status);
        let message = rejection(&stderr).ok_or_else(|| format!("{failed}: {}", stderr.trim()))?;
        if lacks_the_mode(&message) {
            return Err(format!(
                "{failed}: {message}; is it a prl-build from this SDK?"
            ));
        }
        Outcome::Rejected(message)
    };
    Ok(Run {
        warnings: stderr.lines().filter_map(warning).collect(),
        outcome,
    })
}

/// The message of a line the compiler's logger printed: `[WARN target]
/// message`, whose message may open with a tag of its own.
fn warning(line: &str) -> Option<String> {
    let logged = ["[WARN ", "[ERROR "]
        .iter()
        .find_map(|level| line.strip_prefix(level))?;
    let (_, message) = logged.split_once("] ")?;
    let message = ["[Compiler] ", "[Loader] ", "[LevelCompiler] "]
        .iter()
        .find_map(|tag| message.strip_prefix(tag))
        .unwrap_or(message);
    Some(message.to_string())
}

/// The compiler's error, its causes after it, on one line. `None` when it
/// ended without stating one.
fn rejection(stderr: &str) -> Option<String> {
    let (_, error) = stderr.rsplit_once("\nError: ").or_else(|| {
        stderr
            .split_once("Error: ")
            .filter(|(head, _)| head.is_empty())
    })?;
    let error = error.split("\nStack backtrace:").next().unwrap_or(error);
    let lines = error
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && *line != "Caused by:");
    let parts: Vec<&str> = lines
        .map(|line| match line.split_once(": ") {
            // Several causes are numbered.
            Some((number, cause)) if number.bytes().all(|byte| byte.is_ascii_digit()) => cause,
            _ => line,
        })
        .collect();
    Some(parts.join(": "))
}

/// Whether the compiler refused its command line, and so read no map: one
/// from another SDK may have no leak-only mode.
fn lacks_the_mode(message: &str) -> bool {
    ["--leaks", "--leak-from"]
        .iter()
        .any(|flag| message.ends_with(&format!(": {flag}")))
}

fn malformed(what: &str) -> String {
    format!("prl-build's leak report is malformed: {what}; is it a prl-build from this SDK?")
}

fn read(report: &Value, view: &View<'_>, points: usize) -> Result<Report, String> {
    let probe_in_solid = report["probe"] == "solid";
    let seeds = report["seeds"]
        .as_array()
        .ok_or_else(|| malformed("no seeds"))?;
    let entities: HashMap<u64, usize> = (0..view.entities.len())
        .map(|entity| (view.entities[entity].source as u64, entity))
        .collect();
    let seeds = seeds.iter().map(|record| {
        let source = match (record["entity"].as_u64(), record["from"].as_u64()) {
            (Some(number), _) => entity_numbered(&entities, view, number, record)?,
            (None, Some(point)) => Source::From(
                usize::try_from(point)
                    .ok()
                    .filter(|&point| point < points)
                    .ok_or_else(|| malformed("a --from out of range"))?,
            ),
            (None, None) => return Err(malformed("a seed with no source")),
        };
        let outcome = match record["outcome"].as_str().unwrap_or_default() {
            "sealed" => SeedOutcome::Sealed,
            "leaks" => SeedOutcome::Leaks,
            "outside" => SeedOutcome::Outside,
            "solid" => SeedOutcome::Solid,
            other => return Err(malformed(&format!("a seed with outcome `{other}`"))),
        };
        let path = record["path"]
            .as_array()
            .map(|points| points.iter().filter_map(point_of).collect())
            .unwrap_or_default();
        Ok(Seed {
            source,
            outcome,
            path,
            see_through: see_through_brushes(view, record)?,
        })
    });
    Ok(Report {
        probe_in_solid,
        seeds: seeds.collect::<Result<_, _>>()?,
    })
}

/// The map's entity a record names: the compiler numbers entities in file
/// order, as the document does, and names an entity with no classname
/// `unknown`. Any other disagreement is a compiler from another SDK.
fn entity_numbered(
    entities: &HashMap<u64, usize>,
    view: &View<'_>,
    number: u64,
    record: &Value,
) -> Result<Source, String> {
    entities
        .get(&number)
        .copied()
        .filter(|&entity| {
            let class = view.entity(entity).property("classname");
            record["classname"] == class.unwrap_or("unknown")
        })
        .map(Source::Entity)
        .ok_or_else(|| malformed(&format!("no entity {number} of its class")))
}

/// The see-through brushes a record lists, none when it has no such list.
/// Both programs number brushes in file order within their entity, so one the
/// map does not hold is a compiler from another SDK.
fn see_through_brushes(view: &View<'_>, record: &Value) -> Result<Vec<SeeThroughBrush>, String> {
    let listed = record["see_through"].as_array();
    let brushes = listed.into_iter().flatten().map(|entry| {
        let brush = view.brushes.iter().position(|brush| {
            let (entity, within) = brush.source;
            entry["entity"] == entity as u64 && entry["brush"] == within as u64
        });
        match (brush, entry["texture"].as_str()) {
            (Some(brush), Some(texture)) => Ok(SeeThroughBrush {
                brush,
                texture: texture.to_string(),
            }),
            _ => Err(malformed(&format!("no see-through brush {entry}"))),
        }
    });
    brushes.collect()
}

fn point_of(value: &Value) -> Option<DVec3> {
    match value.as_array()?.as_slice() {
        [x, y, z] => Some(DVec3::new(x.as_f64()?, y.as_f64()?, z.as_f64()?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_line_loses_its_prefixes_and_nothing_else() {
        assert_eq!(
            warning("[WARN prl::parse] [Compiler] entity 3 'light' [x] is odd").as_deref(),
            Some("entity 3 'light' [x] is odd")
        );
        assert_eq!(
            warning("[WARN prl::partition] Coplanar brush sides").as_deref(),
            Some("Coplanar brush sides")
        );
        assert_eq!(warning("Error: no map"), None);
    }

    #[test]
    fn a_compiler_without_the_mode_rejects_no_map() {
        assert!(lacks_the_mode("unexpected argument: --leaks"));
        assert!(!lacks_the_mode("entity 3 'light' has no reach"));
    }

    #[test]
    fn a_rejection_keeps_its_causes_on_one_line() {
        let stderr =
            "[WARN a] b\nError: failed to read\n\nCaused by:\n    0: no key\n    1: at 3\n";
        assert_eq!(
            rejection(stderr).as_deref(),
            Some("failed to read: no key: at 3")
        );
        assert_eq!(rejection("Error: one\n").as_deref(), Some("one"));
        assert_eq!(rejection("thread panicked\n"), None);
    }
}
