//! `measure-memory` argument parsing. Every refusal that needs no file lives
//! here, so a bad argument fails before any check reads the disk.
//!
//! See: context/lib/rendering_pipeline.md §12 (Memory Accounting, One command)

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use crate::binaries::{Helper, Overrides};
use crate::engine_trees::INSTALL_ROOT_FLAG;
use crate::flag::match_flag;
use crate::project::ProjectLocation;

/// The only helper the verb drives is the authoring engine, as for `run`.
const HELPERS: &[Helper] = &[Helper::AuthoringEngine];

/// The process sampler's default cadence (plan of record, Sampler cadence).
pub(super) const DEFAULT_SAMPLE_EVERY: Duration = Duration::from_secs(1);
/// Bounds on `--sample-every`: faster than 0.1 s costs more than it tells.
/// Slower than a minute, a sample may pair with a snapshot up to a minute
/// away, too far apart to read as one moment.
const MIN_SAMPLE_EVERY_S: f64 = 0.1;
const MAX_SAMPLE_EVERY_S: f64 = 60.0;

#[derive(Debug, Clone)]
pub(super) struct MeasureArgs {
    /// The level, a path from the working directory
    /// (`content/<mod>/maps/<name>.prl` from the project root), as the engine
    /// reads a map argument.
    pub(super) map: PathBuf,
    /// A route used unchanged; `None` generates one.
    pub(super) route: Option<PathBuf>,
    /// Walk steps for the generated route; `None` takes the generator's
    /// default. Refused beside `--route`, which is played unchanged.
    pub(super) route_steps: Option<usize>,
    /// The folder each launch's own run folder is made in.
    pub(super) out: Option<PathBuf>,
    pub(super) sample_every: Duration,
    pub(super) install_root: Option<PathBuf>,
    pub(super) location: ProjectLocation,
    pub(super) binaries: Overrides,
}

pub(super) fn parse_args(args: Vec<OsString>) -> Result<MeasureArgs, String> {
    let mut map = None;
    let mut route = None;
    let mut route_steps = None;
    let mut out = None;
    let mut sample_every = None;
    let mut install_root = None;
    let mut location = ProjectLocation::default();
    let mut binaries = Overrides::default();
    let mut index = 0;

    while index < args.len() {
        let token = args[index]
            .to_str()
            .ok_or_else(|| usage("measure-memory arguments must be valid UTF-8"))?;
        let next = args.get(index + 1);
        let consumed = binaries
            .absorb_only(token, next, HELPERS)
            .map_err(|error| usage(&error))?;
        if consumed > 0 {
            index += consumed;
            continue;
        }
        let consumed = location
            .absorb(token, next)
            .map_err(|error| usage(&error))?;
        if consumed > 0 {
            index += consumed;
            continue;
        }
        let mut path_of = |flag: &str| -> Result<Option<PathBuf>, String> {
            let Some(matched) = match_flag(token, next, flag) else {
                return Ok(None);
            };
            index += matched.tokens;
            matched
                .value
                .map(|value| Some(PathBuf::from(value.into_owned())))
                .ok_or_else(|| usage(&format!("{flag} requires a value")))
        };
        if let Some(value) = path_of("--route")? {
            set_once(&mut route, value, "--route")?;
        } else if let Some(value) = path_of("--route-steps")? {
            let steps = parse_route_steps(&value.to_string_lossy())?;
            set_once(&mut route_steps, steps, "--route-steps")?;
        } else if let Some(value) = path_of("--out")? {
            set_once(&mut out, value, "--out")?;
        } else if let Some(value) = path_of(INSTALL_ROOT_FLAG)? {
            set_once(&mut install_root, value, INSTALL_ROOT_FLAG)?;
        } else if let Some(value) = path_of("--sample-every")? {
            let seconds = parse_sample_every(&value.to_string_lossy())?;
            set_once(&mut sample_every, seconds, "--sample-every")?;
        } else if token.starts_with('-') {
            return Err(usage(&format!("unknown measure-memory option {token:?}")));
        } else {
            if map.replace(PathBuf::from(token)).is_some() {
                return Err(usage("measure-memory takes exactly one level path"));
            }
            index += 1;
        }
    }

    if route.is_some() && route_steps.is_some() {
        return Err(usage(
            "--route-steps shapes a generated route; a --route is played unchanged",
        ));
    }

    Ok(MeasureArgs {
        map: map.ok_or_else(|| usage("measure-memory requires a level path"))?,
        route,
        route_steps,
        out,
        sample_every: sample_every.unwrap_or(DEFAULT_SAMPLE_EVERY),
        install_root,
        location,
        binaries,
    })
}

fn parse_sample_every(value: &str) -> Result<Duration, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|seconds| (MIN_SAMPLE_EVERY_S..=MAX_SAMPLE_EVERY_S).contains(seconds))
        .map(Duration::from_secs_f64)
        .ok_or_else(|| {
            usage(&format!(
                "--sample-every expects seconds from {MIN_SAMPLE_EVERY_S} to {MAX_SAMPLE_EVERY_S}, got {value:?}"
            ))
        })
}

fn parse_route_steps(value: &str) -> Result<usize, String> {
    value
        .parse::<usize>()
        .ok()
        .filter(|steps| *steps >= 1)
        .ok_or_else(|| {
            usage(&format!(
                "--route-steps expects a step count of at least 1, got {value:?}"
            ))
        })
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<(), String> {
    if slot.replace(value).is_some() {
        return Err(usage(&format!("{flag} given twice")));
    }
    Ok(())
}

/// A raw literal, like the tool's `HELP`, so the indentation survives.
const OPTIONS: &str = r"  --route <poses>        a camera route to play unchanged; default: generate
                         the far-point route generate-camera-route writes
  --route-steps <n>      walk steps for the generated route, at least 1;
                         default: generate-camera-route's (2000)
  --out <dir>            an existing folder; each launch makes its own run
                         folder inside it; default: the working directory
  --sample-every <s>     the process sampler's cadence, 0.1 to 60; default 1
  --install-root <dir>   the install holding core/ and tools/
  --project <dir> | --manifest <path>
  --engine <path>        the authoring engine; default: beside this tool";

pub(super) fn usage(message: &str) -> String {
    format!(
        "{message}\n\nUsage: postretro measure-memory <map.prl> [--route <poses> | --route-steps <n>] [--out <dir>] \
         [--sample-every <s>] [{INSTALL_ROOT_FLAG} <dir>]\n\n<map.prl> is a path from the working \
         directory inside the mod folder (content/<mod>/maps/<name>.prl from the project root).\n\nOptions:\n{OPTIONS}"
    )
}
