# S07 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths). Second pass: all reading gaps from the first pass are closed (see Coverage).

## Verdict
approve_after_fixes. The refactor is faithful. behavior_step.rs is a verbatim extraction of the old compute.rs block, apart from `snap.id` becoming `id`, `&brain` becoming `brain`, `selector_memo.get` becoming the `prior_choices` argument, and the added `ActionVerb::Wield { .. } => None` arm. transitions.rs matches the old graph_eval.rs, apart from the availability additions (`unavailable`, `leaving_unavailable`, the first `skips` check and the `staggered && !unavailable` guard). The graph_eval.rs test changes are only `rest_exits: Default::default()` fixture fields and an import move. No file header cites a wrong context file, no TODO/FIXME is in scope, and no live comment is wrong now. The weakness is that the new availability behavior has no stated "why", and the comments beside it still list only the pre-change behavior. I re-verified HD-01..05 against the live text and the brief's availability and retention Decisions. All five stand, and one new nit (HD-06) is added.

## Code findings
None. No hot-path waste, dead code, `unsafe`, `unwrap`, panic or logging issue in scope. The per-row `initial_descent_available` and `attack_available` calls run on decide ticks only and allocate nothing.

## Comment drift

### 🟡 S07-HD-01 — transitions.rs:193-196 (`RowSelection::skips` doc), :178-179 (fields)
Live text: "A row the walk passes over without evaluating its guard: one to the current activity, one into the pose being skipped, a hold's release row before its time or without its turn on the current target, or a release's own row before its moment."
The first check in `skips` (lines 198-209) is new: it skips a row whose target's complete initial descent is unavailable (`initial_descent_available`), or whose `queue` attack is unavailable (`attack_available`). That is the brief's "skipped before selection" contract (Decisions › Gated attacks, "A row's target is its whole initial descent") and the doc omits it. The new field `leaving_unavailable` (line 179) has no doc, yet at 213 and 219 it waives the `release_after` and `after_moment` gates. The brief grounds that waiver: "its attack turn ends, whether a mark, a hold or a release holds it" (Decisions › Gated attacks). An agent reading the doc would not learn that an unavailable current activity may leave through release or moment rows the clock has not opened.
Verdict: keep. Fix: add the availability skip to the doc list, and one doc line on `leaving_unavailable`, e.g. "The current activity can no longer run: its release and moment gates are waived so any row out can fire."

### 🟡 S07-HD-02 — transitions.rs:38-47, :113-117, :127, :148-153
Live text, `select_transitions` doc: "Evaluate each active envelope outer-to-inner. At a level, `"*"` rows run before the active activity's own rows. A winning edge seats its target and complete initial descent immediately, then ends this pass…"
Live text, flinch comment: "A flinch over a release or recover closes the activity's own rows … once the reaction plays out, the flinch route is taken instead."
New code: `let unavailable = !activity_available(bound, current);` (line 95, uncommented), `if staggered && !unavailable {` (127), and `if unavailable { return TransitionPass { transitioned: brain.reseat_to_initial(), queued: None }; }` (148-153, uncommented). The Decision (index.md Gated attacks; entity_model.md §7c Equipment and switching) is "reads as left on the next decide, through its first enabled row, else the graph's initial activity". The code implements that, but nothing in the file says so. The doc and flinch comment read as complete and omit that an unavailable active activity (a) bypasses its `stagger_to` route and (b) reseats the whole path, dropping `queued`, when no row leaves it. A reader cannot tell the reseat is the contracted exit and not a fallback bug, or why the flinch route is skipped.
Verdict: keep. Fix: a short comment above line 148, e.g. "An active activity whose attack or wield became unavailable leaves on this decide: a row out wins first, else it reseats to `initial` (a flinch route would re-enter the dead activity, so it is bypassed at 127)." Add one sentence to the `select_transitions` doc.
Open question for the tracer, not a finding: whether a staggered unavailable release should take its flinch route. That is a behavior question and outside this lens.

