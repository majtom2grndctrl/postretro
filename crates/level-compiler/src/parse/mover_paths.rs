// Mover paths: each mover's waypoint chain, resolved once every entity is read.
// See: context/lib/build_pipeline.md §Map groups, §Custom FGD

use std::collections::HashSet;

use glam::DVec3;
use postretro_level_format::kinematic_geometry::KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH;
use shambler::GeoMap;

use super::build_brush_volumes;
use super::kinematic_movers::PendingKinematicMover;
use crate::map_data::{MapKinematicMover, MapPathNode};
use crate::name_scope::{GroupId, GroupTree, Lookup, NameTable};

/// A `kinematic_waypoint`, read before anything refers to it.
pub(super) struct PendingWaypoint {
    pub(super) name: String,
    /// The waypoint after this one; blank ends the path.
    pub(super) next: String,
    pub(super) origin: DVec3,
    pub(super) group: Option<GroupId>,
    /// How a diagnostic points at the entity in the source map.
    pub(super) source_label: String,
}

pub(super) fn resolve_kinematic_movers(
    geo_map: &GeoMap,
    pending_movers: Vec<PendingKinematicMover>,
    waypoints: &[PendingWaypoint],
    groups: &GroupTree,
    scale: f64,
) -> anyhow::Result<Vec<MapKinematicMover>> {
    let mut names = NameTable::default();
    for (index, waypoint) in waypoints.iter().enumerate() {
        if !waypoint.origin.is_finite() {
            anyhow::bail!(
                "kinematic_waypoint `{}` origin is non-finite: {:?}",
                waypoint.name,
                waypoint.origin
            );
        }
        names.insert(groups, &waypoint.name, waypoint.group, index);
    }
    let mut reached = HashSet::new();
    let mut movers = Vec::with_capacity(pending_movers.len());

    for pending in pending_movers {
        let path = resolve_path(&pending, waypoints, &names, groups)?;
        reached.extend(path.iter().copied());
        let first = &waypoints[path[0]];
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
            nodes: path
                .iter()
                .map(|&index| MapPathNode {
                    name: waypoints[index].name.clone(),
                    origin: waypoints[index].origin,
                })
                .collect(),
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

    for (index, waypoint) in waypoints.iter().enumerate() {
        if !reached.contains(&index) {
            log::warn!(
                "[Compiler] kinematic_waypoint `{}` ({}, {}) is not reached by any kinematic_mover path",
                waypoint.name,
                waypoint.source_label,
                groups.describe(waypoint.group)
            );
        }
    }

    Ok(movers)
}

/// The waypoints on a mover's path, in travel order, as indices into
/// `waypoints`. `path` is looked up from the mover, and each `next` from the
/// waypoint that states it, so a path that enters a group stays in it.
fn resolve_path(
    mover: &PendingKinematicMover,
    waypoints: &[PendingWaypoint],
    names: &NameTable,
    groups: &GroupTree,
) -> anyhow::Result<Vec<usize>> {
    // Copies share every name, so a message says which mover it means.
    let subject = || {
        format!(
            "kinematic_mover `{}` (entity {}, {})",
            mover.name,
            mover.entity_index,
            groups.describe(mover.group)
        )
    };
    let place = |index: usize| {
        let waypoint = &waypoints[index];
        format!(
            "{} {}",
            waypoint.source_label,
            groups.describe(waypoint.group)
        )
    };
    let mut path: Vec<usize> = Vec::new();
    let mut from = mover.group;
    let mut name = mover.path.as_str();
    let mut warned: Vec<(GroupId, GroupId)> = Vec::new();

    loop {
        let index = match names.closest(groups, from, name) {
            Lookup::Found(index) => index,
            Lookup::Missing => {
                anyhow::bail!("{} path references unknown waypoint `{name}`", subject())
            }
            Lookup::Ambiguous(matches) => {
                let matches: Vec<String> = matches.into_iter().map(place).collect();
                anyhow::bail!(
                    "{} path reaches an ambiguous waypoint name `{name}`; these are equally close: {}",
                    subject(),
                    matches.join("; ")
                );
            }
        };
        let waypoint = &waypoints[index];
        // The mover's own copy counts at every step, or a path that goes by an
        // ungrouped waypoint would cross to another copy unseen.
        let crossing = [mover.group, from]
            .into_iter()
            .filter_map(|start| groups.copies_between(start, waypoint.group))
            .find(|crossing| !warned.contains(crossing));
        if let Some((own, other)) = crossing {
            log::warn!(
                "[Compiler] {} path leaves {} for waypoint `{name}` in its copy, {}; the path finds none in {}",
                subject(),
                groups.label(own),
                groups.label(other),
                groups.label(own)
            );
            warned.push((own, other));
        }
        if path.contains(&index) {
            anyhow::bail!(
                "{} path `{}` contains waypoint cycle at `{name}`",
                subject(),
                mover.path
            );
        }
        if let Some(&earlier) = path
            .iter()
            .find(|&&index| waypoints[index].name == waypoint.name)
        {
            anyhow::bail!(
                "{} path reaches two waypoints named `{name}`: {}, and {}; a node name must be unique within one path",
                subject(),
                place(earlier),
                place(index)
            );
        }
        if let Some(&previous) = path.last() {
            let previous = &waypoints[previous];
            // Measured as the level file stores it: two points that narrow to
            // one would build a level that does not load.
            let distance = previous
                .origin
                .as_vec3()
                .distance(waypoint.origin.as_vec3());
            if distance <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH {
                anyhow::bail!(
                    "{} path has zero-length segment between waypoints `{}` and `{}`",
                    subject(),
                    previous.name,
                    waypoint.name
                );
            }
        }
        path.push(index);
        if waypoint.next.trim().is_empty() {
            break;
        }
        from = waypoint.group;
        name = waypoint.next.as_str();
    }

    if path.len() < 2 && mover.spin_speed_deg_s == 0.0 {
        anyhow::bail!(
            "{} path `{}` resolves to fewer than two waypoints without non-zero spin_speed",
            subject(),
            mover.path
        );
    }

    Ok(path)
}
