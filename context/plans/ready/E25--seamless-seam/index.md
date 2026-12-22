# E25--seamless-seam

Brief · resumable · Epic 25 U3 · reads: `context/lib/boot_sequence.md` §1 (Settling, Loading screen), §3, §4, §8, §9 · `context/lib/rendering_pipeline.md` §2, §4, §12 · `context/plans/large-map-spatial-residency.md` §Residency budget tiers · `context/lib/resource_management.md` §5.3 · `context/lib/build_pipeline.md` §PRL section IDs, §Custom FGD, §Compiler pipeline · `context/lib/entity_model.md` §7c (Life states and corpses), §7e · `context/lib/networking.md` §Slot lifecycle · `context/lib/ui.md` §1.1 · `context/lib/audio.md` §1, §5 · `context/lib/testing_guide.md` §Resource bounds · hub `drafts/E25--map-transitions/` (Direction, D1–D3, D6–D11, U3, AC 10–21, Invariants, U3 pinned orderings) · read at 1f9cf67

**Sequence:** after U1 (`done/level-load-pipeline/`), U2 (`done/E25--landmark-level-change/`), `done/reflection-probe-streaming/`, and the `streaming-frame-bounds--` briefs (`done/streaming-frame-bounds--lightmap-pool/`, `done/streaming-frame-bounds--sh-pool/`, `done/streaming-frame-bounds--lightmap-and-probes/`). A swap streams two levels through one drain, so a hitch within one map's streaming recurs at the seam (owner, 2026-12-12). U4 and U5 build on it.

## Problem
Owner-raised; Epic 25's third unit. A seam crossing still unloads the current map behind a loading screen, and `mode` `seamless` reaches no runtime code. Engine limits block a crossing without one. Level streaming state exists once per session and is built at commit, so no level can stream until it is the active one. And two levels' streamed pools at full size would not both fit the memory target: one heavy route alone already nears it (`research.md` §6). That overflow is anticipated, not measured; levels are expected to grow (`index.md` §1.1). Last, a commit runs its main-thread stages on one frame. Their cost grows with entity count and mod scripts, so at a seam it would show as a hitch (`research.md` §1).

When done, a player approaching a seamless seam keeps playing while the next map loads behind them. Activating the seam swaps maps on one frame, with no loading screen. The player keeps speed, facing and loadout, and the first frame draws settled light. A door not yet ready holds, and the author can show it waiting. Every level entry, classic ones included, settles before it commits.

## Decisions
- **The hub binds.** D1–D3, D6–D11, the U3 section, AC 10–21, the hub's invariants and the U3 pinned orderings are this brief's contract. A bullet below amends one only where it says so.
- **Every level entry settles before it commits** (owner). A ready bundle holds unpublished while a pre-commit settle streams its presented pose's settle set into the bundle's own pools. The commit then enters Running directly, and Settling as a post-commit state retires.
  - Loading-screen order holds behind its loading tree, keeping the 10 s timeout, the bar's settle share, the abandon rules and the entry log. Seam order settles while A runs, on D7's clock.
  - The presented pose and its settle set resolve before the commit, through one resolver that reads either a bundle, with its movers at spawn state, or the installed level. On a client the pose is its host's spawn-pose hint.
  - The commit resolves the pose again from the installed level. If it differs, the commit's pose is presented, with one warning, and the host resends its hint.
  - Before commit, the settle answers settled once its set is resident: SH clusters installed and awaiting compose, lightmap blocks and probes installed. Compose reads live light and mover state, which exists only after commit.
  - Every commit frame draws. After its ticks, of which a loading-screen commit frame runs none, it dispatches the install-queued `levelLoad` commands, composes the settle set from post-commit state, makes those rows sampleable and draws. A swap's `levelLoad` waits for its commit stepper (below), so the swap frame composes without it.
  - Commit checks run once, when the bundle is ready, before the settle. Past them a load always commits, settled or timed out, unless cancelled. So in the loading-screen order the host sends relevel and spawn-pose hints then, and a client loads while its host settles. A prefetch whose check fails reads failed (D8).
  - A failed read stays a miss, as it is today: it holds the settle until the timeout, then reveals with the miss fallback.
  - Divergence from `boot_sequence.md` §1 ("never straight to Running"): its guarantee, a first complete frame with no sim tick while the player cannot see, is kept; only the state goes.
- **One commit edge.** The hub's Settling exit-effect table becomes the commit edge of both orders:

  | Effect | Loading-screen commit | Seam swap |
  |---|---|---|
  | Input | Suspended; neutral look | Held input and look carry |
  | Accumulator | Re-arms after the commit | Re-arms after the commit |
  | Interpolation endpoints | Held at the presented pose | Held at the arrival eye |
  | Loading screen, splash | End | Nothing to end |
  | Install-queued `levelLoad` commands, level audio | Dispatch on the commit frame | Dispatch on the stepper's last frame |
  | Baked light promoted on the first frame | Full weight | Full weight |
  | Net reveal | Published at commit | Published on the stepper's last frame |
  | Client lead scale | Returns to 1 at a client's commit | No client swaps before U4 |
  | Spawn-pose hint arriving on the first frame | Held to the next drain | Held to the next drain |
  | CPU frame timer | Marks a level change | Marks a level change |
  | Line C, entry log | Commit-edge marks; one entry line | Swap and stepper marks; one swap line on the stepper's last frame |
