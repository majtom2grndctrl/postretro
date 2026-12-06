# E20--memory-visibility — research

Read at `61a3a35e2`; every cited source and context path shows no diff against `origin/main` at `44881f797`. Rechecked at `a01f1f08` and re-anchored on `warm-build-fixed-costs` at `902ab99a`: see §Since the draft, which supersedes the sections below where they differ. The spike was uncommitted when this was read and its output sat in a temporary directory, so everything the build needs from it is carried here. Nothing below cites a spike path as durable.

Provenance tags: **[source]** read in code this session · **[re-derived]** recomputed from the spike's raw output · **[reported]** stated in the drafting request, not re-derived · **[inferred]** reasoned from source, not observed.

## Spike

**What ran.** An env-gated patch in the windowed frame loop built a route, then each frame moved the local pawn and camera along it, and every 2 s appended a CSV row of SH and lightmap meters. A shell loop sampled `ioreg`, `ps` and `footprint` every 2 s beside it. Separate runs took one offscreen capture with its measurement report, and heap stacks through `MallocStackLogging=lite`, `heap -s`, `malloc_history -allBySize` and `atos`.

**Route logic.** Portal adjacency over cells neither solid nor exterior, with portal polygon centroids as crossing points. BFS from the camera cell gave the reachable set. Then up to 40 far-point targets, each the reachable cell farthest from every chosen target, with BFS legs between them. The pose held for 15 s, then moved at the configured speed. This re-invents `WalkKind::FarPointTour`.

**Sampling recipe.** `ioreg -c IOAccelerator -r -d 1`, grep `inUseVidMemoryBytes` and `vramFreeBytes`, take the largest non-zero `inUseVidMemoryBytes`, subtract a pre-launch reading. `footprint -p <pid>` line 2 gives the process footprint. Launch needed `caffeinate -dimsu` and a `pgrep -x ScreenSaverEngine` check before and during. Worktree launch needed `--mod dev`, `--baked-root <main checkout>`, `--windowed`, and a precompiled `content/dev/start-script.js`.

**CSV columns.** `t,x,y,z,cell`, SH `cap, occ, target, sampleable, evict, miss`, lightmap `pool, layers, peak, res_lm, res_sm, mand_lm, mand_sm, evict, growths, not_resident`.

## Final results

**`done/spatial-residency--sh-bounded-pool/research.md` supersedes the figures below where they differ.** Its Metal trace is the run of record; raw spike data was discarded. The walk below ran without textures, through a wrong `--baked-root`, so its VRAM reads low: the run of record reads p50 3,037 MiB, peak 3,264 MiB, with about 250 MiB unattributed. The spike also measured the SH growth: live slots equalled the high-water mark at every dense growth, with no free ranges, so fragmentation is ruled out on that walk. The spike and its data are now on local branch `spike/memory-measure-tour`.

## Measured evidence

Map `stress-warren-hallway-inspection`, AMD Radeon Pro 5300M, Metal, windowed, 10 minutes at 12 m/s. One map, one machine, one run of each.

| Claim | Value | Provenance |
|---|---|---|
| VRAM delta over pre-launch baseline, walk | p50 2,782 MiB, peak 3,044 MiB | [re-derived] from 264 samples |
| VRAM delta, single-pose capture | p50 2,215, peak 2,335 MiB by my reduction; request says about 2,270 | [re-derived], differs by method |
| Pre-launch `ioreg` baseline | 798 MiB (walk) vs 1,171 MiB (capture) | [re-derived]: the system-wide baseline moves between runs |
| SH active capacity, walk | 728 MiB at t=0, 794 MiB at t=2 s, 1,440 MiB by t=18 s (3 s after moving began), then flat to the end | [re-derived] from CSV; the cause is not established here |
| SH active capacity, capture | 728 MiB (`763361072`) | [re-derived] from the capture report |
| Lightmap pool, walk | 490 MiB at 34 layers plus spare, 14 MiB per layer; passes through 15 and 28 layers | [re-derived] |
| Lightmap resident, walk | p50 180 MiB, max 346 MiB | [re-derived]; see meter audit before reading as slack |
| Host `upload_scratch` | 689 MiB in capture, 90 MiB live in play | [reported] |
| Process RSS peak | 1,364 MiB walk, 2,239 MiB capture | [re-derived] |
| `footprint` | p50 612 MB, max 628 MB in the walk | [re-derived] |
| `footprint` graphics category | about 155 MB against about 2.8 GB VRAM | [re-derived]: it does not track VRAM here |
| Largest unattributed host stack | 160,169,984 B, about 152 MiB, under the event loop | [re-derived] size; [reported] attribution |
| Unattributed VRAM in the hand tally | about 50 MiB | [reported] |

