# E20--memory-visibility — plan of record

mode: resumable
status: approved
read at: 47d633ffe

Source re-read at 47d633ffe against every symbol the Decisions and Path cite. No crate, tool or doc changed between the brief's read commit 9e6449da0 and 47d633ffe. Every cited symbol exists. No Decision premise is false. The Path needs the corrections below.

## Corrections
- **End-of-run order (pin M8).** `end_playback_run` (`playback/lifecycle.rs:324`) runs `playback_finish_gpu` (the up-to-2 s end-of-run GPU wait), then `windows.finish` (final partial window), then `record.write`. A snapshot built inside `PlaybackWindows::close` would read after the GPU wait. Planning around it by building the final memory snapshot before `playback_finish_gpu` and emitting it from `windows.finish`, so the read precedes the wait and the event still precedes the record write and `run_end`. Every ending already funnels through `end_playback_run` with the level installed: level-request aborts run before `unload_level*` (`startup/lifecycle_boot_state.rs:304,321`), and window close or quit runs before `exit_saves_and_teardown` drops the renderer (`main.rs:2329-2335`). The stall path fires from `about_to_wait`, outside a frame, in any boot state. With no level installed it has no snapshot to take, which is pin M3's case.
- **`not-requested` in observe-live.** In `cpu_timing`, `not-requested` means the env gate is off. A section the dump spec does not ask for is absent from the document (`observe_live/ingress.rs:176`). The memory ledger has no env gate. Planning around it by keeping the memory section present in every live document and reporting `not-requested` until the spec sets `dump.memory`, as the Acceptance row states. This departs from `cpu_timing`'s precedent.
- **Record gaps.** The record does not state that the pawn was held at spawn. Input suspension exists only as behaviour (`captures_gameplay`, `playback/mod.rs:207`). The record also carries no telemetry run id. Planning around it by adding `pawn_hold` and `telemetry_run` to `RecordHeader` and bumping the record schema to v2. Life-state and teleport changes already reach the record (`LifeWatch`, `record.push_life_state`) but never reach telemetry; the memory window event carries them.
- **Reducer gaps.** `tools/playback_trace_reduce.py` requires `--trace-dir` and errors without the Metal exports. It does not check the schema version and does not refuse aborted records (`validate_record`, :541). Planning around it with a memory mode that takes no trace, checks the schema and refuses an aborted record by name. The memory mode lives in its own module after the split.
- **Sparse entry unit.** Confirmed: logical occupancy charges 16 B per sparse entry (`sh_streaming.rs:395`), against 8 B physical (`SH_SPARSE_ENTRY_BYTES`). Physical pool rows use the GPU buffers' own per-entry bytes.
- **No SH high-water.** `replacement_peak_bytes` is the instantaneous active plus retiring, not a high-water. `FirstFitRanges.capacity` is an address high-water that can exceed the GPU shape. Planning around it by keeping each pool's high-water in the pool state, updated as allocations land and reset only by the playback window snapshot. A row reports it clamped to active capacity.
- **Physical slot price.** The research's `direct_total` is now `direct_atlas` and `direct_handoff`, and `depth_moments` sits in active capacity but outside `sh_dense_slot_bytes`. Planning around it by pricing a live dense slot from the pool's own allocated textures (active dense bytes ÷ slot capacity), so every per-slot texture counts, compose outputs and depth moments included.
- **Sparse tail and sentinels.** The room from `FirstFitRanges.capacity` up to physical capacity is implicit, never in `free`. Planning around it by combining a free run that ends at the address high-water with that implicit room into one tail run. `SparsePool::new` reserves sentinel entries and tiles below the high-water. They count as live, labelled reserved, so free runs never include them.
- **Lightmap units.** Band headroom is in texels (`band_headroom_texels`, `pool_state.rs:191`), and no free-whole-layers function exists. Lightmap mandatory and resident bytes are decoded upload bytes, in the app crate (`LightmapResidencyBytes`). Planning around it by converting both to physical bytes from each layer's texel count and format, counting a free whole layer where `used_texels == 0` and no room is held, never the spare. Live is slot-aligned from `BlockFacts.texels`.
- **Log line text.** The SH line reads `[SH streaming] … pool {occupancy} of {capacity}` (`sh_streaming_diagnostics.rs:241`), not `[ShStreaming]`. Gauge renames break only the fixture and Rust tests: `tools/telemetry_reduce.py` reads only `delta`.
- **Liveness in wgpu 30.** No resource-freed callback exists, and there is no `PollType::WaitForSubmissionIndex`. A texture view or bind group keeps its parent alive in wgpu-core (`resource.rs:1954`). Liveness therefore rides `Queue::on_submitted_work_done` epochs (Delegated answers), and a ledger built on handle drops can read low wherever a view outlives its texture. Reconciliation measures that.
- **Texture bytes.** `theoretical_memory_footprint` covers one mip and is `unimplemented!` on some formats. `block_copy_size` returns `None` for `Depth24Plus` and combined depth-stencil. Planning around it by summing mips by hand from `block_dimensions` and `block_copy_size`, × layers × samples. The two unsized depth formats use a stated assumed size (4 B, and 4 B + 1 B stencil), and the row says it is assumed.
- **Metal read.** `wgpu::Device::as_hal::<Metal>()` (unsafe) yields a guard whose `raw_device()` is an objc2 `MTLDevice`. `currentAllocatedSize` is a safe call once `objc2-metal` 0.3 is a direct dependency. Planning around it with `objc2-metal` as a macOS-only optional dependency of the renderer, enabled by `dev-tools`. No new feature is added.
- **Host process sampling.** `crates/tool` has no `unsafe`, and FFI to `GetProcessMemoryInfo` or `proc_pid_rusage` would add some, against the Gating row. Planning around it by shelling out: `ps -o rss= -p` and `footprint` on macOS, `/proc/<pid>/status` on Linux, PowerShell `Get-Process` on Windows. Each series names its measure (RSS, footprint, working set or private bytes).
- **Verb plumbing.** The tool launches with blocking `.status()` (`run.rs:77`). The verb spawns instead, to get a pid. Bundles ship the whole `tools/` tree but no Python. The verb looks for `python3` and words the Windows Store-alias failure as `mount`'s test probe does. Before launch, first-launch detection reads `accessibility_panel_shown` from the engine's `settings.toml`, in the app's config directory. The tool gains `directories` (already a workspace dependency) for that.
- **Upload-thread creation.** `level_resource_set.rs` holds a built set and creates nothing. Level resources are created in upload jobs queued by `level_build.rs` (`queue_part`, model parts). Family claims go there.
- **Telemetry time.** The envelope's `t_ms` is monotonic since the hub started. Each memory snapshot carries its own wall-clock epoch milliseconds, which the reducer pairs with OS samples.
- **Upload scratch.** The lightmap stream's `upload_scratch` is kept with no cap (`execute.rs:173`), which fits the spike's 689 MiB capture reading. The SH stream's scratch is kept only up to 16 MiB. Out of scope (Non-goals); the host row will show it.
- **Stale runbook names.** `done/camera-path-playback/mac-checkpoint.md` says `postretro-tool` and `target/profiling/postretro`. The package is `postretro-cli` (binary `postretro`) and the engine binary is `postretro-engine`. New docs use the current names. The done plan is left as written.
- **Device identity (found in task 1).** `wgpu::Device` compares and hashes by its wgpu-core `DeviceId`, and each instance numbers its devices from zero, so devices from separate instances compare equal. A registry keyed on `wgpu::Device` shared rows across GPU tests. The ledger rides a `GpuDevice` wrapper (`render/gpu_device.rs`) that derefs to `wgpu::Device` and carries the `Arc<Ledger>`; `GpuCreate` is implemented on it. The churn was about 412 signatures across about 160 files, not about 210 fields.
- **Drop before submit (found in task 1).** A resource that an upload job drops after recording but before submitting could leave the ledger at a main-thread epoch close that came first. `Ledger::recording()` returns a guard that `run_job` holds until its flush submits. Drops on that thread park while it is held and are stamped at its release. Main-thread paths record and submit within one function before `complete_frame` closes the epoch, so they need no guard.
- **Old residency byte helper.** `residency::texture_bytes` counted one mip and panicked on `Depth24Plus`. It is replaced by `texture_bytes::texture_resource_bytes`, the whole-resource math.
- **Host rows are process-wide (found in task 2).** Host memory belongs to the process, not a device, and some owners never see the renderer. `HostRow::new` registers the row weakly in one process-wide list (`memory/src/host.rs`). `host_readings()` reads every live row at snapshot time, so no owner attaches and no reading is stale. GPU rows stay per device. Rows: SH ready payloads, SH payloads in flight, lightmap pairs in hand, level data (world arrays by capacity), and the lightmap and SH upload scratch. Each reports reserved bytes. Tests that assert on host rows find their own row, because parallel tests share the list.
- **Family placement (found in task 2).** `lights` is a family of its own (light buffers, promoted state, lighting bind group). Glossy floor and overlay targets sit in `scene_targets`: a source-text test forbids the word "probe" in `glossy_floor/targets.rs`. Planar layer and mirror targets sit in `fluid`. Models offered to the shared cache and the shared shadow tier read lifetime `device`. On every loaded level the GPU tests draw, `unclaimed` holds 0 B.
- **Carried resources.** Materials and set-lifetime model buffers carried into a new set are re-tagged to it. Carried sprite collections and model material textures still read the old set's lifetime: re-tagging them means growing `smoke.rs` (2,538 lines). Task 2b re-tags them from outside that file.
- **Dropped handles under live bindings (found in task 2).** The first reconciliation missed 159–197 MiB of renderer memory. About 20 sites dropped a tracked handle while a view or bind group kept the memory alive: animated lightmap inputs, promoted depth caches, scene and ghost depth, direct SH and billboard scatter volumes, compose buffers, the empty UI layer, model material uniforms and sprite draw params. Each now holds its tracked handle beside the binding. GPU gate `renderer_allocations_all_have_ledger_rows` matches the allocator report to ledger rows by label and count on DX12 and Vulkan, with a named allowlist for wgpu internals, DX12 sampler index buffers, glyphon and egui. The gate catches only the paths it loads. Nothing yet stops a `create_view` through the deref followed by a drop; a tracked view type plus a `create_view` ban is the structural fix, raised for review.
- **SH pool facts (found in task 3).** `depth_moments` sits in fixed metadata, not in SH active capacity. Active capacity includes id 57's mover channel tables, so they are a pool of their own (`ShMoverTables`), and the SH rows sum to `active_capacity_bytes` exactly. The renderer keeps no SH mandatory set: readers pass `ShStreamingSession::mandatory_targets()` through `MemoryReads`, and without it SH mandatory is unavailable with a reason, never 0. The 16 B charge stays as the named logical figure `LOGICAL_SPARSE_ENTRY_BYTES` (the source chunk record) and appears in no physical row. High-water is an atomic `fetch_max`; `HighWaterRead::TakeWindow` resets the window baseline and `Peek` moves nothing.
- **Streaming gauges (found in task 4).** Window events close at most every 5 s, and read pool rows through a closure only at close. SH uses `Renderer::sh_pool_rows`, priced by the controller's mandatory set; lightmap uses `Renderer::lightmap_pool_rows`. Both read with `Peek`. The old `now` pool gauges become one `pools` list, `null` on a partial window, which closes with no renderer. Source fields name their kind (`decoded`, `read`, `physical`). The renames carry no envelope version bump: `development_guide.md` §Typed events covers added kinds and fields, not renames. No reader in the repo reads the renamed fields; an outside reader of the old `now` fields would break.
- **Large files.** `capture/report.rs` (1,627 lines), `capture/driver.rs` (1,578), `debug_ui/mod.rs` (1,521) and `tools/playback_trace_reduce.py` (1,505) each split along a responsibility seam before this brief adds to them. Each split is its own commit with no behaviour change.

