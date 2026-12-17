# S06 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
approve_after_fixes. I traced the flow end to end:
- `compute` runs `begin_tick` and then `settle`.
- `apply_switches` calls `wield_event` twice: once for a new request (before `request_graph_switch`) and once for a retained source.
- `settle_switch` calls `advance_switch(0, event)`.
- On the next tick, `weapons.begin_tick` clears the source for down or held NPCs and runs `advance_switch(dt)`.

The paths below all match the brief: the event at 0, loop passes, the redraw hold, a late restart, a missing event, owner or clip falling back to the timer, the down/held/death ordering, and the warn-once diagnostics. There is one state-machine gap. The brief says a lower ends at the clip event "else when the lower's timer expires". When the event can no longer come on the current clock, neither path ends the lower.

## Code findings
### 🟡 Should fix
**S06-CT-01** — crates/ai/src/clip_clock/wield.rs:52-56

```rust
if reached(clock.previous_time, clock.time, f64::from(event), facts) {
    WieldEvent::Reached
} else {
    WieldEvent::Pending
}
```

**Sequence.** Take two `wield` activities that share one one-shot state, which is ordinary authoring (one generic draw clip):

```
drawPistol: { animation: "draw", action: { wield: pistol } }
drawRifle:  { animation: "draw", action: { wield: rifle } }
row drawPistol → drawRifle when wields(pistol) && far
```

"draw" is a 0.6 s one-shot with `swap` at 0.3 s; `raiseMs` is 100.

1. drawPistol is entered and the clock restarts at 0. The hand swaps at 0.3 s and the raise ends at about 0.4 s.
2. On the next decide (clip time about 0.45 s), the row into drawRifle is taken. A switch from the pistol is allowed, so the row is not skipped.
3. `settle` → `sync_drawn_state` sees the same state and returns early without restarting (clip_clock.rs:574):
   `Some((base, variant)) if brain.clip_clock.tracks(base, variant.suffix()) => return,`
4. Apply's draw gets `SwitchResult::AlreadyInState` (apply.rs:694-696), so the mesh does not restart either.
5. `apply_switches` accepts the request with `source {depth, "swap"}`. `wield_event` tests the window (0.45-dt, 0.45] against an event at 0.3. It is not reached, so the result is Pending, not Unavailable, and the source is kept.
6. On every later tick the clock only grows past 0.3 and the 0.6 s end, so the result stays Pending.
7. `begin_tick` → `advance_switch(dt)` sees the lower expire. But the swap condition (switching.rs:117-118) is
   `if outgoing_missing || event || (expired && timer_only)`
   and `timer_only` is false because the source is still `Some`. No swap happens.
8. None of the invalidations at npc_equipment.rs:44-55 fire: no re-entry, no reseat, no flinch, no interruption.

**Expected:** the brief (index.md:36) and entity_model §7c say the hand swaps at the clip event, "else when the lower's timer expires". A clip that cannot reach the event again is like a clip without it.

**Actual:** the lower is parked forever while the NPC stays in drawRifle.
- Its exit row `wields(rifle)` can never become true.
- A row back is skipped mid-switch.
- No wieldable weapon's attack is available.
- The NPC holds lowered with a target in view, which acceptance rows A-279/A-342 rule out ("never left lowered").

The same happens for any `wield` activity whose one-shot state matches its predecessor's, with clip time already past the event. No test covers entering a `wield` activity on a state the clock already tracks.

**Proposed fix:** in `wield_event`, after the redraw hold, return `Unavailable` (timer fallback) for a non-looping clip whose window already opens at or past the event:

```rust
!facts.looping && clock.previous_time + CLIP_TIME_SLACK >= f64::from(event)
```

when the event is not reached this tick. Why this is safe:
- `settle_switch` already turns `Unavailable` into "clear the source and let the timer end the lower".
- `restart`/`redrawn` reset `previous_time` below the start, so the event-at-0 and late-restart cases still read Reached.
- After a swap the source is cleared, so the source is never read again.

