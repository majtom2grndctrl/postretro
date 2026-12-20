# S08 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on this path).

## Verdict
**approve_after_fixes.** I traced each of the 7 tests end to end:
- the tick (`lib.rs:597-848`)
- program and weapon sync, which run before the schedule split (`lib.rs:642-651`)
- the skip and admit spans (`lib.rs:683-726`, `attack_turns/lifecycle.rs:39-54`)
- compute: decide choice, clocks and fire proposal (`compute.rs:59-800`)
- the behavior step: decide or recall (`compute/behavior_step.rs`)
- the row walk and active fallback (`graph_eval/transitions.rs`)
- selector record and recall (`graph_eval.rs:237-281`, `brain_scope.rs:300-375`)
- turn retain, release and request (`attack_turns/lifecycle.rs:89-405`)

The production flow matches the Gated-attacks Decision and `entity_model.md` §7c ("An active activity whose attack becomes unavailable reads as left on the next decide"). Two tests do not prove clauses that `proof-map.md` cites them for (CT-01, CT-04). One comment overclaims (CT-03). One fixture is a shape load rejects (CT-05). These are test-only fixes, and no Decision or Acceptance row changes.

## Code findings

### 🟡 Should fix

**S08-CT-01 — `crates/ai/src/npc_availability_tests.rs:249-257, 284-288`**

Live text:
- `let mut escape = edge("idle", after_ms(DT * 1500.0));`
- `assert_eq!(scene.state(enemy), "idle", "{kind}/{exit}: closure cannot strand unavailable attack");`
- `fixture_graph()` is `clip_graph("idle", …)` (`:34-35`), so the escape target is the graph's initial activity.

The contract (brief, Gated attacks; A015, A028, A070 cite this test): left "through its first enabled row, **else** the graph's initial activity".

Traced sequence:

1. **Tick 1** is `Scene::tick`: `Run`, `deciding_every_tick`, `descriptor_generation` 0. The NPC is seated in `"bad"` with `entry_pending`, so the activity timer is not advanced (`compute.rs:316-318`). It decides and its rows are read: the timer is 0, so `after_ms(25)` is false. Selector choices for the `"bad"` path go into the memo (`compute.rs:759-763`).
2. **`descriptors.clear()`.**
3. **Tick 2 (`Skip`, generation 1).** `programs.sync` rebinds on the generation change (`brain_programs.rs:280-300`), so `attack_available(BAD)` is now false. The NPC is kept only as a skipped holder (`lib.rs:684-703`). Its `seen_tick` is not touched.
4. **Tick 3 (`RunDormant{decide:false}`).**
   - `admit` gives `span = 2` (`lifecycle.rs:41-45`).
   - `decide` is false: `dormant_decide` is `Some(false)` and the memo still `is_for` the path (`compute.rs:124-133`).
   - The timer advances by `dt_ms * span` = 33.3 ms (`compute.rs:73, 316`).
   - Rows are not evaluated; recall runs instead (`behavior_step.rs:210-225`).
   - The turn is kept by its mark (`lifecycle.rs:155` is false off-decide; `:180` holds).
5. **Tick 4 (`RunDormant{decide:true}`).**
   - The timer reaches 50 ms, so `after_ms(25)` is true.
   - `select_transitions` gets `unavailable = true` (`transitions.rs:95`). `leaving_unavailable` bypasses the `release_after` gate (`:213-218`) and the `after_moment` gate (`:219-221`).
   - The escape row enters `"idle"`. The mark is gone, so the turn is dropped (`lifecycle.rs:155-161, 180`).

What I expected: the test fails if the row route or the bypass breaks.

What happens instead:
- **Hold or release with a local or wildcard exit.** Remove `!self.leaving_unavailable &&` at `:213` or `:219`. The escape row is then skipped: `release_due` is false against the 100 000 ms draw, and the moment at 0.8 s is unresolved at 50 ms. `first_enabled_target` returns `None`, and `reseat_to_initial()` (`:148-152`) still lands in `"idle"`. The test passes.
- **Mark with a local or wildcard exit.** The escape row has no gate and is open on time alone at the tick-4 decide. Even if unavailability had no effect, the row enters `"idle"`. The turn is released by the mark disappearing (`lifecycle.rs:180`). No whiff cooldown is ever set. The test passes.
- Only the `exit == "initial"` cases discriminate, and they prove only the fallback.

Proposed fix:
- Aim the local and wildcard escape rows at a distinct, available, non-initial activity, e.g. `("retreat", act("idle", None))`, and assert `"retreat"`.
- Keep the `"initial"` exit asserting `"idle"`.
- Add a control in which descriptors are kept: hold and release stay in `"bad"` on that decide.

**S08-CT-04 — `npc_availability_tests.rs:349-351, 381-385`**

Live text:
- `active.attack_turn = Some(BAD.to_string());`
- `assert!(held_names(&scene, enemy).is_empty(), "owed cooldown cannot keep an unavailable turn");`