- **Level streaming state belongs to one load; I/O stays one.** Each loaded set owns its streaming state: demand, targets, settle and retirement, beside the GPU pools it already owns. Commit promotes the bundle's state. Unload, a failed or cancelled load and suspend release only their own, and world-less frames clear none they do not own.
  - Both loads feed one engine-owned read issuer, decode pool and drain budget, ranked: A's mandatory demand, then window resize copies, then B's settle set, then optional work.
  - A frame's installs and window resize copies share today's install cap, so B gets only what A leaves unused, and a slow prefetch makes the door wait. Lightmap repack and compaction, and growth past a level's full bound, stay outside the cap, as today.
  - Streaming time never runs backward for a load, across an unload, an install, a swap or a D8 conversion, since a load now streams before its commit and across its predecessor's unload. A stamp streaming hands the renderer, such as a probe's install fade, stays on the clock the renderer compares it with.
- **Seam window** (owner). Per seam, prl-build compiles a window: the prefetch region's cells and the seam's cells, plus one portal hop. Its bound is the id-51 worst-cell fit restricted to those cells, widened to hold the seam cells' union, which B's settle set needs, per SH, lightmap and mask family. Probe pools stay outside windows at their whole-map bound. A new section carries the window (Wire format). The window is both the prefetch lifetime and the two-level memory domain:
  - Acquire: D3's target table, unchanged.
  - Membership: a player is in a region or window when its eye's cell is. A cell set has no capsule test, so this replaces D11's test for the hub's prefetch region too.
  - A's moves: while B is held and the local eye is in the region or seam cells, A's pools shrink to their window size; once the eye leaves those cells, A regrows to its full bound, so the hop ring is the regrow's margin. A window-sized pool takes today's sizing rule over the window bound, margin and headroom included; a shrink keeps A's session geometry. These moves run ahead of need: one that does not fit waits and retries, and no two moves' steps overlap in the ledger.
  - A's need wins: mandatory demand A cannot place at its current size grows A, as today's net does. If that growth does not fit beside B, B releases with one warning naming the projection, and A grows once B's pools leave the ledger. A need's growth also raises A's window size until B next releases by the window rule, so a shrink never undoes it and the same demand never releases a prefetch twice.
  - B yields: B's pools allocate at its matching seam's window size and grow before commit as its settle set requires, each once it fits. Until then B's settle waits, and so does the door.
  - Release: no player in A's window releases B. That release waits while a wait is open or a swap is queued. This replaces D3's "Current kept" for an unoccupied region and the hub pin "Player leaves the prefetch region".
  - After the swap, or a D8 commit of a held prefetch, B regrows the same way, once the local eye leaves B's region and seam cells.
  - Planned resizes are new for SH, lightmap and mask pools, and none warns. Growth past a level's full bound, and A's need-driven growth with the local eye in A's window, warn as today's net does. A resize keeps the residents current demand needs and copies whole records. It runs one family at a time, at the drain rank above, and may span frames. Its transient peak is that family's old and new pools.
  - Divergence: while B is held, these accept counted mandatory misses, against `rendering_pipeline.md` §4, where mandatory and visible lightmap blocks are never refused and SH mandatory demand is refused only at a device limit or the whole-map cap, and against `large-map-spatial-residency.md`'s no-pop-in rule: a view that outruns A's regrow, a teleport or respawn out of A's window, and residency a planar mirror wants past A's window size, which is optional and which A does not grow for. Each lasts only until B releases or the regrow lands, and is reported; refusing none would leave the two-level peak unbounded. Promotion records the exception in §4.
  - `done/spatial-residency--lightmap-bounded-pool` rejected a shrink for its copy peak and left E25 to price the two-level peak, which the fit guard does.
- **Fit guard** (owner). While two levels' pools coexist, the guard checks each residency change against a fixed 2 GiB design target, the unit the memory ledger reports; promotion corrects `index.md` §1.1's "2 GB". It projects the change's transient peak from the ledger and the compiled bounds.
  - The target is fixed so every device behaves alike. The ledger counts requested bytes, not driver memory, so the guard does not protect a real 2 GB device; it bounds the two-level peak, which nothing else does. Reading the ledger as a control input in player builds diverges from `rendering_pipeline.md` §12 and `done/E20--memory-visibility/`, where it reports and never fails; promotion records that, and records in `large-map-spatial-residency.md` that its per-device tiers replace this figure.
  - The changes: each resize step, B's allocation and growth before commit, and A's need-driven growth while B is held.
  - A change waits until retiring pools, a released prefetch's or an unloaded level's, have left the ledger, so retiring pools never cause a refusal.
  - A refused change never fails the seam: a pair that cannot fit shows as a door wait, which D8 bounds, and the Build Summary names it at build.
  - While a swap is queued, nothing releases B: the swap commits, A's unplaced demand misses until then, and the refusal is logged.
  - Outside that scope, with one level's pools alone in the ledger, nothing is guarded: A's regrow to its full bound, and growth past it, refuse only at device limits and the whole-map cap, as today. A level reached through a seam then plays at the size it would after a loading screen.
- **Window feedback.** The Build Summary prints each seam's window bytes and its side's two-level share: window pools plus whole-load bytes. Window bytes come from one sizing source shared with the runtime, at the larger of the window's two roles, as A's shrink or as B's first pool, so they are never below what the runtime allocates. Device costs both levels share once come off the target first, as one figure for the default shadow tier and resolution. It warns when a side's share exceeds half of what remains, since two such sides cannot fit. Authors tighten seams; the engine does not.
- **Prefetch region.** By default prl-build generates the cells within a portal-graph distance of the seam's cells. That distance covers sustained movement speed over the worst measured time from dispatch to Ready on the slowest target, the Mac 5300M, so a player running straight at the seam arrives as B is ready. An authored `level_seam_prefetch` brush entity names its seam and replaces the generated region for it. The build fails on an unknown seam name, or on two regions naming one seam.
- **Blind check: six-face union.** D6's all-directions walk from an eye is the union of six 90° seeded walks, one per cube face, with the near plane through the eye.
  - A capped walk, an empty reach, or a solid or exterior eye cell reads not blind.
  - Game logic builds the walk's blocked portals after the frame's last fixed tick, by the docked-closed rule the renderer uses.
  - B's side reads B's map data: a sealing mover counts closed when it resolves two or more waypoints and is not `start_on_spawn`.
  - Compiler warnings, per D6: a seam that can never be blind with its sealing movers closed; a seam's sealing mover that cannot spawn closed.
  - A commit-time `levelLoad` that starts a sealing mover of B's seam draws one runtime warning naming it.
