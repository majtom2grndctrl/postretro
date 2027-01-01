//! Which prefab file an `extract` writes, by its options.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::{DMat3, DVec3};

use super::super::super::exact_args;
use crate::map::exact::ExactMotion;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};

pub(super) enum Asked {
    New {
        name: String,
        pivot: DVec3,
    },
    /// The one the group is an instance of, over its file.
    Overwrite,
    /// The one the group is named for, which has no file.
    Adopt,
}

impl Asked {
    pub(super) fn read(args: &Args) -> Result<Self, Refusal> {
        let (name, pivot) = (args.value("--name"), args.value("--pivot"));
        let named = name.or(pivot).is_some();
        match (args.switch("--overwrite"), args.switch("--adopt")) {
            (true, true) => {
                return Err(usage(
                    "extract takes --overwrite, which saves an instance over its prefab's file, \
                     or --adopt, which makes that file where there is none, and not both",
                ));
            }
            (true, false) if named => {
                return Err(usage(
                    "extract --overwrite saves an instance over its own prefab, in that prefab's \
                     frame, so it takes neither --name nor --pivot",
                ));
            }
            (false, true) if named => {
                return Err(usage(
                    "extract --adopt makes the missing file of the prefab an instance is named \
                     for, in the frame it stands in, so it takes neither --name nor --pivot",
                ));
            }
            (true, false) => return Ok(Self::Overwrite),
            (false, true) => return Ok(Self::Adopt),
            (false, false) => {}
        }
        let name = name.ok_or_else(|| {
            usage(
                "extract needs --name, which the prefab's file takes; to save an instance over \
                 its own prefab, --overwrite instead, and to make the missing file of its prefab, \
                 --adopt",
            )
        })?;
        let pivot = pivot.ok_or_else(|| {
            usage("extract needs --pivot x,y,z, the point of the map `place` puts at its --at")
        })?;
        let pivot = exact_args::point("extract: --pivot", pivot)?;
        let shift = ExactMotion::turning(&DMat3::IDENTITY)
            .expect("no turn")
            .shifted_by(pivot);
        Ok(Self::New {
            name: name.to_string(),
            pivot: shift.approx().translation,
        })
    }

    /// The options that ask the same of a copy named in its place.
    pub(super) fn options(&self) -> String {
        match self {
            Self::New { name, .. } => format!("--name {name} --pivot <x,y,z>"),
            Self::Overwrite => "--overwrite".to_string(),
            Self::Adopt => "--adopt".to_string(),
        }
    }
}