Trace:
1. The turn is requested through the path's mark, so `marked = true` (`lifecycle.rs:370-371`). It is granted with `until_cooldown: !request.marked`, which is false (`:316`). The cooldown keep-clause `turn.until_cooldown && cooling_down(...)` (`:184`) can therefore never apply.
2. On the tick-2 sync the rifle leaves the controller map entirely (`weapon_controller/lifecycle.rs:98-104`: `self.descriptors` is now empty). Its 1000 ms recovery goes with it.
3. On the tick-4 decide the turn ends for two independent reasons: the path left the mark (`lifecycle.rs:180`), and the decide-release clause applies (`:155-161`).

So the fixture never builds the state its message names. Deleting `lifecycle.rs:155-161` leaves this test, and the rest of this file, green.

That clause is load-bearing for an unmarked turn. An untimed attack with no `attack_turn` is granted with `until_cooldown = true` (`:316`). After its weapon becomes unavailable and the path leaves, `:184` would keep the turn while the attack's brain cooldown runs. A074 ("frees the turn on its next decide") is then unproven here.

Proposed fix: add or convert a case in which the fired attack holds an unmarked turn: no `attack_turn`, untimed, and cooldown > 0. Assert that the turn is freed on the first decide after unavailability, while `attack_cooldown_remaining_ms[BAD] > 0`. Alternatively, reword the message to what is actually proven: "a marked turn ends when its unavailable activity is left".

### 🟢 Nits

**S08-CT-05 — `npc_availability_tests.rs:33-44` (used by tests at `:84`, `:147`, `:301`, `:389`)**

Live text: `vec![(BAD, attack("missing")), (SHOT, attack(RIFLE))]`.

The archetype has no `equipment`, and neither weapon is built in. `EntityTypeDescriptor::validate_across_components` (`crates/entities/src/data_descriptors/types/entity.rs:453-473`) counts attack-weapon names whether or not they resolve. It rejects this shape: "names multiple weapons not built into its rig … only one may be wieldable".

At runtime, `EquipmentSnapshot::bind` (`brain_programs/equipment.rs:51-62`) picks `implicit_hand` as the first resolved, non-built-in name. That happens to be the rifle, so the tests pass. But the fixture is not content any load can produce, which goes against testing_guide §3, *Seam-crossing tests*.

The predicate under test (`attack_available` → `resolved_projectile_attack` is `None`) does not depend on this, so the risk is low.

Fix: make `BAD` reachable. Either:
- use `attack(RIFLE)` in the weapon's hitscan default mode (warns at load and stays unavailable; see test 3), or
- give the rig a built-in mount naming the unresolved weapon.

## Withdrawn
**S08-CT-02 (queued case non-discriminating) is withdrawn.** It was true that the queued case aims its row at an already-unavailable target, so `transitions.rs:203-206` is never reached. But without that clause, a queued row into an available target whose `queue` names an unavailable attack would read `QueueState::Waiting` (`:281-285`). That row is passed over and the walk continues (`:364-370`). `next_request` then refuses the request (`lifecycle.rs:375`). The observable contract (next row runs, no request, no turn) holds either way, so a discriminating test would assert nothing the seam exposes.

## Comment drift

🟢 **S08-CT-03 — `npc_availability_tests.rs:181-183`**

Live text: `// The next non-decide recalls the selected available row, not the bad first row.` followed by `assert!(result.projectile_spawns.is_empty(), "one attack per entry");`.

Trace:
1. Tick 1 decides and records offense row 1 (`SHOT`) or `NO_ROW` (`graph_eval.rs:262-279`, `brain_scope.rs:367-374`).
2. Tick 2 is a non-decide (memo matches the path), so `begin_recall` runs (`behavior_step.rs:211-214`).
3. `selector_action` returns the recalled row's action, filtered by `action_available` again (`graph_eval.rs:249-253`). So a recalled row 0 would also yield `None`.
4. The untimed `SHOT` has already struck once this entry, so the fire-proposal gate `activity_attack_count < strike_limit` (`compute.rs:609-611`) proposes nothing whichever row is recalled.

The assertion cannot see what the comment claims.

Fix: reword the comment to "no second shot on the non-decide: one attack per entry". Alternatively, also assert `held_names == fallback` and that `BAD` has no cooldown after that tick.