## Delegated answers
- **Ledger liveness** — tracked handles plus work-done epochs. `GpuCreate` returns `GpuBuffer` and `GpuTexture` newtypes, which deref to the `wgpu` handle and hold an `Arc` ledger entry. Clones share the entry. When the last clone drops, the entry moves to pending-free, stamped with the ledger's current epoch. After each frame submit, the main thread advances the epoch and registers `on_submitted_work_done`, whose callback completes every pending entry dropped before that epoch. Upload-thread drops are covered too: the callback fires only after all earlier submissions complete, from any thread. It reads conservatively: a dropped resource leaves at the first completion after its drop, never before. A view or bind group that outlives its texture is not seen. The first slice measures that against the independent totals. Rival rejected: owner-declared rows lose coverage by construction. Cost: a mechanical change inside the renderer, larger than first estimated (Corrections: device identity). Built as `Tracked<R>` with `GpuBuffer`, `GpuTexture` and `GpuQuerySet` aliases (`render/gpu_tracked.rs`); the renderer's older material struct `GpuTexture` is renamed `GpuMaterial`. Query sets are ledger rows (count × 8 B, family `query_sets`, lifetime `device`) and are not counted in `GpuCreationCounts`. A frame with nothing released registers no callback and allocates nothing.
- **Ledger home** — a new leaf crate `postretro-memory` holds the row model (families, lifetimes, pool rows, totals, source and scope) and the store. It names no renderer or `wgpu` type, so host rows can come from crates that cannot depend on the renderer. The renderer owns one `Arc<Ledger>` per device, carried on `GpuDevice`, so parallel tests on separate devices never share rows.
- **Family claim** — scoped claims. A subsystem's construction entry point opens a family scope, a thread-local guard, and every resource created inside it takes that family and lifetime. Upload jobs carry their family into the job, so creation on the upload thread is claimed from creation (pin M10). Unscoped creation reads in `unclaimed`. A pool's retiring generation re-tags its entries' lifetime to `retiring` when it moves into `Retiring*`.
- **Families** — `world_geometry`, `materials`, `lightmap`, `sh`, `reflection_probes`, `shadows`, `scene_targets`, `fog`, `fluid`, `models`, `particles`, `ui`, `debug`, `frame_uniforms`, `staging`, `query_sets`, `swapchain` (derived), `unclaimed`. Lifetimes: `device`, `level_set(<generation>)`, `retiring`. The first slice may merge or split families once real rows appear; the plan updates this list when it does.
- **Names** — the memory section in the capture report is `memory`. The live section is requested by `dump.memory`. The telemetry event is `playback_memory_window`. The record schema becomes `postretro.camera_route_playback.v2`, and the summary is `postretro.memory_summary.v1`. The verb is `postretro measure-memory <map.prl> [--route <poses>] [--out <dir>] [--sample-every <s>] [--install-root <dir>]`. The reducer mode is `playback_trace_reduce.py memory --record <path> --events <telemetry.jsonl> --run <id> [--samples <path>]`. No new env var is added.
- **Sampler cadence** — 1 s for the process total, and 2 s for `ioreg` on macOS (its query costs more). A snapshot pairs with a sample at most one cadence away (pin M6).
- **Swapchain image count** — `desired_maximum_frame_latency + 1`, stated as assumed on the row.
- **Windows backend** — recorded in the Windows section of the trial results once the first slice runs here.