**Withdrawn.** The spike's SH "held" figures are not a slack measurement and must not be used as one. See the meter audit.

**Fidelity limits.** Route includes non-walkable heights. Pawn teleports each frame, ignoring collision. 12 m/s is above `walk_measurement`'s 8 m/s `RUN_SPEED`. Sampling with `footprint` slowed the shell loop enough to miss the heap trigger on one run [reported]. Whether teleporting fires trigger volumes was not checked.

## Keep and discard

| Spike element | Verdict | Why |
|---|---|---|
| Moving through the map to size pools | Keep | The one result that changed the answer: static pose reads low on GPU and high on host |
| Time series, not a single reading | Keep | Pools grow in steps; peak and p50 differ by hundreds of MiB |
| Pool meters beside a total | Keep, fix units | The reconciliation idea was right, the meters' units were not |
| Hand tally of per-resource bytes | Replace | Ledger |
| `ioreg` as VRAM total | Keep as labelled fallback | The only Metal total without `unsafe`; system-wide and macOS-only |
| `footprint` / `ps` totals | Keep, outside the engine | Process total only, on its own cadence |
| `heap`, `malloc_history`, `atos` | Manual recipe | macOS-only, needs an unstripped rebuild, slows the run |
| Portal-centroid router | Discard | In-tree far-point tour and standing-eye poses exist |
| Per-frame teleport | Owner question | See Rivals |
| `std::process::exit(0)`, thread-local state, env-var config, CSV | Discard | Incidental; no shutdown, no publication safety, no schema |
| `live_diagnostics` gate widening | Discard | Ledger removes the need |
| The map, the speed, `tex.py`, `texkeys.py`, `prl_sections.py` | Discard | One investigation's inputs and helpers |

## GpuCreate audit

| Question | Finding | Provenance |
|---|---|---|
| Does every renderer allocation route through it? | For buffers and textures in `crates/renderer/src`, yes by rule. `gpu_create_gate.rs` is a `syn` AST gate over method calls, UFCS paths and macro tokens, skipping test-only code and scanning feature-enabled code. The gate's kinds are `create_buffer`, `create_buffer_init`, `create_texture`, `create_texture_with_data`, `create_bind_group` and both pipeline kinds. | [source]; gate not run, cargo was off-limits |
| Raw sites left? | Grep hits outside `gpu_create.rs` sit under `#[cfg(test)]` or in test files, spot-checked in `sh_volume.rs` and `indirect/runtime.rs`. `create_query_set` in `frame_timing.rs` and `uploads/playback_timing.rs` are production exceptions; glyphon's text resources (`ui/text.rs`) sit outside it too [source, rechecked at `902ab99a`]. | [source] |
| What bypasses it? | `create_query_set` in `frame_timing.rs` (not a gate kind); `surface.configure` swapchain textures; `egui-wgpu`, optional under `dev-tools`, its own crate, outside the scan; wgpu-internal staging for queue writes; driver padding. | [source] for the first three; [inferred] for the last two |
| Other crates creating GPU objects? | No. Outside the renderer, `wgpu::` appears only in `render-cpu/src/device_limits.rs`. | [source] |
| Does it see bytes? | No. Counts objects only, per thread by design: a question about one thread's work must not see the upload thread's. `new_buffer_init` meters initial data for chunking, a different concern. | [source] |
| Does it see frees? | No. It returns plain `wgpu` handles, and the renderer's non-test code never calls `.destroy()`. | [source] |
| Can a label attribute a row? | My grep found no `label: None` in non-test renderer code, single-line form only. Labels look usable as a start. | [source], partial |

