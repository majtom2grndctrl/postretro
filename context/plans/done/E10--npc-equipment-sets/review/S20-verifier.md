# S20 — Verifier

Reviewer: independent verifier lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve_after_fixes.** The load-side availability model matches the AI runtime predicates where both apply to the same graph:
- the per-mode fireability resolver is shared;
- built-in weapons are detected per rig;
- `wield` targets are judged by whether they can be entered;
- skip rules agree: the whole initial descent, `queue`, self rows and same-pose `"*"` rows;
- selectors do not own the activity they sit in;
- lookup keeps the first descriptor of a name.

Error messages name the archetype, the set, the rest or activity, and the weapon in hand, as the Acceptance rows require. Mod-init and staged rejection are atomic, and the integration tests show it in both VMs. Two contract gaps remain, and both need the owner:
1. A hot reload is checked against the incoming graph, while live NPCs run their retained spawn-time graph with incoming attack data.
2. The initial-descent rule is stricter than the brief's "only a graph it leaves stuck" (Decisions, index.md:51).

## Code findings

### 🟡 Should fix

**S20-CV-01 — crates/scripting-core/src/runtime/attack_availability.rs:12-107 (with staged_preflight.rs:11-17) — the staged check judges the incoming graph's structure, but live NPCs run their retained graph with incoming attacks (owner decision on the remedy)**

The two layers disagree:
- **Contract.** index.md:307 (A057): "A hot reload that would leave a reached rest with no way out or the initial descent unavailable, under any set or without `equipment`, is rejected, and the running descriptors stay in force". entity_model.md:426: "The stuck-rest and initial-descent graph checks run per declared set and wielded weapon, and reject a hot reload that would strand a rest." The file header, attack_availability.rs:1, says "Mod-wide attack availability checks over the descriptors that will run."
- **Runtime.** ai/src/brain_programs.rs:216-218: "A reload reseats no live brain, so its `graph` keeps the spawn-time attacks." projectile_attacks.rs:128-137: `effective_attack` returns `live.and_then(|live| live.attacks.get(name)).or_else(|| graph.attacks.get(name))`. `attack_available` (projectile_attacks.rs:141-148) reads that resolution against the retained graph's rows, rests and initial. The refresh plan has no Brain kind (entities/provenance.rs:25-33). The check, meanwhile, receives only `active: &[EntityTypeDescriptor]` (staged_preflight.rs:16) and never looks at live Brain graphs.

Reproduction:
1. Archetype `guard` has no `equipment`. Weapon `rifle` is hitscan, with mode `bolt` (has a projectile) and mode `semi` (no projectile).
2. v1 graph: idle → stance `rest`; `rest`'s only row is attack `shot` (rifle, `bolt`). It loads, and a guard spawns.
3. Hot reload to v2: add a `rest` row to `idle`, and change `shot`'s mode to `semi`.
4. The check on the active union sees v2: `rest` exits through `idle`, so it passes and the reload commits.
5. The live guard still runs v1. Its only `rest` row goes to `shot_rest`, which is marked for `shot`. `shot` now resolves to `semi`, so it is unfireable: `attack_available("shot") == false` and the row is skipped (transitions.rs:197-209).
6. The guard sits in `rest` until it respawns or the level reloads. Expected per A057: the reload is rejected. Actual: it commits.
7. The same pattern strands the root initial. In v1 the initial is `openingShot`; v2 changes the initial and makes `shot` unfireable. The live NPC reseats to v1's unavailable `openingShot` on every decide (entities/components/brain.rs:983-1000).

Proposed fix: in the staged preflight, also check each distinct retained live Brain graph. Find each graph's descriptor through its provenance in the active union, overlay that descriptor's attacks by name using the `effective_attack` rule, and run the per-set, per-hand checks. Run once per distinct graph `Arc`, before any live write. This widens what the Decision says the check judges (index.md:51, "the incoming set as the reload deferral leaves it"), so the owner should confirm it. The alternative is to state in the brief that live instances run unchecked until respawn.

**S20-CV-02 — attack_availability.rs:202-206, 228-231 and 116 — the initial-descent check rejects graphs the runtime never gets stuck in (owner decision; it changes how A054 is read)**