- **A live NPC in the seam holds the swap** (owner). An NPC whose death has not settled (`entity_model.md` §7c) and whose capsule overlaps the seam's brush union keeps the seam not clear. A `down` body holds too; whether it can leave that state is the mod's life-state policy. D7's Blind column reads blind and clear, so **waiting** and **ready** cover it, with no timeout. Other non-player entities vanish with A. There is no override key: a cut with enemies present is U6's scripted transition.
- **A blocked arrival holds.** When B's collision, with movers at spawn state, blocks the host's mapped arrival, the seam reads not ready: the wait holds and D8 bounds it. This adds a term to D7's Ready and, for a seamless swap, replaces D4's immediate fallback to player starts with that wait. A remote player's blocked arrival falls back at its classic relevel with one warning, as today.
- **Each wait names its holders.** A wait logs one diagnostic line when it opens and one each time its set of holders changes, naming every current holder: B not ready, a blocked arrival, the eye that sees past the seam, or the NPC in it.
- **The swap commit is a production verb for the beside order.** On the swap frame's request drain it harvests arrivals and unloads A through the seam-carrying path, commits B's swap-frame stages, arrives (D4, D5) and latches (D11), applies the commit edge and starts the commit stepper (below).
  - A seam disarmed between a passing evaluation and its commit still swaps: the evaluation decided, and a disarm governs later activations.
  - D7's multi-seam table replaces U2's frame-end pick for seamless seams; classic seams keep U2's pick.
  - The seam checkpoint save captures U2's record at harvest, before B's `levelLoad`, and writes it after the swap frame.
- **The swap commit steps** (owner). The swap frame commits only what it draws and what its carried players need. A commit stepper runs the rest over the frames after it, under a per-frame time cap. Building B's level state beside A's would need a second of every holder the main-thread commit writes; the session has one of each (`research.md` §1). So the work moves after the swap, not off the main thread.
  - The swap frame runs, in `boot_sequence.md` §3's order: identity, gravity, publish, world mesh, the light bridge, collision, the fog bridge, player starts, the streaming-state promotion, and the arrival (D4, D5). It also dispatches, sweeps and binds every map placement in the settle set's cells. The arrival's view is then complete.
  - The stepper runs §3's remaining stages in order, starting from what the swap frame left: navigation, classname dispatch, the data script and reaction compose, the archetype and model sweeps, progress membership, `levelLoad`, host registration, sprite collections, level sounds and the model-cache sweep.
  - The data script's map queries return what they would at a loading-screen install: a placement the swap frame spawned ahead of its §3 stage stays out of them until that stage.
  - Within each stage, placements go nearest first: in ascending portal-graph distance of their cell from the arrival seam's cells, which prl-build bakes (Wire format). A placement in no cell, or in a cell the order omits, goes last. What spawns late is what is furthest away.
  - A unit is one placement's dispatch, sweep or binding, one stage pass that does not scale with entity count, or one call into author code. Each frame's stepper work stops at the first unit past a named cap. The executor sizes the cap beside the drain budget so the frame holds AC 12's limit. The cap always holds: a player who outruns the stepper sees B fill in, and the stepper itself never makes a hitch.
  - Author code cannot be split, so the data script and `levelLoad` each run whole and the engine reports them: a swap frame or stepper frame over AC 12's limit logs one warning naming its slowest stage and that stage's time.
  - Until the stepper finishes, B's map-placed entities hold at spawn state and take no tick; carried players and what they spawn tick. This matches install, where no entity ticks before `levelLoad`. B's reactions, crossings, triggers and seams arm on the stepper's last frame, as at install, and D11's latch already holds the arrival.
  - Outrunning the stepper is counted, not prevented. The swap line reports two counts: late spawns (placements in a cell a frame drew before they spawned) and incomplete entries (a carried player entering a cell that holds a placement not yet spawned).
  - Accepted (owner, 2026-12-12): until the stepper finishes, an unspawned blocker has no collision, an unarmed trigger fires nothing, and a held NPC stands still in view. Only an open seam, or a respawn during the stepper, exposes this: a seam whose sealing movers are closed keeps players inside until B arms. An author who sees it in the counts adds a door or widens the seam.
  - A level request or suspend during the stepper unloads B as an installed level; the stepper stops, and `levelLoad` never fires. A respawn during it places at B's player starts.
  - Co-op: the host sends relevel and spawn-pose hints on the stepper's last frame, after host registration. A client admitted during the stepper gets them then.
  - The loading-screen commit runs the same stepper with no cap on its commit frame, so both orders share one stage list.
  - A `levelLoad` change to what the seam shows draws on the stepper's last frame, a few frames after the swap: a named pop source the playtest checks, beside the lighting-parity ones.
  - Divergence from `boot_sequence.md` §3 ("A level installs in one main-thread commit frame"); promotion rewrites it.
