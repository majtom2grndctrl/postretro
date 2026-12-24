// The `movement` entries players and NPCs share, and an NPC's whole `movement`
// block, judged once for the QuickJS and Luau parsers so both runtimes accept
// and reject alike, with the same diagnostics.
// See: context/lib/scripting.md §1 (parser twins)

use postretro_foundation::data_descriptors::{
    KnockbackResponse, NpcMovementDescriptor, SharedMovementParams, SlopeFalloffPoint, SlopeParams,
};

use super::strict_block::{Fields, RawValue, invalid, unchecked_number};
use super::{DescriptorError, validate_positive_finite};

const MOVEMENT: &str = "movement";
const SHARED_KEYS: [&str; 3] = ["slopes", "knockback", "spacingRadius"];

/// Every key only a player's `movement` takes.
const PLAYER_KEYS: [&str; 14] = [
    "capsule",
    "ground",
    "air",
    "fall",
    "stuckStopEnabled",
    "stuckStopThreshold",
    "dash",
    "forgiveness",
    "crouch",
    "slide",
    "swim",
    "vault",
    "viewFeel",
    "sounds",
];

/// How deep a shared entry nests: `slopes`, its `falloff` list, and a point.
pub(crate) const SHARED_ENTRY_DEPTH: u8 = 3;

/// The same inside an NPC's `movement` block.
pub(crate) const NPC_MOVEMENT_DEPTH: u8 = SHARED_ENTRY_DEPTH + 1;

/// Read the shared entries of a player's `movement` through `read`, which
/// returns `None` for an absent or nil key.
pub(crate) fn shared_movement_from_entries(
    mut read: impl FnMut(&str) -> Result<Option<RawValue>, DescriptorError>,
) -> Result<SharedMovementParams, DescriptorError> {
    let [slopes_key, knockback_key, spacing_key] = SHARED_KEYS;
    let path_of = |key: &str| format!("{MOVEMENT}.{key}");
    let slopes = match read(slopes_key)? {
        Some(value) => slopes(value, path_of(slopes_key))?,
        None => SlopeParams::default(),
    };
    let knockback = match read(knockback_key)? {
        Some(value) => knockback(value, path_of(knockback_key))?,
        None => KnockbackResponse::default(),
    };
    let spacing_radius = match read(spacing_key)? {
        Some(value) => {
            let path = path_of(spacing_key);
            Some(validate_positive_finite(
                unchecked_number(value, &path)?,
                &path,
            )?)
        }
        None => None,
    };
    Ok(SharedMovementParams {
        slopes,
        knockback,
        spacing_radius,
    })
}

/// Read the `movement` block of a descriptor that has `behavior`.
pub(crate) fn npc_movement_from_value(
    value: RawValue,
) -> Result<NpcMovementDescriptor, DescriptorError> {
    let mut block = Fields::open(
        value,
        MOVEMENT.to_string(),
        |key| {
            let whose = if PLAYER_KEYS.contains(&key) {
                "is a player's"
            } else {
                "is not a movement field"
            };
            format!(
                "`{MOVEMENT}.{key}` {whose}; the `movement` of a descriptor with `behavior` takes slopes, knockback or spacingRadius"
            )
        },
        &SHARED_KEYS,
    )?;
    let shared = shared_movement_from_entries(|key| Ok(block.take(key).map(|(value, _)| value)))?;
    Ok(NpcMovementDescriptor { shared })
}

/// A leftover `ground.maxSlope`. `ground` otherwise ignores unknown keys, so
/// the player would silently climb by the default.
pub(crate) fn moved_max_slope() -> DescriptorError {
    invalid(
        "`movement.ground.maxSlope` has been replaced; author `movement.slopes` instead: `climbAngle` is the steepest slope climbed at full speed, and `falloff` says what happens past it"
            .to_string(),
    )
}

/// A leftover `capsule.spacingRadius`, for the same reason.
pub(crate) fn moved_capsule_spacing_radius() -> DescriptorError {
    invalid(
        "`movement.capsule.spacingRadius` has moved; author `movement.spacingRadius` instead"
            .to_string(),
    )
}

/// Refuse the entries `behavior` once held, naming where each now lives. Runs
/// before serde, which would only call them unknown. A JS `null` is absent, as
/// Luau `nil` is, and is dropped so serde does not see it.
pub(crate) fn reject_moved_behavior_entries(
    behavior: &mut serde_json::Value,
) -> Result<(), DescriptorError> {
    let Some(fields) = behavior.as_object_mut() else {
        return Ok(());
    };
    for key in ["knockback", "spacingRadius"] {
        if fields.remove(key).is_some_and(|value| !value.is_null()) {
            return Err(invalid(format!(
                "`components.behavior.{key}` has moved; author `components.movement.{key}` instead"
            )));
        }
    }
    Ok(())
}

fn slopes(value: RawValue, path: String) -> Result<SlopeParams, DescriptorError> {
    let unknown_path = path.clone();
    let mut block = Fields::open(
        value,
        path,
        |key| {
            format!("`{unknown_path}.{key}` is not a slopes field; expected climbAngle or falloff")
        },
        &["climbAngle", "falloff"],
    )?;
    let climb_angle = block.unchecked("climbAngle")?;
    let falloff = match block.take("falloff") {
        Some((value, path)) => Some(falloff(value, &path)?),
        None => None,
    };
    SlopeParams::validated(climb_angle, falloff)
}

fn falloff(value: RawValue, path: &str) -> Result<Vec<SlopeFalloffPoint>, DescriptorError> {
    let points = match value {
        RawValue::List(points) => points,
        // Luau cannot tell an empty list from an empty block.
        RawValue::Block(block) if block.fields.is_empty() => Vec::new(),
        _ => {
            return Err(invalid(format!(
                "`{path}` must be a list of `degreesPast` and `speedScale` points"
            )));
        }
    };
    points
        .into_iter()
        .enumerate()
        .map(|(index, point)| {
            let path = format!("{path}[{index}]");
            let unknown_path = path.clone();
            let mut point = Fields::open(
                point,
                path,
                |key| {
                    format!(
                        "`{unknown_path}.{key}` is not a falloff point field; expected degreesPast or speedScale"
                    )
                },
                &["degreesPast", "speedScale"],
            )?;
            Ok(SlopeFalloffPoint {
                degrees_past: point.required_unchecked("degreesPast")?,
                speed_scale: point.required_unchecked("speedScale")?,
            })
        })
        .collect()
}

fn knockback(value: RawValue, path: String) -> Result<KnockbackResponse, DescriptorError> {
    let default = KnockbackResponse::default();
    let block_path = path.clone();
    let mut block = Fields::open(
        value,
        path,
        |key| {
            format!(
                "`{block_path}.{key}` is not a knockback field; expected scale, groundDrag, airDrag or control"
            )
        },
        &["scale", "groundDrag", "airDrag", "control"],
    )?;
    let response = KnockbackResponse {
        scale: block.unchecked("scale")?.unwrap_or(default.scale),
        ground_drag: block
            .unchecked("groundDrag")?
            .unwrap_or(default.ground_drag),
        air_drag: block.unchecked("airDrag")?.unwrap_or(default.air_drag),
        control: block.unchecked("control")?.unwrap_or(default.control),
    };
    response.validate(&block_path)?;
    Ok(response)
}
