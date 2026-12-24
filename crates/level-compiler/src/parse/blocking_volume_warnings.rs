//! Warnings for a `blocking_volume` a player starts or arrives inside, or a
//! mover passes through.
//! See: context/lib/entity_model.md §7 (Blocking Volumes)

use std::collections::HashMap;

use glam::DVec3;
use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumeRecord};

use super::blocking_volumes::{BLOCKING_VOLUME, centred_at, in_map_units};
use super::player_starts::PLAYER_SPAWN_CLASSNAME;
use super::teleporters::{TeleporterParser, region_centre};
use crate::convex_overlap::{CONTACT_M, ConvexSolid};
use crate::map_data::{LeakSeed, MapKinematicMover, MapKinematicWaypoint};
use crate::map_format::MapFormat;
use crate::mover_pose::path_waypoints;
use crate::mover_sweep::MoverSweep;
use crate::partition::Aabb;

/// How far round a point to look. A point on the seam between two brushes of a
/// volume is inside it, and one on its outer face is not: only the first has
/// the volume on every side.
const BESIDE_M: f64 = 5.0 * CONTACT_M;

/// Four level directions to look in. Turned off the grid, and off its
/// diagonals, so a seam or a face through the point leaves two on each side.
const AROUND: [DVec3; 4] = [
    DVec3::new(0.940, 0.0, 0.342),
    DVec3::new(-0.342, 0.0, 0.940),
    DVec3::new(-0.940, 0.0, -0.342),
    DVec3::new(0.342, 0.0, -0.940),
];

struct Volume {
    /// Its class, the centre of its brushes in map units and whom it stops. The
    /// record it comes from holds no name.
    label: String,
    stops_players: bool,
    brushes: Vec<ConvexSolid>,
}

impl Volume {
    fn new(record: &BlockingVolumeRecord, format: MapFormat) -> Self {
        let stops = match record.blocks {
            BlockedBodies::PLAYERS => "stops players",
            BlockedBodies::NPCS => "stops NPCs",
            _ => "stops players and NPCs",
        };
        let centre = centred_at(region_centre(&record.brushes), format);
        let brushes = record
            .brushes
            .iter()
            .map(|brush| {
                ConvexSolid::new(brush.planes.iter().map(|plane| {
                    let normal = DVec3::from(plane.normal.map(f64::from));
                    (normal, f64::from(plane.distance))
                }))
            })
            .collect();
        Self {
            label: format!("{BLOCKING_VOLUME} {centre} ({stops})"),
            stops_players: record.blocks.stops_players(),
            brushes,
        }
    }

    /// Whether some of the upright line from `low` to `high` is inside.
    fn holds_upright(&self, low: DVec3, high: DVec3) -> bool {
        AROUND.iter().all(|&direction| {
            let aside = direction * BESIDE_M;
            self.brushes
                .iter()
                .any(|brush| brush.holds_line(low + aside, high + aside))
        })
    }

    fn holds_point(&self, point: DVec3) -> bool {
        let reach = DVec3::Y * BESIDE_M;
        self.holds_upright(point - reach, point) && self.holds_upright(point, point + reach)
    }
}

/// Warn for each `player_spawn` among `points` and each arrival of a classic
/// teleporter inside a volume that stops players, and for each mover whose path
/// crosses a volume of any kind. A player spawn is tested from its feet up to
/// its authored origin, an arrival at its point: the compiler does not know a
/// player's size.
pub(super) fn warn_of_misplaced_volumes(
    records: &[BlockingVolumeRecord],
    points: &[LeakSeed],
    teleporters: &TeleporterParser,
    movers: &[MapKinematicMover],
    waypoints: &[MapKinematicWaypoint],
    format: MapFormat,
) {
    if records.is_empty() {
        return;
    }
    let volumes: Vec<Volume> = records
        .iter()
        .map(|record| Volume::new(record, format))
        .collect();
    let stopping_players = || volumes.iter().filter(|volume| volume.stops_players);

    for spawn in points
        .iter()
        .filter(|point| point.classname == PLAYER_SPAWN_CLASSNAME)
    {
        for volume in
            stopping_players().filter(|volume| volume.holds_upright(spawn.point, spawn.authored))
        {
            log::warn!(
                "[Compiler] {} stands inside {}; a player who starts there starts inside a wall",
                spawn.source_label,
                volume.label,
            );
        }
    }

    for (name, destination) in teleporters.classic_arrivals() {
        let arrival = DVec3::from(destination.origin.map(f64::from));
        for volume in stopping_players().filter(|volume| volume.holds_point(arrival)) {
            log::warn!(
                "[Compiler] teleport_destination `{name}` at origin {} is inside {}; \
                 a teleport there is refused, as into a wall",
                in_map_units(arrival, format),
                volume.label,
            );
        }
    }

    let waypoints: HashMap<&str, &MapKinematicWaypoint> = waypoints
        .iter()
        .map(|waypoint| (waypoint.name.as_str(), waypoint))
        .collect();
    for mover in movers {
        let Ok(path) = path_waypoints(&mover.path, &waypoints) else {
            continue;
        };
        let path: Vec<DVec3> = path.iter().map(|waypoint| waypoint.origin).collect();
        let Some(sweep) = MoverSweep::new(&mover.brush_volumes, &path, mover.spin_axis) else {
            continue;
        };
        for volume in volumes
            .iter()
            .filter(|volume| volume.brushes.iter().any(|brush| sweep.crosses(brush)))
        {
            log::warn!(
                "[Compiler] {} crosses {} on its path; it can stick there, or carry riders through",
                mover_label(mover, format),
                volume.label,
            );
        }
    }
}

/// The mover's name, where it has one, and the centre of its brushes as
/// authored.
fn mover_label(mover: &MapKinematicMover, format: MapFormat) -> String {
    let mut bounds = Aabb::empty();
    for brush in &mover.brush_volumes {
        bounds.expand_aabb(&brush.aabb);
    }
    let centre = centred_at(bounds.centroid(), format);
    match mover.name.as_str() {
        "" => format!("kinematic_mover {centre}"),
        name => format!("kinematic_mover `{name}` {centre}"),
    }
}

#[cfg(test)]
#[path = "blocking_volume_warnings/tests.rs"]
mod tests;
