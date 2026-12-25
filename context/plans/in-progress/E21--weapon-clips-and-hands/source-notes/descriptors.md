# D — script descriptors, parsers, SDK, hot reload, preload, docs (read at today's HEAD; nothing built or run)

Abbrev: SC=crates/scripting-core/src, DD=SC/data_descriptors, FD=crates/foundation/src/data_descriptors, EN=crates/entities/src, PR=crates/postretro/src, SIM=crates/sim/src.

## 1. Verdict table

| Claim (source; D=Decision, P=Path/research) | Verdict | Evidence / current fact |
|---|---|---|
| "clips is presentation: each peer resolves it by weapon archetype, never enters tuning payload" (D) | HOLDS (feasible) | combat-model/src/carried_loadout.rs:235-296 `weapon_descriptor()` literal sets `credit_source/viewmodel/sounds/placement/viewmodel_motion/glow: None`; WeaponComponent stores no viewmodel; PR/viewmodel/asset.rs:132-144 and PR/viewmodel/motion/layer.rs:142-160 already resolve by archetype. |
| "`weapon_descriptor()` builds a literal … resolve by archetype" (P) | HOLDS | same |
| "Clips sit outside the co-op compatibility digest" (D, Not doing) | HOLDS | PR/mod_digest.rs:25-78: factions + trigger events/pools/crossings only; descriptors excluded (MOD_DIGEST_EPOCH=4 :31). Convention: add a "Named skip" doc paragraph (:39-71). |
| Versions "SNAPSHOT_VERSION (30) WIRE_VERSION (48) … tuning epoch [20]" (P/Wire, research Wire) | **STALE** | net/src/wire.rs:425 SNAPSHOT_VERSION=32; net/src/handshake.rs:85 WIRE_VERSION=51; combat-model/src/carried_loadout.rs:133 TUNING_PAYLOAD_EPOCH=22. "No tuning epoch change" still holds for this work. |
| "`PendingLower`… / NPC lower exception" etc. | n/a | other area |
| "Shape errors fail load in both parsers, named by descriptor and key path" (D) | HOLDS as feasible; not automatic | See seam §3.1: serde errors carry no key path; unknown keys under `components` are silently ignored. |
| "`arms` on a descriptor that is not a player's" (D) | HOLDS | player = `movement.is_some()` (DD/allegiance.rs:78-90; DD/js/entity.rs faction check; EN/data_descriptors/types/entity.rs:~470 weaponSpeed rule uses `movement`/`behavior`). |
| "The stat-driven brief's test for a player descriptor serves `arms`" (P) | **STALE (misframed)** | What landed is a *wielder* test, not a player test: `weapon_speed.is_some() && movement.is_none() && behavior.is_none()` in `EntityTypeDescriptor::validate_across_components` (EN/.../types/entity.rs, fn ~l.466). `arms` needs `movement.is_none()` alone; same function is the seam. |
| "`arms.placement` reuses the value type but not `resolve_weapon_placement`, whose defaults are not zero" (P) | HOLDS | FD/types/combat.rs:325-440; `resolve_weapon_placement` None → LEGACY_WEAPON_PLACEMENT (0.32,-0.28,0.62); `WeaponPlacementDescriptor::default()` is zero. |
| `defineWeaponPlacement({positionFromCenter:{up}})` type-checks/loads (D surface) | HOLDS | all fields optional/serde default; sdk/lib/data_script.ts:505-510, data_script.luau:852 (identity). |
| `defineReaction("magSeated", rumble(0.3,60))` with `rumble` from "postretro/ui"; Luau `UI.rumble` (D surface) | HOLDS | d.ts:3229 name+body overload, d.ts:4347 `rumble` inside `declare module "postretro/ui"` (:4029); d.luau:4854; sdk/lib/ui/reactions.ts:249, reactions.luau:241; script-compiler/src/lib.rs:473 strips the specifier; SC/typedef/luau.rs:265 `require("postretro/ui")`. |
| TS example type-checks in shape (D surface) | HOLDS after additions | `defineEntity<T>(T & EntityTypeDescriptor)` (d.ts:3705) infers excess keys into T, so missing `clips`/`arms` types would NOT error; they must still be added. `defineMod({reactions,entities})` ok (real mod needs name/id/version). `movement` must be present on `player` or the new rule refuses `arms` (example's placeholder comment). |
| `mesh.animations` state = clip/loop/crossfadeMs/…; omitted crossfade = DEFAULT_CROSSFADE_MS; defaultState (research; D surface) | HOLDS (+`glow` field) | EN/components/animation/state.rs:41; DD/js/entity.rs `raw_animation_state_from_js`, DD/lua/entity.rs:~495; MeshDescriptor::build EN/.../types/entity.rs:~180-360. Unknown *mesh* keys refused (EN/.../types/mounts.rs:14,90 `MESH_DESCRIPTOR_KEYS`); unknown animation-*state* keys silently ignored. |
| "No runtime path…", player.ts declares only idle/walk/run/crouch/jump on exo_red shadowOnly (research Content) | HOLDS | content/dev/scripts/player.ts mesh block (walk/run/crouch + `_backward` variants, jump_up/loop/down; `mounts`; `defaultState: "idle"`). No rifle_* states. No Luau mirror of player.ts in content/dev. |
| equipment-surface.ts plays `reloading` as `draw_rifle` in `wield` `at:"swap"` | HOLDS | content/dev/scripts/equipment-surface.ts `equipment_surface_grunt` (limitator rig); placed by content/dev/maps/npc-equipment-test.map. Mirror equipment-surface.luau; SC/runtime/equipment_surface_tests.rs loads both. |
| Dev fixture: NPC with swap-timed wield AND weaponSpeed.switch≠1 | **does not exist yet** | `grep weaponSpeed content/dev` = none. Must author (TS + .luau mirror). |
| reference-rifle.ts sets reloadStart/reloadComplete (research) | HOLDS | reloadStart `weapons/rifle_mag_out`, reloadComplete `weapons/rifle_bolt_release`; `viewmodel` still `…/rifle/model.gltf`; `muzzleOffset [0,0.3,-0.9]`; `glow.byHeat`. Shotgun perShell (reloadStart/Shell/Complete), pistol rigid — as research says. |
| Art: view.gltf / arms.gltf content, sounds (D First art; research §Art) | HOLDS (read glTF JSON; not loaded) | view.gltf: 1 skin 7 joints; clips idle 3s, fire .1s, reload 1.5s, draw .3s; no putAway; reload events mag_out .3, release_l .567–.9, mag_in 1.1; sockets grip_r, grip_l, muzzle. arms.gltf: 49 joints, clip `hold` 1s; palm_l/r; poseMask armL/R, handL/R; textures BODY/EXO_diffuse. content/dev/sounds/weapons/rifle_mag_{out,in}.ogg + CREDITS.txt. |
| "Regenerate with tools/build_dev_viewmodels.py as tools/README.md describes" | HOLDS | tools/README.md:124-139, :337. |
| "`weapon_presentation_models` and the player-model preload list must gain the arms model; no runtime loading" (P) | HOLDS | SIM/scripting/builtins/data_archetype.rs:321 `weapon_presentation_models`; :276 `movement_descriptor_mesh_models` → :287 `descriptor_mesh_models` (returns early without `mesh`). |
| "`visual_deferral.rs` lists the fields a hot reload defers; `arms.model` joins them" (P) | HOLDS | SC/runtime/visual_deferral.rs:11-150: defers whole `mesh`, projectile presentation assets, `weapon.viewmodel`; removed presentation-bearing descriptors retained (:96-125). |
| "A changed entry re-resolves at once; added/edited body state waits for next level load" (D hot reload) | HOLDS | registry receives `next_descriptors` with old mesh restored (visual_deferral.rs:23-33; staged_commit.rs:~305), so resolving body entries against registry = live states. |
| "`fireKick` … sets `fireKick: false`" (D) | HOLDS | it is `weapon.viewmodelMotion.fireKick: false` (DD/viewmodel_motion_block.rs: group `false` → Off). |
| "view `emits` … bounded as an activation's `emits`" (D surface) | HOLDS w/ nuance | FD/types/activation.rs:168-187: trim non-empty, ≤MAX_DESCRIPTOR_CUE_NAME_BYTES=256 (FD/validate/foundation.rs:217), AND ≠ built-in address ("activate"/"impact"); third rule has no clip analogue. |
| sound key bounds (D) | HOLDS | `validate_sound_key` FD/validate/foundation.rs:219: non-empty, ≤256 bytes, portable relative path. |
| "events may carry end" parse (research) | other area | |
| `viewmodel` semantics | — | Option<String>; omitted/nil/null = none; "" refused; non-string refused (DD/js/weapon.rs:65-78, DD/lua/weapon.rs:55-70, FD/types/combat/weapon_validation.rs:134-140). |

## 2. False or shaky Decision premises
None found in my area. Two soft points (not blockers):
- "view `events.<name>.emits` … bounded as an activation's `emits`": activation also forbids the alias equal to the built-in `activate`/`impact` (activation.rs:172-181); a clip mark has no built-in address, so only non-empty + 256 bytes transfers. Builder should state which.
- Hot reload of `arms`: Decisions cover changed `placement`/`model`, not *adding* or *removing* `arms`. Adding needs a model that was never preloaded, so it must defer like a `model` change (no runtime loading); removal is unspecified.
Side effect to know (consistent with Decisions): once dev `view.reload` has sounding marks, reference_rifle's `reloadComplete` `rifle_bolt_release` goes silent in view (marks are mag_out/mag_in only).

## 3. Seam map

### 3.1 Parsing (both VMs)
- Entry: `entity_descriptor_from_js` DD/js/entity.rs (≈l.25-330) and `entity_descriptor_from_lua` DD/lua/entity.rs:19-330. Components read by name only: unknown `components.*` keys ignored. Add `arms` block in both; `EntityTypeDescriptor` literal at end of each.
- Cross-component: `EntityTypeDescriptor::validate_across_components` EN/data_descriptors/types/entity.rs (both readers call it). Put "arms needs movement" here or in the reader; message like `descriptor_label()` + key path.
- Weapon: `weapon_descriptor_from_js` DD/js/weapon.rs:7-52; `weapon_descriptor_from_lua` DD/lua/weapon.rs:7-44. Pattern for nested strict block = `viewmodelMotion`: read raw → `RawValue` (DD/js/strict_block.rs `own_field_from_js(parent,key,depth,inherited)`, DD/lua/strict_block.rs `own_field_from_lua`), `weapon.remove(KEY)` from json before serde, assign `descriptor.clips` before `.validate()`. Validator: DD/strict_block.rs `Fields::open(value,path,unknown,allowed)` + `take/number/path_of`; see DD/viewmodel_motion_block.rs:54-95 `open()` for the "`path.key` is not a X; expected …" style. There is NO `Fields` helper for strings/required text/maps of names (`events`) — add one. `Fields::open` requires a fixed `allowed` list, so the free-keyed `events` map must be walked from `RawBlock.fields`. Depth for `clips.view.reload.events.mag_in` = 5 blocks.
- WeaponDescriptor: FD/types/combat.rs:443-560, `#[serde(rename_all="camelCase", deny_unknown_fields)]`. A serde-only `clips` would report "`components.weapon` invalid: unknown field …" with no key path → violates the Decision; use the strict block.
- "clips.view without viewmodel" → `WeaponDescriptor::validate` FD/types/combat/weapon_validation.rs (≈l.60-200), where viewmodel/sounds are validated.
- Error naming: `in_descriptor(canonical_name, err)` DD/weapon_speed.rs:60-70 prefixes only `InvalidShape` with a name (not `MissingField`); apply it to `arms` errors too; raise InvalidShape for missing required clip/state.
- Parity rules: null/undefined/nil = absent (strict_block RawValue never records them); Luau empty table = Block, JS `[]` = List (`empty_list_as_block`); inherited keys refused (`refuse_inherited`); unknown key reported smallest-first in both VMs. Non-finite numbers already rejected by the bridge (SC/conv.rs:160, :252).
- `arms.placement`: `WeaponPlacementDescriptor::validate` hardcodes `components.weapon.placement.*` paths (FD/types/combat.rs:~395) — wrong key path for arms; `PlacementOffset/Rotation` lack deny_unknown_fields, so `arms.placement.positionFromCentre` is silently accepted if deserialized by serde. If "unknown key refused" covers placement inside arms, parse strictly.
- Test style: DD/tests/ (mounts.rs: JS+Luau twin cases with exact messages); DD/tests/movement_vault.rs; reload rejection: SC/runtime/viewmodel_motion_reload_tests.rs; surface parity: SC/staged_manifest/weapon_mount_manifest_tests.rs:86-215, PR/startup/viewmodel_motion_surface_tests.rs:111,162.

### 3.2 Tuning payload guards
- A `clips` leak requires adding a field to `WieldableTuningPayload` (carried_loadout.rs:141): then exhaustive `same_tuning` destructure (:~330) and golden `payload_json_matches_committed_fixture` (netcode/src/tuning_payload.rs:~1085, fixture tests/fixtures/tuning_payload.expected.json) fire. Precedent presentation-never-rides test: netcode/src/tuning_payload/tests/glow.rs. Nothing automatically asserts "no clips"; write the test.
- `apply_net_wieldable_tuning` SIM/scripting/builtins/net_descriptor.rs:586-694 rebuilds the component from `weapon_descriptor()` — local presentation is re-grafted there field by field; clips need nothing if resolved by archetype.

### 3.3 Archetype → descriptor
`find_descriptor(&[EntityTypeDescriptor], name)` SIM/scripting/builtins/data_archetype.rs:256-264; local: `DescriptorProvenance.canonical_name` (PR/viewmodel/asset.rs:125-130); client fallback: `replication.local_active_weapon_archetype()` (asset.rs:40-50); remote mounts netcode/src/weapon_mounts.rs:55; netcode/src/remote_materialize.rs:329.

### 3.4 Hot reload
- SC/runtime/staged_commit.rs:~300-400: deferral → preflight → refresh_plan (SC/refresh_plan/combat.rs:89,110 `refresh_from_descriptor` onto live WeaponComponents) → registry swap. Clips read from DataRegistry per frame re-resolve with no refresh_plan change.
- visual_deferral.rs: add `arms.model` (keep old, placement passes), handle added/removed arms, and add `arms` to the removed-descriptor retention test (:108-112). `viewmodel` deferred → new clip names resolve against OLD viewmodel. Callers: staged_commit.rs:310; tests core.rs:1535-1675, weapon_mount_reload_tests.rs, glow_reload_tests.rs.
- Engine-side post-commit hook: PR/startup/staged_manifest_lifecycle.rs:148-216 `rebuild_reactions_after_staged_commit`, ending in `Session::refresh_descriptor_sounds` (PR/session/mod.rs:517-529; also runs at level install). Put reload-time asset warnings beside it.

### 3.5 Sound-key warnings
`warn_unknown_sound_keys` PR/sound_events/descriptors.rs:254-400 enumerates each descriptor field by hand: add `clips.view.*.events.*.sound` and `clips.body.*`. Test `unknown_sound_keys_warn_once…` (:1287). `DescriptorSoundTable::build` same file. Activation `emits` dispatch for reference: PR/frame_loop/named_drains.rs:55-150, sound_events/descriptors.rs:420-436.

### 3.6 Preload / level install / asset warnings
- Order: `read_descriptors` (PR/startup/lifecycle_world_archetypes.rs:17-62) → `reset_model_tables` (lifecycle_world_models.rs:7-16; clears `hit_zone_store` incl. warn set, then `check_weapon_mount_tables`, BEFORE models load) → `install_sweep_models` (:22-78) → `bind_models` (:81-99: `check_npc_mount_models`, `resolve_mesh_entity_bindings`). Clip/skin/socket/state-clip asset checks MUST live in/after `bind_models`, not beside check_weapon_mount_tables.
- Arms preload: add `descriptor.arms.model` inside `weapon_presentation_models` (iterates all descriptors) — PR/level_load/model_prediction.rs:138 already unions it, so async prediction stays in step (test data_archetype.rs:2906-2960).
- Once-per-level warn: `HitZoneStore::mark_attachment_resolution_warning(key)` (SIM/scripting_systems/hit_zones.rs:407-420, feature `test-support` widens visibility). Exact precedent for "loadout at load, else first wield, once per character+weapon": SIM/scripting_systems/weapon_mounts.rs:11-20, :138-216, first-wield call netcode/src/weapon_mounts.rs:118; SIM/scripting/builtins/npc_mounts.rs:238-260. "loadout" there = descriptor `inventory.loadout`, not the seat's carried loadout (those warn at first wield).
- On reload the warn set is not cleared, so include clip/state/event names in keys or a newly broken name stays quiet.

### 3.7 SDK / types / docs
- d.ts/d.luau are generated: `cargo run -p postretro-sim --bin gen-script-types` (context/lib/scripting.md:334-341). Drift gate SIM/scripting/typedef/tests/committed.rs `committed_sdk_types_match_current_registry`.
- Register types in SIM/scripting/primitives/mod.rs (`register_shared_types`; WeaponDescriptor :538-585, placement :468-472) and `EntityTypeComponents.arms` in primitives/entity_types.rs:19-40. Add new type names to the two `map_type_name` matches in SC/typedef/common.rs (≈:150-290 TS, :390-520 Luau); the fallback only warns and emits as-is.
- sdk/lib needs no new export/prelude entry (surface uses existing functions). defineEntity (sdk/lib/data_script.ts:391) passes unknown keys through.
- sdk/type-tests/*.ts (tsconfig.json paths map all modules to types/postretro.d.ts): add a weapon-clips file with `@ts-expect-error` rows (cf. viewmodel-motion.ts). No Rust/xtask runner found — `tsc --noEmit` by hand.
- docs: scripting-reference.md `## components.weapon` table (~:1383-1434), entity component table (:205-220), switching-time text mentions NPC swap (:2048-2063, update for NPC switch speed); character-animation.md (asset contract; its `--event` section documents point events only, :40-75); weapon-mounts.md:168 "keeps only its first-person viewmodel"; docs/changelog.md `## Unreleased` line required (build_pipeline.md:1445; brief's Docs decision omits it). Gates: docs name no `content/dev` path and no `cargo run -p xtask` (build_pipeline.md:1437); xtask surface_gates.rs:135 (retired addressing), stance_gates.rs:355 scan docs; `cargo run -p xtask -- sdk-check` for the bundle.
- context/lib markers to drop: entity_model.md:71 (Weapon clips) and :76 (arms).

## Traps
1. Struct-literal blast radius: adding a field to EntityTypeDescriptor (~99 `EntityTypeDescriptor {` lines) and WeaponDescriptor (~55-60 `viewmodel_motion:` sites) breaks many test fixtures across crates, incl. carried_loadout.rs `weapon_descriptor()` (`clips: None`) and mod_digest.rs tests.
2. Unknown `components.*` keys and unknown animation-state keys are silently ignored; "refuse" must be built per block.
3. Serde errors give no key path; placement validate() hardcodes the weapon path.
4. Asset checks before the model sweep see no models (3.6).
5. `descriptor_mesh_models` returns early with no `mesh`; don't hang arms preload there.
6. Changing reference-rifle viewmodel to view.gltf: PR/level_load/weapon_mount_content_tests.rs:62-145,259-290 reads viewmodel folder (same folder → ok); muzzleOffset was authored from model.gltf's muzzle — re-check against view.gltf's `muzzle` (UNVERIFIED). Dev content is loaded by many harness tests (host_activations/conditioned_tests/*, model_glow/dev_content_tests.rs).

## 4. Unknowns (UNVERIFIED)
- view.gltf muzzle position vs authored muzzleOffset; emissive/normal sibling maps picking up for view.gltf/arms.gltf; model loader acceptance of the two files (not run).
- Whether a descriptor may carry both `movement` and `behavior` (not checked).
- Whether `tsc` on the example passes (not run); whether dist needs baked model textures for the new files.
- How reaction dispatch for a clip `emits` restricts primitives (not my area).
