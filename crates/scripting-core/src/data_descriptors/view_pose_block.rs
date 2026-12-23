// `movement.viewFeel.pose` validation, shared by the QuickJS and Luau
// view-feel parsers so both runtimes accept and reject alike, with the same
// diagnostics. Each VM only reads its value into a `RawValue` tree.
// See: context/lib/movement.md §1 (view feel) · context/lib/scripting.md §1 (parser twins)

use postretro_foundation::data_descriptors::{
    LedgeFocus, PoseChannels, PoseParams, PoseRow, VaultPoseRow,
};

use super::DescriptorError;
use super::strict_block::{Fields, Range, RawValue, inherited_key, invalid};

const POSE: &str = "movement.viewFeel.pose";

/// How many nested blocks a pose holds: the `pose` table, a row, and a row's
/// `ledgeFocus`. A VM reader classifies a table any deeper as
/// [`RawValue::Other`], which bounds the read.
pub(crate) const POSE_BLOCK_DEPTH: u8 = 3;

/// A leftover `movement.viewFeel.slide` or `.vault` block. `viewFeel`
/// otherwise ignores unknown keys, so a retired block would silently pose
/// nothing.
pub(crate) fn moved_view_block(key: &str) -> DescriptorError {
    invalid(format!(
        "`movement.viewFeel.{key}` has moved; author `{POSE}.{key}` instead"
    ))
}

/// `movement.viewFeel` inherits `pose` rather than owning it.
pub(crate) fn inherited_pose_block() -> DescriptorError {
    inherited_key("movement.viewFeel", "pose")
}

/// Validate `movement.viewFeel.pose` as one VM read it; `None` is an absent
/// or nil block.
pub(crate) fn pose_params_from_value(
    value: Option<RawValue>,
) -> Result<Option<PoseParams>, DescriptorError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let mut pose = Fields::open(
        value,
        POSE.to_string(),
        |key| format!("`{POSE}.{key}` is not a pose row; expected slide or vault"),
        &["slide", "vault"],
    )?;
    let slide = match pose.take("slide") {
        Some((value, path)) => Some(slide_row(value, path)?),
        None => None,
    };
    let vault = match pose.take("vault") {
        Some((value, path)) => Some(vault_row(value, path)?),
        None => None,
    };
    Ok(Some(PoseParams { slide, vault }))
}

fn rate() -> Range {
    Range::closed(PoseRow::MIN_RATE, PoseRow::MAX_RATE)
}

fn channels(row: &mut Fields) -> Result<PoseChannels, DescriptorError> {
    let angle = Range::closed(-PoseChannels::MAX_ANGLE, PoseChannels::MAX_ANGLE);
    let fov = Range::closed(-PoseChannels::MAX_FOV, PoseChannels::MAX_FOV);
    Ok(PoseChannels {
        pitch: row.channel("pitch", angle)?,
        roll: row.channel("roll", angle)?,
        eye_drop: row.channel("eyeDrop", Range::non_negative())?,
        fov: row.channel("fov", fov)?,
    })
}

const CHANNEL_KEYS: [&str; 4] = ["pitch", "roll", "eyeDrop", "fov"];

/// The wording shared by every row for a key it does not take. `row_hint`
/// covers the keys another row takes.
fn unknown_row_field(path: &str, key: &str, expected: &str, row_hint: Option<&str>) -> String {
    if key == "fovIncrease" {
        return format!("`{path}.fovIncrease` has been renamed; author `{path}.fov` instead");
    }
    let row = path.rsplit('.').next().unwrap_or(path);
    match row_hint {
        Some(hint) => format!("`{path}.{key}` is not a {row} pose field; {hint}"),
        None => format!("`{path}.{key}` is not a {row} pose field; expected {expected}"),
    }
}

fn slide_row(value: RawValue, path: String) -> Result<PoseRow, DescriptorError> {
    let expected = "pitch, roll, eyeDrop, fov, enterRate or exitRate";
    let unknown_path = path.clone();
    let mut row = Fields::open(
        value,
        path,
        |key| {
            let hint = match key {
                "easeIn" | "easeOut" => {
                    Some("the slide row is timed by `enterRate` and `exitRate`, not shares")
                }
                "ledgeFocus" => Some("`ledgeFocus` is vault-only"),
                _ => None,
            };
            unknown_row_field(&unknown_path, key, expected, hint)
        },
        &[CHANNEL_KEYS.as_slice(), &["enterRate", "exitRate"]].concat(),
    )?;
    Ok(PoseRow {
        channels: channels(&mut row)?,
        enter_rate: row.required("enterRate", rate())?,
        exit_rate: row.required("exitRate", rate())?,
    })
}

fn vault_row(value: RawValue, path: String) -> Result<VaultPoseRow, DescriptorError> {
    let expected = "pitch, roll, eyeDrop, fov, easeIn, easeOut or ledgeFocus";
    let unknown_path = path.clone();
    let mut row = Fields::open(
        value,
        path,
        |key| {
            let hint = matches!(key, "enterRate" | "exitRate").then_some(
                "the vault row is timed by the climb's progress through `easeIn` and `easeOut` shares, not rates",
            );
            unknown_row_field(&unknown_path, key, expected, hint)
        },
        &[
            CHANNEL_KEYS.as_slice(),
            &["easeIn", "easeOut", "ledgeFocus"],
        ]
        .concat(),
    )?;
    let channels = channels(&mut row)?;
    let (ease_in, ease_out) = row.ease_shares(
        VaultPoseRow::DEFAULT_EASE_IN,
        VaultPoseRow::DEFAULT_EASE_OUT,
    )?;
    let ledge_focus = match row.take("ledgeFocus") {
        Some((value, path)) => Some(ledge_focus(value, path)?),
        None => None,
    };
    Ok(VaultPoseRow {
        channels,
        ease_in,
        ease_out,
        ledge_focus,
    })
}

fn ledge_focus(value: RawValue, path: String) -> Result<LedgeFocus, DescriptorError> {
    let unknown_path = path.clone();
    let mut focus = Fields::open(
        value,
        path,
        |key| {
            format!(
                "`{unknown_path}.{key}` is not a ledge focus field; expected strength or maxPitch"
            )
        },
        &["strength", "maxPitch"],
    )?;
    Ok(LedgeFocus {
        strength: focus.required("strength", Range::unit())?,
        max_pitch: focus.required("maxPitch", Range::positive(LedgeFocus::MAX_PITCH))?,
    })
}
