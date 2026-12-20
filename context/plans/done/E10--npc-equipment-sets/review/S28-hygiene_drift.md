# S28 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve_after_fixes.** The code matches the brief's Runtime equip and Wield contract. No mislead-an-agent (red) drift was found.
- Three behaviors check out against the live code:
  - The apply runs before `tick_deferred_effects` (`tick.rs:78-79`).
  - The script step is marked for valid no-ops and for built-in or missing-descriptor weapons, but not for skipped subjects.
  - Hand selection is keep, then `wield`, then first non-built-in.
- I re-derived the numeric expectations in the tests by hand. They are consistent:
  - the retarget matrix at 50 ms lower / 100 ms raise (swap ticks 3 and 6, ready +6);
  - the 10/40 armor stack results;
  - the crush expectations (95/10/0, then 95/40/25).
- All `#L` anchors that `proof-map.md` and `plan.md` use for these four files resolve to the `fn` lines.
- No post-baseline overlay exists on these paths. The working tree is dirty elsewhere (`crates/sim/src/spawner.rs`, `scripting/primitives/*`, and others) but not on S28 paths.

The two yellow items are a vacuous "frame split" claim in tests and the file header's context-file pointer. The rest are green nits.

## Code findings

### 🟡 Should fix

**S28-HD-01 — `tests.rs:181,188,290`; `impact_mount_tests.rs:243,285`**
- Quoted live text:
  - `tests.rs:181`: `fn npc_equipment_queue_tick_boundary_uses_old_stack_on_reaction_tick_and_new_stack_across_frame_splits()`
  - `tests.rs:188`: `for groups in [vec![2], vec![1, 1], vec![0, 1, 0, 1, 0]] {`
  - `tests.rs:290`: `"the next tick's hit sees the filled new stack under every frame split"`
  - `impact_mount_tests.rs:243`: `for frame_ticks in [&[2usize][..], &[1usize, 1][..]] {`
  - `impact_mount_tests.rs:285`: `"every frame split preserves old/new hit stacks"`
- Sequence:
  - Every variant makes exactly two sequential `simulate_tick_with_presentation_aim` / `full_tick` calls on a fresh registry.
  - `tick_start.rs:32` advances the host tick inside each call. Nothing in the harness models a frame boundary, snapshot cadence or accumulator.
  - The `groups` and `frame_ticks` loops therefore produce byte-identical call sequences. They are only different Rust loop shapes.
- Expected vs actual:
  - The name and messages claim frame-split invariance. The tests prove one tick sequence three times.
  - The real multi-tick-frame proof is in netcode (`npc_equipment_full_tick_apply_survives_snapshot_cadence_multitick_frames...`).
  - Downstream, `proof-map.md:128` (A079) repeats the claim: "Actual fixed-tick old/new complete stack across frame splits". `plan.md` carries the same test name.
- Fix: drop the vacuous loops and the "frame splits" wording, or rename to `..._on_reaction_tick_and_next_tick`. Re-word the A079 assertion-scope text to cite the netcode multi-tick proof for frame grouping.

**S28-HD-02 — `npc_equipment.rs:3`**
- Quoted live text: `// See: context/lib/entity_model.md §5, §7c; scripting.md §12.`
- `entity_model.md` §5 is "Update Model". Its Update Order table (rows 0–13, lines 194-209) has no row for a tick-start equipment apply or deferred effects. §7c "Equipment and switching" (line 426) says only "On a tick a script step reaches an NPC, the script wins over its graph". The apply-order contract (next tick start, ahead of impact phases and AI) is stated only in `scripting.md` §12, Equipment steps (line 844). The §5 pointer therefore lands on a section that does not carry the contract this file implements.
- Fix: cite `scripting.md` §12 (Equipment steps) and `entity_model.md` §7c, and drop §5. Alternatively, add the apply as a tick-start row in the §5 table (a doc edit).

### 🟢 Nits

**S28-HD-03 — `npc_equipment.rs:57,88,164`: non-obvious ordering with no "why"**
- Line 57: `registry.mark_npc_equipment_script_step(id);` sits before the built-in and missing-descriptor `continue` at 58-65. This encodes the brief's "script wins the tick even for a no-op" contract (E-36), and that skipped subjects do not get priority. Nothing in the code says so.
- Lines 19/88: the `take_npc_equipment_requests` / `restore_npc_equipment_requests` pairing reuses the queue allocation and keeps anything queued during apply. It is also unexplained.
- Line 164: `layer.refill = Default::default();` clears a pending lifecycle refill because the value was just set. `LayerRefill::None` would read better.
- Fix: add one-line "why" comments.

**S28-HD-04 — `npc_equipment.rs:58-63,101-106,107-134` vs `builtins/npc_equipment.rs:39-44,61-85`: duplicated logic**
- The built-in-weapon test (`mesh.is_builtin_weapon`) appears inline in the Wield arm and as a closure in `equip`, and again in `equip_at_spawn`. The set-to-`NpcEquipmentItems` construction is duplicated too: the carried-weapon filter, the hand choice, and `gear`/`layer_capacities` mapping.
- The spawn and equip hand rules already differ by one clause (equip keeps the current hand). That makes it a drift risk.
- Fix: extract a shared `items_from_set(set, builtin, weapons, keep_hand)`.