**Verdict.** The seam is honest about creation and silent on size, ownership and lifetime. A ledger built on it can be complete for what passes through, but needs a new free signal. A texture view or bind group can keep a texture alive after its handle drops, and wgpu holds resources until submitted work completes, so handle-drop liveness can read low [inferred]. An independent total is what exposes that.

## Backend capability

| Capability | Finding | Provenance |
|---|---|---|
| `Device::generate_allocator_report` | Default hal impl is `None`. DX12 and Vulkan override it. Metal does not. Reports per-allocation name, offset and size, block sizes, `total_allocated_bytes`, `total_reserved_bytes`. Not behind a wgpu feature at the call site. | [source], wgpu 30.0.1 |
| Hal `buffer_memory`, `texture_memory` | Written in DX12 and Vulkan. Never in Metal, which counts objects only. Needs wgpu's `counters` feature, which the workspace does not enable. | [source] |
| Native queries | `as_hal` is `unsafe` on device, adapter, buffer and texture. Metal `currentAllocatedSize`, DXGI and `VK_EXT_memory_budget` all route through it. | [source] for `as_hal`; [inferred] per-API |
| Windows backend | `Backends::PRIMARY`, with `WGPU_BACKEND` as an override. Which one a given machine selects is unverified. | [source] / unverified |
| Allocation names | Whether a wgpu label reaches `AllocationReport.name` was not traced. If so, Windows gets per-allocation attribution for free. | unverified |

`large-map-spatial-residency.md` reaches the same conclusions on wgpu 29, and they hold on 30.

## Meter audit

**SH.** `logical_occupancy_bytes` sums dense slots at `logical_bytes_per_dense_slot`, which is base plus direct source tiles only, and its comment says compose outputs are excluded. It also adds sparse source bytes. `active_capacity_bytes` counts physical capacity. `StreamingGpuPools` holds `base`, `total`, `direct_base`, `direct_intermediate`, `direct_total` and `depth_moments`. [source]

`sh_dense_slot_bytes` (`level-format/src/sh_pool_cost.rs`) prices the physical slot: 2,176 B with every texture present, indirect composed atlas included. Logical charges about 128 B of it. [source]

`ShStreamingAllocationSummary` exposes neither live dense slots, nor address high-water, nor the dense and sparse capacity split. [source] The state exists: `dense_slots` and `SparsePool` use `FirstFitRanges`, whose `capacity` is an address high-water and whose `free` map gives free runs. [source]

**Lightmap.** `resident_*_bytes` sum `BlockFacts` upload bytes, the block extent's payload. `pool_bytes` is requested texture bytes with the spare layer. Same texture formats and no compose outputs, so there is no SH-sized gap. It is still not exact: the numerator omits slot alignment rounding (`BlockFacts.texels` carries the rounded slot) and the denominator includes the spare. [source] Whether upload bytes equal physical bytes for each plane was not proven. Treat 180 of 490 MiB as indicative only.

**Lesson.** An agent read two honest meters and got a badly wrong answer, because their units differ and nothing says so. Hence the same-unit Decision.

## Capture as a host

`require_sync_proof_mode` bails on async mode, so capture cannot run play's streaming path. [source] Capture loads no mod manifest and renders world plus receivers, with no event loop. [source] `done/sh-probe-streaming--measurement-harness` lists camera paths and an event loop out of scope. So capture is a sound reader and a poor host, which is why the walk stays out of it.

## Existing walk harness

`session/lightmap_residency/walk_measurement/` is `#[cfg(test)]`, runs from `#[ignore]` tests and has no GPU: a CPU mirror of the pool, and SH does not stream. [source] It offers seeded `WalkKind` paths, `RUN_SPEED`, `Walk::build`, a deterministic `completed` reads mode, and `world_poses`: a `postretro-world-poses 1` pose file, a standing-eye grid at 1.5 m over floors with clearance rays, and record and replay. Its findings record the windowed game stalling at "Window ready" because an occluded window got no redraw while the owner used the machine (`done/spatial-residency--lightmap-cell-blocks/findings.md`, AC 23). No `Occluded` handling exists in `crates/postretro/src`. [source]

