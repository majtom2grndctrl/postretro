// The `commands` input timeline a runspec and a `--play-input` file both hold:
// its JSON keys and the checks on them.
// See: context/lib/boot_sequence.md §3 · context/lib/development_guide.md §6.4

mod timeline;

use glam::Vec2;
use postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY;
use postretro_foundation::ActivationLane;
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

pub(crate) use timeline::{CommandTick, HeldTriggers, warn_unreachable_commands};

use crate::camera::{LookError, validate_look};
use crate::json_key::named;
use crate::movement::MovementInput;

/// Upper bound on a timeline's `ticks`. 20 minutes at 60 Hz. A run is a
/// concise, targeted exercise; a longer one means it needs better setup.
/// Guardrail against fat-fingering, not a hard limit — raise deliberately with
/// a concrete use case.
pub(crate) const MAX_TICKS: u32 = 72_000;

/// The slots a number key names, counted from 1: the 0 key is the last.
const SELECTABLE_SLOTS: std::ops::RangeInclusive<u32> = 1..=WIELDABLE_SLOT_CAPACITY as u32;

fn aim<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<AimCommand>, D::Error> {
    named("commands[].aim", deserializer)
}

fn yaw_deg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    named("yaw_deg", deserializer)
}

fn pitch_deg<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    named("pitch_deg", deserializer)
}

fn select_slot<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    named("commands[].select_slot", deserializer)
}

fn use_press<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    named("commands[].use", deserializer)
}

fn quick_melee<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    named("commands[].quick_melee", deserializer)
}

/// One scripted command in the sparse per-tick timeline. It applies from its
/// `tick` until the next entry's; ticks before the first entry, and any field an
/// entry leaves out, are neutral input.
///
/// Movement fields carry the same snake_case names as the engine's
/// `MovementInput`; the facing is intentionally absent, as it comes from `aim`
/// and teleporters, mirroring how the windowed engine takes it from the camera.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CommandEntry {
    /// Tick this command takes effect on (0-based).
    pub tick: u32,
    /// Movement intent. Absent → neutral (no wish direction, no buttons).
    #[serde(default)]
    pub movement: MovementCommand,
    /// Where the player looks and shoots from this tick on. Set once, on the
    /// entry's own tick. Absent → the player keeps facing as they were (aim
    /// carries no neutral, unlike movement).
    #[serde(default, deserialize_with = "aim")]
    pub aim: Option<AimCommand>,
    /// Fire button held this entry. Absent → not firing.
    #[serde(default)]
    pub fire: bool,
    /// Alt-fire button held this entry, as `fire` is. Absent → not held.
    #[serde(default)]
    pub alt_fire: bool,
    /// Reload requested this entry. Absent → no reload.
    #[serde(default)]
    pub reload: bool,
    /// The slot to switch to, counted from 1 as the number keys are. A press:
    /// it applies on the entry's own tick alone, however long the entry holds.
    #[serde(default, deserialize_with = "select_slot")]
    pub select_slot: Option<u32>,
    /// Quick-melee trigger held this entry, as `fire` is. Absent → not held.
    #[serde(default, deserialize_with = "quick_melee")]
    pub quick_melee: bool,
    /// Use pressed, as `select_slot` is: on the entry's own tick alone. A
    /// runspec refuses it, as no trigger runs headless.
    #[serde(default, rename = "use", deserialize_with = "use_press")]
    pub use_press: bool,
}

impl CommandEntry {
    /// The trigger levels this entry holds, by lane.
    fn held_triggers(&self) -> [bool; ActivationLane::COUNT] {
        ActivationLane::ALL.map(|lane| match lane {
            ActivationLane::Primary => self.fire,
            ActivationLane::Secondary => self.alt_fire,
            ActivationLane::Quick => self.quick_melee,
        })
    }

    /// The sim's index of the slot this entry switches to, counted from 0.
    pub(crate) fn selected_slot_index(&self) -> Option<usize> {
        self.select_slot.map(|slot| slot as usize - 1)
    }
}

/// Movement intent, field-for-field mirroring the engine `MovementInput` (minus
/// the facing). Every field defaults to neutral so a partial `movement` block
/// reads cleanly.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct MovementCommand {
    /// `[right, forward]` wish direction; each component in `[-1.0, 1.0]`
    /// (negative is valid: left-strafe / reverse). See
    /// [`CommandError::WishDirOutOfRange`].
    pub wish_dir: [f32; 2],
    pub jump_pressed: bool,
    pub dash_pressed: bool,
    pub running: bool,
    pub crouch_intent: bool,
}

impl MovementCommand {
    /// The engine's `MovementInput` for this intent, along the `(pitch, yaw)`
    /// the player looks.
    fn input(&self, (facing_pitch, facing_yaw): (f32, f32), use_pressed: bool) -> MovementInput {
        MovementInput {
            wish_dir: Vec2::from_array(self.wish_dir),
            jump_pressed: self.jump_pressed,
            dash_pressed: self.dash_pressed,
            running: self.running,
            crouch_intent: self.crouch_intent,
            use_pressed,
            // The vocabulary has no drop verb.
            drop_pressed: false,
            facing_yaw,
            facing_pitch,
        }
    }
}

