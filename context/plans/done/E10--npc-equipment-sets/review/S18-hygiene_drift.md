# S18 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
approve_after_fixes. The slice is a clean twin-SDK and mount-shape proof set, plus mechanical `equipment: None`, `holstered: None` and `rest_exits` literal migrations. The two reaction-dispatch lines (`reaction_dispatch/mod.rs:411-412`, `primitive_dispatch.rs:46-52`) match the partition list (`sim/src/trigger_bindings/partition.rs:45-46`) and are exercised by sim's `npc_equipment_group_and_raw_tag_steps_are_host_only`. I found no 🔴 (nothing that would mislead an agent now into a wrong build). There are three 🟡 items (a vacuous assertion cluster, one gate comment that no longer covers what the gate does, and weapon-only diagnostic vocabulary pinned for items that can now be gear) and several 🟢 nits. Every drift item below was checked against the live on-disk text.

## Code findings

### 🟡 Should fix

S18-HD-01 — `crates/scripting-core/src/data_descriptors/tests/equipment_sdk.rs:287` — live text `assert!(js_entity(&body).unwrap_err().contains("at"));`
- Sequence: the test replaces the `at` value with `() => 1` or `NaN`, so the reader must reject a non-string or non-finite `wield.at`.
- Expected: a failure that names the `at` field path.
- Actual: `"at"` is a substring of almost any diagnostic (path, attachments, state, attack), so a rejection for an unrelated reason passes.
- The same cluster is weak elsewhere in the file:
  - `:219` (`assert!(js_json(&body).is_err());`) and `:221` (`assert!(lua_json(&lua).is_err());`) only check `is_err()`. Of the three layer variants (bare string, gear handle, `{kind: "defenseLayer", ..., typo: undefined}`), the third differs from a valid handle only by the hostile `typo` key, and nothing asserts the error mentions `typo`.
  - `:197` and `:199` use `.contains(field)` for the field names `name` and `kind`, which are generic substrings of any equipment diagnostic.
- Fix: assert the reader's actual path and key text, as `:229` and `:298` already do for `typo`. For `:287` assert `.at` or the exact diagnostic. For `:219`/`:221` assert `typo` or `layers[0].layer`.

### 🟢 Nits

S18-HD-05 — `equipment_sdk.rs:109-116` and `:123-126`
- The twin test is named "lower_named_bundles_gear_mounts_events_weights_and_layers". The source passes `wield: rifle`, but nothing asserts `entries[0].set.wield == Some("rifle")`. `assert_eq!(js, lua)` at `:107` also passes if both SDK builders drop `wield`. The raw-handle reader test asserts it (`tests/equipment.rs:70`), but not through the SDK.
- `:112` (`capacity, 40.0`) and `:114-116` (`[3.0, 0.0]`) are exact float equality. `testing_guide.md` §3 says to use an epsilon, though these are literal pass-throughs. The `holstered` assert at `:118` only checks `is_some()`.
- Fix: add the `wield` assertion, compare the capacity and weights with an epsilon, and assert the holstered map contents.

S18-HD-07 — `equipment_sdk.rs:252` (`let source=lua_spelling(&actor(...)).replace("VALUE",value);`) and `:308` (`let body=lua_spelling(...)...replace("VALUE","function() end");`)
- Both escaped rustfmt because of long raw strings (`cargo fmt --check` stays green).
- Fix: hoist the raw string to a `const` or `format!` binding.

S18-HD-08 — `crates/scripting-core/src/data_descriptors/tests/mounts.rs:263-339` versus `:599-640`
- The "both" case (`:269-278`) and the "neither" case (`:279-284`) in `body_muzzle_excludes_prop_maps_in_both_runtimes` are repeated by masks 5 and 0 of the new shape test. Only the exact message text differs.
- `testing_guide.md` §1 says to remove duplicates after moving any distinct assertions. The distinct assertions here are the pinned texts.
- Fix: optional. Keep the pinned texts in one place.

S18-HD-09 — `crates/scripting-core/src/reaction_dispatch/mod.rs:411-412` (`| "equipNpc"`, `| "wieldNpc"`)
- Existing mirror regressions at `reaction_dispatch/tests.rs:68-84` exist only for `updateNpcState`, `spawnFromSpawner` and `respawn`. The two new entries have none.
- No guard derives from `CONSEQUENTIAL_PRIMITIVES` (`partition.rs:17`), because scripting-core cannot see the sim crate, so the drift check is manual.
- Functional coverage exists (`group_command_tests.rs`, `trigger_bindings/tests.rs`).
- Fix: optionally add two one-line mirror asserts, as the precedent does.

## Comment drift

