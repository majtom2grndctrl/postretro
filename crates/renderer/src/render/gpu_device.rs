// The renderer's device: a wgpu device carrying its memory ledger, surplus staging, open level work, withheld content, call log and callback runs, and the per-frame epoch close.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::collections::BTreeSet;
use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError};

use postretro_memory::Ledger;

use super::gpu_callbacks::CallbackRuns;
use super::gpu_calls::CallLog;
use super::level_work::LevelWork;
use super::upload_thread::panic_message;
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
/// same reason, as do the count of each level's open work and what the device
/// withheld. Clones share all of it: the upload thread's clone records into
/// the main thread's ledger, and a device made apart (another test, another
/// renderer) never shares rows.
#[derive(Clone, Debug)]
pub(crate) struct GpuDevice {
    device: wgpu::Device,
    ledger: Arc<Ledger>,
    /// The staging buffers its pools gave up, for its stream thread to free.
    surplus_staging: Arc<SurplusStaging>,
    level_work: Arc<LevelWork>,
    /// Content levels asked for and this device could not take.
    withheld: Arc<Mutex<BTreeSet<&'static str>>>,
    calls: CallLog,
    callbacks: CallbackRuns,
}

#[cfg(test)]
thread_local! {
    /// This thread's next poll panics, as a lost device's does.
    static POLL_PANICS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl GpuDevice {
    /// Wraps a freshly requested device with an empty ledger.
    pub(crate) fn new(device: wgpu::Device) -> Self {
        Self {
            device,
            ledger: Arc::new(Ledger::new()),
            surplus_staging: Arc::default(),
            level_work: Arc::default(),
            withheld: Arc::default(),
            calls: CallLog::default(),
            callbacks: CallbackRuns::default(),
        }
    }

    pub(crate) fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    pub(crate) fn surplus_staging(&self) -> &Arc<SurplusStaging> {
        &self.surplus_staging
    }

    /// What times a long call made off the frame thread.
    pub(crate) fn calls(&self) -> &CallLog {
        &self.calls
    }

    /// What every poll and submit goes through, since it may run callbacks.
    pub(crate) fn callbacks(&self) -> &CallbackRuns {
        &self.callbacks
    }

    #[inline]
    #[track_caller]
    pub(crate) fn poll(
        &self,
        poll_type: wgpu::PollType,
    ) -> Result<wgpu::PollStatus, wgpu::PollError> {
        // Named out here: a closure's caller is not the poll's.
        let site = std::panic::Location::caller();
        let poll = || {
            #[cfg(test)]
            assert!(!POLL_PANICS.take(), "injected poll panic");
            self.device.poll(poll_type)
        };
        self.callbacks
            .during(|| self.calls.time_at("poll", site, poll))
    }

    /// Take in what the GPU has finished, without waiting. A lost device is
    /// the error, where [`Self::poll`] panics: for the frame thread, which
    /// nothing catches.
    pub(crate) fn poll_finished(&self) -> Result<(), String> {
        let poll = || self.poll(wgpu::PollType::Poll);
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(poll)) {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(error.to_string()),
            Err(payload) => Err(panic_message(payload.as_ref())),
        }
    }

    /// The calling thread's next poll, of any device, panics.
    #[cfg(test)]
    pub(crate) fn panic_next_poll() {
        POLL_PANICS.set(true);
    }

    pub(crate) fn level_work(&self) -> &Arc<LevelWork> {
        &self.level_work
    }

    /// Records that `content` draws as a stand-in because its resources were
    /// refused. The caller logs why. Play draws on without it; frame capture
    /// fails, since nothing in a picture shows what it lacks.
    /// See: context/lib/rendering_pipeline.md §7.8
    pub(crate) fn withhold(&self, content: &'static str) {
        self.withheld
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(content);
    }

    /// Everything [`Self::withhold`] recorded, sorted.
    pub(crate) fn withheld(&self) -> Vec<&'static str> {
        let withheld = self.withheld.lock().unwrap_or_else(PoisonError::into_inner);
        withheld.iter().copied().collect()
    }
}

/// The device's own calls, each timed through [`GpuDevice::calls`]. They stand
/// in front of `wgpu::Device`'s, which the deref reaches, so a caller spells
/// them the same and none goes untimed.
macro_rules! timed_calls {
    ($($name:ident($($arg:ident: $kind:ty),*) -> $made:ty;)*) => {
        impl GpuDevice {
            $(
                #[inline]
                #[track_caller]
                pub(crate) fn $name(&self, $($arg: $kind),*) -> $made {
                    self.calls.time(stringify!($name), || self.device.$name($($arg),*))
                }
            )*
        }
    };
}

timed_calls! {
    create_shader_module(desc: wgpu::ShaderModuleDescriptor<'_>) -> wgpu::ShaderModule;
    create_command_encoder(desc: &wgpu::CommandEncoderDescriptor<'_>) -> wgpu::CommandEncoder;
    create_buffer(desc: &wgpu::BufferDescriptor<'_>) -> wgpu::Buffer;
    create_texture(desc: &wgpu::TextureDescriptor<'_>) -> wgpu::Texture;
    create_sampler(desc: &wgpu::SamplerDescriptor<'_>) -> wgpu::Sampler;
    create_query_set(desc: &wgpu::QuerySetDescriptor<'_>) -> wgpu::QuerySet;
    create_bind_group(desc: &wgpu::BindGroupDescriptor<'_>) -> wgpu::BindGroup;
    create_bind_group_layout(
        desc: &wgpu::BindGroupLayoutDescriptor<'_>
    ) -> wgpu::BindGroupLayout;
    create_pipeline_layout(desc: &wgpu::PipelineLayoutDescriptor<'_>) -> wgpu::PipelineLayout;
    create_render_pipeline(desc: &wgpu::RenderPipelineDescriptor<'_>) -> wgpu::RenderPipeline;
    create_compute_pipeline(desc: &wgpu::ComputePipelineDescriptor<'_>) -> wgpu::ComputePipeline;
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
