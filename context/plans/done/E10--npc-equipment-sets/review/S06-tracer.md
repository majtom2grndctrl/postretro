# S06 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (no overlay on these paths).

## Verdict
**request_changes.**

I traced the full flow:
- `compute` → `begin_tick`/`settle`
- `apply_switches` → `wield_event` (for a new request and for a kept source)
- `settle_switch` → `advance_switch`
- the next tick's `weapons.begin_tick`, which handles down, held and death

Most paths match the brief:
- an event at 0, loop passes, the redraw hold and a late restart
- missing event, missing owner or unresolved clip all fall back to the timer
- pre-AI and post-AI down, pickup and death ordering
- the explicit-`at` warning fires once and a default `swap` stays silent

One state-machine gap remains, and the owner ruled it a co-op bug. A `wield` entered on a one-shot state the clip clock already tracks can find its event already behind it. The swap then waits for that event indefinitely, and nothing falls back to the lower's timer. The NPC is left lowered.

There is also one owner-decision item: a knockback inside a `wield` activity.

## Code findings

### 🔴 Must fix

**S06-CT-01** — crates/ai/src/clip_clock/wield.rs:52-56

```rust
if reached(clock.previous_time, clock.time, f64::from(event), facts) {
    WieldEvent::Reached
} else {
    WieldEvent::Pending
}
```

**Root cause:** the clip window is not per entry. Entering a `wield` activity whose animation state the clock already tracks restarts nothing:
- `sync_drawn_state` returns early: `Some((base, variant)) if brain.clip_clock.tracks(base, variant.suffix()) => return,` (clip_clock.rs:574).
- Apply's draw gets `SwitchResult::AlreadyInState` (apply.rs:694-696). No AI code calls `restart_animation_clip`.

This is the documented shared-clip rule: "Activities sharing a state share its clip" (entity_model.md:428). Once a one-shot clip's time passes the event, `wield_event` returns Pending for good. Pending keeps the source (npc_equipment.rs:105-106), and the lower ends only on
`if outgoing_missing || event || (expired && timer_only)` (weapon_controller/switching.rs:117-118)
with `timer_only = switch.source.is_none()` (:104). The expired lower therefore never swaps. None of the invalidations at npc_equipment.rs:44-55 fire: no re-entry, reseat, flinch or interruption.

**Sequence A — two `wield` activities sharing a generic one-shot draw clip, row taken after the raise.**
- Setup: `drawPistol` and `drawRifle` both use `animation: "draw"` (0.6 s one-shot, `swap` at 0.3 s). Row `drawPistol → drawRifle when wields(pistol) && far`. Pistol `raiseMs` is 100.
- t=0: `drawPistol` is entered; the clock restarts at 0. The swap fires at 0.3 s; the raise ends at about 0.4 s.
- The next decide (clip time about 0.45 s) takes the row. It is not skipped: the rifle is neither being lowered, being raised nor the target.
- `drawRifle` is entered with no restart. The request is accepted with source `{depth, "swap"}`. The window (≈0.43, 0.45] does not contain 0.3, so the result is Pending.
- From then on the clock only moves past 0.3 and past the 0.6 s end, so the result stays Pending. `begin_tick` sees the lower expire, but `timer_only` is false. No swap ever happens.

**Sequence B — retarget during raise.** This is the case the coordinator asked about; it is allowed by E-20 (research.md:111) and acceptance row A047 (index.md:295).
- Setup: `drawB` and `drawC` share the "draw" one-shot (`swap` at 0.3 s). B's `raiseMs` is 300.
- `drawB` swaps at 0.3 s. B is raising, the target is cleared at the swap, and the hand is B.
- At about 0.35 s a row from `drawB` into `drawC` is taken. C is neither the weapon being lowered, the one being raised nor the target (index.md:39).
- `request_graph_switch` accepts the request: the player's mid-raise rule lowers B for its full `lowerMs`. `already_lowering` is false, so `advance_switch` runs. The source is now `drawC`'s entry.
- The clock continues from about 0.35 s, past the 0.3 s event. From here it plays out as in Sequence A: Pending forever, B parked in its lower.

**Outcome in both sequences:**
- `drawRifle`/`drawC` exits only on `wields(...)`, as in the brief's example `drawRifle: [{ to: "snipe", when: wields(rifle) }]`, which never becomes true.
- A row back to the outgoing weapon's activity is skipped mid-switch.
- No wieldable weapon's attack is available (index.md:41).
- The NPC holds lowered while its target is in view.

**What the code contradicts:**
- The swap is at the event, "else when the lower's timer expires" (index.md:36); E-33 says the same (research.md:124, "else the lower's timer ends it").
- "the NPC is never left lowered" (E-22 research.md:113, E-26 :117; acceptance index.md:279, :342).
- Owner ruling, 2026-12-11 (research.md:191): "a `wield` activity whose switch cannot complete reads as left. A companion frozen weapon-down is a visible co-op bug."

