# S08 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none; `git diff 26a1227f8..HEAD` on the path is empty).

## Verdict
approve_after_fixes. `crates/ai/src/npc_availability_tests.rs` is a test-only file. I found no code defect, no unsafe, no GPU or boundary leak, and no orphan TODO. Assertions follow the brief's gate rules (rows skipped, no turn/token/whiff, next row on the same decide, next-decide active-path exit, burst cancel, wield-row skip). Proof-map line anchors (#L84, 147, 189, 235, 346, 389) match the live `fn` lines. Three comment issues remain. One is a misleading fixture comment with a units slip behind it (🟡). Two are minor (🟢). The re-read of the full governing context confirmed all three, changed the severity of S08-HD-01, and sharpened S08-HD-02.

## Code findings
### 🟡 Should fix
S08-HD-02 — crates/ai/src/npc_availability_tests.rs:250-251 — live text:
`// Keep this row false until availability changes; the next decide opens it.`
`let mut escape = edge("idle", after_ms(DT * 1500.0));`
`DT` is `1.0 / 60.0` seconds (clip_timed_test_fixtures.rs:17). `after_ms` compares `@brain.timeInActivityMs`, in milliseconds (clip_timed_test_fixtures.rs:265-273). So the guard is `>= 25.0` ms, not "false for a long time". Sequence for `kind == "mark"`, `exit` of `local` or `wildcard`, by source reading only (no run):
- Tick 1 is the entry tick, with the timer at 0 (compute.rs:314-318, `if !brain.entry_pending { tick_activity_timers }`).
- Tick 2 is `Skip`.
- Tick 3 is `RunDormant{decide:false}`, which advances the timer by the span since the last run, at least 16.7 ms.
- Tick 4 is `RunDormant{decide:true}`, which advances it by at least 16.7 ms more.
- So the timer is at least 33 ms at the final decide, and the row (≥ 25 ms) is true.
Expected, per the comment: the row stays false, so the NPC leaves only through the unavailable-attack closure to the graph's initial activity (brief Gated attacks: "through its first enabled row, else the graph's initial activity"). Actual: for mark/local and mark/wildcard the authored row is enabled and wins. The row's target is `"idle"`, which is also the initial activity (`fixture_graph` initial `"idle"`), so `assert_eq!(scene.state(enemy), "idle")` at line ~283 cannot tell the row path from the closure fallback. Hold and release stay closed (`release_after` 100000 ms; `after_moment`), and the `initial` variant has no row, so the closure fallback is still proven elsewhere in the loop. The weakened pair is mark×{local,wildcard}.
Fix (test-only, no Decision change): make the row unambiguously closed with a large literal such as `after_ms(1.0e9)`, or `IrNode::Const{false}`. Reword the comment to `// Closed for the whole test, so only unavailable-attack closure can exit.` If the first-enabled-row path is also wanted, add a variant whose row target differs from the initial activity.

### 🟢 Nits
S08-HD-01 — crates/ai/src/npc_availability_tests.rs:1 — live text: `// Unavailable attacks at the graph/turn/clip boundary, without equipment sets.` Development guide §5.2 asks for two lines, what the file owns and `See: <context file> §`. The parent module `clip_timed_tests.rs:4` and sibling fixtures (clip_timed_test_fixtures.rs:4, `// See: context/lib/entity_model.md §7c (Clip-timed attacks)`) carry the pointer; this file has none. Not wrong, so only orientation is missing. Severity lowered from 🟡 to 🟢 after the re-read. Fix: add `// See: context/lib/entity_model.md §7c (Equipment and switching)`.

S08-HD-03 — crates/ai/src/npc_availability_tests.rs:181 — live text: `// The next non-decide recalls the selected available row, not the bad first row.` The assertions that follow (lines 183-184) only check `projectile_spawns.is_empty()` ("one attack per entry") and `state == "selector"`. They do not show which row was recalled, and the `fallback == None` case has no available row to recall. The comment promises more than the test checks. Fix: reword to `// A non-decide tick must not fire the entry's attack again.` or assert the held turn names per case.

## Comment drift
- 🟡 S08-HD-02 (fixture comment contradicts the `DT * 1500.0` ms value it annotates).
- 🟢 S08-HD-01 (header lacks the context pointer).
- 🟢 S08-HD-03 (comment claims more than the asserts check).
- Verified live and accurate: `// descriptor invalidation is visible to binding immediately` (line 265). `programs.sync` and `weapons.sync` run every tick before the schedule check (lib.rs:642-646). `// default is unfireable` (line 202) matches the hitscan default mode. `// Both weapon rows are unavailable; no path entry/allocation occurs.` (line 337) matches `bind_graph` called with `&[]` descriptors. No orphan TODOs; no spec pointers to nonexistent docs.

