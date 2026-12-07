# E20--memory-visibility

Brief · resumable · Epic 20 · reads: `context/lib/index.md` §1.1 · `context/lib/rendering_pipeline.md` §7.8 (Capture measurement, Lightmap-family byte meter), §10 (Target hardware), §12 · `context/lib/networking.md` §Not netcode: the live introspection channel · `context/lib/development_guide.md` §3.5, §4.1, §6.4 · `context/lib/testing_guide.md` §Resource bounds · `plans/done/camera-path-playback/` · read at 9e6449da0 · evidence: `research.md`

## Problem
The owner asked what is using memory on a large map, and answering it took a throwaway spike. On `stress-warren-hallway-inspection`, one Intel Mac, a 10-minute walk read a VRAM delta of p50 3,037 MiB and peak 3,264 MiB against the 2 GB target. A single-pose capture read about 2,270 MiB. It also read SH pool capacity at 728 MiB, against 1,440 MiB in the walk, and a host `upload_scratch` at 689 MiB, against 90 MiB. So a static pose misleads in both directions. Attribution was a hand tally of meters and source reading, with about 250 MiB of VRAM and a 152 MiB host block left unexplained. The existing meters also gave a wrong slack answer: SH occupancy counts source bytes and SH capacity counts physical bytes, and nothing in either says so. The SH bounded pool has since changed how SH capacity is sized, but not what the meters count or what they cover. This is a developer-raised capability, long open as "resident and mandatory bytes per GPU resource" in `large-map-spatial-residency.md`. When this is done, an agent runs one command on a map, with no human reading logs, and gets one report. The report says what is using GPU and host memory across a sustained run, how much of each pool is slack in the pool's own units, what stayed unattributed, and where each number came from.

## Decisions
- **One renderer-owned ledger, several readers.** The capture report, observe-live, the dev panel, the camera-route playback record and its memory window event, and the SH and lightmap streaming window events with their log lines all read one ledger, and none keeps a tally of its own. Today level-scoped reports share the `residency.rs` row model, and only capture reads them all. Consumers get plain data, never `wgpu` types (§4.1). This takes up what `done/sh-probe-streaming--measurement-harness` scoped out as "general renderer allocation tracking outside SH".
- **Coverage is by construction, not opt-in.** Every buffer and texture created through `GpuCreate` enters the ledger with no action by its owner. Anything no family claims shows in an `unclaimed` row, so a forgotten owner reads as a visible row, not a smaller total. `GpuCreate` today counts objects per thread on purpose and sees no bytes and no frees, and those per-thread counts stay as they are.
- **Known gaps are named.** The chokepoint gate covers buffers and textures in `crates/renderer/src`. Query sets, the swapchain, glyphon's text resources, `egui-wgpu` under `dev-tools`, wgpu-internal staging and driver padding sit outside it. Every query-set site joins the gate. The swapchain gets a derived row from its extent, format and an image count it states as assumed. The rest gets a derived row where bytes are computable, and otherwise lands in `unattributed`.
- **The ledger total is requested bytes, and says so.** It is never presented as driver memory. Beside it the report carries an independent total where one exists, and `unattributed` is their difference. With no independent total, `unattributed` reports unavailable.
- **Slack compares like with like.** Each pool reports capacity, live, mandatory and high-water bytes, all physical, in the units capacity is counted in. A pool's high-water stays inside its active capacity; a growth's retiring bytes show in the snapshot's peak. Dense and sparse report separately. Runtime SH mandatory work, counted today in slots and words, and lightmap mandatory work, counted in upload bytes, both convert to physical bytes. Source-payload figures may stay, labelled, but no ratio or slack is ever computed from them. The streaming window events and their log lines never print one figure "of" another in a different unit (`development_guide.md` §6.5).
- **Pools expose the state that makes layout questions answerable.** SH pools also report their free-range count and largest free run. Lightmap pools, packed by shelf, report free whole layers and band headroom, in bytes.
- **Every number carries its source and scope; absent is never zero.** Source names the origin. Scope is process, device or system-wide, which backend or OS, and the engine's build profile. It follows the `availability`/`reason` shape of `cpu_stages`, and levers and findings are labelled Metal-only or all-backends (§10).

  | Independent total | Metal | DX12 | Vulkan |
  |---|---|---|---|
  | `Device::generate_allocator_report` (allocated and reserved bytes, per-allocation names) | absent | yes | yes |
  | Metal device `currentAllocatedSize`, one approved `unsafe` read | per device | — | — |

