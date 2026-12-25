# E21--weapon-clips-and-hands: research

Read at e92444bcd. Facts are named by symbol or doc section. Nothing here was run: no build, test or engine session.

## Verified facts

Animation state and sampling
- `MeshAnimation` (entities `components/animation`) holds one current state and one previous state for a fade, with `entered_at`, `rate`, a rebase pair and `switches`. It has no layers. `AnimationState` holds `clip`, `loop`, `crossfadeMs`, `interrupt`, `travelSpeed`, `maxPlaybackRate`, `scaleWithSpeed`, `playbackRate`. `DEFAULT_CROSSFADE_MS` is the omitted-fade default.
- `animate_entity` (`crates/sim/src/scripting_systems/mesh_anim.rs`) turns a `MeshAnimation` and a time into a sample; it needs no registry. `MeshSampleParams` (`crates/model`) carries one primary `ClipSample` and one optional `MeshFade`. `rigid()` names no clip.
- `sample_instance` (renderer `mesh_pass/pose.rs`) fills the palette. A primary clip that does not resolve, with no pose stack and inputs, writes identity per joint. So a skinned viewmodel under `rigid()` draws in bind pose (read, not run).
- `PoseModifier` has `AimPitchBend`, `UpperLowerSplit` and `FootIk`; `apply_pose_modifier_stack` runs them in list order over local transforms. `solve_two_bone` is private, positional, clamps reach to an annulus, returns `Failed` on degenerate lengths and takes no pole. `orient_foot_local` aligns a foot to the ground normal. `PoseInputs` (foundation) is `Copy`, holds aim, heading and foot probes, and has no hand target.
- Pose masks load from node `extras.poseMask`: `aimSpine`, `upperBody`, `lowerBody`, `legL`, `legR`, `footL`, `footR`, and indexed leg names. `legL` tags the upper and lower leg, `footL` the foot. The split modifier exists only when both body masks are non-empty.
- `sample_modified_world_pose` (postretro `frame_systems/attachments.rs`) samples a holder's modified pose on the CPU to place attachments; `SocketPoseResolver` serves socket poses from the same store. `posed_muzzle_world` (sim) poses an NPC's tracked state clip alone, with no fade and no modifiers. The hit-zone sampler uses `animate_entity` and the unmodified pose.
- A fade that interrupts a fade starts from a pose the renderer captured. `sample_modified_world_pose` cannot see it and uses the primary pose for that window.
- `update_player_animation_locomotion` (sim `pose_inputs.rs`) runs every tick for every entity with player movement and switches to the locomotion state it selects whenever the current state differs. The other production callers of `switch_animation_state` are impact effects, the script animation reaction, the netcode client and its remote presentation, and AI apply.
- The NPC clip clock (`crates/ai/src/clip_clock.rs`, `clip_clock/wield.rs`) advances by tick time times the mesh's `rate`, which `update_brain_animation_playback_rates` set through `stride_playback_target`. `wield_event` reports the `swap` event as unavailable, pending or reached, and the lower's timer is the fallback.

Clips, events, sockets
- `ClipEvent { name, time }`; `read_clip_events` accepts `end` and drops it (test `read_clip_events_loads_name_and_time_and_ignores_span_end`). A malformed list warns and the clip loads with no events. Names are unique per clip and identifier-shaped; time lies within the clip. `AnimationClip::event_time` is the lookup, called only by the NPC clip clock.
- `SocketBinding` is `SkinnedJoint` or `RigidRest`. Node extras the loader reads: `socket`, `hitZone`, `poseMask`, `mount`; document extras: `clipLibrary`; animation extras: `events`. The loader takes one mesh per glTF. `MAX_JOINTS` bounds a skeleton.
- `derive_root_motion` removes the net X and Z travel of a skeleton's root joint from every embedded clip and keeps Y. A `draw` keyed on the root would end off its rest.
- On a model with no skin, `parse_clip` skips every channel, yet the clip still loads by name with no length.