- **What a swap keeps.**
  - Kept: both level clocks (`script_time` and the animation clock `anim_time`) and mod-tier presentation cells. The clocks stay monotonic, so a start stamp anything carried took on A's clock stays valid and looping animations authored identically in both maps keep phase. What install starts on a clock, finite animations and `levelLoad` tweens included, starts at the clock value of the frame that starts it, the stepper's last for `levelLoad` and its tweens, and plays from its beginning, on the host and on a client relevelling after the swap.
  - Dropped: level-tier trees, pushed level instances and A's world presentation.
  - Roster rows publish B's on the swap frame, so they never read empty. A commit registering level-tier tree ids that differ from A's warns once.
  - Own-pawn voices and voices anchored inside the seam re-anchor through the landmark mapping and play on; other world voices fade as unload's do. This diverges from `audio.md` §5, where no sound outlives its level; promotion rewrites it.
  - Loading-screen entries keep today's resets, the level clocks' included.
- **Lighting parity.** prl-build warns when a static light whose origin lies outside a seam's cells lights a seam face or an SH probe in those cells directly. Bounce from outside lights, and probes just outside the seam's cells, still differ between the two maps: a named pop source the playtest checks.
- **Death needs no seam rule.** U2's rule stands: a pawn in any life state inside the seam is an occupant and crosses. A respawn outside the seam empties it, so an open wait ends with **cancelled**.
- **Co-op until U4.** Clients take the classic relevel (hub AC 21). Remote eyes join the blind check, and the host's fit guard governs a prefetch held by a remote player.
- **IP.** Probe pools never resize, so the reflection-probe check's S1 stands. SH, lightmap and mask resizes follow `ip-recheck.md` R1–R4, which promotion lands in `rendering_pipeline.md` §4. Counsel question 5 widens as `ip-recheck.md` records; an SH and lightmap IP check is a roadmap item and blocks nothing here.
- **Layer placement.** Engine mechanism: prefetch, windows, the blind check, the fit guard and the commit. Author policy: seam placement, arming, wait presentation and window size, all reported at build. Host-only: the swap decision.
- **Non-goals.**
  - U6's prefetched half follows U6's classic half, whose cover it needs.
  - Seam movers (U5) and the cross-level vista (hub I2).
  - Cross-map build checks: the compiler sees one map. A destination without the seam fails at bundle-ready (hub U3).

### Scripting surface
```ts
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel() {
  const airlock = getMapEntities("seam", { tag: "airlock" }); // mode "seamless"
  const lamps = getMapEntities("light", { tag: "airlock_lamp" });
  const powering = defineReaction("airlock.powering", {
    sequence: lamps.flatMap((l) => l.pulse({ min: 0.2, max: 1.0, periodMs: 600 })),
  });
  // A one-shot fade writes its last value back, so this returns each lamp to its
  // authored brightness at once and A's lamps match B's on the swap frame.
  const idle = defineReaction("airlock.idle", {
    sequence: lamps.flatMap((l) => l.fade({ from: 1.0, to: 1.0, periodMs: 1 })),
  });
  return {
    reactions: [powering, idle],
    seamEvents: airlock.flatMap((s) => [
      s.on("waiting", [powering]),
      s.on("ready", [idle]),
      s.on("cancelled", [idle]),
    ]),
  };
}
```
`waiting`, `ready` and `cancelled` take `SeamEventParams` as `arrive` does: `seam` and `activators`, the players inside the seam at the evaluation. `cancelled` fires once when an open wait ends while A stays the level, with no swap and no D8: its seam empties or is disarmed, or another seam takes D7's multi-seam table. It drains with the frame's post-tick events, as `waiting` and `ready` do. This amends D7's first row and its multi-seam table, each of which ends a wait with no event. A suspend still ends one with none, since resume never returns to A. FGD reaction keys `on_waiting`, `on_ready` and `on_cancelled` sit beside `on_arrive`. The `mode` choice label drops "crosses as classic for now".

## Acceptance
The hub's AC 10–21 and U3 pinned orderings stand, with these changes:
- AC 13 covers every entry. Its no-prefetch match narrows to A's mandatory residency and drawn misses at a held pose; A's optional residency may differ, and so may a planar mirror's residency past A's window size while B is held (P38).
- AC 12's frame budget passes or fails (Manual): on the horde seam pair, the swap frame and every stepper frame stay under 16.7 ms, CPU and GPU, or under that route's steady-play p99 frame where it is higher. AC 12's Settling-exit clauses still pass or fail. AC 19's peak stays measure-and-report.
- AC 14 and the pinned orderings "Seam empties while waiting" and "Wait ends as another seam activates": the emptied wait ends with one **cancelled**, no swap and no **ready** (P16, P28).
- The pinned ordering "Player leaves the prefetch region" reads as the window release below, and "Player dies inside a waiting seam" reads as `research.md` P13.
- AC 10's table's "Current kept" for an unoccupied region reads as the window release, and its occupancy reads players' eye cells.
- AC 21: the host sends no relevel for a prefetch it has not committed or converted to the classic path (P10, P11).

Pins live in `research.md` §7.

Added:

