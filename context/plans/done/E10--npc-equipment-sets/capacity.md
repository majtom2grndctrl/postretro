# E10 capacity measurement — 2026-12-16

Non-gating A108, passed opt-in test `npc_equipment_capacity_256_enemies_reports_paired_ai_cost_and_snapshot_bytes`. Default dev profile/dev-tools with the current netcode+scripting-core coordinated test build; incremental disabled. Intel Core i9-9980HK 2.40GHz, MacBookPro16,1,8physical/16logical CPUs; macOS26.7.3 (25G342). One test thread and RAYON_NUM_THREADS=1; no concurrent Cargo job or bake during measurement.

The actual fixed-tick scheduler/AI callback visits256always-active friendly-target NPCs:128on a two-weapon set,128on a one-weapon set. Baseline uses the same descriptors, authored identities/seeds and graph with equipment blocks removed; the graph names one wieldable rifle and no graph Wield. Requests alternate pistol/rifle for the two-weapon cohort every120ticks, outside the timed AI callback on both sides. Each run is1200ticks at60Hz;2warmup runs then7reported runs, alternating paired run order. Median is the median of per-run mean AI ns/tick. No threshold or tuning loop was introduced.

| Metric | Baseline | Equipment |
|---|---:|---:|
| Median AI ns/tick | 1,457,160 | 1,477,003 |
| Accepted switches/run | 0 | 1,280 |
| Normal missing-pistol warning/skips/run | 640 | 0 |
| Mean bytes/individual two-weapon-cohort record | 98.00–98.01 | 122.00–122.01 |
| Mean bytes/individual one-weapon-cohort record | 100.00–100.01 | 117.00–117.01 |
| Logical full256-record snapshot bytes | 16,230 | 20,924 |
| Actual join carriers | 2 | 2 |
| Total encoded bytes across actual join carriers | 16,302 | 21,003–21,004 |

AI delta is19,843ns/tick, about1.36% for this idle/switching fixture. This does not measure rendered frames or active combat and certifies no performance ceiling. Complete paired test elapsed43.15s. Controls assert256NPCs,1200AI callback samples/run, exact accepted switches/skips, and no combat shots.

The production JOIN_BASELINE_BUDGET_BYTES is16KiB; an initial carrier admitted166records in the pilot. The fixture now ACKs actual carriers and gathers each NPC's first/full record without changing that budget. Logical full-state bytes encode those256records together; actual join-train bytes separately include the real carrier headers. Production HashSet-based ID assignment gives tiny packed-record/carrier byte variation, reported as ranges rather than assumed identical. Both configurations keep the full256-NPC AI workload. Per-record figures use the actual bitcode wire encoder.

Reproduce by compiling the netcode library tests, then running the ignored named test alone with RAYON_NUM_THREADS=1 and --test-threads=1 --nocapture. The Cargo form is `CARGO_INCREMENTAL=0 RAYON_NUM_THREADS=1 cargo test --offline -p postretro-netcode --features dev-tools --lib npc_equipment_capacity_256_enemies -- --ignored --test-threads=1 --nocapture`. Keep the standard dev profile; record new measurements after any relevant production change. The /private/tmp logs are reproducible and contain no unique continuation state.
