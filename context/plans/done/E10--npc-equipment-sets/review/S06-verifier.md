# S06 — Verifier

Reviewer: independent verifier lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths). Revision 2: rewritten after the coordinator asked for the full owner contract and a step-by-step re-check of CV-01.

## Verdict
approve_after_fixes.

Most layers of the contract agree:
- **Default `swap` stays silent.** The parser leaves an omitted `at` as `None` (`crates/foundation/src/data_descriptors/types/behavior.rs:192`). `collect_explicit` gathers only `at: Some` (`wield.rs:114-122`). The SDK docs say the same (`sdk/types/postretro.d.ts:862`, `docs/scripting-reference.md:679`). This matches brief `index.md:38` and research `research.md:221`.
- **Explicit `at` warns once.** It matches the attack precedent: same class/state/event key, same travel-variant scope, its own `wield-clip-event:` prefix, once per class and state.
- **Window helpers match `settle`/`reached`.** The tests cover entry at 0, rate from the previous pose, late restart and loop phase, and nothing touches the attack latches.

One disagreement remains. When an accepted wield entry shares a one-shot animation state whose clip time is already past the event, `wield_event` returns `Pending` forever. Its caller then never lets the lower's timer end the lower. The owner contract and the `Pending` doc both promise the timer.

I read the full brief, research, plan and proof map and found nothing that permits this hold. Several owner texts argue against it (see CV-01). The fix is small. It changes two existing helper assertions that read the event again after it was reached, which production never does, so it needs those test updates and a new regression.

## Code findings
### 🔴 Must fix
**S06-CV-01** — `crates/ai/src/clip_clock/wield.rs:52-56`, live text:
```
if reached(clock.previous_time, clock.time, f64::from(event), facts) {
    WieldEvent::Reached
} else {
    WieldEvent::Pending
}
```

**Layers that disagree**

1. Owner contract, brief `index.md:36`: "at the `swap` event, or the event `at` names, of the clip of the `wield` activity whose entry set the switch's target, while the NPC stays in that activity and is neither down nor held; else when the lower's timer expires." `index.md:38` adds "Either way the lower's timer ends the lower" for a clip that cannot time the swap.
2. Doc comment, `wield.rs:16-17`: "`Pending` — The clip can time the swap, but this window has not reached the event." This says the event is still ahead.
3. Runtime: on a one-shot clip that is already past the event, every later window misses it. `npc_equipment.rs:89-108` keeps the source on `Pending`, and `weapon_controller/switching.rs:112-116` swaps only on `outgoing_missing || event || (expired && timer_only)`, where `timer_only = switch.source.is_none()`. An expired lower therefore never swaps while the NPC stays in the activity.

**Owner basis (full read of brief, research, plan, proof-map)**

No Decision, research note, plan entry or proof row covers two wield activities sharing one animation state, or a one-shot clip already past its event at entry. Nothing permits an unbounded clip-owned hold. Texts that argue against it:
- `research.md:191` (owner, 2026-12-11): "A switch whose `wield` activity is left before its clip's `swap` event swaps when the lower's timer expires; a `wield` activity whose switch cannot complete reads as left. A companion frozen weapon-down is a visible co-op bug."
- `index.md:36` and `:38`: the "else when the lower's timer expires" clause quoted above.
- `research.md:113` (E-22) and `:117` (E-26) end with "the NPC is never left lowered". Acceptance rows `index.md:279` and `:342` repeat that phrase.
- `index.md:289`: "The NPC never holds in `drawRifle` with a target in view."
- `index.md:271` (E-16): lets the event fall before or after `lowerMs`. That bounds the wait to a reachable event. It does not cover one that can never come.
- entity_model §7c (`context/lib/entity_model.md:429`), the attack-parity precedent the brief invokes ("reuses `at`'s … moment latch and event timing", `index.md:399`): "entering a non-looping clip already past the moment … fires nothing that entry". For a wield, "nothing that entry" leaves only the brief's else clause: the timer.
- Two texts look nearby but do not apply. Round-4 `research.md:235` is about skipping a row back into the *same target's* draw. `research.md:228` accepts waiting in an activity during a *step* retarget, which is timer-only and so bounded.

**Concrete sequence, each step re-verified from source**

The authoring pattern is two wield activities naming the same one-shot animation *state*. The match is by state name and travel variant, not by clip. Sharing states is idiomatic: in the shipped surface, `shoot`, `snipe`, `bolt` and `jab` all play `shoot` (`content/dev/scripts/equipment-surface.ts:106-111`).