### Automated
**Every entry settles before commit**
- [ ] Boot, catalog load, `restartLevel`, frontend backdrop and a client's relevel each commit only after their settle set is resident or the Settling timeout runs out. No sim tick runs before the commit. The first Running frame draws no miss fallback for a settled set.
- [ ] Before commit, an SH settle set installed and awaiting compose answers settled; no entry into an SH-streaming level waits out the timeout for compose alone.
- [ ] After a held frame of 200 ms, the loading-screen commit frame runs no catch-up tick and draws the presented pose (P1).
- [ ] The commit edge applies per its table on both orders, row by row. On the loading-screen commit frame no look applies, no press held through the hold acts, and endpoints hold at the presented pose. A baked light promoted on the first frame after either commit draws at full weight. A client's lead scale returns to 1 on its commit frame, a spawn-pose hint arriving on the first frame holds to the next drain, and the CPU timer marks a level change at both commits. Each loading-screen commit logs one entry line and each swap one swap line; a cancelled load logs neither.
- [ ] A world-less Loading frame during a loading-screen pre-commit settle leaves the bundle's streaming state and settle progress uncleared, and the settle advances on that frame. A Frontend frame with no load clears only what no load owns.
- [ ] A client's pre-commit settle streams from its host's spawn-pose hint. A hint arriving mid-settle moves the settle set without restarting the timeout, and the first Running frame presents that pose settled (P3).
- [ ] In the loading-screen order, the host's pre-commit pose resolves over the bundle: an arrival blocked by a mover at spawn state settles at its fallback pose, and a mirror-only lightmap block of the settle set is resident at commit. A commit that resolves a different pose presents it, warns once and resends the hint (P15).
- [ ] Grep gate: no `BootState::Settling` remains, and the source tests that pinned the reveal frame by it pin the commit frame instead.
- [ ] A failed read during a pre-commit settle holds it to the timeout, then commits with the miss fallback and counts a failed-read miss; the load does not fail.
- [ ] Every commit frame draws its settle set composed and sampleable, with no awaiting-compose miss. A `levelLoad` light change shows in the settle set's composed SH rows, not only in direct shading: on a loading-screen commit frame, and on a swap's stepper's last frame (P21). A commit frame that acquires no surface hands this to the first frame that draws (P25).
- [ ] A commit check failing at bundle-ready fails the load before any settle. In the loading-screen order, the host sends relevel and each spawn-pose hint on its bundle-ready frame, before its commit; a client admitted between bundle-ready and the commit gets both at the commit (P44).
- [ ] A request during a pre-commit settle cancels the load. A suspend does the same, and resume does not restore it. A load cancelled then reports nothing, emits no geometry-install event, releases its set and streaming state, and clears the seat assignments its hints made (P2). A request queued on the frame the settle answers settled or times out still cancels the load; no commit runs that frame (P20).

**Per-load streaming**
- [ ] While B loads and settles beside A, no frame's installs and window resize copies exceed the play drain cap; a loading-screen pre-commit settle drains at the settling cap. A's mandatory reads issue before any of B's, and A's mandatory residency and drawn misses at a held pose match a run with no prefetch, except a planar mirror's residency past A's window size (P38). On a frame whose offers exceed the cap, admission follows the rank: A's mandatory work, then window resize copies, then B's settle set, then optional work of either load.
- [ ] Streaming's clock never steps backward across an unload, an install, a swap or a D8 conversion: B's sessions, streaming before a loading-screen commit or a D8, keep running through it with no monotonic-time rejection, while the level clocks reset at install as today (P47). A probe streamed in play after a loading-screen entry fades in from weight 0 at the shipped rate from its first drawn frame, and a probe of B's settle set draws at full weight on either order's commit frame (P50). A probe B installed during a prefetch, settle set or band, draws at full weight within 0.25 s of B's commit after a D8 (P58).
- [ ] A world-less frame, B's release and a cancelled prefetch each leave A's streaming state untouched. A's unload at the swap leaves B's untouched. Neither load's reads wait on the other's retirement (P24).

**Seam window and fit guard**
- [ ] On the stress seam pair this brief adds to dev content, sized so its two full-size levels exceed the target, the window-sized pair fits: A shrinks one family at a time once the local eye is in the region or seam cells, B's pools allocate only once they fit (P32), B grows only as its settle set needs, and the swap proceeds. The same pair swaps when a remote player dispatches before the local eye enters, when the eye steps back out before B allocates, and when a supersede releases B while A's regrow waits, A then moving to the new seam's window size before C allocates: B waits, and no change fails the seam (P48). It swaps too when a wait dispatches with the eye outside the region and seam cells (P54). No shrink step or allocation of B's logs a warning. Both levels' probe pools keep their whole-map bound. The ledger's measured peak at each step stays within the guard's projection for that step.
- [ ] A regrows while B is held once the local eye leaves the region and seam cells. Crossing the hop ring and leaving the window fires no growth-net warning, nor does a teleport or respawn that leaves both on one tick; a view that outruns the regrow counts its misses, and they are reported (P31, P41). A regrow that does not fit beside B waits and retries, keeping B, and the activation swaps (P36). An eye that leaves mid-shrink, or re-enters mid-regrow, moves A back one family at a time with no two steps overlapping in the ledger (P46, P49).
- [ ] While B is held, a planar mirror's residency past A's window size draws counted misses and grows no pool (P38).
- [ ] After the swap, B regrows to its full bound once the local eye leaves B's region and seam cells, and A's pools are gone before B's first growth. A D8 commit of a held prefetch regrows B the same way (P26).
- [ ] Releasing B mid-shrink starts no further shrink step, and B's pools leave the ledger before A's first regrow step. No two families' shrink or regrow steps overlap in the ledger, no drain installs into a pool its frame shrank away (P6–P9), and no frame samples a stale or uncomposed row of a record a resize step moved (P23).
- [ ] A family a map does not stream, or that the renderer declined, never resizes, and the guard counts its whole-load bytes (P27).
- [ ] No player in A's window releases B. Re-entering the prefetch region starts a new prefetch. A player moving between region and window without leaving the window keeps B unless another seam's region is entered, which supersedes it (D3); entered straight from the first's hop ring, the supersede starts no regrow toward A's full bound (P42). A release waits while a wait is open or a swap is queued (P16). Membership reads the eye: a player whose eye has left A's window no longer keeps B, whatever its capsule overlaps.
- [ ] A change the fit guard refuses never fails the seam: a move of A's or a change of B's waits and retries, and a growth A needs beside B releases B with one warning, the wait then holding as not ready until D8 bounds it (P17). That release re-targets a waiting seam whether or not its region is occupied (P57). A need that recurs with the region occupied releases no second prefetch: A's raised window size holds, and the new B allocates beside it or waits (P52). A D8 taken while B's pools wait to allocate keeps the prefetch: B allocates once A's pools leave the ledger and commits behind the loading screen settled, with one bundle load in all (P56). The same pair under budget swaps. While a swap is queued, nothing releases B and the swap commits (P29). With no prefetch held, A regrows to its full bound even past the target, refused only at a device limit or the whole-map cap (P30).
- [ ] With a client keeping B and the host's eye outside A's window, A grows for the host's demand; a growth that does not fit beside B releases B with one warning, and the client's activation waits until D8 bounds it (P14, P51). That growth, below A's full bound, logs no growth-net warning; a need growth with the local eye in A's window logs one, as today's net does.
- [ ] Every prefetch's allocation, the return seam's included, waits until retiring pools leave the ledger; a shadow-tier restart during a blind hold takes no D8 (P18, P22).
- [ ] A prefetch only a remote player holds leaves A's pools whole, and B's pools allocate only once they fit beside them (P45). When the local eye enters the region later, A shrinks then (P37).
- [ ] The Build Summary prints each seam's window bytes and share. It warns when a share exceeds half of the target less the shared-cost figure, and only then. The printed window bytes are at least what the runtime allocates for that window in either role, and a window holds its seam cells' union, so a silent summary means B's seam-cell settle set fits B's window size (P53).
- [ ] A generated region exists for a map that authors none, reaches at least the shipped prefetch distance in portal-graph metres from its seam's cells, and an authored one replaces it. A window holds its seam's cells even when an authored region does not. An unknown seam name, or two regions naming one seam, fails the build.
- [ ] A seamless seam on a map without SeamWindows crosses classic with one warning naming a rebuild. The loader refuses an unknown SeamWindows version by name, an index or cell id outside ids 61 and 51, and a spawn order naming a cell twice.

