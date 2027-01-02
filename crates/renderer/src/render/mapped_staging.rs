// Every mapped upload buffer the renderer creates. wgpu zero-fills one's memory under a lock that presenting a frame waits for, so off the frame thread the fill goes a bounded piece at a time.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads) · context/lib/boot_sequence.md §2 (Upload thread, Stream thread)

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use super::gpu_create::GpuCreate;
use super::gpu_wait::{RETURN_LIMIT, wait_for_gpu};
use super::{GpuBuffer, GpuDevice};

#[cfg(test)]
mod cost_measurement;
#[cfg(test)]
mod tests;

/// The most of a new buffer wgpu zero-fills under one hold of its lock.
///
/// The time a byte takes is the machine's: its first touch of new memory. On
/// the 2019 MacBook Pro a piece takes 0.22 ms, 0.4 at worst, so a machine
/// twice as slow still holds the lock for under a millisecond. The whole of a
/// 4 MiB block takes 6 to 7 ms there. `cost_measurement` gives a machine's own
/// figures.
pub(super) const FIRST_FILL_BYTES: u64 = 128 * 1024;

/// How a new buffer's memory gets its zeros, which wgpu writes as it maps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FirstFill {
    /// A piece at a time, polling between: any thread's but the frame's.
    InPieces,
    /// All in the creating call, under one hold of the lock. The frame thread
    /// presents only after the call, so it alone may.
    AtOnceOnTheFrameThread,
}

/// A buffer of `size` bytes to write and copy from, all of it mapped and zero.
/// Its bytes count under the claim open on the calling thread. One that could
/// not be made or mapped comes back unmapped, so writing to it fails; the
/// caller's error scopes hold the creation's own error and no other.
pub(super) fn new_mapped_staging(
    device: &GpuDevice,
    label: &'static str,
    size: u64,
    fill: FirstFill,
) -> GpuBuffer {
    let at_once = fill == FirstFill::AtOnceOnTheFrameThread;
    let buffer = device.new_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: at_once,
    });
    if at_once {
        #[cfg(test)]
        tests::note_mapped(&buffer, 0..size);
    } else {
        first_map(device, label, &buffer);
    }
    buffer
}

/// Whether all of `buffer` is mapped, and so to be written.
pub(super) fn is_mapped(device: &GpuDevice, buffer: &GpuBuffer) -> bool {
    device.calls().time("get_mapped_range", || {
        buffer.get_mapped_range_mut(..).is_ok()
    })
}

/// Map all of `buffer`, its zeros a piece at a time.
fn first_map(device: &GpuDevice, label: &str, buffer: &GpuBuffer) {
    // A buffer that failed to be made refuses each map with an error of its
    // own, which would report ahead of the reason it failed.
    let refusals = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mapped = map_in_pieces(device, buffer);
    let _ = pollster::block_on(refusals.pop());
    if let Err(error) = mapped {
        log::warn!("[Renderer] {label}, {} bytes: {error}", buffer.size());
    }
}

/// wgpu fills only what a map asks for and no earlier map covered, so the last
/// map, of the whole, fills nothing.
fn map_in_pieces(device: &GpuDevice, buffer: &GpuBuffer) -> Result<(), String> {
    let size = buffer.size();
    if size > FIRST_FILL_BYTES {
        for start in (0..size).step_by(FIRST_FILL_BYTES as usize) {
            map_and_wait(device, buffer, start..size.min(start + FIRST_FILL_BYTES))?;
            device.calls().time("unmap", || buffer.unmap());
        }
    }
    map_and_wait(device, buffer, 0..size)
}

/// Nothing uses the buffer yet, so the next poll maps it: this thread's, or
/// another's that comes first.
fn map_and_wait(device: &GpuDevice, buffer: &GpuBuffer, range: Range<u64>) -> Result<(), String> {
    let mapping = Mapping::ask(device, buffer, range);
    wait_for_gpu(
        device,
        RETURN_LIMIT,
        "new staging buffer",
        || match mapping.state() {
            MapState::Waiting => Ok(false),
            MapState::Mapped => Ok(true),
            MapState::Failed => Err("a new staging buffer failed to map".into()),
        },
    )
}

/// One map asked for. Its callback, which any thread's submit or poll may
/// fire, only leaves word here for the thread that asked: it drops nothing.
#[derive(Clone)]
pub(super) struct Mapping(Arc<AtomicU8>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MapState {
    Waiting,
    Mapped,
    Failed,
}

const WAITING: u8 = 0;
const MAPPED: u8 = 1;
const FAILED: u8 = 2;

impl Mapping {
    #[track_caller]
    pub(super) fn ask(device: &GpuDevice, buffer: &GpuBuffer, range: Range<u64>) -> Self {
        #[cfg(test)]
        tests::note_mapped(buffer, range.clone());
        let state = Arc::new(AtomicU8::new(WAITING));
        let told = Arc::clone(&state);
        let slice = buffer.slice(range);
        device.calls().time("map_async", || {
            slice.map_async(wgpu::MapMode::Write, move |result| {
                let state = if result.is_ok() { MAPPED } else { FAILED };
                told.store(state, Ordering::Release);
            });
        });
        Self(state)
    }

    pub(super) fn state(&self) -> MapState {
        match self.0.load(Ordering::Acquire) {
            WAITING => MapState::Waiting,
            MAPPED => MapState::Mapped,
            _ => MapState::Failed,
        }
    }

    /// One whose callback never comes.
    #[cfg(test)]
    pub(super) fn stranded() -> Self {
        Self(Arc::new(AtomicU8::new(WAITING)))
    }
}