Not usable as the host, since it has no GPU and no SH. Usable as the route source.

## Overlaps

| Item | Relation |
|---|---|
| `large-map-spatial-residency.md` "Still needed" and its "no resident bytes per resource" learning | The lurking item. This closes the memory half. CPU frame time has shipped; no draw-count row was found in the dev panel. |
| Roadmap Epic 20 | No row covers memory. Nearest is "Streaming telemetry + structured log sink", which owns continuous streams. |
| `E20--scripted-run-capture` | In progress, nothing landed. Its streamed continuous mode is the offscreen rival host. |
| `done/camera-path-playback` | The run host. Owns routes, pacing, stall, lifecycle, the record and one reducer. |
| Roadmap "Record / replay" | A candidate route source, for an owner's recorded walk. |
| `gpu-pass-paired-ab` | Sibling tool, no shared code. Precedent for the feature gate, the `tools/` reducer and preflight. Its research leaves the generic launch harness to a later brief, which is this one. |
| `E20--frame-capture`, `agentic-observability`, `E20--live-socket-channel` | Done. The surfaces this extends. "Agentic" here means capture report, batch dump, live socket: machine-readable, one vocabulary. |
| `done/sh-probe-streaming--measurement-harness` | Origin of the row model. Its out-of-scope items (allocation tracking outside SH, OS memory) are taken up here; its no-camera-paths rule is kept. |
| `E25--map-transitions` | Consumer: acceptance row 19 wants peak resident bytes with two levels, and §Two-level peak memory is unmeasured. |
| SH pool overshoot investigation | Separate, out of scope. This brief supplies answerable numbers only. |

## Rivals

- **Owner-declared rows everywhere.** No type churn, matches `texture_row`. A forgotten owner vanishes silently, the defect at hand.
- **Input-driven walk.** Real collision and speed through `RunSpec` movement commands. Needs a path follower and stuck detection, or a stuck pawn reads as low memory. Moot: playback holds the pawn and moves only the camera, which streaming follows.
- **External sampler only, over observe-live.** No in-engine walk: a human plays and an agent samples. Cheap, and works once the live section lands, but not unattended.
- **Counting global allocator.** Portable heap total and high-water, but `unsafe impl GlobalAlloc` and a cost on every allocation of the measured run. `crates/sim/src/alloc_probe.rs` is the test-only precedent. Declined by the owner: the harness samples the OS.
- **Reuse capture with a camera path.** Unattended and windowless, but sync-proof and world-only, so it would not measure play.

## Since the draft

Rechecked at `a01f1f08` by four read-only agents and spot reads. [source] unless marked.

**Camera-path playback landed** (`done/camera-path-playback`). It is the run host, and it retires the draft's own walk mode.

| Item | Finding |
|---|---|
| Route generation | Crate `postretro-camera-route` (`crates/camera-route/`): `exact_route`, `smoothed_route_seeded`, `WalkKind`; pose file `postretro-camera-route 1`. Verb `postretro generate-camera-route`. `walk_measurement` and `world_poses` stay `#[cfg(test)]` and import from the crate. |
| Playback | `--camera-route`, `--camera-route-report`, pacing, hold, `--camera-route-stall-timeout` (`startup/camera_route_flags.rs`). `StallWatch` names the screen waited on. Gated on `dev-tools`. |
| Pawn | `App::render_aim_pose` overrides only the presented aim; gameplay input is suspended. No pawn writes found under `playback/` [grep only]. |
| Record | `PlaybackRecord`, schema `postretro.camera_route_playback.v1`, JSON. No memory fields. Written by `std::fs::write`, not staged. |
| Window event | `PlaybackWindows::close` in `playback/window.rs`, one per 120 rows plus a final partial. The natural snapshot site. |
| Reducer | `tools/playback_trace_reduce.py`; `--trace-dir` is required today. Unittest in preflight. |
| Harness | None. `sdk-check` skips windowed playback. Steps live in `mac-checkpoint.md` and `docs/camera-routes.md`. `measurements/*/run.py` hold `caffeinate`, `ioreg` and `osascript` foregrounding. No `footprint` or `ps` sampling exists. |

