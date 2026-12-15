// SPIKE, not for merge: builds SH-sized upload batches on a second thread while frames draw,
// so a playback run shows whether wgpu's own locks hold the frame thread.
// See: context/plans/in-progress/streaming-frame-bounds--sh-pool/plan.md (Task 1)
//
// `POSTRETRO_SH_STREAM_SPIKE=<mib>,<copies>,<gap_frames>[,pool|cpu]`. The thread builds one batch
// of `<mib>` MiB in `<copies>` writes, half buffer copies and half texture copies, through the
// production `StagedUploads` and `StagingPool` (acquire, copy into staging, record, finish).
// The frame thread submits it at its next SH drain through `UploadQueue::submit`, waits
// `<gap_frames>` frames, then asks for the next. `pool` aims the texture half at the level's
// streamed SH total atlas, which compose writes and the frame samples, instead of a scratch
// texture, so the build and the frame contend for one resource. `cpu` keeps the build's CPU
// work (the `StagedUploads` writes and one copy of the batch's bytes into a stand-in for the
// staging buffer) and makes no wgpu call: if the frame-thread shift remains, it is CPU or
// memory-bandwidth contention, not wgpu's locks.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::Instant;

use super::gpu_create::GpuCreate;
use super::uploads::{StagedUploads, StagingPool, UploadQueue};
use super::{GpuBuffer, GpuDevice};

const ENV: &str = "POSTRETRO_SH_STREAM_SPIKE";
const REGION_WIDTH: u32 = 32;
const TEXEL_BYTES: u32 = 8;
const ROW_BYTES: u32 = REGION_WIDTH * TEXEL_BYTES;
const SCRATCH_EXTENT: u32 = 1024;

#[derive(Clone, Copy, Debug)]
struct Config {
    bytes: u64,
    copies: u32,
    gap_frames: u32,
    pool_target: bool,
    cpu_only: bool,
}

impl Config {
    fn from_env() -> Option<Self> {
        let raw = std::env::var(ENV).ok()?;
        let mut parts = raw.split(',').map(str::trim);
        let mib: u64 = parts.next()?.parse().ok()?;
        let copies: u32 = parts.next()?.parse().ok()?;
        let gap_frames: u32 = parts.next()?.parse().ok()?;
        let mode = parts.next();
        let pool_target = mode == Some("pool");
        let cpu_only = mode == Some("cpu");
        let copies = copies.max(2) & !1;
        let config = Self {
            bytes: mib * 1024 * 1024,
            copies,
            gap_frames,
            pool_target,
            cpu_only,
        };
        // Each texture write is one 32-texel-wide Rgba16Float region of whole rows.
        if config.chunk() % u64::from(ROW_BYTES) != 0 {
            log::warn!(
                "[StreamSpike] {ENV}={raw}: chunk {} is not whole 256-byte rows",
                config.chunk()
            );
            return None;
        }
        Some(config)
    }

    fn chunk(&self) -> u64 {
        self.bytes / u64::from(self.copies)
    }
}

/// Wall time the spike thread spent building, readable from the frame thread at any instant.
#[derive(Debug)]
struct Busy {
    epoch: Instant,
    completed_ns: AtomicU64,
    /// Nanoseconds since `epoch` plus one while a build runs; 0 when idle.
    started: AtomicU64,
    builds: AtomicU64,
}

impl Busy {
    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    fn start(&self) {
        self.started.store(self.now_ns() + 1, Ordering::Release);
    }

    fn stop(&self) -> u64 {
        let started = self.started.swap(0, Ordering::AcqRel);
        let spent = self.now_ns().saturating_sub(started.saturating_sub(1));
        self.completed_ns.fetch_add(spent, Ordering::AcqRel);
        self.builds.fetch_add(1, Ordering::AcqRel);
        spent
    }