**Blind check and holds**
- [ ] The six-face walk: an eye looking away from an open door still reads not blind. A capped face, an empty reach, and a solid or exterior eye cell each read not blind.
- [ ] B's `start_on_spawn` sealing mover, and its single-waypoint one, each keep its seam not blind and draw the compiler warning. A `levelLoad` starting B's sealing mover warns once, when it fires on the stepper's last frame.
- [ ] A live NPC inside the seam holds a ready, blind seam: **waiting** once, **ready** on the first evaluation after it leaves or its death settles. A `down` NPC holds the same way; a corpse does not hold. A live NPC holding a ready prefetch past the Settling timeout takes no D8.
- [ ] The host's mapped arrival blocked by B's collision, with movers at spawn state, holds the wait as not ready, and the Settling timeout takes D8 (P19). A remote player's blocked arrival does not hold; it falls back at its relevel with one warning (P35).
- [ ] A wait logs one diagnostic line at open and one per change in its set of holders, naming each of: B not ready, a blocked arrival, an eye that sees past the seam, and an NPC. With an NPC and a seeing eye holding together, the eye clearing logs one line naming the NPC.
- [ ] Co-op: a remote player inside the seam whose eye sees past it holds the swap, and one who sees nothing outside lets it proceed. A remote player in A's window keeps B while the host's view leaves it (P14).
- [ ] A local player who leaves the seam on the evaluation tick holds the swap until its player-start view is resident, and the first frame after the swap draws that view settled (P55).

**Swap commit**
- [ ] A swap runs no commit check: a cfg(test) count of commit checks stays at one per bundle across its swap. It rebuilds none of B's streaming state, whose sessions keep their identity (P5). A seam disarmed after a passing evaluation still swaps (P34).
- [ ] A classic seam activated on the frame a seamless seam's evaluation passes wins, as a script request does (P12).

**Commit stepper**
- [ ] The swap frame dispatches, sweeps and binds every map placement in the settle set's cells and none outside them; the light and fog bridges and world mesh still populate whole. The stepper runs the remaining stages in §3's order and spawns no placement twice. Under a test clock, a frame's stepper work runs no unit after its first unit past the cap. A loading-screen commit runs the whole list on its commit frame.
- [ ] Until the stepper's last frame, B's map-placed entities take no tick, and its reactions, crossings, triggers and seams fire nothing. On that frame they arm, and `levelLoad` fires once, after progress membership and before sprite collections (P64).
- [ ] A level request or suspend during the stepper unloads B; nothing spawned stays behind, `levelLoad` never fires, and the host sends no relevel (P59).
- [ ] A local eye that leaves the settle set's cells mid-stepper leaves the cap in force: no frame's stepper work runs past its first over-cap unit. Each placement whose cell a frame drew before it spawned counts one late spawn, and a carried player entering a cell with an unspawned placement counts one incomplete entry, both in the swap line. A swap whose eyes stay inside counts zero of each (P60).
- [ ] Within each stage, the stepper spawns placements in the baked order: on the horde seam pair, no placement spawns before one in a cell nearer the arrival seam, and placements in no cell, or in a cell the order omits, spawn last.
- [ ] B's data script gets the same `getMapEntities` results on a swap as at a loading-screen install of B, with archetype placements in the seam's cells (P65).
- [ ] A respawn during the stepper places at B's player starts, and `levelLoad` still fires once (P61). A client admitted during the stepper gets relevel and its hint on the stepper's last frame (P62).
- [ ] A data script or `levelLoad` that takes longer than AC 12's limit runs whole on its frame and logs one warning naming its stage and time; the stepper resumes the next frame. A stage under the limit logs nothing (P63).

