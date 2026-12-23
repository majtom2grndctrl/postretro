// A ready bundle's held view: the camera walk, sealed portals and planar mirror of a level no commit has installed.
// See: context/lib/boot_sequence.md §1 (Presented pose) · context/lib/rendering_pipeline.md §7.3a

use postretro_collision::EnvironmentVolumes;
use postretro_combat_model::FluidMovementTable;
use postretro_render_cpu::planar_reflection::PlanarPreset;
use postretro_visibility::PortalWalkScratch;

use super::world_less_frame::{HeldLevelView, HeldWalk};
use crate::App;
use crate::level_load::BundleLevel;
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};
use crate::startup::environment_install::{FluidTableSource, resolve_environment_volumes};

/// What a bundle's held view keeps across the frames that walk it, all its
/// own: walking it reads the App and changes nothing of a level running
/// beside it.
#[derive(Default)]
pub(crate) struct BundleView {
    /// The portals the level's movers seal at their spawn state, once walked.
    blocked_portals: Option<Vec<bool>>,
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
    // The level entry that settles a bundle before its commit reads it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn planar(&self) -> &PlanarRenderPreparation {
        &self.planar
    }
}

impl App {
    /// `bundle`'s visibility from `view`, as its commit's first frame will walk
    /// it: [`Self::held_level_visibility`] over level data, with the mirror
    /// left in `held`.
    // The level entry that settles a bundle before its commit calls it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn held_bundle_visibility(
        &self,
        bundle: BundleLevel<'_>,
        held: &mut BundleView,
        view: &HeldLevelView,
        preset: Option<PlanarPreset>,
    ) -> VisibleRenderPreparation {
        self.refresh_bundle_water(bundle, held);
        let blocked_portals = held.blocked_portals.get_or_insert_with(|| {
            let mut blocked = Vec::new();
            crate::seal_blocked_portals(
                &mut blocked,
                Some(bundle.world),
                bundle.collision.spawn_state.components(),
            );
            blocked
        });
        HeldWalk {
            world: bundle.world,
            blocked_portals,
            scratch: &mut held.scratch,
            planar: &mut held.planar,
            renderer: self.renderer.as_ref(),
            gate: self.cpu_timer.gate(),
        }
        .walk(view, preset)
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
    pub(crate) fn adopt_bundle_mirror(
        &mut self,
        world: &postretro_level_loader::LevelWorld,
        held: BundleView,
    ) {
        let Some(water) = held.water else {
            return;
        };
        if self.installed_reflecting_volumes(world) == water.reflecting {
            self.planar_render.adopt(held.planar);
        }
    }
}