Weapon state
- `WieldableState`: `Idle`, `Charging`, `Executing`, `Reloading`, `ShellLoading`, `Lowering`, `Raising`. `WeaponComponent` keeps `state_total_ms`, `state_remaining_ms` and `state_elapsed_sub_ms`. `transition_wieldable_state` (sim `weapon_stage/state.rs`) is the one dispatch: a per-shell reload restarts its timer per shell, fire cancels `ShellLoading` but not `Reloading`, and a lower begun from any state cancels what ran. `Lowering` never exits on expiry: a remote pawn holds there until its repoint.
- The host runs no `Raising` state for a client's pawn; `RaiseGate` and `PendingLower` (netcode `host_switch_timing.rs`) hold the mirrored switch.
- Reload sounds come from the `reload_started`, `reload_shell_loaded` and `reload_completed` edges (`sound_events/descriptors.rs`, `client_reload.rs`); a client derives its own in `observe_client_weapon_edges`. The host also plays a remote pawn's edges at that pawn: `TickEvents::reload` merges them and no filter drops them. `audio.md` rules out other players' movement sounds only.
- A death or respawn cancels an activation only (`cancel_activation`). A reload, shell, lower or raise runs on through it.

Wire
- `WIRE_VERSION` 48, `SNAPSHOT_VERSION` 30, tuning epoch 20. A pawn's entity record carries its transform, `PlayerMovementState`, `WireMeshAnimationState { current_state }` and, with a presence flag, `active_weapon_archetype`; NPC records carry `npc_equipment` the same way. Both exist on `FullBaseline` and `Delta`.
- `WeaponCueKind` is `Activate` or `Impact`. A cue is reliable, carries its host tick, and skips the firing owner. `networking.md` §Presentation events vs. replicated state: a late joiner gets no replay.
- `ReplicatedWeaponProjection` (sim `weapon/client_pull.rs`) is owner-private: cooldown, magazine, reserve, reload progress and active flag, heat and cell, each per slot. No reload duration is among them.
- So an observer learns nothing of another pawn's reload, lower or raise, nor any duration or progress. Fire reaches it as an Activate cue, and the archetype flip is the only trace of a switch.
- Snapshots leave every second tick (`host.rs`). A client applies a pawn's archetype, and so its mounted weapon, when the snapshot arrives, ahead of the render tick; NPC equipment is queued to its tick (`client/enemy_presentation.rs`).

Draw path
- `collect_viewmodel` (postretro `frame_systems/mesh_render.rs`) emits one instance with `MeshSampleParams::rigid()`, no pose inputs, no capture, `resample: false`, the key `Attachment { holder: weapon_seed, attachment_index: usize::MAX }`, hidden from the mirror, with no attachments and no shadow.
- `MeshPaletteCacheKey` is `Entity`, `Attachment { holder, attachment_index }` or `Ghost`; none names the model. `SnapshotStore` keys fade snapshots by a bare seed, and the client's archetype-fallback viewmodel uses the pawn's id as its seed.
- `plan_mesh_frame_plans` admits each priority's world instances before that priority's viewmodel instances. `holder_group` makes consecutive instances with one holder and plan a single atomic admission. `MAX_PALETTE_ENTRIES` bounds the frame.
- Nothing culls the viewmodel plan by bounds (read, not run). Bodies out of view skip pose sampling and distant ones thin it.
- `ready/E20--scripted-run-capture` records the viewmodel pass through `collect_viewmodel` at zero view-feel offsets, opt-in per capture.

Content
- `content/dev/models/cyberpunk_weapons/` holds c4, grenade, grenade_launcher, melee_baton, pistol, revolver, rifle, rpg, sci_fi_weapon, shotgun, smg and sniper. Each `model.gltf` is one rigid mesh with no skin and no clip. All but c4, grenade and melee_baton carry a `muzzle` socket on a child node; none has a grip socket. Pistol, rifle, rpg, sci_fi_weapon, shotgun and smg also hold an `exo_red.gltf` mount bake.
- `clip_libraries/mixamo_rifle` includes `idle`, `idle_aiming`, `idle_crouching_aiming`, `firing_rifle` (event `kick`) and `reloading` (event `swap`). It has no draw or holster clip. `exo_red`, `limitator`, `rodin_sci-fi_trooper_m` and `cyberpunk_warrior_f` name it as their `clipLibrary`.
- Those four characters carry `hand_l` and `hand_r` sockets on the hand joints and tag `upperBody`, `lowerBody`, `aimSpine`, legs and feet. `exo_red` and `limitator` have finger joints; the other two do not.
- `content/dev/scripts/player.ts` declares only idle, walk, run, crouch and jump states on `exo_red`, which is `shadowOnly`. `equipment-surface.ts` plays `reloading` as `draw_rifle` in a `wield` activity with `at: "swap"`. `reference-rifle.ts` sets `reloadStart` and `reloadComplete` sounds.
- Licences: `exo_red/license.txt` (Mixamo terms: use in projects, no redistribution of raw assets) and `cyberpunk_weapons/rifle/license.txt` (itch.io pack: personal and commercial use, no redistribution of raw assets). Edited copies in dev content stand as the originals do; SDK bundles ship no game content.

