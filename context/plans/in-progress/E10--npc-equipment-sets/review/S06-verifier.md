# S06 — Verifier

Reviewer: independent verifier lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
approve_after_fixes. Most layers of the contract agree. The rule that a default `swap` stays silent holds in every layer: the parser leaves an absent `at` as `None` (behavior.rs:192), `collect_explicit` gathers only `at: Some` (wield.rs:114-122), and the SDK docs say the same (postretro.d.ts:862, scripting-reference.md:679). The explicit-`at` warning matches the attack precedent: same class/state/event key shape, same travel-variant scope, its own `wield-clip-event:` key prefix, and it fires once per class and state. The window tests (entry at 0, rate from the previous pose, late restart, loop phase) match `settle`/`reached`, and nothing touches the attack latches. One disagreement remains: when an accepted wield entry shares a one-shot state whose clip time is already past the event, the code holds the lower forever. The owner contract and the `WieldEvent::Pending` doc both promise that the lower's timer ends it.

## Code findings
### 🔴 Must fix
S06-CV-01 — `crates/ai/src/clip_clock/wield.rs:52-56` — live text:
```
if reached(clock.previous_time, clock.time, f64::from(event), facts) {
    WieldEvent::Reached
} else {
    WieldEvent::Pending
}
```
The layers that disagree:
- Owner contract, brief `index.md:36`: the swap happens "at the `swap` event, or the event `at` names, of the clip of the `wield` activity … while the NPC stays in that activity …; else when the lower's timer expires."
- Doc comment, `wield.rs:16-17`: "`Pending` — The clip can time the swap, but this window has not reached the event."
- Runtime: on a one-shot clip whose time is already past the event, every later window misses it, so the result is `Pending` on every tick. `npc_equipment.rs:89-108` keeps the source, and `switching.rs:112-116` only swaps on `outgoing_missing || event || (expired && timer_only)`, where `timer_only = switch.source.is_none()`. The expired lower therefore never swaps.

Why the clock can already be past the event: an entry does not restart the clock when the drawn state is unchanged. `clip_clock.rs:574` returns early on `brain.clip_clock.tracks(base, variant.suffix())`, matching entity_model §7c: "Activities sharing a state share its clip."

Concrete sequence:
1. The NPC carries a rifle, a pistol and a third weapon. `drawRifle` and `drawPistol` both play one-shot state `draw` (1.0 s, `swap` at 0.3 s). `drawPistol`'s way out is `wields(pistol)`. lowerMs and raiseMs are 200 ms.
2. t=0: enter `drawRifle`. The state changes, so the clock restarts at 0.
3. t≈0.3: `Reached`; the hand swaps to the rifle and the raise begins.
4. t≈0.4, mid-raise: a row enters `drawPistol`. The player rules accept this and "lower the incoming weapon anew". The drawn state is still `draw`, so the clock is not restarted (time ≈0.4).
5. `request_graph_switch` sets source {depth, "swap"}. `wield_event` gives `reached(0.383, 0.4, 0.3)` = false, so `Pending`, and every later tick gives `Pending` too, since one-shot clip time only grows.
6. t≈0.6: the rifle's lower timer expires. The source is still set, so there is no swap.

Expected: the lower's timer ends the lower at about 0.6 s. Actual: the NPC stays `Lowering` with no wieldable attack available while it stays in `drawPistol`. With the `wields(pistol)` exit it stays there permanently. This contradicts the brief's "the NPC is never left lowered" (A279, A342), and the "Designers over structure" principle (index.md §2).

No test covers a shared-state entry. `npc_equipment_runtime_tests.rs:322` uses distinct states (`draw` and `draw_c`). Test 269 re-enters with the running target, which the rules refuse, so it never sets a new source.

Proposed fix: in `wield_event`, after the redraw check, return `Unavailable` for a non-looping clip whose window already opens at or past the event, for example `if !facts.looping && clock.previous_time + CLIP_TIME_SLACK >= f64::from(event) { return WieldEvent::Unavailable; }`. `CLIP_TIME_SLACK` is visible from the child module. This mirrors an attack, where "entering a non-looping clip already past the moment … fires nothing that entry". The caller then clears the source and the timer ends the lower. A restart (`restart` or `redrawn`) puts `previous_time` below the start, so the entry-at-0 and late-restart proofs still hold. Add a `wield_tests` case (two wield activities sharing a one-shot state, second entered after the event → `Unavailable`) and a runtime case asserting the swap on lower expiry. Restarting the shared clip on wield entry would instead change the shared-clip contract and need the owner; the timer fallback needs no contract change.

### 🟢 Nits
S06-CV-03 — `crates/ai/src/clip_clock/wield_tests.rs:163` — `npc_equipment_wield_clip_missing_event_owner_or_clip_uses_timer_fallback` also asserts at 187-191 that `brain.clip_clock.redraw = true` gives `WieldEvent::Pending`, which is a hold, not a fallback. testing_guide §3 asks that names describe the exact behavior. Rename it (e.g. `…_falls_back_and_redraw_holds`) or move the redraw assertion into its own test.

