//! Where each player would stand in the level held beside the running one, were
//! it swapped in now. Only this maps a pose into it before a swap.
//! See: context/lib/entity_model.md §7e

use glam::Vec3;
use postretro_entities::EntityId;
use postretro_foundation::{CapsuleParams, PlayerMovementComponent, Seat};
use postretro_sim::seam_stage::SeamStage;

use super::Viewer;
use crate::App;
use crate::local_eye::body_eye;
use crate::runtime_movers::SpawnStateMovers;
use crate::seam_crossing::{SeamSpawnArrival, seat_motion};
use crate::startup::bundle_pose::BundleStart;
use crate::startup::level_loads::SetBuild;

/// The held level's own side of the seam it was loaded through, as its load
/// built it.
pub(crate) struct HeldSeam<'a> {
    /// The seam's index in that level, which need not be the running one's.
    pub(crate) index: u16,
    /// Its seams, bound to no entity.
    pub(crate) stage: &'a SeamStage,
    /// Its movers where they spawn.
    pub(crate) movers: &'a SpawnStateMovers,
    /// Per portal, whether one of them holds it shut from the level's start.
    pub(crate) blocked_at_spawn: &'a [bool],
}

/// One player in the held level.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MappedArrival {
    pub(crate) viewer: Viewer,
    pub(crate) body: Vec3,
    pub(crate) eye: Vec3,
    pub(crate) yaw: f32,
    pub(crate) inside_seam: bool,
    /// Outside the seam, the start they take, among those the level spawns at
    /// through this seam in map order. `None` too in a level with none.
    pub(crate) start: Option<u32>,
    /// The capsule they cross in where it is not a standing one.
    pub(crate) crouched: Option<CapsuleParams>,
}

impl MappedArrival {
    fn at_start(viewer: Viewer, start: &BundleStart) -> Self {
        Self {
            viewer,
            body: start.body,
            eye: start.pose.position,
            yaw: start.pose.yaw,
            inside_seam: false,
            start: start.index,
            crouched: None,
        }
    }
}

/// Every player in the held level, as [`App::map_arrivals`] last found them.
#[derive(Debug, Default)]
pub(crate) struct Arrivals {
    mapped: Vec<MappedArrival>,
    pawns: Vec<(Viewer, Seat, EntityId)>,
    /// The starts given out.
    taken: Vec<u32>,
}

impl Arrivals {
    pub(super) fn mapped(&self) -> &[MappedArrival] {
        &self.mapped
    }
}

impl App {
    /// The held level's side of its seam: `None` until its load holds a bundle,
    /// and for one loaded through none.
    pub(crate) fn held_seam(&self) -> Option<HeldSeam<'_>> {
        let SetBuild::ThroughSeam(name) = &self.level_loads.active()?.set_build else {
            return None;
        };
        let bundle = self.level_loads.held_bundle()?;
        let stage = &bundle.entry.seams;
        Some(HeldSeam {
            index: stage.index_by_name(name)?,
            stage,
            movers: &bundle.collision.spawn_state,
            blocked_at_spawn: &bundle.entry.blocked_at_spawn,
        })
    }

    /// Every player as a frame finds them, over what the frame before found.
    #[cfg(test)]
    pub(crate) fn mapped_arrivals(&self, seam: u16) -> Option<Vec<MappedArrival>> {
        let mut arrivals = Arrivals::default();
        let mapped = [(); 2].map(|()| self.map_arrivals(seam, &mut arrivals));
        mapped[1].then_some(arrivals.mapped)
    }

    /// Bring `into` to every player with a pawn, mapped into the held level: the
    /// local one first, then by seat. One inside the running level's `seam` keeps
    /// its pose against the landmark; one outside takes a start as the swap will
    /// hand them out, but that a start under a player arriving counts as free.
    /// False until the load holds its bundle.
    pub(super) fn map_arrivals(&self, seam: u16, into: &mut Arrivals) -> bool {
        self.map_arrivals_if_held(seam, into).is_some()
    }

    fn map_arrivals_if_held(&self, seam: u16, into: &mut Arrivals) -> Option<()> {
        let Arrivals {
            mapped,
            pawns,
            taken,
        } = into;
        mapped.clear();
        pawns.clear();
        taken.clear();
        let bundle = self.held_level()?;
        let held = self.held_seam()?;
        let name = &held.stage.record(held.index)?.name;
        let session = self.session.as_ref()?;
        let registry = session.scripting.script_ctx.registry.borrow();
        let local = registry.local_player_pawn();
        let local_seat = local
            .and_then(|pawn| registry.seat_for_pawn(pawn))
            .unwrap_or(Seat(0));
        pawns.extend(local.map(|pawn| (Viewer::Local, local_seat, pawn)));
        let seats = session.seat_table.as_ref().map(|table| table.seats());
        pawns.extend(seats.into_iter().flatten().filter_map(|seat| {
            let pawn = registry.pawn_for_seat(seat)?;
            (Some(pawn) != local).then_some((Viewer::Remote(seat), seat, pawn))
        }));

        let mut facing = session.client_facing();
        let local_view = (self.camera.yaw, self.camera.pitch);
        for &(viewer, seat, pawn) in &*pawns {
            let Ok(movement) = registry.get_component::<PlayerMovementComponent>(pawn) else {
                continue;
            };
            let inside = seat_motion(
                &self.seam_stage,
                seam,
                &registry,
                (seat, pawn),
                local_view,
                &mut facing,
            )
            .and_then(|motion| SeamSpawnArrival::resolve(held.stage, name, motion));
            mapped.push(match inside {
                Some(arrival) => {
                    let body = arrival.body_point();
                    MappedArrival {
                        viewer,
                        body,
                        eye: body_eye(body, &movement.capsule),
                        yaw: arrival.view_yaw(),
                        inside_seam: true,
                        start: None,
                        crouched: arrival.motion.crouched_capsule.clone(),
                    }
                }
                None => {
                    let start = match viewer {
                        Viewer::Local => self.bundle_first_start(bundle),
                        Viewer::Remote(_) => self.bundle_joiner_start(bundle, taken),
                    };
                    taken.extend(start.index);
                    MappedArrival::at_start(viewer, &start)
                }
            });
        }
        Some(())
    }
}
