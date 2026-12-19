// The probe stream's job: one drain's tiles and table rows as a batch, staged and recorded on the stream thread.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds), §7.3a

use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_render_cpu::fluid_surface::reflection::{FLUID_PROBE_STRIDE, FluidProbeGpu};

use super::ReflectionProbeInstall;
use crate::render::StagedUploads;
use crate::render::reflection_probe_resources::{ProbeInstallTargets, TileArray, row_offset};
use crate::render::stream_thread::{BuiltBatch, PayloadHold, StreamJob};
use crate::render::uploads::UploadError;

/// One class's placed installs and the pool they go in.
pub(super) struct ClassInstalls {
    pub(super) class: ReflectionProbeClass,
    pub(super) targets: ProbeInstallTargets,
    /// Each install with its slot.
    pub(super) installs: Vec<(u32, ReflectionProbeInstall)>,
}

/// A drain's placed installs as plain data and shared handles: each probe's
/// whole tile record as stored, then its table row. No map entry: the frame
/// thread writes that once the batch has landed.
pub(super) struct InstallJob {
    pub(super) classes: Vec<ClassInstalls>,
    /// The tiles' bytes on the memory ledger until they drop.
    pub(super) _held: PayloadHold,
}

impl StreamJob for InstallJob {
    fn build(self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        let reserve = self.classes.iter().map(ClassInstalls::batch_bytes).sum();
        let mut uploads = StagedUploads::from_scratch(scratch, reserve);
        for class in &self.classes {
            class.stage(&mut uploads)?;
        }
        Ok(BuiltBatch {
            uploads,
            return_scratch: false,
        })
    }
}

impl ClassInstalls {
    fn batch_bytes(&self) -> usize {
        self.installs
            .iter()
            .map(|(_, install)| install_bytes(install) + FLUID_PROBE_STRIDE)
            .sum()
    }

    fn stage(&self, uploads: &mut StagedUploads) -> Result<(), String> {
        let targets = &self.targets;
        for &(slot, ref install) in &self.installs {
            let failed =
                |error: UploadError| format!("{} probe {}: {error:?}", self.class, install.probe);
            for region in targets
                .layout
                .regions(slot, &install.colour, &install.distance)
            {
                let array = match region.array {
                    TileArray::Colour => &targets.colour,
                    TileArray::Distance => &targets.distance,
                };
                uploads
                    .write_texture_mip(
                        array,
                        region.mip,
                        region.origin,
                        region.data,
                        region.bytes_per_row,
                        region.rows,
                        region.extent,
                    )
                    .map_err(failed)?;
            }
            let row = FluidProbeGpu::pack(&install.record, slot);
            uploads
                .write_buffer(&targets.table, row_offset(slot), bytemuck::bytes_of(&row))
                .map_err(failed)?;
        }
        Ok(())
    }
}

/// The bytes an install's tiles hold.
pub(super) fn install_bytes(install: &ReflectionProbeInstall) -> usize {
    install.colour.len() + install.distance.len()
}
