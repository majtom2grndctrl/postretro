// `kinematic_mover` keys, read into a mover that waits for its path.
// See: context/lib/build_pipeline.md §Custom FGD

use std::collections::HashMap;

use glam::DVec3;
use shambler::brush::BrushId;

use super::{non_blank, parse_finite_f32, parse_optional_finite_f32, quake_to_engine};
use crate::map_data::KinematicMoveMode;
use crate::mover_light_gate::MAX_POSES;
use crate::name_scope::GroupId;

#[derive(Debug)]
pub(super) struct PendingKinematicMover {
    /// The innermost group that holds the mover, where its `path` lookup starts.
    pub(super) group: Option<GroupId>,
    /// Its position among the map's entities, for a diagnostic.
    pub(super) entity_index: usize,
    pub(super) name: String,
    pub(super) tags: Vec<String>,
    pub(super) authored_origin: Option<DVec3>,
    pub(super) path: String,
    pub(super) speed: f32,
    pub(super) wait_ms: f32,
    pub(super) spin_axis: [f32; 3],
    pub(super) spin_speed_deg_s: f32,
    pub(super) spin_accel_deg_s2: f32,
    pub(super) carry_yaw: bool,
    pub(super) block_policy: String,
    pub(super) crush_damage: f32,
    pub(super) crush_interval_ms: f32,
    pub(super) auto_close_ms: Option<f32>,
    pub(super) open_event: Option<String>,
    pub(super) close_event: Option<String>,
    pub(super) blocked_event: Option<String>,
    pub(super) crush_event: Option<String>,
    pub(super) open_sound: Option<String>,
    pub(super) close_sound: Option<String>,
    pub(super) blocked_sound: Option<String>,
    pub(super) crush_sound: Option<String>,
    pub(super) crush_damage_type: Option<String>,
    pub(super) light_ramp_start: f32,
    pub(super) light_ramp_end: f32,
    pub(super) light_bounces: Option<u32>,
    pub(super) light_poses: Option<u32>,
    pub(super) move_mode: KinematicMoveMode,
    pub(super) start_on_spawn: bool,
    pub(super) brush_ids: Vec<BrushId>,
}

