//! The residency walks' camera projection, pitch and read-completion modes.
//! See: context/lib/rendering_pipeline.md §4

// Read once per process from `POSTRETRO_LIGHTMAP_WALK_*`; unset keeps the
// harness's original run: 100° 16:9, pitch 0, reads racing real time.

use glam::Vec3;
use postretro_camera_route::RUN_SPEED;

use super::cores::Cores;
use super::sh_walk::sh_requested_from_env;
use crate::camera::RenderCamera;

const HFOV_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_HFOV";
const ASPECT_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_ASPECT";
const PITCH_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_PITCH";
const READS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_READS";
/// The camera's speed along the walks, in metres per second: see
/// [`parse_speed`].
const SPEED_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_SPEED";
const RECORD_OUT_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_TRIP_RECORD_OUT";
const RECORD_IN_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_TRIP_RECORD_IN";
const PLANAR_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_PLANAR";

/// Default camera: the same default `postretro-camera-route` stamps into
/// generated pose files. The label form of `postretro_camera_route::DEFAULT_ASPECT`
/// (an f32 ratio, 16.0 / 9.0); the two must match.
const DEFAULT_ASPECT: (f32, f32) = (16.0, 9.0);

/// Horizontal FOV is fixed; vertical follows the aspect, as the player
/// camera's does. So 130° 4:3 is the widest frustum, not 21:9.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Projection {
    pub(super) hfov_degrees: f32,
    pub(super) aspect: f32,
    /// The aspect as given, for labels.
    pub(super) aspect_label: (f32, f32),
}

impl Default for Projection {
    fn default() -> Self {
        Self {
            hfov_degrees: postretro_camera_route::DEFAULT_HFOV_DEGREES,
            aspect: postretro_camera_route::DEFAULT_ASPECT,
            aspect_label: DEFAULT_ASPECT,
        }
    }
}

impl Projection {
    pub(super) fn label(&self) -> String {
        format!(
            "HFOV {} deg at {}:{}",
            self.hfov_degrees, self.aspect_label.0, self.aspect_label.1
        )
    }
}

/// How a frame's reads meet its drains.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ReadsMode {
    #[default]
    /// One drain per frame; a frame with reads in flight sleeps to its
    /// 16.7 ms deadline, so misses race disk reads. The pool mirror retires
    /// a grown-out generation per drain call.
    RealTime,
    /// Deterministic (O17, O29): before each of the frame's drains every read
    /// in flight completes, so reads issued in drain 0 land in drain 1. Reads
    /// held back by the 32-permit cap or the in-hand byte cap are issued in
    /// drain 1 and land next frame, or are dropped if the block has left
    /// demand. Misses are counted once, after the last drain, and the pool
    /// mirror retires a grown-out generation per frame.
    CompletedReads,
}

impl ReadsMode {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::RealTime => "real-time reads",
            Self::CompletedReads => "completed reads",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct WalkModes {
    pub(super) projection: Projection,
    /// Radians, positive looking up. Fixed for the run; yaw still turns.
    pub(super) pitch: f32,
    pub(super) pitch_degrees: f32,
    pub(super) reads: ReadsMode,
    /// Metres per second; `None` is the route's own `RUN_SPEED`.
    pub(super) speed: Option<f32>,
    /// Where this run writes its per-frame trip record.
    pub(super) record_out: Option<String>,
    /// A pre-change run's record this run is paired with.
    pub(super) record_in: Option<String>,
    /// Run the play frame's planar mirror step each frame, at the very high
    /// tier's preset, and stream main visible ∪ the mirror's drawable
    /// visible cells (`mirror`).
    pub(super) planar: bool,
    /// Stream the level's cluster SH beside the lightmap (`sh_walk`).
    pub(super) sh: bool,
    /// The core count every pool the walk spawns is sized for (`cores`).
    pub(super) cores: Cores,
}

impl WalkModes {
    pub(super) fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let mut modes = Self::default();
        if let Some(hfov) = var(HFOV_ENV) {
            let degrees: f32 = hfov.trim().parse().expect("HFOV degrees");
            assert!(
                degrees > 1.0 && degrees < 179.0,
                "{HFOV_ENV} must lie in (1, 179) degrees"
            );
            modes.projection.hfov_degrees = degrees;
        }
        if let Some(aspect) = var(ASPECT_ENV) {
            let (w, h) = aspect
                .split_once(':')
                .map(|(w, h)| (w.trim().parse::<f32>(), h.trim().parse::<f32>()))
                .and_then(|(w, h)| w.ok().zip(h.ok()))
                .filter(|&(w, h)| w > 0.0 && h > 0.0)
                .unwrap_or_else(|| panic!("{ASPECT_ENV} = W:H, e.g. 16:9 or 4:3"));
            modes.projection.aspect = w / h;
            modes.projection.aspect_label = (w, h);
        }
        if let Some(pitch) = var(PITCH_ENV) {
            let degrees: f32 = pitch.trim().parse().expect("pitch degrees");
            assert!(
                degrees.abs() < 89.0,
                "{PITCH_ENV} must lie in (-89, 89) degrees"
            );
            modes.pitch_degrees = degrees;
            modes.pitch = degrees.to_radians();
        }
        if let Some(reads) = var(READS_ENV) {
            modes.reads = match reads.trim() {
                "realtime" | "real-time" => ReadsMode::RealTime,
                "completed" => ReadsMode::CompletedReads,
                other => panic!("{READS_ENV} = realtime | completed, not {other:?}"),
            };
        }
        modes.speed =
            var(SPEED_ENV).map(|speed| parse_speed(&speed).unwrap_or_else(|why| panic!("{why}")));
        modes.record_out = var(RECORD_OUT_ENV);
        modes.record_in = var(RECORD_IN_ENV);
        if let Some(planar) = var(PLANAR_ENV) {
            modes.planar = match planar.trim() {
                "1" | "on" => true,
                "0" | "off" => false,
                other => panic!("{PLANAR_ENV} = 1 | on | 0 | off, not {other:?}"),
            };
        }
        modes.sh = sh_requested_from_env();
        modes.cores = Cores::from_env();
        modes
    }