The two layers disagree:
- **Contract.** index.md:50: "rejects a carried state that leaves the attack of the graph's initial descent (the root's initial activity and each nested initial) unavailable: the active-path fallback ends at the initial activity, so it must stay enterable". index.md:51: "An unfireable attack alone never rejects; only a graph it leaves stuck does." index.md:45: "an unfireable attack is unavailable and its rows are skipped".
- **Validation.** `check_envelope` calls `unavailable_descent(envelope, &envelope.initial, …)` (line 202) for every envelope. It reaches every Graph layer of every activity (lines 228-231), including envelopes not on the root's initial descent and those whose parent is itself unavailable (`ancestor_exit` true).
- **Runtime.** Nothing ever reseats a nested initial except through a row, and rows are skipped when their whole initial descent is unavailable (transitions.rs:197-202; graph_eval/availability.rs:29-55). The fallback reseats the root only (entities/components/brain.rs:981-1000).

(a) Nested envelope off the root descent. Archetype `grunt`, set `kit` = {rifle, pistol}, both held in hand. Root initial `idle` has a row to compound `engage`, whose nested initial `fire` fires a rifle attack. Under the pistol hand, the runtime skips the row into `engage`. If the NPC entered `engage` under the rifle and then switched, `fire` reads as left on the next decide. Nothing gets stuck. Load instead rejects with "archetype `grunt` initial descent activity `fire` is unavailable while wielding `pistol` in equipment set `kit`". Without `equipment`, the same shape with an unfireable nested attack also rejects, contradicting index.md:45/51. The sibling test equipment_checks/tests.rs:247-255 pins this rejection even when the parent `outer` is itself unenterable under that hand.

(b) A `wield` root initial. Line 116 judges a `wield` action by whether it can start a switch (`wieldable.contains(name)`). The runtime keeps a `wield` activity while its weapon is in hand or is the switch's target (`keeps_wield_activity`, ai/brain_programs/equipment.rs:145-147, used by graph_eval/availability.rs:20-22). So a root initial `wield` that names the weapon already in hand (non-built-in) is stable at runtime but rejected at load. The built-in case is a genuine reseat loop and should keep rejecting.

Proposed fix, if the owner reads index.md:50 as the root's initial descent only:
- run the initial check only along the root's initial descent;
- for nested envelopes, rely on the row skip;
- judge a `wield` initial by "kept or enterable" rather than "enterable";
- update equipment_checks/tests.rs:247-255 and :508-513.

If the owner intends the stricter rule, amend index.md:50-51 instead.

### 🟢 Nits

**S20-CV-03 — staged_commit.rs:305-330, 388; core.rs:219-230 — the deferred next-level snapshot is installed without an availability check (owner decision)**

- Availability is checked only on the active union (staged_preflight.rs:16). The incoming snapshot is stored as `deferred_mesh_descriptors` and promoted by `install_deferred_mesh_descriptors` at the next level load, with no check.
- The scoped test `npc_availability_staged_checks_use_the_retained_projectile_not_raw_incoming` asserts that this snapshot fails the check (integration_tests.rs:205-206) and that the reload commits. So the next level loads with a stuck `rest` and only the runtime "attack disabled" warning.
- A057 requires the commit, so rejecting would change an Acceptance row. The life-state precedent (staged_preflight.rs:29-34) does check `incoming`.
- Suggest: log one warning at commit, naming the archetype and the rest that will be stuck at the next level load. Or ask the owner whether the check should reject on the incoming snapshot.

**S20-CV-04 — attack_availability.rs:274-308 (and proof-map A055/A056) — the per-attack clause has no test**

- A055/A056 require rejection "even beside the same weapon's projectile-mode attack" / "even when another attack on the same weapon fires".
- The cited unit fixture `graph()` declares one attack, `shot`. `npc_availability_load_checks_fireability_per_mode_and_preserve_other_exits` swaps that attack's mode rather than adding a fireable sibling attack. equipment_checks/tests.rs:130 checks warnings only.
- The code is per-attack by construction (lines 57-68, 86-90).
- Fix: add a second attack on `rifle` in mode `bolt` that is not a `rest` exit, and assert the `semi`-only rest still rejects.

