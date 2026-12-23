// Validation of a viewmodel motion profile, shared by weapon `viewmodelMotion`
// and manifest `defaultViewmodelMotion` in both runtimes.
// See: context/lib/movement.md §1 (Viewmodel motion) · context/lib/scripting.md §1 (parser twins)

use postretro_foundation::data_descriptors::{
    ViewmodelIdleDrift, ViewmodelKick, ViewmodelLookLag, ViewmodelMotionDescriptor,
    ViewmodelMotionGroup, ViewmodelMotionOffset, ViewmodelMotionPose, ViewmodelMotionRotation,
    ViewmodelReloadDip, ViewmodelVaultShares,
};

use super::DescriptorError;
use super::strict_block::{Fields, Range, RawValue, inherited_key, invalid};

/// The weapon field's name; its full path starts with `components.weapon`.
pub(crate) const WEAPON_MOTION_KEY: &str = "viewmodelMotion";
pub(crate) const WEAPON_MOTION_PATH: &str = "components.weapon.viewmodelMotion";
/// The manifest key, which is also its full path.
pub(crate) const DEFAULT_MOTION_KEY: &str = "defaultViewmodelMotion";

/// How many nested blocks a profile holds: the profile, a group, and a group's
/// `positionFromCenter` or `rotation`.
pub(crate) const MOTION_BLOCK_DEPTH: u8 = 3;

const POSITION: &str = "positionFromCenter";
const ROTATION: &str = "rotation";

/// A weapon inherits `viewmodelMotion` rather than owning it.
pub(crate) fn inherited_weapon_motion() -> DescriptorError {
    inherited_key("components.weapon", WEAPON_MOTION_KEY)
}

/// The manifest inherits `defaultViewmodelMotion` rather than owning it.
pub(crate) fn inherited_default_motion() -> DescriptorError {
    invalid(format!(
        "`{DEFAULT_MOTION_KEY}` is inherited; author it directly on the manifest"
    ))
}

/// Validate a profile at `path` as one VM read it; `None` is an absent or nil
/// profile.
pub(crate) fn viewmodel_motion_from_value(
    value: Option<RawValue>,
    path: &str,
) -> Result<Option<ViewmodelMotionDescriptor>, DescriptorError> {
    let Some(value) = value else {
        return Ok(None);
    };
    const GROUPS: [&str; 7] = [
        "lowered",
        "vault",
        "lookLag",
        "fireKick",
        "landingKick",
        "reloadDip",
        "idleDrift",
    ];
    let mut motion = open(value, path.to_string(), "motion group", &GROUPS)?;
    Ok(Some(ViewmodelMotionDescriptor {
        lowered: group(&mut motion, "lowered", lowered)?,
        vault: group(&mut motion, "vault", vault)?,
        look_lag: group(&mut motion, "lookLag", look_lag)?,
        fire_kick: group(&mut motion, "fireKick", kick)?,
        landing_kick: group(&mut motion, "landingKick", kick)?,
        reload_dip: group(&mut motion, "reloadDip", reload_dip)?,
        idle_drift: group(&mut motion, "idleDrift", idle_drift)?,
    }))
}

/// Open a block whose unknown keys are reported as not a `kind`, listing what
/// it takes.
fn open(
    value: RawValue,
    path: String,
    kind: &str,
    allowed: &[&str],
) -> Result<Fields, DescriptorError> {
    let at = path.clone();
    let unknown = |key: &str| {
        let expected = match allowed {
            [rest @ .., last] if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
            _ => allowed.concat(),
        };
        format!("`{at}.{key}` is not a {kind}; expected {expected}")
    };
    Fields::open(value, path, unknown, allowed)
}

/// A group is a table that sets it, `false` that turns it off, or absent.
fn group<T>(
    motion: &mut Fields,
    key: &str,
    parse: impl FnOnce(RawValue, String) -> Result<T, DescriptorError>,
) -> Result<Option<ViewmodelMotionGroup<T>>, DescriptorError> {
    match motion.take(key) {
        None => Ok(None),
        Some((RawValue::Bool(false), _)) => Ok(Some(ViewmodelMotionGroup::Off)),
        Some((RawValue::Bool(true), path)) => Err(invalid(format!(
            "`{path}` cannot be `true`; author its fields to set it, `false` to turn it off, or omit it to inherit"
        ))),
        Some((value @ RawValue::Block(_), path)) => {
            Ok(Some(ViewmodelMotionGroup::On(parse(value, path)?)))
        }
        Some((_, path)) => Err(invalid(format!("`{path}` must be an object or `false`"))),
    }
}

