// The `capture.video.camera` key: one pose, or a list of poses with ticks.
// See: context/lib/rendering_pipeline.md §7.8

use std::fmt;

use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use thiserror::Error;

use super::camera_path::{CameraKey, CameraPath};
use super::entries::entries;
use crate::capture::{
    CameraPose, ViewError, default_fov_deg, fov_deg, pitch_deg, position, validate_camera, yaw_deg,
};
use crate::observability::runspec::named;

#[derive(Debug, Error)]
pub(in crate::observability::capture_run) enum CameraError {
    // `refusal`, not `source`: the message already carries it.
    #[error("capture.video.camera: {refusal}")]
    Pose { refusal: ViewError },
    #[error("capture.video.camera[{index}]: {refusal}")]
    Key { index: usize, refusal: ViewError },
    #[error(
        "capture.video.camera needs at least two poses in its list, got {count}; for a camera that stands still give the pose without the list"
    )]
    ShortPath { count: usize },
    #[error(
        "capture.video.camera must be in tick order; capture.video.camera[{index}].tick = {tick} is not greater than the previous tick {previous}"
    )]
    UnorderedTick {
        index: usize,
        tick: u32,
        previous: u32,
    },
}

pub(super) enum CameraJson {
    Standing(CameraPose),
    Path(Vec<KeyJson>),
}

/// Static capture's pose fields beside the tick they hold on.
#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a camera pose with the `tick` it holds on"
)]
pub(super) struct KeyJson {
    #[serde(deserialize_with = "tick")]
    tick: u32,
    #[serde(deserialize_with = "position")]
    position: [f32; 3],
    #[serde(deserialize_with = "yaw_deg")]
    yaw_deg: f32,
    #[serde(deserialize_with = "pitch_deg")]
    pitch_deg: f32,
    #[serde(default = "default_fov_deg", deserialize_with = "fov_deg")]
    fov_deg: f32,
}

fn tick<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    named("tick", deserializer)
}

// Not an untagged enum: that would answer any bad field with one message that
// names none.
impl<'de> Deserialize<'de> for CameraJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PoseOrPath;

        impl<'de> Visitor<'de> for PoseOrPath {
            type Value = CameraJson;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(
                    "capture.video.camera to be a camera pose or a list of them, each with a `tick`",
                )
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<CameraJson, A::Error> {
                named("capture.video.camera", MapAccessDeserializer::new(map))
                    .map(CameraJson::Standing)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, list: A) -> Result<CameraJson, A::Error> {
                entries("capture.video.camera", list).map(CameraJson::Path)
            }
        }

        deserializer.deserialize_any(PoseOrPath)
    }
}

impl CameraJson {
    pub(super) fn checked(self) -> Result<CameraPath, CameraError> {
        match self {
            Self::Standing(pose) => {
                validate_camera(&pose).map_err(|refusal| CameraError::Pose { refusal })?;
                Ok(CameraPath::standing(pose))
            }
            Self::Path(keys) => checked_path(keys),
        }
    }
}

fn checked_path(keys: Vec<KeyJson>) -> Result<CameraPath, CameraError> {
    if keys.len() < 2 {
        return Err(CameraError::ShortPath { count: keys.len() });
    }
    for (index, pair) in keys.windows(2).enumerate() {
        if pair[1].tick <= pair[0].tick {
            return Err(CameraError::UnorderedTick {
                index: index + 1,
                tick: pair[1].tick,
                previous: pair[0].tick,
            });
        }
    }
    let keys = keys
        .into_iter()
        .enumerate()
        .map(|(index, key)| {
            let pose = CameraPose {
                position: key.position,
                yaw_deg: key.yaw_deg,
                pitch_deg: key.pitch_deg,
                fov_deg: key.fov_deg,
            };
            validate_camera(&pose).map_err(|refusal| CameraError::Key { index, refusal })?;
            Ok(CameraKey {
                tick: key.tick,
                pose,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(CameraPath::through(keys))
}