## Comment drift
- 🟢 attack_availability.rs:1, "Mod-wide attack availability checks over the descriptors that will run." This overstates the check for live NPCs, which run their retained graph (S20-CV-01). Reword as "…over the effective descriptor union (new spawns); live brains keep their spawn-time graph", or let the CV-01 fix make it true.
- Overlay references.rs:56-57, "Not `equipment_input`: it drops an empty name, which this check must still report as an unlisted weapon." Accurate: brain.rs:274-278 filters empty names, and equipment_checks/tests.rs:533 pins the empty-name rejection.
- Other comments in scope match the code and their producers: 123-124, 208-209 (matches expand.rs:150-162), 222-223, and references.rs:1-2.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/runtime/attack_availability.rs | +355/−0 | +0/−0 | 1-355 complete |
| crates/scripting-core/src/runtime/attack_availability/integration_tests.rs | +667/−0 | +0/−0 | 1-667 complete |
| crates/scripting-core/src/runtime/attack_availability/references.rs | +80/−0 | +2/−0 (live working tree; an earlier transient `equipment_input` version was reverted while I reviewed) | 1-82 complete (final), plus the transient 1-78 |

Required context read completely: context/lib/index.md 1-216; development_guide.md 1-455; testing_guide.md 1-273; the E10 index.md 1-425, research.md 1-265, plan.md 1-626 and proof-map.md 1-168.

Routed contracts read: entity_model.md 21-185 (§2, §3, §4) and 321-436 (§7c); scripting.md 33-136 (§2), 690-764 (§11), 765-935 (§12); resource_management.md 496-541 (§7).

Producers and consumers read outside scope:
- scripting-core: runtime/staged_preflight.rs 1-155; runtime/staged_commit.rs 200-399; runtime/mod_init.rs 130-219; runtime/core.rs 200-255; runtime/equipment_checks.rs 1-134; equipment_checks/tests.rs 1-554; data_descriptors/behavior_lowering/expand.rs 1-594.
- ai: graph_eval/availability.rs 1-56; graph_eval/transitions.rs 1-375; brain_programs/equipment.rs 1-207; brain_programs/projectile_attacks.rs 1-149; brain_programs.rs 205-350.
- foundation: brain.rs 160-329; data_descriptors/types/behavior/recursive.rs 60-110, 180-239, 370-430, plus its working-tree diff; behavior.rs 78-128 (ActionVerb); combat/projectile_attack.rs 17-37; ir/mod.rs 107-143.
- entities: data_descriptors/types/mounts.rs 52-64; data_descriptors/types/entity.rs 445-485; components/brain.rs 975-1013; provenance.rs 15-33.
- sim: scripting/builtins/data_archetype.rs 254-261.
- Grep-located reseat and graph-replacement sites.

## Reading gaps
- networking.md was not read. This flow (load and staged availability validation) never touches snapshot ordering or version gates.
- Not read: entity_model.md 1-20 and 186-320 (§5-§7b) and 437 onward; scripting.md 1-32, 137-689 and 936 onward; resource_management.md outside §7. This flow does not touch them.
- equipment_checks/mounts.rs was not read. It is S23's mount/socket rules and is not part of the availability contract.

## What's done well
- One fireability resolver in foundation feeds both load and AI, so the per-mode verdict cannot drift.
- `rest_exits` keeps generated `breakOn` rows out of the exit count, which matches the stance rule that an unshot enemy must not hold a stuck pose.
- Staged checks run on the post-deferral union. Tests in both VMs prove rejection leaves descriptors, generation, health, carried equipment, stores and deferral untouched, and that a retained rig or projectile is honoured.
- The two rejection routes (FailedBuild vs post-deferral Rejected) are pinned separately rather than blurred.
- Lookup keeps the first descriptor of a name, the same as the runtime.

## Self-check
- I read every scoped line, including the overlay. I re-checked the overlay after it changed mid-review, and the final state is comment-only.
- Every finding names two disagreeing layers, with file:line, the live text and a concrete sequence.
- CV-01 rests on the retained-graph fact. I verified it in brain_programs.rs:216-218 and 240-301 and in the refresh-plan component kinds.
- CV-02 rests on the reseat being root-only (brain.rs:981-1000) and on the row skip covering the whole initial descent.
- I did not re-report earlier findings. The S09/S10-CV-04 `equipment_input` question was resolved by the coordinator's revert, which I confirmed. S20-HD items are not duplicated.
- I executed no tests and claim no runtime evidence; every verdict comes from reading source.

## Open questions (owner)
- Should the graph checks also judge live hand states that no declared set describes? Example: a reload deletes the in-hand weapon immediately (index.md:74). The live NPC keeps the deleted weapon in hand, so its other held attacks are unavailable until a `wield`. The check never judges that hand. The brief accepts the behavior, but it is a live stuck window related to CV-01.

Memory: I used none. The session's memory folder was empty, and I made no chat-memory reads.