pub(super) fn parse_kinematic_mover(
    props: &HashMap<String, String>,
    authored_origin: Option<DVec3>,
    brush_ids: Vec<BrushId>,
    group: Option<GroupId>,
    entity_index: usize,
) -> anyhow::Result<PendingKinematicMover> {
    let name = props
        .get("name")
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let path = props
        .get("path")
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    if path.is_empty() {
        anyhow::bail!("kinematic_mover `{name}` missing required `path` waypoint name");
    }

    let speed = parse_optional_finite_f32(props, "speed", 1.0, "kinematic_mover", &name)?;
    if speed <= 0.0 {
        anyhow::bail!("kinematic_mover `{name}` `speed` must be finite and positive, got {speed}");
    }

    let wait_ms = parse_optional_finite_f32(props, "wait_ms", 0.0, "kinematic_mover", &name)?;
    if wait_ms < 0.0 {
        anyhow::bail!(
            "kinematic_mover `{name}` `wait_ms` must be finite and non-negative, got {wait_ms}"
        );
    }

    let spin_speed_deg_s =
        parse_optional_finite_f32(props, "spin_speed", 0.0, "kinematic_mover", &name)?;
    let spin_accel_deg_s2 =
        parse_optional_finite_f32(props, "spin_accel", 0.0, "kinematic_mover", &name)?;
    if spin_speed_deg_s != 0.0 && spin_speed_deg_s.to_radians() == 0.0 {
        anyhow::bail!(
            "kinematic_mover `{name}` non-zero `spin_speed` becomes zero after conversion to radians/sec"
        );
    }
    if spin_accel_deg_s2 < 0.0 {
        anyhow::bail!(
            "kinematic_mover `{name}` `spin_accel` must be finite and non-negative, got {spin_accel_deg_s2}"
        );
    }
    if spin_accel_deg_s2 > 0.0 && spin_accel_deg_s2.to_radians() == 0.0 {
        anyhow::bail!(
            "kinematic_mover `{name}` positive `spin_accel` becomes zero after conversion to radians/sec²"
        );
    }
    let spin_axis = parse_kinematic_spin_axis(props, &name, spin_speed_deg_s)?;

    let carry_yaw = match props
        .get("carry_yaw")
        .map(|value| value.trim())
        .unwrap_or("0")
    {
        "1" | "true" | "True" => true,
        "0" | "false" | "False" => false,
        other => {
            anyhow::bail!(
                "kinematic_mover `{name}` `carry_yaw` must be `0`, `1`, `false`, `true`, `False`, or `True`, got `{other}`"
            );
        }
    };

    let block_policy = match props
        .get("block_policy")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .unwrap_or("displace")
    {
        policy @ ("displace" | "reverse" | "stop" | "crush") => policy.to_string(),
        other => {
            anyhow::bail!(
                "kinematic_mover `{name}` `block_policy` must be `displace`, `reverse`, `stop`, or `crush`, got `{other}`"
            );
        }
    };
    let crush_damage =
        parse_optional_finite_f32(props, "crush_damage", 0.0, "kinematic_mover", &name)?;
    if crush_damage < 0.0 {
        anyhow::bail!(
            "kinematic_mover `{name}` `crush_damage` must be finite and non-negative, got {crush_damage}"
        );
    }
    let crush_interval_ms =
        parse_optional_finite_f32(props, "crush_interval_ms", 0.0, "kinematic_mover", &name)?;
    if crush_interval_ms < 0.0 {
        anyhow::bail!(
            "kinematic_mover `{name}` `crush_interval_ms` must be finite and non-negative, got {crush_interval_ms}"
        );
    }
    let auto_close_ms = props
        .get("auto_close_ms")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(|value| {
            value.parse::<f32>().map_err(|_| {
                anyhow::anyhow!(
                    "kinematic_mover `{name}` `auto_close_ms` must be a finite number, got `{value}`"
                )
            })
        })
        .transpose()?;
    if auto_close_ms.is_some_and(|value| !value.is_finite() || value < 0.0) {
        anyhow::bail!(
            "kinematic_mover `{name}` `auto_close_ms` must be finite and non-negative, got {}",
            auto_close_ms.expect("checked as present")
        );
    }
    // Events and sound keys share one rule: trimmed, and blank reads as absent.
    let optional_event = |key: &str| {
        props
            .get(key)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let open_event = optional_event("open_event");
    let close_event = optional_event("close_event");
    let blocked_event = optional_event("blocked_event");
    let crush_event = optional_event("crush_event");
    let open_sound = optional_event("open_sound");
    let close_sound = optional_event("close_sound");
    let blocked_sound = optional_event("blocked_sound");
    let crush_sound = optional_event("crush_sound");
    // A damage-type name; the engine resolves it against the mod's registered
    // types at level load and warns on an unknown one.
    let crush_damage_type = optional_event("crush_damage_type");
    let (light_ramp_start, light_ramp_end) = parse_kinematic_light_ramp(props, &name)?;
    let light_bounces = parse_kinematic_light_bounces(props, &name)?;
    let light_poses = parse_kinematic_light_poses(props, &name)?;

    let move_mode = match props
        .get("move_mode")
        .map(|value| value.trim())
        .unwrap_or("once")
    {
        "once" | "0" => KinematicMoveMode::Once,
        "ping_pong" | "1" => KinematicMoveMode::PingPong,
        other => {
            anyhow::bail!(
                "kinematic_mover `{name}` `move_mode` must be `once` or `ping_pong`, got `{other}`"
            );
        }
    };

    let start_on_spawn = match props
        .get("start_on_spawn")
        .map(|value| value.trim())
        .unwrap_or("1")
    {
        "1" | "true" | "True" => true,
        "0" | "false" | "False" => false,
        other => {
            anyhow::bail!("kinematic_mover `{name}` `start_on_spawn` must be 0/1, got `{other}`");
        }
    };

    let tags = props
        .get("_tags")
        .map(|s| s.split_whitespace().map(|tag| tag.to_string()).collect())
        .unwrap_or_default();

    Ok(PendingKinematicMover {
        group,
        entity_index,
        name,
        tags,
        authored_origin,
        path,
        speed,
        wait_ms,
        spin_axis,
        spin_speed_deg_s,
        spin_accel_deg_s2,
        carry_yaw,
        block_policy,
        crush_damage,
        crush_interval_ms,
        auto_close_ms,
        open_event,
        close_event,
        blocked_event,
        crush_event,
        open_sound,
        close_sound,
        blocked_sound,
        crush_sound,
        crush_damage_type,
        light_ramp_start,
        light_ramp_end,
        light_bounces,
        light_poses,
        move_mode,
        start_on_spawn,
        brush_ids,
    })
}

/// The mover's light ramp keys, `light_ramp_start` (default 0) and
/// `light_ramp_end` (default 1): the travel window its light state ramps
/// across. Each must be a finite number, with `0 <= start < end <= 1`; a
/// blank key is absent. A start of `-0` reads as 0.
pub(super) fn parse_kinematic_light_ramp(
    props: &HashMap<String, String>,
    name: &str,
) -> anyhow::Result<(f32, f32)> {
    let key = |key: &str, default: f32| {
        non_blank(props, key).map_or(Ok(default), |raw| {
            parse_finite_f32(raw, key, "kinematic_mover", name)
        })
    };
    // `-0` parses as −0.0; adding +0.0 turns it into +0.0 and leaves every
    // other value as it is, so one ramp has one encoding in id 57.
    let start = key("light_ramp_start", 0.0)? + 0.0;
    let end = key("light_ramp_end", 1.0)?;
    if !(0.0..end).contains(&start) || end > 1.0 {
        anyhow::bail!(
            "kinematic_mover `{name}` `light_ramp_start` and `light_ramp_end` must satisfy \
             0 <= light_ramp_start < light_ramp_end <= 1, got {start} and {end}"
        );
    }
    Ok((start, end))
}

/// The mover's `light_bounces` key: how many static bounces its poses
/// re-bake, an integer of at least 0. Absent or blank re-bakes every bounce
/// the SH base bakes. The integer reads as the map's other integer keys do
/// (`priority`, `_stream_priority`): an optional sign, so `+2` is 2 and `-0`
/// is 0. A negative, fractional or non-numeric value fails the build, naming
/// the mover, as does one past `u32::MAX`, which says it is too large.
pub(super) fn parse_kinematic_light_bounces(
    props: &HashMap<String, String>,
    name: &str,
) -> anyhow::Result<Option<u32>> {
    let Some(raw) = non_blank(props, "light_bounces") else {
        return Ok(None);
    };
    let too_large = || {
        anyhow::anyhow!(
            "kinematic_mover `{name}` `light_bounces` `{raw}` is too large: it must be at most \
             {}, and any count past the level's bounces bakes them all",
            u32::MAX
        )
    };
    let not_a_count = || {
        anyhow::anyhow!(
            "kinematic_mover `{name}` `light_bounces` must be an integer of at least 0, \
             got `{raw}`"
        )
    };
    match raw.parse::<i64>() {
        Ok(value) if value < 0 => Err(not_a_count()),
        Ok(value) => u32::try_from(value).map(Some).map_err(|_| too_large()),
        Err(error) if *error.kind() == std::num::IntErrorKind::PosOverflow => Err(too_large()),
        Err(_) => Err(not_a_count()),
    }
}

/// The mover's `light_poses` key: how many even poses the mover probe
/// channel bakes along its path, termini included, an integer of at least 2,
/// and no geometry poses. Absent or blank places them automatically: even
/// poses about one probe spacing apart, up to a cap, plus geometry poses
/// where the mover's brushes start or stop enclosing a probe. Reads
/// as `light_bounces` does, with an optional sign; anything else fails the
/// build naming the mover, as does a count past the most poses a path can
/// place ([`MAX_POSES`]), which says it is too large. Placement refuses that
/// count again before it allocates.
pub(super) fn parse_kinematic_light_poses(
    props: &HashMap<String, String>,
    name: &str,
) -> anyhow::Result<Option<u32>> {
    let Some(raw) = non_blank(props, "light_poses") else {
        return Ok(None);
    };
    let too_large = || {
        anyhow::anyhow!(
            "kinematic_mover `{name}` `light_poses` `{raw}` is too large: it must be at most \
             {MAX_POSES}, the most poses a path can place; past it, neighbouring poses fall on \
             one point of travel"
        )
    };
    let not_a_count = || {
        anyhow::anyhow!(
            "kinematic_mover `{name}` `light_poses` must be an integer of at least 2 (2 bakes \
             only the path's two ends), got `{raw}`"
        )
    };
    match raw.parse::<i64>() {
        Ok(value) if value < 2 => Err(not_a_count()),
        Ok(value) => u32::try_from(value)
            .ok()
            .filter(|&count| count <= MAX_POSES)
            .map(Some)
            .ok_or_else(too_large),
        Err(error) if *error.kind() == std::num::IntErrorKind::PosOverflow => Err(too_large()),
        Err(_) => Err(not_a_count()),
    }
}

pub(super) fn parse_kinematic_spin_axis(
    props: &HashMap<String, String>,
    name: &str,
    spin_speed_deg_s: f32,
) -> anyhow::Result<[f32; 3]> {
    let Some(raw) = props.get("spin_axis") else {
        if spin_speed_deg_s != 0.0 {
            anyhow::bail!(
                "kinematic_mover `{name}` `spin_axis` must be finite and non-zero when `spin_speed` is non-zero"
            );
        }
        return Ok([0.0; 3]);
    };

    let components: Vec<&str> = raw.split_whitespace().collect();
    if components.len() != 3 {
        anyhow::bail!(
            "kinematic_mover `{name}` `spin_axis` must contain exactly three components, got `{raw}`"
        );
    }
    let mut axis = [0.0f32; 3];
    for (index, component) in components.iter().enumerate() {
        let parsed: f32 = component.parse().map_err(|error| {
            anyhow::anyhow!(
                "kinematic_mover `{name}` `spin_axis` component {index} `{component}` is not a valid float: {error}"
            )
        })?;
        if !parsed.is_finite() {
            anyhow::bail!(
                "kinematic_mover `{name}` `spin_axis` component {index} is not finite: `{component}`"
            );
        }
        axis[index] = parsed;
    }

    let axis = quake_to_engine(DVec3::new(
        f64::from(axis[0]),
        f64::from(axis[1]),
        f64::from(axis[2]),
    ));
    let length = axis.length();
    if length == 0.0 {
        if spin_speed_deg_s != 0.0 {
            anyhow::bail!(
                "kinematic_mover `{name}` `spin_axis` must be finite and non-zero when `spin_speed` is non-zero"
            );
        }
        return Ok([0.0; 3]);
    }

    let axis = axis / length;
    Ok([axis.x as f32, axis.y as f32, axis.z as f32])
}
