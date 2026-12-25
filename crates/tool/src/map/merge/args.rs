//! `map merge-brushes` argument parsing.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;
use std::path::PathBuf;

use crate::map::verbs::args::no_value;

#[derive(Debug, PartialEq)]
pub(super) enum Command {
    /// Print the usage and exit 0.
    Help,
    Merge(MergeArgs),
}

#[derive(Debug, PartialEq)]
pub(super) struct MergeArgs {
    pub(super) map: PathBuf,
    /// Report what would change, write nothing, exit 1 if anything would.
    pub(super) check: bool,
    /// Merge inside TrenchBroom linked groups too.
    pub(super) linked_groups: bool,
    pub(super) json: bool,
}

/// The command the arguments ask for, or what is wrong with them.
pub(super) fn parse_args(args: Vec<OsString>) -> Result<Command, String> {
    let mut map = None;
    let mut check = false;
    let mut linked_groups = false;
    let mut json = false;
    for arg in args {
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(Command::Help),
            Some("--check") => check = true,
            Some("--linked-groups") => linked_groups = true,
            Some("--json") => json = true,
            Some(option) if option.starts_with('-') => {
                if let Some((switch, _)) = option.split_once('=')
                    && ["--help", "-h", "--check", "--linked-groups", "--json"].contains(&switch)
                {
                    return Err(no_value("merge-brushes", switch));
                }
                return Err(format!("unknown merge-brushes option {option:?}"));
            }
            _ => {
                if map.replace(PathBuf::from(arg)).is_some() {
                    return Err("merge-brushes takes exactly one map".to_string());
                }
            }
        }
    }
    let map = map.ok_or("merge-brushes needs a map file")?;
    Ok(Command::Merge(MergeArgs {
        map,
        check,
        linked_groups,
        json,
    }))
}
