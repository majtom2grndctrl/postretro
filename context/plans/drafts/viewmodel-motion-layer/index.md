# viewmodel-motion-layer

Brief · resumable · Epic 21 · reads: `context/lib/movement.md` §1, §4 (Vault) · `context/lib/networking.md` §Weapon placement is content, §What gates, and what replicates instead · `context/lib/entity_model.md` §Components (Weapon vocabulary) · `context/lib/player_options.md` §5 · read at d5567dead

**Sequence:** first in Epic 21's weapon-animation sequence (roadmap §Weapon Animation). `E21--viewmodel-clips-and-hands` and `E21--animated-model-glow` read the weapon signals this brief defines. The helper extraction touches the vault-row code `movement--vault-entry-feel` Phase 2 changes; whichever lands second rebases. `handoff.md` holds the session's verified facts; `research.md` holds derivation.

## Problem
Owner-observed defect: the first-person weapon never moves relative to the camera, so nothing on screen shows weapon state, look, firing or landing, and it reads as Doom II. The cause is that the viewmodel transform composes only authored placement with the camera's own view-feel offsets, and reads no weapon state. Switching shows it worst: no player weapon authors `lowerMs` or `raiseMs`, both default to 0, and a switch is a same-tick model swap. When this is done, every weapon lowers and raises on a switch, and on a vault that blocks fire, with no art and no authoring, and a switch takes a visible time by default. A weapon can opt into look lag, fire kick, landing kick, a reload dip and an idle drift with no art, tuned through one reusable profile. Later briefs read weapon state from one place this brief defines.