/// The delta fields every pose-like group holds.
fn pose(group: &mut Fields) -> Result<ViewmodelMotionPose, DescriptorError> {
    let position_from_center = match group.take(POSITION) {
        None => ViewmodelMotionOffset::default(),
        Some((value, path)) => {
            let mut offset = open(value, path, "position field", &["right", "up", "forward"])?;
            ViewmodelMotionOffset {
                right: offset.channel("right", Range::finite())?,
                up: offset.channel("up", Range::finite())?,
                forward: offset.channel("forward", Range::finite())?,
            }
        }
    };
    let rotation = match group.take(ROTATION) {
        None => ViewmodelMotionRotation::default(),
        Some((value, path)) => {
            let angle = Range::closed(
                -ViewmodelMotionRotation::MAX_ANGLE,
                ViewmodelMotionRotation::MAX_ANGLE,
            );
            let mut rotation = open(value, path, "rotation field", &["yaw", "pitch", "roll"])?;
            ViewmodelMotionRotation {
                yaw: rotation.channel("yaw", angle)?,
                pitch: rotation.channel("pitch", angle)?,
                roll: rotation.channel("roll", angle)?,
            }
        }
    };
    Ok(ViewmodelMotionPose {
        position_from_center,
        rotation,
    })
}

fn rate() -> Range {
    Range::closed(
        ViewmodelMotionDescriptor::MIN_RATE,
        ViewmodelMotionDescriptor::MAX_RATE,
    )
}

fn lowered(value: RawValue, path: String) -> Result<ViewmodelMotionPose, DescriptorError> {
    pose(&mut open(
        value,
        path,
        "lowered field",
        &[POSITION, ROTATION],
    )?)
}

/// Shares stay optional: a missing one comes from the pawn's vault pose row.
fn vault(value: RawValue, path: String) -> Result<ViewmodelVaultShares, DescriptorError> {
    let share = Range::closed(0.0, ViewmodelVaultShares::MAX_SHARE);
    let mut group = open(value, path, "vault field", &["easeIn", "easeOut"])?;
    Ok(ViewmodelVaultShares {
        ease_in: group.number("easeIn", share)?.map(|value| value as f32),
        ease_out: group.number("easeOut", share)?.map(|value| value as f32),
    })
}

fn look_lag(value: RawValue, path: String) -> Result<ViewmodelLookLag, DescriptorError> {
    let trail = Range::closed(0.0, ViewmodelLookLag::MAX_ANGLE);
    let mut group = open(
        value,
        path,
        "look lag field",
        &["yaw", "pitch", "settleRate"],
    )?;
    Ok(ViewmodelLookLag {
        yaw: group.channel("yaw", trail)?,
        pitch: group.channel("pitch", trail)?,
        settle_rate: group.required("settleRate", rate())?,
    })
}

fn kick(value: RawValue, path: String) -> Result<ViewmodelKick, DescriptorError> {
    let mut group = open(value, path, "kick field", &[POSITION, ROTATION, "tension"])?;
    Ok(ViewmodelKick {
        pose: pose(&mut group)?,
        tension: group.required("tension", rate())?,
    })
}

fn reload_dip(value: RawValue, path: String) -> Result<ViewmodelReloadDip, DescriptorError> {
    let allowed = [POSITION, ROTATION, "easeIn", "easeOut"];
    let mut group = open(value, path, "reload dip field", &allowed)?;
    let pose = pose(&mut group)?;
    let default = ViewmodelReloadDip::DEFAULT_SHARE;
    let (ease_in, ease_out) = group.ease_shares(default, default)?;
    Ok(ViewmodelReloadDip {
        pose,
        ease_in,
        ease_out,
    })
}

fn idle_drift(value: RawValue, path: String) -> Result<ViewmodelIdleDrift, DescriptorError> {
    let allowed = [POSITION, ROTATION, "frequency"];
    let mut group = open(value, path, "drift field", &allowed)?;
    Ok(ViewmodelIdleDrift {
        pose: pose(&mut group)?,
        frequency: group.required(
            "frequency",
            Range::positive(ViewmodelIdleDrift::MAX_FREQUENCY),
        )?,
    })
}
