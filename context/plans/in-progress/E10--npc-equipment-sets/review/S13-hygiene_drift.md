# S13 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none).

## Verdict
**approve_after_fixes.** The three added test files (1,404 lines) have no stale or wrong comments. I checked each against the live code and the production strings and constants it cites:
- The 16 KiB join budget is `JOIN_BASELINE_BUDGET_BYTES` (`crates/net/src/replication.rs:43`).
- The `HashSet` network-id walk is `ReplicableSet.registered` in `crates/netcode/src/replication.rs:48`.
- The warning text matches `crates/sim/src/sim/npc_equipment.rs:53`.
- The damage-target comment holds (`is_damage_target_eligible`, `crates/sim/src/scripting_systems/health.rs:22-36`).
- Requests alternate every 120 ticks, which gives 10 accepted switches per NPC (1,280 per run) and 5 missing-pistol skips per NPC (640 per run). These match the assertions and capacity.md.

Two 🟡 items are about the capacity test's pointers and its ignore reason. The 🟢 items are missing "why" notes and convention deviations. There are no TODOs.

## Code findings

### 🟡 Should fix

**S13-HD-01 — crates/netcode/src/npc_equipment_capacity_tests.rs:2**
- Live text: `// See context/plans/in-progress/E10--npc-equipment-sets/plan.md (CAP).`
- The header's only pointer is to an ephemeral plan.
  - plan.md:225 moves it to `done/` at landing, so the path then dies.
  - development_guide §5.2 asks for the governing context file, and `context/lib/testing_guide.md` §3 "Resource bounds" governs this test.
  - The pointer resolves today: plan.md:78 has a `**CAP:**` bullet. The repo also has precedent for plan pointers, e.g. `crates/postretro/src/startup/seam_level_change_tests.rs:5`.
- Fix: use `// See: context/lib/testing_guide.md §3 (Resource bounds)`. If the E10 pointer stays, add the testing guide too.

**S13-HD-02 — crates/netcode/src/npc_equipment_capacity_tests.rs:160 and :162**
- Live text: `#[ignore = "manual E10 paired 256-NPC capacity measurement; run alone with --nocapture"]` and `assert_eq!(std::env::var("RAYON_NUM_THREADS").as_deref(), Ok("1"));`
- Sequence: someone follows the reason, or a blanket `--ignored` pass reaches this test (testing_guide §3, "Slow / cold-bake suites", says to read ignore reasons and provide their inputs).
  - Expected: the reason names every required input.
  - Actual: the reason omits `RAYON_NUM_THREADS=1`. The assert then fails as `left: Err(NotPresent), right: Ok("1")`, with no message and no "why".
  - The command lives only in capacity.md, which sits beside the ephemeral plan.
- Fix: put the inputs in the reason, e.g. `needs RAYON_NUM_THREADS=1 and --test-threads=1 (testing_guide §3 Resource bounds); run alone with --nocapture`. Add an assert message such as "pins worker count; set RAYON_NUM_THREADS=1".

### 🟢 Nits

**S13-HD-03 — numbers with no "why"**
- Lifecycle test 1 uses 110, 113, 119 and 120. The `swaps[..] == 113` and `ready[..] == 119` assertions depend on `FullSession::new` setting `lower_ms = 50` and `raise_ms = 100` (lifecycle_tests.rs:129-130) at `DT = 1/60`.
  - The arithmetic: the wield queued after tick 110 applies at 111, which counts as the first lower tick, so the swap lands on 113. The raise starts un-advanced at 113 and ends on 119.
  - A change to those durations would silently break it with no explanation in the file.
- The death test uses `if death_tick < 3 { "pistol" } else { "rifle" }` (line 553) and `if death_tick == 3` (line 559). The 3 is the lower-end tick, with no comment.
- Capacity uses `tick % 120`, `(tick / 120) % 2`, `HALF * 10` and `HALF * 5` (lines 107, 109, 145, 146). The 10 and 5 are `TICKS / 120` and half of that, written as bare literals.
  - Changing `TICKS` leaves the assertions stale.
- `expect_shot` in the reload_combat file uses `tick % 4 == 0`. The message "identity-zero decide" is a partial explanation: 15 Hz decide cadence at 60 Hz ticks.
- Fix: one comment deriving 113/119 from the durations, and `const REQUESTS: usize = TICKS as usize / 120;` with the assertions derived from it.

**S13-HD-04 — crates/netcode/src/npc_equipment_lifecycle_tests.rs:256, 295, 323-327**
- Live signature: `fn step(&mut self, drop: bool, use_press: bool, death: Option<(EntityId, bool)>)`.
- The `bool` inside `death` means:
  - `true`: settle inside the AI callback, after `run_ai_tick_with_host` (line 295).
  - `false`: settle in the `ingest_ready_remote_hits` closure before the AI stage (lines 323-327).