Earlier plans
- `done/E21--character-weapon-mounts` and `done/E21--bone-sockets-attachments` list hand IK onto a prop as a non-goal, and the first names a later `grip_l` socket. This brief keeps third-person hand IK out.
- `done/E10--npc-equipment-sets` made the `wield` clip's event time the hand swap.

## Corrections to the seed
- Its list of dev viewmodels named only the weapons with a mount bake. The folder holds every weapon listed above.
- It left open whether any runtime path plays a weapon clip on a player body. None does: the locomotion selector re-selects every tick, and no other caller targets a pawn with a weapon state.
- It left open what a remote pawn's replicated state carries. Only `active_weapon_archetype`, as above.
- It left open whether built-in arms and a shared arms model compose in one draw. They need not: built-in arms are joints of the weapon's own single mesh, and shared arms are a second viewmodel instance.
- It placed `animate_entity` loosely; it lives in `crates/sim`.
- Confirmed unchanged: the rigid viewmodel collect, the model-less palette key, the dropped `end`, the private solver, the Mixamo clips and their events, the finger joints.

## Derivation

### Layers, and what must not change
One action layer is the least that meets the ruling. The base layer is today's fields untouched, so everything that reads them keeps its contract: the locomotion selector, the replicated state name, the switch count the NPC clock uses to see foreign switches, `animate_entity`, hit zones and the NPC muzzle pose. The layer's mask is the `upperBody` tag set the waist split already requires, so no new tag is needed for bodies. Composing before the modifier stack keeps aim bend, the split and foot IK acting on the final pose. The two samplers that feed drawing, the renderer's and the attachment resolver's, must compose alike or the mounted gun leaves the hand.

Hit zones stay on the base layer because hit-zone authority is an Epic 21 non-goal, at the cost of arm zones that trail a reload by the clip's arm motion. Player fire origins come from the eye, so no muzzle question arises for pawns. For NPCs the question would arise, which is one reason their bodies stay off the layer.

### What observers are told
Deriving fails: reload lives in owner-private slots, and a lower shows only when the archetype flips at its end. The least addition is one small state on the pawn's record: kind, start tick, latched duration. As state it reaches a late joiner in the baseline and repairs itself after loss. Fire stays on the existing Activate cue: it is frequent, already tick-stamped, and a missed fire clip is short. Start tick plus duration gives any peer the phase with no progress stream. The record changes only when an action starts or ends, so its cost is a few bytes per action; per-shell reloads are the worst case and are measured.

For a client's pawn the host has no raising state, but it has the mirrored lower and, after the stat-driven brief, the declared lower and raise. The record's ticks are host ticks: the tick the host began the mirrored lower, and the tick it repointed.

### Fitting, and who knows a duration
The stat-driven start rule already settles who latches what. A host knows every duration when the action starts. A connected client latches its own lower and raise at the press and predicts both. It never learns its reload duration today: only progress samples reach it. The record gives it the duration, so the clip paces exactly; it still starts about one round trip late, which the owner accepted.

Deriving clip time from the state timer, and not from a clock that integrates, removes drift between the clip and the lockout, makes late-join phase a subtraction, and makes capture deterministic.

On the owning client the record and predicted state can disagree for a round trip. Predicted state wins until the host refuses it. One danger is a stale reload record restarting a clip the client already cut by a switch or a shot; identity by start tick handles the same record, and the host's answer to the cutting input handles a shell it began before that input applied. The opposite danger is a cut the host never made. A client holds no reload state, so until the reload flag reaches it, it fires on and does not block its own switch. A refusal brings the clip back. The answer is the reliable switch or activation outcome. The acked command tick is not one: the host resolves the tick first, then may hold the input behind an older start, a due press, a live execution or its recovery (`command_queue/switch_lane.rs`).