### 🟡 S07-HD-03 — availability.rs:7-56
Live text: "/// Selectors are policy, not activity ownership: losing one selector attack never evicts its enclosing activity." (on `activity_available`). The other two functions have no doc.
- `activity_available` (retention) uses `keeps_wield_activity` for `Wield`, while `action_available` and so `initial_descent_available` (entry) use `can_enter_wield`. The two predicates differ (equipment.rs:127-147: entry rejects built-ins, a same-tick script switch and a no-op switch; retention keeps the activity while the hand or the canonical switch target names the weapon). The brief states this split twice (Decisions › Switching is explicit, "leaves it on the next decide … once its weapon is neither wielded nor the running switch's target", and "A row into a `wield` activity is skipped … whenever its `wield` would start nothing"). The code carries no "why", so a "simplification" to `action_available` would evict a wield activity mid-switch.
- The doc on `activity_available` states a policy that the function does not implement. The selector exclusion is simply that it reads only `activity.action` and `activity.attack_turn`. Reword to say what is checked and why selectors are excluded.
- `initial_descent_available` follows only the first `Graph` layer (`find_map`) and treats a missing `child.initial` as unavailable. The one-stateful-layer assumption is recorded only in transitions.rs:156-157 ("AC18 makes this unambiguous").
Verdict: keep. Fix: `///` docs on `action_available` and `initial_descent_available` naming entry versus retention and the one-graph-layer assumption.

### 🟢 S07-HD-04 — graph_eval.rs:1-3, behavior_step.rs:1-4 (headers)
Live text, graph_eval.rs: "// Recursive behavior-statechart evaluation and the verb resolvers used by the AI tick. The transition ordering contract lives entirely in `select_transitions`."
`select_transitions` now lives in the `transitions` submodule, and `availability` is not mentioned. The header has no "See:" line, against development_guide.md §5.2 (two lines: what the file owns, then its governing context file). behavior_step.rs has three description lines plus "See:", slightly over the §5.2 shape. Both lines are accurate, just stale or long.
Verdict: keep. Fix: "…lives in `select_transitions` (`graph_eval/transitions.rs`); entry eligibility is in `graph_eval/availability.rs`." plus "// See: context/lib/entity_model.md §7c". Optionally trim the behavior_step.rs header to two lines.

### 🟢 S07-HD-05 — adjacent, pre-existing (not in the baseline diff)
- crates/ai/src/lib.rs:211-212: "or acts on it (`graph_eval::engages`)". No `engages` exists; the live names are `engages_active` and `engages_path`. Verified identical at cfbcaad14, so it is not caused by this diff.
- context/lib/entity_model.md:106 and :426, and index.md:104, point at `ready/E10--npc-equipment-sets/`, while the plan is in `in-progress/`. context_style_guide.md §Documentation Lifecycle says "The durable library never links to plans, specs, or research archives". Two matches already at cfbcaad14. This is a landing/closeout item for the "Docs amended at promotion" step, not a code change.
Verdict: keep as nit; not attributable to S07.

### 🟢 S07-HD-06 — feature-level open question (new)
`docs/changelog.md` §Unreleased contains no line about equipment sets, `wield`, `carries`/`wields`, gear or `equip` (grep of "equipment|wield" returns nothing). The code-review checklist asks for a line for a change a game developer would notice. This slice's availability behavior also changes every archetype: an unfireable attack is now skipped, and an archetype naming two non-built-in attack weapons is rejected at load (brief Decisions › One wielded weapon; Gated attacks). That may warrant an Upgrading step. The plan defers docs to landing, so this is a coordinator item, not a finding against these five files.