**Why 🔴:** this hangs an NPC indefinitely on valid, ordinary content: one generic draw clip shared by several `wield` activities, with E-20's mid-raise retarget. The owner explicitly ruled this outcome a bug.

**Coverage gap:**
- The S04 retarget regression (`npc_equipment_runtime_graph_retarget_keeps_new_clip_owner_and_captured_lower`) uses distinct states, `draw` and `draw_c` (npc_equipment_runtime_tests.rs:325-328).
- `npc_equipment_runtime_reenter_same_owner_after_lower_expiry_uses_timer_not_old_event` leaves through `idle`.
- No test enters a `wield` activity on a state the clock already tracks.
- Neither research.md, plan.md, proof-map.md nor task6-lifecycle-notes.md addresses shared clip states. The notes say ownership is per entry ("A graph switch owns the exact graph/path activity entry", task6-lifecycle-notes.md:11), but the clock it reads is not.

**Proposed fix (no Decision change).** In `wield_event`, after the `clock.redraw` hold and before the reached test, return `WieldEvent::Unavailable` for a non-looping clip whose window already opens at or past the event:

```rust
!facts.looping && clock.previous_time + CLIP_TIME_SLACK >= f64::from(event)
```

- `settle_switch` already turns Unavailable into "clear the source and let the timer end the lower". The brief's own fallback covers this.
- `restart`/`redrawn` reset `previous_time` below the start, so the event-at-0 and late-restart cases still read Reached.
- The tick that reaches the event still swaps, and that clears the source.

Add regressions for Sequences A and B. Each must assert that the swap lands on the lower's expiry tick and that a full incoming raise follows.

The alternative is to restart the clip on `wield` entry. That would replay a draw on a shared state and change the §7c shared-state rule, so it is an **owner decision**, not this fix.

### Owner decision

**S06-CT-03** — crates/ai/src/npc_equipment.rs:44-55 (the invalidation set) and crates/ai/src/clip_clock/wield.rs:47-51.

**The brief's premise.** The brief treats a knockback as one way of leaving a `wield` activity:
- "So a switch whose activity is left early, by a flinch, a knockback or a row, still completes" (index.md:36).
- Acceptance: "A `wield` activity left before its clip reaches `swap`, by a flinch, a knockback or a `"*"` row, still swaps the hand when the lower's timer expires" (index.md:279).

**What the engine does.** A knockback launch does not leave an activity:
- No graph-evaluation path exits on a launch (no `launch` reference in graph_eval or behavior_step).
- §7c lists "a knockback launch" separately from "Leaving first" (entity_model.md:429).
- For attacks, the launch only closes the moment latch (clip_clock.rs:247-251).
- The `wield` source is not cleared on a launch. The invalidation set is `graph_reseated || entry_depth <= source.depth || flinched || interruption != None`. The airborne clip is the brain's own draw (apply.rs:684-690 sets `Interruption::None`), so it trips none of them.

**Sequence.**
- Setup: an NPC is in `drawRifle` ("draw" one-shot, `swap` at 0.8 s, `lowerMs` 200). Its path has no `staggerTo`.
- At about 0.3 s, a rocket splash knockback with no impact animation launches it.
- The lower expires at 0.2 s and waits on the clip, as designed while it stays in the activity.
- While airborne, the mesh shows `jump_loop`. The clock keeps advancing on "draw" at rate 1 (clip_clock.rs:133-135).
- If it stays airborne more than about 0.5 s, the hand swaps mid-air at the clock's 0.8 s mark, while no draw clip is shown.
- If it lands first, apply's own switch back onto the tracked "draw" calls `redrawn` (apply.rs:676, 684-686, 753-754). The clock restarts at 0, and the swap lands 0.8 s after landing.
- In both branches the swap comes well after the lower expired, not "when the lower's timer expires" as A-279 states. No test covers a knockback: proof-map A031/A044 list only re-entry, step retarget and missing-owner tests.

**Why this is an owner decision.** Under the literal Decision text ("while the NPC stays in that activity and is neither down nor held", index.md:36), the code is consistent. Under A-279's premise that a knockback leaves the activity, it is not.

**Recommendation:** treat a launch like a flinch for clip ownership, i.e. add `launch::launched(&outcome.brain.launch)` to the invalidation at npc_equipment.rs:49-54. This matches the attack-latch precedent and A-279 as written. Otherwise, amend the brief to say an in-activity knockback keeps clip timing.

### Dropped: open question 2 (Unavailable permanently ends clip timing)
`wield.rs:44-46` returns Unavailable when the drawn clip does not resolve or lacks the event. `npc_equipment.rs:105` → `switching.rs:143-145` then clears the source for the rest of that switch. Attacks instead re-read every tick (clip_clock.rs:173-174) and fire "as without `at`".

I dropped this because the brief makes the timer the single fallback for any clip that cannot time the swap:
- "Either way the lower's timer ends the lower" (index.md:38).
- "else when the lower's timer expires" (index.md:36).
- "the hand swaps at the clip's `swap` event, else at the lower/raise boundary" (research.md:181).

