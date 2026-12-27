// Runspecs built in code: what the player does, and what a run captures.

use std::path::{Path, PathBuf};

use glam::{EulerRot, Quat};
use serde_json::{Value, json};

use super::video::Video;
use super::{MapPoint, document::of_player, engine_point, room_y};

/// One runspec.
#[derive(Clone, Default)]
pub(crate) struct Run {
    ticks: u32,
    commands: Vec<Value>,
    pub(super) frames: Vec<Frame>,
    pub(super) mode: Mode,
    reflection_quality: Option<&'static str>,
    pub(super) env: Vec<(&'static str, &'static str)>,
    pub(super) config_home: Option<PathBuf>,
    pub(super) video: Option<Video>,
}

/// How the run's captures stand to each other.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Mode {
    /// The runspec names no mode.
    #[default]
    Isolated,
    /// Continuous, and the runspec names no residency.
    Settled,
    /// Continuous.
    Streamed,
}

impl Run {
    pub(crate) fn new(ticks: u32) -> Self {
        Self {
            ticks,
            ..Self::default()
        }
    }

    /// Turns the player to each target on its tick and fires one shot at it.
    pub(crate) fn shots(mut self, shots: &[(u32, Target)]) -> Self {
        for &(tick, target) in shots {
            self = self.input(
                tick,
                Input {
                    aim: Some(Aim::at(target)),
                    fire: true,
                    ..Input::default()
                },
            );
            // A press trigger fires again only once released.
            self = self.input(tick + 1, Input::default());
        }
        self
    }

    /// Walks the player along +x from tick 0 on.
    pub(crate) fn walking(self) -> Self {
        self.input(
            0,
            Input {
                aim: Some(Aim::AHEAD),
                forward: true,
                ..Input::default()
            },
        )
    }

    /// What the player does from `tick` until the next entry.
    pub(crate) fn input(mut self, tick: u32, input: Input) -> Self {
        let mut command = json!({
            "tick": tick,
            "fire": input.fire,
            "reload": input.reload,
        });
        if let Some(aim) = input.aim {
            command["aim"] = json!({ "yaw_deg": aim.yaw_deg, "pitch_deg": aim.pitch_deg });
        }
        if input.forward || input.strafe || input.crouch {
            let wish = [input.strafe, input.forward].map(|walks| if walks { 1.0 } else { 0.0 });
            command["movement"] = json!({ "wish_dir": wish, "crouch_intent": input.crouch });
        }
        self.commands.push(command);
        self
    }

    /// Adds captures, which the section wants in tick order.
    pub(crate) fn frames(mut self, frames: impl IntoIterator<Item = Frame>) -> Self {
        self.frames.extend(frames);
        self.frames.sort_by_key(|frame| frame.tick);
        self
    }

    pub(crate) fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets `variable` for the engine.
    pub(crate) fn env(mut self, variable: &'static str, value: &'static str) -> Self {
        self.env.push((variable, value));
        self
    }

    pub(crate) fn reflection_quality(mut self, quality: &'static str) -> Self {
        self.reflection_quality = Some(quality);
        self
    }

    pub(super) fn outputs(&self, folder: &Path) -> Vec<PathBuf> {
        if let Some(video) = &self.video {
            return video.outputs(folder);
        }
        (0..self.frames.len())
            .map(|index| folder.join(format!("{index}.png")))
            .collect()
    }

    /// The runspec on `map`, a batch run's without `outputs`.
    pub(super) fn json(&self, map: &Path, outputs: Option<&[PathBuf]>) -> Value {
        let mut spec = json!({
            "map": map,
            "ticks": self.ticks,
            "commands": self.commands,
        });
        let Some(outputs) = outputs else {
            return spec;
        };
        spec["capture"] = match &self.video {
            Some(video) => json!({ "video": video.json(outputs) }),
            None => {
                let frames = self.frames.iter().zip(outputs);
                let frames: Vec<Value> = frames.map(|(frame, output)| frame.json(output)).collect();
                json!({ "frames": frames })
            }
        };
        if self.mode != Mode::Isolated {
            spec["capture"]["mode"] = json!("continuous");
        }
        if self.mode == Mode::Streamed {
            spec["capture"]["residency"] = json!("streamed");
        }
        if let Some(quality) = self.reflection_quality {
            spec["capture"]["reflection_quality"] = json!(quality);
        }
        spec
    }

    /// Records the run instead of taking stills.
    pub(crate) fn video(mut self, video: Video) -> Self {
        self.video = Some(video);
        self
    }

    /// Where the engine looks for this machine's saved options.
    pub(crate) fn config_home(mut self, folder: &Path) -> Self {
        self.config_home = Some(folder.to_path_buf());
        self
    }
}

/// What the player aims at, and their eye as it is when they do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Target {
    pub(crate) eye: MapPoint,
    pub(crate) at: MapPoint,
}

/// Which way the player aims, on the engine's axes: yaw 0 is map +x and turns
/// toward +y, and a positive pitch looks up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Aim {
    pub(crate) yaw_deg: f32,
    pub(crate) pitch_deg: f32,
}

impl Aim {
    /// Along map +x, level.
    pub(crate) const AHEAD: Self = Self::new(0.0, 0.0);

    pub(crate) const fn new(yaw_deg: f32, pitch_deg: f32) -> Self {
        Self { yaw_deg, pitch_deg }
    }