### Checked, no drift
- Headers: behavior_step.rs ("entity_model.md §7c · scripting.md §11"), availability.rs ("§7c (Equipment and switching)"), transitions.rs ("§7c") and compute.rs name existing sections. entity_model.md §7c is "NPC Brain Component" and holds the bold "Equipment and switching" paragraph (line 426). scripting.md §11 is "Typed Command Buffer" and holds the brain-scope and Equipment-facts bullets (748-750). The scripting §11 pointer is inherited from compute.rs's original header.
- behavior_step.rs: every moved comment still describes its code. "Target selection and clip settlement stay in compute" matches compute.rs 330-470 (target, perception, reachability) and 585-591 (`settle`). `decide_span`, the cooldown seed and the entered-clip-clock comments match the code unchanged.
- compute.rs (read 1-800): the `mod behavior_step;` declaration and the call site (445-480) are consistent. `whiffed_release` is read before the call ("Read before transitions"), and `settle` and the attack proposal follow, so ordering comments are true. Remaining `ActionVerb::Attack` destructures (618, 733) correctly use `let ... else`.
- transitions.rs: the TurnGate, QueueState, `granted_last_tick`, `held_under_mark` and `release_held` docs match the code, which is unchanged from the old graph_eval.rs.
- graph_eval.rs (read 1-1285): selector_action's `availability::action_available` use matches its comment ("A passing row with no action reads as no match") and the Decision that selector attacks never evict the activity. The tests changed only by `rest_exits` fields and an import. The legacy "AC7/AC13" test-message labels are pre-existing.
- No TODO/FIXME, `unsafe`, `unwrap()` or untagged logging in scope. `pub(crate)` re-exports are equivalent in reach to the old `pub(super)`, since `graph_eval` is a top-level module.
- File size (development_guide §2.1): transitions.rs 375 lines. compute.rs is still 800 lines after the extraction, which the brief's Path line (421) asked to split. It was split once, and this is not a finding.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/compute.rs | +42/−207 | +0/−0 | 1-800 (whole file, in chunks 1-80, 80-330, 330-560, 560-800); full baseline diff for moved ranges; old 449-640 compared to behavior_step.rs 74-260 |
| crates/ai/src/compute/behavior_step.rs | +269/−0 | +0/−0 | 1-269 (all) |
| crates/ai/src/graph_eval.rs | +21/−347 | +0/−0 | 1-1285 (whole file, in chunks 1-140, 140-330, 330-649, 650-969, 970-1285); baseline diff head |
| crates/ai/src/graph_eval/availability.rs | +56/−0 | +0/−0 | 1-56 (all) |
| crates/ai/src/graph_eval/transitions.rs | +375/−0 | +0/−0 | 1-375 (all); diffed against old graph_eval.rs 20-375 |

Required context read in full (bounded chunks):
- context/lib/index.md 1-216.
- development_guide.md 1-454 (1-230, 231-454).
- testing_guide.md 1-272.
- context_style_guide.md 1-214.
- entity_model.md §7c 321-435 (321-380, 381-437).
- scripting.md §11 690-763 (690-729, 730-765).
- index.md 1-425 (1-215, 216-425).
- research.md 1-265 (1-135, 136-265).
- plan.md 1-625 (1-160, 161-320, 321-470, 471-625).
- proof-map.md 1-168.

The packet's other routed sections (entity_model §2/§4, scripting §2/§12, networking, resource_management §7) concern surfaces this scope does not touch, and I did not read them. Outside scope: brain_programs/equipment.rs 100-175, brain_programs/projectile_attacks.rs 139-150, lib.rs 105-112 and 205-215, engine_floor.rs 15-22, docs/changelog.md 1-30, plus targeted greps. I did not read the E10 tests that exercise this slice (npc_availability_tests.rs) beyond their names in proof-map.md.

## Reading gaps
- entity_model.md §2/§4, scripting.md §2/§12, networking.md and resource_management.md §7 (routed context named by triage for other slices). Their sections do not cross this scope's flow.
- npc_availability_tests.rs bodies, which hold the availability tests and are outside the five scoped paths.
No scoped line is unread.

## What's done well
- The extraction preserves evaluation order and every original "why" comment, including the delicate reseat-clip and cooldown-seed paragraphs, and replaces an eight-argument-wide inline block with a small `Inputs`/`Outcome` pair.
- Availability is isolated in one small module, and `skips` puts the availability test ahead of any guard evaluation. That is the Decision's "skipped before selection" contract.
- The transitions.rs gate docs (`granted_last_tick`, `held_under_mark`) explain the starvation hazard they guard against.

## Self-check
Every finding quotes live on-disk text I read in this session and was checked against the brief's Decisions (Gated attacks, Switching is explicit) and the library's §7c Equipment paragraph. No finding changes a Decision or an Acceptance row. HD-01 to HD-03 are weakened docs, not wrong ones. HD-05 and HD-06 are outside the five scoped paths. The behavior_step extraction was verified by a structured diff against the old block. No tests, Cargo or builds were run, so no runtime evidence is claimed. The only file written is this report.