### NPC wield at switch speed
The host clip clock advances by the mesh rate, so multiplying the `wield` state's rate by the latched switch speed moves the `swap` event and the drawn clip together. A client derives NPC rates from its own descriptor, and a `weaponSpeed.switch` expression is host-only, so the scale must cross. One float on the animation-state record is the least. At scale 1 nothing changes. The cheaper rival, drawing the client's clip at rate 1 and swapping the mount at the replicated equipment tick, shows the hand swap ahead of the clip's mark at any speed above 1.

### Viewmodel draw path
A skinned weapon needs its sample from the action state, a resample each frame while a clip plays, and a fade key no world entity shares. A second model needs its own palette key, since the key omits the model. Joint cost is small against the frame budget: a weapon has a few joints and arms cut from `exo_red` keep two arm chains and their fingers. Planning the viewmodel first costs nothing on a normal frame and keeps the player's own hands when a flood fills the palette. The arms use model materials as any model does; nothing new is needed there (inferred from the shared pipeline).

Grip poses must be known before the arms are sampled. The attachment resolver already samples a holder on the CPU to place props, so the weapon's posed grip joints can be read the same way and passed to the arms as hand targets in the arms model's space.

### Hand IK
The leg solver gives position only. Arms need more. Orientation: the palm frame is set equal to the grip frame, which also fixes the convention third-party weapons and arms meet on. Pole: keeping the bend plane of the arms' own `hold` pose needs no authored data; an authored pole is the fallback if playtest shows elbows flipping. Reach: clamp, never stretch. Release: a span on the weapon's clip, which gives parsed spans a reader in this brief. Fingers are not solved; they hold the arms' `hold` clip.

Palm sockets are leaf joints because a socket in a skinned model must be a joint, and a rig's hand joint frame is not a palm frame. The solve runs in the arms model's space with both models under the same post-placement offsets, so the motion layer cannot change it.

### Effects from clip events
An activation's `emits` names reactions that run on every machine that presents the shot (`ActivationEmits`). A clip mark is different: it belongs to one view. The presentation commands (`playSound`, `rumble`, `flashScreen`, `vignette`, `screenShake`) act on a player's own screen and controller, so a body event running one would shake every observer. No reaction draws a particle or a prop at a point, so nothing suits a body event yet. Those commands may carry `audience: "everyone"`, or a subject such as `on.player`, and a clip mark ignores both: each machine plays its own view. An activation's dispatch skips a subject token with a warning, so the clip path needs its own audience rule.

### A client's own body
`apply_local_weapon_attachments` (netcode `weapon_mounts.rs`) mounts the replicated weapon on the client's own body. If that body followed predicted actions, its shadow would play `draw` with the outgoing gun in hand. The record keeps clip and mount together, one round trip late in shadows and mirrors only.

### Motion-layer handover
The motion layer resolves each group alone, so each action hands over alone. The test is "this weapon's view entry for the action resolves", which makes a missing clip fall back to the stand-in and keeps the lockout visible. The vault lower has no clip to hand to. Fire is not in the owner's list: the kick is scaled view feel and a clip is not, so they compose unless the author turns the kick off.

An `idle` that dropped out during an unauthored action would snap the gun at every reload and drop a partner's gun arm at every switch, so it holds under the stand-in.

### Events and sounds
One rule covers every case: fire what the clip time passed since the last evaluation. Fitted clips can pass many events in one step when the duration is short; loops wrap; cuts stop the window. Reload sounds have two possible sources per weapon, clip marks and state edges, so exactly one plays: marks where the view's reload clip has a sound that can play, edges otherwise. The host has the same choice for a client's pawn, made on the body entry: it hears those edges today, and dropping them would silence every weapon with no marked body reload. A pawn is heard from one place per machine: its view locally, its body elsewhere.

## Dev fixture
- The dev player declares `rifle_hold`, `rifle_fire` and `rifle_reload` on `exo_red` from the library's `idle_aiming`, `firing_rifle` and `reloading`. Until real clips exist, `rifle_draw` and `rifle_put_away` reuse `reloading`, as `equipment-surface.ts` does for its draw, so both show in play.
- The reference rifle carries the Scripting surface example's `clips`, plus body `draw` and `putAway`; the shotgun, a per-shell weapon, shares the body entries without draw or put-away, so absent actions are exercised too; the pistol stays rigid with no `clips`.
- The dev player carries `arms`.
- An NPC with a `wield` activity timed by `swap` and a `weaponSpeed.switch` other than 1.
- Tests build their own small skinned models with events, spans, grips and palms, as the loader tests already build fixtures.