Setup: the NPC carries rifle, pistol and plasma and wields plasma. `drawRifle` (wield rifle) and `drawPistol` (wield pistol) both play one-shot state `draw` (1.0 s, `swap` at 0.3 s). There is a row `drawRifle → drawPistol` on a guard (e.g. the target closes in), and `drawPistol`'s way out is `wields(pistol)`, as the brief's example does with `wields(rifle)` (`index.md:203`). lowerMs and raiseMs are 200 ms; the target stays in view.

1. **t=0: enter `drawRifle`.** The state changes from `idle` to `draw`, so `sync_drawn_state` restarts the clock (`clip_clock.rs:571-587`, `restart` at 607-614: `time = 0`, `previous_time = −2·SLACK`).
2. **t≈0.3: the event is reached.** `settle_switch(event = true)` runs `swap_hand`. `finish_npc_equipment_lower` sets the hand to rifle, the phase to Raising, `target.take()` and `source = None` (`crates/entities/src/registry/npc_equipment/switching.rs:118-131`).
3. **t≈0.4, mid-raise: the row into `drawPistol` is admitted.** `can_enter_wield` sees hand = rifle and target = `None` (cleared at the swap), and `wieldable_switch_request("rifle", None, Some("pistol"))` returns `Some` (`brain_programs/equipment.rs:127-144`, `sim/src/sim/weapon_stage/switching.rs:17-27`). This matches player parity E-20, "A or C mid-raise lowers B for its full `lowerMs`" (`research.md:111`).
4. **The entry does not restart the clock.**
   - `enter_activity_at_inner` resets only `release_*` and `stagger` (`crates/entities/src/components/brain.rs:1102-1105`).
   - `settle` → `sync_drawn_state` returns early on `brain.clip_clock.tracks(base, variant.suffix())`, which matches `draw` with the same suffix (`clip_clock.rs:574`; `tracks` at `components/brain/clip_clock.rs:148-154`).
   - Apply's own draw of the same name gives `AlreadyInState`, so `redrawn = redraw && tracked`, which is false without a held-drop redraw (`apply.rs:676, 694-696`).
   - Nothing else writes `time` or `previous_time` (crate-wide grep, test files excluded).
5. **The request is accepted with a clip owner.** `apply_switches` (`npc_equipment.rs:61-88`) sees `entry_depth ≤ depth`. `request_graph_switch` accepts (`switching.rs:155-196`), and `begin_npc_equipment_switch` installs `source = Some{depth, "swap", explicit: false}` with the target set to pistol (`registry/npc_equipment/switching.rs:63-84`). `replay_operations` begins a full lower of the raising rifle.
6. **Every later read is `Pending`.** `wield_event` gives `reached(0.383, 0.4, 0.3)` = false, so `Pending`. One-shot clip time only grows, so every later window gives `Pending` too.
7. **t≈0.6: the lower's timer expires, but nothing swaps.** `advance_switch` reports expired, but `timer_only` is false. `settle_switch(fallback = false, event = false)` does not swap.
8. **No automatic path clears the source while the NPC stays in `drawPistol` with a target:**
   - `clear_npc_wield_source` is called only for an outcome that is graph-reseated, newly entered, flinched or foreign-interrupted (`npc_equipment.rs:43-58`), for held or quiescent NPCs (`weapon_controller/lifecycle.rs:196-198`), and on `Unavailable` (`switching.rs:143-145`).
   - Besides that, `source` is set to `None` only at the swap (`registry/npc_equipment/switching.rs:127`) and by a script wield step (`sim/src/sim/npc_equipment.rs:81`).
   - A held-drop redraw only holds as `Pending` (`wield.rs:49-51`).
   - The active-path survival check `keeps_wield_activity(pistol)` stays true because pistol is the target (`equipment.rs:145-147`), so the NPC is not forced out either.

Expected: the hand swaps to the pistol on the timer at about 0.6 s, then raises. Actual: the rifle stays `Lowering` and no wieldable attack is available. With `wields(pistol)` as the only way out, the NPC is stuck until a flinch, a wildcard row, losing its target, or a script step.

The same hold happens without a mid-raise retarget. A `drawRifle → drawPistol` row taken after the rifle's raise completes, while `draw` is still the drawn state, starts a fresh switch from a past-event clip.

**Looping clips: no permanent hold.** `reached` tests the first pass after the window opens (`clip_clock.rs:556-565`), so a loop reaches the event within one loop of entry. The delay past `lowerMs` that this allows is within `index.md:271`. A zero-duration "loop" is treated as a one-shot by `reached`'s `duration > 0.0` guard; I did not pursue that edge.