- That is visible only by matching two closures to `simulate_tick_scheduled`'s parameter list (`crates/sim/src/sim/tick_start.rs:164-200`). The callers pass the bool as `after_ai` (line 552), so the intent is recoverable, but the signature does not say it.
- `drop` and `use_press` are also positional (`step(true,false,None)` versus `step(false,true,None)`).
- Fix: a doc comment on `step`, or a small `enum DeathStage { PreAi, PostAi }`.

**S13-HD-05 — crates/netcode/src/npc_equipment_lifecycle_tests.rs:31-350 and :623-628**
- The `FullSession` harness is about 320 lines and is the shared builder for the `capacity`, `reload` and `reload_combat` modules.
  - `reload` and `reload_combat` reach it through `use super::*` chains four levels deep.
  - testing_guide §4 says to move helpers into a sibling `*_test_fixtures.rs` when they exceed about 200 lines or several test modules need them.
- The file's own header describes only the lifecycle tests.
- `#[cfg(debug_assertions)] #[path = "npc_equipment_reload_tests.rs"] mod reload;` has no "why". The reason is that `ScriptRuntime::enqueue_staged_manifest_build` returns `None` in release (`crates/scripting-core/src/runtime/core.rs:152-158`), and the reload tests `.expect("debug staged lane")`.
- Fix: a one-line comment on the cfg, and the fixture-module split when convenient. A wrong comment is worse than none, so no urgency.

**S13-HD-06 — crates/netcode/src/npc_equipment_lifecycle_tests.rs:1 and crates/netcode/src/npc_equipment_reload_combat_tests.rs:1**
- Live text: `// Fixed ticks, real scheduler/lifecycle/TouchSystem, then the production wire and client composer.` and `// A mode-only projectile makes a hitscan descriptor fireable yet immediately removable.`
- Each header is one line of "what" with no governing-context pointer, which development_guide §5.2 requires.
- It matches the sibling files (`npc_equipment_tests.rs:1` and `npc_equipment_reload_tests.rs:1`, both one-liners), so this is a family-wide convention gap.
- Fix: add `// See: context/lib/entity_model.md §7c (Equipment and switching) · networking.md §Snapshot apply ordering`. Those sections exist, though they still read "decided, not yet built".

**S13-HD-07 — crates/netcode/src/npc_equipment_capacity_tests.rs:121-122**
- Live text: `// Queue/apply, warnings, mounts, schedule construction and capture are outside the timed AI span; every machine/resource tick remains in it.`
- The measured loop never captures a snapshot. It calls only `s.step(false, false, None)` and does no `s.packet()`. "Capture" appears to be left over from the pilot.
- The rest of the sentence is accurate: `start` is taken after `runs.extend(...)`, inside the callback, around `run_ai_tick_with_host` only.
- Fix: drop "and capture".

**S13-HD-08 — crates/netcode/src/npc_equipment_capacity_tests.rs:142**
- Live text: `record.message.contains("does not carry weapon `pistol`")`
- This is the exact prose of `crates/sim/src/sim/npc_equipment.rs:53`. No other test pins it.
- testing_guide §3, "Log assertions", says asserted strings should not spread beyond the criteria that need them.
- Fix: match `[Equipment]` plus `pistol`, or accept the coupling knowingly, since the test is non-gating.

## Comment drift
- None wrong now. I read every comment in the three files (capacity 1-2, 62-65, 121-122, 183-184; lifecycle 1, 180, 483-485; reload_combat 1, 233, 302, 311, 324, 337, 392, 490) and found none that is false.
- Specific comments I checked:
  - "Both sides have identical one-weapon attack graphs and authored identities... neither side has a graph wield action": true. The FullSession graph names only `rifleShot` and has no `wield` action.
  - "A perceiver with movement alone cannot be an AI damage target": true (see the Health requirement in `is_damage_target_eligible`).
  - "This variant deliberately has no attack on pistol, so block removal is legal": true. With `graph_wield: false` and `pistol_attack: false`, only the rifle is wieldable once equipment is removed.
  - "The deleted pistol is holstered during a raising switch toward rifle": true.