## Dropped open questions
- **Nested-depth fallback target.** `entity_model.md` §7c (line 426) says only "reads as left on the next decide". The brief's Gated attacks uses "the graph's initial descent (the root's initial activity and each nested initial)", which defines "the graph" as the root graph. `BrainComponent::reseat_to_initial` seats the root initial (`brain.rs:982-1000`), which matches. The load check rejects an unavailable initial descent at every level. No finding.
- **Load reachability of the fixture.** Converted to CT-05.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/ai/src/npc_availability_tests.rs` | +415/−0 | +0/−0 | 1–415 (complete) |

Required context read completely:
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`
- `context/lib/entity_model.md` §7c (321–436)
- E10 `index.md`, `research.md`, `plan.md` (1–626), `proof-map.md`

Producers and consumers read outside scope:
- `crates/ai/src/lib.rs`: 540–848
- `crates/ai/src/compute.rs`: 1–800 (complete)
- `crates/ai/src/compute/behavior_step.rs`: 1–269 (complete)
- `crates/ai/src/attack_turns/lifecycle.rs`: 1–447 (complete)
- `crates/ai/src/brain_scope.rs`: 195–380
- `crates/ai/src/weapon_controller/lifecycle.rs`: 1–240 (complete)
- `crates/ai/src/weapon_controller.rs`: 100–229
- `crates/ai/src/weapon_controller/switching.rs`: 8–33
- `crates/ai/src/brain_programs.rs`: 200–329
- `crates/ai/src/brain_programs/equipment.rs`: 1–207
- `crates/ai/src/brain_programs/projectile_attacks.rs`: 60–149
- `crates/ai/src/graph_eval.rs`: 80–300
- `crates/ai/src/graph_eval/availability.rs`: 1–56
- `crates/ai/src/graph_eval/transitions.rs`: 1–375
- `crates/ai/src/clip_timed_test_fixtures.rs`: 1–463
- `crates/ai/src/clip_timed_tests.rs`: 1–40
- `crates/ai/src/ai_tests.rs`: 425–445, 7160–7180, 11160–11215
- `crates/entities/src/components/brain.rs`: 980–1010
- `crates/entities/src/data_descriptors/types/entity.rs`: 440–475
- `crates/foundation/src/data_descriptors/types/behavior/recursive.rs`: 830–880
- `crates/scripting-core/src/data_descriptors/tests/mounts.rs`: 382–400
- `crates/ai/src/lib.rs`: 56–67 (alloc probe); `crates/sim/src/alloc_probe.rs` grep only (thread-local counting)

## Reading gaps
- **`scripting.md` §2/§11/§12 and hot reload, `networking.md` snapshot ordering and version gates, `resource_management.md` §7.** Not read. This flow is the in-process AI graph and turn seam, and none of these files is on it; no finding depends on them.
- **`ai_host.rs`: `AiRun`, `AiSchedule::scheduled`.** Not read. I take `schedule.run(id)` (`lib.rs:683`) to return the test closure's value.
- **`attack_turns` `begin_tick` (where `turns.tick` advances).** Not read. CT-01's span of 2 assumes one increment per AI tick. CT-01 holds even with span 1: the timer would be at least 33.3 ms, still ≥ 25.
- **`clip_clock::strike_limit`.** Not read. CT-03 relies on the test's own "one attack per entry" for the non-repeating case. Either way, the recall filter at `graph_eval.rs:249-253` makes the recalled row unobservable.
- **`apply.rs`: commit of `attack_cooldown_remaining_ms` on fire.** Not read. CT-04's counterfactual for an unmarked turn assumes apply sets the attack's cooldown on fire. The finding about the marked fixture does not depend on this.
- **`brain_scope.rs` 1–194 and 381–1272, `lib.rs` 1–539, and the rest of `brain_programs.rs`.** Not read. They are outside the traced calls.

## What's done well
- Test 1's matrix (direct, wildcard, queued, nested action, nested mark) asserts the state, a same-tick shot, the held turn, no whiff cooldown and no pending request. Nested skipping is exercised through `initial_descent_available`'s layer walk (`availability.rs:29-56`).
- Test 3 proves per-attack fireability on one weapon: the default hitscan mode is unavailable, and the `live` projectile mode fires on the next row in the same decide.
- Test 6's `executing_attack(...).is_none()` on the `Skip` tick is a real proof. `weapons.sync` runs for every brain before the schedule split (`lib.rs:646` vs `:683`), drops the unresolved weapon and clears `active` (`weapon_controller/lifecycle.rs:98-104, 159-166`). A burst step of 16 ms, shorter than one 16.7 ms tick, means a missed cancel would fire on the following `RunDormant` tick.
- Test 5 measures the first call with no warm-up. Selector choices are fixed-size arrays (`brain_scope.rs:233-240, 367-374`), so a zero count is meaningful.

## Self-check
- Every confirmed finding quotes live text I re-checked and gives a traced sequence or mutation with the expected and actual result.
- CT-01's timer values come from `compute.rs:73, 316` and `lifecycle.rs:41-45`. CT-04's marked-turn claim comes from `lifecycle.rs:316, 370-371` plus the test's line 350.
- CT-02 is withdrawn because of the `next_request` backstop. The nested open question is dropped with the reasoning above.
- No resolved finding (S01–S04) applies to this path.
- **No tests were executed and no Cargo was run.** I claim no runtime evidence.
- I wrote no file. The coordinator saves this report.

---
Memory: nothing new learned about the user; nothing here came from memory.