- **The Metal total is one approved `unsafe` read.** The owner approved one `as_hal` read of the Metal device's `currentAllocatedSize` (§3.5), because `ioreg`'s system-wide baseline moved more between two runs than the unattributed bytes it must explain. It rides `dev-tools` only, since it needs a macOS-only direct dependency and `capture` and `observe-live` add none (§6.4). Elsewhere, or if the hal exposes no device, the Metal total reports unavailable with its reason. The verb's `ioreg` series stays a labelled system-wide figure and never feeds `unattributed`.
- **Host memory is declared rows plus an outside total.** Known owners declare rows: streaming buffers, upload scratch, level data. The process total comes from the verb, which samples the OS. No counting allocator enters a measured build. Allocation-stack tools stay a manual macOS drill-down recipe. They need an unstripped rebuild and are not this tool.
- **The sustained run is camera-route playback.** Memory rides `done/camera-path-playback`, which owns routes, pacing, stall detection and the run lifecycle. It holds the pawn at spawn with no gameplay input while the sim keeps ticking. Each playback window gets one memory snapshot, built at window close, never per frame, so the series is bounded by the route. Each snapshot also carries the ledger's high-water since the previous one, kept as allocations land, so a pool growth's transient reaches the peak. The snapshot goes out as a memory window event through the telemetry sink, beside `playback_window`, and the record copies it, keeping playback's split of per-frame rows to the record and per-window figures to telemetry. A run killed mid-route, out of memory included, keeps its series up to its last window close in the sink. The record states that hold, and the record and each memory window event name any life-state change or teleport.
- **A capture's memory block is a static pose, and says so.** It is stamped static pose, and sync-proof streaming on a level whose SH streams, since capture refuses async mode there (`require_sync_proof_mode`). A reader can then never mistake it for play.
- **A playback record publishes by staged rename.** A killed run leaves no partial record and any prior record untouched. An aborted run keeps playback's rule: its record is written and marked aborted with its reason. The reducer refuses an aborted record by name.
- **Outside samplers never gate the run.** Each snapshot carries a wall-clock timestamp. The verb's samplers keep their own cadence, and a slow sampler thins only its own series.
- **The one command is a `postretro` CLI verb, shipped in SDK bundles.** Agent-facing measurement belongs in bundles (§6.4), so a modder's agent gets the same report. It lifts the generic half of paired-ab's launch protocol (`gpu-pass-paired-ab/research.md` §Launch harness). The verb checks content prerequisites, generates a route if none is given, checks the foreground, screen saver and sleep, launches the prebuilt engine in playback, samples the OS, and runs the reducer. It compiles nothing, so a checkout builds first, as for `run`. Machine-state checks are macOS-only and report unavailable elsewhere. Where the OS gives no process figure without a new dependency, the host total reports unavailable with its reason. Every failure names its cause, before launch where it can. The verb owns run identity: each launch gets a fresh record path, and the verb records the engine's telemetry run id. `docs/camera-routes.md` covers the verb with bundle-runnable commands.
- **The reducer answers the question.** It reads a playback record and the verb's samples, and writes a summary: top families at p50 and peak, per-pool slack, unattributed bytes, and the comparison with the 2 GB target (`index.md` §1.1). It reports the target as a fact and never fails on it, and says a route's peaks are lower bounds on the map's worst camera cell. It reads only the launched run's record or events and names that run. A killed run's summary comes from its events and is marked partial. It is a mode of `tools/playback_trace_reduce.py`, since `camera-path-playback` set one reducer for playback records. It needs no trace. Python, stdlib only, with its unittest in preflight.
- **Memory is a diagnostic surface, with one exception.** The ledger records in every build, like `LightmapStreamingLiveDiagnostics` (§6.4). Every memory reader sits behind `capture`, `observe-live` or `dev-tools`, and this brief adds no feature. The playback series, its memory window event and the dev panel's memory block ride `dev-tools`, so SDK bundles carry them and modders read their own maps against 2 GB. The exception is the streaming window events and their log lines, which compile into every build. This brief adds no other memory figure to player builds.
- **The spike does not land.** Its env vars, frame-loop hook and CSV are discarded, and the `live_diagnostics` gate widening becomes unnecessary once the ledger exists.
- **Durable capture at promotion:** `rendering_pipeline.md` §12 gains a memory accounting subsection and §7.8's meter paragraph points at it. `networking.md` names the new live-only section. `development_guide.md` §3.5 lists both approved exceptions: the test allocator and the Metal read. `index.md` gains a router row.
- **Non-goals:**
  - The SH pool fix and any allocator or growth-policy change: this brief makes the question answerable and does not depend on the answer.
  - The player-facing memory tier and VRAM auto-detection: `large-map-spatial-residency.md` owns both.
  - CI memory gates: machine state moves these numbers.
  - Draw counts: the same `large-map` line asks for them, but they are not memory.
  - Memory events outside playback: play shapes need the live section or the dev panel, and a second cadence is not owed.
  - Offscreen runs: `E20--scripted-run-capture`'s streamed continuous mode could host one later; nothing of it has landed.

