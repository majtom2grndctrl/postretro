# S09 — Verifier

Reviewer: independent verifier lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths; `git diff 26a1227f8..HEAD -- crates/entities crates/foundation` is empty).

## Verdict
**approve_after_fixes.** Contract surface: canonical set, gear and layer descriptors; per-instance carried, worn and wielded identities; request lifetime; the behavior-draw stream.

I checked these layers against each other:
- Rust types, serde schema and local validation.
- Shared VM lowering. Both readers call `equipment_entries_from_json` after health and behavior, and warn and drop with identical text.
- The mod-wide checker; the spawn, equip and reload materializers; the AI snapshot; wire capture and validation.

They agree on:
- Every revision-bumping mutation.
- The wielded name is always in the carried list. Both callers of `replace_npc_equipment_items` cancel the switch first.
- Capture sorts lists by byte order and removes duplicates, and empty stays distinct from absent.
- The request queue is first-in-first-out with generational ids, and stale subjects are skipped silently.
- One built-in predicate is used everywhere.

Two layers disagree, both 🟡:
- **CV-01:** the authored-field help text (FGD) versus how the runtime handles a blank key.
- **CV-06:** within the lifecycle code, the settled-death query versus the weapon reset on leaving a corpse.

The rest are nits and comment drift.

## Code findings
### 🟡 Should fix

**S09-CV-01** — The FGD and the spawn materializer disagree on a blank `equipment` key.

The disagreeing layers:
- FGD, `sdk/TrenchBroom/postretro.fgd:83`: `equipment(string) : "Equipment set (blank = weighted draw)" : ""`. Line 397, on `entity_spawner`: `"Equipment set for every spawn (blank = draw per NPC)"`.
- Runtime, `crates/sim/src/scripting/builtins/npc_equipment.rs:45`: `let key = entity.key_values.get("equipment").cloned();` has no empty-value filter.
- The spawner reads the key the same way at `crates/sim/src/spawner.rs:382` (`registry.get_map_kvp(spawner_id, "equipment")`) and copies it into each copy's synthetic entity at `:409-411`.
- The compiler passes empty values through. `crates/level-compiler/src/parse.rs:336-344` (`collect_entity_properties`) and the `is_runtime_map_entity_key` filter at about `:1971-1983` drop keys only.

Contract docs:
- `entity_model.md` §4 (:175): "With no key, each instance draws…".
- `docs/level_design.md:812`: "Unset".
- `scripting.md` §2 (:91) and §12 (:844) do not define a blank key.
- The FGD is the only layer that speaks about blank, and it promises a draw.

Runtime precedent for blank keys:
- The closest analog, another FGD string key whose help says empty means the default (`postretro.fgd:385`, `checkpoint(string) : "Checkpoint arrival set (empty: level start)" : ""`), treats empty as absent silently: `crates/sim/src/scripting/builtins/player_spawn.rs:36-42` `.get(CHECKPOINT_KEY).map(String::as_str).filter(|name| !name.is_empty())`.
- Two required-ish asset keys also treat empty as absent, but with a warning: `billboard_emitter.rs:69-80` `kvp_string` and `prop_mesh.rs:33-44` `kvp_model`. Neither FGD entry promises that blank is a default.
- So "blank = absent" is defined key by key, and the `equipment` key's own FGD text picks the silent form.

Sequence: a mapper sets `equipment` on a `grunt` placement, then clears it in TrenchBroom, leaving `"equipment" ""`.
- Expected under the FGD contract: a silent weighted draw.
- Actual: set names are never empty (`equipment.rs:65-67`), so `entries.iter().find(|entry| entry.set.name == key)` fails. `warn_key` logs ``[Equipment] …: equipment key `` is unknown on archetype `grunt`; drawing a declared set``, then the instance draws.
- On an archetype without sets the warning is ``… names a set on archetype `…` without equipment; carrying every attack weapon``.
- The empty string is also kept as `NpcEquipmentSpawn.key = Some("")` (`registry/npc_equipment.rs:32-33`). A later reload that adds or removes `equipment` then warns again through `refresh_plan/equipment.rs:39-41,83`.

Fix: filter empty values at both read sites, as `player_spawn.rs:41` does, so a blank key is never stored as provenance. Alternatively, change the FGD text. The fix sits outside S09 (exit S26 spawn), but the provenance contract it stores lives in this slice.

**S09-CV-06** — The weapon reset on leaving a corpse ignores whether the death settled.