**Swap presentation**
- [ ] Across a swap both level clocks run on and never step backward: a running mod-tier tween continues, and a looping light animation authored identically in both maps keeps its phase. B's finite install-time animations and `levelLoad` tweens play from their beginning, on the host and on a client relevelling after the swap (P33). A loading-screen entry resets both level clocks as today. Mod-tier cells keep their values. Roster rows never read empty on the swap frame. A level-tier tree difference warns once.
- [ ] On the swap frame, A's level-tier trees, pushed level instances and world presentation (damage numbers, enemy bars, revive markers) are gone.
- [ ] An own-pawn voice and one anchored inside the seam keep playing, re-anchored; a voice anchored outside the seam fades.
- [ ] The seam checkpoint save holds state as of the harvest, before B's `levelLoad`, and is written after the swap frame. Continue from it applies B's `levelLoad` once. A level request or suspend on the frame after the swap leaves the later save on disk (P40).
- [ ] prl-build warns on a static light outside the seam that lights its cells directly, and stays silent when only lights inside do.
- [ ] A wait that ends while A stays the level fires **cancelled** once: its seam empties or is disarmed, or another seam takes the multi-seam table. A wait ending in a swap, a D8 or a suspend never fires it, nor does one that ended at **ready** whose swap then drops (P13, P16, P28, P39, P43).
- [ ] The Scripting surface example runs on the dev airlock pair, in TypeScript and Luau, with identical wire. On **ready**, A's lamps read their authored brightness by A's last drawn frame, so the swap frame shows no lamp pop. On **cancelled** they return to it.

### Manual
- [ ] Playtest the airlock and bent-hallway pairs: no lighting, audio, UI or entity pop at the swap, bounce light included, which the parity warning does not check; outrun the prefetch and read the door's wait as powering up; walk back out of a wait and see the lamps settle. On the horde seam pair, sprint out of an open seam at the swap: report the late-spawn and incomplete-entry counts and whether the fill-in reads as a seam worth fixing.
- [ ] AC 12 on the horde seam pair this brief adds to dev content: an open seam, with no sealing mover, whose B places at least 256 NPCs, twice the AI stress row's largest wave (`roadmap.md` AI at scale). On the GTX 1660 Super and the Mac 5300M, the swap frame and every stepper frame stay under the limit, CPU and GPU. Record the stepper's frame count and its slowest stage.
- [ ] Measure and report on the GTX 1660 Super and the Mac 5300M: the swap frame, its stepper frames and the frame after (CPU and GPU), the loading-screen commit frame, A's frame time while B loads and settles, each resize step's frames, blind-walk cost per player, and the two-level peak per `testing_guide.md` §Resource bounds. On the Mac, measure on the hallway route, which is CPU-bound there.
- [ ] On the reference pairs on the Mac 5300M, a player running straight at the seam at sustained speed from the generated region's edge finds B ready on arrival; report the dispatch-to-Ready times behind the shipped distance.
- [ ] A classic level entry still reads as one: loading tree to first frame, no flash of an unsettled frame.

## Path
- **Commit orders.** `App::commit_ready_beside_bundle` becomes the swap verb. It releases through `unload_level_crossing(Some(seam))`, not `unload_level()`, which drops the arrival. `enter_installed_level_settling` and `startup/settling.rs`'s edge split into the pre-commit hold and the commit edge. `check_level_bundle` moves to bundle-ready, and the swap verb drops its call. A loading-screen commit returns before the frame's later stages today (`lifecycle_load.rs`); it continues as a Running frame instead. The commit sets its neutral-look and lead flags on its own frame, not from boot state read at frame top. Settling's compose-only frames show where compose runs; the commit frame adds a promotion between its compose and its draw (`renderer_render_frame.rs`).
- **Commit stepper.** `boot_sequence.md` §3's stages run today as one sequence of calls in the install path (`lifecycle_world_cpu.rs`, `lifecycle_install_world.rs`). Make them a resumable list behind one chokepoint. Line C's per-stage marks (`StartupTimings`, such as `level_load_event`) already time each stage; they feed the over-limit warning. Place the hold on B's entities' ticks at one gate, not per system.
- **Settle answer.** The SH term of `Session::settle_report` reads Sampleable today. Before commit it reads installed-and-awaiting-compose instead. It reads targets the streaming step set in RenderPrep the frame before (`frame_loop/mod.rs`), so the evaluation in Game logic needs the answer for its own tick's poses (P55).
- **Presented pose.** `spawn_pose.rs` resolves from installed state today: spawn points, the live registry, mover colliders and the level life. The resolver takes its source as a parameter: a bundle (spawn points and active spawn set, seat table, arrival, collision with movers at spawn state) or the installed level. The settle set's held visibility (`world_less_frame.rs`) takes the same source, including door state from those movers and the planar mirror, which needs B's own candidates beside A's (`research.md` §6).
- **Streaming state.** `PreparedLevelStreaming` already builds against the unpublished set. Split `LevelStreaming` into per-`LevelSetId` state (sessions, demand, targets, retirement), keeping `LevelReadIssuer`, `DecodePool` and `SharedDrain` engine-owned. `prepare_drains` then merges both loads' offers under one `admit_offered`. Stop `install_prepared` retiring a session it does not own, and give `drain_sh_residency`, `drain_lightmap_residency` and `drain_reflection_probe_residency` a set id. Retire one load's routes without the thread join `start_reads` waits on today.
- **Pools.** B's upload stage builds its SH, lightmap and mask pools (`renderer_resources.rs`); hold that allocation until it fits. SH fixes its dense layer size per session from the first pool (`sh_streaming/gpu/atlas_shape.rs`), so A's shrink rounds to A's layers while B's first pool picks its own. Today's SH Build Summary line prices the raw bound (`sh_mandatory_bound/report.rs`); give SH one sizing source shared with the runtime, as `lightmap_pool/sizing.rs` is.
- **Clocks.** Install resets `script_time` and `anim_time` and seeds finite animations and `levelLoad`'s presentation clock at 0 (`lifecycle_world_cpu.rs`, `lifecycle_install.rs`). A swap skips the resets and seeds at the current value instead, keeping the host's and a relevelling client's starts aligned. Streaming's `monotonic_seconds` reads `script_time` today (`world_less_frame.rs`, `frame_loop/mod.rs`), and the SH and probe controllers reject time that runs backward (`sh_streaming/targeting.rs`, `probe_streaming/controller.rs`). One engine clock that nothing resets meets the rule; the probe drain's install-fade stamp then takes the frame's `script_time`, which the fade compares against (`level_streaming/probe.rs`, `reflection_probe_pool/fade.rs`). A loading-screen commit resets that clock under probes B installed during a prefetch, so it marks them settled installs (`probe_residency/mod.rs`, `ProbeInstallMode`).
- **Bounds.** Restrict the existing worst-cell fit to window cells, then raise it to the seam cells' union. Generate regions with `HubGraph::within_distances`, plus `dilate_one_hop` for the window. The spawn order is the same distances, unbounded. Map an authored brush to cells as `teleport_routes.rs` does.
- **Walk.** Use `portal_walk_seeded` six times, not `portal_traverse`, which ignores doors. Game logic can reach the docked-closed rule through the visibility crate, which holds no wgpu types.
- **Rivals.** The strongest; the rest are in `research.md` §8.
  - Post-commit Settling for classic entries and pre-commit settle for the seam alone. Rejected by the owner: two settle machines drift.
  - A loading-screen commit frame that paints nothing, its next frame drawing. Rejected: two frame rules, and the commit edge's input flags then govern a frame with no Input.
  - Building B's level state beside A, so the swap only publishes it. Rejected (owner, 2026-12-12): it needs a second entity registry, per-level copies of every session-single holder, and script primitives that switch registries (`research.md` §1). E25 needs none of that otherwise.