Add a regression test: two `wield` activities sharing a one-shot state, with a direct row between them, asserting the swap on the lower's expiry tick.

The fix fits the brief's "else timer" clause. If the owner would rather restart the clip on `wield` entry, that would change the shared-state rule in §7c and is an **owner decision**.

## Comment drift
- 🟢 **S06-CT-02** — crates/ai/src/clip_clock/wield.rs:22-25:

  ```
  /// Read after `settle`, which synchronizes the drawn state and its entry
  /// window. ... clearing it on exit/re-entry, step retarget, down/held or foreign flinch.
  ```

  - `settle` opens no window tied to the `wield`'s entry. On a shared state the window carries on from the predecessor's clip time (see CT-01).
  - The caller also clears the source on:
    - a graph reseat (npc_equipment.rs:49),
    - any non-`None` `Interruption`, including a failed own switch (npc_equipment.rs:54),
    - an `Unavailable` read (switching.rs:143-145).

  Say "the clock's current window" and list all the clearing cases.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/clip_clock/queue_stage_timing_tests.rs | +211/−0 | +0/−0 | 1-211 (all) |
| crates/ai/src/clip_clock/wield.rs | +129/−0 | +0/−0 | 1-129 (all) |
| crates/ai/src/clip_clock/wield_tests.rs | +252/−0 | +0/−0 | 1-252 (all) |

**Required context read:**
- context/lib/index.md (all)
- development_guide.md (all)
- testing_guide.md (all)
- entity_model.md §7c (321-436)
- E10 index.md (all)

**Producers and consumers read outside scope:**
- crates/ai/src/clip_clock.rs: 1-944 (all)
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
- crates/entities/src/components/animation/transitions.rs: 45-48, 94-97, 214-235
- crates/foundation/src/data_descriptors/types/behavior/clip_timed_actions.rs: 1-140, 313-318
- crates/sim/src/sim/tick.rs: searched for the touch and AI order (touch at 478, before `run_ai` at 557)
- content/dev/scripts/equipment-surface.ts: 60-140

## Reading gaps
- plan.md (625 lines with very long lines): searched only, for wield, clip-event and S06 test references. Later dated entries were not read in full.
- proof-map.md: searched only, rows A023, A033, A036, A038, A044 and A045.
- research.md: not read.
- scripting.md §2/§11/§12, networking.md and resource_management.md §7: not read. This flow does not cross them.
- entity_model.md §2 and §4: not read.

**Open questions (not findings):**
- A knockback that leaves the NPC inside its `wield` activity plays the airborne clip as its own draw, so the clip source is not cleared. The swap can then land on the clip clock while `jump_loop` is showing. This matches "while the NPC stays in that activity", but the owner may want a launch to drop the clip source, as it closes an attack's latch.
- `Unavailable` permanently ends clip timing for that switch. That covers a travel variant that lacks the event for a single tick, and a model not yet loaded on the entry tick. This seems consistent with "drawn clip cannot time it", but it differs from attacks, which re-read every tick.

## What's done well
- `wield_event` is a pure read. The test pins that it allocates nothing and does not mutate the attack clock.
- It reuses `reached`, so the event-at-0, late-restart and loop-pass windows behave exactly like attack moments.
- The wield warnings use their own key prefix and run before the attack early return, so graphs with only `wield` activities still warn. A default `swap` stays silent.
- The queue-stage tests drive the real full sim tick with pre-AI and post-AI effect callbacks and the real death sweep. They pin down three ordering facts:
  - the switch advance runs before the AI stage;
  - a post-AI effect swaps on the next tick;
  - the death settles after a lower that ends on its tick.

## Self-check
- Every quoted line was re-read from live code at e9f3cdbd3.
- CT-01's sequence follows:
  - the `tracks` early return (clip_clock.rs:574),
  - `AlreadyInState` with no mesh restart and no AI use of `restart_animation_clip`,
  - the swap condition, which requires `timer_only`,
  - the invalidation list, which misses this case.
- No tests, builds or Cargo commands were run; there is no runtime evidence. Nothing was written to disk.
