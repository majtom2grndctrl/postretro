// One streamed pool's textures, its generations, block moves and layer
// zeroing: each pool changes size and retires alone, and a retiring generation
// stays until its submitted work is done, then drops on the upload thread.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use crate::render::{GpuBuffer, GpuDevice, GpuTexture, StagedUploads};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use postretro_render_cpu::lightmap_pool::{GenerationCopy, PoolCopy, PoolKind};

use super::super::pool::{
    PoolFormat, PoolPlane, block_copy_regions, direction_descriptor, irradiance_descriptor,
    shadowmask_descriptor,
};
use crate::render::gpu_create::GpuCreate;
use crate::render::queue_writes::QueueWrites;
use crate::render::texture_bytes::texture_resource_bytes;

/// One pool generation's textures, each `array_layers` deep. The last layer is
/// the spare a repack stages moves through; the shader never samples it. A
/// clone shares the textures: an upload-thread job zeroing a growing
/// generation holds one while the frame thread keeps its own.
#[derive(Clone)]
pub(crate) enum PoolTextures {
    Lightmap {
        irradiance: GpuTexture,
        direction: GpuTexture,
    },
    Mask {
        shadowmask: GpuTexture,
    },
}

impl PoolTextures {
    pub(super) fn new(
        device: &GpuDevice,
        pool: PoolKind,
        format: PoolFormat,
        array_layers: u32,
    ) -> Self {
        match pool {
            PoolKind::Lightmap => Self::Lightmap {
                irradiance: device.new_texture(&irradiance_descriptor(format, array_layers)),
                direction: device.new_texture(&direction_descriptor(format, array_layers)),
            },
            PoolKind::Mask => Self::Mask {
                shadowmask: device.new_texture(&shadowmask_descriptor(array_layers)),
            },
        }
    }

    fn pool(&self) -> PoolKind {
        match self {
            Self::Lightmap { .. } => PoolKind::Lightmap,
            Self::Mask { .. } => PoolKind::Mask,
        }
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &GpuTexture> {
        let textures = match self {
            Self::Lightmap {
                irradiance,
                direction,
            } => [Some(irradiance), Some(direction)],
            Self::Mask { shadowmask } => [Some(shadowmask), None],
        };
        textures.into_iter().flatten()
    }

    pub(super) fn array_layers(&self) -> u32 {
        self.all()
            .next()
            .map_or(0, |texture| texture.depth_or_array_layers())
    }

    /// `plane`'s texture; `plane` is one of this pool's.
    pub(super) fn plane(&self, plane: PoolPlane) -> &GpuTexture {
        match (self, plane) {
            (Self::Lightmap { irradiance, .. }, PoolPlane::Irradiance) => irradiance,
            (Self::Lightmap { direction, .. }, PoolPlane::Direction) => direction,
            (Self::Mask { shadowmask }, PoolPlane::Shadowmask) => shadowmask,
            _ => unreachable!(
                "{plane:?} is not a plane of the {} pool",
                self.pool().name()
            ),
        }
    }

    /// Requested bytes of the generation, spare layer included.
    pub(super) fn bytes(&self) -> u64 {
        self.all()
            .map(|texture| texture_resource_bytes(texture).bytes)
            .sum()
    }

    /// The generation stops serving: its rows read `retiring` until it drops.
    fn retire_rows(&self) {
        for texture in self.all() {
            texture.set_lifetime(postretro_memory::Lifetime::Retiring);
        }
    }

    /// A growth slice: stage copies of whole layers `first..first + count` of
    /// every texture into `next` at the same index, so every placement keeps
    /// its address in the new generation.
    pub(super) fn stage_layers_into(
        &self,
        uploads: &mut StagedUploads,
        next: &PoolTextures,
        first: u32,
        count: u32,
    ) {
        let at = wgpu::Origin3d {
            x: 0,
            y: 0,
            z: first,
        };
        for (source, target) in self.all().zip(next.all()) {
            let size = source.size();
            let extent = wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: count,
            };
            uploads.copy_texture_region(source, at, target, at, extent);
        }
    }

    /// Zero layers `first..first + count` of every texture through the
    /// upload thread's writer, nothing having written them: whole layers, so
    /// the first submission that binds the generation clears none.
    pub(super) fn zero_layers(&self, first: u32, count: u32, writes: &dyn QueueWrites) {
        for texture in self.all() {
            writes.zero_new_layers(texture, first..first + count);
        }
    }