- **Checkpoints.** (1) The first slice: per-load streaming plus pre-commit settle on every entry, which every existing load test exercises before anything seam-shaped exists. The commit's stage list becomes the stepper here, uncapped. (2) Seam windows, pool resizes and the fit guard. (3) Prefetch and blind check. (4) The swap with its capped stepper, the wait and presentation carry.
- Files past ~800 lines this extends get a behaviour-preserving split first, in its own commit.

## Open questions
- Whether B's settle progresses fast enough on the remainder of A's cap, and the commit frame's compose and promotion cost — **delegated**: measured; reported.
- The generated prefetch distance's figures, by the Prefetch region rule — **delegated**: measured on the reference pairs; reported.
- Commit-edge Line C mark names and the swap log line's fields — **delegated**.
- The stepper's cap value — **delegated**: sized on the horde seam pair beside the drain budget; reported.
- Whether six-face walks fit the host's frame on the street stress map — **delegated**: measured; a dedicated entry only if they do not.
- How this brief meets `rendering_pipeline.md` §4, Streaming frame bounds: two loads' repack, eviction and growth slices share one per-frame bound; which cap growth and resize copies charge, since resize copies charge the install cap here and growth slices there are uncharged; and how a growth's hold and spread meet the fit guard, since a growth the guard holds keeps the playing level's waiters past the wait ceiling and a spread lengthens the guard's wait. — **blocks build**
## Boundary inventory

| Name | Rust | PRL / FGD | TS | Luau |
|---|---|---|---|---|
| Waiting event | seam event `waiting` | FGD `on_waiting` (reaction name) | `s.on("waiting", [r])` | `s:on("waiting", { r })` |
| Ready event | seam event `ready` | FGD `on_ready` (reaction name) | `s.on("ready", [r])` | `s:on("ready", { r })` |
| Cancelled event | seam event `cancelled` | FGD `on_cancelled` (reaction name) | `s.on("cancelled", [r])` | `s:on("cancelled", { r })` |
| Prefetch region | prefetch region per seam | brush entity `level_seam_prefetch`, key `seam` (the seam's `name`), one or more convex brushes | n/a | n/a |
| Seam windows | `SeamWindows` | PRL section id 63 | n/a | n/a |

## Wire format
**SeamWindows (id 63).** Written when a map has a `level_seam` whose window has at least one camera cell. Absent on every other map, so maps without seams need no rebuild. It is a sibling of id 61, as id 53 pairs with id 52. A seamless seam in a map without it crosses classic with one warning naming a rebuild.
- Little-endian, `u32` counts, indices and figures. Header: `u16` internal version (1), `u32` record count.
- Per record, in id-61 record order: the `u32` id-61 record index; region cells and window cells, each a `u32` count then ascending `u32` cell ids; then the window bound in the units of each whole-map bound. That means id 49's tail figures per lead entry and streamed family (physical slots, sparse units), then id 58's lightmap and mask layers, each family written in its whole-map section's order. Probe pools take no window bound. Last, the spawn order: a `u32` count, then `u32` cell ids in ascending portal-graph distance from the seam's cells, ties by cell id, covering every cell those cells reach.
- A family the map does not stream writes zeros. A seam with no camera cell in its window has no record.
- The loader refuses an unknown version by name and checks every index and cell id against ids 61 and 51. A spawn order naming a cell twice is refused.
