//! Which baked lights the held level will promote on the frame that enters it,
//! asked of the renderer ahead, so the rows they change compose while the
//! running level is still played.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Held compose)

use glam::{Mat4, Quat, Vec3};
use postretro_entities::components::mesh::MeshComponent;
use postretro_model::ModelHandle;
use postretro_render_data::cone_frustum::Aabb;
use postretro_renderer::HeldPromotionFacts;

use super::Viewer;
use super::arrivals::MappedArrival;
use crate::App;
use crate::level_load::CheckedLevelBundle;

/// What the frames that settle on one key all predict by, and the lists each
/// refills.
#[derive(Debug, Default)]
pub(crate) struct PromotionScene {
    /// Bounds of the cells settled on.
    reach: Vec<(Vec3, Vec3)>,
    /// The level's movers and what it places on that frame, then the players.
    receivers: Vec<Aabb>,
    /// How many of `receivers` are the level's own.
    standing: usize,
    animated_window_brightness: Vec<f32>,
}

impl PromotionScene {
    /// Of `bundle`'s level settling on `cells`. The frame that enters it places
    /// what stands in the seam's own cells, and in those a local player who
    /// starts apart sees first, `seen_first`.
    pub(crate) fn over(bundle: &CheckedLevelBundle, cells: &[u32], seen_first: &[u32]) -> Self {
        let bounds = |&cell: &u32| {
            let cell = bundle.world.cells.get(cell as usize)?;
            Some((cell.bounds_min, cell.bounds_max))
        };
        let first_light = &bundle.presentation.first_light;
        // A level entered other than by a seam places everything at once.
        let arrival = bundle.arrival_cells();
        let arrival = arrival.map(|cells| cells.clone().also_placing(seen_first));
        let placed = first_light.placed.iter().filter(|&&(ordinal, _)| {
            let arrival = arrival.as_ref();
            arrival.is_none_or(|cells| cells.hold(cells.cell_of(ordinal)))
        });
        let mut receivers = first_light.movers.clone();
        receivers.extend(placed.map(|&(_, bounds)| bounds));
        Self {
            reach: cells.iter().filter_map(bounds).collect(),
            standing: receivers.len(),
            receivers,
            animated_window_brightness: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn receivers(&self) -> &[Aabb] {
        &self.receivers
    }
}

impl App {
    /// Tell the renderer what the held level's first frame would light, were it
    /// swapped in now with its players at `arrivals`. Once a frame, after
    /// [`Self::drive_held_level`]. A local player walking up to the seam stands
    /// at no start yet ([`Self::settle_key`]): nothing is predicted for one they
    /// are about to give up.
    pub(crate) fn predict_held_promotions(&mut self, arrivals: &[MappedArrival]) {
        let local = |arrival: &&MappedArrival| arrival.viewer == Viewer::Local;
        let Some(eye) = arrivals.iter().find(local) else {
            return;
        };
        let now_seconds = self.presentation.script_time;
        let (Some(held), Some(session), Some(renderer)) = (
            self.level_loads.held_mut(),
            self.session.as_ref(),
            self.renderer.as_mut(),
        ) else {
            return;
        };
        let (Some(target), Some(set)) = (held.settle_target.as_mut(), held.bundle.set) else {
            return;
        };
        if !eye.inside_seam && target.key.starts.is_empty() {
            return;
        }

        let PromotionScene {
            reach,
            receivers,
            standing,
            animated_window_brightness,
        } = &mut target.promotions;
        receivers.truncate(*standing);
        let registry = session.scripting.script_ctx.registry.borrow();
        let bodies = registry.presentation();
        receivers.extend(arrivals.iter().filter_map(|arrival| {
            let pawn = match arrival.viewer {
                Viewer::Local => registry.local_player_pawn(),
                Viewer::Remote(seat) => registry.pawn_for_seat(seat),
            }?;
            let mesh = bodies.get_component::<MeshComponent>(pawn).ok()?;
            let model = ModelHandle::from(mesh.model.as_str());
            let stands = Mat4::from_rotation_translation(
                mesh.body_frame
                    .model_rotation(Quat::from_rotation_y(arrival.yaw)),
                arrival.body + mesh.origin_offset,
            );
            let bounds = session.mesh_clip_tables.model_bounds(&model);
            Some(bounds.transformed(&stands))
        }));
        let animated = &held.bundle.presentation.first_light.animated;
        animated.window_brightness(now_seconds as f32, animated_window_brightness);

        let facts = HeldPromotionFacts {
            eye: eye.eye,
            reachable_cell_aabbs: reach,
            receivers,
            animated_window_brightness,
            now_seconds,
        };
        // A set that is gone has nothing to light.
        let _ = renderer.predict_held_promotions(set, &facts);
    }
}