## Decisions
- **Layer placement.** A render-rate engine mechanism beside view feel; its integrator state is engine-side and never on tick state (`movement.md` §1). Tuning is descriptor content. Only the local pawn drives it, and it runs whether or not that pawn authors `viewFeel`.
- **Composition.** Viewmodel = camera-follow view feel (as today: pose eye drop included, pose pitch and roll excluded) ∘ placement ∘ layer offsets. The layer never feeds the fire origin, muzzle terms, aim, the camera or the third-person mount (`networking.md` §Weapon placement is content). With every channel at rest the transform is bit-equal to today's.
- **Six channels.** Lower/raise, look lag, fire kick, landing kick, reload dip, idle drift. A separate weapon bob is out: the weapon already follows camera bob.
- **Weapon signals.** One per-frame read point for the local pawn's active weapon serves this layer, clips and animated glow. Each signal states its source:

  | Signal | Host or single-player | Connected client |
  |---|---|---|
  | Weapon state | local | lowering, raising, charging and executing predicted; reloading and shell loading from the host, about one round trip late |
  | Equip progress, 0..1 | local | predicted |
  | Lowered weight 0..1 and phase (lowering, raising, vault, none) | this layer's presented output | same |
  | Reload active, progress 0..1, style | local | host, late; trusted only for the slot it names |
  | Charge | local | predicted |
  | Heat, overheat threshold, overheated | local | host, late |
  | Shots this frame | local pawn's shots only | predicted shots; never a reconcile replay |

  With no weapon entity (the client's archetype-fallback window) every signal is at rest.
- **Profile surface** (owner). Weapon field `viewmodelMotion`, pure builder `defineViewmodelMotion`, manifest key `defaultViewmodelMotion`: set up like placement, so a value is defined once and reused. The name avoids `viewFeel`, reserved by `player-descriptor-composition`, and the SDK's two `motion` uses. Seven optional groups; unknown keys reject at every level, as `viewFeel.pose` does (`movement.md` §1).
- **Group resolution** (owner). Placement's tier order: instance > weapon > character > mod default > engine, with instance and character reserved as placement has them. Unlike placement, each group resolves on its own and replaces whole: a weapon that sets only `fireKick` keeps the mod's `lowered`.
- **The profile is local** (owner). Presentation only, so it follows view feel and sound keys: never in the tuning payload, resolved from each peer's own content by weapon archetype, no `TUNING_PAYLOAD_EPOCH` bump (`networking.md` §What gates, and what replicates instead). A client's tuning-built weapon carries no profile, so the layer never reads the profile from the weapon entity. `lowerMs` and `raiseMs` gate fire and stay host values.
- **Durations default non-zero** (owner). `lowerMs` 150 and `raiseMs` 200 when omitted, final values from playtest; an explicit 0 still means instant. Fast switching is core to the genre, so the default stays well under Doom's. SDK types and docs change in the same pass (`index.md` §2, primitive surface).
- **The default reaches every wielder** (owner, 2026-12-20). NPCs switch on the same weapon timers and take the same default; an NPC weapon that wants an instant switch authors 0. A player-only default would branch on actor kind, which `entity_model.md` §Components (Weapon vocabulary) forbids.
- **Engine fallbacks split by purpose** (owner). `lowered` is non-zero: the default durations create a fire lockout in every mod, and lower/raise is what shows it. The other channels are modern feel and fall back to nothing, as view feel is opt-in; dev content turns them on subtly through `defaultViewmodelMotion`.
- **Scaling.** Every channel's output multiplies by the presented view-feel scale, which reduced motion sets to 0, while integrators keep advancing (`player_options.md` §5). Accepted: with reduced motion on, a switch has a lockout and no visual cue.
- **Lowered weight never steps.** Render-side, 0..1, presented with frame alpha. A lower that restarts mid-raise rises from the current weight. A refusal or a snap to Idle releases from the last presented weight over the active weapon's `raiseMs`, at least 0.1 s. Overlapping sources present the larger weight.
- **Lowered values never step.** Outgoing and incoming weapons may have different `lowered` poses. A release fades the values last presented; overlapping sources blend value sets by weight; the raise starts from the outgoing weapon's values and crossfades to the incoming weapon's over raise progress.
- **Vault lower.** The weapon lowers while a vault blocks fire and never under `allowFire: true`, with or without a `viewFeel.pose.vault` row (`movement.md` §4). Weight follows the vault's presented progress on the pose row's smoothstep envelope, with the weapon's own shares.
- **Vault shares** (owner). Weapon profile > mod default profile > half the local `viewFeel.pose.vault` row's shares > half the engine pose defaults. Halving puts the gun away before the camera pose reaches full swing and brings it up as the pawn tops out. Each ramp lasts at least 0.1 s of climb, capped at half the climb, so the weapon is up within a tick of fire returning.
- **One presented-weight helper.** The vault pose row's timing (join ramp, rewind, release with its value snapshot, hold, max on overlap) and its weight-blended values move into one helper in view feel. The pose row uses it with no behavior change; the switch lower, vault lower and reload dip use it too. Ledge focus stays with the pose row.
- **Look lag follows player look only.** Mover carry yaw produces none: standing on a turntable with no input shows no lag.
- **Fire kick** fires once per predicted local shot, from the same shot events the fire sound reads, and never on reconcile replay or another pawn's shot.
- **Landing kick** fires on the local pawn's landing event, the one the landing sound reads; a client gets it from forward prediction only. Landing is not a movement-state edge, so camera impulses are not the route (`research.md` §Handoff corrections).
- **Reload dip and idle drift** (owner, 2026-12-20). Procedural stand-ins that authored clips replace in `E21--viewmodel-clips-and-hands`. The dip follows reload progress; on a connected client it starts and ends about one round trip late, as reload sounds do (accepted).
- **Docs.** `docs/scripting-reference.md` §`components.weapon` documents `viewmodelMotion`, its defaults and the duration defaults; placement may be documented beside it. No art guidance: the lowered pose is procedural. The stale draft `scripting-reference-weapon-docs` owns the wider weapon-docs backfill.
- **Not doing.** Authored clips and clip sampling; animated glow; third-person or observer motion; signals for remote pawns; a raise on spawn, pickup or drop (those stay instant); switch rule changes (no reverse, cancel or proportional restart); HUD equip-state slots; camera recoil or any aim change.

### Scripting surface
```ts
import { defineEntity, defineMod, defineViewmodelMotion } from "postretro";

// Every group is optional. Each pose-like group is a delta from the weapon's
// placement at full strength, in placement's own fields.
const rifleMotion = defineViewmodelMotion({
  lowered: { positionFromCenter: { up: -0.45 }, rotation: { pitch: -20 } },
  vault: { easeIn: 0.1, easeOut: 0.1 },            // shares of the climb
  lookLag: { yaw: 2, pitch: 1.5, settleRate: 14 }, // max trail in degrees; 1/sec
  fireKick: { positionFromCenter: { forward: -0.03 }, rotation: { pitch: 1.5 }, tension: 18 },
  landingKick: { positionFromCenter: { up: -0.04 }, rotation: { pitch: -2 }, tension: 12 },
  reloadDip: { positionFromCenter: { up: -0.12 }, rotation: { roll: 12 }, easeIn: 0.2, easeOut: 0.2 },
  idleDrift: { positionFromCenter: { right: 0.004, up: 0.006 }, frequency: 0.25 }, // cycles/sec
});

export const rifle = defineEntity({
  canonicalName: "rifle",
  components: { weapon: { /* … */ lowerMs: 120, raiseMs: 160, viewmodelMotion: rifleMotion } },
});

export default defineMod({
  /* … */
  defaultViewmodelMotion: defineViewmodelMotion({ lookLag: { yaw: 1.5, pitch: 1, settleRate: 14 } }),
});
```

| Field | Range | Omitted |
|---|---|---|
| `positionFromCenter.*`, metres | finite | 0 |
| `rotation.*`, degrees | [−180, 180] | 0 |
| `easeIn`, `easeOut` | [0, 1], summing to at most 1 | `vault`: see Vault shares; `reloadDip`: 0.2 each |
| `lookLag.yaw`, `.pitch`, degrees | [0, 90] | 0 |
| `settleRate`, `tension`, 1/sec | [0.1, 240] | required in its group |
| `frequency`, cycles/sec | (0, 10] | required in its group |

## Acceptance

### Automated
Lowered weight
- [ ] The weight is 0 at idle, rises 0→1 through a lower and falls 1→0 through a raise.
- [ ] `lowerMs` and `raiseMs` of 0, each alone and together, give no NaN and no single-frame flicker.
- [ ] Within one lower the presented weight is monotonic at 30, 60 and 240 Hz ticks, and holds on a zero-length frame.
- [ ] A switch pressed mid-raise continues from the current weight with no dip.
- [ ] A third-slot press during a lower leaves the weight's trajectory unchanged.
- [ ] A refusal mid-raise between weapons with different lowered poses releases with no step, over the active weapon's `raiseMs` and never under 0.1 s.
- [ ] The repoint between weapons with different lowered poses never steps the pose.
- [ ] Dropping the active weapon mid-switch releases the pose with no step.
- [ ] A level install, a pawn change and a respawn clear the layer to rest.

Vault
- [ ] A vault with `allowFire` false lowers the weapon; with `allowFire` true it does not.
- [ ] It lowers with no `viewFeel.pose.vault` row and for a pawn with no `viewFeel`, on half the engine shares.
- [ ] With a pose row and no profile shares, the weapon is fully down at `easeIn` / 2 of the climb and starts up at 1 − `easeOut` / 2; profile shares override both.
- [ ] Shares of 0, authored or halved, still ramp over at least 0.1 s, and the weapon is up within a tick of fire returning.
- [ ] A reconcile that shows a vault already in progress, and one that ends it early, never step the weapon.
- [ ] A switch during a vault lower presents the larger weight with no step.
- [ ] The vault camera pose's existing tests pass unchanged through the helper extraction.

Other channels
- [ ] Look lag is zero on a turning mover with no look input and present with look input.
- [ ] One local shot gives one kick. Another pawn's shot on a host and a reconcile replay on a client give none.
- [ ] Sustained fire at the fastest dev weapon's rate keeps the kick inside a fixed bound and returns to rest after the last shot.
- [ ] A local landing kicks once; another pawn's landing and a reconcile replay give none.
- [ ] The reload dip is absent at rest, follows progress through a magazine reload, and dips once per shell of a per-shell reload.
- [ ] A per-shell reload cancelled by fire releases the dip with no step; a switch mid-reload hands from dip to lower with no step.
- [ ] On a connected client the dip starts on the host's reload edge, not before, keeps moving between host samples and does not jump when one lands.
- [ ] Idle drift is zero while the weapon is not idle and resumes from its live state with no step when idle returns.

Composition and scale
- [ ] With every channel at rest the viewmodel transform is bit-equal to today's.
- [ ] The fire origin and muzzle terms are unchanged while any channel is active.
- [ ] At scale 0 every channel presents nothing; at 1, full; restoring the scale resumes each integrator from its live state.

Profile and defaults
- [ ] The Scripting surface example loads in TypeScript and its Luau mirror, and both resolve to the same profile.
- [ ] Both parsers accept each group alone, reject an unknown key at every level naming it, and reject each out-of-range value.
- [ ] Each group resolves weapon > mod default > engine on its own; a weapon setting one group keeps the mod default's others.
- [ ] With no `viewmodelMotion` anywhere, a switch lowers to the engine pose and every other channel is exactly zero.
- [ ] The tuning payload carries no profile and its epoch is unchanged.
- [ ] A connected client whose content differs from the host's shows its own profile, with the host's durations.
- [ ] A weapon that omits `lowerMs` and `raiseMs` takes the defaults; one that authors 0 switches in the select tick.
- [ ] An NPC switching between two weapons that omit the fields takes the default lower and raise; with both authoring 0 its switch stays instant.

Signals
- [ ] On a host every signal reads the local value.
- [ ] On a connected client each signal reads its predicted or host source as the Decisions table states; a host reload sample naming another slot is ignored.
- [ ] A predicted switch on a connected client shows the lower before the host confirms it; the archetype-fallback window presents weight 0.

### Manual
- [ ] Playtest the dev weapons: rapid switching, a switch mid-raise, a retarget, look lag, fire kick, landing, reload, idle. Settle the duration defaults, the engine lowered pose and the dev strengths.
- [ ] NPC weapon switches under the new default still read right.
- [ ] A mod with no `viewmodelMotion` reads as lower/raise with no other motion.
- [ ] A co-op client at realistic latency, including a refused switch and a late reload dip.
- [ ] Reduced motion on and off.
- [ ] A vault with `allowFire` false and true.
- [ ] `docs/scripting-reference.md` §`components.weapon` covers `viewmodelMotion`, its defaults and the duration defaults, and every command and path in it works from an SDK bundle.

## Path
Non-binding. Derivation is in `research.md`.
- **Shape chosen:** a procedural layer between placement and the draw, fed by a signals read point. **Strongest rival:** ship only lower/raise now and leave feel channels to clips; rejected because a weapon with no clips would still show no reload or idle, and the signals would be designed with one consumer.
- **First slice:** extract the presented-weight helper with `view_feel::pose::tests` green, then drive the switch lower through it on a connected-client harness. That falsifies the two riskiest assumptions: the helper's cut along `VaultWeights`, and a predicted switch presenting smoothly from tick-only timers.
- **Seams.** `viewmodel_camera_space_transform` and its call in `redraw` (frame_loop/mod.rs), where `local_viewmodel_asset` already yields the weapon entity and the view-feel scale is in scope. `vault_row::advance`, `present` and `eye_drop` return weights before values, so the helper cuts along an existing seam. `VaultViewInput::presented` is the precedent for presenting a tick timer with alpha (`research.md` §Presented switch progress).
- **Inputs.** `view_feel_driver` returns nothing for a pawn with no `viewFeel`, and the presented vault is built inside it; the layer needs its own driver. `vault_blocks_fire` is the gate to mirror; it is not a `WieldableState`.
- **Profile plumbing.** `resolve_weapon_placement`, `defineWeaponPlacement` and `defaultWeaponPlacement` are the precedent to investigate, not a mandate: placement resolves whole and rides tuning, this resolves per group and stays local. Both parser twins deserialize the weapon with serde (`weapon_descriptor_from_js`, `weapon_descriptor_from_lua`), so one serde default fn sets the durations. `WieldableTuningPayload::weapon_descriptor()` is a struct literal that will need the new field as `None`.
- **Default change fallout.** Tests that assume a same-tick switch; the "defaults to 0" text in `crates/sim/src/scripting/primitives/mod.rs`, both SDK type files and the typedef fixtures.
- **Not verified:** that a shot event reaches the frame exactly once through every reconcile path; how look lag excludes carry yaw (input deltas, or presented aim less carry).
- **Split first**, behavior-preserving, own commit: move the viewmodel transform functions out of main.rs before extending them. New layer code goes in its own modules, not into frame_loop/mod.rs or view_feel.rs.
- **Housekeeping:** the "intentionally has no weapon entity" comments on `collect_viewmodel` and `viewmodel_asset_for_archetype` are stale outside the fallback window.
- **Possible additive fields later:** a landing kick scaled by fall speed (the landing event carries none today); cell charge in the signals.

## Open questions
- Do the drafted group fields and ranges in Scripting surface stand? The owner ruled the names and the seven groups; the fields inside `lookLag`, `fireKick`, `landingKick`, `reloadDip` and `idleDrift` are a first draft. Recommend: accept, with one vocabulary (a placement delta plus timing) across the pose-like groups. — owner: project owner — **blocks build**
- A charge that survives a vault (`charge.interruptedBy.vault: false`) keeps charging while the gate is closed. Does the weapon still lower? Recommend: yes; fire is blocked, the rule stays one line, and a clip can show the charge later. — owner: project owner — **blocks build**
- The engine `lowered` pose and the dev content strengths. — **delegated**: start from `research.md` §Default values, settle at the manual playtest, report the values.
- The bound on stacked fire kicks under automatic fire. — **delegated**
- How the client reload dip is smoothed between host samples. — **delegated**
- Where look lag takes player look from. — **delegated**

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| weapon profile field | `viewmodel_motion` | descriptor serde `"viewmodelMotion"`; not in the tuning payload | `viewmodelMotion` | `viewmodelMotion` | n/a |
| builder | n/a | n/a | `defineViewmodelMotion` | `defineViewmodelMotion` | n/a |
| manifest default | `default_viewmodel_motion` | `"defaultViewmodelMotion"` | `defaultViewmodelMotion` | `defaultViewmodelMotion` | n/a |
| groups | snake_case fields | `"lowered"`, `"vault"`, `"lookLag"`, `"fireKick"`, `"landingKick"`, `"reloadDip"`, `"idleDrift"` | same | same | n/a |
| group fields | snake_case fields | `"positionFromCenter"`, `"rotation"`, `"easeIn"`, `"easeOut"`, `"yaw"`, `"pitch"`, `"settleRate"`, `"tension"`, `"frequency"` | same | same | n/a |

TypeScript and Luau both ship. **Wire format:** none added. No binary or PRL surface changes, and `WIRE_VERSION` and the tuning epoch stay.
