// What an id-34 volume hit builds for the movers: bounce one from the cached layers, later bounces from their memo.
// See: context/lib/build_pipeline.md §Compiler pipeline (Mover probe channel)

use super::super::bounce::later_bounce_layers;
use super::super::layer_set::{LayerCache, LayerPlan, resolve_layers};
use super::super::patches::PatchSet;
use super::super::sum::PatchRadiance;
use crate::bake_control::BakeControl;
use crate::map_data::MapLight;
use crate::mover_probe_channel::{AbsentBounceMemo, AbsentLaterBounces, PosedRadianceSource};
use crate::sh_bake::ShBakeCtx;

/// What an id-34 volume hit builds for the movers' posed bakes: the cached
/// layers summed into bounce one, and id 34's later bounces from their memo,
/// else gathered afresh and written back. Built before the mover bake when
/// a pending job needs them, else by the first slot whose read-back fails
/// and needs them, which adds their progress units to the total then.
pub(super) struct HitRadiance<'a, 'c> {
    pub(super) ctx: &'a ShBakeCtx<'c>,
    pub(super) patches: &'a PatchSet,
    pub(super) lights: &'a [&'a MapLight],
    pub(super) plan: &'a LayerPlan,
    pub(super) layers: Option<&'a LayerCache<'a>>,
    pub(super) absent_memo: Option<&'a AbsentBounceMemo<'a>>,
    pub(super) bounce_fill: f32,
    pub(super) control: &'a BakeControl,
    /// The published progress total.
    pub(super) total: usize,
    /// Whether the published total already counts what is built.
    pub(super) planned: bool,
    pub(super) shading_units: usize,
    pub(super) bounce_units: usize,
}

impl HitRadiance<'_, '_> {
    fn add_units(&mut self, units: usize) {
        if !self.planned {
            self.total += units;
            self.control.publish_total(self.total);
        }
    }
}

impl PosedRadianceSource for HitRadiance<'_, '_> {
    fn bounce_one(&mut self) -> PatchRadiance {
        self.add_units(self.shading_units);
        let resolved = resolve_layers(
            &self.ctx.ray_ctx(),
            self.patches,
            self.lights,
            self.plan,
            self.layers,
            self.control,
        );
        PatchRadiance::sum(self.patches.len(), self.plan, &resolved.layers)
    }

    fn absent(&mut self, bounce_one: &PatchRadiance) -> AbsentLaterBounces {
        self.add_units(self.bounce_units);
        let memo = self
            .absent_memo
            .expect("a job reading id 34's later bounces has their memo");
        if let Some(cached) = memo.get(self.patches, self.ctx.geometry) {
            self.control.advance_cached(self.bounce_units);
            return cached;
        }
        let started = std::time::Instant::now();
        let absent = AbsentLaterBounces {
            layers: later_bounce_layers(
                &self.ctx.ray_ctx(),
                self.patches,
                bounce_one,
                self.bounce_fill,
                0,
                self.control,
            ),
        };
        log::info!(
            "[MoverLight] probe channel: id 34's {} later bounce(s) over {} static patch(es) \
             re-traced for the movers, {:.1} s",
            absent.layers.len(),
            self.patches.len(),
            started.elapsed().as_secs_f64()
        );
        memo.put(&absent, self.patches, self.ctx.geometry);
        absent
    }
}