The disagreeing layers:
- Settlement query, `crates/entities/src/registry/npc_lifecycle.rs:115-121`: `npc_death_has_settled` returns true for a health-bearing corpse only once `health.death_handled` is set. Only the death sweep sets that latch (`crates/sim/src/scripting_systems/health.rs:170-197`: "Life-state NPCs settle only in a corpse state").
- Reset, `npc_lifecycle.rs:216`: `(NpcBody::Corpse, NpcBody::Living | NpcBody::Down) => self.clear_npc_death_latch(id)`. At `:228-229`, `fn clear_npc_death_latch(&mut self, id: EntityId) { self.reset_npc_equipment_weapons(id); …`. It never reads `death_handled` before clearing it at `:233`.
- `reset_npc_equipment_weapons` (`switching.rs:146-153`) bumps `life_revision`, sets `switch = None` and clears queued operations.
- The AI then rebuilds the NPC's weapons fresh (`ai/src/weapon_controller/lifecycle.rs:76-82`: `actor_weapons.weapons.clear()` on a `life_revision` change).

Contract:
- `entity_model.md` §7c, Settling (:409): "A death settles at the death sweep … not when health reaches zero, so effects that land earlier in the tick can cancel it … A body with states is dead in a corpse state, at any health".
- Brief, One wielded weapon: "Only a settled death cancels a running switch"; "A revive or release does not refresh its weapons"; "A corpse raised by `setLifeState` comes back … with fresh weapon state".
- Plan Corrections (`plan.md:38`) adopts the sweep latch as the meaning of "settled".

Sequence:
1. An NPC with life states {alive, down, corpse (`shots: stop`)} is mid-lower, switching rifle→plasma.
2. Tick N, pellet 1: the impact policy `healthAfter ≤ 0 → target.setLifeState("corpse")` applies at once.
3. Same tick, pellet 2: a separate fire, since each hit applies before the next (`scripting.md` §1 Impact-policy evaluation, :55). The policy `target.inLifeState(corpse) and … → target.setLifeState("down")` runs. This comes before the stage-12 sweep, so the death never settles.

At step 3:
- Expected: a down NPC whose switch runs on its timers, with ammo, heat and owed recovery kept (E-23, E-35).
- Actual: `enter_npc_life_state` takes Corpse→Down, so `clear_npc_death_latch` calls `reset_npc_equipment_weapons`. The switch is cancelled (the hand keeps the outgoing weapon), queued operations are dropped, and the next AI sync rebuilds fresh `WeaponComponent`s. Ammo, heat and recovery are refreshed although no death settled.
- A settled corpse that is raised gets the same fresh state, so an unsettled corpse is indistinguishable from a raised dead one.

The reset itself is needed for settled deaths. A raise that lands between the sweep and the next AI sync must discard old resources (`switching.rs:145` comment), because `sync` retires the actor only on its next pass.

Fix: in `clear_npc_death_latch`, read the latch before clearing it and reset only when the death had settled, matching `npc_death_has_settled`. For example, `let settled = self.get_component::<HealthComponent>(id).map_or(true, |h| h.death_handled); if settled { self.reset_npc_equipment_weapons(id); }`. A healthless explicit corpse counts as settled, as in `npc_death_has_settled`. Add a regression test: corpse then down within one tick before the sweep keeps the switch and resources.

Owner decision: if the owner reads the brief's "A death settles … in a corpse life state" as "entering corpse settles", then the reset is correct and `npc_death_has_settled`'s sweep gate is what diverges. Either way the two lifecycle layers disagree. The adopted plan reading supports the fix above.

### 🟢 Nits

**S09-CV-02** — A validation that can no longer fail, whose doc contradicts the one-wieldable rule.
- `mounts.rs:207-210`: "the weapons its attacks name mount together, so two of them may put the same model on a socket but never different models." `entity.rs:443-444` repeats it.
- The check runs only without `equipment` (`entity.rs:480-487`), after the one-wieldable rejection (`entity.rs:453-475`). Built-ins cannot carry `attachments` (`mounts.rs:143-152`).
- So at most one attack weapon ever has an `attachments` map, and the "different models" error at `mounts.rs:224-232` cannot be reached.
- Fix: retire the check, or rewrite both docs as vestigial.

**S09-CV-03** — Mount errors call a gear item a "weapon".
- `MountDescriptor.item` now means "Canonical weapon name or gear identity" (`mounts.rs:34`).
- The messages still say weapon: `mounts.rs:131` ``"`{path}.item` must be a non-empty weapon name"``, `:138` ``"repeats weapon `{}`; each weapon takes one entry"``, `:179` ``"`{path}.{field}` for weapon `{}` is empty"``. The `mount()` doc at `:57` says "a canonical weapon name".
- Example: a `visor` gear entry with an empty `attachments` map fails with "for weapon `visor` is empty".
- Fix: say "item" in these messages.