    /// Stage one planned move as same-texture copies between two distinct
    /// array layers of each of this pool's textures.
    pub(super) fn stage_block_copy(
        &self,
        uploads: &mut StagedUploads,
        format: PoolFormat,
        copy: PoolCopy,
    ) {
        for region in block_copy_regions(self.pool(), format, copy) {
            let texture = self.plane(region.plane);
            uploads.copy_texture_region(texture, region.src, texture, region.dst, region.extent);
        }
    }

    /// Stage one block's copy from its rect here to its rect in `next`, in
    /// every texture: its texels byte for byte, whatever their format.
    pub(super) fn stage_block_into(
        &self,
        uploads: &mut StagedUploads,
        format: PoolFormat,
        next: &PoolTextures,
        copy: GenerationCopy,
    ) {
        let copy = PoolCopy {
            src: copy.src,
            dst: copy.dst,
            width: copy.width,
            height: copy.height,
        };
        for region in block_copy_regions(self.pool(), format, copy) {
            uploads.copy_texture_region(
                self.plane(region.plane),
                region.src,
                next.plane(region.plane),
                region.dst,
                region.extent,
            );
        }
    }
}

/// What a swap brings in, and what it retires: a pool's textures and, across
/// a shrink, the block table that addresses them. A shrink moves every block,
/// so neither may be bound without the other.
pub(super) struct Generation {
    pub(super) textures: PoolTextures,
    pub(super) table: Option<GpuBuffer>,
}

/// One pool's live generation, and the one its last swap retired.
pub(super) struct PoolGeneration {
    pub(super) live: PoolTextures,
    pub(super) retiring: Option<RetiringPool>,
}

impl PoolGeneration {
    pub(super) fn new(live: PoolTextures) -> Self {
        Self {
            live,
            retiring: None,
        }
    }

    /// `next` goes live and the old generation, with the `table` a shrink
    /// replaced, retires behind the work submitted so far on `queue`.
    pub(super) fn replace(
        &mut self,
        queue: &wgpu::Queue,
        next: PoolTextures,
        table: Option<GpuBuffer>,
    ) {
        debug_assert!(self.retiring.is_none(), "one generation retires at a time");
        let previous = Generation {
            textures: std::mem::replace(&mut self.live, next),
            table,
        };
        previous.textures.retire_rows();
        if let Some(table) = &previous.table {
            table.set_lifetime(postretro_memory::Lifetime::Retiring);
        }
        self.retiring = Some(RetiringPool::after_submitted_work(queue, previous));
    }

    /// Take a retiring generation whose submitted work is done, for its drop
    /// off the frame thread.
    pub(super) fn take_completed(&mut self) -> Option<Generation> {
        let done = self
            .retiring
            .as_ref()
            .is_some_and(RetiringPool::is_complete);
        done.then(|| self.retiring.take().expect("checked above").generation)
    }

    /// Take the retiring generation, its work done or not, for its drop off
    /// the frame thread as the level ends: wgpu keeps a texture that
    /// submitted work still reads until that work is done.
    pub(super) fn take_retiring(&mut self) -> Option<Generation> {
        self.retiring.take().map(|retiring| retiring.generation)
    }

    pub(super) fn retiring_bytes(&self) -> u64 {
        self.retiring.as_ref().map_or(0, RetiringPool::bytes)
    }
}

/// A replaced generation. It holds the old textures until the submission
/// that copied out of them is done; the queue callback holds only the flag,
/// so it keeps no texture alive and touches no later level's state.
pub(super) struct RetiringPool {
    generation: Generation,
    complete: Arc<AtomicBool>,
}

impl RetiringPool {
    /// Retire `generation` behind the work submitted so far on `queue`.
    pub(super) fn after_submitted_work(queue: &wgpu::Queue, generation: Generation) -> Self {
        let complete = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&complete);
        queue.on_submitted_work_done(move || flag.store(true, Ordering::Release));
        Self {
            generation,
            complete,
        }
    }

    pub(super) fn is_complete(&self) -> bool {
        self.complete.load(Ordering::Acquire)
    }

    /// The pool's bytes: a retired table reads on its own ledger row.
    pub(super) fn bytes(&self) -> u64 {
        self.generation.textures.bytes()
    }

    #[cfg(test)]
    pub(super) fn completion_flag(&self) -> &Arc<AtomicBool> {
        &self.complete
    }

    /// Take completion out of the queue's hands, so a test decides when this
    /// generation's work is done: the returned flag is the only one read.
    #[cfg(test)]
    pub(super) fn hold_completion(&mut self) -> Arc<AtomicBool> {
        self.complete = Arc::new(AtomicBool::new(false));
        Arc::clone(&self.complete)
    }
}
