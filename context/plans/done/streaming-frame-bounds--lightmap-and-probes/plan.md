# streaming-frame-bounds--lightmap-and-probes — plan of record

mode: resumable
status: done
read at: 5e66af400

Worktree: `.claude/worktrees/streaming-frame-bounds--lightmap-and-probes`, branch of the same name, cut from 5e66af400. The symbols that Decisions and Path cite were read there. Since the brief's read (c54f2e35d) one file among them changed: `sh_streaming/payload.rs`, an SH row-count refusal, not relevant here. No Decision premise is false.

## Owner rulings

- **Approved, landing in two parts (owner, 2026-12-19).** Part 1 is Tasks 1–8a: reporting and the stream move. Part 2 is Tasks 9–14: target slices and the time budgets. Each part gets its own review panel, gate and PR, so each review has a smaller scope. Today's counted limits stay in force between the two. The brief stays in `in-progress/` until part 2 lands.
- **E25 waits for both parts (owner, 2026-12-19).** This replaces the brief's *Sequence* line that E25 does not wait on it. E25 therefore lands second and keys the stream's queues by load; AC 14 does not apply here.
- **An earlier playtest (owner, 2026-12-19).** The owner plays the burst route and the stress map before part 1 lands, as well as at the end.
- **Order of the budgeted steps (owner approved the approach, 2026-12-19).** The Decision puts placing pairs before room holding; today's code and §4 *Hold* hold room before the first try. Task 10 builds: waiters, cut pairs, other mandatory and visible pairs, room holding, band pairs, clearing. It runs today's order beside it on the completed-reads walk with a tight clock and brings both counts, late block-frames and holds, to the owner. Reason to check: in `lightmap-pool`'s seeded runs late blocks came from holds and growth, which early room holding prevents.
- **A lightmap pair returns its read permit at placement (owner, 2026-12-19).** Its in-hand bytes stay charged until its batch lands. Probes keep both. Amends AC 10 and 11 (P21, P22). Raised by checkpoint 2, assessed by a second agent that reached the same recommendation. A read permit bounds reads, and a placed pair has none left; bytes bound what the stream holds. Since a batch out also pins a staging buffer its pairs' bytes do not count, ready pairs wait once 4 placed batches are out (`MAX_PLACED_BATCHES_OUT`), counted as a stream wait.
- **Fence test edit approved (owner, 2026-12-20).** `the_sums_ip_fences_hold` follows the probe records to the install job: the pool's renamed writes, and `stage` as that job's only write path. As approved it failed: its exact count of `uploads` mentions missed the job's import line. The import is now in the counted list; the count stays exact. Shown to the owner after the fact.
- **Part 1 lands (owner, 2026-12-20).** The playtest passed, the burst, stress and teleporter-court maps among it, and the one loaded 5.22 ms frame on the 1660 is accepted.
- **Fence tightened (owner, 2026-12-20).** The same test also holds `stage` to its two upload calls, pins the files that name the pool's install targets, and scans the probe landing and drain for writes, copies and clears: the two openings the part 1 review found.
- **The 4.16 ms placement frame is accepted until part 2 (owner, 2026-12-19).** Task 10's time budget cuts that step; checkpoint 3 judges it against the share again.
- **Target slices follow the clock (owner, 2026-12-20).** Replaces the slice Decision's fixed count. The controller sizes each play slice from the renderer's measured cost per applied unit, against a slice allotment drawn from lightmap's share, so a faster machine sends larger slices and a slower one stays within its share. The renderer still applies every unit it is sent (applied equals sent). The allotment starts as what today's 256 units take on the slower target, the Decision's starting point; until a cost is measured a slice carries 256. Order, netting, settling and "no pair, waiter or cut pair ahead of its delta" stand. Amends AC 24 and 25 (P40, P43) where they say "the count". Raised by the slice investigation (Measurements, *Slices on the walk*): around 256 the walk is unstable, and a tuned count would hold only on the generated warren.
- **The walk row splits coverage from measurement (owner, 2026-12-20).** Restates the brief's completed-reads walk stop and AC 22's figure. Coverage mode keeps the tight priced clock so its budget cuts; run twice, it places and cuts alike (P37), and its count gates nothing. Measurement mode prices each unit at the slower target's measured cost at its real time budget; its late block-frames outside the stream wait, as the median of a sweep, stop for the owner above the after-stream-move count, 82, allowing each hold waiter one drain more. No single walk total decides.
- **Step order: pairs first (owner, 2026-12-20).** The brief's order stands: room first let 409 cut pairs wait past the 24-frame ceiling, pairs first none.
- **The GPU-sized counts go behind one limits seam; the repack slice's GPU overage is accepted as reported (owner, 2026-12-20).** Repack copies, growth layers and probe tiles a drain are read through one limits struct, as Task 10's ceilings are, so a later brief can size them from measured GPU time without touching callers. Their values do not change here. The 2.21 ms repack frame on the 1660 (2.03 ms at baseline) against lightmap's 1.32 ms GPU remainder is reported, not cut; adaptive GPU sizing is a follow-up brief.
- **Holds from piecemeal room holding: research first (owner, 2026-12-20).** Slicing raises holds (267 unsliced, 401 at 256) because room is held a slice at a time. Before any design, a research pass on how established streaming systems bound per-frame residency updates and plan allocation for a pending burst. A finding that needs the whole pending demand in room holding comes back to the owner as a Task 10b here or a brief of its own.
- **Task 10b: room planned against the whole pending change (owner, 2026-12-20).** Raised by Task 12b's measurement-mode median, 193 against 82, all of it from room held a slice at a time (the time budget cut nothing). The controller plans pool room against every pending target change while still sending and applying it in slices, so the slice size governs frame time alone and holds no longer turn on it. A short read-only design pass on the controller comes first, then a worker builds it and the walk's measurement sweep runs again, all before Task 13.
- **Hitches before pop-in; the walk stop accepted; the slice allotment set at checkpoint 3 (owner, 2026-12-21).** The brief's problem is blocking frame-thread work, and a hitch outranks visible pop-in. Holds defer work and add no frame-thread time, so the walk's measurement median, 193 against 82, is pop-in: accepted for part 2 as reported. Slices stay in block-id order; packing order is set aside (Task 10b). The slice allotment is drawn from lightmap's share as the slice ruling says: checkpoint 3 sets it to lightmap's measured CPU slack (the share, less the time budget, less the measured work outside the budgeted steps), as it sets `PROBE_DRAIN_WORK_OUTSIDE_PLAN`, and reports the walk's figure at that allotment as pop-in, hitch figures judged first. The structural fix for holds is the fixed-size pages roadmap item, whose spike reruns this walk.
- **Clearing goes first while a reset spreads (owner, 2026-12-21).** Raised by the part 2 review: while a mid-level reset's old entries remain, repack, chains and growth wait, a failed first try can spend the clock every drain, and clearing, last, takes one entry a drain, so the spread crawls. While `reset_spreading()`, the clearing step runs before the pairs; the clock still stops it, so frame-thread time stays bounded. Outside a spread the order stands (pairs first). A test pins that a spread on a spent clock ends within a bounded number of drains.
- **The slice allotment is 0.256 ms; the two fixed-work spikes are a follow-up (owner, 2026-12-21).** Settles the allotment left to checkpoint 3, on the trial under *Checkpoint 3: the fixed-work spike and the slice allotment*. 256 units at a starting estimate of 1 µs each, so a slice still carries 256 until a cost is measured. It is less than the slack: the worst submit waits, counted as work, leave none, and without them about 0.5 ms remains. The walk keeps its own price, 67 ns a unit. `PROBE_DRAIN_WORK_OUTSIDE_PLAN` is set to its measured 0.82 ms, which gives the probe plan 0.48 ms. Two frames can still pass lightmap's 1.7 ms share, neither from slices: the wait on submitting a landed batch, which `main` has from part 1, and landing a compaction chain. Neither is fixed in this brief.
- **The four Mac frames over the 1.7 ms share are accepted (owner, 2026-12-21).** Checkpoint 3 at the ruled allotment: worst 2.16 ms, none on the 1660. The follow-up also takes the placement step's overrun of its time budget (1.26 ms against 0.56) and SH's wait on submission (8 to 10 ms on one burst frame, baseline included).

## Part 1 review

Panel of ten over `origin/main...1f757e6af`, 2026-12-20: four tracers, two adversarial testers, two contract verifiers, two hygiene passes. No path found that corrupts texels, strands a permit or stalls. Fixed:

- Probe planning time never reached the one streaming ceiling (found by four reviewers; P45).
- A lightmap declined mid-level kept its placed pairs' in-hand bytes charged.
- A growth that landed ahead of a refused drain was never reported.
- Repack copies and growth layers counted in the drain that asked, beside GPU time of the drain that landed. They count at the landing now; no checkpoint figure in this plan used them.
- The Mac trace join read a correct frame as missing its lightmap encoder.
- Proofs that could pass on a break: a source gate for frame-thread recording, failed builds through both drains, a reset with repack slices out, a second reset, staging bytes, a next level on the same thread, and skips that ignored `POSTRETRO_REQUIRE_GPU`.

Left: a dropped growth's textures can outlive the upload lane's drop until the next landing, after a mid-level reset no play path makes; stated in comments. Stream-wait counts in the row went to Task 12. Two openings in the fluid sums' fence (extra upload calls inside `stage`; the pool's handles now reach the landing file): closed with the owner's approval.

## Corrections