**S09-CV-04** — Two parsers for the `@carries.` and `@wields.` names.
- `crates/foundation/src/brain.rs:273-278` exports `equipment_input` (re-exported at `lib.rs:47`) with an empty-name filter. Only tests call it (`brain.rs:680,690`).
- The load check at `scripting-core/src/runtime/attack_availability/references.rs:55-58` strips the prefixes itself without that filter. A bare `@carries.` therefore gets "reads `@carries.`, which no equipment set lists" there, but a bind error through `resolve_brain_input`. Both reject, with different diagnostics.
- `BrainInputRef::Carries` and `Wields` (`brain.rs:267-268`) have no doc comments, unlike their siblings.
- Fix: route `references.rs` through `equipment_input`, or delete the helper; document both variants.

## Comment drift
- 🟢 `crates/foundation/src/behavior_draws.rs:1-5`: the header names only the `activityRoll` and hold-release streams. The module now also owns `BehaviorDrawStream::Equipment` and `equipment_draw_index`.
- 🟢 `crates/entities/src/data_descriptors/types/entity.rs:437-444`: the `validate_across_components` doc ("The checks only the mesh and the behavior together can make") omits the equipment-entry validation and the one-wieldable rejection, both of which run without a mesh. The struct doc at `:388-405` omits the new `equipment` field.
- 🟢 `crates/entities/src/registry/npc_equipment/switching.rs:145` (feeds CV-06): "A corpse raised between AI calls must still discard its old resources." The caller also invokes this reset for an unsettled corpse exit.
- (The `mounts.rs` drift is folded into CV-02 and CV-03.)

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/entities/src/attack_mode_numbers.rs | +1/−0 | 0 | diff hunk (test literal) |
| crates/entities/src/components/brain.rs | +1/−0 | 0 | diff hunk (test literal) |
| crates/entities/src/data_descriptors/mod.rs | +2/−0 | 0 | diff (export lines) |
| crates/entities/src/data_descriptors/types/entity.rs | +40/−2 | 0 | 380–560 (all hunks) |
| crates/entities/src/data_descriptors/types/equipment.rs | +293/−0 (A) | 0 | 1–293 whole |
| crates/entities/src/data_descriptors/types/mounts.rs | +67/−58 | 0 | 1–245 whole + diff |
| crates/entities/src/data_registry.rs | +1/−0 | 0 | diff hunk (test literal) |
| crates/entities/src/lib.rs | +3/−1 | 0 | diff hunk (exports) |
| crates/entities/src/life_state_table.rs | +1/−0 | 0 | diff hunk (test literal) |
| crates/entities/src/registry.rs | +12/−0 | 0 | diff hunks; despawn/retire 1400–1480; `clear_for_level_unload` 1840–1905 |
| crates/entities/src/registry/npc_equipment.rs | +347/−0 (A) | 0 | 1–347 whole |
| crates/entities/src/registry/npc_equipment/requests.rs | +75/−0 (A) | 0 | 1–75 whole |
| crates/entities/src/registry/npc_equipment/switching.rs | +321/−0 (A) | 0 | 1–321 whole |
| crates/entities/src/registry/npc_lifecycle.rs | +12/−0 | 0 | 1–260 |
| crates/foundation/src/behavior_draws.rs | +20/−2 | 0 | 1–320 whole |
| crates/foundation/src/behavior_draws/equipment.rs | +109/−0 (A) | 0 | 1–109 whole |
| crates/foundation/src/brain.rs | +51/−5 | 0 | diff hunks; 236–360 (resolution enum, helpers, validation scope) |

**Required context read**
- In full: `context/lib/index.md`, `development_guide.md`, `testing_guide.md`; E10 `index.md`, `research.md` (1–266), `plan.md` (1–625), `proof-map.md` (1–169).
- `scripting.md`: §2 in full (33–136), §11 in full (690–764), §12 in full (765–935). Hot-reload text: §2 :57, :64, :66, :81, :89, :118, :133; §5 :169, :188; §8 :417; §11 :727, :754; §12 :857, :862, :876, :900, :913, :924.
- `resource_management.md` §7 in full (496–540).
- `networking.md`: Game-logic-owned apply invariant and Snapshot apply ordering in full (337–381); Version gates in full (1313–1457); :1489–1491. Version constants in source: `WIRE_VERSION = 48` (`handshake.rs:79`), `SNAPSHOT_VERSION = 30` (`wire.rs:419`).
- `entity_model.md`: §2 :71 and :114; §4 159–185; §7c 400–436 (Life states and corpses; Equipment and switching).