- No orphan TODO/FIXME exists in these files.
- Out-of-scope observation, not scored. `context/lib/entity_model.md:71` and `:426` cite `ready/E10--npc-equipment-sets/`, a path that no longer exists (the plan is in `in-progress/`). Two earlier reviews (S06, S09) withdrew this as an open landing item. I agree: plan.md:225 defers the durable-doc pass to "land the plane". The landing pass should also remove the dead plan path, since the durable library never links to plans (context_style_guide.md:203).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/netcode/src/npc_equipment_capacity_tests.rs | +215/−0 | +0/−0 | 1-215 (full) |
| crates/netcode/src/npc_equipment_lifecycle_tests.rs | +628/−0 | +0/−0 | 1-628 (full, in two chunks) |
| crates/netcode/src/npc_equipment_reload_combat_tests.rs | +561/−0 | +0/−0 | 1-561 (full, in two chunks) |

**Required context read in full**
- context/lib/index.md 1-216
- context/lib/development_guide.md 1-454
- context/lib/testing_guide.md 1-272
- context/lib/context_style_guide.md 1-214
- E10 index.md 1-425
- E10 research.md 1-265
- E10 plan.md 1-625
- E10 proof-map.md 1-168

**Routed contracts read**
- entity_model.md: 21-119 (§2), 159-185 (§4), 363-404 (§7c tick tiers), 426 (§7c equipment).
- networking.md: 51-120, 337-381, 1313-1330, 1440-1456 (wire/codec, apply ordering, NPC carried-equipment metadata, version gates).
- scripting.md: 91, 745-760, 840-850.
- resource_management.md: 514 (Sockets paragraph).

**Producers and consumers outside scope**
- crates/netcode/src/npc_equipment_tests.rs 1-331 (`Session`, `descriptors()`, constants).
- crates/netcode/src/npc_equipment_reload_tests.rs 1-318 (`ReloadSession`, `Spec`, `TempRoot`, commit and receive helpers).
- crates/sim/src/sim/npc_equipment.rs 40-70 (warn text and wield apply).
- crates/sim/src/sim/tick_start.rs 150-215 (`simulate_tick_scheduled` parameter order).
- crates/sim/src/scripting_systems/health.rs 22-36.
- crates/scripting-core/src/runtime/core.rs 152-168 (debug-only staged lane).
- crates/netcode/src/replication.rs 43-54 (`ReplicableSet` uses `HashSet`).
- crates/net/src/replication.rs 43 (`JOIN_BASELINE_BUDGET_BYTES = 16 * 1024`).
- crates/netcode/src/lib.rs 766-777 (`NetworkIdAllocator::stamp`).
- E10 capacity.md 1-30.
- Review reports S06/S07/S09/S11 (grep and head only) for dedup.

## Reading gaps
- scripting.md §2/§11/§12, resource_management.md §7 and the rest of networking.md §Current contract and §Version gates were read only at the equipment-relevant paragraphs above, not whole sections. The reason: the scoped tests only cross those contracts.
- entity_model.md §7c lines 321-362 and 405-436 (except 426) were not read.
- `crates/netcode/src/npc_equipment_reload_tests.rs` 319-529 was not read (only its session harness and header). Its tests are in another slice.
- I did not run the tests. Whether the `tick % 4` identity-zero decide cadence and the dormant swap/ready ticks 113/119 hold at runtime rests on plan.md and proof-map.md, not on my evidence.

## What's done well
- Test messages are specific and name which control failed, e.g. "both controls face the target before becoming hostile" and the first-fire message that dumps ids, runs and shots.
- The capacity test keeps the baseline valid by construction, and its controls make the pairing checkable:
  - It asserts 640 baseline skips against 0 for equipment.
  - It asserts exactly 1,280 accepted switches.
  - It asserts no shots.
  - It accepts a byte-size spread and says why.
- It keeps measurement out of normal runs (`#[ignore]`). Queue apply, mount recompose and schedule construction sit outside the timed AI span, and the 16 KiB join admission budget is reported rather than overridden.
- The reload_combat fixture comments carry the real reasons, e.g. why a pose record is forced and why a request must resolve after the commit.

## Self-check
- Every drift claim above was checked against the current on-disk text and cites the line. I quote the live text for HD-01, HD-02, HD-04, HD-06, HD-07 and HD-08.
- I did not report anything the earlier slices already resolved.
- Severity follows the lens scale. No finding would mislead an agent now, so there are no 🔴. HD-01 and HD-02 are 🟡 because they set up a wrong future state (a dead path, and an ignore instruction that fails).
- I executed no tests, builds or Cargo. No runtime evidence is claimed.
- Not verified at runtime: the arithmetic in HD-03 (swap 113, ready 119) is derived from the code's durations plus plan.md, not from a test run.

**Memory note (nothing new to save):** the snapshot held no notes, and I found no stored facts about the user or their work that bore on this review.
