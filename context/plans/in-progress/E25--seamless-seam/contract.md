# E25--seamless-seam — builders' contract

Agreed 2026-12-28 by the executor and an independent reviewer · read at `4956a6596` · binds Tasks 9, 9b (prediction), 10, 12, 13, 13b, 14, and 15 where it names co-op.

What each task may assume of the others at the moment between two levels. `index.md` and the hub bind over this file; where they disagree with it, they win and this file is wrong. A name marked **new** does not exist yet. Every other name was opened at the commit above.

## 1. One owner per kind of state

Four holders. None mirrors another's state.

| Holder | Owns | Never holds |
|---|---|---|
| `LevelLoads` (`startup/level_loads.rs`) | The one load: generation, `LoadOrder`, `SetBuild`, `ActivePhase`, the `SettleHold`, and through its bundle what B knows of its own seam (`HeldSeam`, §4) | Which of A's seams wants it; waits |
| `SeamPools` (`seam_pools/`) | A's pool sizes, the window release, the fit guard's asks | `Crossing`: its two flags go (Task 12) |
| `LevelSwap` (`startup/lifecycle_swap.rs`) | The stepper, from the swap frame to its last | Anything before the swap |
| `SeamTransition` (**new**, `seam_transition/`, on `App`) | The target, the seam a prefetch belongs to, failure memory, the wait, the queued swap | The load's phase: it names a generation and asks `LevelLoads` |

```rust
pub(crate) struct SeamTransition {              // new
    target: Option<u16>,            // this frame's pick; id-61 record index
    prefetch: Option<Prefetch>,     // the seam and generation of the live beside load
    failed: Vec<u16>,               // seams that never retry before a level change
    wait: Option<SeamWait>,         // the level's one open wait
    queued: Option<QueuedSwap>,     // an evaluation passed; commits at the next drain
    need_released: Option<u16>,     // P52: one release and warning across re-dispatches
}
struct Prefetch   { seam: u16, generation: u64 }
struct QueuedSwap { seam: u16, generation: u64 }
struct SeamWait   { seam: u16, loading_since: Option<Instant>, holders: Holders, activators: Vec<Seat> }
```

A seam is its id-61 record index inside the engine and its `name` at every existing verb that takes `&str`. `SeamStage::record(index)` converts.

## 2. The life of a crossing

States are read, not stored: each is a predicate over the holders.

| State | Holds when | Entered by | Left by |
|---|---|---|---|
| Idle | `target`, `prefetch`, `wait`, `queued` all `None` | install; any end below | a frame's pick |
| Targeted | `target` is `Some`, no `prefetch` for it | `pick_target` | the next redraw boundary's dispatch; a request drained first |
| Loading | `prefetch` names the active `Beside` load, phase `Queued` or `Staged` | `dispatch_prefetch_target` | bundle polled ready; any end |
| Held | same, phase `Ready` | `poll_beside_level_load` returns `Held` | swap; D8; any end |
| Waiting | `wait` is `Some`. Independent of the rows above: a wait outlives its load (P17, P57) | an evaluation's **waiting** row | **ready**; **cancelled**; D8; a level request; suspend |
| Swap queued | `queued` is `Some` | an evaluation's swap rows | the next drain (table below) |
| Swapping | `App::swap_under_way()` is `Some` | `swap_through_seam` | the stepper's last frame; `abandon_level_swap` |
| Converting | the same generation under `LoadOrder::LoadingScreen` | `convert_held_prefetch` (**new**, Task 13) | the loading-screen commit |