    /// Build time so far, the running build's elapsed part included.
    fn total_ns(&self) -> u64 {
        let started = self.started.load(Ordering::Acquire);
        let running = if started == 0 {
            0
        } else {
            self.now_ns().saturating_sub(started - 1)
        };
        self.completed_ns.load(Ordering::Acquire) + running
    }
}

struct Built {
    /// `None` in `cpu` mode, which records nothing.
    gpu: Option<(wgpu::CommandBuffer, GpuBuffer)>,
}

struct Spike {
    go: SyncSender<Option<GpuBuffer>>,
    built: Receiver<Built>,
    busy: Arc<Busy>,
    config: Config,
    gap_left: u32,
    submitted: u64,
    out: bool,
}

enum Slot {
    Unread,
    Off,
    On(Box<Spike>),
}

thread_local! {
    static SPIKE: RefCell<Slot> = const { RefCell::new(Slot::Unread) };
}

/// Cumulative spike figures for a playback row: build nanoseconds so far (the running build's
/// elapsed part included) and batches the frame thread submitted.
pub(crate) fn counters() -> (u64, u64) {
    SPIKE.with_borrow(|slot| match slot {
        Slot::On(spike) => (spike.busy.total_ns(), spike.submitted),
        _ => (0, 0),
    })
}

/// Called at the end of each SH drain on the frame thread. Starts the spike on first use when the
/// level's SH streams (so `pool` mode has an atlas), submits a built batch, and asks for the next
/// once the gap has passed.
pub(crate) fn drain(device: &GpuDevice, queue: &UploadQueue, total_atlas: Option<wgpu::Texture>) {
    SPIKE.with_borrow_mut(|slot| {
        if matches!(slot, Slot::Unread) {
            *slot = match Config::from_env() {
                None => Slot::Off,
                Some(config) if config.pool_target && total_atlas.is_none() => return,
                Some(config) => Slot::On(Box::new(start(device, config, total_atlas))),
            };
        }
        let Slot::On(spike) = slot else {
            return;
        };
        match spike.built.try_recv() {
            Ok(built) => {
                spike.submitted += 1;
                spike.out = false;
                spike.gap_left = spike.config.gap_frames;
                if let Some((commands, staging)) = built.gpu {
                    queue.submit(std::iter::once(commands));
                    // The thread recycles it before its next acquire: `recycle` maps it again
                    // once this submission completes.
                    let _ = spike.go.send(Some(staging));
                }
                return;
            }
            Err(TryRecvError::Disconnected) => {
                log::warn!("[StreamSpike] build thread gone; spike off");
                *slot = Slot::Off;
                return;
            }
            Err(TryRecvError::Empty) => {}
        }
        // `go` carries the returned staging first and then the request; a request is a `None`.
        if !spike.out {
            if spike.gap_left > 0 {
                spike.gap_left -= 1;
            } else if spike.go.send(None).is_ok() {
                spike.out = true;
            }
        }
    });
}

fn start(device: &GpuDevice, config: Config, total_atlas: Option<wgpu::Texture>) -> Spike {
    let (go_tx, go_rx) = mpsc::sync_channel(4);
    let (built_tx, built_rx) = mpsc::sync_channel(1);
    let busy = Arc::new(Busy {
        epoch: Instant::now(),
        completed_ns: AtomicU64::new(0),
        started: AtomicU64::new(0),
        builds: AtomicU64::new(0),
    });
    let device = device.clone();
    let target = if config.pool_target {
        total_atlas
    } else {
        None
    };
    let thread_busy = Arc::clone(&busy);
    std::thread::Builder::new()
        .name("sh-stream-spike".into())
        .spawn(move || run(device, config, target, go_rx, built_tx, thread_busy))
        .expect("spawn the stream spike thread");
    log::info!(
        "[StreamSpike] on: {} MiB in {} copies ({} B each), {} frames between batches, target {}",
        config.bytes / (1024 * 1024),
        config.copies,
        config.chunk(),
        config.gap_frames,
        if config.pool_target {
            "SH total atlas"
        } else if config.cpu_only {
            "none (cpu only, no wgpu calls)"
        } else {
            "scratch"
        },
    );
    Spike {
        go: go_tx,
        built: built_rx,
        busy,
        config,
        gap_left: config.gap_frames,
        submitted: 0,
        out: false,
    }
}