## Other observations (not findings)
- `unavailable_graph_selection_and_selector_walk_add_no_tick_allocations` (line 301) is cited by no proof-map.md or plan.md AC row. plan.md Task 2 completion ("The hot-path regression measured zero new allocations") and shared contract 8 give it a hot-path home, and it follows the testing_guide §Resource bounds `AllocSnapshot` pattern. Optional: cite it under A009/A066 or a hot-path line. No owner decision is involved.
- Test-guide naming (`<subject>_<verb>_<outcome>`), minimal fixtures, no float equality and no GPU use all hold.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/npc_availability_tests.rs | +415/−0 | +0/−0 | 1–415 (all) |

Required context read completely:
- context/lib/index.md 1–216; testing_guide.md 1–272; context_style_guide.md 1–214; development_guide.md 1–454.
- entity_model.md 1–120, 159–187 (§4), 321–435 (§7c). §3, §5–§7b, §7d–§9 are unrelated to this file and were not read.
- scripting.md 33–136 (§2) and 690–763 (§11). §12 was searched for equip/wield steps (line 821, 844) but not read in full; this file drives no reaction steps.
- networking.md and resource_management.md §7 were grepped only (wire and mount rows). No flow in this test file crosses them.
- E10 index.md 1–425 and research.md 1–265, both complete.
- plan.md 1–625, complete. The AC table at lines 152-190 was cut at about 330 chars per row; the full text of those rows is identical to proof-map.md, which I read in full.
- proof-map.md 1–168, complete.
Shared prelude (ai_tests.rs, the `use super::*` source via lib.rs:38-39): imports 8-74; `TEST_MOVE_SPEED` and `test_behavior_graph!` 86-110; `spawn_player` 332-357; `spawn_enemy` 368-405; `player_hp` 434-436; `enemy_state_path` 447-; `brain_input` 7055-7060; `authored_state` and `edge` 7147-7176; `authored_brain` 7692-7699; `projectile_weapon_descriptor` 11169-11230 (rest of the descriptor body past its `resource` field was not needed). Outside scope, for verification: crates/ai/src/clip_timed_test_fixtures.rs 1–463 (all helpers: `clip_graph`, `act`, `edge`/`after_ms`, `untimed`/`timed`, `contact_attack`, `Scene::{new,spawn,tick,state,brain}`); clip_timed_tests.rs 1–200 (module wiring, `#[path]` include at line 9); lib.rs 600–740 (tick order, Skip handling); compute.rs 290–335 (activity timers); entities brain.rs 695–705 (`tick_activity_timers`).

## Reading gaps
None. The shared test prelude behind `use super::*` is now read (see Coverage). The one derived (not executed) claim is the S08-HD-02 runtime sequence; see Self-check.

## What's done well
Assertion messages name the loop case (`{kind}/{exit}: ...`). Each test asserts the side effects the brief names (turns held, queued request, whiff cooldown, spawn count), not only the end state. The unavailable-wield test pins "no borrowed turn or clip moment" through the observable spawn tick.

## Self-check
Every finding quotes live on-disk text with exact lines (1, 181, 250-251). After reading the prelude, none of S08-HD-01..03 or the "verified accurate" claims changed. `edge` builds a `GuardedRow` with `release_after: None`, `after_moment: false` and the given `when` (ai_tests.rs:7169-7176), as HD-02 assumes. `authored_brain` seats the named activity (7692-7699). `spawn_enemy` adds health, agent, mesh and faction (368-405). `player_hp` reads `HealthComponent.current` (434-436). `projectile_weapon_descriptor` is a projectile-resolution weapon with a `projectile` and a Press primary (11169-), matching the `RIFLE` fixture, and the tests that take the projectile or replace `primary` act on that shape.
DT unit check for S08-HD-02: `DT` is `pub(super) const DT: f32 = 1.0 / 60.0;` (clip_timed_test_fixtures.rs:17), seconds. `after_ms(ms)` is `@brain.timeInActivityMs >= ms` (clip_timed_test_fixtures.rs:265-273, `IrValue::Number(ms)`). The input is a millisecond timer: `tick_activity_timers(dt_ms)` (entities brain.rs:705-710) fed `dt_ms = tick_dt * 1000.0` (lib.rs:~611). So `DT * 1500.0` = 25.0 ms; confirmed. Other users pass ms literals (`after_ms(199.0)`, clip_timed_tests.rs fire5). The unit claim is exact; the downstream sequence (timer at least 33 ms by the fourth tick) remains source-derived, not executed. No tests, cargo or builds were run. Nothing here changes a Decision or Acceptance row.
