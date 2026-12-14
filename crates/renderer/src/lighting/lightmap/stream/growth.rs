// A pool's next generation on the upload thread: created on its in-play lane, ahead of any queued level load; the layers no slice copies zeroed a bounded count a drain; offered to the model once whole; and every generation that leaves, before its swap or retired after it, dropped there.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use std::sync::mpsc;

use postretro_render_cpu::lightmap_pool::{
    GROWTH_LAYERS_PER_DRAIN, GrowthSlice, LightmapPoolModel, PerPool, PoolGrowth, PoolKind,
};

use super::super::pool::PoolFormat;
use super::counters::LightmapStreamCounters;
use super::textures::PoolTextures;
use crate::render::queue_writes::QueueWrites;
use crate::render::{GpuDevice, UploadContext, UploadError, UploadSubmitter, UploadThread};

/// What a job sent back from the upload thread.
enum Reply {
    /// The generation, with its first `zeroed` layers at or past the live
    /// count zeroed.
    Created {
        kind: PoolKind,
        id: u64,
        result: Result<(PoolTextures, u32), UploadError>,
    },
    /// That many more such layers zeroed.
    Zeroed {
        kind: PoolKind,
        id: u64,
        result: Result<u32, UploadError>,
    },
    /// A generation dropped.
    Dropped,
}

/// One pool's generation asked for and not yet live.
struct Growing {
    id: u64,
    growth: PoolGrowth,
    format: PoolFormat,
    textures: Option<PoolTextures>,
    /// Layers from `growth.from_layers` on zeroed so far.
    zeroed: u32,
    /// A job for it is out: one at a time, so a drain queues at most one
    /// zeroing of at most [`GROWTH_LAYERS_PER_DRAIN`] layers per pool.
    job_out: bool,
    /// Offered to the model.
    arrived: bool,
}

impl Growing {
    /// Layers no slice copies: the grown ones and the spare.
    fn to_zero(&self) -> u32 {
        self.growth.to_layers + 1 - self.growth.from_layers
    }
}

/// Both pools' generations on their way, and the upload thread that builds
/// and drops them.
pub(super) struct GrowthLane {
    uploads: Option<UploadSubmitter>,
    /// A stream driven with no renderer's upload thread attached (a harness)
    /// builds on its own.
    own_thread: Option<UploadThread>,
    sender: mpsc::Sender<Reply>,
    replies: mpsc::Receiver<Reply>,
    pools: PerPool<Option<Growing>>,
    next_id: u64,
    /// Jobs out whose reply has not come back.
    out: u32,
    #[cfg(test)]
    pub(super) ledger: std::sync::Arc<std::sync::Mutex<GrowthLedger>>,
}

impl GrowthLane {
    pub(super) fn new() -> Self {
        let (sender, replies) = mpsc::channel();
        Self {
            uploads: None,
            own_thread: None,
            sender,
            replies,
            pools: PerPool::default(),
            next_id: 0,
            out: 0,
            #[cfg(test)]
            ledger: Default::default(),
        }
    }

    /// Whether no upload thread is attached yet.
    pub(super) fn needs_uploads(&self) -> bool {
        self.uploads.is_none()
    }

    /// Build and drop generations on the renderer's upload thread.
    pub(super) fn attach(&mut self, uploads: UploadSubmitter) {
        if self.uploads.is_none() {
            self.uploads = Some(uploads);
        }
    }