## AC-to-proof

Test names are working names; each task records the final name in its row.

| AC | Proof | Status |
|---|---|---|
| **Ledger coverage** | | |
| Unowned buffer and texture in `unclaimed` at full size | `ledger_unclaimed_rows_hold_unscoped_buffer_and_texture` (GPU) | achievable as stated |
| Texture bytes: mips, layers, block compression | `texture_bytes_count_mips_layers_and_bc_blocks` (pure, fixtures per case) | achievable as stated |
| Dropped resource held until submitted work completes (M9) | `ledger_holds_dropped_resource_until_work_done` (GPU) | achievable as stated |
| Pool growth: active and retiring apart, retiring to zero | `sh_pool_growth_reports_active_and_retiring_generations` (GPU) | achievable as stated |
| Upload and main thread in one ledger; per-thread counts unchanged | `ledger_merges_upload_and_main_thread_creations` (GPU), existing count tests | achievable as stated |
| Direct query-set creation fails the gate | `gpu_create_gate` fixture for `create_query_set` | achievable as stated |
| Surface resize moves the swapchain row | `swapchain_row_tracks_configured_extent` (pure, from config) | achievable as stated |
| Offscreen capture: swapchain absent with reason | `offscreen_capture_reports_swapchain_absent` (capture, GPU) | achievable as stated |
| Chokepoint query set as a row with bytes | `ledger_rows_hold_query_sets` (GPU) | achievable as stated |
| Host rows: upload scratch, streaming buffers, level data | `host_rows_track_reserved_scratch_growth` and per-owner row tests | achievable as stated |
| Mid-load snapshot claims upload-thread resources (M10) | `mid_load_snapshot_claims_upload_thread_resources` (GPU, handshake-ordered) | achievable as stated |
| Unloaded level's rows leave after GPU completion (M11) | `unloaded_level_rows_leave_after_completion` (GPU) | achievable as stated |
| Each named gap is a derived row or named in `unattributed` | `named_gaps_are_rows_or_named` | achievable as stated |
| **Same-unit slack** | | |
| Dense SH live = slots × full physical slot | `sh_dense_live_bytes_price_full_physical_slot` | achievable as stated |
| Dense + sparse sum to active capacity | `sh_pool_rows_sum_to_active_capacity` | achievable as stated |
| live ≤ high-water ≤ active capacity, growth included | proptest `pool_rows_order_live_highwater_capacity` | achievable as stated |
| Mandatory = physical bytes of mandatory set, SH and lightmap | `sh_mandatory_bytes_are_physical`, `lightmap_mandatory_bytes_are_physical` | achievable as stated |
| Lightmap live slot-aligned; spare on its own line | `lightmap_live_bytes_slot_aligned_spare_apart` | achievable as stated |
| SH free runs: holes, tail, compact sequence | `first_fit_free_runs_count_holes_and_tail` (pure, dense and sparse) | achievable as stated |
| Lightmap free whole layers and band headroom in bytes | `lightmap_free_layers_and_headroom_bytes_after_growth` | achievable as stated |
| No ratio against a source-payload figure | `no_report_field_pairs_source_and_physical` (field-name scan, Rust and reducer) | achievable as stated |
| **Honest absence** | | |
| Every total has source and scope | `every_total_names_source_and_scope` | achievable as stated |
| No independent total → `unattributed` unavailable | `unattributed_unavailable_without_independent_total` | achievable as stated |
| Ledger + `unattributed` = independent total, negative kept | `unattributed_is_signed_difference` (pure) | achievable as stated |
| Metal without `dev-tools` names the feature | `metal_total_unavailable_names_dev_tools` (pure, backend input faked) | achievable as stated |
| **Readers agree** | | |
| One snapshot equal across all five readers, unclaimed included | `readers_render_one_snapshot_identically` | achievable as stated |
| Capture block: static pose; sync-proof only where SH streams | `capture_memory_block_stamps` (capture) | achievable as stated |
| Live: `not-requested`, non-consuming, batch rejected | `live_memory_section_states`, runspec `LiveOnlySection` test | achievable as stated (Corrections: departs from `cpu_timing`) |
| **Playback series** | | |
| One event per window, timestamped, final partial rule; record matches | `memory_windows_track_record_windows` | achievable as stated |
| Every ending: final event before record and end, read before GPU wait (M8) | `end_playback_run_reads_memory_before_gpu_wait`, source-order test | achievable as stated |
| Record states the hold; names life-state change or teleport | `record_states_pawn_hold_and_life_changes` | achievable as stated |
| Killed run's partial summary names the change | reducer `partial_summary_names_life_change` | achievable as stated |
| Growth retired inside a window shows in its peak (M4) | `window_peak_holds_retired_growth` | achievable as stated |
| Dev panel and live reads move no baseline (M12) | `other_readers_leave_window_baseline` | achievable as stated |
| First window from first row; load and Settling peak apart (M13) | `first_window_peak_starts_at_first_row` | achievable as stated |
| No snapshot or allocation off-window; none with playback off | `alloc_probe` test `non_closing_frame_allocates_no_memory_snapshot` | achievable as stated |
| Kill during record write: no partial, prior untouched | `record_write_is_staged_rename` (kill simulated between stage and rename) | achievable as stated |
| Killed run: partial summary from its own events (M1) | reducer `killed_run_reads_own_events_only` | achievable as stated |
| Kill between window closes: gap named, verb samples only (M2) | reducer `kill_gap_covered_by_verb_samples` | achievable as stated |
| No memory event → reducer error (M3) | reducer `no_memory_events_is_error` | achievable as stated |
| Stalled or aborted record refused by reason | reducer `aborted_record_refused_by_reason` | achievable as stated |
| Slow sampler thins only its own series | verb `slow_sampler_thins_own_series` (fake sampler, handshake) | achievable as stated |
| Distant host sample → host `unattributed` unavailable (M6) | reducer `distant_host_sample_leaves_unattributed_unavailable` | achievable as stated |
| No route → generated and named; given route used unchanged | verb `route_generated_when_absent`, `given_route_passed_unchanged` | achievable as stated |
| Two launches → two record paths | verb `launches_get_fresh_record_paths` | achievable as stated |
| Never-launched engine: verb names the accessibility panel | verb `first_launch_panel_named_before_launch` | achievable as stated |
| Host totals name build profile; debug says so | reducer `host_totals_name_build_profile` | achievable as stated |
| Missing prerequisite, engine, reducer or machine state stops pre-launch | verb precheck tests; off-macOS unavailable test | achievable as stated |
| **Streaming telemetry** | | |
| Window events equal ledger pool rows after drains (M7) | `streaming_events_match_pool_rows_after_drain` | achievable as stated |
| No source/physical pairing; source fields carry unit | `streaming_gauge_fields_name_units`, fixture update | achievable as stated |
| **Reducer** | | |
| Fixture → p50, peak, slack, unattributed, no trace | `test_memory_summary_from_fixture` | achievable as stated |
| Other schema version is an error | `test_memory_rejects_schema_version` | achievable as stated |
| Over 2 GB reported, not a failure | `test_memory_over_target_is_reported` | achievable as stated |
| States route peaks are lower bounds | `test_memory_states_lower_bound` | achievable as stated |
| Windows with no route row and after a change reported apart (M5) | `test_memory_hold_and_marked_windows_apart` | achievable as stated |
| **Gating** | | |
| No diagnostic feature still records the ledger | `cargo test -p postretro-renderer` without features, ledger test | achievable as stated |
| No new feature; player engine has only streaming pool rows; no memory event | `Cargo.toml` feature diff in review; `player_build_emits_no_memory_window` | achievable as stated |
| Metal read is the only new `unsafe`, macOS `dev-tools` only | grep gate `new_unsafe_is_metal_read_only` | achievable as stated |
| No counting allocator outside tests | grep gate `counting_allocator_test_only` | achievable as stated |
| No memory env var effective without its feature | none added; recorded as vacuous in the results | achievable as stated |
| Spike hook and env vars absent | grep gate for the spike's env var names | achievable as stated |
| **Manual** | | |
| Unattended answer, Mac | owner via Mac remote agent | manual |
| Reconciliation, Mac (measure-and-report) | owner via Mac remote agent; figure, not gate | manual |
| Static versus sustained | owner or Mac agent | manual |
| Windows, GTX 16-series, each backend | this machine, executor runs it | manual |
| SDK bundle from `docs/camera-routes.md` alone | `sdk-dist` bundle on this machine | manual |
| Dev panel visual | owner, in-engine | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Ledger slice.** `postretro-memory` crate (rows, store, totals, source and scope). Tracked `GpuBuffer`/`GpuTexture`, texture byte math, work-done epochs, `unclaimed`. Query sets join `GpuCreate` and the gate. Proves coverage and liveness first: M9 test and the unclaimed test before any family work | integrating executor; field-type churn delegated to one sequential worker | — | done. `postretro-memory` 20 pass; renderer GPU-required 1583 pass (only `smooth_specular_matches_the_frozen_pre_change_function` fails, already failing on Windows at main per `done/area-lights/plan.md`). New: `ledger_holds_dropped_resource_until_work_done`, `ledger_unclaimed_rows_hold_unscoped_buffer_and_texture`, `ledger_rows_hold_query_sets`, `ledger_merges_upload_and_main_thread_creations`, `ledger_rows_stay_with_their_device`, `upload_drop_before_submit_held_until_work_done`, `completed_frame_with_nothing_released_allocates_nothing_for_the_ledger`, `texture_bytes_count_mips_layers_and_bc_blocks`, `chokepoint_gate_reports_direct_query_set_creation`. Workspace check and clippy clean |
| 2 | **Families, gaps, totals.** Family scopes across renderer subsystems and upload jobs (M10, M11). Swapchain derived row, named gaps. Host rows (upload scratch, staging, level data). Independent totals: allocator report; Metal read under macOS `dev-tools`. Split `capture/report.rs` and `capture/driver.rs`, then add the capture `memory` block. **Windows reconciliation on this machine**; Mac checkpoint pushed for the remote agent | integrating executor | 1 | done. 2a: families, M10, M11, retiring, swapchain, gaps, host rows, totals, Metal read (not compiled here; Mac check owed). 2b: capture splits (1c69b57de, 4119e1826), capture `memory` block (`capture_memory_block_stamps`, `offscreen_capture_reports_swapchain_absent`), carried re-tags, dropped-handle fixes, allocator gate. Renderer full GPU-required 1597 pass (only `smooth_specular` pre-existing); engine capture 201 pass; clippy clean |
| 3 | **Pool rows.** SH dense and sparse physical capacity, live, mandatory and high-water; free runs with tail; sparse unit fix. Lightmap slot-aligned live, spare, mandatory in physical bytes, free whole layers, band headroom in bytes. Retiring generations on the ledger | sequential worker, executor integrates | 1 | done. `sh_dense_live_bytes_price_full_physical_slot`, `sh_pool_rows_sum_to_active_capacity`, `pool_rows_order_live_highwater_capacity` (proptest), `sh_mandatory_bytes_are_physical`, `lightmap_mandatory_bytes_are_physical`, `lightmap_live_bytes_slot_aligned_spare_apart`, `first_fit_free_runs_count_holes_and_tail`, `lightmap_free_layers_and_headroom_bytes_after_growth`, `no_report_field_pairs_source_and_physical` (Rust side), pool-level `window_peak_holds_retired_growth` and `other_readers_leave_window_baseline`. Renderer full GPU-required 1608 pass (only `smooth_specular`); focused after follow-up 269 pass; clippy clean |
| 4 | **Streaming telemetry.** `ShGauges`, `LightmapGauges` and the `[SH streaming]` line read pool rows (M7); source fields renamed with units; fixture and Rust tests updated | sequential worker | 3 | done. `streaming_events_match_pool_rows_after_drain` (GPU, SH and lightmap), `streaming_gauge_fields_name_units`, `no_streaming_event_field_pairs_source_and_physical`, `telemetry_sample_streaming_windows_match_the_events`; steady window frames still allocate nothing. Engine full 3139 pass, with capture,dev-tools 3390 pass; telemetry Python 25 OK |
| 5 | **Readers.** Live `memory` section and runspec rejection. Split `debug_ui/mod.rs`, then the Performance tab memory block. One-snapshot readers-agree test | sequential worker, executor integrates | 2, 3 | |
| 6 | **Playback series.** Window snapshot with high-water since previous (M4, M12, M13). `playback_memory_window` event kind with life-state and teleport names. Record v2: memory snapshots, `pawn_hold`, `telemetry_run`. M8 reorder. Staged rename | integrating executor | 2, 3 | |
| 7 | **Reducer memory mode.** Split `playback_trace_reduce.py`. Memory mode: schema check, aborted refusal, run selection (M1), partial summaries (M2, M3), sample pairing (M6), hold and marked windows apart (M5), profile and target statements. Unittest added to preflight | sequential worker | 6 | |
| 8 | **`measure-memory` verb.** Prechecks, route generation, macOS machine-state checks, fresh record path, spawn with telemetry sink, run id read from `run_start`, OS samplers, reducer call. `docs/camera-routes.md` section, bundle-runnable | sequential worker, executor integrates | 7 | |
| 9 | **Gates and manual proofs.** `unsafe`, allocator and spike grep gates. Windows manual run per backend. SDK bundle run. Mac checkpoint branch for unattended answer, reconciliation and static-versus-sustained | integrating executor | 1–8 | |

