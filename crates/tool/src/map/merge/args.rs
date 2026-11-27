//! `map merge-brushes` argument parsing.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;
use std::path::PathBuf;

use crate::map::Failure;

#[derive(Debug, PartialEq)]
pub(super) struct MergeArgs {
    pub(super) map: PathBuf,
    /// Report what would change, write nothing, exit 1 if anything would.
    pub(super) check: bool,
    /// Merge inside TrenchBroom linked groups too.
    pub(super) linked_groups: bool,
    pub(super) json: bool,
}

pub(super) fn parse_args(args: Vec<OsString>) -> Result<MergeArgs, Failure> {
    let usage =
        |message: String| Failure::Usage(format!("{message}\n\nUSAGE:\n  {}", super::USAGE));
    let mut map = None;
    let mut check = false;
    let mut linked_groups = false;
    let mut json = false;
    for arg in args {
        match arg.to_str() {
            Some("--check") => check = true,
            Some("--linked-groups") => linked_groups = true,
            Some("--json") => json = true,
            Some(option) if option.starts_with('-') => {
                return Err(usage(format!("unknown merge-brushes option {option:?}")));
            }
            _ => {
                if map.replace(PathBuf::from(arg)).is_some() {
                    return Err(usage("merge-brushes takes exactly one map".to_string()));
                }
            }
        }
    }
    let map = map.ok_or_else(|| usage("merge-brushes needs a map file".to_string()))?;
    Ok(MergeArgs {
        map,
        check,
        linked_groups,
        json,
    })
}