    /// After the drain that asked for it submitted: create `kind`'s next
    /// generation on the in-play lane. Its jobs read in the caller's claim.
    pub(super) fn request(
        &mut self,
        kind: PoolKind,
        growth: PoolGrowth,
        format: PoolFormat,
        device: &GpuDevice,
        queue: &wgpu::Queue,
    ) {
        debug_assert!(
            self.pools[kind].is_none(),
            "one generation asked for a pool"
        );
        if self.uploads.is_none() {
            match UploadThread::spawn(device.clone(), queue.clone()) {
                Ok(thread) => {
                    self.uploads = thread.submitter();
                    self.own_thread = Some(thread);
                }
                Err(error) => log::error!(
                    "[Renderer] Streamed lightmap: no upload thread for pool growth: {error}"
                ),
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.pools[kind] = Some(Growing {
            id,
            growth,
            format,
            textures: None,
            zeroed: 0,
            job_out: false,
            arrived: false,
        });
        self.send_next(kind);
    }

    /// Before a drain plans: take the upload thread's replies, offer each
    /// generation the model once it is whole, and queue its next job. Never
    /// waits.
    pub(super) fn poll(
        &mut self,
        model: &mut LightmapPoolModel,
        counters: &mut LightmapStreamCounters,
    ) {
        while let Ok(reply) = self.replies.try_recv() {
            self.receive(reply, counters);
        }
        for kind in PoolKind::ALL {
            let Some(growing) = self.pools[kind].as_mut() else {
                continue;
            };
            debug_assert_eq!(model.growing(kind), Some(growing.growth));
            if growing.job_out {
                continue;
            }
            if growing.textures.is_some() && growing.zeroed == growing.to_zero() {
                if !std::mem::replace(&mut growing.arrived, true) {
                    model.generation_arrived(kind);
                }
                continue;
            }
            self.send_next(kind);
        }
    }

    /// Wait for every job out to report: only the synchronous preload and
    /// harnesses do. Returns whether anything came back.
    pub(super) fn settle(&mut self, counters: &mut LightmapStreamCounters) -> bool {
        let mut any = false;
        while self.out > 0 {
            let Ok(reply) = self.replies.recv() else {
                break;
            };
            self.receive(reply, counters);
            any = true;
        }
        any
    }

    fn receive(&mut self, reply: Reply, counters: &mut LightmapStreamCounters) {
        self.out -= 1;
        let (kind, id) = match &reply {
            Reply::Dropped => return,
            Reply::Created { kind, id, .. } | Reply::Zeroed { kind, id, .. } => (*kind, *id),
        };
        let Some(growing) = self.pools[kind].as_mut().filter(|growing| growing.id == id) else {
            // A generation dropped before it came back drops there too.
            if let Reply::Created {
                result: Ok((textures, _)),
                ..
            } = reply
            {
                self.retire(kind, textures);
            }
            return;
        };
        growing.job_out = false;
        let zeroed = match reply {
            Reply::Created { result, .. } => result.map(|(textures, zeroed)| {
                counters.growing_pool_bytes[kind] = textures.bytes();
                counters.growth_transient_peak_bytes = counters
                    .growth_transient_peak_bytes
                    .max(counters.held_bytes());
                growing.textures = Some(textures);
                zeroed
            }),
            Reply::Zeroed { result, .. } => result,
            Reply::Dropped => unreachable!("handled above"),
        };
        match zeroed {
            Ok(zeroed) => {
                growing.zeroed += zeroed;
                counters.growth_layers_zeroed[kind] += u64::from(zeroed);
            }
            // The next drain asks again.
            Err(error) => log::warn!(
                "[Renderer] Streamed lightmap: the {} pool's growth job failed, retried next \
                 drain: {error}",
                kind.name()
            ),
        }
    }

    /// Queue `kind`'s next job: its creation, or its next zeroing.
    fn send_next(&mut self, kind: PoolKind) {
        let Some(uploads) = &self.uploads else {
            return;
        };
        let Some(growing) = self.pools[kind].as_mut() else {
            return;
        };
        let (id, growth, format) = (growing.id, growing.growth, growing.format);
        let sender = self.sender.clone();
        #[cfg(test)]
        let ledger = std::sync::Arc::clone(&self.ledger);
        let sent = match &growing.textures {
            None => {
                let count = GROWTH_LAYERS_PER_DRAIN.min(growing.to_zero());
                let job = move |context: &UploadContext| {
                    let textures =
                        PoolTextures::new(&context.device, kind, format, growth.to_layers + 1);
                    #[cfg(test)]
                    ledger.lock().unwrap().created(kind);
                    zero_layers(&textures, growth.from_layers, count, &context.writes);
                    #[cfg(test)]
                    ledger
                        .lock()
                        .unwrap()
                        .zeroed(id, kind, growth, growth.from_layers, count);
                    Ok((textures, count))
                };
                uploads.submit_in_play(job, move |result| {
                    let _ = sender.send(Reply::Created { kind, id, result });
                })
            }
            Some(textures) if growing.zeroed < growing.to_zero() => {
                let textures = textures.clone();
                let first = growth.from_layers + growing.zeroed;
                let count = GROWTH_LAYERS_PER_DRAIN.min(growing.to_zero() - growing.zeroed);
                let job = move |context: &UploadContext| {
                    zero_layers(&textures, first, count, &context.writes);
                    #[cfg(test)]
                    ledger
                        .lock()
                        .unwrap()
                        .zeroed(id, kind, growth, first, count);
                    Ok(count)
                };
                uploads.submit_in_play(job, move |result| {
                    let _ = sender.send(Reply::Zeroed { kind, id, result });
                })
            }
            Some(_) => false,
        };
        growing.job_out = sent;
        self.out += u32::from(sent);
    }

    /// Record `slice`'s copies of `live`'s layers into `kind`'s growing
    /// generation, after the drain's repack copies.
    pub(super) fn record_slice(
        &self,
        kind: PoolKind,
        slice: GrowthSlice,
        live: &PoolTextures,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let next = self.pools[kind]
            .as_ref()
            .and_then(|growing| growing.textures.as_ref())
            .expect("a slice copies into a generation that arrived");
        debug_assert_eq!(next.array_layers(), slice.growth.to_layers + 1);
        live.copy_layers_into(encoder, next, slice.first, slice.count);
    }

    /// After the slice's drain submitted: the grown generation, when the
    /// slice swaps.
    pub(super) fn sliced(
        &mut self,
        kind: PoolKind,
        slice: GrowthSlice,
        counters: &mut LightmapStreamCounters,
    ) -> Option<PoolTextures> {
        #[cfg(test)]
        {
            let id = self.pools[kind].as_ref().map(|growing| growing.id);
            let mut ledger = self.ledger.lock().unwrap();
            ledger.copied(id.expect("a slice of a growth"), slice);
        }
        if !slice.swap {
            return None;
        }
        counters.growing_pool_bytes[kind] = 0;
        self.pools[kind].take()?.textures
    }

    /// A reset dropped `kind`'s generation before its swap: drop it off the
    /// frame thread, or when it comes back if it is still on its way.
    pub(super) fn drop_growth(&mut self, kind: PoolKind, counters: &mut LightmapStreamCounters) {
        counters.growing_pool_bytes[kind] = 0;
        if let Some(textures) = self.pools[kind].take().and_then(|growing| growing.textures) {
            self.retire(kind, textures);
        }
    }

    /// Drop `textures` on the upload thread's in-play lane, ahead of any
    /// creation queued after: a pool's next generation is created only once
    /// its last one is gone.
    pub(super) fn retire(&mut self, kind: PoolKind, textures: PoolTextures) {
        let Some(uploads) = &self.uploads else {
            // No growth ever reached an upload thread: nothing is in flight.
            return;
        };
        let sender = self.sender.clone();
        #[cfg(test)]
        let ledger = std::sync::Arc::clone(&self.ledger);
        let sent = uploads.submit_in_play(
            move |_: &UploadContext| {
                drop(textures);
                #[cfg(test)]
                ledger.lock().unwrap().dropped(kind);
                #[cfg(not(test))]
                let _ = kind;
                Ok(())
            },
            move |_: Result<(), UploadError>| {
                let _ = sender.send(Reply::Dropped);
            },
        );
        self.out += u32::from(sent);
    }
}

impl Drop for GrowthLane {
    /// A level's unload or change drops a generation on its way off the
    /// frame thread too.
    fn drop(&mut self) {
        for kind in PoolKind::ALL {
            if let Some(textures) = self.pools[kind].take().and_then(|growing| growing.textures) {
                self.retire(kind, textures);
            }
        }
    }
}

/// Zero layers `first..first + count` of each of `textures`' planes through
/// the upload thread's metered writer: whole layers, so wgpu counts them
/// written and the first submission that binds the generation zeroes none.
fn zero_layers(textures: &PoolTextures, first: u32, count: u32, writes: &dyn QueueWrites) {
    for texture in textures.all() {
        let size = texture.size();
        let format = texture.format();
        let (block_width, block_height) = format.block_dimensions();
        let block_bytes = format
            .block_copy_size(None)
            .expect("a pool format copies whole blocks");
        let bytes_per_row = size.width.div_ceil(block_width) * block_bytes;
        let rows = size.height.div_ceil(block_height);
        let zeros = vec![0u8; bytes_per_row as usize * rows as usize];
        for layer in first..first + count {
            writes.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &zeros,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(rows),
                },
                wgpu::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

/// Every layer write a growth took and every generation the upload thread
/// created or dropped, for the tests of AC 45 and 46.
#[cfg(test)]
#[derive(Debug, Default)]
pub(super) struct GrowthLedger {
    pub(super) growths: std::collections::BTreeMap<u64, GrowthWrites>,
    pub(super) events: Vec<(PoolKind, GenerationEvent)>,
}

#[cfg(test)]
#[derive(Debug, Clone)]
pub(super) struct GrowthWrites {
    pub(super) kind: PoolKind,
    pub(super) growth: PoolGrowth,
    /// Layers zeroed on the upload thread, and copied by slices, in order.
    pub(super) zeroed: Vec<u32>,
    pub(super) copied: Vec<u32>,
    /// The slices' layer counts, in order.
    pub(super) slices: Vec<u32>,
    pub(super) swapped: bool,
    /// Every zeroing ran on the upload thread.
    pub(super) zeroed_off_frame_thread: bool,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GenerationEvent {
    Created { on_upload_thread: bool },
    Dropped { on_upload_thread: bool },
}

#[cfg(test)]
fn on_upload_thread() -> bool {
    std::thread::current().name() == Some("render-upload")
}

#[cfg(test)]
impl GrowthLedger {
    fn created(&mut self, kind: PoolKind) {
        let on_upload_thread = on_upload_thread();
        self.events
            .push((kind, GenerationEvent::Created { on_upload_thread }));
    }

    fn dropped(&mut self, kind: PoolKind) {
        let on_upload_thread = on_upload_thread();
        self.events
            .push((kind, GenerationEvent::Dropped { on_upload_thread }));
    }

    fn entry(&mut self, id: u64, kind: PoolKind, growth: PoolGrowth) -> &mut GrowthWrites {
        self.growths.entry(id).or_insert_with(|| GrowthWrites {
            kind,
            growth,
            zeroed: Vec::new(),
            copied: Vec::new(),
            slices: Vec::new(),
            swapped: false,
            zeroed_off_frame_thread: true,
        })
    }

    fn zeroed(&mut self, id: u64, kind: PoolKind, growth: PoolGrowth, first: u32, count: u32) {
        let on_upload_thread = on_upload_thread();
        let writes = self.entry(id, kind, growth);
        writes.zeroed.extend(first..first + count);
        writes.zeroed_off_frame_thread &= on_upload_thread;
    }

    fn copied(&mut self, id: u64, slice: GrowthSlice) {
        let kind = self
            .growths
            .get(&id)
            .map(|writes| writes.kind)
            .expect("a generation is zeroed before any slice copies into it");
        let writes = self.entry(id, kind, slice.growth);
        writes.copied.extend(slice.first..slice.first + slice.count);
        writes.slices.push(slice.count);
        writes.swapped |= slice.swap;
    }

    /// Generations of `kind` alive after each event, the first included:
    /// never more than two.
    pub(super) fn alive_after_each(&self, kind: PoolKind) -> Vec<u32> {
        let mut alive = 1;
        self.events
            .iter()
            .filter(|(of, _)| *of == kind)
            .map(|(_, event)| {
                match event {
                    GenerationEvent::Created { .. } => alive += 1,
                    GenerationEvent::Dropped { .. } => alive -= 1,
                }
                alive
            })
            .collect()
    }
}