fn run(
    device: GpuDevice,
    config: Config,
    atlas: Option<wgpu::Texture>,
    go: Receiver<Option<GpuBuffer>>,
    built: SyncSender<Built>,
    busy: Arc<Busy>,
) {
    let chunk = config.chunk();
    let half = config.copies / 2;
    let scratch_buffer = device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("Stream Spike Scratch Buffer"),
        // Every other chunk, so no two writes merge into one copy.
        size: chunk * u64::from(half) * 2,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let region_rows = (chunk / u64::from(ROW_BYTES)) as u32;
    let scratch_texture = atlas.is_none().then(|| {
        let regions_per_layer =
            (SCRATCH_EXTENT / REGION_WIDTH) * (SCRATCH_EXTENT / region_rows.max(1));
        let layers = half.div_ceil(regions_per_layer.max(1)).max(1);
        device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Stream Spike Scratch Atlas"),
            size: wgpu::Extent3d {
                width: SCRATCH_EXTENT,
                height: SCRATCH_EXTENT,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    });
    let texture: &wgpu::Texture = match (&atlas, &scratch_texture) {
        (Some(atlas), _) => atlas,
        (None, Some(scratch)) => scratch,
        (None, None) => unreachable!("a scratch texture exists whenever no atlas is given"),
    };
    let size = texture.size();
    let columns = (size.width / REGION_WIDTH).max(1);
    let row_slots = (size.height / region_rows.max(1)).max(1);
    let data = vec![0x3cu8; chunk as usize];
    let mut pool = StagingPool::default();
    let mut scratch = Vec::new();
    // `cpu` mode's stand-in for the mapped staging buffer.
    let mut staging_stand_in: Vec<u8> = Vec::new();
    while let Ok(message) = go.recv() {
        if let Some(staging) = message {
            pool.recycle(staging);
            continue;
        }
        busy.start();
        let mut uploads =
            StagedUploads::from_scratch(std::mem::take(&mut scratch), config.bytes as usize);
        for i in 0..half {
            uploads
                .write_buffer(&scratch_buffer, u64::from(i) * chunk * 2, &data)
                .expect("spike buffer write fits its scratch buffer");
            let x = (i % columns) * REGION_WIDTH;
            let slot = i / columns;
            let y = (slot % row_slots) * region_rows;
            let layer = (slot / row_slots) % size.depth_or_array_layers;
            uploads
                .write_texture(
                    texture,
                    wgpu::Origin3d { x, y, z: layer },
                    &data,
                    ROW_BYTES,
                    region_rows,
                    wgpu::Extent3d {
                        width: REGION_WIDTH,
                        height: region_rows,
                        depth_or_array_layers: 1,
                    },
                )
                .expect("spike texture write fits its texture");
        }
        let gpu = if config.cpu_only {
            scratch = uploads.into_scratch();
            staging_stand_in.clear();
            staging_stand_in.extend_from_slice(&scratch);
            std::hint::black_box(&staging_stand_in);
            None
        } else {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Stream Spike Batch"),
            });
            let staging = uploads
                .record_reusing(&mut pool, &device, &mut encoder)
                .expect("a nonempty spike batch records a staging buffer");
            let commands = encoder.finish();
            scratch = uploads.into_scratch();
            Some((commands, staging))
        };
        let spent = busy.stop();
        log::debug!(target: "sh_stream_spike", "build {} ms", spent as f64 / 1e6);
        if built.send(Built { gpu }).is_err() {
            break;
        }
    }
}