🟡 S18-HD-02 — `crates/scripting-core/src/reaction_dispatch/primitive_dispatch.rs:43-45`, live text:
```
// Connected clients compose the same descriptor graph for presentation
// work, but must not make authoritative per-owner state mutations or emit
// diagnostics for host-only gameplay events.
```
- The gate directly below (`:46-52`) now covers `"addSlot" | "equipNpc" | "wieldNpc"`. Two of three are NPC equipment steps, not per-owner state. They reach this path only as kindless raw-tag descriptors, because `kind: "npc"` ones go through `dispatch_group` at `:32-41`. `scripting.md` §12 "Group wire" (line 864) confirms that kindless tag-keyed descriptors stay valid.
- The adjacent doc on the flag, `crates/entities/src/ctx.rs:59-63`, also names only "owner-slot additions" and "every npc/player group command". It is now stale for the raw-tag path.
- This is weakened, not wrong: it misleads about why `owner_slot_writes_enabled` guards NPC steps.
- Fix: for example "…must not make authoritative state mutations: `addSlot` owner-slot writes, and `equipNpc` / `wieldNpc` NPC equipment (reached here only as kindless raw-tag steps; kinded steps are gated in `dispatch_group`)…". Add a matching clause to `ctx.rs:59-63`.

🟡 S18-HD-03 — `mounts.rs:164`, `:170`, `:176`, `:188` and `:301` pin weapon-only wording:
- `:164`: "repeats weapon `reference_rifle`; each weapon takes one entry"
- `:170`: "for weapon `reference_rifle` is empty"
- `:176`: "must be a non-empty weapon name"
- `:188`: "`item` must be a weapon name; `defineEntity` lowers a weapon descriptor to its canonical name"
- `:301`: "for weapon `arm_cannon` is empty"
- The live producers are `crates/entities/src/data_descriptors/types/mounts.rs:131`, `:138`, `:179` and `js/mesh_mounts.rs:104` / `lua/mesh_mounts.rs:127`, none of which this diff reworded.
- `item` is now "weapon canonical name or gear name" (brief, Boundary inventory, "mount item"). A gear entry with an empty map reports "for weapon `visor` is empty", and a duplicated gear item reports "repeats weapon".
- The sibling messages in the same diff were reworded (`holstered` added, "item entries"), so these were missed.
- Fix: say `item` / "weapon or gear item" in those producers and update the five pins. This is a diagnostic-text change, not a Decision or Acceptance change.

🟢 S18-HD-04 — `equipment_sdk.rs:1-2`, live text: "// Equipment SDK constructors through the real preludes and descriptor readers. / // Raw hostile fields must survive authoring sugar to the closed native schema."
- `development_guide.md` §5.2 wants the second line to name the governing context file. `mounts.rs:3`, `stance_handles.rs:4` and the sibling production file `sdk/lib/data_script/equipment.ts:2` do.
- Fix: add "See: context/lib/scripting.md §2 (Equipment set and gear declarations)" or §1 (Authoring API style).

🟢 S18-HD-06 — `mounts.rs:380`, live text: "// One held weapon is unambiguous without equipment; body weapons are independent." Above `npc_without_equipment_rejects_two_wieldable_weapons_in_both_runtimes`.
- It states the accepted case. Most of the body proves rejection, including the case that flipped from load to reject (same model on a shared socket, `:384`).
- Fix: "Without equipment, two weapons not built into the rig reject whatever their sockets or models; a `muzzleSocket` weapon never counts."

Adjacent drift outside S18 paths (not S18 findings; route to the owning slice):
- 🟡 `crates/scripting-core/src/data_descriptors/tests/equipment.rs:1`: "Raw handles deliberately exercise production converters before SDK task 8." The file is new in the baseline and this slice's `mod.rs` wires it. It names an ephemeral plan task number, and task 8 shipped (`equipment_sdk.rs` is the proof). Fix: "Raw handles exercise the shared converters directly; the SDK builders are proven in `equipment_sdk.rs`."
- 🟢 `sdk/lib/data_script/equipment.ts:15,17` and `equipment.luau:45` produce "pass a equipment handle"; `equipment_sdk.rs:187` pins the `equipment handle` substring (so the grammar fix is safe). Fix: "pass an equipment handle".
- Durable docs describe the pre-E10 NPC mount contract that the rewritten `mounts.rs` tests now contradict. These are not S18 findings, because plan.md §Verification and landing gates (line 225) defers the durable-context update to landing, and the "decided, not yet built" markers are expected until then.
  - `entity_model.md:69`: "An NPC mounts the entry of every weapon its attacks name… two attack weapons may share a socket only with one model (a load error otherwise)."
  - `resource_management.md:514`: "every weapon an NPC's attacks name."
  - `scripting.md:91,755,821,844`.
- Confirm the landing checklist rewrites the §2 "Weapon mounts" paragraph (`entity_model.md:69`) and the `resource_management.md` §7 sentence, not only the "Equipment sets" additions.