## Comment drift
🟢 S06-CV-02 — `crates/ai/src/clip_clock/wield.rs:24-26`: "The caller retains this exact activity entry as source until the swap, clearing it on exit/re-entry, step retarget, down/held or foreign flinch." The caller (`npc_equipment.rs:43-58`) also clears on `outcome.graph_reseated`, and on any `clip_clock.interruption != Interruption::None`, not only a flinch. `settle_switch` (`switching.rs:143-145`) also clears on an `Unavailable` read. Suggested wording: "…clearing it on exit/re-entry, graph reseat, step retarget, down/held, a foreign switch, or an `Unavailable` read."

Everything else checked agrees with the code:
- `WieldEvent::Unavailable` / `Reached` doc comments
- the `warn_unclipped_wields` scope comment against `warn_unclipped_moments`
- the "Held/down sources use timer fallback at the caller before this read" comment against `lifecycle.rs:196-198` and `npc_equipment.rs:40-42`
- both test-file headers
- queue-stage assertion messages against research E-34 and plan.md:423

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/clip_clock/queue_stage_timing_tests.rs | +211/−0 | +0/−0 | 1-211 (complete) |
| crates/ai/src/clip_clock/wield.rs | +129/−0 | +0/−0 | 1-129 (complete) |
| crates/ai/src/clip_clock/wield_tests.rs | +252/−0 | +0/−0 | 1-252 (complete) |

Required context read: context/lib/index.md 1-216; development_guide.md 1-454; testing_guide.md 1-272; entity_model.md 321-436 (§7c). Brief index.md: 8, 25-41 and 399-400 in full, other lines via grep for clip/event/timer/warn/swap. plan.md 38, 57, 127, 179, 399, 408, 423 (grep hits). proof-map.md 87, 94 (grep hits). research.md 94-126, 157, 193, 221, 244 (grep hits).

Producers and consumers read outside scope:
- crates/ai/src/clip_clock.rs 1-944 (complete)
- crates/ai/src/npc_equipment.rs 1-109 (complete)
- crates/ai/src/weapon_controller/switching.rs 1-197 (complete)
- crates/ai/src/weapon_controller/lifecycle.rs 150-219
- crates/entities/src/registry/npc_equipment/switching.rs 1-140
- crates/ai/src/apply.rs 715-774
- crates/ai/src/graph_eval.rs 327-377
- crates/foundation/src/data_descriptors/types/behavior.rs 95-230 and 364-370
- crates/ai/src/brain_programs.rs 180-219
- crates/ai/src/lib.rs 630-650
- crates/ai/src/clip_timed_test_fixtures.rs 20-463
- crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs 1-135, 269-445
- crates/ai/src/clip_clock/queue_resource_tests.rs 1-110
- docs/scripting-reference.md 660-690
- sdk/lib/data_script/entity_references.ts 150-185; entity_references.luau 170-195
- sdk/types/postretro.d.ts:862 and .d.luau:861 (grep)

## Reading gaps
- entity_model.md §2 and §4 not read. The three files do not touch the weapon vocabulary or level-entity data.
- scripting.md §2, §11, §12 and hot reload only grepped (lines 91, 281, 750, 821, 844). Explicit `at` validation lives in the parser and SDK, outside S06.
- networking.md not read: S06 has no wire or version-gate surface.
- resource_management.md §7 not read: clip events are consumed here only through `read_clip`, which I read.
- Brief index.md, research.md and plan.md read only at the ranges above, not end to end; proof-map.md only at rows A038 and A045.
- crates/foundation/src/data_descriptors/types/behavior/clip_timed_actions.rs only grepped (event-name check for `Wield`).

## What's done well
- `wield_event` takes `&BrainComponent`, so it cannot mutate attack latches. A test checks this with a full clone compare plus a zero-allocation probe.
- Warning parity with `warn_unclipped_moments` is close: same class fallback, variant scope, by-index-or-name clip read and key shape, under a distinct prefix so a wield never suppresses an attack's warning.
- Window tests derive expected ticks from the drawn phase (`loop_pass_ticks`, `instance_phase`) instead of restating them. The rate test checks both the constant-rate case and the change on the previous pose.
- Queue-stage tests run real full ticks with pre-AI and post-AI effects and the real end sweep. They pin E-34 for down, pickup and death in both orders.

## Self-check
Every finding quotes live text at its cited lines and names the two layers that disagree. I traced CV-01 through `settle` → `sync_drawn_state` (no restart on the same state) → `wield_event` → `apply_switches` (source kept on `Pending`) → `advance_switch` (`timer_only` false), and checked that no existing test covers it. I did not re-report any already-resolved finding. S04-CT-01 concerns old-entry invalidation, a different path. **No tests, Cargo builds or other commands that change state were run.** All claims come from reading source.

**Note on memory:** I used no memory facts, and found nothing worth saving.
