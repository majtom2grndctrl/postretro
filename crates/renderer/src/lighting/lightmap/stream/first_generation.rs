// A level's streamed pools built over as its install built them: each pool at
// its first generation, with nothing resident, old or retiring.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §7.8

use super::{LightmapStreamState, StreamingPoolPlan};
use crate::render::GpuDevice;
use crate::render::queue_writes::QueueWrites;

impl LightmapStreamState {
    /// Whether no batch has reached the pools since they were built.
    pub(crate) fn is_as_installed(&self) -> bool {
        self.generation == 0
    }

    /// The state the level's install built. It refuses every generation this
    /// one accepted, lands its batches when this one did, and its peaks go on
    /// from this one's. Nothing its caller asked of this one's sizes, or of
    /// how it holds the level, carries over.
    pub(crate) fn rebuilt(&mut self, device: &GpuDevice, writes: &dyn QueueWrites) -> Self {
        let plan = StreamingPoolPlan {
            header: self.header,
            demand: self.model.demand().clone(),
            content_tag: self.content_tag,
            first_generation_layers: self.first_generation_layers,
            sizing: self.resizes.sizing(),
            whole_map_bound: self.whole_map_bound(),
            max_array_layers: self.max_array_layers,
        };
        let mut rebuilt = Self::new(device, writes, &plan, self.generation_high_water());
        rebuilt.warm_staging(device);
        rebuilt.set_landing_policy(self.landing_policy());
        rebuilt.high_water = std::mem::take(&mut self.high_water);
        rebuilt
    }
}
