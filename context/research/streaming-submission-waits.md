# What the frame thread waits on when it submits a streaming batch

Research, 2026-12-22, at `c413df15b` with wgpu 30.0.1. Machine: i9-9980HK and Radeon Pro 5300M, Metal. Not built from; the roadmap's *Streaming submission waits* holds the work.

Three causes, one per situation. Two are CPU work wgpu does inside `Queue::submit`. The third is a lock.

Tags: **measured**, **read** in source, **inferred**.

## 1. SH: clearing never-written gaps (fixed)

wgpu tracks which ranges of a buffer were never written. A submit that binds the whole buffer first clears every such range, one command each (`command/memory_init.rs`, `initialize_buffer_memory`; read).

The streamed SH pool kept a second copy of its sampled indirection words in a 28 MB buffer, created unwritten. Installs copied scattered spans into it. The first eviction large enough to use the span fill bound it whole, and the submit cleared about 10,900 gaps (measured). Nothing shipping read the buffer, so it was removed.

Burst route on the showcase map, offscreen, two interleaved pairs (measured):

| | With the buffer | Without |
|---|---|---|
| Worst SH submit, ms | 7.72, 8.03 | 0.55, 0.59 |
| SH submits over 1 ms | 5, 3 | 0, 0 |
| Worst frame, ms | 65.4, 65.2 | 17.1, 17.5 |
| SH copy commands | 119,119, 116,105 | 70,356, 70,303 |
| Median frame, ms | 4.81, 4.79 | 4.78, 4.77 |

- The 65 ms frame came three or four frames after the spike, almost all of it in the surface acquire. Six runs with the buffer unwritten each had one (59 to 65 ms), and seven runs without it, or with it written at creation, had none there. That the GPU was executing the clears is inferred.
- The buffer's compose twin is bound by compose, so it stays. It clears 1,154 to 1,714 gaps in 1.2 to 1.7 ms near level load (measured).
- In a bench, 1,000 gaps cost 1.2 to 2.2 ms, 10,000 cost 8.2 to 12.9 and 40,000 cost 27 to 48. A buffer written at creation cost 0.05 to 0.20 at every count (measured).

**The rule it leaves:** a large buffer that takes scattered copies and is later bound whole needs its contents written at creation, or a reader that binds only what was written.

## 2. Lightmap: freeing staging buffers

`submit` runs the `map_async` callbacks of finished batches. When a `StagingPool` is full, its callback drops buffers there, and freeing CPU-visible memory on Metal costs about 0.07 to 0.1 ms a MiB (measured).

Windowed glossy teleport route (measured):

| Arm | Runs | Lightmap submits over 1 ms | Worst, ms |
|---|---|---|---|
| As shipped, 64 MiB pool bound | 9 | 4 in all | 1.72 |
| Buffers freed on another thread | 4 | 1 in all | 1.02 |
| Pool bound cut to 8 MiB | 2 | 8 and 8 | 2.78, 2.79 |
| 8 MiB bound, freed on another thread | 2 | 0 and 0 | 0.63, 0.69 |

- At the shipped bound the spikes are too rare for the first two rows to decide it. The last two do.
- The 3.18 ms reported before this work was not reproduced. By size it would be 30 to 45 MiB freed at once (inferred).
- What stays, up to 1.0 ms, is ordinary: 160 to 200 command buffers committed.
- The callback serves every pool, so a lightmap submit can pay for another stream's buffers.

Directions: free evicted buffers on another thread, or evict at most a set number of MiB a frame.

## 3. Level load: a lock

`Queue::write_texture` holds wgpu's `pending_writes` lock while it allocates and copies, and `Queue::submit` takes the same lock (`device/queue.rs`; read). The upload thread writes level textures that way (`render/upload_thread.rs`).

- The frame thread waited 67 to 79 ms at worst while the showcase map loaded, over 8 offscreen runs (measured). That the upload thread held the lock is inferred.
- In the bench, `write_texture` on another thread stalled a submit up to 3.5 ms at 1 MiB, 7.7 at 4 MiB and 13.5 at 8 MiB. Buffer writes, buffer creation, pipeline builds and command recording on another thread did not (0.8 ms at most) (measured).
- A loading screen hides it today. A second level loading during play would not.
- SH and lightmap pool growth also zero layers with `write_texture` on that thread during play. No route here grew a pool, so that wait is possible but unseen.

Direction: stage textures through the engine's own buffers and `copy_buffer_to_texture`. Smaller writes only shorten each wait.

## Not measured

- The GTX 1660 Super. The pool and wgpu-core code are the same there. The Vulkan and DX12 allocator mutex is a further suspect.
- The SH figures in a window. The spike matches the windowed 7.3 to 9.0 ms in `done/streaming-frame-bounds--lightmap-and-probes/plan.md`; the 65 ms frame has only been seen offscreen.