**Producers and consumers read outside scope**

scripting-core:
- `data_descriptors/equipment_lowering.rs` 1–125
- `js/entity.rs` 140–160; `lua/entity.rs` 180–200, plus block-order grep of both
- `runtime/equipment_checks.rs` 1–134
- `runtime/attack_availability/references.rs` 40–75
- `refresh_plan/equipment.rs` 1–160

sim:
- `scripting/builtins/npc_equipment.rs` 1–157
- `sim/npc_equipment.rs` 1–174
- `scripting/reactions/npc_equipment.rs` 1–63
- `spawner.rs` 370–470
- `scripting/builtins/data_archetype/materialize.rs` 30–100, 330–390
- `scripting/builtins/npc_mounts.rs` 130–200
- `scripting/builtins/player_spawn.rs` 34–75
- `scripting/builtins/billboard_emitter.rs` 66–82
- `scripting/builtins/prop_mesh.rs` 28–45
- `scripting_systems/health.rs` 140–215
- `sim/weapon_stage/switching.rs` 1–80
- `weapon_stage.rs` 31–48
- `weapon_stage/state.rs` BeginLower rows (49–56, 86–89, 191–220)

ai:
- `weapon_controller/switching.rs` 1–197
- `weapon_controller/lifecycle.rs` 1–240
- `brain_programs/equipment.rs` 1–200
- `brain_scope/binding.rs` 20–60

net and netcode:
- `netcode/replication/capture.rs` 260–296
- `net/wire/npc_equipment.rs` 1–130

foundation:
- `data_descriptors/types/behavior/recursive.rs` 212–221

level-compiler:
- `parse.rs` 336–350, about 1971–1983

SDK and docs:
- FGD :70–90, :385, :388–400, plus a grep of every blank/empty help string
- `sdk/types/postretro.d.ts` 63, 77–78, 323–324, 2878–2892, 3605–3633
- `postretro.d.luau` equipment lines
- `sdk/lib/data_script/commands.ts` 246–247; `commands.luau` 160–161
- `docs/level_design.md` 800–835

## Reading gaps
- `networking.md`: the Current contract (1458–1502) and Combat authority sections beyond Version gates are not read. My surface does not cross them beyond wire identities, which belong to S11.
- `entity_model.md` sections other than those listed are not read.
- For modified files whose diffs are test literals or export lines only (attack_mode_numbers, components/brain, data_registry, life_state_table, data_descriptors/mod, lib), I read the hunks only. They touch no contract behavior.
- Of `registry.rs`, I read only the despawn, level-clear and field-declaration regions around the hunks, not the whole file.

Open questions, not findings:
- `replace_npc_equipment_items` does not itself enforce that a running switch target stays carried. Every current caller cancels first, so the wire invariant (wielded ∈ carried) depends on callers.
- `clear_npc_death_latch` is also reached from reload remaps at `npc_lifecycle.rs:164` and `:193`: a corpse whose state is removed or remapped to a living state. Whether a reload-forced exit from a corpse should refresh weapons is not stated in the brief.

## What's done well
- The set-body comparison runs on the declared body before unresolved weapons are omitted, and keeps choice weights out of the body.
- Every carried-state mutation bumps `revision` exactly where cached consumers (AI snapshot, netcode capture) need it. `mark_npc_equipment_script_step` and `clear_npc_wield_source` are deliberately read uncached.
- Ordered `BeginLower`/`CancelSwitch` operations keep the outgoing weapon's cancellation across wield→equip. Per-name incarnations keep remove-and-re-add freshness separate per weapon.
- The new draw stream is separate and seeded the same way as the brain's draws. It consumes no counter and loads older saves through a prefix-preserving deserializer.

## Self-check
Every finding quotes live text at HEAD e9f3cdbd3 and names the two layers that disagree.
- CV-01 traces compiler KVP handling, confirming empty values reach runtime, and compares the runtime blank-key precedents.
- CV-06 traces `enter_npc_life_state` → `clear_npc_death_latch` → `reset_npc_equipment_weapons` → AI `sync` rebuild, against the sweep latch in `health.rs`, and confirms no `death_handled` read precedes the reset.
- CV-02's unreachability follows from the validation order and the rule that a built-in entry has no `attachments`.
- None of these duplicate the resolved S01–S04 findings.
- No source, test or doc was edited, no Cargo or test was run, and no runtime evidence is claimed. The coordinator saves this report; I wrote no file.

Memory: none used; nothing new to save.