## Acceptance
### Automated
**Ledger coverage (GPU rows gated by `POSTRETRO_REQUIRE_GPU`):**
- [ ] A buffer and a texture created with no owning family appear in `unclaimed` at their full size.
- [ ] Texture bytes count mip levels, array layers and block compression, on fixtures of each.
- [ ] A dropped resource stays in the ledger while submitted work that uses it is pending, and leaves once that work completes. Live bytes return to their earlier value (pin M9).
- [ ] Pool growth shows active and retiring generations apart, and retiring returns to zero after release.
- [ ] Creations on the upload thread and the main thread land in one ledger, and per-thread creation counts stay as they are today.
- [ ] A direct query-set creation outside the chokepoint fails the gate.
- [ ] A surface resize moves the swapchain row by the bytes its extent, format and stated image count give.
- [ ] An offscreen capture, which has no surface, reports the swapchain row as absent with its reason, never bytes derived from the renderer's retained surface configuration.
- [ ] A query set created through the chokepoint appears as a ledger row with its bytes, or by name in `unattributed`'s description.
- [ ] Upload scratch, streaming buffers and level data each report a host row at the bytes they hold reserved. Growing upload scratch moves its row by the added reserve, and the row keeps it while the scratch holds it.
- [ ] A snapshot taken mid-load, after the upload thread created a level's resources and before the main thread installed them, shows each of them in its family at its size, and none in `unclaimed` (pin M10).
- [ ] After a level unloads, its rows leave the ledger once their GPU work completes, a retiring generation included, and the level loaded next never reads them as its own (pin M11).
- [ ] Each named gap outside the chokepoint appears either as a derived row with its bytes, or by name in `unattributed`'s description. None is silently absent.