- "The Mac, via the Mac agent" → this session runs on the Mac; planning around it by running Mac measurements here and sending only the 1660's to the Windows agent.
- Path: probes land in `drain_probe_streaming` → it reaches the renderer only on a frame with a parked batch (`drain_to_renderer` returns `None` otherwise), so a landing would wait for the next plan; planning around it by a landing call every frame, with that frame's scene clock.
- Path: the lightmap drain "adds to `lightmap_drain_spend`, which the SH drain takes" → only an SH drain clears it, so a frame without one carries its time into the next frame, which P45 forbids; planning around it by resetting the spend at the start of each frame's streaming step.
- Path: `record_block_copy` and `record_slice` move to the stream → `StagedUploads`' texture-to-texture copy moves a region to the same place in another texture, and a repack copy moves within one texture between two origins; planning around it by giving that copy a source and a target origin.
- Path: slices as batches → one held drain can carry a repack slice and growth layers together (`plan_held_drain`). A reset must submit no growth layer after it drops the generation (P24), yet the repack slice in the same batch must still land, because the old-entry mirror already counts it; planning around it by building growth layers as a separate command buffer in the batch, which a reset drops alone.
- Path: the outcome gains a stream wait → the model evicts at request, so a block untargeted while its batch is out is evicted before its install lands, and `apply_outcome` applies evictions before installs and refuses one of a block not installed; planning around it by the renderer holding that eviction back to the landing drain and the controller applying installed, then evicted (P21).
- Path: target slices → `LightmapDrainBatch::validate_contract` requires sets sorted by block id, and `apply_deltas` applies sets before removes; both change with P40.
- Path: placement and landing seams are the renderer's → the model also runs in the compiler's residency dry run, the walk's `PoolMirror` and the controller tests' mirrors; planning around it by keeping placed-until-landed, holds to the landing and withheld evictions in wgpu-free `render-cpu`, shared by all. The time budget is opt-in on the model, as `plan_off_thread` is, so the dry run and the bake-gap gate stay unbudgeted.
- `LightmapResidencyDrainError::Upload` (roll back, eight in a row decline) → no staging write is left to fail; the variant goes. `GpuCapacity` still rolls back before any request. A failed build or a gone thread is a new fatal variant.
- Path: a GPU frame mark for probe writes → probe writes ride the frame's one upload batch and have no encoder, and a submit of their own would change the baseline it measures. Task 1 timestamps their range of copies inside that batch (`UploadQueue::probe_writes`). They carry no debug group, since a Metal trace would charge it the whole upload encoder. Task 6 gives them the stream's mark.

- Path: the slices and the growth layers of one drain share a batch → built as separate requests that land together as that drain's one batch, so a reset drops a growth's copies by dropping their requests, with no second command buffer inside a batch.
- Path: the model swaps a growth's generation in the drain that plans its last copy → its layers, its report and the memory rows would then describe textures not yet bound; planning around it by the model swapping at the landing (`generation_landed`), an opt-in (`land_slices_later`) the renderer and the walk take. The compiler's dry run keeps the swap in its own drain.
- A placed pair's pool-room charge ends at placement, because the headroom the pool reports already leaves its slots out; held to the landing, as its in-hand bytes are, it would count twice and stall band reads.
- A decline with batches out: the session tells the renderer (`drop_lightmap_batches`, `drop_reflection_probe_batches`), since a declined level drains no more and would hold the batches until it unloads.
- A probe eviction now lands at least a drain after it is planned, even with nothing out (it takes its turn in the queue). The evicted probe draws from its own tiles meanwhile.
- `gpu.probe_writes_us` covers a landed batch's tiles and rows. A map entry, or an eviction's clears, ride the frame's own upload batch and are not in it, so an eviction-only drain reads absent. Baseline figures included both.
- An install for a probe that already has a slot is now a refused batch (`InvalidBatch`); it was skipped silently, which would leak a permit held to landing.

- The burst figures are not a row-for-row cross-check on `sh-pool`'s: its showcase bake (id 51 hash `8ad8ec7850d2a53e`) no longer exists, and today's is `4ba66b640b1a0720`. Every checkpoint here uses the new one.
- A mid-level reset on a play route → no play path makes one, so a throwaway trigger (outside the branch) restarts streaming at play frame 3000 of the stress far-point route.
- Task 10's readings, settled by the integrating executor (2026-12-20) with each Decision's meaning kept:
  - The failed first try's rollback is bounded by what the clock let it reach; checkpoint 3 measures that frame against the 1.7 ms share, untuned.
  - Reset clearing gets no GPU-sized count: contiguous clears merge into one write with the table writes, a write winning at its index. Clears and write runs a drain are reported, and P22's stream bound includes clear bytes.
  - The drain after a hold stays within its share: checkpoint 2's worst `waiters` step on any route is 0.036 ms with 32 seated; every 1.3–4.1 ms drain is `placement` from a failed first try.
  - Untried targets go before due retries (P12); the take-and-sort runs inside room holding's timed span. Today's 64-retry count goes, as the Decision says, so lifted figures move.
  - Cut pairs respect `MAX_PLACED_BATCHES_OUT`, as offered pairs do. P39's "within one drain per cut pair ahead of it" excludes holds and stream-full waits; its test runs a scenario with neither.
  - Every cut pair becomes a waiter when a hold starts, not only those in the batch that starts it. A cut pair demoted to band becomes an ordinary band pair, offered and charged again.
  - A cut pair the clock stops inside a jam's growth pass keeps the jam's stamp. This bends "never reads as a jam" for that one case, to avoid a loop of empty holds.
  - The playback record keeps four step labels: cut, new and band pairs count in `placement`, with per-step unit counts added.
  - The brief's order is the default everywhere, the compiler's dry run (lifted) included; today's order stays selectable (`StepOrder::RoomFirst`) for the comparison.
  - When a failed first try asks a chain, pairs-first holds no room for that drain's changed targets: the chain packs the whole targeted demand.
- Task 11's readings (2026-12-20):
  - The probe time budget is provisional at 0.26 ms: the 1.3 ms share less the whole worst probe drain, 1.04 ms, which bounds the work outside the plan from above, since checkpoint 2 timed `probe_drain` whole. Checkpoint 3 measures the outside work apart and sets `PROBE_DRAIN_WORK_OUTSIDE_PLAN` from it. (Checkpoint 3: 0.82 ms, so the budget is 0.48 ms.)
  - A cut probe is planned with the drain's new ready probes in capacity order, not ahead of them: §4's capacity order decides which band read gets a slot, and cut records hold permits, so new arrivals cannot starve them.
  - Each class plans a departure pass, then an install pass, each taking its first probe whatever the clock reads. The install ceiling is the permit count across both classes, since permits are one pool; the departure ceiling is the two slot ceilings.
- Task 12's readings (2026-12-20):
  - Lightmap's stream-wait count is the renderer's: pairs uploaded whose batch has not landed, as the probes' is. Batches out count per asking drain, its growth slices included. Probe batches out leave out eviction-only requests.
  - The probe plan's step time covers both classes' passes and the commit of what they reached; permit release and record sorting are the rest of `probe_drain`.
  - The walk's pinned clock prices cut and band pairs at the placement figure, since Task 10's walk timed the three as one step. A default completed-reads run's label now names its clock, so trip records from before Task 12 pair only with `POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET=lifted`.
  - P13 is proven at the wire (settling and preload batches carry `settling`) beside the model and renderer lifting tests. P38's no-room case is tested on the chain path; the refused and unheld-defer paths are unchanged code.

- Part 2 review, round 1 (2026-12-21): 12 read-only reviewers over four slices and a seam pass; no must-fix. Fixed:
  - Frame-thread work that grew with the backlog: the pending deltas are a set in slice order, re-keyed at retarget, so choosing a slice costs the slice; room holding sorts only each pass's arrivals and names due retries from the tried queue's head 32 at a time, so a drain's work follows the units it tries.
  - A pass's first unit no longer passes the drain-wide ceiling (a second probe class could plan one install over a lowered GPU count), and a ceiling stop is noted only where the clock would not also have stopped the step.
  - On a spent clock no new pair places while a cut pair went unreached (the cut-pair Decision); a clock-stopped pool check reads a pool short only when the list holds halves in it; a target left untried stays ahead of later arrivals.
  - Clearing goes first while a reset spreads (owner ruling, 2026-12-21). On a clock spent at drain start it clears one to `CHEAP_UNITS_PER_CLOCK_READ` (16) entries a drain, the cheap step's clock-read interval.
  - A cut pair demoted to band while its batch is out is offered and charged again, not re-cut; a cut wait that ends as it passes 24 frames is counted and logged; `validate_cuts` refuses a cut pair not sent mandatory or visible.
  - The slice estimator starts at the slower target's cost (a slice carries 256 until measured) and its first reading takes the same 2× rise cap and eighth-of-the-gap fall as every other.
  - Reporting: `lightmap_table_write_runs` counts every table write, installs included, and the reducer and route docs no longer file it under resets; SH's stream wait is labelled as its own, wider count; `walk-result` spells `step_order` as the lever does. Grep gates: the budget gate names the slice allotment; the stream gate flags a write whose receiver is not `uploads`.
  - Traced, no change: the outcome's eviction check cannot read a later batch's promotion (an eviction is reported in its own batch's outcome, or with its block's install in the same landing, which the check skips).
  - Left, outside this brief: SH's drain limits (`renderer/src/render/sh_streaming/drain_limits.rs`) take a pass's first unit past the ceiling the same way; a follow-up for the SH pool.
- Part 2 review, round 2 (2026-12-21): one read-only reviewer over round 1's fixes; no must-fix. Fixed:
  - A band pair no longer places while a cut pair the clock did not reach still waits: band follows the same cut-pair rule as new pairs.
  - A clock-stopped pool check skips blocks with no half in the pool inside the loop, so a mixed list cannot read the pool short.
  - The stream gate's receiver check matches `uploads` or `self.uploads` exactly, so a receiver named `gpu_uploads` no longer passes.
  - Left, both safe: undoing a room hold relinks its item as arrived, so it is tried again at the next pass rather than at its retry slot; on the cheap step the ceiling-stop count is approximate, a counter that changes no decision.
- Task 12b's readings (2026-12-20):
  - The cost a unit is measured in the renderer's model (`render-cpu`), so the walk, the dry run and the fixtures share the code; the renderer reports the drain's applied units and their time on its drain clock. Applied units are the units sent: reset targets, sets and removes. Untargeting blocks a reset leaves out falls inside the measured time but counts as no unit; a drain that applies none reports no time.
  - The estimator keeps picoseconds a unit: the first sample sets it, a dearer one raises it at once to at most twice, a cheaper one lowers it an eighth of the gap; samples of fewer than min(16, the slice) units, or of no time, price nothing. Settling and preload outcomes are samples too.
  - The walk prices applied units at 67 ns times its scale in every completed-reads mode, lifted included, as does the bake-gap replay, so slice sizes repeat; lifted and coverage figures are unchanged at scale 1. Hand-built test outcomes report 0 ns, so their slices stay at 256; the `model_fixtures` renderer prices at 67 ns.
  - The probe tile count in the GPU limits struct is the plan's install ceiling, which settling lifts as it lifts the other ceilings; the permits still bound it.
  - Not built: a playback-row field for the time a slice takes to apply. AC 43 wants the worst one; `DrainSteps` and the outcome carry it.
  - The 4 `should_panic` contract tests in `spread_tests` rest on debug assertions and fail under `--release`; run render-cpu's suites in the dev profile.