Checked and clean:
- All headers in scope point at existing contract docs.
- No TODO/FIXME or plan-ID pointers in the scoped files (grep across `equipment_sdk.rs`, `mounts.rs`, `tests/mod.rs`, `primitive_dispatch.rs`, `reaction_dispatch/mod.rs`, `group_resolution.rs`).
- `group_resolution.rs:18-19` ("`owner_slot_writes_enabled`, which also gates owner-slot writes") and `group_dispatch.rs:3-5` agree with the new gate.
- `mod.rs:380-383` ("Mirrors the trigger binder's closed fixed-tick command set") is true: both new names are in `partition.rs:45-46` and bound at `command_binding.rs:449`.
- The proof-map line anchors for this slice resolve (`equipment_sdk.rs` L90, L130, L149, L194; `mounts.rs` L382, L599).
- `ir/layer_validation.rs:312` sits inside `#[cfg(test)]` (line 229). The `equipment: None` and `rest_exits` / `holstered: None` additions are in struct literals only, with no comment changes.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| data_descriptors/tests/equipment_sdk.rs | +312/−0 | +0/−0 | 1–312 (complete) |
| data_descriptors/tests/mod.rs | +2/−0 | +0/−0 | 1–47 (complete) |
| data_descriptors/tests/mounts.rs | +208/−46 | +0/−0 | 1–745 (1–605 whole; 596–745 whole via full diff; whole baseline diff read) |
| group_resolution.rs | +1/−0 | +0/−0 | 1–130 plus diff |
| ir/attack_mode_inputs_tests.rs | +1/−0 | +0/−0 | diff plus lines 1–6 |
| ir/layer_validation.rs | +1/−0 | +0/−0 | diff plus lines 1–6, cfg(test) location |
| ir/pair_scope_tests.rs | +1/−0 | +0/−0 | diff plus lines 1–6 |
| life_state_remap/tests.rs | +1/−0 | +0/−0 | diff plus lines 1–6 |
| reaction_dispatch/mod.rs | +2/−0 | +0/−0 | 160–479 whole read; header and diff |
| reaction_dispatch/primitive_dispatch.rs | +5/−1 | +0/−0 | 1–237 (complete) |
| reaction_dispatch/tests.rs | +2/−0 | +0/−0 | diff, lines 55–104, 850–930 |
| staged_manifest/weapon_mount_manifest_tests.rs | +1/−0 | +0/−0 | diff, lines 1–6 and 40–75 |

Required context read:
- `context/lib/index.md` (all 216 lines), `development_guide.md` (all 454), `testing_guide.md` (all 272), `context_style_guide.md` (all 214).
- The E10 brief `index.md` (all 425), `research.md` (all 265), `plan.md` (1–625 of 626), `proof-map.md` (all 168).
- `scripting.md` lines 1–136 (§1, §2 including the equipment declarations) and 765–864 (§12 entity addressing, group wire, role check, equipment steps).
- `entity_model.md` lines 60–71, 114, 175 (weapon vocabulary, mounts, equipment sets, equipment selection).
- `resource_management.md` §7 (496–541).

Producers and consumers read outside scope:
- `crates/entities/src/data_descriptors/types/mounts.rs` 100–200.
- `crates/entities/src/data_descriptors/types/equipment.rs` 1–80.
- `crates/scripting-core/src/data_descriptors/js/mesh_mounts.rs` 85–125.
- `sdk/lib/data_script/equipment.ts` 1–25 and `equipment.luau` 1–60.
- `crates/scripting-core/src/reaction_dispatch/group_dispatch.rs` 1–80.
- `crates/sim/src/trigger_bindings/partition.rs` 1–80.
- `crates/sim/src/scripting/reactions/npc_equipment.rs` 1–60.
- sim `group_command_tests.rs` 985–1090 and `trigger_bindings/tests.rs` 2000–2075.
- `crates/entities/src/ctx.rs` 52–68.
- `crates/entities/src/data_descriptors/types/entity.rs:469` (message text only).

## Reading gaps
- Not read, because the scoped flow (test files plus a dispatch gate) does not cross them: `networking.md` (snapshot ordering and version gates), `entity_model.md` §4 and §7c beyond lines 60–71, 114 and 175, `scripting.md` §10–§11 and hot reload, and `resource_management.md` outside §7.
- `tests/equipment.rs` was only grepped (header and `wield` coverage), not read in full; it is outside S18's paths.
- Plan.md line 626 was not read (the file ends at 625 in the read).
- The ten one-line mechanical files were reviewed as diffs plus surrounding or header lines, not end to end. They contain no comment changes.

## What's done well
- `mounts.rs` keeps the twin-parity discipline: every shape case compares both runtimes' full error text and asserts the character name, and the shape test iterates all eight presence masks.
- The raw-path coverage asserts both the error path and, for hostile non-enumerable or symbol keys, that sugar does not launder them.
- `npc_without_equipment_rejects_two_wieldable_weapons_in_both_runtimes` replaces the old shared-socket test while keeping the behaviour-reversal case (same model on a shared socket now rejects) visible.
- Sim's `npc_equipment_group_and_raw_tag_steps_are_host_only` covers the raw-tag branch of the gate that is easiest to miss.

## Self-check
- Every drift finding quotes the live on-disk text and was read after the baseline commit, not inferred from the diff.
- HD-01 through HD-09 are source-grounded; severities follow the 🔴/🟡/🟢 rubric. I did not claim anything about runtime behaviour, so no error text was assumed beyond what the producer source shows.
- No tests, Cargo or builds were executed. I wrote no files, so the coordinator needs to save this report verbatim.
- Proposed fixes touch no Decision or Acceptance row.