**Ledger today.** Three level-scoped reports share `ResidencyAllocation` (name, sources, bytes, state, shape; no owner, no lifetime): `ShResidencyReport` via `ShAllocationLedger` (the only one with host rows), `LightmapResidencyReport`, `ReflectionProbeResidencyReport`. Capture reads all three. `draw_performance_tab` reads lightmap only. Live and telemetry read none. Unrowed: world geometry, materials, shadow maps, scene targets, fog, mesh and particle buffers, UI, debug, uniforms, staging, query sets. No unclaimed row, no independent total, no wgpu `counters` feature. `GpuCreate` still counts per thread; the gate still omits `create_query_set` (`frame_timing.rs`); no `.destroy()` in `crates/renderer`.

**Meter audit holds.** Every claim in §Meter audit re-verified. `ShResidencySnapshot` counts `dense_live_slots` but `ShStreamingAllocationSummary` does not carry it. A possible extra unit mismatch: logical occupancy charges 16 B per sparse entry, while `SH_SPARSE_ENTRY_BYTES` is 8 B [medium]. The executor should confirm it under the same-unit rows.

**SH bounded pool.** The pool now sizes once from the compiler's stored mandatory bound plus 25%, capped at the whole map, then evicts, grows and refuses in that order (`plan_initial_pool`, `PoolAdmission`). Runtime mandatory work is in slots and f16 words (`ShPoolBound`); the compile-time bound is physical (`ShMandatoryReport::price`). Lightmap mandatory is upload bytes (`LightmapResidencyBytes`). The draft's growth figures predate this.

**Scripted-run capture.** No source landed: `HeadlessSession` holds no residency, `RunSpec` has no capture section, no presentation step.

**Metal read.** wgpu-hal 30's Metal device type and its exposure of the raw `MTLDevice` were not read: the registry source is absent here. `objc2-metal` is in the lockfile transitively. Unverified; the first slice falsifies it, and the Decision names the fallback.

**Re-anchor at `902ab99a`** (`warm-build-fixed-costs`, in PR). It touches no seam this brief cites: renderer, playback, capture, telemetry and the tool crate are unchanged. `alloc_probe` gained process-wide live, peak and largest-allocation atomics and `PeakWindow`, still test-only (`run_alone_in_process`), with no new `unsafe`. The host total stays OS-sampled.

**Direction review, round 1: Reshape (narrow).** Two findings, both taken by the owner. The one-command harness moved from `xtask` to a bundle-shipped CLI verb (§6.4). The SH window event's `pool_occupancy_bytes` (logical) and `pool_capacity_bytes` (physical), in `ShGauges` (`session/streaming_window_events.rs`), and the `[ShStreaming]` "pool X of Y" line, now read the ledger's pool rows.

**Direction review, round 2: Direction sound, two amendments, both taken by the owner.** The memory snapshot also goes out as a per-window telemetry event, keeping playback's record/telemetry split and surviving a killed run. Memory stays a diagnostic surface throughout; the streaming window events' pool rows, which compile into every build, are the named exception. Smaller notes taken into Path and the reducer: route peaks are lower bounds on the worst camera cell, the sparse-direct-SH roadmap consumer, and a row model free of renderer types.

## Pins
Orderings the Acceptance rows cite. A window is 120 record rows, hold and no-draw rows included; its snapshot is built at the frame's end, after present.

