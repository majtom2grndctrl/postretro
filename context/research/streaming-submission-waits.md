# What the frame thread waits on when it submits a streaming batch

Research, 2026-12-22, at `c413df15b` with wgpu 30.0.1. Machine: i9-9980HK and Radeon Pro 5300M, Metal. All three causes are fixed; what the engine does now is in `context/lib/boot_sequence.md` §2 and `context/lib/rendering_pipeline.md` §1. The roadmap's *Streaming submission waits* holds what is left.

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

## 2. Lightmap: freeing staging buffers (fixed)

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

The stream thread now frees them. Same route, two runs an arm in balanced order, the CPU held near half speed by heat throughout, so compare arms only within this table (measured):

| Arm | Lightmap submits over 1 ms | Worst, ms |
|---|---|---|
| 8 MiB bound, before | 7, 8 | 4.67, 2.82 |
| 8 MiB bound, after | 0, 0 | 0.99, 0.82 |
| Shipped bound, before | 0, 2 | 0.87, 1.64 |
| Shipped bound, after | 0, 0 | 0.87, 0.80 |

- An extra run at the shipped bound, after the change, had one at 1.17 ms. The spikes there stay too rare to decide it.
- Around the slow submits, all the probe keeps, the stream thread freed every pool buffer after the change. Before it, the frame thread freed at least 20 to 22 MiB a run there at the shipped bound, and at least 270 to 281 MiB at 8 MiB.

## 3. Level load: a lock, and wgpu's staging (fixed)

`Queue::write_texture` holds wgpu's `pending_writes` lock while it allocates and copies, and `Queue::submit` takes the same lock (`device/queue.rs`; read). The upload thread wrote level textures that way.

- The frame thread waited 67 to 79 ms at worst while the showcase map loaded, over 8 offscreen runs (measured). Taking that thread's texture writes off the queue removed the wait, so it held the lock.
- In the bench, `write_texture` on another thread stalled a submit up to 3.5 ms at 1 MiB, 7.7 at 4 MiB and 13.5 at 8 MiB. Buffer writes, buffer creation, pipeline builds and command recording on another thread did not hold the lock (0.8 ms at most) (measured).
- Buffers cost the frame later instead. wgpu stages a new buffer's contents whole, and the submit that next sees the copy done frees that staging: on a small glossy map, about 10 ms each for the animated lightmap's 110 MB and 105 MB buffers, in the frame's submit (measured).
- A loading screen hid both. A second level loading during play would not have.
- SH and lightmap pool growth also zeroed layers with `write_texture` on that thread during play. No route here grew a pool, so that wait was possible but never seen.

The upload thread now copies every texture write, buffer write and new buffer's contents from 32 MiB of its own staging, and waits there when it is full. It also zeroes new light pools, which the first frame to bind them used to pay for. Interleaved runs, load phase only, start-up excluded; showcase offscreen, the small map windowed (measured):

| | Before | After |
|---|---|---|
| Showcase: worst frame submit, ms | 71.1, 70.6, 72.9 | 3.4, 3.2, 2.7 |
| Showcase: worst lock wait, ms | 70.8, 70.4, 72.7 | 0.0 in all |
| Showcase: submits over 1 ms | 99, 102, 101 | 1, 1, 1 |
| Showcase: geometry set-up, ms | 471, 449, 464 | 213, 224, 215 |
| Small map: worst frame submit, ms | 11.4, 8.9, 12.7, 18.1 | 4.3, 4.0, 3.8, 4.2 |
| Small map: submits over 1 ms | 22, 27, 20, 18 | 2, 3, 2, 5 |
| Small map: geometry set-up, ms | 556, 535, 519, 526 | 191, 192, 182, 203 |

- What is left in a load: one submit of 3 to 4 ms that first uses the shared shadow arrays, and on the small map one of about 3 ms that frees some 70 small wgpu staging buffers, from the main thread's own direct writes (inferred: the upload thread makes none). During start-up, before the load, one of 5 to 9 ms frees wgpu's boot staging. The shadow arrays and the boot staging cost the same before.
- Smaller `write_texture` calls would only have shortened each wait.
- Command encoding holds a second lock. `CommandEncoder::finish` encodes under `snatchable_lock`, which presenting a frame takes for writing (`command/mod.rs`, `present.rs`; read). Copies cost about 4 µs each there, so batches of 1,024 held it up to 5.3 ms. At 128 the worst was 1.4 ms (measured). No run timed a present waiting on it.

## Not measured

- A level loading during play: no path does that yet.
- A pool growing during play.
- The GTX 1660 Super. The pool and wgpu-core code are the same there. The Vulkan and DX12 allocator mutex is a further suspect.
- The SH figures in a window. The spike matches the windowed 7.3 to 9.0 ms in `done/streaming-frame-bounds--lightmap-and-probes/plan.md`; the 65 ms frame has only been seen offscreen.