    pub(super) fn metres_per_second(&self) -> f32 {
        self.speed.unwrap_or(RUN_SPEED)
    }

    /// Projection, pitch, read mode and any speed set: a paired run must
    /// match them all.
    /// Planar stays out, so a planar-on run pairs with the same walk's
    /// planar-off record: the bake-gap gate with planar on (§4). SH and the
    /// core count stay out too: the results line carries them.
    pub(super) fn label(&self) -> String {
        let speed = self
            .speed
            .map_or_else(String::new, |speed| format!(", {speed} m/s"));
        format!(
            "{}, pitch {} deg, {}{speed}",
            self.projection.label(),
            self.pitch_degrees,
            self.reads.label()
        )
    }
}

/// A positive speed in metres per second.
fn parse_speed(value: &str) -> Result<f32, String> {
    match value.trim().parse::<f32>() {
        Ok(speed) if speed.is_finite() && speed > 0.0 => Ok(speed),
        _ => Err(format!(
            "{SPEED_ENV}: {value:?} is not a positive speed in metres per second"
        )),
    }
}

/// The eye looking along `yaw` (0 faces -Z) tilted by `pitch`, as the render
/// camera the walk and the planar mirror step read: view and projection apart,
/// as the play frame hands them over.
pub(super) fn render_camera(
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    projection: Projection,
) -> RenderCamera {
    let (up, level) = pitch.sin_cos();
    let look = Vec3::new(-yaw.sin() * level, up, -yaw.cos() * level);
    let view = glam::camera::rh::view::look_at_mat4(eye, eye + look, Vec3::Y);
    let aspect = projection.aspect;
    let vfov = 2.0 * ((projection.hfov_degrees.to_radians() / 2.0).tan() / aspect).atan();
    let proj = glam::camera::rh::proj::directx::perspective(vfov, aspect, 0.1, 4096.0);
    RenderCamera {
        eye_position: eye,
        forward: look,
        view_matrix: view,
        view_projection: proj * view,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speed_is_positive_metres_per_second_and_refused_by_name_otherwise() {
        assert_eq!(parse_speed(" 15 "), Ok(15.0));
        assert_eq!(parse_speed("7.5"), Ok(7.5));
        for value in ["0", "-8", "nan", "inf", "fast"] {
            let why = parse_speed(value).unwrap_err();
            assert!(why.contains(SPEED_ENV), "{why}");
        }
    }

    // An unset speed leaves the label, and so every earlier run's pairing.
    #[test]
    fn a_set_speed_is_the_walks_and_joins_its_label() {
        let unset = WalkModes::default();
        assert_eq!(unset.metres_per_second(), RUN_SPEED);
        assert!(!unset.label().contains("m/s"));
        let fast = WalkModes {
            speed: Some(15.0),
            ..WalkModes::default()
        };
        assert_eq!(fast.metres_per_second(), 15.0);
        assert_eq!(fast.label(), unset.label() + ", 15 m/s");
    }
}