**No test covers this.** `npc_equipment_runtime_tests.rs:322` (the S04 retarget regression) uses distinct states `draw` and `draw_c`. Test 269 re-enters with the running switch's target, which the player rules refuse, so no new source is installed.

**Proposed fix.** In `wield_event`, after the redraw hold, return `Unavailable` for a non-looping clip whose window already opens at or past the event:
`if !facts.looping && clock.previous_time + CLIP_TIME_SLACK >= f64::from(event) { return WieldEvent::Unavailable; }`
(`CLIP_TIME_SLACK` is reachable from the child module.) Because `previous_time` never decreases without a restart, this is exactly "this clip instance can no longer reach the event". The caller then clears the source, and `advance_switch(0.0)` swaps through the timer. That mirrors the attack's "fires nothing that entry". Also update the `Pending` doc to say the event is still ahead in this instance.

**Misfire check against the existing proofs**

| Case | Values | Result |
|---|---|---|
| Entry at 0 (`wield_tests.rs:55-89`, runtime clip tests) | `restart` leaves `previous_time = −2·SLACK`; −2e-4 + 1e-4 < 0 | Not `Unavailable`; `Reached` on entry, as now |
| Late restart (`wield_tests.rs:129-134`) | `redrawn` → `restart` sets `previous_time = −2·SLACK`; `late_restart` keeps it through `begin_tick` (`clip_clock.rs:139-141`) | Not `Unavailable`; `Reached` again, as now |
| S04 retarget regression (`npc_equipment_runtime_tests.rs:320-446`) | `draw_c` restarts at entry; `drawn_c` at 0.5 is ahead every tick until tick 30, where `previous + SLACK < 0.5 ≤ time + SLACK` | Unchanged: ticks 1–29 `Pending` with the source kept, `Reached` at tick 30 |
| Runtime 269, queue-stage 46, wield 98-118, 138-160, 163-203 | Events still ahead when read, a loop, or a missing event | Unaffected |
| `wield_tests.rs:90-93` and `125-128` | Each calls `wield_event` again on the same one-shot after `Reached` and asserts `Pending`; with `previous = 0 ≥ event 0`, the fix returns `Unavailable` | **Breaks** |

The two broken assertions describe a state production never reaches: the swap clears the source, so an owned source is never read after its `Reached`. Change both to expect `Unavailable` ("past-event one-shot, timer fallback").

Add regressions:
- (a) a `wield_tests` case: entry into a second wield activity sharing a one-shot state after its event gives `Unavailable`.
- (b) an AI runtime case: `drawRifle → drawPistol` on a shared one-shot state, retargeted mid-raise, swaps on the lower's timer, raises fully, and never holds.

The alternative of restarting a shared clip on wield entry would change the "Activities sharing a state share its clip" contract (entity_model §7c) and needs the owner. The timer fallback needs no contract change.

### 🟢 Nits
**S06-CV-03** — `crates/ai/src/clip_clock/wield_tests.rs:163,187-191`. The name `npc_equipment_wield_clip_missing_event_owner_or_clip_uses_timer_fallback` covers a test that also asserts that `brain.clip_clock.redraw = true` gives `WieldEvent::Pending`. That is a hold, not a fallback. testing_guide §3 asks names to describe the exact behavior. Rename it (e.g. `…_falls_back_and_redraw_holds`) or move the redraw assertion into its own test. The test is referenced by name at plan.md:113/126 and proof-map.md:80/93, so a rename must update those links.

## Comment drift
🟢 **S06-CV-02** — `crates/ai/src/clip_clock/wield.rs:24-26`: "The caller retains this exact activity entry as source until the swap, clearing it on exit/re-entry, step retarget, down/held or foreign flinch."
- The caller (`npc_equipment.rs:43-58`) also clears on `outcome.graph_reseated`.
- It clears on any `clip_clock.interruption != Interruption::None`, not only a flinch.
- `settle_switch` (`switching.rs:143-145`) also clears on an `Unavailable` read.

Suggested wording: "…clearing it on exit/re-entry, graph reseat, step retarget, down/held, a foreign switch, or an `Unavailable` read."

🟡 (part of CV-01) — `wield.rs:16-17`: the `Pending` doc implies the event is still reachable, but the code also returns `Pending` for a past-event one-shot. Fix it with CV-01.

