# viewmodel-motion-layer

Brief · resumable · Epic 21 · reads: `context/lib/movement.md` §1, §4 (Vault) · `context/lib/networking.md` §Weapon placement is content, §What gates, and what replicates instead · `context/lib/entity_model.md` §Components (Weapon vocabulary) · `context/lib/player_options.md` §5 · read at d5567dead

**Sequence:** first stride of Epic 21's weapon-animation sequence (roadmap §Weapon Animation). It may build beside `E16--stat-driven-weapon-timings`, which edits the same weapon descriptor and SDK types, and `movement--vault-entry-feel` Phase 2, which changes the same vault-row code; whichever lands second rebases. `research.md` holds the verified facts, the derivation and the pinned orderings (P1–P10) that Acceptance rows cite.

## Problem
Owner-observed defect: the first-person weapon never moves relative to the camera, so nothing on screen shows weapon state, look, firing or landing, and it reads as Doom II. The cause is that the viewmodel transform composes only authored placement with the camera's own view-feel offsets, and reads no weapon state. Switching shows it worst: no player weapon authors `lowerMs` or `raiseMs`, both default to 0, and a switch is a same-tick model swap. When this is done, every weapon lowers and raises on a switch, and on a vault that blocks fire, with no art and no authoring, and a switch takes a visible time by default. A weapon can opt into look lag, fire kick, landing kick, a reload dip and an idle drift with no art, tuned through one reusable profile.