## Art
The dev assets are ready for integration. The model loader resolves their clips and sockets. A Blender preview shows their motion. In-engine proof remains open.

- Third person uses the Mixamo clips above.
- `content/dev/models/cyberpunk_weapons/rifle/view.gltf` is skinned, with travel keyed below the root and the magazine on its own joint. It carries `idle`, `fire`, `reload` and `draw`, both grips, `mag_out` and `mag_in` events, and a `release_l` span. The left grip follows the magazine. The `fire` clip leaves kick to the motion layer. The existing rigid `model.gltf` remains the pickup model.
- `content/dev/models/exo_red/arms.gltf` has tagged arm chains, palm leaf sockets and a looping `hold` clip. Its placement in the examples fits the rifle's existing `reference-rifle.ts` placement.
- `sounds/weapons/rifle_mag_out` and `sounds/weapons/rifle_mag_in` supply the reload marks. Their source credits are in `content/dev/sounds/weapons/CREDITS.txt`.

The examples show the proposed descriptors. Update the dev rifle and player scripts as part of this brief. Regenerate the models with `tools/build_dev_viewmodels.py` as described in `tools/README.md`.

Polish, not needed for proof: clips for the other weapons, a `putAway` clip, body draw and put-away clips, a crouched reload, per-weapon finger poses.

## Scripting surface in Luau

```luau
local UI = require("postretro/ui")

-- Runs on the reloading player's machine alone.
local magSeated = defineReaction("magSeated", UI.rumble(0.3, 60))

-- Body entries name states on the wielder, so every rifle can share them.
local rifleBody = {
  idle = { state = "rifle_hold" },
  fire = { state = "rifle_fire" },
  reload = { state = "rifle_reload", events = { swap = { sound = "weapons/rifle_mag_in" } } },
}

local rifle = defineEntity({
  canonicalName = "rifle",
  components = {
    weapon = {
      --[[ … ]]
      viewmodel = "models/cyberpunk_weapons/rifle/view.gltf",
      clips = {
        view = {
          idle = { clip = "idle" },
          fire = { clip = "fire", crossfadeMs = 0 },
          reload = {
            clip = "reload",
            events = {
              mag_out = { sound = "weapons/rifle_mag_out" },
              mag_in = { sound = "weapons/rifle_mag_in", emits = "magSeated" },
            },
          },
          draw = { clip = "draw" },
          -- No putAway: the motion layer's lower plays.
        },
        body = rifleBody,
      },
    },
  },
})

local player = defineEntity({
  canonicalName = "player",
  components = {
    --[[ movement, inventory, … ]]
    arms = {
      model = "models/exo_red/arms.gltf",
      placement = defineWeaponPlacement({ positionFromCenter = { up = -0.25 } }),
    },
    mesh = {
      model = "models/exo_red/model.gltf",
      animations = {
        idle = { clip = "idle", loop = true },
        --[[ locomotion states … ]]
        rifle_hold = { clip = "idle_aiming" },
        rifle_fire = { clip = "firing_rifle", crossfadeMs = 40 },
        rifle_reload = { clip = "reloading" },
      },
      defaultState = "idle",
    },
  },
})

return defineMod({ --[[ … ]] reactions = { magSeated }, entities = { rifle, player } })
```