**S28-HD-05 — `priority_tests.rs:72-75`: weak assertion**
- Quoted live text: `hand(&registry, id) == "pistol" || registry.npc_equipment(id).unwrap().switch_target() == Some("pistol")`
- With default `lower_ms` 0 the hand deterministically swaps on the start tick, so the `||` hides which outcome holds.
- Fix: assert the hand directly.

**S28-HD-06 — adjacent, `tick.rs:72-75` (S24-owned)**
- Quoted live text: `// This is the fixed-tick queue boundary. Producers run later in this tick (...), so every newly queued effect keeps its full authored delay until the next fixed tick...`
- The block now also applies the equipment queue (line 78) ahead of deferred effects. The comment does not name it.
- Fix: add a clause such as "the equip and wield queue applies first, ahead of every impact phase".

**S28-HD-07 — `priority_tests.rs:1-2`: header covers only the first test**
- Quoted live text: `// Actual fixed-tick queue → AI decision boundary, with a control that proves the wield row would otherwise enter.`
- The file also holds the retarget lower/raise tick matrix, the two-step zero-lower test and the graph-started-switch priority test.
- Fix: widen the header, for example "Queue apply → AI decide and switch-timing proofs".

## Comment drift
- 🟡 S28-HD-01 and S28-HD-02 above.
- 🟢 S28-HD-06 and S28-HD-07 above.
- No stale "consumed by Y" cross-references in `npc_equipment.rs`. The header accurately says "before deferred effects, mover crush and every other impact on the next fixed tick", and `tick.rs:78-79` matches.
- Test nuance (green, no change required): `npc_equipment_queue_earliest_ready_hit_uses_new_stack_after_deferred_health` (`impact_mount_tests.rs:242`) does not discriminate "apply before `tick_deferred_effects`".
  - `DeferredEffectKind` has only `Despawn`, `SetHealth` and `SetNpcLifeState` (`deferred_effect.rs:23-27`), and none touches layers.
  - The assertion message at `:271` is accurate. The test name over-suggests ordering evidence.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/sim/src/sim/npc_equipment.rs` | +174/−0 | +0/−0 | 1–174 |
| `.../npc_equipment/impact_mount_tests.rs` | +413/−0 | +0/−0 | 1–413 |
| `.../npc_equipment/priority_tests.rs` | +410/−0 | +0/−0 | 1–410 |
| `.../npc_equipment/tests.rs` | +461/−0 | +0/−0 | 1–461 |

Required context read in full:
- `context/lib/index.md` (1–216)
- `development_guide.md` (1–454)
- `testing_guide.md` (1–272)
- `context_style_guide.md` (1–214)
- E10 `index.md` (1–425), `research.md` (1–265), `plan.md` (1–625), `proof-map.md` (1–168)

Producers and consumers read outside scope:
- `crates/sim/src/sim/tick.rs:1-40,66-130,500-520`
- `crates/sim/src/sim/tick_start.rs:1-110`
- `crates/entities/src/registry/npc_equipment/requests.rs:1-75`
- `crates/entities/src/registry/npc_equipment/switching.rs:1-322`
- `crates/entities/src/registry/npc_equipment.rs:166-222`
- `crates/sim/src/scripting/builtins/npc_equipment.rs:1-157`
- `crates/sim/src/sim/weapon_stage/switching.rs:1-76`
- `crates/entities/src/registry/npc_lifecycle.rs:60-150`
- `crates/entities/src/components/defense_layers.rs:15-55`
- `crates/entities/src/components/deferred_effect.rs`
- `crates/sim/src/impact_effects.rs:150-210`
- `crates/sim/src/scripting/builtins/data_archetype_test_fixtures.rs:238-257`
- `context/lib/entity_model.md` §5 (186-213) and the §2/§4/§7c equipment paragraphs (71, 114, 175, 426)
- `context/lib/scripting.md` equipment lines 91, 750, 755, 821, 844

## Reading gaps
None for the scoped files or the mandatory context. `entity_model.md` and `scripting.md` were read only at the sections the flow crosses (§5, §7c, equipment paragraphs). `resource_management.md` §7 and `networking.md` were not read, since this slice crosses neither.

## What's done well
- Subject capture at reaction time versus name resolution at apply time is proven. The `later` spawn is not equipped (`tests.rs` ~426-460), and the stale-slot test (`:140`) covers recycled ids.
- The retarget matrix (`priority_tests.rs:242`) derives every expected swap and ready tick from the 50/100 ms durations. That is a real player-parity check, not a passthrough.
- The mover-crush test uses a real door collider and a real crush. It dedups by `last_hit_tick` so a non-hit impact flush cannot fake a hit.
- Log-warning assertions use the shared `LogCapture` and assert exactly one warning naming both the archetype and the set.

## Self-check
- Every finding quotes the current on-disk text, and I re-verified the line numbers against the files.
- HD-01 was confirmed by reading the loop bodies and `tick_start.rs:32`, where the host tick advances per call.
- HD-02 was confirmed by reading the §5 table and the §7c and `scripting.md` equipment text.
- HD-05 depends on the default `lower_ms` of 0, which I confirmed at `combat.rs:691`.
- I did not assess feature-level changelog coverage (`docs/changelog.md` has no equipment entry; that belongs to a docs slice).
- Nothing was executed, and no tests, Cargo or builds were run. No runtime evidence is claimed.

I have no memory facts to pass back.
