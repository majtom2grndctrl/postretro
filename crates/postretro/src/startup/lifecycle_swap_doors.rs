//! The doors of the seam a swap came through, across its level's `levelLoad`. A
//! crossing counts them shut, since they wait to be told to open; a script that
//! opens one as the level begins shows its players what the crossing never
//! looked at.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use postretro_entities::{ComponentKind, ComponentValue, KinematicMoverComponent};
use postretro_level_format::kinematic_geometry::holds_shut_from_start;

use crate::App;

impl App {
    /// The movers, by id, that hold shut a way out of the running level's seam
    /// `seam`.
    pub(super) fn doors_held_shut_at(&self, seam: &str) -> Vec<u32> {
        let Some(level) = self.level.as_ref() else {
            return Vec::new();
        };
        let index = level.seams.seams.iter().position(|door| door.name == seam);
        let windows = level.seam_windows.as_ref();
        let window = index.and_then(|index| windows?.record_for(index));
        let Some(cells) = window.map(|window| &window.seam_cells) else {
            return Vec::new();
        };
        let inside = |cell: usize| cells.iter().any(|&seam_cell| seam_cell as usize == cell);
        let leads_out = |&portal: &u32| {
            let portal = level.portals.get(portal as usize);
            portal.is_some_and(|portal| inside(portal.front_cell) != inside(portal.back_cell))
        };
        self.doors_where(|door| {
            holds_shut_from_start(door.waypoints.len(), door.started)
                && door.sealed_portal_ids.iter().any(leads_out)
        })
    }

    /// `levelLoad` fired: name each of the doors `shut` before it that it
    /// started.
    pub(super) fn warn_of_doors_started(&self, seam: &str, shut: &[u32]) {
        let started = self.doors_where(|door| door.started && shut.contains(&door.mover_id));
        let Some(level) = self.level.as_ref().filter(|_| !started.is_empty()) else {
            return;
        };
        let movers = level.kinematic_geometry.movers.iter();
        let names: Vec<String> = movers
            .filter(|mover| started.contains(&mover.mover_id))
            .map(|mover| format!("`{}`", mover.name))
            .collect();
        log::warn!(
            "[Swap] `levelLoad` in `{}` starts a door of seam `{seam}` that the crossing counted \
             shut: {}. Its players watch it open on a part of the map that may still be loading \
             in. Start it from the seam's `arrive` event or a trigger.",
            self.running_level_identity(),
            names.join(", "),
        );
    }

    fn doors_where(&self, holds: impl Fn(&KinematicMoverComponent) -> bool) -> Vec<u32> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let registry = session.scripting.script_ctx.registry.borrow();
        let movers = registry.iter_with_kind(ComponentKind::KinematicMover);
        movers
            .filter_map(|(_, value)| match value {
                ComponentValue::KinematicMover(door) if holds(door) => Some(door.mover_id),
                _ => None,
            })
            .collect()
    }
}
