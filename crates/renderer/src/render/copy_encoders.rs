// A run of copies recorded in order across several command encoders, each finished once it holds a bounded number. wgpu encodes an encoder's copies as it finishes, under a lock that presenting a frame waits for.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Writes) · context/lib/boot_sequence.md §2 (Upload thread, Stream thread)

use super::GpuDevice;

#[cfg(test)]
mod tests;

/// The most copies one encoder holds.
///
/// A copy's time to encode is the machine's: on the 2019 MacBook Pro about
/// 2.4 us, 13 at worst in play, so a full encoder holds the lock for about
/// 0.1 ms and well under half a millisecond at worst. Each further encoder
/// costs the thread that submits it about 5 us. `mapped_staging`'s
/// `cost_measurement` gives a machine's own figures.
pub(super) const ENCODER_COPIES: u32 = 32;

/// The encoders of one submit. Its command buffers go to the queue together
/// and in order, so the copies run as they would from one.
pub(crate) struct CopyEncoders {
    label: &'static str,
    open: Option<wgpu::CommandEncoder>,
    /// Copies in the open encoder.
    held: u32,
    finished: Vec<wgpu::CommandBuffer>,
}

impl CopyEncoders {
    pub(super) fn new(label: &'static str) -> Self {
        Self {
            label,
            open: None,
            held: 0,
            finished: Vec::new(),
        }
    }

    /// Whether nothing was recorded since the last [`Self::finish`].
    pub(super) fn is_empty(&self) -> bool {
        self.open.is_none() && self.finished.is_empty()
    }

    /// The encoder to record `copies` more into, a clear or a dispatch counted
    /// as one. More than [`ENCODER_COPIES`] at once share one encoder.
    pub(super) fn with_room(
        &mut self,
        device: &GpuDevice,
        copies: u32,
    ) -> &mut wgpu::CommandEncoder {
        if self.held > 0 && self.held + copies > ENCODER_COPIES {
            self.close(device);
        }
        self.held += copies;
        let label = Some(self.label);
        self.open.get_or_insert_with(|| {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label })
        })
    }

    /// Everything recorded, in order, for one submit.
    pub(super) fn finish(&mut self, device: &GpuDevice) -> Vec<wgpu::CommandBuffer> {
        self.close(device);
        std::mem::take(&mut self.finished)
    }

    fn close(&mut self, device: &GpuDevice) {
        let held = std::mem::take(&mut self.held);
        #[cfg(not(test))]
        let _ = held;
        if let Some(encoder) = self.open.take() {
            let calls = device.calls();
            let commands = calls.time("encoder_finish", || encoder.finish());
            #[cfg(test)]
            {
                super::uploads::work_counters::finished();
                tests::note_finished(held);
            }
            self.finished.push(commands);
        }
    }
}
