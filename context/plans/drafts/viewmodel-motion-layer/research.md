# viewmodel-motion-layer: research

Derivation behind `index.md`. Read at d5567dead. The session's verified facts are in `handoff.md` and are not repeated here.

## Handoff corrections

Facts that drafting found different from the handoff, by symbol.

| Handoff said | Source says | Effect on the brief |
|---|---|---|
| Landing kick reads movement edges, as camera impulses do. | `TimedMovementEdge` wraps `MovementStateEdge { from, to }`: state changes only. Landing is `MovementEvents.landed`, a separate flag, and no camera impulse reads it. It reaches the frame as a `"landed"` entry in `pending_movement_events` (`append_movement_emissions`), which the landing sound reads. | The landing kick reads the local pawn's `"landed"` emission. Delivery matches the handoff's intent: forward prediction only on a client, none on reconcile replay. The event carries no fall speed. |
| `finish_lowering` and `begin_wieldable_raise` are in weapon_stage/switching.rs. | `begin_wieldable_raise` is in switching.rs; `finish_lowering` and `begin_raising` are in weapon_stage/state.rs. | None. |
| `primitives/mod.rs` documents the durations. | The file is `crates/sim/src/scripting/primitives/mod.rs`. The same text is in `sdk/types/postretro.d.ts`, `.d.luau` and the typedef fixtures `expected.d.ts`, `expected.d.luau`. | Path names all of them. |

Facts added while drafting:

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
presented_elapsed = (total − remaining) − (1 − alpha) × tick_ms
progress = clamp(presented_elapsed / total, 0, 1)     // total > 0
```

On the repoint tick the incoming raise has elapsed 0, so its presented elapsed is negative and clamps to 0: the weapon holds fully lowered for the rest of that tick's share. That is the frame the model swaps on.

A lower that finishes and repoints inside one tick (`lowerMs` 0, or a remaining time under one tick) never shows a `Lowering` state to a frame. The layer then sees `Raising` on a new weapon with weight 0 presented. Per the "never steps" decision it must not jump to 1. It ramps in as a join, and the weapon swaps at whatever weight is presented. With both durations 0 nothing is ever presented and the swap is instant, as today.

## Lowered weight lifecycle

One shared presented-weight helper, three users.

| Event | Weight | Values |
|---|---|---|
| Lower starts from rest | `smoothstep(progress)` | outgoing weapon's `lowered` |
| Lower restarts mid-raise at weight w0 | `w0 + (1 − w0) × smoothstep(progress)` | the values presented at the restart, crossfading to the new outgoing weapon's over progress |
| Repoint (lower done, raise begins) | 1, then `1 − smoothstep(progress)` | start at the outgoing weapon's, crossfade to the incoming weapon's over raise progress |
| Third-slot retarget during a lower | unchanged | unchanged |
| Refusal, or a snap to Idle | release from the last presented weight over the active weapon's `raiseMs`, at least 0.1 s | the last presented values, faded |
| Active weapon changes with no raise (drop mid-switch, pickup auto-switch) | any weight left releases the same way | the last presented values, faded |
| Vault with fire blocked | envelope over presented vault progress | active weapon's `lowered` |
| Switch and vault overlap | the larger weight | the two sets blended by weight |
| Level install, pawn change, respawn, descriptor refresh | cleared to 0, no release | cleared |

The vault envelope is the pose row's (`vault_row::envelope`) with the weapon's own shares. Each ramp's share is raised so the ramp lasts at least 0.1 s of climb time, then capped at half the climb. The pose row instead lets a share of 0 snap up and leaves a share of 0 on the way down to the post-vault release; the weapon cannot, because the fire gate opens at the path's end and the weapon must be up by then.

## Channel model

Each pose-like group is a placement-relative delta at full strength plus its timing. Deltas add to the resolved placement's `positionFromCenter` and `rotation` fields before the placement turns into a camera-space transform, so a zero delta leaves it untouched.

| Channel | Signal | Model | State kept |
|---|---|---|---|
| Lower/raise | weapon state, equip progress, vault | weight × `lowered` | the helper's |
| Look lag | player look turn this frame | the weapon trails the turn: an angular offset that the turn pushes back and `settleRate` pulls to 0, capped per axis | offset per axis |
| Fire kick | local shot count this frame | one critically damped spring; each shot adds the group's delta as an impulse | spring |
| Landing kick | local landing this frame | as fire kick, its own spring | spring |
| Reload dip | reload active and progress | envelope over each reload cycle's progress × the group's delta, through the helper's join, rewind and release rules | the helper's |
| Idle drift | weapon state is Idle | a slow two-axis oscillation scaled to the group's delta; its weight eases toward 1 while Idle and toward 0 otherwise | clock, weight |

Look lag is an offset about the camera origin, composed outside placement like the sway rotation in `viewmodel_camera_space_transform`. The other channels' deltas sum.

A per-shell reload restarts its progress each shell. The helper reads a drop past 5% as a new cycle, so each shell gets its own dip. At a shell boundary the old cycle's envelope is at 0, so nothing steps.

The view-feel impulse spring (`view_feel/impulse.rs`) is the kick precedent: critically damped, `tension` in [0.1, 240] 1/sec, magnitudes to 180°. Its `max` clamp bounds stacking. The kick needs the same bound for an automatic weapon; the brief delegates the exact rule.

## Connected-client reload dip

Reload is not predicted. `reload_progress` arrives at snapshot cadence, so a dip driven by the raw value moves in stairs. The reload time is known locally: the tuning payload's resource carries `reload_ms`. A local clock started on the host's reload edge (the edge `App::observe_client_weapon_edges` derives for sounds) and corrected toward each host sample gives a smooth dip. The brief delegates the smoothing and pins only the result.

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
  fireKick = { positionFromCenter = { forward = -0.03 }, rotation = { pitch = 1.5 }, tension = 18 },
})
```
