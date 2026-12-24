// Mover paths: each mover's waypoint chain, resolved once every entity is read.
// See: context/lib/build_pipeline.md §Custom FGD

use std::collections::{HashMap, HashSet};

use postretro_level_format::kinematic_geometry::KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH;
use shambler::GeoMap;

use super::build_brush_volumes;
use super::kinematic_movers::PendingKinematicMover;
use crate::map_data::{MapKinematicMover, MapKinematicWaypoint};

pub(super) fn resolve_kinematic_movers(
    geo_map: &GeoMap,
    pending_movers: Vec<PendingKinematicMover>,
    waypoints: &[MapKinematicWaypoint],
    scale: f64,
) -> anyhow::Result<Vec<MapKinematicMover>> {
    validate_kinematic_waypoints(waypoints)?;
    let waypoint_by_name: HashMap<&str, &MapKinematicWaypoint> = waypoints
        .iter()
        .map(|waypoint| (waypoint.name.as_str(), waypoint))
        .collect();
    let mut reached_waypoints = HashSet::new();
    let mut movers = Vec::with_capacity(pending_movers.len());

    for pending in pending_movers {
        let path = resolve_kinematic_path(&pending, &waypoint_by_name)?;
        for waypoint_name in &path {
            reached_waypoints.insert(waypoint_name.clone());
        }
        let first = waypoint_by_name[pending.path.as_str()];
        if let Some(authored_origin) = pending.authored_origin {
            let delta = authored_origin - first.origin;
            if delta.length() > 0.001 {
                log::warn!(
                    "[Compiler] kinematic_mover `{}` authored origin {:?} differs from first waypoint `{}` at {:?}",
                    pending.name,
                    authored_origin,
                    first.name,
                    first.origin
                );
            }
        }

        let brush_volumes = build_brush_volumes(geo_map, &pending.brush_ids, scale);
        movers.push(MapKinematicMover {
            mover_id: movers.len() as u32,
            name: pending.name,
            tags: pending.tags,
            origin: first.origin,
            authored_origin: pending.authored_origin,
            path: pending.path,
            speed: pending.speed,
            wait_ms: pending.wait_ms,
            spin_axis: pending.spin_axis,
            spin_speed_deg_s: pending.spin_speed_deg_s,
            spin_accel_deg_s2: pending.spin_accel_deg_s2,
            carry_yaw: pending.carry_yaw,
            block_policy: pending.block_policy,
            crush_damage: pending.crush_damage,
            crush_interval_ms: pending.crush_interval_ms,
            auto_close_ms: pending.auto_close_ms,
            open_event: pending.open_event,
            close_event: pending.close_event,
            blocked_event: pending.blocked_event,
            crush_event: pending.crush_event,
            open_sound: pending.open_sound,
            close_sound: pending.close_sound,
            blocked_sound: pending.blocked_sound,
            crush_sound: pending.crush_sound,
            crush_damage_type: pending.crush_damage_type,
            light_ramp_start: pending.light_ramp_start,
            light_ramp_end: pending.light_ramp_end,
            light_bounces: pending.light_bounces,
            light_poses: pending.light_poses,
            move_mode: pending.move_mode,
            start_on_spawn: pending.start_on_spawn,
            brush_volumes,
        });
    }

    for waypoint in waypoints {
        if !reached_waypoints.contains(&waypoint.name) {
            log::warn!(
                "[Compiler] kinematic_waypoint `{}` is not reached by any kinematic_mover path",
                waypoint.name
            );
        }
    }

    Ok(movers)
}

pub(super) fn validate_kinematic_waypoints(
    waypoints: &[MapKinematicWaypoint],
) -> anyhow::Result<()> {
    let mut names = HashSet::new();
    for waypoint in waypoints {
        if !waypoint.origin.is_finite() {
            anyhow::bail!(
                "kinematic_waypoint `{}` origin is non-finite: {:?}",
                waypoint.name,
                waypoint.origin
            );
        }
        if !names.insert(waypoint.name.as_str()) {
            anyhow::bail!("duplicate kinematic_waypoint name `{}`", waypoint.name);
        }
    }
    Ok(())
}

pub(super) fn resolve_kinematic_path(
    mover: &PendingKinematicMover,
    waypoint_by_name: &HashMap<&str, &MapKinematicWaypoint>,
) -> anyhow::Result<Vec<String>> {
    let mut path: Vec<String> = Vec::new();
    let mut current = mover.path.as_str();
    let mut seen = HashSet::new();

    loop {
        if !seen.insert(current.to_string()) {
            anyhow::bail!(
                "kinematic_mover `{}` path `{}` contains waypoint cycle at `{current}`",
                mover.name,
                mover.path
            );
        }
        let Some(waypoint) = waypoint_by_name.get(current) else {
            anyhow::bail!(
                "kinematic_mover `{}` path references unknown waypoint `{current}`",
                mover.name
            );
        };
        if let Some(previous_name) = path.last() {
            let previous = waypoint_by_name[previous_name.as_str()];
            if (previous.origin - waypoint.origin).length()
                <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH as f64
            {
                anyhow::bail!(
                    "kinematic_mover `{}` path has zero-length segment between waypoints `{}` and `{}`",
                    mover.name,
                    previous.name,
                    waypoint.name
                );
            }
        }
        path.push(waypoint.name.clone());
        if waypoint.next.trim().is_empty() {
            break;
        }
        current = waypoint.next.as_str();
    }

    if path.len() < 2 && mover.spin_speed_deg_s == 0.0 {
        anyhow::bail!(
            "kinematic_mover `{}` path `{}` resolves to fewer than two waypoints without non-zero spin_speed",
            mover.name,
            mover.path
        );
    }

    Ok(path)
}