**How a beside load ends.** A beside load stops being one in three places: `cancel_active_level_load` (every cancel and failure reaches it, `retire_active_level_load` and the poll's not-Running branch included), `take_held_commit` (the swap), and `convert_to_loading_screen` (**new**). `App::end_prefetch(why)` (**new**, Task 9) is how a caller says why before it cancels. `cancel_active_level_load`, on a beside load nobody declared, records `LevelGone` itself. So no caller list has to be complete (C1).

| `PrefetchEnd` (**new**) | Raised by | The load | Wait | Queued swap | Remembered failed |
|---|---|---|---|---|---|
| `WindowEmpty` | `SeamPools::release` | cancelled | none can be open | cannot exist: the pools keep B while one is queued (`seam_pools/policy.rs`) | no |
| `NoEntryWindow` | `SeamPools::release`; bundle-ready check (P97) | cancelled | holds; reads Failed | none | **yes** |
| `Superseded` | `dispatch_prefetch_target` | cancelled; the next waits on its retirement | another seam's; untouched | none | no |
| `NeedGrowth` | `weigh_pool_changes` | cancelled; refused while a swap is queued (P29) | holds; reads Loading; re-targets | — | no |
| `TierRestart` | `dispatch_prefetch_target`, on a tier that differs | cancelled | holds; reads Loading | cannot exist (§5) | no |
| `Failed(reason)` | `finish_beside_level_failure`; a commit that refuses | already retiring; cancelled on a refusal | holds; reads Failed | cannot exist at the poll (§5); a refusal consumes it | **yes** |
| `LevelRequest` | `drain_level_requests` | cancelled | ends, no event | drops, no **cancelled** (P43) | cleared with the level |
| `Suspend`, `SessionEnd` | `suspend_platform`; leaving a session | cancelled | ends, no event (P39); after a suspend the seam re-admits | drops; the same | cleared |
| `LevelGone` | `cancel_active_level_load`, undeclared | cancelled | holds; reads Loading | drops; the seam re-admits | no |
| `Swapped` | `commit_queued_swap` | taken by `take_held_commit`; nothing cancelled | ended at **ready** | consumed | cleared: B's seams take over |
| `Converted` | `convert_held_prefetch` | kept; order flipped | ended at D8 | none | cleared at B's install |

- **No end touches the wait's clock.** D7's clock table is the whole rule: it starts on a Loading evaluation with the clock stopped, runs while Loading, clears on a Ready evaluation or when the wait ends. A tier restart under a running clock leaves it running.
- **A dropped swap strands nobody.** Its wait ended at **ready**, and a touch seam fires only on entry. So whenever a queued swap drops, its commit refuses, or a suspend ends a wait, while A stays the level, `SeamTransition` marks the seam through `SeamStage::note_newly_armed`. The next tick a touch seam admits its unlatched standing occupants, as a seam armed from disarmed does; a use seam takes the next press. That activation evaluates afresh: a wait opens, or a refused commit's `Failed` takes D8. Only three causes reach this: a suspend, an undeclared cancel, and `swap_through_seam` returning false.
- Device loss has no path in the engine crate. A later handler ends the transition as `Suspend` does.

**One drain, several claims.** `drain_level_requests`, then `commit_queued_swap`, at one redraw boundary:

| Present at the drain | What happens | Queued swap |
|---|---|---|
| A session end or leave | clears the request queue and the transition | drops |
| A script request (`Load`, `Unload`, `HostLevel`) | proceeds; `end_prefetch(LevelRequest)`. It also replaced any D8 request: the queue keeps one load | drops (P12, P43) |
| A classic seam's request (`Seam { held: None }`) | proceeds the same way | drops |
| A D8 request (`Seam { held: Some(g) }`) | converts if `g` is still the beside load, else loads fresh | none exists: one evaluation yields a swap or a D8, never both |
| Only a queued swap | commits if its generation is still the active beside load in phase `Ready`; else drops and the seam re-admits. A commit that refuses ends as `Failed` | consumed |

## 3. Facts that cross a task boundary

One source each. A reader that needs a fact on another frame asks again; it keeps no copy.

| Fact | Owner | Source | Readers | About |
|---|---|---|---|---|
| Eye cells | `EyeCells` (**new**, Task 9), on `App` | today's `SeamPools::player_eyes`, lifted out unchanged: `Viewer::Local` is the eye the frame draws from, `Viewer::Remote(seat)` each other seat's pawn eye; each keeps its last cell neither solid nor exterior (P98) | `pick_target`, `SeamPools` | this frame |
| Target | `SeamTransition::target` | `pick_target(&TargetFacts)` (**new**, pure) | `dispatch_prefetch_target` | this frame |
| B's generation | `LevelLoads` | `start_beside` | `Prefetch`, `QueuedSwap`, `HeldLoad`, every transition event | the load |
| A's seam cells, region, window | compiled id 63 | `SeamWindow::of_level` | `EyeCells` tests, A's walk | the map |
| B's seam facts | `HeldSeam` (**new**, Task 9) inside `WindowedLoad` | built once on the load's pool | everything below | the load |
| Mapped arrivals | none: computed | `mapped_arrivals(seam)` (**new**, Task 9) | settle key, prediction, B's walk, holders | one tick's poses |
| Arrival fits | none: computed | `arrival_fits(&MappedArrival)` (**new**, Task 12): one collision query, only for the host's seat of a seam under evaluation | `read_seam` | this tick |
| Settle key | `SettleKey` (**new**, Task 9) | generation, seam, and the start each local viewer outside the seam settles at | the held drive, the evaluation | one tick |
| Settle answer | B's `LevelStreaming` and renderer set | `held_settled()` (§4, Task 9b extends) valid only for the key the drive last targeted (P55) | the evaluation | the last drive |
| Blind answer | none: computed | `App::seam_sight` (Task 10) | the evaluation | this tick |
| Predicted lights | the renderer, as B's own promotion state | `Renderer::predict_held_promotions` (**new**, Task 9b) | held compose; B's first frame, as unseated candidates | the hold |
| Holders, wait clock | `SeamWait` | the evaluation | log, `transition_wait`, the dump | the last evaluation |
| What a swap keeps | one table beside `release_level`, keyed by `LevelEntry` (**new** table, Task 14) | — | swap, D8, classic unload | the unload |

`session.seat_table` is `Some` on any authority, single player included (`role_state.rs`, `apply_role`), and `None` on a connected client. A client's `EyeCells` holds `Local` alone, which its own pool regrow reads. A frame with no tick refreshes `EyeCells` as any frame. A seat with no pawn has no entry; a dead pawn is an occupant and has one (P13).

## 4. Shapes, by the task that delivers them

Full form at once. A later task adds callers, or a field named here under its own task, never one that changes a meaning.

**Task 9 — loading ahead.**

```rust
pub(crate) struct EyeCells { /* (Viewer, Option<u32>) each */ }
pub(crate) struct TargetFacts<'a> { current: Option<u16>, current_waits_or_queued: bool,
    occupied: &'a [u16],            // regions with an eye in them, map order
    waiting_elsewhere: Option<u16>, // an open wait's seam that does not hold `current`
    failed: &'a [u16] }
pub(crate) fn pick_target(facts: &TargetFacts<'_>) -> Option<u16>;   // the hub's table, first row first

pub(crate) struct HeldSeam { index: u16, stage: SeamStage /* inert */, movers: SpawnStateMovers }
// Task 10 adds `blocked_at_spawn: Vec<bool>` and its build.
pub(crate) struct MappedArrival { viewer: Viewer, body: Vec3, eye: Vec3, yaw: f32, inside_seam: bool,
                                  start: Option<u32> /* map index of its start, when outside */ }
pub(crate) struct SettleKey { generation: u64, seam: u16, starts: Vec<(Viewer, u32)> }   // Eq

impl App {
    fn dispatch_prefetch_target(&mut self);                  // redraw boundary, after the drain
    fn end_prefetch(&mut self, why: PrefetchEnd);
    fn mapped_arrivals(&self, seam: u16) -> Option<Vec<MappedArrival>>;  // None until Held
    fn settle_key(&self, seam: u16, arrivals: &[MappedArrival]) -> SettleKey;
    fn drive_held_level(&mut self, key: &SettleKey);         // RenderPrep, a Running frame
    fn held_settled(&self, key: &SettleKey) -> bool;
}
```

- `HeldSeam` is built with the window, in prep (`coordinator/seam.rs`), so the main thread installs no stage. It drops with the load. Verify `SeamStage` and `SpawnStateMovers` are `Send`; if not, build it at the `Held` poll and keep the owner.
- `mapped_arrivals` is the only code that maps a pose into B before the swap: `SeamSpawnArrival::resolve` on `HeldSeam::stage` for a viewer inside, the bundle's `EntryPoints` for one outside.
- A `SettleKey` names a start only for a local viewer outside the seam while some player is inside it or a wait is open. Otherwise it is the seam's cells alone. The drive derives its `HeldLevelView`s from the key; no camera is compared.
- `drive_held_level` reuses `stream_held_bundle` and `set_held_level_light`. No Running frame does this today.
- Dispatch passes `SetBuild::ThroughSeam`. The tier restart and the Surface Depth compare live here. Writes `transition_prefetch` at dispatch, at ready and inside `end_prefetch`.

**Task 9b — prediction.** After 9, before 12. Two commits.

*First, behaviour-preserving:* lift the pick out of `update_dynamic_light_slots_with_capture_overrides` into a pure function. Everything that method reads becomes a field:

```rust
pub(in crate::render) struct PromotionFacts<'a> {
    camera_position: Vec3, camera_near_clip: f32,
    reachable_cell_aabbs: &'a [(Vec3, Vec3)],        // empty means every cell
    mirror_reach: &'a [(Vec3, Vec3)],
    mesh_receivers: &'a [Aabb], mover_receivers: &'a [Aabb],   // world bounds, mirror-only instances left out
    effective_brightness: &'a [f32], animated_window_brightness: &'a [f32],
    static_states: &'a [PromotedBakedLightState], animated_states: &'a [PromotedBakedLightState],  // incumbents
    frame_dt: f32,                                    // a fade that ends within the step frees its slot before ranking
    spot_capacity: usize, spot_promoted_cap: usize,
    cube_capacity: usize, cube_promoted_cap: usize,   // capacity 0 means no cube pool
    held_mirror_only: &'a [bool],
    prior_spot: &'a [u32], prior_cube: &'a [u32],     // last frame's seats of dynamic lights; empty in the dry run
}
fn pick_promotions(candidates: &ShadowCandidates<'_>, facts: &PromotionFacts<'_>) -> PromotionPick;
// `ShadowCandidates::of(level)` borrows the set's lists, so the pick is tested without a device.
// The pick holds the slots by pool, and the gates and lookup the lifecycle step after it reads.
```

*Then:* `Renderer::predict_held_promotions(&mut self, set: LevelSetId, facts: &HeldPromotionFacts)`, where the engine supplies only what the renderer cannot know: the mapped local eye, the carried players' bounds at their mapped arrival, and the bounds of the placements the swap frame spawns (model-local bounds are in the model cache before the commit, `model_cache.rs`). The engine also gives the settle cells' bounds as the reach, B's movers at spawn and its animated lights' brightness, which the renderer does not hold. The renderer adds B's lights as authored, its own capacities, and no dynamic light. A local player still outside the seam, with nobody inside it, has no arrival, so nothing is predicted until one is.

- **Same facts, same pick.** The first frame and the dry run call `pick_promotions`. Test: a level installed and drawn at a pose, and the same level held with facts built for that pose, choose the same lights.
- **The reach is the settle set's cells**, not a walk from the eye. It is wider than the first camera's, so it over-predicts; the lifecycle below pays for that as play does.
- **B's states run play's lifecycle in whole steps.** Each held frame, after the dry pick, B's states advance as `advance_promoted_baked_state` advances them, with two differences: no fade, and no seat. Picked with its gate passed: weight 1, sticky time refilled. Gate failed: sticky time runs down by the frame's real dt, then weight 0 at once. Not picked: reset. An animated light with no receiver resets at once (`reset_animated_promotion_without_receiver`). Rows stale either way compose under the held cap, after first-time rows; the held phase plans them, which `PlanScope::pending_only` does not do today.
- **A predicted state is unseated:** `weight > 0` with `pool_kind: None`. Play never holds that pair, since an unassigned state resets, so it needs no new field. It takes no slot and fills no depth layer: A owns the pool. Depth fills on the swap frame. The spike read under 0.15 ms of GPU a layer; 9b reports the CPU of the world walks, and the question reopens if that is not small.
- **The first frame seats it. This is new code in the pick.** Today a state without `pool_kind` is no incumbent (`build_slot_incumbents`) and a failed gate keeps a light out of the candidates (`assign_shadow_pool_slots_with_promoted_baked`), so a predicted light the first camera does not reach would get no seat and reset. `pick_promotions` enters an unseated state as a candidate whatever its gate; the lifecycle still reads the real gate. Seated with its gate failed, it keeps weight 1 while its sticky time runs, then fades as any light in play. The first frame's whole step cannot zero it before ranking: `promoted_incumbent_reaches_zero` needs `pool_kind` and no sticky time, and a predicted state has neither. Only a light the pool refuses resets, and that light's rows recompose (P109). A light the frame promotes that prediction missed starts whole.
- **What the settle asks.** No row of the key's set awaits its first compose, as today, and the row-passes stale for B's current weights, added lights and dropped ones alike, number at most `SWAP_ROW_PASSES` (**new**; starts at `HELD_ROW_PASSES_BESIDE`, sized at the window gate). That many on a swap frame is an ordinary frame.
- **Pacing is bounded.** Sticky time lets a light flip at most once each way in `STICKY_SECONDS`, and a flip costs that light's rows once. B stays ready while they fit in the cap; when they do not, the door waits the frames they take.
- **A's seats must not reach B's first pick.** The pools' `slot_assignment` is indexed by the running level's candidates and the frame passes it to the pick as `prior_spot` and `prior_cube`, last frame's seats. Only `clear_shadow_seats` empties it, and no swap path was seen to call it. 9b checks, and clears at the swap if not.
- Direct only. No weight fires the indirect pass or a mover trigger.

**Task 10 — blind check.** Pure; holds no state.

```rust
pub enum Blind { Blind, Sees { cell: u32 }, Capped, NoReach, EyeNotInOpenCell }             // postretro_visibility
pub(crate) struct SeamSight { running: Blind, held: Blind }                                 // is_blind(): both sides Blind
impl App {
    fn live_doors(&self) -> Option<LiveDoors>;                 // once an evaluation, after the last tick
    fn seam_sight(&self, seam: u16, arrival: &MappedArrival, doors: &mut LiveDoors) -> Option<SeamSight>;   // each player inside
}
```

`None` means it cannot be told, which is not blind. `HeldSeam::blocked_at_spawn` is built with the load. It counts a sealing mover closed only with two or more waypoints and not `start_on_spawn` (`holds_shut_from_start`, shared with the compiler's warning). A mapped eye whose cell is outside B's seam cells is `Sees` (P100). `eye` is the one place U4 widens.

**Task 12 — activation, waits, events.**

```rust
pub(crate) enum PrefetchReading { Failed, Loading, Ready }
pub(crate) enum Holder { NotReady, BlockedArrival, Eye { viewer: Viewer, side: Side }, Npc }   // Holders: sorted set
pub(crate) struct SeamReading { inside: Vec<Viewer>, armed: bool, prefetch: PrefetchReading, holders: Holders }
pub(crate) enum Outcome { Nothing, Cancelled, Waiting, Hold, Swap { ready_event: bool }, Fallback }   // an emptied or disarmed wait is a cancel
pub(crate) fn d7(reading: &SeamReading, wait_open: bool, clock_expired: bool) -> Outcome;      // pure, first row first
impl App { fn evaluate_seams(&mut self, now: Instant); fn commit_queued_swap(&mut self); }
```

- `Ready` needs all of: `Prefetch` names this seam; the load is `Ready`; `held_settled(key)` for this tick's key; `arrival_fits` for the host. Anything else not Failed is `Loading`.
- Blind and clear is `holders` with no `Eye` and no `Npc`.
- The evaluation takes seamless activations; classic ones stay for `pick_seam_level_request`, which takes all today. Split `SeamStage::take_activations` by mode.
- `SeamPools` reads `wait.is_some()` and `queued.is_some()` from `SeamTransition`; `Crossing` and `set_crossing` are deleted here.
- `LevelRequest::Seam` gains `held: Option<u64>`. Task 12 passes `None`: a D8 cancels and loads fresh, correct for a failed prefetch. Task 13 passes `Some`.
- `waiting`, `ready`, `cancelled` push to the post-tick queue from the evaluation. Id 61 goes to version 2 here.

**Task 13 — D8.** `LevelLoads::convert_to_loading_screen(&mut self) -> Option<Box<InFlightLevelLoad>>` (**new**) flips the order, keeps generation and phase. `convert_held_prefetch` unloads A through `unload_level_crossing(Some(seam))`, releases the set build, starts a fresh `SettleHold`, sends relevel and hints (P11).

**Task 13b — observing.** `SeamTransition::dump(&self) -> TransitionDump` (**new**). Reads only; adds no state and no emit site.

**Task 14 — keep.** One table beside `release_level`: every item the unload clears, with `Keep`, `Drop` or `AsClassic` under `LevelEntry::SeamSwap`. D8 is `LoadingScreen` with a seam, as a classic crossing is; no third entry kind.

## 5. Order within a frame

Seam order, host, Running frame N. T is N's last fixed tick.

| # | Step | Reads | Writes |
|---|---|---|---|
| 1 | `drain_level_requests`, `commit_queued_swap` (§2's table) | requests, `queued` | an end, a conversion, or the swap frame |
| 2 | `step_level_swap(before)` | a swap under way before step 1 | a stepper frame |
| 3 | `dispatch_prefetch_target` | `target` from N−1 | supersede, then `begin_level_load_beside` |
| 4 | `poll_beside_level_load` | the load | phase; a failure ends here |
| 5 | Input, then N's fixed ticks | | activations, latches |
| 6 | after T: blocked portals, `evaluate_seams` | poses and movers at T; step 4's phase; N−1's drive | wait, events, `queued`, a D8 request |
| 7 | `script_drain::drain_events` … `pick_seam_level_request` | step 6's events | reactions against A; a classic or script request |
| 8 | eye, visibility; `EyeCells`; `pick_target`; `step_seam_pools` | the drawn eye, pawn eyes, wait and queue | `target`; A's sizes; `end_prefetch(WindowEmpty)` |
| 9 | RenderPrep: A's drains, `drive_held_level`, `predict_held_promotions`, B's drains | this frame's key | B's targets and weights |
| 10 | Render: A's compose, then the held compose under its cap; draw A | | the answer N+1's evaluation reads |

- No tick runs between step 6 on N and step 1 on N+1, so the swap carries T's poses and door state.
- A swap made at step 1 does not step at 2 on the same frame.
- **Nothing between step 6 and the next step 1 can end B but a request, a suspend or an undeclared cancel.** The tier compare and the supersede live in step 3 and the failure poll in step 4, both after the commit; the pools release nothing while a swap is queued. A tier changed on the evaluation's frame therefore swaps, and B runs under the old tier as any running level does: the option has no live effect today.
- **The pick runs once a frame at step 8, not each tick.** Only a frame's last pick was ever dispatched, so outcomes match the hub's table; a frame with no tick still picks.
- **The return prefetch is allowed during the stepper.** `take_held_commit` empties `LevelLoads`, so B's first frame may pick its return seam and step 3 may dispatch it with stages left (P18, P71). The two share nothing but the frame: the stepper keeps its own `CommitWatch`, the new load its own marks. Task 9 checks two shared touches: `make_room_for_held_entities` beside the stepper's reserved slots, and `level_timings` reset by the dispatch. Nothing of B's seams evaluates until the last frame arms them.
- Loading-screen order runs none of steps 2, 3, 6 or 8's pick. A client runs none of 1's swap, 3, 6 or the pick.

## 6. Invariants

| # | Invariant | A test fails when |
|---|---|---|
| C1 | After `cancel_active_level_load`, `take_held_commit` or a conversion returns, `prefetch` names no generation but the active beside load's | any caller of those three leaves a stale `Prefetch`; the test walks every caller |
| C2 | A queued swap commits only its own generation, in phase `Ready` | a prefetch released and re-dispatched between evaluation and drain swaps |
| C3 | Releasing B leaves the wait; no `PrefetchEnd` reads or writes `loading_since` | P17 or P57 loses its wait; repeated tier changes postpone D8 |
| C4 | `SeamTransition` stores no load phase | a field of it holds an `ActivePhase` or a copy of one |
| C5 | Every `PrefetchEnd` has its §2 row | a variant lacks a table test |
| C6 | Only `mapped_arrivals` maps a pose into B before a swap | a second caller of `SeamSpawnArrival::resolve` on a bundle |
| C7 | The settle answer is used only with an equal `SettleKey` | P55: a host stepping out on the evaluation tick swaps that frame |
| C8 | Only `Blind::Blind` lets a seam swap | AC 16: a capped face swaps |
| C9 | Same facts, same pick; prediction takes no slot and writes only B's state | the paired-pose test differs; A's promoted count changes while B is held; B holds a `pool_kind` before its first frame |
| C10 | B's held states follow play's lifecycle in whole steps: a light whose gate fails flips at most once each way in `STICKY_SECONDS`. One the pick drops, or an animated one with no receiver, resets at once | a receiver pacing in and out of a light stales its rows more often; a held weight is neither 0 nor 1 |
| C11 | A swap frame recomposes rows only for lights the pool refused and lights whose facts changed. An over-predicted light keeps its seat and weight | P109's count exceeds those lights' rows; a predicted light out of the first camera's reach resets on the swap frame |
| C12 | No promotion weight fires the indirect pass or a mover trigger | the planner test sees such a row |
| C13 | `Viewer`, never a bare "local player", in `EyeCells`, `MappedArrival`, `Holder` | a two-seat table test cannot name the remote holder |
| C14 | Transition events are written where state changes | 13b adds an emit site |
| C15 | R1 to R4: nothing here ranks or merges two levels' demand | a `SeamTransition` fact other than `queued` reaches `weigh_residency_changes` |
| C16 | A swap that drops or refuses while A stays re-admits its seam; no tier restart meets a queued swap | a suspend between evaluation and drain leaves a standing player with no activation; a tier change on the evaluation's frame drops the swap |

## 7. What each task lets someone try

| After | A player | A designer | An agent |
|---|---|---|---|
| Per-light fix | No slump when a light first casts from a character in a big hall | — | The planner test; `rows` in the rig's frame file |
| 8e | — | The Build Summary's rows, frames and crossing time per seam | The same lines in the build log |
| 9 | Walks toward a seam and nothing stutters; nothing swaps yet | Sees when a prefetch starts, gets ready and is let go, by seam | `transition_prefetch` events with one generation each |
| 9b | — | — | Held frames compose predicted rows; the swap rig's commit frame composes none on the oversized pair |
| 10 | — | The two compiler warnings on a seam that can never be blind | `blind` over a door fixture |
| 12 | **Walks through an airlock in a window, no loading screen.** A door not ready waits | Wires `waiting`, `ready`, `cancelled`; reads each wait's holders in the log | `transition_wait`, `transition_swap` |
| 13 | A door that never gets ready falls back without loading the map twice | — | `transition_fallback` |
| 13b | — | — | `dump { transition: true }`; one reducer line a crossing |
| 14 | A reload, a burn, a shake and a voice carry across | A mod HUD stays up | The keep table's source test |

## 8. The first walkable crossing

9, 9b, 10, then 12 on a minimal airlock pair, built before 12 starts. Single player.

| May wait | Because |
|---|---|
| D8's conversion (13) | `Seam { held: None }` cancels and loads fresh; nobody is stranded |
| The dump and reducer (13b) | events are already written at their sites |
| The keep table (14) | `LevelEntry::SeamSwap` exists; plan.md lists what a crossing lacks until then |
| Remote eyes, relevel timing (15) | every shape carries `Viewer` from the start |

May not be cut: every `PrefetchEnd` row; the wait outside the load; `QueuedSwap.generation`; `SettleKey` equality; activations split by mode. Each is a rewrite for 13 or 15 otherwise.

**The window gate must include the return prefetch.** The horde pair's arrival stands in its return seam's region, so a real crossing dispatches a load on the frame after the swap, beside the stepper. No rig run has measured that.

**It must include a predicted light that the arrival does not need.** That light keeps its slot, then fades as any light does in play, recomposing its rows on each frame of the fade. No run has timed a fade. If it slows the frames after a swap, narrow the dry pick's reach to what the mapped eye can see, and leave the lifecycle alone.

## 9. Rows, pins and code

`plan.md` *AC-to-proof* stands. Only what it lacks:

| Item | Finding |
|---|---|
| P109, "no other row" | Unowned. The per-light fix closes it; name it in the Tasks table |
| Readiness of promoted lights | No task number. Task 9b |
| A's frame time while B is held | Report-only (Manual 3). Owner question |
| `pick_seam_level_request` takes every activation | Against D7's multi-seam table. Task 12 |
| `drain_level_requests` cancels a held B | Against D8's keep. Task 13 |
| A held set plans pending rows only | Blocks predicted rows composing while held. Task 9b |
| Hub: "each fixed tick … picks the prefetch target" | Read as once a frame (§5). Same outcomes; flagged because it reads a hub line loosely |

## 10. Open questions

**Ours, decided here**

| Question | Answer |
|---|---|
| Depth layers for predicted lights | Fill on the swap frame. Reopens only if 9b's CPU figure is not small |
| Settle key before anyone is inside the seam | Seam cells only |
| Whose eye for membership | Today's: the drawn eye for the local viewer, pawn eyes for the rest. Landed pool tests stand |
| Index or name for a seam | Index inside; name at existing verbs and in logs |
| P52's mark | `SeamTransition::need_released`, cleared by the window release |
| The wait's clock | An `Instant` taken per D7's clock table; `evaluate_seams` takes `now` |
| A touch seam after a dropped swap or a suspended wait | Re-admits its standing occupants (§2). P39 forbids only **cancelled**; a new **waiting** may fire after resume. Flagged: it adds an activation the hub does not spell out |
| Does a plain classic seam carry the sky | Read the sky brief before Task 14 writes that row |

**The owner's**

1. **A's frames while B is held.** Recommendation: AC 12's manual row also holds A's frames from dispatch to swap to the limit on the horde pair, and reports them on the oversized pair. A player approaching a door gets the promise a player crossing it has. A designer gets one more reported figure and no new constraint.