    /// From the target's eye at the target.
    pub(crate) fn at(target: Target) -> Self {
        let [ahead, left, up] = [0, 1, 2].map(|axis| target.at[axis] - target.eye[axis]);
        Self {
            yaw_deg: left.atan2(ahead).to_degrees(),
            pitch_deg: up.atan2(left.hypot(ahead)).to_degrees(),
        }
    }
}

/// One entry of the player's input. The default stands still and keeps the aim.
#[derive(Clone, Copy, Default)]
pub(crate) struct Input {
    pub(crate) aim: Option<Aim>,
    /// Walks the way it aims.
    pub(crate) forward: bool,
    /// Walks to the right of the way it aims.
    pub(crate) strafe: bool,
    pub(crate) crouch: bool,
    pub(crate) fire: bool,
    pub(crate) reload: bool,
}

/// One capture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    pub(crate) tick: u32,
    pub(crate) resolution: [u32; 2],
    pub(crate) view: View,
}

impl Frame {
    /// At 160x120.
    pub(crate) fn new(tick: u32, view: impl Into<View>) -> Self {
        Self {
            tick,
            resolution: [160, 120],
            view: view.into(),
        }
    }

    pub(crate) fn large(tick: u32, view: impl Into<View>) -> Self {
        Self::new(tick, view).sized([320, 240])
    }

    pub(crate) fn sized(self, resolution: [u32; 2]) -> Self {
        Self { resolution, ..self }
    }

    pub(super) fn json(&self, output: &Path) -> Value {
        let mut frame = json!({
            "tick": self.tick,
            "output": output,
            "resolution": self.resolution,
        });
        match self.view {
            View::Camera(camera) => {
                frame["camera"] = Eye::from(camera).json();
            }
            View::Eye(eye) => frame["camera"] = eye.json(),
            View::Player => {}
            View::PlayerWithWeapon => frame["viewmodel"] = json!(true),
        }
        frame
    }
}

/// Where a capture looks from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum View {
    Camera(Camera),
    Eye(Eye),
    /// The player's own view.
    Player,
    /// The player's own view with the weapon in hand drawn.
    PlayerWithWeapon,
}

impl From<Camera> for View {
    fn from(camera: Camera) -> Self {
        Self::Camera(camera)
    }
}

impl From<Eye> for View {
    fn from(eye: Eye) -> Self {
        Self::Eye(eye)
    }
}

/// A camera facing +x, pitched up by `pitch_deg`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    pub(crate) position: MapPoint,
    pub(crate) pitch_deg: f32,
    /// Horizontal.
    pub(crate) fov_deg: f32,
}

impl Camera {
    /// 90 degrees wide, so half the picture's width is one focal length.
    pub(crate) const fn new(position: MapPoint, pitch_deg: f32) -> Self {
        Self {
            position,
            pitch_deg,
            fov_deg: 90.0,
        }
    }

    /// The camera of room `index` in the effects and actors maps.
    pub(crate) fn of_room(index: u32) -> Self {
        Self::new([8.0, room_y(index), 64.0], 0.0)
    }
}

/// A camera's pose in the engine's own axes and units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Eye {
    pub(crate) position: [f32; 3],
    pub(crate) yaw_deg: f32,
    pub(crate) pitch_deg: f32,
    /// Horizontal.
    pub(crate) fov_deg: f32,
}

impl From<Camera> for Eye {
    fn from(camera: Camera) -> Self {
        Self {
            position: engine_point(camera.position),
            yaw_deg: 0.0,
            pitch_deg: camera.pitch_deg,
            fov_deg: camera.fov_deg,
        }
    }
}

impl Eye {
    /// The player's.
    const FOV_DEG: f32 = 100.0;

    pub(super) fn json(&self) -> Value {
        json!({
            "position": self.position,
            "yaw_deg": self.yaw_deg,
            "pitch_deg": self.pitch_deg,
            "fov_deg": self.fov_deg,
        })
    }

    /// The eye of the player `document` dumps, looking the way its body faces,
    /// pitched to the engine angle `pitch`. Fails where the pose would not
    /// survive an override's degrees.
    pub(crate) fn of_player(document: &Value, pitch: f32) -> Self {
        let (eye, yaw) = Self::and_yaw(document, pitch);
        for (degrees, angle) in [(eye.yaw_deg, yaw), (eye.pitch_deg, pitch)] {
            assert_eq!(degrees.to_radians(), angle, "the pose must survive degrees");
        }
        eye
    }

    /// As [`Self::of_player`], to within a rounding of the angles.
    pub(crate) fn near_player(document: &Value, pitch: f32) -> Self {
        Self::and_yaw(document, pitch).0
    }

    /// The `player` section lacks the eye's height, and it says where the player
    /// was turned rather than how the body stands, so both come from the player
    /// entity's components.
    fn and_yaw(document: &Value, pitch: f32) -> (Self, f32) {
        let number = |value: &Value| value.as_f64().expect("a number") as f32;
        let transform = of_player(document, "transform");
        let [x, y, z] = [0, 1, 2].map(|axis| number(&transform["position"][axis]));
        let height = number(&of_player(document, "player_movement")["capsule"]["eye_height"]);
        let rotation =
            Quat::from_array([0, 1, 2, 3].map(|part| number(&transform["rotation"][part])));
        let (yaw, _, _) = rotation.to_euler(EulerRot::YXZ);
        let eye = Self {
            position: [x, y + height, z],
            yaw_deg: yaw.to_degrees(),
            pitch_deg: pitch.to_degrees(),
            fov_deg: Self::FOV_DEG,
        };
        (eye, yaw)
    }
}