Everything else checked agrees with the code:
- the `Unavailable` and `Reached` docs
- the `warn_unclipped_wields` scope comment against `warn_unclipped_moments`
- `wield.rs:48` ("Held/down sources use timer fallback at the caller before this read") against `lifecycle.rs:196-198` and `npc_equipment.rs:40-42`
- both test-file headers
- the queue-stage assertion messages against E-34 (`research.md:125`, `plan.md:423`)

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/clip_clock/queue_stage_timing_tests.rs | +211/−0 | +0/−0 | 1-211 (complete) |
| crates/ai/src/clip_clock/wield.rs | +129/−0 | +0/−0 | 1-129 (complete) |
| crates/ai/src/clip_clock/wield_tests.rs | +252/−0 | +0/−0 | 1-252 (complete) |

**Required context read:**
- context/lib/index.md 1-216, development_guide.md 1-454, testing_guide.md 1-272 (all complete)
- entity_model.md 321-436 (§7c complete)
- E10 brief index.md 1-426 (complete)
- research.md 1-265 (complete)
- plan.md 1-626 (complete)
- proof-map.md 1-169 (complete)
- task6-lifecycle-notes.md 1-17 (complete)

**Producers and consumers read outside scope:**
- crates/ai/src/clip_clock.rs 1-944 (complete)
- crates/ai/src/npc_equipment.rs 1-109 (complete)
- crates/ai/src/weapon_controller/switching.rs 1-197 (complete)
- crates/ai/src/weapon_controller/lifecycle.rs 150-219
- crates/ai/src/brain_programs/equipment.rs 100-147
- crates/entities/src/registry/npc_equipment/switching.rs 1-140
- crates/entities/src/components/brain/clip_clock.rs 1-170
- crates/entities/src/components/brain.rs 1080-1119
- crates/sim/src/sim/weapon_stage/switching.rs 17-75
- crates/sim/src/sim/reload.rs 89-114
- crates/ai/src/apply.rs 630-774
- crates/ai/src/graph_eval.rs 327-377
- crates/foundation/src/data_descriptors/types/behavior.rs 95-230, 364-370
- crates/ai/src/brain_programs.rs 180-219
- crates/ai/src/lib.rs 630-650
- crates/ai/src/clip_timed_test_fixtures.rs 20-463
- crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs 1-135, 269-445
- crates/ai/src/clip_clock/queue_resource_tests.rs 1-110
- docs/scripting-reference.md 660-690
- sdk/lib/data_script/entity_references.ts 150-185; entity_references.luau 170-195
- content/dev/scripts/equipment-surface.ts (grep of animation/wield lines)
- crate-wide greps for `clear_npc_wield_source`, `source = None`, `begin_npc_equipment_switch(` and clock `time`/`previous_time` writers (test files excluded)

## Reading gaps
- **entity_model.md §2 and §4: not read.** The three scoped files do not touch the weapon vocabulary or level-entity data.
- **scripting.md §2, §11, §12 and hot reload: grepped only** (lines 91, 281, 750, 821, 844). Explicit-`at` validation lives in the parser and SDK, outside S06; the twin SDK paths were spot-read.
- **networking.md: not read.** S06 has no wire or version-gate surface.
- **resource_management.md §7: not read.** Clip events reach S06 only through `read_clip`, which I read.
- **clip_timed_actions.rs: grepped only** (the event-name check for `Wield`).
- **npc_equipment_runtime_tests.rs: partial.** 136-268 and 446-629 not read beyond test names.

## What's done well
- `wield_event` takes `&BrainComponent`, so it cannot mutate attack latches. A test checks this with a full clone compare plus a zero-allocation probe.
- Warning parity with `warn_unclipped_moments` is close: same class fallback, variant scope, by-index-or-name clip read and key shape, under a separate prefix so a wield never suppresses an attack's warning.
- Window tests derive their expected ticks from the drawn phase (`loop_pass_ticks`, `instance_phase`) instead of restating them. The rate test checks both a constant rate and a change on the previous pose.
- Queue-stage tests run real full ticks with pre-AI and post-AI effects and the real end sweep. They pin E-34 for down, pickup and death in both orders.

## Self-check
- CV-01's eight steps were each re-checked against the cited source lines: admission mid-raise, the entry path that skips the restart, source installation, the `Pending` reads, the timer gate, and every writer that clears the source.
- The owner basis comes from a full read of the brief, research, plan and proof map. No text in them permits the hold, and the texts nearest to it are cited.
- The misfire analysis follows `restart`, the `late_restart` handling and the S04 regression's tick sequence. It names the two helper assertions that break.
- CV-02 and CV-03 quote live text.
- No already-resolved finding is re-reported. S04-CT-01 concerned old-entry invalidation, a different path.
- **No tests, Cargo builds or other commands that change state were run.** All claims are from reading source and documents. No file was written by this reviewer.
- I used no memory facts.