**Windows reconciliation (task 2 checkpoint).** GTX 1660 Super, debug build, offscreen 1920×1080, sync-proof SH, MiB:

| Map / backend | Ledger | Allocated | Reserved | `unattributed` |
|---|---|---|---|---|
| campaign-test / Vulkan | 1,125.33 | 1,155.48 | 1,536 | +30.15 |
| campaign-test / DX12 | 1,125.33 | 1,165.50 | 1,664 | +40.17 |
| stress-warren-hallway-inspection / Vulkan | 1,745.29 | 1,772.98 | 2,368 | +27.69 |
| stress-warren-hallway-inspection / DX12 | 1,744.29 | 1,789.31 | 2,560 | +45.02 |

`unclaimed` and pending-free read 0 on every run. What remains is driver padding (Vulkan 25–27 MiB, DX12 34–39 MiB; DX12 places small buffers on 64 KiB boundaries) and allocator-only wgpu internals and glyphon (2.8 MiB Vulkan, 5.8 MiB DX12). On Vulkan no renderer-labelled allocation lacks a row. Before the dropped-handle fixes `unattributed` read +184 to +238 MiB. Windows backends: Vulkan and DX12 both report the allocator totals.

**Hot paths.** Creation and drop are load-time and growth-time paths, not per-frame. Per frame, the ledger adds one epoch advance and one `on_submitted_work_done` registration after the frame submit. That is a boxed callback per frame: task 1 measures it with `alloc_probe` and, if it allocates, registers only when entries are pending. A snapshot is built only at a playback window close or on a reader's request. High-water upkeep is an atomic max as allocations land.

**Checkpoints.** After task 2 the Windows reconciliation figures and the first-slice liveness reading go into this plan before task 3 starts. That is a report, not a stop, unless a Decision premise falls. The Mac figures arrive when the remote agent runs the checkpoint branch.