| id | scenario | ordering | expected outcome |
|---|---|---|---|
| M1 | A run killed mid-route. An earlier complete record sits at the record path, and the telemetry file holds an earlier run's events | Staged rename leaves the earlier record in place. The sink appends every run's lines to one file | The summary comes from the killed run's own memory window events, picked by that run's identity, and is marked partial. Neither the earlier record nor the earlier run's events reach it |
| M2 | A run killed at row 120·n + j, 0 < j < 120 | Window n's partial never closes. The verb's samplers run until the process dies | The sink holds windows 0..n−1. The summary gives the time from the last event to the kill. It covers that span with the verb's own samples only, labelled outside the ledger |
| M3 | Killed or stalled before the first window closes: during load, Settling, or under 120 rows | No memory window event reaches the sink | The reducer exits with an error naming the missing events. It writes no empty summary and no zero |
| M4 | A pool grows on frame 5 of a window, and its old generation retires two frames later | One snapshot, at the window's last frame; the high-water since the previous snapshot is kept as allocations land | That window's peak includes the active-plus-retiring bytes |
| M5 | A hold of N frames, then the route, with a resize at route frame k | Windows close every 120 rows across the hold and the route | Windows with no route row, and windows after the first marked row, are reported apart from the route's p50 and peak, each with its count |
| M6 | The verb samples the process total every s seconds. A snapshot falls between samples. One sampler stalls | In-engine totals are read in the snapshot's own build. OS samples are paired with the nearest sample within one cadence | Host unattributed uses a sample no more than one cadence away, and otherwise reads unavailable, naming the gap. GPU unattributed never mixes reads from two instants |
| M7 | Frame k's SH drain grows the pool. Both streaming window events emit on frame k | Each event reads after its own drain's outcome. The memory snapshot reads at the frame's end | Each event's capacity, live and high-water equal the ledger's pool rows read after that drain. No pool row changes between a drain and the frame's end |
| M8 | A run ends by completion, abort, stall, or the engine window closed or quit mid-route | The final partial window closes before the record write and the run's end event, with the level still installed | The final snapshot names the level's families and is read before the end-of-run GPU wait. It is never read after teardown, so no family reads zero |
| M9 | A resource is used by a submit, then its handle drops before that work completes | Drop, then poll before completion, then poll after | The resource stays in the ledger until its work completes, then leaves. Live bytes return to their earlier value |
| M10 | A snapshot is read while a level loads: the upload thread has created resources the main thread has not installed. Or a load is abandoned | Creation on the upload thread, the snapshot on the main thread, install later | The created resources show in their families from creation, never in unclaimed. An abandoned load's resources leave once dropped and their work completes |
| M11 | A level unloads while a pool generation is retiring, and a new level loads | Unload drops the level's handles. The GPU completes later | The old level's rows, the retiring generation included, leave when their work completes. None is counted under the new level |
| M12 | A pool grows on frame 5 of a window and its old generation retires on frame 7. The dev panel's memory block is open, and an observe-live client reads the live section on frame 6 | Both reads land between the growth and the retirement. The window's snapshot is built on its last frame | That window's peak still holds the active-plus-retiring bytes. No other reader's read moves the window's high-water baseline |
| M13 | A run whose hold is shorter than one window. Settling grows a pool and the old generation retires before the first row | The first window's snapshot has no previous one | The first window's high-water counts from the run's first record row. A peak reached during load or Settling is reported apart, named as such, never as a route peak |

**Detail review, round 1.** One Blocker (killed-run summary read a stale record) and several false or incomplete Decision premises, all resolved by the owner: the verb owns run identity; snapshots carry high-water since the previous one; SH pools report free runs and lightmap pools free layers and band headroom; the live section stays; the record states only that the pawn was held at spawn; player builds gain no other memory figure; glyphon and both query-set sites are named; the swapchain gets a derived row; §3.5 lists both exceptions; capture names sync-proof only where SH streams.

**Detail review, round 2.** No Blockers; stop rule met. Owner resolutions: `ioreg` never feeds `unattributed`; a pool's high-water stays inside active capacity and retiring bytes show in the snapshot peak; staged rename kept and tested on a kill during the write; build profile joins scope; the memory window event names life-state changes; reader rows merged. Rows added: M12, M13 and their rows, sparse free runs by entries and tiles with a tail run, lightmap spare excluded from free layers, offscreen capture names the swapchain absent, query-set and host rows, fresh record path per launch.