- **Checkpoint 3's code, reviewed (2026-12-21):** the phase timers and both allowances, one solo reviewer over the diff from 0dd0865d8, no must-fix. Fixed: the stages report judges `lightmap_drain` against the 1.7 ms share, not 3; a record whose drains applied no target unit reads "none applied"; the report's new lines are documented; `slice_cost.rs` says an overrun can last up to four drains, halving each time, when a large backlog turns cold after a warm stretch. By arithmetic from 70 ns a unit, a backlog of thousands of units at 1 µs would pass the share on two drains in a row; the worst slice measured is 0.51 ms, at 903 units. No ceiling on units was added: that is a design change.

## Delegated answers

- **Landing limit** — `StreamLanding` gains a limit in batches. Lightmap and probe lanes cut no slice: a batch is one submission, at most one a play drain, every ready one while settling, all of them on capture's synchronous path.
- **Old batches at a new controller's reset** — they land in order ahead of the reset's; their notes carry the old generation, so their outcomes reach no one (P35).
- **Decline with batches out** — every batch out is dropped. Batches land in order, so what landed is a prefix and every entry still addresses its own texels or tiles.
- **Probe evictions** — each eviction's entry clear and row free is a request with nothing to build in the probe queue, so it lands in its turn (P36). It does not count as the drain's one batch.
- **Same probe installed twice** — each install carries a serial, and a landing writes an entry only if its serial still holds the slot (P28, P34).
- **Departures under the probe budget** — a departure past hysteresis is also a probe the plan reaches: one not reached stays resident and leaves in a later drain, at least one a class a drain.
- **Target slice count** — starts at 256, today's reset slice. The stress map's reset and teleport confirm it (AC 43).
- **Reset-clearing ceiling** — the entries whose writes fill one warmed staging buffer (4 MiB, 32 B an entry). It is a memory guard no level approaches.
- **Budget and clock type** — one small wgpu-free budget in `render-cpu` (deadline, counted ceiling, one unit a step, test clock), used by the lightmap model and the probe plan. SH's `DrainBudget` is left as it is.
- **Where measured costs go** — the walk's fixed cost per unit comes from Task 8's runs and is recorded beside the constant with its run.

## Risks

- **GPU cost of clearing more than 256 entries a drain.** The Decision lets the clock bound clearing, and each scattered entry write is a GPU copy, about 0.74 µs on the 1660 (`sh-pool`), so about 2,000 would fill lightmap's 1.5 ms GPU share. No play path found in the session code makes a mid-level lightmap reset, so Task 10 starts with the simplest version, entries merged where they are contiguous. AC 43 reports the GPU time; a figure past the share goes to the owner.

## Measurements

Release with `dev-tools`, frame-locked, no-vsync, every run valid. Stress map seeded `2,2`. Mac 2560×1440, GTX 1660 Super 1600×900. CPU ms, medians over three runs; *fixed* is the drain outside its budgeted steps.

### Checkpoint 1: baseline (c51fe8d11, 2026-12-19)

| machine, route | lm max | lm p99 | fixed max | steps max | probe max | SH max | sum max | frames sum > 4 | holds / longest | late lm | SH longest wait, late run |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Mac burst | 16.98 | 0.03 | 16.96 | 0.35 | 0.12 | 8.50 | 17.79 | 3 | 0 | 1463 | 14, 29 |
| Mac glossy 512 teleport | 5.85 | 0.03 | 5.84 | 0.17 | 1.83 | 10.95 | 16.80 | 30 | 0 | 340 | 34, 25 |
| Mac showcase far-point | 17.85 | 0.44 | 17.82 | 0.10 | 0.13 | 3.62 | 18.59 | 2 | 0 | 0 | 6, 0 |
| Mac stress far-point | 2.97 | 1.58 | 2.96 | 1.41 | - | 0.39 | 2.99 | 0 | 21 / 10 | 217 | 0, 0 |
| Mac stress smoothed | 3.74 | 1.55 | 3.06 | 1.90 | - | 0.40 | 3.76 | 0 | 22 / 10 | 0 | 0, 0 |
| Mac stress teleport | 3.63 | 0.35 | 3.62 | 0.39 | - | 0.61 | 3.65 | 0 | 4 / 8 | 1833 | 1, 4 |
| 1660 burst | 4.46 | 0.03 | 4.45 | 0.28 | 0.16 | 3.59 | 5.66 | 4 | 0 | 1390 | 13, 29 |
| 1660 glossy 512 teleport | 4.30 | 0.03 | 4.30 | 0.11 | 1.32 | 4.12 | 6.37 | 22 | 0 | 324 | 29, 20 |
| 1660 showcase far-point | 4.23 | 0.42 | 4.20 | 0.16 | 0.26 | 2.58 | 5.04 | 1 | 0 | 0 | 5, 1 |
| 1660 stress far-point | 2.08 | 1.25 | 2.08 | 1.67 | - | 0.42 | 2.10 | 0 | 21 / 14 | 213 | 0, 0 |
| 1660 stress smoothed | 1.93 | 1.22 | 1.84 | 1.08 | - | 0.36 | 1.94 | 0 | 22 / 12 | 0 | 0, 0 |
| 1660 stress teleport | 1.71 | 0.28 | 1.70 | 0.34 | - | 0.54 | 2.17 | 0 | 4 / 8 | 1890 | 1, 4 |

Most hold waiters one drain seated: 32, the permit cap, on every stress route.

1660 GPU ms, worst frame over three runs (lightmap drain, probe writes, SH upload, the three on one frame): burst 0.150, 0.116, 2.142, 2.279. Glossy 0.464, 0.151, 0.845, 0.845. Showcase far 0.403, 0.367, 2.642, 2.695. Stress far 2.025, smoothed 1.991, teleport 1.977, each lightmap alone.

Mid-level reset: 4 drains on the 1660, each stopped by the 256-entry clearing count. Worst lightmap drain on them 1.64 and 2.58 ms, worst clearing step 0.08 ms, GPU 0.230 ms. Whole run, Mac: lightmap max 3.09 and 2.99 ms.

CPU-loaded 1660, lightmap drain max / p99 over three runs: stress far 2.26/1.25, 2.21/1.27, 2.49/1.28; burst 5.79/0.24, 4.36/0.21, 3.97/0.30.

Completed-reads walk on the stress map, late block-frames after spawn over eight walks: 79 (all on the far-point tour; hold 58, permit 9, read 12).

### Checkpoint 2: after the stream move (888b9df57, Mac 2026-12-19; 1660 outstanding)

| machine, route | lm max | lm p99 | fixed max | steps max | probe max | SH max | sum max | frames sum > 4 | holds / longest | late lm | SH longest wait, late run |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Mac burst | 0.68 | 0.06 | 0.40 | 0.37 | 0.18 | 10.07 | 10.10 | 1 | 0 | 2412 | 12, 27 |
| Mac glossy 512 teleport | 1.65 | 0.07 | 1.65 | 0.24 | 0.49 | 6.74 | 6.77 | 13 | 0 | 379 | 29, 17 |
| Mac showcase far-point | 0.52 | 0.21 | 0.52 | 0.13 | 0.44 | 4.68 | 4.69 | 1 | 0 | 0 | 6, 0 |
| Mac stress far-point | 1.85 | 0.37 | 1.10 | 1.63 | - | 0.34 | 1.87 | 0 | 26 / 11 | 356 | 0, 0 |
| Mac stress smoothed | 2.84 | 0.35 | 1.08 | 2.60 | - | 0.42 | 2.86 | 0 | 24 / 11 | 0 | 0, 0 |
| Mac stress teleport | 0.55 | 0.16 | 0.46 | 0.35 | - | 0.57 | 0.96 | 0 | 4 / 9 | 2674 | 1, 4 |

Mid-level reset, Mac, two runs: worst work outside the steps 1.06 and 1.16 ms, from 3.08 and 2.99.

Stops raised for the owner:

1. **The completed-reads walk got worse.** Late block-frames outside the stream-wait bucket: 518, from 79. The walk repeats exactly. 427 of them wait on a permit: a placed pair keeps its permit a drain longer, so 32 permits turn over every three drains, not two. Burst and teleport late counts rise for the same reason. Options measured with a throwaway switch:

| variant | walk late outside stream wait | burst late | teleport late | stress far late | most waiters one drain seats |
|---|---|---|---|---|---|
| baseline | 79 | 1463 | 1833 | 217 | 32 |
| as the brief has it | 518 | 2412 | 2674 | 356 | 32 |
| permit returned at placement, bytes charged to the landing | 82 | 1632 | 2212 | 268 | 32 |
| 48 permits | 135 | 1591 | 2106 | 218 | 48 |
| 64 permits | 424 | not run | not run | not run | not run |

   The same walk with batches landing after one drain and after two, late outside the stream wait: as the brief had it 518 and 139, permit at placement 82 and 117, a second request pass after each drain 151 and 203, both together 166 and 192. Permit at placement is lowest at either landing. The second pass recovers the drain a freed permit sits idle, since reads are asked for before the drain's outcome returns permits; it is a possible follow-up, not needed here.

2. **One frame in 18 runs passed lightmap's 3 ms share**: 4.16 ms on stress far-point run 3, where 15 of 18 runs had such a frame at baseline. All of it is pair placement: 32 pairs tried in a full pool, then a repack asked for. Baseline has the same step at 4.11 ms. The time budget of Task 10 cuts it.

### Checkpoint 2, permit returned at placement (6f8a20030)

GTX 1660 Super, 2026-12-19, 26 runs valid, GPU-required stream and timestamp tests 31 of 31. Baseline → after, medians over three runs, CPU ms:

| route | lm max | lm p99 | probe max | SH max | sum max | frames sum > 4 | holds / longest | late lm |
|---|---|---|---|---|---|---|---|---|
| burst | 4.46 → 1.03 | 0.03 → 0.14 | 0.16 → 0.24 | 3.59 → 3.93 | 5.66 → 4.17 | 4 → 1 | 0 | 1390 → 1589 |
| glossy 512 teleport | 4.30 → 0.86 | 0.03 → 0.04 | 1.32 → 0.39 | 4.12 → 5.26 | 6.37 → 5.49 | 22 → 3 | 0 | 324 → 369 |
| showcase far-point | 4.23 → 0.77 | 0.42 → 0.21 | 0.26 → 0.51 | 2.58 → 2.50 | 5.04 → 2.62 | 1 → 0 | 0 | 0 → 0 |
| stress far-point | 2.08 → 1.27 | 1.25 → 0.33 | - | 0.42 → 0.4–0.6 | 2.10 → 1.29 | 0 → 0 | 21/14 → 21/14 | 213 → 268 |
| stress smoothed | 1.93 → 1.51 | 1.22 → 0.33 | - | 0.36 → 0.4–0.6 | 1.94 → 1.54 | 0 → 0 | 22/12 → 29/15 | 0 → 19 |
| stress teleport | 1.71 → 0.68 | 0.28 → 0.12 | - | 0.54 → 0.4–0.6 | 2.17 → 0.86 | 0 → 0 | 4/8 → 4/9 | 1890 → 2190 |

- GPU ms, worst (lightmap, probe writes, SH upload, the three on one frame): burst 0.141, 0.072, 2.165, 2.165. Glossy 0.469, 0.142, 1.373, 1.373. Showcase far 0.406, 0.212, 2.607, 2.607. Stress far 2.212, smoothed 2.055, teleport 1.931, each lightmap alone. Probe writes at the 512 tile: median 0.05–0.07, worst 0.142.
- Mid-level reset: worst lightmap drain on the clearing drains 1.64 and 2.58 → 0.56 and 0.49; GPU 0.23 → 0.24 and 0.26.
- CPU-loaded, lightmap drain max / p99: stress far 1.36/0.34, 1.84/0.34, 5.22/0.33 (baseline max 2.21–2.49); burst 1.06, 0.79, 0.52 (baseline 3.97–5.79). One drain of all 26 runs passed the 3 ms share: the loaded stress far run 3, frame 2712, 5.22 ms, 3.76 of it outside the budgeted steps and 1.45 in placement, 32 pairs admitted. **A stop for the owner (AC 44).**
- Loaded A/B after that stop (1660, 2026-12-20, stress far, 20 runs a build, alternating; 174,880 route frames each). It did not recur: frame 2712 reads 1.28 ms median, 2.11 worst, against the baseline's 1.23 and 1.73. Drains over 3 ms: baseline 2 in one run (5.33 and 41.74 ms), after 0. Over 2 ms: baseline 16 in 12 runs, after 3 in 3 runs. Worst drain of a run, median: 2.07 → 1.75 ms. Frames where another CPU stage stretched past 3 ms: 461 and 409. So long drains under load are no more frequent after the move. The records cannot tell preemption from work in any one frame.
- No lightmap hold or wait passed 24 frames. SH's own 24-drain ceiling warning reads 25 on glossy and showcase in both builds.
- Frame intervals unchanged within 0.1 ms on every route.

Mac, 2026-12-19, 18 runs valid, medians over three:

| route | lm max | lm p99 | probe max | SH max | sum max | frames sum > 4 | holds / longest | late lm | SH longest wait, late run |
|---|---|---|---|---|---|---|---|---|---|
| burst | 16.98 → 0.67 | 0.03 → 0.05 | 0.12 → 0.21 | 8.50 → 7.92 | 17.79 → 7.94 | 3 → 2 | 0 | 1463 → 1636 | 14, 29 → 12, 26 |
| glossy 512 teleport | 5.85 → 1.08 | 0.03 → 0.05 | 1.83 → 0.30 | 10.95 → 5.21 | 16.80 → 5.63 | 30 → 10 | 0 | 340 → 391 | 34, 25 → 23, 15 |
| showcase far-point | 17.85 → 0.52 | 0.44 → 0.19 | 0.13 → 0.38 | 3.62 → 3.57 | 18.59 → 3.62 | 2 → 0 | 0 | 0 → 0 | 6, 0 → 5, 0 |
| stress far-point | 2.97 → 1.82 | 1.58 → 0.36 | - | 0.39 → 0.42 | 2.99 → 1.84 | 0 → 0 | 21/10 → 21/11 | 217 → 268 | 0, 0 |
| stress smoothed | 3.74 → 2.03 | 1.55 → 0.36 | - | 0.40 → 0.40 | 3.76 → 2.05 | 0 → 0 | 22/10 → 29/11 | 0 → 19 | 0, 0 |
| stress teleport | 3.63 → 0.52 | 0.35 → 0.14 | - | 0.61 → 0.57 | 3.65 → 0.88 | 0 → 0 | 4/8 → 4/9 | 1833 → 2154 | 1, 4 |

- No frame of the 18 runs passed lightmap's 3 ms share (15 of 18 baseline runs had one). SH's waits are no worse on the burst route, and no median rate of frames over 4 ms rose: no stop there.
- Mid-level reset: 4 clearing drains as before, their worst lightmap drain 1.68 and 1.61 → 0.71 and 0.63 ms.
- Completed-reads walk: 82 late block-frames outside the stream wait, against 79 at baseline and the allowance of one drain more for each hold waiter. This is the count checkpoint 3 compares with.

Figures for part 2, from the slower machine for each:

- **Probe CPU share:** worst probe drain at the 512 tile is 1.04 ms (Mac, glossy run 3), plus a quarter: 1.3 ms. 1660 worst 0.51 ms.
- **Lightmap CPU share:** 3 less 1.3: 1.7 ms. **Lightmap time budget:** less the worst work outside the budgeted steps, 1.14 ms (Mac): 0.56 ms. The budgeted steps' p99 is 0.05 ms, so it fits.
- **Probe GPU share:** 0.142 ms on the 1660, plus a quarter: 0.18 ms. That leaves lightmap 1.32 ms. A 256-copy slice costs about 1.5 ms by the per-copy figure, and the worst stress frame reads 2.21 ms, against 2.03 at baseline: over either share. For the owner at Task 10.

The Mac's first set on this build (`stream2`) is not comparable: it ran near 4.7 ms a frame on stress against 12 ms in every other set, baseline binary included, because the measuring agent's terminal was idle. It is repeated in the baseline's state (`stream2b`).

### Task 10: step order on the completed-reads walk (2026-12-20)

The stress map's completed-reads walk (P37), its 8 walks, release build. Priced clock (Q9): ns per unit measured on this build's lifted pairs-first walk, weighted over drains where the step took a unit: waiters 173, placement 1145, room holding 778, clearing 100 (nominal; the walk makes no reset). Budget 9.2 µs: the lifted walk's median 16 units a drain, halved, at 1145 ns. Logs under `target/measure/runs/task10/`.

| build | late outside stream wait | of which far-point 4/1 (permit, hold) | holds (longest) | cut waits past 24 frames (longest) |
|---|---|---|---|---|
| part 1 final, 39081fe58 | 82 | 61 (5, 56) | – | – |
| Task 9, cecf960f6 | 604 | 529 (489, 40) | – | – |
| Task 10 lifted, room first | 719 | 644 (569, 75) | 343 | – |
| Task 10 lifted, pairs first | 206 | 171 (94, 77) | 401 | – |
| Task 10 priced, room first | 445 | 313 (200, 102) | 324 (14) | 409 (30) |
| Task 10 priced, pairs first | 381 | 283 (150, 91) | 326 (15) | 0 (6) |