No contract text asks for clip timing to resume once a variant or model becomes able to time it. A travel-variant switch restarts clip time anyway (entity_model.md:428). The result is a timer-timed swap, never a hang. Not a finding.

## Comment drift
- 🟢 **S06-CT-02** — crates/ai/src/clip_clock/wield.rs:22-25:

  ```
  /// Read after `settle`, which synchronizes the drawn state and its entry
  /// window. ... clearing it on exit/re-entry, step retarget, down/held or foreign flinch.
  ```

  - `settle` opens no entry window for a `wield`. On a shared state it continues the predecessor's clip time (CT-01).
  - The caller also clears the source on a graph reseat (npc_equipment.rs:49), on any non-`None` `Interruption` including a failed own switch (:54), and on an Unavailable read (switching.rs:143-145).

  Reword to "the clock's current window" and list every clearing case.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/clip_clock/queue_stage_timing_tests.rs | +211/−0 | +0/−0 | 1-211 (all) |
| crates/ai/src/clip_clock/wield.rs | +129/−0 | +0/−0 | 1-129 (all) |
| crates/ai/src/clip_clock/wield_tests.rs | +252/−0 | +0/−0 | 1-252 (all) |

**Required context read in full:**
- context/lib/index.md (1-216)
- development_guide.md (1-454)
- testing_guide.md (1-272)
- entity_model.md §2 (21-118), §4 (159-183), §7c (321-436)
- E10 index.md (1-425)
- research.md (1-266)
- plan.md (1-625)
- proof-map.md (1-169)
- task6-lifecycle-notes.md (searched for clip, swap, knockback, launch and shared; matching lines 5, 11, 12, 17 read)

**Producers and consumers read outside scope:**
- crates/ai/src/clip_clock.rs: 1-944
- crates/ai/src/npc_equipment.rs: 1-109
- crates/ai/src/weapon_controller/switching.rs: 1-197
- crates/ai/src/weapon_controller/lifecycle.rs: 130-239
- crates/ai/src/lib.rs: 600-848
- crates/ai/src/apply.rs: 525-764
- crates/ai/src/compute.rs: 290-329, 560-619, 680-719, plus a search for early exits in 330-586
- crates/ai/src/brain_programs.rs: 170-229
- crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs: 1-330, 524-564
- crates/ai/src/clip_clock/queue_resource_tests.rs: 60-104
- crates/sim/src/sim/weapon_stage/switching.rs: 31-72
- crates/sim/src/sim/reload.rs: 89-109
- crates/entities/src/components/brain/clip_clock.rs: 140-159
- crates/entities/src/components/animation/transitions.rs: 45-48, 94-97, 214-235, plus a search for `restart_animation_clip` callers (tests only)
- crates/foundation/src/data_descriptors/types/behavior/clip_timed_actions.rs: 1-140, 313-318
- crates/sim/src/sim/tick.rs: searched for the touch and AI order (touch at 478, before `run_ai` at 557)
- crates/ai/src graph_eval and behavior_step: searched for `launch` (no hits)
- content/dev/scripts/equipment-surface.ts: 60-140

## Reading gaps
- scripting.md §2/§11/§12, networking.md (snapshot ordering and version gates) and resource_management.md §7: not read. This flow (the clip-clock `wield` read, the switch settle, and stage timing) does not cross them. The clip-event facts it uses come from entity_model.md §7c.
- task6-lifecycle-notes.md: only the lines matching the search were read, not the whole 17-line file.
- No other gaps.

## What's done well
- `wield_event` is a pure read. The test pins that it allocates nothing and does not mutate the attack clock.
- It reuses `reached`, so the event-at-0, late-restart and loop-pass windows behave exactly like attack moments.
- The wield warnings use their own key prefix and run before the attack early return, so graphs with only `wield` activities still warn. A default `swap` stays silent.
- The stage tests drive the real full sim tick with pre-AI and post-AI callbacks and the real death sweep. They pin down three ordering facts:
  - the switch advance runs before the AI stage, and pickup (touch) also runs before AI;
  - a post-AI effect swaps on the next tick;
  - the death settles after a lower that ends on its tick.

## Self-check
- Every quoted line was re-read from live code at e9f3cdbd3. Every contract quote was re-read from index.md, research.md, plan.md, proof-map.md and entity_model.md.
- CT-01's two sequences follow:
  - the `tracks` early return (clip_clock.rs:574);
  - `AlreadyInState` with no mesh restart;
  - acceptance of a retarget mid-raise (E-20; the S04 caller path);
  - the swap condition, which requires `timer_only`;
  - the invalidation list, which misses this case.
- CT-03 follows the own-draw airborne path and the redraw restart in apply.rs, and the absence of any launch-driven graph exit.
- Dropping open question 2 rests on index.md:36/38 and research.md:181.
- The CT-01 severity change (🟡 → 🔴) rests on research.md:191.
- No tests, builds or Cargo commands were run; there is no runtime evidence. Nothing was written to disk.