/// Where the player looks, in a capture camera's units, signs and limits. Shots
/// leave the player's own eye along it, so it names no origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AimCommand {
    #[serde(deserialize_with = "yaw_deg")]
    pub yaw_deg: f32,
    #[serde(deserialize_with = "pitch_deg")]
    pub pitch_deg: f32,
}

/// A timeline no run can play. Each message opens with the JSON key at fault;
/// the caller adds the file it stands in.
#[derive(Debug, Error)]
pub(crate) enum CommandError {
    /// The active entry is found with a reverse scan that is only correct if
    /// `commands` is sorted strictly ascending by tick. An out-of-order or
    /// duplicate tick silently shadows a command instead of erroring, so it is
    /// rejected here at parse rather than sorted or de-duplicated for the caller.
    #[error(
        "commands must be strictly ascending by tick; \
         commands[{index}].tick = {tick} is not greater than the previous tick {previous}"
    )]
    UnorderedTick {
        index: usize,
        tick: u32,
        previous: u32,
    },
    /// `wish_dir` feeds `MovementInput::wish_dir` which the movement system
    /// normalizes; a non-finite component (e.g. from an oversized authored
    /// value overflowing to `inf`) normalizes to NaN, propagating to a NaN
    /// pawn position that `serde_json` silently serializes as `null`. Rejected
    /// here instead of clamped so authoring bugs surface loudly.
    #[error("commands[{index}].movement.wish_dir must be finite, got [{x}, {y}]")]
    NonFiniteWishDir { index: usize, x: f32, y: f32 },
    /// `wish_dir` is analog movement input consumed by `wish_dir_from_input`
    /// (`movement/substrate.rs`), which scales the forward/right basis vectors
    /// by each component before normalizing — component magnitudes must stay
    /// within `[-1.0, 1.0]` (negative is valid: reverse/left-strafe). A
    /// finite-but-huge value like `1e20` passes the finite check but overflows
    /// to `inf` during normalization downstream, silently becoming a no-op
    /// movement. Rejected here so the failure is loud, not a wrong-but-exit-0 run.
    #[error(
        "commands[{index}].movement.wish_dir components must be in [-1.0, 1.0], got [{x}, {y}]"
    )]
    WishDirOutOfRange { index: usize, x: f32, y: f32 },
    /// Message opens with the angle's own key.
    #[error("commands[{index}].aim.{refusal}")]
    Aim { index: usize, refusal: LookError },
    #[error(
        "commands[{index}].select_slot must be between {} and {}, got {slot}",
        SELECTABLE_SLOTS.start(),
        SELECTABLE_SLOTS.end()
    )]
    SlotOutOfRange { index: usize, slot: u32 },
}

/// Validate the sparse command timeline: ticks must be strictly ascending (no
/// out-of-order or duplicate entries), every `wish_dir` component must be
/// finite and within `[-1.0, 1.0]`, every `aim` must be one a camera can take,
/// and every `select_slot` one a number key names. See [`CommandError`] for why
/// these are parse-time rejections rather than silent sort/clamp.
pub(crate) fn validate_commands(commands: &[CommandEntry]) -> Result<(), CommandError> {
    let mut previous_tick: Option<u32> = None;
    for (index, entry) in commands.iter().enumerate() {
        if let Some(previous) = previous_tick
            && entry.tick <= previous
        {
            return Err(CommandError::UnorderedTick {
                index,
                tick: entry.tick,
                previous,
            });
        }
        previous_tick = Some(entry.tick);

        let [x, y] = entry.movement.wish_dir;
        if !x.is_finite() || !y.is_finite() {
            return Err(CommandError::NonFiniteWishDir { index, x, y });
        }
        // NaN.abs() > 1.0 is false, so the is_finite check above still catches
        // NaN; this range check alone would let it through.
        if x.abs() > 1.0 || y.abs() > 1.0 {
            return Err(CommandError::WishDirOutOfRange { index, x, y });
        }

        if let Some(aim) = &entry.aim {
            validate_look(aim.yaw_deg, aim.pitch_deg)
                .map_err(|refusal| CommandError::Aim { index, refusal })?;
        }
        if let Some(slot) = entry.select_slot
            && !SELECTABLE_SLOTS.contains(&slot)
        {
            return Err(CommandError::SlotOutOfRange { index, slot });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Regression: NaN.abs() > 1.0 is false, so the range check alone would let
    // a NaN wish_dir through; the is_finite check must remain. JSON has no NaN
    // literal, so this exercises validate_commands directly rather than
    // through a file's JSON layer.
    #[test]
    fn validate_commands_rejects_nan_wish_dir() {
        let commands = vec![CommandEntry {
            tick: 0,
            movement: MovementCommand {
                wish_dir: [f32::NAN, 0.0],
                ..MovementCommand::default()
            },
            aim: None,
            fire: false,
            alt_fire: false,
            reload: false,
            select_slot: None,
            quick_melee: false,
            use_press: false,
        }];
        let err = validate_commands(&commands).unwrap_err();
        assert!(
            matches!(err, CommandError::NonFiniteWishDir { index: 0, .. }),
            "NaN must still be caught as non-finite, got: {err:?}"
        );
    }
}