**Same-unit slack (red on today's meters):**
- [ ] A dense SH pool with known live slots reports live bytes as slots times the full physical slot, compose outputs included.
- [ ] Dense and sparse rows sum to the pool's active capacity.
- [ ] On every pool row, live never exceeds high-water and high-water never exceeds active capacity, during a growth too. A growth's retiring bytes show in the window's peak, not in the pool row.
- [ ] Mandatory bytes equal the physical bytes of the current mandatory set, on an SH and a lightmap fixture.
- [ ] A lightmap pool reports slot-aligned live bytes, and its spare layer on its own line.
- [ ] On an SH pool's dense slots, and on each sparse pool's entries and tiles, free bytes count the room past the last live range as one tail run. An alloc and release sequence that leaves holes reports a largest free run below total free bytes, and a free-range count equal to the holes plus any tail run. A compact sequence reports them equal, with at most one free range.
- [ ] A lightmap pool reports its free whole layers, never counting the spare, and its band headroom, in bytes. A growth that adds an empty layer raises free whole layers by that layer's bytes, and band headroom by those bytes less any room reserved in it.
- [ ] No report field or reducer output is a ratio with a source-payload figure on either side. A scan of field names.

**Honest absence:**
- [ ] Every total carries a source and a scope.
- [ ] With no independent total, `unattributed` reports unavailable with a reason, never zero.
- [ ] With an independent total, ledger plus `unattributed` equals it. A negative difference is reported as negative, not clamped.
- [ ] On Metal, a build without `dev-tools` reports the independent total unavailable, naming the feature.

**Readers agree:**
- [ ] One snapshot holding an unclaimed buffer, read through the capture block, the live section, the dev panel's data, the playback record and its memory window event, gives equal rows, the unclaimed row included.
- [ ] A capture's memory block names static pose, and names sync-proof streaming only on a level whose SH streams.
- [ ] The live section reports `not-requested` until asked, reads without consuming, and a batch runspec requesting it is rejected by name.

**Playback series:**
- [ ] A completed playback run emits one memory window event per window, each with a timestamp. That includes a final partial window, and no partial when the run ends on a window's last row. Its record carries the same snapshots.
- [ ] Every ending (completion, abort, stall, and the engine window closed or quit mid-route) writes its final memory window event while the level is still installed, before the record and the run's end event, and reads its snapshot before the end-of-run GPU wait (pin M8).
- [ ] The record states that the pawn was held at spawn with no gameplay input. A run whose followed pawn changed life state or teleported names that change.
- [ ] A killed run whose pawn changed life state or teleported names that change in its partial summary.
- [ ] A pool growth whose old generation retires inside one window shows its active-plus-retiring bytes in that window's peak, in the ledger total and in the pool's own family (pin M4).
- [ ] With the dev panel's memory block open and the live section read every frame, a pool growth whose old generation retires inside one window still shows its active-plus-retiring bytes in that window's peak (pin M12).
- [ ] The first memory window's peak counts from the run's first record row. A peak reached during load or Settling is reported apart and named, never as a route peak (pin M13).
- [ ] A frame that closes no window builds no snapshot, and allocates nothing for memory beyond the ledger entries of resources it creates. With playback off and no reader asking, no snapshot is built.
- [ ] A run killed during its record write leaves no partial file at the record path, and a prior record at that path stays untouched.
- [ ] A run is killed mid-route. A complete record from an earlier run sits at the same path, and that run's events come earlier in the same telemetry file. The summary comes from the killed run's memory window events alone, is marked partial, and names the run it read (pin M1).
- [ ] A run killed between window closes keeps its last memory window event in the sink. The summary names the time from that event to the kill, and covers that span only with the verb's own samples, labelled as such (pin M2).
- [ ] A killed run whose telemetry holds no memory window event gives a reducer error naming that, never an empty or zero summary (pin M3).
- [ ] A stalled or aborted run's record is marked aborted, and the reducer refuses it, naming the reason.
- [ ] A sampler that sleeps longer than its cadence delays no frame and shifts no snapshot timestamp. It thins only its own series: every other series keeps each point.
- [ ] A host total sampled farther from a snapshot than its sampler's cadence leaves that snapshot's host `unattributed` unavailable, naming the gap. It is never paired with a distant sample (pin M6).
- [ ] Given no route, the verb generates one for the map and the summary names it. Given a route, the verb uses it unchanged.
- [ ] Two launches of the verb with the same arguments write two records at two paths. The second leaves the first's record in place, and each summary names its own run.
- [ ] On an engine that has never launched, the verb stops naming the first-launch accessibility panel, before launch where it can tell, and otherwise as the run's failure cause rather than a bare stall.
- [ ] Every host total names the engine's build profile, a killed run's partial summary included, and a summary from a debug engine says its host figures are not a release engine's.
- [ ] The verb names a missing content prerequisite, a missing engine or reducer, or a failed machine-state check, and stops before launch. Off macOS, machine-state checks report unavailable and the run proceeds.

**Streaming telemetry:**
- [ ] On one frame, including a frame that grew a pool, the SH and lightmap window events give capacity, live and high-water equal to the ledger's pool rows read after that frame's drains (pin M7).
- [ ] Neither window event nor its log line pairs a source-byte figure with a physical-byte figure as part of a whole. Source-byte fields carry their unit in their name.

**Reducer (synthetic fixtures, preflight-run unittest):**
- [ ] A fixture record and sample series yield the expected p50 and peak per family, per-pool slack and unattributed bytes, with no trace given.
- [ ] A record from another schema version is an error.
- [ ] A total over 2 GB is reported and is not a failure.
- [ ] The summary states that route peaks are lower bounds on the worst camera cell.
- [ ] The reducer reports memory windows that hold no route row, and windows after a mid-run change, apart from the route's p50 and peak (pin M5).

**Gating:**
- [ ] A build with no diagnostic feature still records the ledger.
- [ ] No new feature exists. This brief adds no memory figure to a player engine beyond the streaming window events' pool rows, and a player engine emits no memory window event.
- [ ] The Metal read is the only new `unsafe`, and compiles only in a macOS `dev-tools` build.
- [ ] No counting allocator is installed outside test builds. A grep gate.
- [ ] No memory-tool env var has effect in a build without its feature, beyond one warning that names it.
- [ ] The spike's frame-loop hook and env vars are absent from the tree.

### Manual
- [ ] **Unattended answer, Mac.** Run the verb on `stress-warren-hallway-inspection`, then give a fresh agent only the summary. It names the top families and each pool's slack, and they match the raw series.
- [ ] **Reconciliation, Mac.** Record ledger total, the Metal device total, `unattributed` and the `ioreg` series over the same run. Unattributed above 5% of the total becomes a named finding in the plan of record. This is measure-and-report, not a gate.
- [ ] **Static versus sustained.** On the same map, the report shows the capture block and playback peak disagreeing, and a reader can tell why from their stamps.
- [ ] **Windows.** Repeat on the GTX 16-series floor on each backend that runs: allocator totals present, reserved minus allocated reported, per-platform section recorded.
- [ ] **SDK bundle.** Following `docs/camera-routes.md` from a bundle alone, the verb runs on a project's map and writes the summary.
- [ ] **Dev panel, visual.** The Performance tab's memory block shows ledger families and pool slack, and tracks a playback run.

## Path
Non-binding.
- **Ledger store.** Today's level-scoped reports become families of the ledger. Shape: `GpuCreate` records label, family and bytes on creation, and a tracked handle reports the free. `wgpu::Device` has nowhere to hold state, so the store is process-wide or the trait moves to a wrapper. Rival: owner-declared rows only, which skip the type churn across the renderer but lose coverage by construction.
- **Liveness is the riskiest assumption.** No free hook exists, the renderer calls no `.destroy()`, and a texture view or bind group can outlive its handle. A handle-drop ledger may read low, which reconciliation will show.
- **Ledger seams.** `ResidencyAllocation`, `texture_row`, `allocation_total_bytes`; `ShAllocationLedger` and its host rows; `LightmapResidencyReport`, `ReflectionProbeResidencyReport`; `level_resource_set.rs` storage; `MeasurementReport`, `stage_measurement_report`; the `cpu_timing` live-only section; `draw_performance_tab`, which today shows lightmap rows only.
- **Pool seams.** `FirstFitRanges` (its `capacity` is the address high-water, and `free` gives free runs) in `dense_slots` and `SparsePool`; `ShResidencySnapshot` already counts live dense slots; `sh_dense_slot_bytes` prices a physical slot; `ShPoolBound`; `LightmapResidencyBytes`, `BlockFacts.texels`, band headroom.
- **Pairing.** The reducer merges the verb's samples with snapshots by timestamp.
- **Playback seams.** `PlaybackWindows::close`, `PlaybackRecord::write` (a direct write today), `RecordHeader`. Verb precedents: `crates/tool` `generate-camera-route`, `run`'s engine lookup beside the executable, `measurements/*/run.py`, `camera-path-playback/mac-checkpoint.md`, §12 Machine-state confounders. `alloc_probe` is the `// SAFETY:` precedent; its header's "the one approved exception" goes stale with the Metal read.
- **Telemetry seams.** `ShGauges` and `LightmapGauges` in `session/streaming_window_events.rs`, the `[ShStreaming]` line in `session/sh_streaming_diagnostics.rs`, and the fixture `crates/telemetry/tests/fixtures/two_run_sample.jsonl`. Renamed fields break readers; fix every one in the change.
- **Strongest rival host.** A scripted run in streamed continuous mode: offscreen and unattended on a locked machine, but tick-locked.
- **Consumers to shape for.** `E25--map-transitions` wants peak resident bytes with two levels, so rows carry a lifetime: device, level set or retiring. The roadmap's sparse direct SH copies proves its saving on this ledger, so the composed direct pair reports per texture, and two runs of one route compare. Host rows may later come from crates that cannot depend on the renderer: keep the row model free of renderer types, as CPU stage timing does.
- **First slice.** The ledger on one level install, read through capture, reconciled on Mac against the Metal device total and on Windows against the allocator report. It falsifies coverage, liveness and the Metal read before any playback work.
- **Files past ~800 lines this extends:** `capture/report.rs`, `capture/driver.rs`, `debug_ui/mod.rs`, `tools/playback_trace_reduce.py`. Split first.

## Open questions
- Ledger liveness mechanism, after the first slice — **delegated**: the executor decides and reports it at the plan stop
- Family names, schema and field names, env var and flag names, the verb's name and sampler cadence — **delegated**: the executor decides and reports in the plan of record
- Which backend `Backends::PRIMARY` selects on the Windows machine — **delegated**: the executor records it in the Windows section