- **Stop for the owner (the brief's walk row).** After the time budget the walk must not pass its after-stream-move count, 82. Every Task 10 variant does. The rise comes from Task 9: part 1's final commit gives 82, Task 9's 604, nearly all permit waits on the far-point walks. A pair behind an unsent slice waits with the controller and keeps its read permit (the slice Decision); a far-point jump's removes go first, so its sets wait drains, and the 32 permits sit on pairs that cannot place.
- Pairs first beats room first on late block-frames and on cut waits; holds are even.

### Slices on the walk (2026-12-20)

Throwaway switches on 2b3fad0c9; patches and logs under `target/measure/` (`slices-*.patch`, `runs/slices/`). Late block-frames outside the stream wait; priced is Task 10's clock.

| target slice count | 192 | 224 | 256 | 288 | 320 | 512 | 896 | 960 | 1024 | 1088 | 1152 | unsliced |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| lifted | 1096 | 155 | 206 | 245 | 795 | 231 | 118 | 148 | 156 | 156 | 82 | 82 |
| priced | 533 | 292 | 381 | 372 | 250 | 310 | 261 | 393 | 393 | 393 | 393 | 393 |

- Pairs behind an unsent slice hold none of the permits on any late frame; the permits sit with a hold's waiters and the batch just built. No Task 9 defect: no pair or permit is stranded, every slice-waiting pair is offered within 5 drains, nothing reaches the renderer ahead of its delta.
- Lifted, slicing costs the whole rise over 82: room is held slice by slice and packs worse, so holds rise (267 unsliced, 401 at 256), and a hold's 32 waiters keep every permit while drawn blocks wait. Around 256 the walk is unstable (155 to 1096 between 192 and 320); from about 900 it stays near the unsliced figure.
- Priced, the walk's budget alone gives 393 unsliced: no slice count brings it near 82, which was counted with no budget.
- Measured and set aside: no read until the block's slice is sent (225 lifted, 950 priced); a slice-waiting pair returns its permit (117–574 lifted, 569–654 priced); no pair until the whole backlog is sent (breaks "rides the batch that carries the delta"); room held only on a batch that leaves nothing unsent (changes §4 *Hold*; 185–845 lifted).

### Task 12b: measurement mode on the walk (2026-12-20)

`SLOWER_TARGET_NS_PER_TARGET_UNIT` = 67 ns: this Mac, release, the lifted completed-reads walk at 256 a slice, total apply time over about 11.6 million units a run; three runs 66.6, 66.1, 71.8. By walk it runs 31 ns (lead 32 m) to 113 ns (lead 0 m). The allotment is 256 × 67 = 17,152 ns. Logs: `target/measure/runs/task12b/`. Late block-frames outside the stream wait; every set ran twice and repeated exactly.

| run | slice | late | holds (longest) | stream wait | cuts / band cuts |
|---|---|---|---|---|---|
| measure 0.9 | 285 | 166 | 347 (14) | 45 | 0 / 0 |
| measure 0.95 | 268 | 219 | 344 (14) | 87 | 0 / 0 |
| measure 1 | 256 | 206 | 401 (14) | 92 | 0 / 0 |
| measure 1.05 | 245 | 78 | 375 (14) | 69 | 0 / 0 |
| measure 1.1 | 231 | 193 | 399 (14) | 94 | 0 / 0 |
| **measure, median (range)** | | **193 (78–219)** | **375 (344–401)** | | |
| coverage, scale 1 | 256 | 381 | 326 (15) | 28 | 103,821 / 232,505 |
| lifted, scale 1 | 256 | 206 | 401 (14) | 92 | 0 / 0 |

- At the real 560 µs budget the walk cuts nothing at any scale, so measurement mode is the lifted walk at slices of 256 over the scale. The sweep samples the slice instability under *Slices on the walk*, not the time budget.
- The median, 193, is above the after-stream-move count, 82: a stop for the owner. The brief's AC 42 holds the after-time-budget count to 82 with no allowance; the ruling's allowance of one drain more for each hold waiter would admit it, since hold waiters run 5,658–6,919 a run (`lm_hold_deferrals`, spawn step included). The cause is the one the slice sweep found: room held a slice at a time.

### Task 10b: slices in packing order (2026-12-21)

A design pass traced holds to the renderer's room holding: `hold_room_for_changed` (`render-cpu/.../demand_pass.rs:99-136`) shelf-packs one drain's fresh candidates tallest first, and the shelf allocator splits an empty shelf to its first item's height (`level-format/src/lightmap_pool/block_allocator.rs:216-232`), so slices in block-id order restart tall-to-short and later tall blocks find no room. Variant B keyed set units on (class, packing rank) — the pool's `packing_order_key` over aligned lightmap extents — so a change's slices concatenate to one tallest-first pass; B′ merged mandatory and visible. Throwaway patches on b09273161, `target/measure/slices-10b-*.patch`; logs `target/measure/runs/task10b/`. Each run repeated exactly; a counters-only baseline reproduced Task 12b's sweep.

| lifted slice | 192 | 224 | 256 | 288 | 320 | 512 | 1152 |
|---|---|---|---|---|---|---|---|
| block id, late | 1096 | 155 | 206 | 245 | 795 | 231 | 82 |
| packing order, late | 3140 | 1452 | 1032 | 342 | 212 | 214 | 156 |
| packing order, holds | 346 | 327 | 308 | 298 | 274 | 311 | 273 |

- Measurement mode, packing order: median 1032 (356–1260), holds 281–340, against 193 (78–219) and 344–401 in block-id order. Coverage 675 against 381. B′ equals B: visible sets are 0.2% of set units here.
- The mechanism holds (lightmap chain asks 380 → 287, hold waiters 6,919 → 3,917 at 256), but late block-frames rise. Late causes at 256: 613 permit, 304 hold, 115 read in flight, against 118, 88 and 0. On permit-late frames the permits sit with hold waiters and pairs read during a hold and not offered (548 and 569 over 40 frames), not with pairs behind unsent slices (4).
- Reading, unverified: in packing order each burst's first slices carry its tallest blocks, so holds fall in the first drains after a jump, when the drawn set most needs reads. Late block-frames follow when holds fall more than how many there are; no slice order alone reaches 82.

### Part 2 review fixes on the walk (2026-12-21)

The completed-reads walk after review round 1, logs `target/measure/runs/task13/walk/`. Late block-frames outside the stream wait.

| run | late | holds |
|---|---|---|
| measurement, median (range) over 0.9–1.1 | 188 (78–206) | 375 (320–401) |
| lifted, slice 256 | 206 | 401 |
| coverage, default | 237 | 371 |
| coverage, after round 2 | 150 | 361 |

- Measurement mode and lifted are as at Task 12b (193 and 206): the budget still cuts nothing there. Coverage falls from 381, the review's cut-pair and room-holding fixes acting where the tight clock cuts.
- After round 2 (logs `target/measure/runs/task13/walk-2/`), measurement mode is unchanged, 188 (78–206) with holds 375 (320–401); coverage falls again, to 150, band now waiting behind cut pairs.
- Run twice, the walk and the bake-gap gate place and cut alike in every drain, after both rounds.

### Checkpoint 3: after the time budget (0dd0865d8; 1660 2026-12-21, Mac outstanding)

GTX 1660 Super, `dev-tools` release, kit README's Checkpoint 3 section: 6 pilot, 18 batch, 2 reset and 6 CPU-loaded runs, all valid. Differs from checkpoints 1 and 2 by MSVC 14.52 (linker and C runtime). Full per-run table: `target/measure/windows-cp3-report.txt`; the Windows agent keeps the records. Worst figure over the batch's runs, checkpoint 1 / 2 / 3; the pilot is apart:

| Route | `lightmap_drain`, ms | Three drains summed, ms | Late lightmap block-frames, by run at checkpoint 3 |
|---|---|---|---|
| Stress far-point | 2.11 / 1.28 / 0.90 | 2.13 / 1.29 / 0.91 | 393, 233, 532 (214 / 268 before) |
| Stress smoothed | 2.50 / 2.15 / 1.05 | 2.52 / 2.18 / 1.07 | 3, 3, 4 |
| Stress teleport | 1.78 / 0.72 / 0.98 | 2.24 / 0.87 / 1.01 | 2,628, 2,400, 2,774 (1,890 / 2,190) |
| Burst | 4.52 / 1.29 / 1.17 | 5.77 / 5.01 / 4.89 | 3,734, 3,749, 3,676 (1,390 / 1,595) |
| Showcase far-point | 4.34 / 0.99 / 0.79 | 5.18 / 2.65 / 2.57 | 0 |
| Glossy 512 teleport | 5.94 / 0.96 / 2.08 | 6.40 / 5.50 / 6.32 | 365, 370, 403 (331 / 370) |
| Reset, stress far-point | 2.58 / 1.32 / 0.97 | 2.88 / 1.71 / 1.52 | 932, 1,286 (967 / 1,067) |
| CPU load, stress far-point | 2.49 / 5.21 / 1.21 | 2.51 / 5.23 / 1.23 | 800, 216, 521 (217 / 268) |
| CPU load, burst | 5.79 / 1.05 / 1.24 | 6.63 / 4.46 / 4.03 | 3,221, 3,390, 3,231 (1,422 / 1,599) |

- Budgeted steps: at most 0.80 ms (reset) and 1.06 ms (CPU load), against the 0.56 ms budget; 0.10 ms on the burst. No count stopped a step on any run. The sums over 4 ms are mostly SH's drain, which this brief does not change. `playback_ring` with the GPU required: 5 passed.
- **Open: a spike in the lightmap drain's fixed work.** Glossy 512, frame 4861: 2.06 ms outside the budgeted steps in run 1 and 5.23 ms in the pilot, about 0.4 ms in runs 2 and 3; checkpoint 2 read about 0.4 ms there in all three. The 1.7 ms share is passed twice in four runs. Nothing installed or cleared on it. The Mac's checkpoint 2 runs hold smaller ones, up to 1.9 ms, near the same teleports. The records do not time the fixed work's parts, so the cause is unknown; submission of a landed batch is the first suspect, unproven.
- **Late blocks.** By log bucket, burst: waiting on a permit 1,260 → about 3,200, and a new wait on the block's slice, 98 to 175. Stress teleport: holds 218 → 461 to 523. Finished pairs keeping permits while their slice waits would explain the burst's permit wait; not yet shown.
- Fixed work, worst: 2.06 ms (5.23 in the pilot) on glossy 512, 1.16 ms on the burst; p99 0.34 ms on stress. Probe drain outside its plan, worst: 0.61 ms (showcase far-point). On the ruling's formula, share less budget less worst fixed work, the burst alone leaves the slice allotment about nothing, so the spike's cause comes before the allotment is set.
- Added for this (2026-12-21): the row's `lightmap_phases_ns` and `lightmap_target_units`, and the reducer's five worst frames by fixed work. Timed in `dev-tools` builds only.

### Checkpoint 3: the fixed-work spike and the slice allotment (Mac, 2026-12-21)

The timers' build (e83da137a) on the Mac, all runs valid, agent's turn closed. Both builds on checkpoint 2's start script, which its binary needs. Data: `target/measure/runs/spike`, `diag`, `trial`.

- **The spike is submission, and part 1 has it too.** Eight glossy 512 runs each, interleaved: frames with over 1 ms of fixed work, 16 on this build and 19 on checkpoint 2's (6f8a20030); worst 3.30 and 2.55 ms. Submitting a landed batch takes 0.2 ms at the median and up to 3.18 ms; everything else outside the budgeted steps stays under 0.2 ms there. It looks like a wait in the submit call, not work; what it waits on is unknown. The 1660's cause is inferred from this, not timed.
- **A second frame over the share: landing a compaction.** Applying a chain the planning worker returned took 1.90 and 2.12 ms of planning on the stress map (two of eight stress far-point and reset runs at the current allotment), 1.59 ms at worst in the trial below. Independent of slice size.
- **The slices were far smaller than ruled.** The allotment, 256 × 67 ns = 17 µs, came from the walk harness on the stress map. In the engine the stress map costs about 0.1 µs a unit, but a burst after a quiet stretch costs 0.5 to 1 µs, so slices fell from 128 units to 16 and a teleport's changes took 30 to 44 drains. All of one burst teleport's changes together cost 0.34 to 0.53 ms.
- **Trial: an allotment of 256 µs**, what 256 units cost at the burst's dearest, about 1 µs; the estimator starts there, so a slice still carries 256 until a cost is measured. Uncommitted: `target/measure/allotment-trial.patch`. Three interleaved runs a row, current / trial:

| Route | Late lightmap block-frames | Worst `lightmap_drain`, ms | Worst slice apply, ms |
|---|---|---|---|
| Burst | 4,589, 3,783, 3,678 / 1,636, 1,646, 1,632 | 0.61 / 0.86 | 0.06 / 0.25 |
| Stress teleport | 2,576, 2,414, 2,741 / 2,394, 2,354, 2,436 | 0.57 / 0.71 | 0.09 / 0.14 |
| Stress far-point | 457, 340, 687 / 281, 261, 268 | 1.92 / 1.30 | 0.11 / 0.22 |
| Glossy 512 teleport | 392, 391, 404 / 391, 385, 420 | 1.11 / 1.15 | 0.10 / 0.06 |
| Reset, stress far-point | 1,070, 953, 960 / 959, 946, 946 | 1.58 / 1.59 | 0.08 / 0.26 |

- No trial run passes the 1.7 ms share; held drains fall on every stress row. Its cost: the placement step passes its 0.56 ms budget further, 1.17 ms at worst against 0.74, on a few drains a run (three to five on far-point, four to fourteen on the reset).
- On the ruling's formula with the worst submit waits counted as work the slack is negative; without them, 1.7 less 0.56 less about 0.6 ms leaves about 0.5 ms. The owner decides the allotment.
- Probe drain outside its plan, worst on the Mac: 0.82 ms (glossy 512), against 0.61 on the 1660 and the provisional 1.04. The plan's steps took at most 0.10 ms.

### Checkpoint 3 at the ruled allotment (0bda1bd24, both machines, 2026-12-21)

Slice allotment 0.256 ms, probe plan budget 0.48 ms. The 1660 ran 31 runs (`--measure-5`, 596836929: this commit and the kit; report `target/measure/windows-cp3b-report.txt`), the Mac 21 (`target/measure/runs/stream4`), all valid. The Mac's agent was idle, the state of `stream2`, so its set compares with that one. Worst over every run, ms; late block-frames a run.

| Route | 1660 `lightmap_drain`: baseline / after the move / now | 1660 late: baseline / after the move / now | Mac `lightmap_drain`: baseline / after the move / now | Mac late, now |
|---|---|---|---|---|
| Stress far-point | 2.11 / 1.28 / 1.21 | 214 / 268 / 268, 281, 268 | 3.09 / 1.72 / 1.41 | 268, 268, 292 |
| Stress smoothed | 2.50 / 2.15 / 1.03 | 0 / 19 / 0, 6, 6 | 4.70 / 3.39 / 2.11 | 19, 19, 19 |
| Stress teleport | 1.78 / 0.72 / 0.87 | 1,890 / 2,190 / 2,265, 2,337, 2,337 | 4.00 / 1.07 / 0.47 | 2,377, 2,417, 2,377 |
| Burst | 4.52 / 1.29 / 1.48 | 1,390 / 1,595 / 1,588 each | 17.43 / 0.78 / 0.87 | 1,636, 1,632, 1,632 |
| Showcase far-point | 4.34 / 0.99 / 0.86 | 0 / 0 / 0 | 19.45 / 0.89 / 0.76 | 0 |
| Glossy 512 teleport | 5.94 / 0.96 / 1.46 (8 runs) | 331 / 370 / 373 to 434 | 20.84 / 1.71 / 2.16 | 392, 368, 390 |
| Reset, stress far-point | 2.58 / 1.32 / 1.20 | 967 / 1,067 / 946, 946 | 3.09 / - / 1.51 | 946, 959, 946 |
| CPU load, stress far-point | 2.49 / 5.21 / 1.41 | 217 / 268 / 268 each | | |
| CPU load, burst | 5.79 / 1.05 / 0.79 | 1,422 / 1,599 / 1,595, 1,589, 1,595 | | |

- **Four Mac frames pass lightmap's 1.7 ms share, none on the 1660, loaded runs included: a stop for the owner (AC 42).** Glossy 512, 2.16 and 1.93 ms, nearly all in `submit`. Stress smoothed run 2, frame 6274, 2.11 ms: 1.97 in `plan`, on the drain that records a repack's last copies. Stress smoothed run 1, frame 5620, 1.79 ms: placement ran 1.26 ms against the 0.56 ms budget, with 0.41 of submit. The first three are the ruled follow-up's kinds; the fourth is not. On this route the Mac had 218 such frames at baseline and 10 after the stream move.
- Budgeted steps, worst: 1.32 ms on the Mac (stress smoothed), placement each time it passes 0.56.
- Slices: the worst apply is 0.51 ms (903 units) and 0.30 ms (628) on the 1660, 0.36 (239), 0.28 and 0.26 on the Mac. Five drains in the two sets pass 0.256 ms, none on a frame over the share. The allotment sizes a slice from an estimate and does not cut one.
- Probe drain outside its plan, worst: 0.62 ms on the Mac and 0.57 on the 1660, inside the 0.82 set.
- The 1660's glossy 512 spike is submission too: 1.0 to 1.4 ms in `submit` on four frames of eight runs. One burst frame spent 0.74 ms in `stream_send`.
- **SH waits on submission as well, and longer:** 8.0 to 9.7 ms on one burst frame of every Mac run, 7.3 to 9.0 of it in SH's `submit` phase, the baseline's 8.5 (7.8 in `submit`) included. Older than this brief, and the largest streaming hitch in either set; the follow-up covers both streams.
- The other stops do not fire. Longest hold 21 drains on the Mac, 15 on the 1660. Burst, SH's longest mandatory wait 12 drains against 14, late cluster-frames 635 against 688. Frames with the three drains over 4 ms, Mac median: burst 1 against 3, glossy 23 against 30, showcase 1 against 2.
- **Walk, measurement mode:** median 90 late outside the stream wait, 90 at every price scale; holds 293 (longest 14). It was 193 (78 to 219) at the old allotment, accepted as pop-in; the count after the stream move is 82. Logs: `target/measure/runs/task14-sweep`.

### Research: how streaming systems bound residency work (2026-12-20)

A short web pass (sources in the session; primary talks for id Tech, Granite and Frostbite budgets not found, so those are unverified).

- Per-frame residency work is bounded by fixed, hand-tuned counts: UE virtual texturing `r.VT.MaxUploadsPerFrame`, Nanite `r.Nanite.Streaming.MaxPageInstallsPerFrame` and `MaxPendingPages`, Unity `streamingMipmapsMaxFileIORequests`. No system found derives per-frame work from a clock; Unity's virtual texturing adapts demand (a mip bias when its cache fills), not the work.
- Every system found allocates fixed-size pages or tiles (Nanite 128 KB pages, virtual-texture tiles, Barrett's physical page cache): taking a free or least-recently-used page has no packing problem, so no repack, growth hold or compaction. Requests are taken a capped number a frame from a priority-sorted list; a coarsest level that is always resident covers a burst (Nanite's root pages).
- Variable-size packing is what makes the order of room holding matter here; established systems design it away. The cheap fix inside this design is to plan room against the whole pending change while applying it in slices; the structural one is fixed-size pages.
- GPU timing on Metal: wgpu offers timestamp queries only where the device samples counters at stage boundaries (macOS 11+); AMD-equipped MacBook Pros are reported not to, so the Radeon target likely has none. A coarse signal (frame or acquire time) with count caps as the fallback is the practical adaptive design.

## AC-to-proof

Numbered in the brief's order.

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 | Frame thread does no lightmap or probe upload work (P1): per-thread work counters with the stream parked, lightmap and probe | achievable as stated | pass: work counters with the stream parked, and source gates over the lightmap and probe stream code (review fix) |
| 2 | Placed pair is a stream-wait miss until landing, never sampled earlier (P3): GPU pool-sample harness with a held stream; controller bucket test | achievable as stated | pass |
| 3 | Slices land in planned order, own texels after each landing, upload before the copy that moves it (P4): GPU pool-sample harness | achievable as stated | pass |
| 4 | Request order within a resource, one batch a drain, no resource holds another (P5): three-lane handshake stream test | achievable as stated | pass |
| 5 | Failed drain sends nothing; refusals before any request; failed build or gone thread fatal (P6): stream tests with injected failure and a dropped thread | achievable as stated | pass: injected failed builds through both drains and a gone thread (review fix); session classes `Stream` fatal |
| 6 | Reset with batches out leaves no entry on a rect a newer pair took (P7): model invariant per submission + GPU harness | achievable as stated | pass: GPU harness with repack slices out and a second reset (review fix) |
| 7 | Hold ends at the landing; past the ceiling logged and counted (P8): stream + controller test | achievable as stated | pass |
| 8 | New generation live only in its last copy's landing drain (P20): stream test with a held stream, rebind counted | achievable as stated | pass |
| 9 | Controller replaced with batches out (P35): stream + controller test, GPU harness for texels | achievable as stated | pass |
| 10 | Untargeted while out: installed, then freed, once each (P21): controller + stream test | achievable as stated | pass |
| 11 | Pair bytes to landing, its permit to placement, probe permit and charge to landing; stream bytes bounded at N and 4N and back to start (P22): handshake test reading ledger rows, lightmap and probe | achievable as stated | pass: lightmap staging and payload bounded at 1, 4 and 16 pairs (review fix); probes at landing |
| 12 | Unload, level change and decline (P23): session lifecycle tests with a held stream | achievable as stated | pass: a next level on the same stream thread gets no old batch, both resources |
| 13 | Reset drops a growth's unsubmitted copies; its drop waits on submitted work only (P24): stream test on the growth ledger | achievable as stated | pass: the upload lane's drop read while the stream is parked. A queued copy job can hold the textures until the next landing (comment, §4) |
| 14 | Queues keyed by load (P44): applies only if E25 lands first, then a two-load stream test | not applicable: E25 lands after both parts (owner, 2026-12-19) | not applicable |
| 15 | Each batch submitted once; fixed landing count in tests (P32): stream test + repeat-run test | achievable as stated | pass for submit-once and the fixed landing count (`PoolMirror`, model fixtures); the run-twice comparison passes with AC 22 |
| 16 | Budget edge, shared across steps, one unit each, waiters spend it (P9): model tests on a test clock | achievable as stated | pass: `a_spent_clock_places_one_new_pair_and_cuts_the_rest`, `waiters_seat_whole_on_a_spent_clock_and_their_time_spends_the_budget`, `frame_budget::tests` |
| 17 | Ceilings hold on a frozen clock; GPU counts on a frozen and a spent one (P10): model tests | achievable as stated | pass: `a_frozen_clock_places_every_pair_of_a_permit_cap_batch`, `clearing_stops_at_its_ceiling_on_a_frozen_clock`, the repack and growth bounds on both clocks (`budget_pin_tests`) |
| 18 | Cut pair's return, order, buckets and charges (P11): model + controller tests | achievable as stated | pass: `cut_pair_tests`, `cut_pairs_place_before_new_pairs_in_request_order` |
| 19 | Pair cut at a hold's start rides the first batch after it, counted as a hold wait (P25, P38): controller + model tests | achievable as stated | pass: `a_pair_cut_before_a_hold_rides_the_first_batch_after_it_as_a_waiter` |
| 20 | Waiters processed whole on a spent clock (P38): model test | achievable as stated | pass: `waiters_seat_whole_on_a_spent_clock_and_their_time_spends_the_budget`, `a_waiter_without_room_joins_the_try_and_the_chain_and_is_never_cut` |
| 21 | SH's raised budget takes what all the frame's drains left (P45): waiting-budget tests with scripted times, and a frame with no SH drain | achievable as stated | pass: probe planning time now reaches the sum (review fix) |
| 22 | Harnesses repeat (P37): dry run, bake-gap gate and completed-reads walk each run twice and compared per drain (the walk and gate `#[ignore]`-gated, on demand) | achievable as stated | pass: the dry run repeats as an ordinary test; the walk and the bake-gap gate, run twice, place and cut alike (`#[ignore]`-gated, run for Tasks 12 and 13). As restated, coverage gates nothing and measurement is a sweep's median |
| 23 | Cut pair's wait bound; past the ceiling logged and counted (P39): model + controller test | achievable as stated | pass: `on_a_spent_clock_a_cut_pair_places_within_a_drain_for_each_cut_pair_ahead`, and the three `a_frame_budget_wait_…_the_ceiling_is_logged_and_counted` tests |
| 24 | Target slices (P40): controller + model tests | achievable as stated | pass, as amended by the clock-sized slice ruling: `target_slice_tests`, `slice_size_tests`, `slice_cost` |
| 25 | Pair against an unsent target (P43): controller tests, reset and unload included | achievable as stated | pass: `a_pair_waits_with_the_controller_for_the_slice_that_carries_its_change`, its waiter and cut-pair twins, and `slices_and_late_landings_never_break_the_drain_contract` |
| 26 | Untried target goes before older retries (P12): model test | achievable as stated | pass: `an_untried_target_the_budget_left_goes_before_due_retries`, `a_target_left_untried_is_tried_before_taller_arrivals` |
| 27 | Two slices ready, one lands (P30): handshake stream test | achievable as stated | pass |
| 28 | Settling lifts budgets and landing limit, not probe capacity; capture's preload returns installed (P13): session + capture tests | achievable as stated | pass: settling lifts the one-batch limit for both and capture lands each batch (part 1); `a_settling_drain_ignores_the_budget_and_the_ceilings`, `settling_and_preload_batches_lift_the_renderers_budget` (part 2) |
| 29 | Lightmap settle waits for landings (P26): session test | achievable as stated | pass |
| 30 | Entry and fade start at landing (P14): slot-map test + fade frame test | achievable as stated | pass |
| 31 | Probe that left its slot gets no entry (P15): slot-map test + pool frame test | achievable as stated | pass |
| 32 | Probe budget (P41): controller tests on a test clock | achievable as stated | pass: `plan_budget_tests` in `probe_streaming` and `session/probe_residency` |
| 33 | Refused batch rolls back; eighth declines (P16): existing session tests kept, with a batch out | achievable as stated | pass |
| 34 | Probe settle reads landed (P17): session test + reveal frame test | achievable as stated | pass |
| 35 | Planned settling, landed in play: fades in (P27): session test | achievable as stated | pass |
| 36 | Eviction against an out batch (P28): slot-map test, both orders | achievable as stated | pass |
| 37 | Same probe installed twice (P34): slot-map test | achievable as stated | pass |
| 38 | Eviction never ahead of an earlier batch (P36): stream test | achievable as stated | pass |
| 39 | Consecutive probe batches land one a drain with their own clocks (P29): handshake test | achievable as stated | pass |
| 40 | Report (P18): row-field tests, reducer unittests over a fixture record, one test per bucket surface | achievable as stated | pass: probe CPU stage, budgeted-step times, ceiling stops, landed counts and stream-wait bucket on every miss surface pass; lightmap and probe stream-wait counts and batches out, cuts, clears, phases and target units in the row and `stages` (part 2) |
| 41 | Grep gates (P19): source-scan tests | achievable as stated | pass: `lightmap_and_probe_requests_name_no_wgpu_and_the_stream_never_calls_the_queue`, `no_player_setting_names_a_streaming_time_budget` |
| 42 | Baseline, after the stream move, after the time budget: playback on both targets, and the completed-reads walk | manual (executor-run; stops listed in the brief) | baseline and after-the-move figures on both machines (Measurements); after-the-budget at the ruled allotment on both (Measurements, *Checkpoint 3 at the ruled allotment*). Four Mac frames over the 1.7 ms share, worst 2.16: accepted by the owner. Walk 90, under the accepted 193 |
| 43 | Mid-level reset and teleport on the stress map, both targets | manual (executor-run) | baseline and after-the-move figures (Measurements); part 2: the reset clears all 1,318 old entries in one drain, against 256 a drain before, and sends its targets over five, worst drain of them 0.50 ms (Mac); worst slice on the reset and teleport routes 0.30 ms on the 1660 and 0.26 on the Mac, inside the 1.7 ms share |
| 44 | CPU-loaded run on the 1660 | manual (Windows agent) | one 5.22 ms frame stopped for the owner; a 20+20 loaded A/B did not repeat it and the baseline stretched more (Measurements). Accepted by the owner. Part 2: no frame over the 1.7 ms share, worst 1.41 |
| 45 | Probe burst at the largest tile, permits full, both targets; gives the probe share | manual (executor-run) | probe share figure taken (1.3 ms CPU, 0.18 ms GPU); applied in part 2: worst probe drain 0.57 ms on the 1660 and 0.25 on the Mac at the 512 tile |
| 46 | Playtest: stress map and burst route | manual, owner in-engine | pass for part 1: owner playtest of the burst route, the stress map and the teleporter courts; pass for part 2: owner playtest on the 1660, 2026-12-21, "looked solid" |

No row needs restatement. Part 1's full gate at 5b470baba: 24,999 tests passed with the GPU required; one failed, an SH install-cost test that flakes under parallel GPU load on origin/main too. Clippy with `dev-tools,capture --all-targets` fails only on main's `model_cache_tests.rs:409`.

## Tasks

Task 1 is not the first slice. The riskiest premise, that one arrival-order stream thread starves no resource, can only be judged against a baseline from code that reports these facts, so reporting lands first and is small. Task 2's runs can go while Task 3 is written.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Report facts on today's code.** Split `playback/record/row.rs` and any file the task takes past ~800 lines first, in its own commit. CPU stage for the probe drain (plan and renderer drain); `lightmap_drain`'s budgeted steps timed apart from the rest; GPU frame mark for probe writes; lightmap pairs installed a frame; per budgeted step, the drains its ceiling stopped before the clock, SH's included; worst sum over three drains in `stages`; `docs/camera-routes.md`. The commit is the baseline binary. AC 40 (its baseline part). | integrating executor | — | done. `row.rs` stayed under 800 lines, so no split. Row: `probe_drain`, `lightmap_steps_ns`, `lightmap_steps_at_ceiling`, `sh_steps_at_ceiling`, installs, probe admission; `stages` gains the streaming steps and sums three drains. Tests: pool model 340, engine 260, renderer 198, reducers 166. Outstanding: the probe timestamp test needs `TIMESTAMP_QUERY`, which the Mac lacks; the 1660 runs it in Task 2. |
| 2 | **Baseline (checkpoint 1).** Stress map seeded `2,2` on both routes, showcase far-point, burst route ×3; production routes ×3 for medians; completed-reads walk; mid-level reset and teleport; a largest-tile probe burst (fixture baked at `--reflection-probe-tile 512`, parameters recorded here); the CPU-loaded 1660 run. One pilot run per config first. AC 42–45, baseline parts. | integrating executor, Windows agent | 1 | done, both machines. Figures under *Measurements*. |
| 3 | **First slice: lightmap installs on the stream.** `StreamLanding`'s batch limit; a lane per lightmap stream state with the warmed pool moved to it; an install request (payloads, placements, table writes) as plain data with a build job writing staging directly; outcome gains placed apart from installed; the frame thread only places. Repack and growth stay whole behind a drained stream until Task 4. GPU pool-sample harness green. AC 2; parts of 1, 5, 15. | integrating executor | 1 | done, with Tasks 4–7 in one commit: the Mac baseline held the machine while all five were written, so they were first compiled together. |
| 4 | **Slices, growth and reset on the stream.** Copies with two origins; repack slices and table writes as requests; growth layers in their own command buffer; swap, hold end and retirement at landing; reset, decline, unload and level change with batches out. The shared landing tracker in `render-cpu`. AC 1, 3, 5–10, 12, 13, 15, 27. | integrating executor | 3 | done. `stream/landing.rs` and `install_job.rs` (renderer), `policy/landing_hold.rs` and `lightmap_pool/landing.rs` (model). Proofs: `stream_landing`, `stream_slices` (13 GPU tests), `growth_spread_tests`. |
| 5 | **Controller and harnesses: placed until landed.** Placed phase, permit and charge to landing, installed-then-evicted order, stream-wait bucket on every surface, settle and capture's preload on landings, `PoolMirror` and the test mirrors landing a fixed count after the request. AC 2, 10, 11, 15, 28, 29, 40. | worker (controller, walk, diagnostics), then integrating executor | 4 | done. Placed phase, `miss_stream` on every surface, `PoolMirror` lands one drain after the request. Proofs: `stream_landing_tests`, with a 4,000-frame history of late landings, evictions, holds and replaced controllers. |
| 6 | **Probes on the stream.** Split `reflection_probe_streaming.rs` if it grows past ~800 lines. `ProbeSlotMap` plans requests and writes entries at landing with serials; evictions ride the queue; a landing call every frame with the scene clock; controller states planned and landed; permits held to landing; settle and preload read landed. AC 1, 4, 11, 12, 30, 31, 33–39. | worker in its own worktree (probe files do not overlap 4 and 5), merged by the integrating executor | 3 | done by a worker, reviewed and merged. Proofs listed under AC 30–39 in its tests: `reflection_probe_streaming/stream_tests`, `probe_residency/{tests,settle_tests}`, `reflection_probe_pool/landing_tests`. |
| 7 | **One ceiling over every drain.** Each streaming drain reports its time, probe planning included; SH's leftover reads the sum; spend reset each frame. Three-resource order test. AC 4, 21. | integrating executor | 5, 6 | done. `render/streaming_spend.rs`; the probe drain reports from `hooks.rs`. The review found the plan's own time missing from the sum; the session now hands it over (`take_plan_time`). |
| 8 | **Stream replay (checkpoint 2).** Task 2's set again on both targets. Judge starvation from each resource's stream-wait count. Report the probe share, lightmap's reduced share, the probes' GPU share, both time budgets and the budgeted steps' p99 on the slower target. Any stop in AC 42, or a budget its steps' p99 does not fit, waits for the owner. | integrating executor, Windows agent | 7 | done on both machines; permit ruling built. One loaded 1660 frame of 5.22 ms waits for the owner (AC 44). |
| 8a | **Land part 1.** Owner playtest of the burst route and the stress map; `/preflight`, `/review-panel`, `/fix-review-findings`; §4 updated for what part 1 built; PR on the owner's word. | integrating executor, owner | 8 | done: gate, review panel and fixes, §4, playtest and AC 44 accepted; pushed for review as part 1's pull request. |
| 9 | **Target slices.** Deltas and reset targets in slices of one count, removes first, then by rank; the wire contract's order; pairs, waiters and cut pairs held for an unsent delta. AC 24, 25. | worker (controller), integrating executor (model) | 8a | done. `TARGET_UNITS_PER_DRAIN` (256) covers deltas and reset targets; removes first, then sets by class, then block id; the reset's unsent side is kept by class (`reset_slices.rs`), so a batch walks its pending deltas and its own slice. The slice is fixed at the offer (`target_slice.rs`): a pair or waiter behind a later slice is not offered or sent, counts as awaiting the renderer drain, and is released once if its block leaves. The model applies removes before sets. Cut pairs take the same gate in Task 10. Proofs: `target_slice_tests` (8, one a 400-frame walk through `LateLandings`). §4's *Hold* and *Reset* bullets update at landing. |
| 10 | **Lightmap time budget.** The shared budget type; the steps in the order under Owner rulings, with today's order measured beside it on the walk; cut pairs returned by identity with their own mark and bucket; ceilings from structural bounds; contiguous clears merged; the wait ceiling. AC 16–20, 23, 26, 28. | integrating executor | 9 | done; the order is the owner's. `frame_budget.rs` (render-cpu) holds the clock (wall, scripted, unit-priced) and limits; the model's six budget steps (`LightmapBudgetStep`) report under the four `DrainStep` labels. `first_try.rs` seats waiters exempt, then cut pairs, then new pairs, all or nothing over the pairs the clock reached. Reset clearing stops at `RESET_CLEARS_PER_DRAIN`, one warmed staging buffer of entries. The renderer budgets play drains at 560 µs, wall clock; settling drains are lifted. Cut pairs and band cuts ride the wire (`batch.cut`, `outcome.cut`, `outcome.band_cut`); the controller queues cut pairs (`cut_pairs.rs`) and counts `cut_by_frame_budget` on every report surface, with a 24-frame wait ceiling logged. Proofs: `frame_budget::tests` (7), `budget_tests` (22), `room_hold_tests`, `stream/tests/frame_budget.rs` (5), `cut_pair_tests` (10), boundary contract (4). Pin tests still to write, with Task 12: P10 repack and growth bounds on frozen and spent clocks; a cut pair is not a jam and chains before growth; a waiter without room; `seats_alone` stopped by the clock; a jam's growth pass keeping its stamp; P39 through `LateLandings`; P43 behind an unsent delta; preload and session settling. The new clearing counters are not yet in the playback row (AC 43, Task 12). Order comparison under Measurements. |
| 11 | **Probe time budget.** The plan stops between probes, commits what it reached, keeps the rest. AC 32. | worker | 10 | done. `probe_streaming/plan_budget.rs` holds the share, the budget and the ceilings on render-cpu's `FrameBudget`; `plan_drain_on` reads the clock between probes, and a probe it did not reach comes back in `ProbeDrainPlan::cut`, uncommitted, its record in a `Cut` phase holding its permit, never offered or charged again, and dropped with its permit freed if it leaves the targets. Settling plans lifted; capture's preload plans unlimited. Proofs: `probe_streaming/plan_budget_tests.rs` and `session/probe_residency/plan_budget_tests.rs` (10; P41, P13, P45). Left for Task 12: the plan's budgeted step time apart from `probe_drain`, its cut count and ceiling stops on the playback row and `stages`. |
| 12 | **Repeatable harnesses and gates.** Fixed-cost clock for the completed-reads walk; dry run and bake-gap gate shown unbudgeted; grep gates; report completion: lightmap's and the probes' stream-wait counts and batches out in the playback row and `stages`, the probes' from the renderer's batches out (P18; part 1 has them for SH alone in the row, and lightmap's wait in the telemetry window, log, debug tab and capture report). AC 22, 40, 41. | integrating executor | 10, 11 | done. The completed-reads walk pins Task 10's priced clock by default (`PINNED_DRAIN_BUDGET`; `POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET=lifted` lifts it; real-time is exempt) and gives 381, matching Task 10 run for run. Run twice, the walk and the bake-gap gate place and cut alike in every drain (ignored tests, run: `target/measure/runs/task12/`); the dry run plans lifted and repeats as an ordinary test. Grep gates: `lightmap_and_probe_requests_name_no_wgpu_and_the_stream_never_calls_the_queue`, `no_player_setting_names_a_streaming_time_budget`. The playback row gains cut pairs, band cuts, entries cleared, table write runs, each resource's stream wait and batches out, and the probe plan's step time, cuts and ceiling stops; `stages` reports them. Task 10 and 11's pin tests: `budget_pin_tests.rs` (P10, P11, P38, `seats_alone`, Q8), P39 through `LateLandings`, P43, P13. To note at landing: §12's Record and Reducer paragraphs name the new fields; preflight runs only `test_playback_trace_*.py`, so `test_playback_stages_steps.py` runs by hand. |
| 12a | **Walk slice lever and sweep (owner, 2026-12-20).** `POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT` sets the play slice count in the walk alone; `tools/lightmap_walk_sweep.py` runs the walk once per value of any lever and reports each run and the median and range. | worker | 12 | done. A controller field read by `slice_count`, its setter test-only and grep-gated (`the_play_slice_count_lever_is_test_only`); the run label and `walk-result` carry the count. The sweep over 224, 256 and 288, lifted, reproduces 155, 206 and 245, holds 354, 401 and 340. Proofs: 4 lever and result tests, 2 controller tests, 16 script tests. |
| 12b | **Time-derived slices, the walk's measurement mode, the GPU limits seam (owner rulings, 2026-12-20).** The renderer reports its cost per applied target unit; the controller sizes each play slice from it against the slice allotment, 256 until a cost is measured. The walk gains measurement mode, priced at the slower target's costs at its real budget, judged as a sweep's median. Repack copies, growth layers and probe tiles a drain read through one limits struct, values unchanged. AC 22, 24, 25, 42. | worker | 12a | done. The renderer's outcome reports applied units and their time; `validate_applied` refuses applied ≠ sent. `slice_cost.rs` holds the measured cost (67 ns a unit, this Mac) and allotment (17,152 ns) and the estimator; the slice size is fixed when a batch is built. The walk gains `POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET=measure` at Task 10's real budget and `POSTRETRO_LIGHTMAP_WALK_PRICE_SCALE`. `streaming_gpu_limits.rs` holds repack copies (256), growth layers (2) and probe installs (16) behind one accessor; the old constants are gone. Proofs: `slice_size_tests` (6), `slice_cost` (4), `lightmap_outcome_applies_every_unit_its_batch_carried`, `a_drain_applies_every_target_unit_and_times_it_outside_the_budget` (both pools), GPU `an_outcome_reports_every_target_unit_applied_and_their_time`, 3 lever and 1 result test, 2 seam tests, 1 sweep test. Measurement median 193: a stop, under Measurements. |
| 10b | **Room planned against the whole pending change (owner, 2026-12-20).** Pool room is planned against every pending target change, not the slice in flight; slices still carry the deltas and pairs as before. The walk's measurement sweep runs again and its median is compared with 82. AC 24, 25, 42. | worker, after a design pass | 12b | measured, set aside: slices in packing order flatten holds but raise late block-frames (measurement median 1032 against 193); under Measurements. The walk stop is accepted as pop-in (owner, 2026-12-21). |
| 13 | **Preflight and review loop, part 2.** `/preflight`, `/review-panel`, `/fix-review-findings` until clean; the full gate once with `dev-tools` and `capture`, GPU required. | integrating executor | 12 | done. Preflight clean but the SH install-cost GPU test, which fails on main too and passes alone. Review: round 1, 12 reviewers, no must-fix; round 2, one reviewer, no must-fix; fixes under Corrections. Focused gate after round 2: render-cpu 1,133, loader 62, engine lightmap 291, probe 89, streaming 539, session 305, playback 8, renderer GPU-required lightmap 138, SH 403, reflection probe 45, dry run 59, Python suites. Full gate with `dev-tools` and `capture`, GPU required: 21,909 passed, 2 failed, the SH test and `playback_ring_times_marked_drain_and_frame_encoders_on_the_gpu`, which needs `TIMESTAMP_QUERY_INSIDE_ENCODERS`, absent on this Mac, and fails only because the GPU is required. Clippy over all targets: the touched crates clean; the workspace run stops at `assertions_on_constants` in `crates/net/src/wire/npc_equipment.rs`, which this branch does not touch. Walk repeats pass. |
| 14 | **Measurements and playtest (checkpoint 3).** Task 2's set on both targets, AC 43–45 after figures, the walk against Task 8's count, the owner's playtest. Sets `PROBE_DRAIN_WORK_OUTSIDE_PLAN` from the measured outside work and the slice allotment from lightmap's measured CPU slack (owner, 2026-12-21), then reruns the walk's measurement sweep at that allotment. AC 42–46. | integrating executor, Windows agent, owner | 13 | done: both machines measured at the ruled allotment, both constants set, the walk rerun, the four frames over the share accepted, and the part 2 playtest passed on the 1660. Full gate on d4422a75e (main merged, `dev-tools` and `capture`, GPU required): 22,040 passed, 2 failed, neither this brief's: `ui_md_states_the_change_gated_text_contract` fails on main's own `ui.md`, and `playback_ring_times_marked_drain_and_frame_encoders_on_the_gpu` needs timestamps inside encoders, which this Mac lacks; it passes on the 1660. fmt, clippy with and without the features, release check, crate graph and the Python suites pass. The owner called the landing on 2026-12-21. |

§4 carries what this brief built: the shares, the time budgets, target slices, the steps and cut pairs, and the probe plan budget.
