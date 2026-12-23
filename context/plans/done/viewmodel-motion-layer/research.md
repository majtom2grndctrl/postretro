# viewmodel-motion-layer: research

Verified facts, derivation and pinned orderings behind `index.md`. Read at d5567dead.

## Verified facts

By symbol, at d5567dead.

- Landing is not a movement edge. `TimedMovementEdge` wraps `MovementStateEdge { from, to }`, state changes only; landing is `MovementEvents.landed`, a separate flag that no camera impulse reads. It reaches the frame as a `"landed"` entry in `pending_movement_events` (`append_movement_emissions`), which the landing sound reads: forward prediction only on a client, none on reconcile replay, and no fall speed. The landing kick reads that emission.
- Only the two E10 NPC equipment weapons author `lowerMs`/`raiseMs` (350/180, content/dev/scripts/equipment-surface.ts and .luau); no player-loadout weapon does. NPCs switch on the same timers (`crates/ai/src/weapon_controller/switching.rs`), so a changed default reaches NPC switches too. `WeaponDescriptor.lower_ms/raise_ms` (foundation combat.rs) are `#[serde(default)] u32`. Both parser twins deserialize the whole weapon with serde (`weapon_descriptor_from_js`, `weapon_descriptor_from_lua`), so a serde default fn covers both. The host-resolved value reaches clients through `WieldableTuningPayload` (combat-model carried_loadout.rs), whose `weapon_descriptor()` is a struct literal.
- Switch flow: `run_local_weapon_command_inner` (sim weapon_stage/commands/local.rs). BeginLower targets the active weapon. On `machine.lowered`, `finish_lowering`, `begin_wieldable_raise(incoming)` (weapon_stage/switching.rs) and `active_slot = target` happen in one tick; `begin_wieldable_raise` clamps the incoming cooldown to >= raise_ms. (Raising, BeginLower) restarts the full lower. A third-slot press only retargets `switch_target`. `wieldable_switch_request` admits nothing for the weapon in hand or the current target. With lower_ms 0 everything finishes in the select tick. A raise with raise_ms 0 has total 0 for one tick.
- `refuse_local_switch` / `normalize_inventory_liveness` (commands.rs) snap Lowering/Raising to Idle. A client refusal can move the active slot back.
- Spawn, respawn, level change, loadout restore, pickup auto-switch and `release_wieldable` (wieldable_inventory.rs) change the active weapon with no Raising; releasing the active weapon mid-switch makes the live switch target active at once, also with no raise. `begin_raising` is reached only through `begin_wieldable_raise`, which local.rs calls for players and the NPC weapon controller for NPCs.
- Connected client: `materialize_net_local_wieldable_inventory_from_tuning` builds real WeaponComponents. The chain `simulate_client_wieldable_tick` → `run_client_weapon_equip` → `tick_weapon_equip_only` advances lower/raise locally. The switch is predicted, then `client_declare_switch` (defined in main.rs, called from frame_loop/mod.rs) sends it with its client tick (added at WIRE_VERSION 26; on the Input lane since 33; now 48). The "intentionally has no weapon entity" comments on `collect_viewmodel` and `viewmodel_asset_for_archetype` are stale except during the archetype-fallback window before the inventory exists.
- `local_viewmodel_asset` (main.rs) returns the active weapon EntityId where `collect_viewmodel` is called (frame_loop/mod.rs), so its WeaponComponent is readable. The archetype fallback has none, and a weapon with no `viewmodel` returns `None` although its entity exists.
- Timers are tick-rate only (`advance_timer`, reload.rs). No previous-tick copy is kept.
- `viewFeel.slide` and `viewFeel.vault` are retired; `viewFeel.pose` rows replace them (view_feel/pose.rs, composed in frame_eye.rs). The vault row lives in view_feel/pose/vault_row.rs. `VaultViewInput::presented(elapsed_ms, duration_ms, tick_s, alpha, landing)` still presents progress `(1 − alpha)` of a tick behind. `vault_row::advance` computes the timing alone — join ramp, rewind (>5% drop), release from the last presented weight over the climb's time × `easeOut` (≥ 0.1 s), zero-length-frame hold — and returns `VaultWeights { live, release, hold }` before any values are known. `present` then takes the max weight and blends the release's and the live value sets by weight; `vault_row::eye_drop` reads the same `VaultWeights` and blends the release's eye drop early, and `pose::evaluate` calls it before `present`. Besides timing, `advance` snapshots `release_values` on a release and, on a join, takes the ledge-focus reference and zeroes `focus_deg`. The default shares are `VaultPoseRow::DEFAULT_EASE_IN`/`DEFAULT_EASE_OUT` (0.15/0.2, foundation view_pose.rs), the parser defaults for a row that omits them. `pose::evaluate` resets the row's state when `pose.vault` is absent.
- The slide row is rate-based (`advance_rate_row`: exponential ease at `enterRate`/`exitRate` toward the state's current/not-current target), a second timing precedent beside the progress-weighted vault row.
- movement.md §1 (Composition): pose pitch and roll turn the render camera only and never reach the viewmodel. The summed pose eye drop is on the eye offset, so it moves the render eye, the audio listener and the viewmodel together.
- networking.md §tuning: view feel and movement/weapon sound keys are stripped from the tuning payload, so player view-feel settings survive a join and owners keep local sounds. Placement rides the payload only because fire authority consumes it.
- `vault_blocks_fire` (sim weapon/pawn_gate.rs) gates fire without entering Lowering. `allowFire: true` never closes it. `vault_spares_activation` keeps an opted-out charge charging through the gate.
- Frame inputs at eye assembly (`ViewFeelDriver`, `FrameEyeInputs`, frame_eye.rs): velocity, grounded, movement state, vault, `TimedMovementEdge`s, presented aim, frame_dt and scale. On a connected client, edges come from forward prediction only, and reconcile replay emits none.
- No per-frame look delta reaches the viewmodel. `look.yaw_delta/pitch_delta` live only in the gameplay-snapshot block. `presented_aim_pose` yaw includes mover carry yaw.
- Local fire signal: `"activate"` entries in `pending_weapon_script_events` (frame_loop/mod.rs) are filled before `collect_viewmodel`, and the fire sound already reads them. On a host they include every pawn's shots, so filter to the local pawn. On a client, `run_client_fire_path_post_loop` (an `App` method in client_weapon/mod.rs) first pushes a `"mode_select"` entry per attack-mode selection, then one `"activate"` per predicted shot (`ClientPullPresentation::Fire` only).
- No recoil or kick exists anywhere (bloom is accuracy only). `movement--view-feel` (done) scoped weapon sway out.
- Placement rides `WieldableTuningPayload.placement` and feeds the fire origin and muzzle. The fire origin is "steady placement, no view-feel" (networking.md §Weapon placement is content). `TUNING_PAYLOAD_EPOCH` = 20 at d5567dead.
- `defineWeaponPlacement` is a pure builder shared by weapon `placement` and manifest `defaultWeaponPlacement`. `resolve_weapon_placement(mod_default, character, weapon, instance)` (foundation combat.rs) resolves whole values: instance > weapon > character > mod default > `LEGACY_WEAPON_PLACEMENT`. Character and instance are reserved parameters; v1 passes neither.
- `local_viewmodel_asset` (main.rs) resolves the viewmodel model from local descriptor content by the weapon's archetype ("Model selection remains local descriptor content"); only placement is swapped for host tuning on a connected client. A local profile resolves the same way. On a connected client the WeaponComponent comes from `WieldableTuningPayload::weapon_descriptor()`, a struct literal that would leave a new profile field `None` (as it already does `placement`), so the layer must never read the profile from the client's weapon entity.
- View feel is opt-in: `pose::evaluate` and the other evaluators output nothing when their block is absent, and the dev content turns bob, tilt and the rest on in content/dev/scripts/player.ts.
- docs/: weapon descriptors are documented in docs/scripting-reference.md §`components.weapon`. `placement` and `defaultWeaponPlacement` are undocumented. `lowerMs`/`raiseMs` appear only in the NPC equipment `wield` section, not in the §`components.weapon` field table; `primitives/mod.rs` documents both as "defaults to 0". The draft `scripting-reference-weapon-docs` still claims docs/ has zero weapon coverage, which is stale.
- The SDK already uses `motion` for UI and presentation tweens (`motion: { rise, easing }`) and `MotionVerb` for AI brain motion, and the draft `movement--vault-entry-feel` Phase 1 exports a `motion` namespace of movement refs from "postretro". `viewmodelMotion` appears nowhere.
- `presented_view_feel_scale` (options/resolved.rs) is 0 under reduce motion. player_options.md §5 enumerates the effects it covers. Viewmodel placement is never scaled today. `redraw` (frame_loop/mod.rs) holds the scale as a local passed to `FrameEyeInputs.view_feel_scale`, still in scope at the `collect_viewmodel` call; `FrameEye` does not carry it.
- Weapon signals on a connected client, for the local weapon. `WieldableState` (`Idle`, `Charging`, `Executing`, `Reloading`, `ShellLoading`, `Lowering`, `Raising`): Lowering/Raising and Charging/Executing are predicted; Reloading/ShellLoading are not. Reload progress (0..1) and the active flag arrive in `ReplicatedWeaponProjection` (`reload_progress`, `reload_active`) about one round trip late; no time remaining is replicated. Charge is predicted (`ActivationCursor.charge`). Heat arrives from the host (`heat`, `overheat_at`, `overheated`). Shots are predicted (`last_activation_tick`, the `"activate"` entries). `App::observe_client_weapon_edges` derives reload edges for sounds from a same-slot `ReloadReading::from_projection`. On a host every value is local.
- Attack-mode selection (`apply_attack_mode_selection`, `mode_switch_hold_until`) changes no `WieldableState` and has no presentation hook beyond `"mode_select"`. Life-state `Capability` gates (`Fire`, `SwitchWeapon`, `Reload`, `Look`) never lower or raise the weapon; `Look` drops rotation in `apply_look`. A switch in flight when the player goes down keeps running.
- Drafts touched: `movement--state-view-pose` is done (plans/done/). It kept the vault row progress-weighted, and nothing in it points at a weapon-lowering draft any more. `movement--vault` (done) still says on-screen lowering "is its own draft, which vault reuses once it lands": this item. `player-descriptor-composition` reserves a per-weapon `viewFeel` overlay that changes camera feel while wielded. `movement--vault-entry-feel` (draft) Phase 2 changes the vault row's evaluated values and overlap, the same code the helper extraction moves.
- `view_feel_driver` (frame_eye.rs) returns `None` when the pawn authors no `viewFeel`, and the presented vault (`presented_vault`) is built only inside it. The layer must lower on a vault and on a switch for a pawn with no `viewFeel`, so it cannot take its inputs from `ViewFeelDriver`.
- `WeaponDescriptor` is `deny_unknown_fields`. `WieldableTuningPayload` is a separate struct with its own field list, so a new descriptor field stays off the wire unless someone adds it there. Nothing has to strip it.
- The equip timers are `WeaponComponent.state_remaining_ms` and `state_total_ms`, set whole by `begin_lowering` and `begin_raising`. Progress is `1 − remaining / total`; a total of 0 has no progress.
- A closed vault gate does not always cancel the weapon: `vault_spares_activation` lets a charge with `charge.interruptedBy.vault: false` keep charging, its release held for the exit. The weapon lowers anyway (owner, 2026-12-20).
- NPC switches end a lower on the timer or on a clip `swap` event, whichever the activity gives (docs/scripting-reference.md, the NPC `wield` section). The new default changes only timer-ended lowers and every raise.
- `ReplicatedWeaponProjection` also carries `cell` and `cell_capacity`. No Epic 21 consumer reads them yet.
- Files the work touches that are past 800 lines: main.rs (12.7k), frame_loop/mod.rs (3.1k), mesh_render.rs (2.9k), foundation combat.rs (1.5k), view_feel.rs (1.2k with tests).

## Presented switch progress

The equip timers keep no previous-tick copy. The vault row already solves this without one: `VaultViewInput::presented` shows the clock `(1 − alpha)` of a tick behind the latest tick. The same rule gives a presented switch progress:

```
presented_elapsed = (total − remaining + sub_ms) − (1 − alpha) × tick_ms
progress = clamp(presented_elapsed / total, 0, 1)     // total > 0
```

`sub_ms` is the timer's `state_elapsed_sub_ms`, the fraction of a millisecond already elapsed. Leaving it out runs progress backwards between ticks at 240 Hz.

A raise that runs out zeroes its totals, as a snap to Idle does, so the state alone cannot tell them apart (P1).

On the repoint tick the incoming raise has elapsed 0, so its presented elapsed is negative and clamps to 0: the weapon holds fully lowered for the rest of that tick's share. That is the frame the model swaps on.

A lower that finishes and repoints inside one tick (`lowerMs` 0, or a remaining time under one tick) never shows a `Lowering` state to a frame. The layer then sees `Raising` on a new weapon and starts it at weight 1: the model changes on that frame, so no jump shows. A raise of 0 has a total of 0 for one tick and presents 0. With both durations 0 the swap is instant, as today.

## Lowered weight lifecycle

Every source draws the active weapon at the presented weight × that weapon's own `lowered`, so only the weight needs continuity, and only while one weapon stays in hand. A weapon with `lowered: false` draws at rest while the weight runs on.

| Event | Weight |
|---|---|
| Lower starts at presented weight w0, 0 from rest | `w0 + (1 − w0) × smoothstep(progress)` |
| Repoint (lower done, raise begins) | 1, then `1 − smoothstep(progress)`; 0 where `raiseMs` is 0 |
| Third-slot retarget during a lower | unchanged |
| Raise runs out | 0, with no release |
| Refusal, or a snap to Idle | release from the last presented weight over 0.1 s |
| Drop mid-switch or pickup auto-switch changes the active weapon | any weight left releases the same way |
| Vault with fire blocked | envelope over presented vault progress |
| Switch and vault overlap | the larger weight |
| Level install, pawn change | cleared to 0, no release |
| Respawn | unchanged; the pawn and its running switch carry on |
| Hot reload or a host tuning install mid-transition | unchanged; the running timer keeps its duration, and a changed profile shows from the next frame |

The vault envelope is the pose row's (`vault_row::envelope`) with the weapon's own shares. Each ramp's share is raised so the ramp lasts at least 0.1 s of climb time, then capped at half the climb. The pose row instead lets a share of 0 snap up and leaves a share of 0 on the way down to the post-vault release; the weapon cannot, because the fire gate opens at the path's end and the weapon must be up by then.

## Channel model

Each pose-like group is a delta from the resolved placement at full strength, plus its timing. Today `viewmodel_camera_space_transform` adds bob to the placement offset unrotated and turns the model about its own origin (`sway_rotation * placement_rotation`). Pose-like deltas act the same way: positions add in camera axes, rotations compose outside the placement rotation about the weapon's origin. Adding a delta to placement's own rotation fields would tilt it with the weapon.

| Channel | Signal | Model | State kept |
|---|---|---|---|
| Lower/raise | weapon state, equip progress, vault | weight × `lowered` | the helper's |
| Look lag | player look turn this frame | the weapon trails the turn: an angular offset that the turn pushes back and `settleRate` pulls to 0, capped per axis | offset per axis |
| Fire kick | local shot count this frame | one critically damped spring; each shot adds the group's delta as an impulse | spring |
| Landing kick | local landing this frame | as fire kick, its own spring | spring |
| Reload dip | reload active and progress | envelope over each reload cycle's progress × the group's delta, through the helper's join, rewind and release rules | the helper's |
| Idle drift | weapon state is Idle | a slow two-axis oscillation scaled to the group's delta; its weight eases toward 1 while Idle and toward 0 otherwise | clock, weight |

Look lag rotates about the camera origin, so it moves the weapon's origin too, unlike sway. The other channels' deltas sum. Together they reduce to one rigid camera-space transform, the value a later arms model takes.

A per-shell reload restarts its progress each shell. The helper reads a drop past 5% as a new cycle, so each shell gets its own dip. At a shell boundary the old cycle's envelope is at 0, so nothing steps.

The view-feel impulse spring (`view_feel/impulse.rs`) is the kick precedent: critically damped, `tension` in [0.1, 240] 1/sec, magnitudes to 180°. Its `max` clamp bounds stacking. The kick needs the same bound for an automatic weapon; the brief delegates the exact rule.

## Connected-client reload dip

Reload is not predicted. `reload_progress` arrives at snapshot cadence, so a dip driven by the raw value moves in stairs. A local clock started on the host's reload edge (the edge `App::observe_client_weapon_edges` derives for sounds), paced by the host's progress samples, gives a smooth dip. Do not pace it from the tuning payload's `reload_ms`: `E16--stat-driven-weapon-timings` makes that the weapon's baseline, not the wielder's reload time. The engine already projects client reload progress between host samples, for UI reads only (`networking.md`, Timed weapon meters); reuse that projection if it fits. The active flag can stay up at progress 1.0 after a reload completes, so read it with progress. The brief delegates the smoothing and pins only the result.

## Default values

Starting points, all final from playtest.

- `lowerMs` 150, `raiseMs` 200 (owner).
- Engine `lowered`: `positionFromCenter.up` −0.5, `rotation.pitch` −15. The model swaps at full weight, so the fallback must carry a weapon at `LEGACY_WEAPON_PLACEMENT` out of frame. An authored `lowered` that leaves the weapon in view shows the swap; that is the author's call.
- Vault shares with nothing authored: half of `VaultPoseRow::DEFAULT_EASE_IN` / `DEFAULT_EASE_OUT`, 0.075 and 0.1.
- `reloadDip` shares when a group omits them: 0.2 and 0.2.

## Scripting surface in Luau

```luau
local rifleMotion = defineViewmodelMotion({
  lowered = { positionFromCenter = { up = -0.45 }, rotation = { pitch = -20 } },
  vault = { easeIn = 0.1, easeOut = 0.1 },
  lookLag = { yaw = 2, pitch = 1.5, settleRate = 14 },
  fireKick = { positionFromCenter = { forward = -0.03 }, rotation = { pitch = 1.5 }, tension = 18 },
  landingKick = { positionFromCenter = { up = -0.04 }, rotation = { pitch = -2 }, tension = 12 },
  reloadDip = { positionFromCenter = { up = -0.12 }, rotation = { roll = 12 }, easeIn = 0.2, easeOut = 0.2 },
  idleDrift = { positionFromCenter = { right = 0.004, up = 0.006 }, frequency = 0.25 },
})

local rifle = defineEntity({
  canonicalName = "rifle",
  components = { weapon = { --[[ … ]] lowerMs = 120, raiseMs = 160, viewmodelMotion = rifleMotion } },
})

return defineMod({
  --[[ … ]]
  defaultViewmodelMotion = defineViewmodelMotion({ lookLag = { yaw = 1.5, pitch = 1, settleRate = 14 } }),
})
```

## Pinned orderings

Acceptance rows cite these by id.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | A raise expires on a tick; the last raising frame had alpha below 1 | `Raising` → Idle with totals zeroed, no snap | Weight reaches 0 within a tick of expiry, with no release |
| P2 | The vault path ends; the last vault frame had alpha below 1 | The gate opens on the exit tick, then the vault state ends | Weight reaches 0 within a tick of fire returning; the 0.1 s release is for early ends only |
| P3 | Hot reload or a host tuning install lands mid-transition | Refresh between two frames of one lower | A duration change moves nothing; a profile change shows the new values from the next frame |
| P4 | A teleport or respawn turns the view with no look input | Camera yaw written by the turn, then presented | Look lag stays 0 |
| P5 | A new switch while weight remains | Refusal and press in one frame; or `Raising` B → `Raising` C with B's `lowerMs` 0 | The lower continues from the last presented weight; with no lower, C starts fully lowered |
| P6 | A repoint under a vault lower, or a vault entry during a switch | The active weapon's shares change in one frame | Larger weight, no step |
| P7 | Frames at alpha 1 of tick n and alpha 0 of tick n+1 | The timer holds whole ms plus a fraction | Presented progress never runs backwards |
| P8 | A client's reload flag rises again at full progress | A completion echoed after the reload ended | No dip starts |
| P9 | A switch with `lowerMs` 0 while a kick is settling | Repoint before the spring rests | The kick settles from the offset last presented; no step |
| P10 | A switch pressed during a vault's ramp out | Vault weight falling, then a lower begins on the same weapon | The lower rises from the presented weight; no dip |