## Pinned orderings
Acceptance rows cite these by id.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | Several events of one clip inside one evaluation step | step start, events a then b by clip time, step end; also an action shorter than a tick | a then b, once each, in that step; an event at 0 fires on the start step, one at the clip's end on the completing step |
| P2 | A looping `idle` wraps inside one step | event before the wrap, wrap, event after it | Both fire once, in that order; the next pass fires each again once |
| P3 | Fire cancels a per-shell reload | shell begins, an event passes, fire, a later event's time | The passed event sounded once; `fire` starts on the fire tick; the later event never sounds; each earlier shell played the clip and its events once |
| P4 | Switch pressed mid-reload | reload begins, press, a later reload event's time | The reload clip is cut on the press tick; its later events never sound; `putAway` or the procedural lower starts from the current pose |
| P5 | A zero half of a switch | press with lower 0 and raise above 0; lower above 0 and raise 0; both 0 | First: no `putAway` frame or event, `draw` in full. Second: `putAway` in full, the new weapon appears in `idle`. Third: neither clip, neither's events |
| P6 | Reload speed changes | reload A begins, change, A ends, reload B begins | A's clip and events keep A's latched pace; B plays at the new one |
| P7 | A client joins while a pawn reloads | host reload begins, events a and b pass, client baseline, render clock names a tick, event c | The body shows the phase its tick implies from the first drawn frame; a and b never sound; c sounds once. Before the clock names a tick, phase is measured from the carrying snapshot's tick |
| P8 | A shot and a fitted action on one pawn, seen by an observer | cue tick before, equal to, and after the record's start tick | Before: `fire`, then the record's action cuts it. Equal: the record's action shows. After, the record having cleared on or before the cue's tick, as when fire cancels a shell: `fire` shows. A cue older than the join is never replayed |
| P9 | The owning client cuts a host-started per-shell reload, and the host accepts | host begins shell n; client predicts a shot or a switch; record for shell n arrives; host begins shell n+1 before the input reaches it; that record arrives; the host processes the input | The clip for n is cut at the prediction and neither record restarts it; a reload the host begins after processing the input plays |
| P10 | The host refuses a predicted switch | press, predicted `putAway` runs, refusal arrives before the predicted repoint | The clip is cut and fades to the record's action where one runs, else to `idle`; no later event of `putAway` sounds; no `draw` plays |
| P11 | A remote client's switch as peers see it | host begins the mirrored lower, lower's duration passes, repoint, raise gate ends; with a re-target mid-lower; with a resync | Record: put away from that tick over the declared lower, held on its last frame until the repoint, then draw over the declared raise, then none. A re-target leaves the put-away running. A resync records neither |
| P12 | An action is cut inside a release span | span begins, hand reaches `hold`, action cut, fade ends | The hand returns to its grip over the fade with no step; a span that runs to the clip's end has the hand on the grip at the last frame. A weapon change inside the span carries nothing over: each hand starts on the new grip, or in `hold` |
| P13 | An NPC `wield` under a switch speed | activity begins and latches speed s, speed changes, `swap` time over s passes; or the NPC leaves the activity first | The event ends the lower at its clip time over s; the change moves nothing; leaving first ends the lower on the composed timer. The client draws at the replicated scale, held past the swap until the NPC leaves the activity |
| P14 | Hot reload mid-action | action begins, reload renames or removes its entry, state ends | Renamed: the new clip continues at the same progress and ends with the state; `fire` and `idle` keep their elapsed time. Removed: the action ends at once; `idle` or the rest pose shows, with the stand-in over it in the view. The latched duration never changes |
| P15 | A switch between weapons with different halves authored | outgoing has `putAway` only, incoming none; outgoing none, incoming `draw` only; each reversed | Each weapon plays its own half: a clip where authored, the motion layer's lower or raise where not; the motion layer presents no weight for a half a clip plays |
| P16 | Lifecycle meets a running action | reload begins, then drop, level install or pawn change; reload or switch begins, then death or a downed state, then respawn or revival; pickup; switch | Drop, level install and pawn change end the action and clear the record on the next snapshot. Death, a downed state and a respawn leave the clip at the phase the weapon state has reached, with no event twice. In the view a new weapon shows on its pose with no fade; a body fades |
| P17 | The archetype flip arrives before the tick it belongs to | snapshot with the repoint and the draw record arrives; presented tick is still inside the lower; presented tick reaches the repoint | The outgoing weapon and its put-away draw until the presented tick reaches the repoint; the mount, the resolved entries and `draw` change together on that frame |
| P18 | An action completes between two evaluations | evaluation before the clip's end; the end; the record cleared or replaced, the next shell begun, or a switch pressed on the completing tick; next evaluation | The owed events fire once, in order, ahead of the next action's; an action replaced before its duration ran out fires none of them |
| P19 | The render clock starts behind the held pose | record held at the carrying snapshot's phase; event c passes; clock names a tick before c, or before the record's start; clock passes c | c sounds once; before the record's start the base pose shows; the action plays from its start tick with no second start |
| P20 | The clear lags the shot that caused it | record for shell n begins; cue at tick t after it; the clearing snapshot is stamped t+1; or a cue from before the record's start arrives after it | First: `fire` starts with its sound and shell n's clip does not resume at t or t+1; a record that starts later plays. Second: the sound plays and the running action is not cut |
| P21 | A fade interrupts a fade | action A fading in, action B begins, B's fade ends | The pose moves from the drawn A-in-progress to B with no step; the mount and the palms match the drawn pose on every frame of both fades |
| P22 | The scale changes inside one running state | NPC already in the state a `wield` names, `wield` begins at speed s; or a re-target mid-lower after the speed changed; swap; a second `wield` in the same state at speed s2 | The clip never restarts for a scale change; the re-target keeps s; host clock and drawn clip agree at each presented tick, so the hand changes on the drawn mark both times |
| P23 | The host refuses the input that cut a reload | host begins a magazine reload; client, not yet told, predicts shots, or predicts a switch that `blockDuringReload` refuses; record arrives; refusal arrives | Under predicted shots the clip shows when the record arrives, and events already passed fire then, once. Under a refused switch it shows at the refusal, and events already passed never fire. In both it plays from the phase the record implies, ends with the reload, and fires each event still ahead once |
| P24 | A new action reaches a peer after it began | host action begins with an event at time 0; its first snapshot is stamped a tick later, or is lost and the next arrives; a joiner's baseline comes at the same moment | A peer already showing the pawn fires the event once, on arrival; the joiner does not |
| P25 | The host has seen the cutting input but not settled it | client cuts a reload with a switch or a shell-cancelling shot; the host resolves that command tick but holds the input behind an older start, a due press, a live execution or its recovery; snapshots ack the tick and still record the reload, a first reload record or the next shell's; the host accepts, or refuses | Until the answer the predicted state shows: no reload clip and no reload event, whatever the acked tick says. Accepted: the record stays cut, and a reload the host begins after applying the input plays. Refused: it shows at its current phase and fires only what lies ahead |
| P26 | A shot cue meets the wrong drawn weapon | weapon A lowers, repoint to B with raise 0, B fires and hits the watcher; the cue presents while A's put-away is drawn; or A fires, repoint, B is drawn idle, A's cue arrives | First: the shot sounds, A's put-away plays on to the repoint, and no weapon plays `fire`. Second: the shot sounds and B stays in `idle` |
| P27 | The refusal arrives after the predicted repoint | press, predicted `putAway` ends or is 0, the new weapon's `draw` begins, refusal arrives | `draw` is cut and its later events never sound; the old weapon shows at once with no fade, on the record's action where one runs, else on `idle`; events already fired do not repeat |
| P28 | A weapon change with no `draw` record | a running put-away or reload is drawn; a snapshot carries a new weapon, or none, and no action (raise 0, resync, drop, pickup); or two such changes arrive before the first is presented | The drawn action and weapon hold until the presented tick reaches each change, then both change on that frame, in order |
| P29 | A completed action measured from its record | 500 ms reload begins on tick T and ends on T+29; or 320 ms shells, each spanning 19 ticks; the record is cleared or replaced on the ending tick | On every peer the action counts as run out, and its owed events fire once, a mark at the clip's end included. An action ended two or more ticks before its duration counts as cut |
| P30 | The host reloads a weapon the client does not hold | client holds B, host's active slot is A; reload pressed; record arrives; resync settles | The view stays on B's own action, silent; B's `reload` never plays for A's reload |
| P31 | An action ends inside an emitted reaction's `wait` | event passes, its first steps run, the action is cut, the weapon changes or the player dies, the wait ends; or the level changes first; or the next shell passes the same mark first | The later steps land once; on a level change they never land; the second mark runs its steps before the wait and adds no second tail |
| P32 | A flinch interrupts a scaled `wield` | `wield` at speed s, a hit switches the state before `swap`, the activity continues | The flinch plays at its own rate everywhere; the lower ends on the composed timer; the scale never applies to a state the `wield` did not name |
| P33 | A switch back to a weapon a resync left mid-reload | reload runs, resync to another weapon, switch back, raise gate opens and ends | `draw` shows while the raise runs; a reload still running after it shows at the phase its timer has reached, with only the events ahead |
