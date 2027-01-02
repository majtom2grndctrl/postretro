// A ready bundle's held view: the camera walk, sealed portals and planar mirror of a level no commit has installed.
// See: context/lib/boot_sequence.md §1 (Presented pose) · context/lib/rendering_pipeline.md §7.3a

use postretro_collision::EnvironmentVolumes;
use postretro_combat_model::FluidMovementTable;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::planar_reflection::PlanarPreset;
use postretro_visibility::{PortalWalkScratch, VisibleCells};

use super::world_less_frame::HeldLevelView;
use crate::App;
use crate::level_load::BundleLevel;
use crate::render::MoverTravel;
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};
use crate::runtime_movers::{SpawnStateMovers, spawn_travel};
use crate::scene_presentation::{prepare_mirror, seal_blocked_portals};
use crate::startup::environment_install::{FluidTableSource, resolve_environment_volumes};

/// What a bundle's held view keeps across the frames that walk it, all its
/// own: walking it reads the App and changes nothing of a level running
/// beside it.
#[derive(Default)]
pub(crate) struct BundleView {
    /// The portals the level's movers seal at their spawn state, once taken.
    blocked_portals: Option<Vec<bool>>,
    /// Those movers' travel there, which lights the held level.
    mover_travel: Vec<MoverTravel>,
    scratch: PortalWalkScratch,
    /// The level's water under the active fluid table, once walked.
    water: Option<BundleWater>,
    planar: PlanarRenderPreparation,
}

/// The fluid table a bundle's volumes last resolved against, and which of them
/// may mirror.
struct BundleWater {
    fluids: FluidMovementTable,
    source: FluidTableSource,
    volumes: EnvironmentVolumes,
    reflecting: Vec<u32>,
}

impl std::fmt::Debug for BundleView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BundleView")
            .field("blocked_portals", &self.blocked_portals)
            .finish_non_exhaustive()
    }
}

impl BundleView {
    /// This view's planar mirror, prepared by its last walk.
    pub(crate) fn planar(&self) -> &PlanarRenderPreparation {
        &self.planar
    }

    /// Take the level's movers at their spawn state: what they seal, and what
    /// they light. Once: the level is held, so none moves. A door that sets off
    /// by itself is among those shut, as the level's first frame draws it;
    /// whether a player who arrives sees past it is another question
    /// ([`SpawnStateMovers::portals_held_shut`]).
    pub(crate) fn stand_movers(&mut self, movers: &SpawnStateMovers, world: &LevelWorld) {
        if self.blocked_portals.is_some() {
            return;
        }
        self.mover_travel = spawn_travel(movers.components(), world);
        let mut blocked = Vec::new();
        seal_blocked_portals(&mut blocked, Some(world), movers.components());
        self.blocked_portals = Some(blocked);
    }

    /// Each of the level's movers' travel at its spawn state, once taken.
    pub(crate) fn mover_travel(&self) -> &[MoverTravel] {
        &self.mover_travel
    }

    /// Give a finished walk's cell list back for the next one.
    pub(crate) fn recycle(&mut self, visible: VisibleRenderPreparation) {
        if let VisibleCells::Culled(cells) = visible.visible_cells {
            self.scratch.recycle_cells(cells);
        }
    }
}

impl App {
    /// `bundle`'s visibility from `view`, as its commit's first frame will walk
    /// it: the play frame's order over level data, the camera walk and then the
    /// planar mirror at `preset` (`None` below very high), left in `held` with
    /// its selection history.
    pub(crate) fn held_bundle_visibility(
        &self,
        bundle: BundleLevel<'_>,
        held: &mut BundleView,
        view: &HeldLevelView,
        preset: Option<PlanarPreset>,
    ) -> VisibleRenderPreparation {
        self.refresh_bundle_water(bundle, held);
        held.stand_movers(&bundle.collision.spawn_state, bundle.world);
        let blocked_portals = held.blocked_portals.as_deref().unwrap_or_default();
        let main = VisibleRenderPreparation::for_level(
            bundle.world,
            view.camera.eye_position,
            view.camera.view_projection,
            blocked_portals,
            false,
            &mut held.scratch,
            self.cpu_timer.gate(),
        );
        prepare_mirror(
            &mut held.planar,
            self.renderer.as_ref(),
            bundle.world,
            &view.camera,
            &main,
            preset,
            blocked_portals,
        );
        main
    }

    /// Resolve the bundle's water, again only when the fluid table changed
    /// since: that rebuilds its planar candidates only where they differ, so
    /// the selection's history survives the held frames.
    fn refresh_bundle_water(&self, bundle: BundleLevel<'_>, held: &mut BundleView) {
        let (fluids, source) = self.active_fluid_table();
        let resolved = held
            .water
            .take()
            .filter(|water| water.source == source && water.fluids == fluids);
        let (volumes, before) = match resolved {
            Some(water) => (water.volumes, Some(water.reflecting)),
            None => (
                resolve_environment_volumes(bundle.world, fluids.names(), source),
                None,
            ),
        };
        let reflecting = self.planar_reflecting_volumes(bundle.world, &volumes, &fluids);
        if before.as_ref() != Some(&reflecting) {
            held.planar.install(bundle.world, &reflecting);
        }
        held.water = Some(BundleWater {
            fluids,
            source,
            volumes,
            reflecting,
        });
    }

    /// At the commit, once the level's own candidates are installed: take the
    /// mirror `held` settled, selection history included, so the first frame
    /// selects the plane the held frames did. A bundle never walked, or whose
    /// reflecting water differs from the installed level's, leaves the
    /// install's fresh mirror.
    pub(crate) fn adopt_bundle_mirror(&mut self, world: &LevelWorld, held: BundleView) {
        let Some(water) = held.water else {
            return;
        };
        if self.installed_reflecting_volumes(world) == water.reflecting {
            self.presentation.planar_render.adopt(held.planar);
        }
    }
}
