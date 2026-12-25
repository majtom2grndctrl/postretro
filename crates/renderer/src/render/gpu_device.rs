// The renderer's device: a wgpu device carrying its memory ledger, surplus staging and open level work, and the per-frame epoch close.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::ops::Deref;
use std::sync::Arc;

use postretro_memory::Ledger;

use super::level_work::LevelWork;
use super::uploads::surplus_staging::SurplusStaging;

/// A `wgpu::Device` and the memory ledger every creation on it records into.
/// It derefs to the device, so `&GpuDevice` passes where `&wgpu::Device` is
/// expected; creation goes through [`super::gpu_create::GpuCreate`], which is
/// implemented here, not on the bare device.
///
/// The ledger rides the device handle because `wgpu::Device` gives no
/// identity to key on: it compares by its wgpu-core id, which each instance
/// numbers from zero, so devices from two instances (every GPU test makes
/// its own) compare equal. The staging its pools gave up rides it for the
/// same reason, as does the count of each level's open work. Clones share all
/// three: the upload thread's clone records into the main thread's ledger, and
/// a device made apart (another test, another renderer) never shares rows.
#[derive(Clone, Debug)]
pub(crate) struct GpuDevice {
    device: wgpu::Device,
    ledger: Arc<Ledger>,
    /// The staging buffers its pools gave up, for its stream thread to free.
    surplus_staging: Arc<SurplusStaging>,
    level_work: Arc<LevelWork>,
}

impl GpuDevice {
    /// Wraps a freshly requested device with an empty ledger.
    pub(crate) fn new(device: wgpu::Device) -> Self {
        Self {
            device,
            ledger: Arc::new(Ledger::new()),
            surplus_staging: Arc::default(),
            level_work: Arc::default(),
        }
    }

    pub(crate) fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    pub(crate) fn surplus_staging(&self) -> &Arc<SurplusStaging> {
        &self.surplus_staging
    }

    pub(crate) fn level_work(&self) -> &Arc<LevelWork> {
        &self.level_work
    }
}

impl Deref for GpuDevice {
    type Target = wgpu::Device;

    fn deref(&self) -> &wgpu::Device {
        &self.device
    }
}

/// Closes the ledger's epoch after a submit on `queue`. When resources were
/// dropped during it, registers a work-done callback that frees their rows
/// once everything submitted so far completes, from any thread: the upload
/// thread's submissions share the queue. An epoch with no drops registers
/// nothing, so a steady-state frame allocates nothing here.
pub(crate) fn close_memory_epoch(ledger: &Arc<Ledger>, queue: &wgpu::Queue) {
    let closed = ledger.advance_epoch();
    if !closed.has_releases {
        return;
    }
    let ledger = Arc::clone(ledger);
    queue.on_submitted_work_done(move || {
        ledger.complete_through(closed.epoch);
    });
}

#[cfg(test)]
#[path = "gpu_device_tests.rs"]
mod tests;