## Decisions
- **Layer placement.** A render-rate engine mechanism beside view feel; its integrator state is engine-side, never tick state (`movement.md` §1). Tuning is descriptor content. Only the local pawn drives it, with or without an authored `viewFeel`.
- **Composition.** The layer's offset applies to the viewmodel as placement and camera-follow view feel compose it today. It never feeds the fire origin, muzzle terms, aim, the camera or the third-person mount (`networking.md` §Weapon placement is content). At rest the transform is bit-equal to today's. The offset stays one value of its own, so a later arms model can take it whole: a lower applied to the weapon alone would stretch arms that IK holds to it.
- **Offsets act in camera axes** (owner, 2026-12-20). `up` is up on screen whatever tilt the weapon's placement authors, and a rotation turns the weapon about its own origin. Look lag instead swings the weapon about the camera, so it trails across the screen.
- **Weapon actions and view feel** (owner, 2026-12-20). *Weapon actions* show what the weapon is doing: lower/raise and the reload dip. *View feel* adds weight: look lag, fire kick, landing kick, idle drift. A separate weapon bob is out: the weapon already follows camera bob.
- **Weapon signals are local presentation** (owner, 2026-12-20). `WieldableState` stays the one source of truth for every wielder, and tick-side work (clip time, melee, third-person actions) reads it directly. The signals are a per-frame read point over the local pawn's active weapon, for drawing it, and carry only what this layer uses; animated glow adds heat and charge. Each signal states its source:

  | Signal | Host or single-player | Connected client |
  |---|---|---|
  | Weapon state | local | lowering, raising, charging and executing predicted; reloading and shell loading from the host, about one round trip late |
  | Equip progress, 0..1 | local | predicted |
  | Lowered weight, 0..1 | this layer's presented output | same |
  | Reload active, progress 0..1 | local | host, late; trusted only for the slot it names |
  | Shots this frame | local pawn's shots only | predicted shots; never a reconcile replay |

  With no weapon entity (the client's archetype-fallback window) every signal is at rest.
- **Motion follows the running transition.** Progress comes from the duration the transition latched when it began, never from the authored number.
- **Profile surface** (owner). Weapon field `viewmodelMotion`, pure builder `defineViewmodelMotion`, manifest key `defaultViewmodelMotion`: a value is defined once and reused, as placement is. The name avoids `viewFeel`, reserved by `player-descriptor-composition`, and the SDK's two `motion` uses. Every group is optional; unknown keys reject at every level, as `viewFeel.pose` does (`movement.md` §1).
- **Group resolution** (owner). Placement's tier order: instance > weapon > character > mod default > engine, with instance and character reserved. Unlike placement, each group resolves on its own and replaces whole: a weapon that sets only `fireKick` keeps the mod's `lowered`. A group set to `false` turns its motion off at that tier. `false`, not `null`: in Luau a `nil` field is an omitted one, and omitted means inherit.
- **The profile is local** (owner). It is presentation, so it follows view feel and sound keys: never in the tuning payload, resolved from each peer's own content by weapon archetype (`networking.md` §What gates, and what replicates instead). `lowerMs` and `raiseMs` gate fire and stay host values.
- **Durations default non-zero** (owner). `lowerMs` 150 and `raiseMs` 200 when omitted, final values from playtest; an explicit 0 still means instant. Fast switching is core to the genre, so the default stays well under Doom's.
- **The default reaches every wielder** (owner, 2026-12-20). An NPC may be hostile or an ally that plays like a co-op partner, so the same timing rules hold for all. An NPC weapon that wants an instant switch authors 0. A player-only default would branch on actor kind, which `entity_model.md` §Components (Weapon vocabulary) forbids.
- **Engine fallbacks split by purpose** (owner). `lowered` is non-zero: the default durations create a fire lockout in every mod, and lower/raise shows it. The other channels are modern feel and fall back to nothing, as view feel is opt-in; dev content turns them on subtly through `defaultViewmodelMotion`.
- **Scaling** (owner, 2026-12-20). Weapon actions always play in full, whatever the view-feel slider or reduced motion says: they show a lockout, and an authored clip that replaces them later plays in full too. View-feel channels multiply by the presented view-feel scale, which reduced motion sets to 0, while integrators keep advancing. `player_options.md` §5 records the split at promotion.
- **Lowered weight never steps while one weapon stays in hand.** Render-side, 0..1, presented with frame alpha. A lower rises from the current weight, whatever left it there (owner, 2026-12-20). Overlapping sources present the larger weight. A refusal, a snap to Idle, or a drop or pickup that changes the weapon releases the last presented weight over 0.1 s (owner, 2026-12-20): the weapon in hand can already fire, so it returns fast. Only a level install or a pawn change clears it at once.
- **Each weapon lowers to its own pose** (owner, 2026-12-20). The active weapon's `lowered` applies at the current weight, with no blend between weapons: the model changes on the same frame. Each weapon plays its own half of a switch: a raise starts fully lowered even when `lowerMs` is 0, and a weapon whose `raiseMs` is 0 or whose `lowered` is `false` appears with no raise.
- **Vault lower.** The weapon lowers while a vault blocks fire and never under `allowFire: true`, with or without a `viewFeel.pose.vault` row (`movement.md` §4). It lowers even while a charge survives the vault (owner, 2026-12-20): fire is blocked either way. Weight follows the vault's presented progress, with the weapon's own shares.
- **Vault shares** (owner). The resolved `vault` group sets the shares, each at most half the climb. A share it omits, or both where no tier sets the group, takes half the local `viewFeel.pose.vault` row's, or half the engine pose default where the pawn authors no row. Halving puts the gun away before the camera pose reaches full swing and brings it up as the pawn tops out. Each ramp lasts at least 0.1 s, capped at half the climb, so a short climb may override the halving. The weapon is up within a tick of fire returning.
- **Look lag follows player look only.** Mover carry yaw produces none: standing on a turntable with no input shows no lag.
- **Fire kick** fires once per predicted local shot, from the same shot events the fire sound reads, and never on reconcile replay or another pawn's shot.
- **Landing kick** fires on the local pawn's landing event, the one the landing sound reads; a client gets it from forward prediction only.
- **Reload dip and idle drift** (owner, 2026-12-20). Procedural stand-ins that authored clips replace in `E21--weapon-clips-and-hands`. The dip follows reload progress, so on a connected client it runs as late as reload sounds do (accepted). Idle drift fades out when the weapon leaves idle and back in when it returns.
- **Docs.** `docs/scripting-reference.md` §`components.weapon` documents `viewmodelMotion`, its defaults and the duration defaults; placement may be documented beside it. No art guidance: the lowered pose is procedural. The stale draft `scripting-reference-weapon-docs` owns the wider weapon-docs backfill.
- **Not doing.** Authored clips and clip sampling; animated glow; stat-driven durations (`E16--stat-driven-weapon-timings`); a kick scaled by fall speed (the landing event carries none); third-person or observer motion; a raise on spawn, pickup or drop (no transition runs and nothing locks fire); switch rule changes (no reverse, cancel or proportional restart); HUD equip-state slots (no HUD reads them); camera recoil or any aim change.

### Scripting surface
Group fields and ranges are owner-accepted (2026-12-20); values settle at playtest.
```ts
import { defineEntity, defineMod, defineViewmodelMotion } from "postretro";

// Every group is optional: omit it to inherit, set it to false to turn it off.
// Each pose-like group is a delta from the weapon's placement at full
// strength, in camera axes.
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
| any group | its table, or `false` | inherits from the next tier |
| `positionFromCenter.*`, metres | finite | 0 |
| `rotation.*`, degrees | [−180, 180] | 0 |
| `vault.easeIn`, `.easeOut`, shares of the climb | [0, 0.5] | see Vault shares |
| `reloadDip.easeIn`, `.easeOut`, shares of the reload | [0, 1], summing to at most 1 | 0.2 |
| `lookLag.yaw`, `.pitch`, degrees | [0, 90] | 0 |
| `settleRate`, `tension`, 1/sec | [0.1, 240] | required in its group |
| `frequency`, cycles/sec | (0, 10] | required in its group |

## Acceptance

### Automated
Lowered weight
- [ ] The weight is 0 at idle, rises 0→1 through a lower and falls 1→0 through a raise. A raise that runs out is at 0 within a tick of its expiry at any frame alpha, one frame per tick included; it never takes the release a refusal takes. (P1)
- [ ] `lowerMs` and `raiseMs` of 0, each alone and together, give no NaN and no single-frame flicker, from idle and when pressed mid-raise. With `lowerMs` 0 the incoming weapon starts fully lowered and raises; with `raiseMs` 0 it is at rest on the frame it appears. (P5)
- [ ] Within one lower and within one raise the presented weight is monotonic at 30, 60 and 240 Hz ticks, with frames at both ends of each tick and durations that are not whole ticks, and holds on a zero-length frame. (P7)
- [ ] A switch pressed mid-raise, during the release after a refusal or a drop, or while a vault is bringing the weapon back up lowers from the current weight without rising first, including when the refusal and the press land in one frame. (P5, P10)
- [ ] A third-slot press during a lower leaves the weight's trajectory unchanged.
- [ ] A refusal mid-lower and mid-raise releases the weight over 0.1 s with no step, whatever the weapon's `raiseMs`.
- [ ] Across a repoint with both durations non-zero the weight does not step, and each weapon presents its own lowered pose.
- [ ] Dropping the active weapon mid-switch releases the weight over 0.1 s with no step.
- [ ] A level install and a pawn change clear the layer to rest. A respawn mid-switch leaves the switch running and its weight unstepped.
- [ ] Changing a weapon's `lowerMs` or `raiseMs` mid-transition, by hot reload or a host tuning install, moves nothing: the motion finishes over the duration the transition began with. (P3)

Vault
- [ ] A vault with `allowFire` false lowers the weapon; with `allowFire` true it does not.
- [ ] It lowers while a charge with `charge.interruptedBy.vault: false` keeps charging.
- [ ] It lowers with no `viewFeel.pose.vault` row and for a pawn with no `viewFeel`, on half the engine shares, or on the 0.1 s floor where that is longer.
- [ ] With a pose row and no profile shares, on a climb long enough that both ramps last 0.1 s, the weapon is fully down at `easeIn` / 2 of the climb and starts up at 1 − `easeOut` / 2; profile shares override both. On a shorter climb the 0.1 s floor sets the ramp.
- [ ] Shares of 0, authored or halved, still ramp over at least 0.1 s, and the weapon is up within a tick of fire returning at any frame alpha, one frame per tick included. A vault that runs out never takes the release an early end takes. (P2)
- [ ] A reconcile that shows a vault already in progress, and one that ends it early, never step the weapon.
- [ ] A switch during a vault lower, and a vault that starts during a switch, present the larger weight with no step, including between weapons with different vault shares, with one of them `vault: false`, and at zero durations. (P6)
- [ ] A `vault` group that sets one share takes the other from half the pose row, not from the mod default's group.
- [ ] Regression guard: the vault camera pose's existing tests pass unchanged.

Other channels
- [ ] Look lag is present with look input and zero without it: on a turning mover, and through a teleport or a respawn that turns the view, predicted or adopted from the host. (P4)
- [ ] Each local shot gives one kick, two in one frame included. A dry fire, a shot the client presents as silent, a trap's or another pawn's shot on a host and a reconcile replay on a client give none.
- [ ] Sustained fire at the fastest dev weapon's rate keeps the kick inside a fixed bound and returns to rest after the last shot. A kick still settling at a repoint carries on with no step. (P9)
- [ ] A local landing kicks once; another pawn's landing and a reconcile replay give none.
- [ ] The reload dip is absent at rest, follows progress through a magazine reload with motion between ticks, and dips once per shell of a per-shell reload.
- [ ] A per-shell reload cancelled by fire releases the dip with no step; a switch mid-reload hands from dip to lower with no step.
- [ ] On a connected client the dip starts on the host's reload edge, not before, keeps moving between host samples and does not jump when one lands. A replayed completion starts none, with `easeOut` 0 included. (P8)
- [ ] Idle drift fades to zero with no step when the weapon leaves idle, stays zero while it is busy, and fades back in from its live state when idle returns.

Composition and scale
- [ ] With every channel at rest the viewmodel transform is bit-equal to today's.
- [ ] On a weapon whose placement is rotated, an `up` delta moves it straight up the screen, a rotation delta leaves its origin in place, and look lag moves its origin across the screen.
- [ ] With several channels active, the layer's offset read as its own value, applied to the transform without the layer, gives the drawn viewmodel transform.
- [ ] The fire origin, muzzle terms, aim, render camera and third-person mount are unchanged while any channel is active.
- [ ] At scale 0, by the slider and by reduced motion, look lag, both kicks and idle drift present nothing; at 1, full; restoring the scale resumes each integrator from its live state.
- [ ] A switch, a vault lower and a reload dip present identically at scale 0, at scale 1 and under reduced motion.

Profile and defaults
- [ ] The Scripting surface example loads in TypeScript and its Luau mirror, and both resolve to the same profile.
- [ ] Both parsers accept each group alone, reject an unknown key at every level naming it, and reject each out-of-range value.
- [ ] Each group resolves weapon > mod default > engine on its own; a weapon setting one group keeps the mod default's others.
- [ ] In TypeScript and Luau, a weapon group of `false` turns off a channel the mod default enables, and an omitted group inherits it. `lowered: false` and `vault: false` leave the fire lockout unchanged.
- [ ] In a switch between a weapon with `lowered: false` and one with a pose, in both directions, the first stays at rest and the second plays its half. A switch from a weapon with no `viewmodel` still raises the next one from fully lowered.
- [ ] With no `viewmodelMotion` anywhere, and for a pawn with no `viewFeel`, a switch lowers to the engine pose and every other channel is exactly zero.
- [ ] The tuning payload carries no profile and its epoch is unchanged.
- [ ] A connected client whose content differs from the host's shows its own profile, with the host's durations.
- [ ] A weapon that omits `lowerMs` and `raiseMs` takes the defaults; one that authors 0 switches in the select tick.
- [ ] An NPC switching between two weapons that omit the fields takes the default lower and raise; with both authoring 0 its switch stays instant.

Signals
- [ ] On a host every signal reads the local pawn's value, and another pawn's switch, vault or reload changes none.
- [ ] On a connected client a host reload sample naming another slot is ignored.
- [ ] A predicted switch on a connected client shows the lower before the host confirms it; the archetype-fallback window presents weight 0.

### Manual
- [ ] Playtest the dev weapons: rapid switching, a switch mid-raise, a retarget, look lag, fire kick, landing, reload, idle. Settle the duration defaults, the engine lowered pose and the dev content strengths.
- [ ] The same with reduced motion on, on a vault with `allowFire` false and true, and in a mod with no `viewmodelMotion`: each reads as its automated rows describe.
- [ ] NPC weapon switches under the new default still read right.
- [ ] A co-op client at realistic latency, including a refused switch and a late reload dip.
- [ ] `docs/scripting-reference.md` §`components.weapon` covers `viewmodelMotion`, its defaults and the duration defaults, and every command and path in it works from an SDK bundle.

## Path
Non-binding. Derivation is in `research.md`.
- **Shape chosen:** a procedural layer between placement and the draw, fed by a signals read point. **Strongest rival:** two briefs, switch presentation then the other channels. Rejected: the final shape is settled, and both halves share one seam and one SDK, parser and docs pass. The phases below keep what the split would buy.
- **Phase 1, switching:** the main.rs split, the shared presented-weight helper, the duration defaults, lower/raise, the vault lower, and the `lowered` and `vault` groups. **Phase 2, the rest:** reload dip, look lag, both kicks, idle drift and their groups.
- **First slice:** extract the presented-weight helper with `view_feel::pose::tests` green, then drive the switch lower through it on a connected-client harness. That falsifies the two riskiest assumptions: the helper's cut along `VaultWeights`, and a predicted switch presenting smoothly from tick-only timers.
- **Seams.** `viewmodel_camera_space_transform` and its call in `redraw` (frame_loop/mod.rs), where the view-feel scale is in scope. `local_viewmodel_asset` yields the weapon entity there only for a weapon with a `viewmodel`, so read weapon state from the inventory's active weapon. `vault_row::advance` returns weights before any values are known, so its timing (join ramp, rewind, release, hold, max on overlap) moves into one helper in view feel that the pose row, switch lower, vault lower and reload dip share. Ledge focus and the pose row's value blend stay with the pose row. The weapon can reuse the pose row's smoothstep envelope. `VaultViewInput::presented` is the precedent for presenting a tick timer with alpha (`research.md` §Presented switch progress).
- **Inputs.** `view_feel_driver` returns nothing for a pawn with no `viewFeel`, and the presented vault is built inside it; the layer needs its own driver. `vault_blocks_fire` is the gate to mirror; it is not a `WieldableState`.
- **Profile plumbing.** `resolve_weapon_placement`, `defineWeaponPlacement` and `defaultWeaponPlacement` are the precedent to investigate, not a mandate: placement resolves whole and rides tuning, this resolves per group and stays local. Both parser twins deserialize the weapon with serde (`weapon_descriptor_from_js`, `weapon_descriptor_from_lua`), so one serde default fn sets the durations. `WieldableTuningPayload::weapon_descriptor()` is a struct literal that will need the new field as `None`, so the layer cannot read the profile from a client's weapon entity.
- **Default change fallout.** Tests that assume a same-tick switch; the "defaults to 0" text in `crates/sim/src/scripting/primitives/mod.rs`, both SDK type files and the typedef fixtures.
- **Not verified:** that a shot event reaches the frame exactly once through every reconcile path; how look lag excludes carry yaw (input deltas, or presented aim less carry).
- **Split first**, behavior-preserving, own commit: move the viewmodel transform functions out of main.rs before extending them. New layer code goes in its own modules, not into frame_loop/mod.rs or view_feel.rs.
- **Housekeeping:** the "intentionally has no weapon entity" comments on `collect_viewmodel` and `viewmodel_asset_for_archetype` are stale outside the fallback window.

## Open questions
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
| groups | snake_case fields | `"lowered"`, `"vault"`, `"lookLag"`, `"fireKick"`, `"landingKick"`, `"reloadDip"`, `"idleDrift"`; each a table or `false` | same | same | n/a |
| group fields | snake_case fields | `"positionFromCenter"`, `"rotation"`, `"easeIn"`, `"easeOut"`, `"yaw"`, `"pitch"`, `"settleRate"`, `"tension"`, `"frequency"` | same | same | n/a |

TypeScript and Luau both ship; `research.md` §Scripting surface in Luau mirrors the whole example. **Wire format:** none added. No binary or PRL surface changes, and `WIRE_VERSION` and the tuning epoch stay.
