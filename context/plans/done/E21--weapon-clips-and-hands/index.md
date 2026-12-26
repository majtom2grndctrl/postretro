# E21--weapon-clips-and-hands

Brief · resumable · Epic 21 · reads: `context/lib/entity_model.md` §Components (Weapon vocabulary, Weapon mounts), §7b, §7c · `context/lib/rendering_pipeline.md` §9 (Pose sampling, First-person viewmodels) · `context/lib/resource_management.md` §7 · `context/lib/networking.md` §Wire/codec invariants, §What gates, and what replicates instead, §Presentation events vs. replicated state, §Host-side remote-pawn presentation, §Version gates · `context/lib/audio.md` §4 · read at e92444bcd

**Sequence:** second stride of Epic 21's weapon-animation sequence (roadmap §Weapon Animation). It builds after `viewmodel-motion-layer` and `E16--stat-driven-weapon-timings` land, and their Decisions are contracts here; `E16--melee` builds on its spans and tick-derived clip time. `ready/E20--scripted-run-capture` shares the viewmodel collect seam. `research.md` pins the orderings (P rows) that Acceptance cites.

## Problem
Requested capability (owner, 2026-12-20): authored weapon animation in both views. Today the first-person weapon draws as one rigid mesh, no weapon has a clip, and no first-person arms exist. A player's third-person body plays only locomotion: the engine re-selects a locomotion state every tick, and observers are told nothing about another player's reload, lower or raise. Melee has no clip to time a swing on. When this is done, one animation system plays a weapon's idle, fire, reload, draw and put-away clips in both views. Every peer, a late joiner included, sees a player's upper body reload, fire, raise and lower over running legs, at the right point in the clip. In first person the same actions play authored clips where a weapon has them and the motion layer's procedural motion where it has none, and one arms model per character grips the weapon by IK. An NPC's draw clip also plays at its switch speed, which `E16--stat-driven-weapon-timings` left to this work.

## Decisions
- **One system, both views** (owner, 2026-12-20). One brief, so the layers are proved by both consumers before melee rests on them.
- **Weapon actions** (session). Here an action is one named below, never a weapon's `primary` or `secondary`. The weapon's state picks it, for both views:

  | Action | Plays | Length |
  |---|---|---|
  | `putAway` | while lowering | fitted to the latched lower |
  | `draw` | while raising | fitted to the latched raise |
  | `reload` | while reloading; once per shell while shell loading | fitted to the latched reload, or shell |
  | `fire` | from each shot | the clip's own, at rate 1; the next shot restarts it |
  | `idle` | otherwise, charging and activation waits included | loops, at rate 1 |

  A fitted action cuts `fire` and `idle`; `fire` cuts `idle`. While an action has no entry, `idle` plays (owner, 2026-12-21). With no `idle` either, the view draws the model's rest pose and the body its base layer. The motion layer's stand-in plays over whichever the view shows.
- **The weapon state ends an action; a clip never does** (owner, 2026-12-20: art never changes balance). A fitted clip stretches to its latched duration, so a stat that speeds the action speeds the clip, and a change mid-action moves nothing. A state that ends early cuts its clip. A latched duration of 0 plays no clip and fires none of its events.
- **Clip time runs on the game tick, with a playback rate** (owner, 2026-12-20). A fitted clip's rate is implied by its latched duration (owner, 2026-12-21): its time is its length times elapsed over that duration, from the state's own timer, presented between ticks with frame alpha.
- **Layers** (owner, 2026-12-20; the shape is session). A mesh gains one *action layer* over today's animation states. Those become the base layer and keep every reader they have, among them the locomotion selector, the replicated state and the NPC clip clock. The action layer holds one state or none, over the joints tagged `upperBody`, or every joint on a model with no such tag; a viewmodel has no base layer, so its action is its whole pose.
- **Who reads the composed pose** (session). Layers compose before the pose modifiers, whose order is unchanged, and mounts follow the drawn result. Hit zones and the NPC muzzle pose keep reading the base layer unmodified: `entity_model.md` §7c asks each new arm motion to decide, and hit-zone authority is an Epic 21 non-goal.
- **Fades** (session, except as tagged). A change of action fades over the incoming entry's `crossfadeMs`, a restarted `fire` and the next shell included (owner, 2026-12-21), and an action that ends with none after it fades out over its own. In the view, a weapon that appears, by switch, pickup or spawn, starts on its pose with no fade: the model changed on that frame. A body keeps its model, so there every change fades (owner, 2026-12-21), except on the frame a peer first draws it.
- **The link** (session). A weapon's `clips` block names one entry per action for each view, all optional: a `view` entry names a clip in the weapon's own viewmodel, a `body` entry a state the wielder's `mesh.animations` declares. A character opts in once, by declaring the states and marking their clips with the event names the weapons use, and every weapon of that kind shares them. The action layer reads only that state's `clip` and `crossfadeMs`.
- **Where the link lives** (session). On the weapon, whose handling and sounds it describes; a mount belongs to the wielder (`entity_model.md` §Components). `clips` is presentation: each peer resolves it from its own content by weapon archetype, and it never enters the tuning payload.
- **Body actions are for player pawns** (session), a further exception to the rule that weapons don't branch on actor kind (`entity_model.md` §Components, Weapon vocabulary). An NPC's graph already plays its fire and `wield` clips on the base layer, and a second clip source would move the drawn gun off the posed muzzle. Only the driver is gated; the layer works on any mesh.
- **Who knows an action, and when.** Each peer draws a pawn from the best source it has:

  | Drawn pawn | Lower, raise | Reload | Shots |
  |---|---|---|---|
  | Local view and body, host or single player | local state | local state | local shot events |
  | Local view, connected client | predicted state | the record, about one round trip late | predicted shots, never a reconcile replay |
  | Local body, connected client | the record | the record | predicted shots |
  | Another pawn, on a client | the record | the record | the Activate cue, at its host tick; one later than the running record's start ends that record's action for good (owner, 2026-12-21) |
  | A client's pawn, on the host | the values the host puts in the record | same | that pawn's shot events |

  A connected client's own body, seen in its shadow and in mirrors, follows the record because it mounts the replicated weapon, never the predicted one (`networking.md` §Weapon placement is content). A shot shows nothing there while a recorded action runs, or when it came from a weapon that body does not hold yet (owner, 2026-12-21).

  In the view a predicted state outranks the record, which supplies reload only. A cut the host accepts, by a switch or by a shot that cancels a shell, is final: neither the record it cut nor a shell the host began before it processed that input restarts the clip. A cut the host refuses returns the view to the record's action at its current phase, and only the events still ahead fire (owner, 2026-12-21). A shot never cuts a magazine reload.
- **The action record** (session). Each player pawn's entity record carries its running fitted action to every recipient, the owning client included: its kind, the host tick it began and its latched duration. It is state, not a cue, so a late joiner receives it and no end message can be lost; a cleared record ends the action. The host fills it from weapon state and its copy of the client's switch alone, drawing nothing.
- **Placing a recorded action** (session). A peer places the clip by the tick it presents that pawn on; where it has none (its own pawn, or before its render clock names a tick), it measures from the carrying snapshot's tick. A record that outlasts its duration holds the clip's last frame: a remote lower waits there for its repoint. A shot and a record that begin on one tick show the record's action. A pawn's mounted weapon changes on that same presented tick, on the host seat and on clients, with or without `clips`; today it changes on receipt (owner, 2026-12-21).
- **Events and spans** (owner, 2026-12-20: spans are kept, events trigger sounds and effects; the firing rules are session). A clip event may carry `end`, making it a span. Each evaluation fires, in clip order and once per pass, every event the clip time passed since the last: one at 0 on the start, one at the clip's end on the evaluation that completes it, and both sides of a loop wrap. An action cut short fires nothing past the cut.
- **Events on a late start** (owner, 2026-12-21). A peer already showing a pawn when a new action reaches it also fires, once and on arrival, the events its clip time has passed. An action that arrives behind a predicted one follows the refused-cut rule instead. A peer whose first sight of the pawn finds the action running fires only what lies ahead.
- **Sounds follow clip marks** (owner, 2026-12-20; routing is session). An entry's `events` map names a sound per event. A pawn's local view plays its view events as its own weapon sounds play today; every other peer plays that pawn's body events at the pawn, and the local pawn's own body is silent.
- **Reload keys** (owner, 2026-12-21). An entry's clip marks replace `reloadStart`, `reloadShell` and `reloadComplete` once the entry resolves and names a sound on an event its clip has: `view.reload` for the local view, `body.reload` for a client's pawn on the host. Otherwise those keys play as today, so adding a clip never mutes a weapon. A client hears another pawn's reload from body events alone. `fire` and the other keys are untouched, and events add to them.
- **Effects** (owner, 2026-12-20 and 2026-12-21). A `view` event may also name a reaction with `emits`, resolved as an activation's is. It presents on that player's machine alone, whatever audience its commands name. Its `playSound`, `rumble`, `flashScreen`, `vignette` and `screenShake` run, a `wait` step delays the ones after it, and a step that fires another reaction runs it under this same rule; any other step is skipped with one warning, so a clip never changes gameplay. A `body` event takes no `emits`: those commands act on the watching player's own screen and controller.
- **Motion-layer handover** (owner, 2026-12-20). Per weapon and per action, a resolved view entry turns off the stand-in it replaces: `draw` the raise, `putAway` the lower, `reload` the dip, `idle` the drift. Either half of a switch may be authored alone, and each weapon plays its own half. Clips play in full whatever the view-feel slider or reduced motion says.
- **What stays procedural** (session). The vault lower does, on every weapon. So does `fireKick` beside a `fire` clip: the kick is view feel, and a weapon whose clip recoils sets `fireKick: false`.
- **Skinned viewmodel** (session). The viewmodel samples its action's clip and fade each frame in place of the rigid pose, and shares no fade with a world entity. A full palette drops world instances before the weapon or the arms. A scripted-run capture with the viewmodel on draws both at its tick's clip time.
- **Arms** (owner, 2026-12-20: one shared model per character, moving with the weapon; the rest is session). A character's `arms` component names one arms model, drawn only in the local first-person view. It takes every offset applied to the weapon after the weapon's own placement, the motion layer's included, so a lower never stretches the arms. It draws while the weapon in hand has a grip socket; a weapon with none, such as one with arms built into its own mesh, or no weapon, draws no shared arms.
- **Hand IK** (owner, 2026-12-20: the weapon leads; the rest is session). Each hand's palm socket is placed on the weapon's matching grip socket, position and orientation, so a hand follows a grip that a clip moves. The elbow keeps the bend plane of the `hold` pose. A grip past reach straightens the arm toward it and stops short, one too close clamps, no bone stretches and no value is NaN.
- **Fingers and a free hand** (owner, 2026-12-20: a clip may take a hand off its grip; the rest is session). Fingers, and a hand with no grip, hold the arms model's `hold` clip. A `release_l` or `release_r` span on a view clip lets that hand go to `hold` and has it back on the grip by the span's end; an action cut inside the span returns the hand with the fade.
- **NPC `wield` at switch speed** (session; its span is owner, 2026-12-21), in place of the NPC-lower exception in `E16--stat-driven-weapon-timings`. A `wield` activity whose clip times the swap plays its state, on host and clients, at that state's rate times the NPC's switch speed, for as long as the NPC stays in the activity. The speed is the one the lower latched, so a `wield` entered mid-lower keeps it. The `swap` event moves with that rate and still ends the lower while the NPC stays; the composed timer does when the NPC leaves first.
- **Shape errors** (session) fail load in both parsers, named by descriptor and key path: an unknown key or action name, an empty name, a value the Scripting surface table does not accept, `emits` on a body event, `clips.view` on a weapon with no `viewmodel`, and `arms` on a descriptor that is not a player's.
- **Asset errors** (session, except as tagged) never fail load, because models resolve after descriptors and a peer's content may differ. Each warns once per level load, at level install or at the hot reload that brings it. A body entry and its events warn once per character and weapon instead: a loadout weapon at load, any other at first wield (owner, 2026-12-21). A missing grip alone is no error.
  - A view clip the viewmodel lacks, or any view clip on a viewmodel with no skin (owner, 2026-12-21): the entry counts as absent, so the stand-in and the sound keys return.
  - A body state the wielder does not declare, or whose clip is unresolved: the entry counts as absent.
  - An event the clip lacks, or a `release` span for a hand with no grip: that event or span does nothing.
  - An arms model that is not loaded, or lacks `hold`: no arms draw. One that lacks a side's chain or palm: that hand stays in `hold` (owner, 2026-12-21).
- **Lifecycle.** A drop, level install or pawn change ends the action and clears the record. A death, a downed state and a respawn leave it to the weapon's state, which keeps running (owner, 2026-12-21).
- **Hot reload** re-resolves entries at once. A fitted action in flight continues on the new clip at the same progress over its latched duration, `fire` and `idle` at the same elapsed time, and any of them ends if its entry is gone (owner, 2026-12-21). A body entry resolves against the states the live pawn has; an added or edited state waits for the next level load, as other `mesh` edits do (owner, 2026-12-21).
- **Hot reload of `arms`** (owner, 2026-12-21). A changed `placement` applies at once. A changed `model` waits for the next level load, and the old arms keep drawing until then.
- **First art** (owner, 2026-12-20). The dev rifle and `exo_red` arms are ready for integration (`research.md` §Art). Their runtime wiring and in-engine proof remain in this brief.
- **Names and frames** (owner, 2026-12-21). The names and the palm and grip frame in the Scripting surface and its asset contract stand as written.
- **Docs.** `docs/scripting-reference.md` gains `weapon.clips` and `components.arms`. `docs/character-animation.md` gains the asset contract below.
- **Not doing.**
  - Melee hits, combos and quick melee (`E16--melee`); holstered weapons on pawns; blend spaces and transition graphs; camera recoil.
  - Third-person hand IK: the mount poses the weapon.
  - A charge clip (session): charging shows `idle`, and glow shows charge (roadmap §Weapon Animation).
  - Start and end clips around a per-shell loop (session): the weapon state has no phase to fit them to.
  - A fire clip per `primary`, `secondary` or firing mode (session): `fire` covers every shot of the weapon.
  - Effects drawn in the world at a clip mark, such as an ejected casing: no reaction draws one yet.
  - Per-weapon finger poses (session): the arms model's one `hold` clip serves every weapon.
  - Replaying a fire clip already running when a peer joins: the clip is short, and the next shot plays.
  - The weapon's identity on a shot cue (owner, 2026-12-21). A cue names no weapon, so one that arrives before news of a switch may play the wrong weapon's `fire`; its sound is right.
  - New gameplay timed by a clip: weapon clips and their spans are presentation. Clips sit outside the co-op compatibility digest, so a client that predicts from one must close that gap first (`done/E10--clip-timed-attacks`).
  - Predicted reload on a client: its late start is accepted (owner, 2026-12-20).

### Scripting surface
```ts
import { defineEntity, defineMod, defineReaction, defineWeaponPlacement } from "postretro";
import { rumble } from "postretro/ui";

// Runs on the reloading player's machine alone.
export const magSeated = defineReaction("magSeated", rumble(0.3, 60));

// Body entries name states on the wielder, so every rifle can share them.
const rifleBody = {
  idle: { state: "rifle_hold" },
  fire: { state: "rifle_fire" },
  reload: { state: "rifle_reload", events: { swap: { sound: "weapons/rifle_mag_in" } } },
};

export const rifle = defineEntity({
  canonicalName: "rifle",
  components: {
    weapon: {
      /* … */
      viewmodel: "models/cyberpunk_weapons/rifle/view.gltf",
      clips: {
        view: {
          idle: { clip: "idle" },
          fire: { clip: "fire", crossfadeMs: 0 },
          reload: {
            clip: "reload",
            events: {
              mag_out: { sound: "weapons/rifle_mag_out" },
              mag_in: { sound: "weapons/rifle_mag_in", emits: "magSeated" },
            },
          },
          draw: { clip: "draw" },
          // No putAway: the motion layer's lower plays.
        },
        body: rifleBody,
      },
    },
  },
});

export const player = defineEntity({
  canonicalName: "player",
  components: {
    /* movement, inventory, … */
    arms: {
      model: "models/exo_red/arms.gltf",
      placement: defineWeaponPlacement({ positionFromCenter: { up: -0.25 } }),
    },
    mesh: {
      model: "models/exo_red/model.gltf",
      animations: {
        idle: { clip: "idle", loop: true },
        /* locomotion states … */
        rifle_hold: { clip: "idle_aiming" },
        rifle_fire: { clip: "firing_rifle", crossfadeMs: 40 },
        rifle_reload: { clip: "reloading" },
      },
      defaultState: "idle",
    },
  },
});

export default defineMod({ /* … */ reactions: [magSeated], entities: [rifle, player] });
```

| Field | Accepts | Omitted |
|---|---|---|
| `clips.view.<action>`, `clips.body.<action>` | an entry; actions `idle`, `fire`, `reload`, `draw`, `putAway` | no clip for that action in that view |
| view `clip`, body `state` | non-empty name | required |
| view `crossfadeMs` | finite, 0 or more | the engine's state default |
| `events.<name>.sound` | sound key | no sound; an event needs a `sound` or, in a view, an `emits` |
| view `events.<name>.emits` | reaction name, bounded as an activation's `emits` | no reaction |
| `arms.model` | content-relative model path | required |
| `arms.placement` | a weapon placement value | the model's origin at the eye |

Asset contract, in glTF `extras` as `resource_management.md` §7 reads them:

| Asset | Carries |
|---|---|
| Any clip | `events`: `{ name, time }`, or `{ name, time, end }` for a span; `end` lies after `time` and inside the clip. |
| Weapon viewmodel | One mesh: skinned with its clips embedded, or rigid with none. Key the weapon's travel on a joint below the root, because the loader removes a clip's net sideways and forward travel from the root joint. Sockets `grip_r` and `grip_l`, each optional, on a joint to move with a clip. `draw` starts and `putAway` ends out of view. A span named `release_l` or `release_r` frees that hand. |
| Arms model | One skinned mesh with clips embedded, no clip library. Per side: `poseMask` `armL` or `armR` on the upper arm and forearm, `handL` or `handR` on the hand, and a socket `palm_l` or `palm_r` on a leaf joint under the hand. A looping clip `hold` poses the fingers. |
| Palm and grip frames | The same frame: origin at the palm's centre, −Z toward the fingertips, +Y out of the back of the hand. |

## Acceptance
Co-op rows run on the host/client harness `coop--host-switch-timing` built. Automated rows use small models the tests build, so none waits on art.

### Automated
Surface
- [ ] The Scripting surface example loads in TypeScript and its Luau mirror to the same descriptors.
- [ ] On a host, the example rifle's reload plays `rifle_reload` on the body.
- [ ] On a host, the example rifle's reload plays `reload` in the view, and its `mag_in` event runs `magSeated`.
- [ ] Both parsers accept each entry alone and refuse each shape error Decisions lists, on first load and on reload, naming descriptor and key path. A Luau entry set to `nil` is an omitted one.
- [ ] Each asset error warns once at the moment Decisions names, with the outcome it names; a missing grip warns nothing.
- [ ] The tuning payload carries no `clips`, its epoch is unchanged, and a client whose content differs from the host's plays its own clips over the host's durations.
- [ ] A clip event with `end` loads as a span, without `end` as a point; an `end` at or before `time`, or past the clip, warns and the clip loads with no events, as a malformed list does today.

Clip time and events
- [ ] A reload fitted to a short and to a long latched duration reaches the clip's last frame on the tick the state ends, at 30, 60 and 240 Hz ticks and durations that are not whole ticks, with clip time monotonic between ticks at any frame alpha.
- [ ] Two reloads either side of a reload-speed change play at their own latched durations; a change mid-reload moves neither the clip nor its events. (P6)
- [ ] Events fire once each and in clip order when one step passes several, when an action is shorter than a tick, at time 0 and at the clip's end. A looping `idle` fires each event once per pass across the wrap. (P1, P2)
- [ ] An action whose latched duration had run out by the tick it ended fires every event it still owed, once and in order, before the next action's first event, though no frame fell on its last tick. One that ended sooner fires nothing past the cut. This holds locally, on an observer and on the owning client, with a duration that is a whole number of ticks and one that is not, for each shell of a reload that carries a fraction into the next, across a shell boundary inside one frame, and for a reload that completes on the tick a switch is pressed. (P18, P29)
- [ ] A per-shell reload plays `reload` once per shell with its events once per shell. Fire that cancels it mid-shell starts `fire` on that tick and no later reload event sounds. (P3)
- [ ] A switch pressed mid-reload cuts the reload clip on the press tick, fires none of its later events, and starts `putAway`, or the procedural lower, from the current pose with no step. (P4)
- [ ] With `lowerMs` 0, `raiseMs` 0, and both 0, the skipped clip plays no frame and fires no event, and the other half plays in full. (P5)
- [ ] A `fire` clip longer than the gap between shots restarts on each shot; one shorter returns to `idle`. Primary and secondary shots, in any firing mode, play the same clip. A held charge and an activation's wait before its shot show `idle`, and `fire` starts on the tick of the shot, once per shot of a burst. A dry fire, and a shot the client presents as silent, play no `fire` in the view or on a body.
- [ ] A weapon that authors only `idle` keeps it playing in the view and on the body through a reload, a draw, a put-away and a shot, and the motion layer's dip, raise and lower play over it in the view. A weapon that authors only `reload` draws the model's rest pose, and the body its base layer, at every other moment.

Layers
- [ ] With no `clips` anywhere, no NPC swapping weapons at a switch speed other than 1, a palette that is not full, and a remote pawn's mount compared from the tick it is presented on, every drawn palette, mount transform, hit-zone pose and NPC muzzle origin is bit-equal to today's, and the replicated animation state names are unchanged. A mount on a body whose fade was itself interrupted is the exception: it now follows the drawn pose (owner, 2026-12-25).
- [ ] A body reload while running, crouched, strafing backward and airborne leaves the leg joints, the locomotion state and its replicated name exactly as without it, and the mounted weapon stays at the hand socket of the drawn pose.
- [ ] Aim bend, the waist split and foot IK apply over the composed pose in today's order. Hit zones and an NPC's muzzle origin are unchanged while an action plays.
- [ ] On a model with no `upperBody` tag the action covers every joint.
- [ ] A change of action fades over the incoming entry's `crossfadeMs`, an action with none after it over its own, 0 cuts, and an omitted value takes the state default. An action cut while its own fade still runs, as by a shot that restarts `fire` or a switch pressed just after a reload, continues from the drawn pose with no step. Through both fades the mounted weapon stays at the drawn hand socket. (P21)
- [ ] An NPC whose body declares the states the example rifle names plays nothing on its action layer.

Co-op
- [ ] An observer sees a remote pawn's reload, put-away and draw start at the host tick the record names and end with it, on a delayed and on a lossy link. The record is the one the shipped host sends, not one a fixture builds, and a host that draws nothing sends the same.
- [ ] A client that joins mid-reload shows the body at the phase its render tick implies, with no fade on the first drawn frame, fires only the events still ahead, and before its render clock names a tick measures from the carrying snapshot. When the clock then names an earlier tick, the clip may step back once, and an event already fired does not fire again. (P7, P19)
- [ ] An event at time 0 of a new action fires exactly once on the owning client and on an observer already showing the pawn, whether the record comes on the start tick's snapshot, a tick later, or after a lost snapshot; on a joiner it does not fire. (P24)
- [ ] An observer's `fire` clip starts with the fire sound, whether the cue presents early or late, and is ordered against other actions by the cue's own tick. A late joiner gets no replay. (P8)
- [ ] On an observer, a record that begins on the cue's tick wins. A cue later than the record's start ends that action and plays `fire`; that record never resumes, though the snapshot that clears it is later still. (P8, P20)
- [ ] On the host seat, a client pawn's shot starts its `fire` clip when the pawn's presented tick reaches the shot's tick, and orders against the record by that tick as an observer's cue does. Its sound plays as today.
- [ ] Where the snapshots a peer holds show that a cue's tick falls while the pawn held a different weapon than the one drawn, the cue sounds, plays no `fire` clip and ends no action: a shot that presents early during the outgoing weapon's put-away, and one that arrives after the incoming weapon shows. (P26)
- [ ] A remote client's switch shows on the host seat and on a third peer: put-away from the tick the host began the mirrored lower over the declared lower, held on its last frame until the repoint, then draw over the declared raise. A re-target mid-lower keeps the running put-away, and a resync shows neither. (P11)
- [ ] Through that switch, on both, the outgoing weapon stays in the hand and its entries resolve until the presented tick reaches the repoint. The mount, the entries and `draw` change on that one frame. A snapshot that arrives early changes none of them, and a shot fired before the lower plays the outgoing weapon's `fire`. It holds for a weapon with no `clips` too. (P17)
- [ ] On the host seat and on a third peer, every other weapon change also waits for its tick: a switch whose raise is 0, a resync, a drop and a pickup each change the mount, the entries and the action on the one frame the presented tick reaches the change. Two changes inside one interpolation delay show in order. A client that joins mid-lower draws the outgoing weapon until the repoint. A switch back to a weapon that a resync left mid-reload shows `draw`, then that reload at the phase it has reached. (P28, P33)
- [ ] An observer facing away from a reloading pawn, one with a wall between, and one far enough that the body's pose is not sampled every frame each hear its body events on the same ticks as one who watches it up close.
- [ ] In the view, the owning client's reload clip starts when the record arrives, at the phase the carrying snapshot implies, and runs the record's duration. A predicted switch, or a shot that cancels a shell, cuts it, and where the host accepts that input neither the same record nor a shell the host began before processing it restarts it. (P9)
- [ ] On the owning client, a predicted switch, or a shot that cancels a shell, outranks the reload record from the press until the host accepts or refuses that input, however long the input waits in the host's lanes. A reload record that first arrives in that time, or a new shell's, shows no clip and fires no event. An accept leaves it cut; a refusal shows it at its current phase, and only the events still ahead fire. (P25)
- [ ] On the owning client, a reload record for a weapon other than the one in hand shows no clip in the view and fires no event there. (P30)
- [ ] On the owning client one reload's HUD meter ends with its view clip, or with the procedural dip where no clip resolves, on a delayed and on a lossy link.
- [ ] A switch the host refuses while the client is still lowering cuts the client's predicted clip and fires none of its later events. The view fades with no step to the reload still running, at its current phase, or else to `idle`. (P10)
- [ ] A refusal that arrives after the client drew the new weapon cuts that weapon's `draw` and fires none of its later events. The old weapon is back on that frame with no fade, on the reload still running at its current phase, or else on `idle`. No event it already fired sounds again. (P27)
- [ ] A client that holds fire on an automatic weapon through a reload press, or whose switch `blockDuringReload` refuses, sees the reload clip end with the reload and hears each event still ahead once. Under the held fire it also hears the events already passed, once, when the record arrives. (P23)
- [ ] The local pawn's body events are silent and its view events play once; an observer hears the body events at the pawn; where `view.reload` has no sound that can play the reload keys play as today, and where it has one they are silent in that view. No event sounds twice on one machine.
- [ ] The host hears a client's reload keys at that client's pawn when the weapon's body reload has no sound that can play, and its body events alone when it has one. A client never hears another pawn's keys.
- [ ] A mirror or shadow of a connected client's own body never plays `draw` while it still holds the outgoing weapon, and shows no shot while a recorded action runs or from a weapon it does not hold.
- [ ] A view event's `emits` runs its reaction once, on the reloading player's machine and no other, in single player, on the host and on a client. A command addressed to `"everyone"`, or to a subject such as `on.player` that a clip mark does not publish, presents on that player's machine and nowhere else, with no warning. A `wait` step holds back the ones after it, and a step that fires another reaction runs it under the same rule. A gameplay step, direct or through that reaction, is skipped with one warning; an unknown name does nothing.
- [ ] A reaction that a view event started finishes its steps after a `wait` when the action is cut, the weapon changes or the player dies, and drops them on a level change or hot reload, as every reaction does. The same mark passed again while they wait starts no second set. (P31)
- [ ] The action record and the rate scale round-trip the wire codec on baseline and delta records; the wire and snapshot versions advance; an entity record carrying the action on a non-pawn class is refused as misplaced active-weapon metadata is. A scale outside the range of `weaponSpeed`, or not finite, still plays at a rate inside it on the client.

First person
- [ ] A skinned viewmodel draws its action's clip pose, not bind pose.
- [ ] Each handover holds alone and together: a weapon with only `draw`, only `putAway`, only `reload`, only `idle`, in a switch with a weapon that has none, in both directions. A vault lowers a weapon with every clip procedurally, and a `fire` clip leaves the kick on. (P15)
- [ ] Clips present identically at view-feel scale 0, at 1 and under reduced motion.
- [ ] With the palette budget filled by world instances, the weapon and arms still draw, and a pawn body that shares the viewmodel's seed keeps its own fade.
- [ ] If `E20--scripted-run-capture` has landed, a scripted-run capture with the viewmodel on, taken mid-reload, shows the reload pose for its tick, and two runs give equal bytes. If not, a test shows the viewmodel's sample depends on the game tick and frame alpha alone, and that brief takes the capture row.

Arms and IK
- [ ] With both grips, each palm frame equals its grip frame at rest, through a clip that moves a grip joint, and through a fade that interrupts a fade. With one grip, the other hand holds `hold`. With none, or no weapon, no arms instance is planned. An arms model with one side's chain or palm missing still solves the other hand.
- [ ] The solved arm pose is equal with the motion layer at rest and with several of its channels active.
- [ ] A grip beyond reach, at exactly full reach, inside the near limit and on the shoulder gives finite joints, unchanged bone lengths and an arm straight toward a far grip.
- [ ] A release span takes the hand to `hold` and has it on the grip at the span's end; an action cut inside the span, and a span that runs to the clip's end, return the hand with no step. When the weapon itself changes inside the span, by a 0 lower, a drop or a pickup, each hand is on the new weapon's grip on its first frame, or in `hold` where it has none, and no release or fade carries over. (P12)

NPC and lifecycle
- [ ] An NPC whose switch speed is above and below 1 reaches its `swap` event at the event's clip time over that speed on the host, and a client draws the clip at the same rate from the replicated scale, a late joiner included. The scale takes effect at its host tick though the state's name does not change with it, multiplies the state's own playback rate and stride rate, holds past the swap to the end of the activity, and is 1 again after it. Leaving the activity first ends the lower on the composed timer. A flinch or a knockback throw during the activity plays at its own rate on host and clients, and the lower ends on the composed timer. A speed change mid-clip moves nothing, and at speed 1 every tick is today's. (P13, P22, P32)
- [ ] A drop mid-reload, a level install and a pawn change end the action and clear the record on every peer. A picked-up weapon, and the incoming weapon of a switch, show in the view on their pose with no fade, while a body fades put-away into draw. (P16)
- [ ] A player downed or killed mid-reload or mid-switch, and back before it ends, shows the clip at the phase the lockout has reached, in the view and on every peer, and no event fires twice. (P16)
- [ ] A hot reload that renames an entry's clip mid-action continues at the same progress, and one that renames `fire` or `idle` at the same elapsed time; one that removes the entry ends the action and returns the stand-in. A body entry pointed at a state the live pawn lacks warns, and plays after the next level load. One that changes `arms.placement` moves the arms at once, and one that changes `arms.model` keeps the installed arms drawing until the next level load, as a `viewmodel` edit does. (P14)

Measured
- [ ] Snapshot bytes per second through a sustained per-shell reload, and the frame cost of sampling the weapon and arms: measure and report.

### Manual
- [ ] Co-op playtest at realistic latency: a partner's reload, fire, put-away and draw read right over running, crouched and jumping legs; a late joiner sees a reload in progress; reload sounds land on the visible marks.
- [ ] First person with the dev rifle and arms: idle, fire, reload, draw, a switch to and from a weapon with no clips, a per-shell reload cancelled by fire, a client's late reload. Hands stay on the grips through look lag, kick and a vault lower.
- [ ] Grips at extreme placements, and the elbow through the whole reload: settle whether the bend plane rule holds or the arms need an authored pole.
- [ ] An NPC with a raised switch speed draws its weapon visibly faster and swaps on the mark.
- [ ] The docs cover `weapon.clips`, `components.arms` and the asset contract, and every command and path in them works from an SDK bundle.

## Path
Non-binding. Derivation is in `research.md`.
- **Phases, each provable alone.** 1, third person: the layer through sampling, mounts and the collect path; spans; the link for pawns; the record; observer and late-join presentation; body event sounds; the NPC rate scale. It needs no new art. 2, first-person clips: the skinned viewmodel, view entries, fitting, event sounds and effects, the handover, capture. 3, arms and IK: the arms component, palm and grip sockets, the hand modifier, release spans.
- **Strongest rival:** send weapon actions as reliable cues, as fire already goes, in place of state on the record. It adds no snapshot field. Rejected: a late joiner gets no replay of a cue, an end cue can arrive before its start is presented, and a held lower has no natural end message.
- **Rival for the body link:** action entries on the wielder's `mesh.mounts`, which already names each weapon a character carries. Rejected: every character repeats the map for every weapon, and a weapon's sounds move onto its wielder, against `audio.md` §4.
- **First slice:** in single player, drive the action layer on the dev player body from local weapon state with the library's `reloading` clip. That falsifies the riskiest assumption: that a masked layer composes under the waist split, aim bend and foot IK, with the mounted rifle staying in the hand, without touching the base layer's clock or the hit-zone pose.
- **Seams, by symbol** (facts in `research.md` §Verified facts). `sample_instance` and `sample_modified_world_pose` are the two samplers that must agree; a fade that interrupts a fade is a pose the renderer captures, which the second cannot see today. `animate_entity`, `posed_muzzle_world` and the hit-zone sampler stay on the base layer. `update_player_animation_locomotion` is the selector to sit beside. In `collect_viewmodel`, the arms need their own attachment index and the viewmodel its own fade key. `plan_mesh_frame_plans` sets the viewmodel's place in the budget; the weapon and the arms can plan as one group ahead of world instances. `PoseInputs` needs hand targets, `solve_two_bone` a pole and an orientation step, and `read_clip_events` must keep `end`.
- **Record.** `PendingLower` and `RaiseGate` in netcode host_switch_timing.rs hold what the host knows of a remote switch; the host runs no raising state for a client's pawn. On the owning client, the reliable switch and activation outcomes settle whether a cut was accepted; the acked command tick does not, because the host can hold an input past it. NPC equipment already holds a mount change until the presented tick (`enemy_presentation.rs`); pawns need the same.
- **Sounds.** Reload edges become sounds in `sound_events` (descriptors.rs, client_reload.rs) and `observe_client_weapon_edges`; the replaced keys are best silenced there, per weapon and view.
- **Handover.** The motion layer's signals are the read point; per-action "clip resolved" facts can join them. `WieldableTuningPayload::weapon_descriptor()` builds a literal, so a client's weapon entity has no `clips`: resolve by archetype. The stat-driven brief's test for a player descriptor serves `arms`. `arms.placement` reuses the value type but not `resolve_weapon_placement`, whose defaults are not zero.
- **Preload.** `weapon_presentation_models` and the player-model preload list must gain the arms model; there is no runtime loading. `visual_deferral.rs` lists the fields a hot reload defers; `arms.model` joins them.
- **Not verified:** that a skinned viewmodel draws bind pose today (read, not run); how an outcome, which carries no host tick, is ordered against a shell the host began before it. The model loader resolves both palm leaf sockets in the dev arms.
- **Large files** this touches: `crates/postretro/src/main.rs`, `crates/model/src/gltf_loader.rs`, `crates/net/src/wire.rs`. New code goes in its own modules.
- **At landing.** `context/lib` marks this contract "decided, not yet built" in `entity_model.md` §Components (Weapon speed, Weapon clips) and §7b, `rendering_pipeline.md` §9, `resource_management.md` §7, `networking.md` (§Wire/codec invariants, §Host-side remote-pawn presentation) and `audio.md` §4. Drop the markers, and state the version advance in `networking.md` §Version gates. Drop the stat-driven brief's NPC-lower exception where its docs state it.

## Open questions
- Whether the bend plane rule holds at the manual row. — **delegated**: report it. If it fails, an authored pole joins the asset contract, so that choice returns to the owner.
- The ease of a release span, and of the IK weight when a grip appears or goes. — **delegated**
- How the owning client advances a host-started clip between snapshots. — **delegated**
- Whether an action shorter than its fade shortens the fade. — **delegated**

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| weapon clips block | `clips` on `WeaponDescriptor` | descriptor serde `"clips"`; not in the tuning payload | `weapon.clips` | same | n/a |
| views | `view`, `body` | `"view"`, `"body"` | same | same | n/a |
| actions | `idle`, `fire`, `reload`, `draw`, `put_away` | `"idle"`, `"fire"`, `"reload"`, `"draw"`, `"putAway"` | same | same | n/a |
| entry fields | `clip`, `state`, `crossfade_ms`, `events`, `sound`, `emits` | `"clip"`, `"state"`, `"crossfadeMs"`, `"events"`, `"sound"`, `"emits"` | same | same | n/a |
| arms component | new `Option` field on `EntityTypeDescriptor`, `arms` | `"arms"`: `"model"`, `"placement"` | `components.arms` | same | n/a |
| clip span | `end` on `ClipEvent` | glTF animation `extras.events[].end`, seconds | n/a | n/a | n/a |
| grip, palm sockets | socket names | glTF node `extras.socket`: `"grip_r"`, `"grip_l"`, `"palm_r"`, `"palm_l"` | n/a | n/a | n/a |
| arm chain tags | new pose-mask names | glTF node `extras.poseMask`: `"armL"`, `"armR"`, `"handL"`, `"handR"` | n/a | n/a | n/a |
| reserved clip and span names | n/a | glTF: clip `"hold"`; spans `"release_l"`, `"release_r"` | n/a | n/a | n/a |
| weapon action record | new optional field on pawn entity records | bitcode | n/a | n/a | n/a |
| rate scale | new field on `WireMeshAnimationState` | bitcode | n/a | n/a | n/a |

TypeScript and Luau both ship; `research.md` §Scripting surface in Luau mirrors the whole example.

## Wire format
Bitcode owns the byte layout (`networking.md` §Wire/codec invariants); no manual layout.
- **Weapon action.** Entity records that carry `PlayerMovementState` gain an optional weapon action with a presence flag, on baseline and delta records alike, valid only where `active_weapon_archetype` is. It holds the kind (put away, draw or reload), the start tick in the unit of the snapshot's server tick, and the duration in unsigned whole milliseconds. Absent means no fitted action. A zero-duration action is never recorded.
- **Rate scale.** `WireMeshAnimationState` gains one float beside the state name: 1 except under the NPC `wield` rule. A client holds it to the speed range of `weaponSpeed`.
- **Accept ticks** (owner, 2026-12-25). The activation accept and the switch accept each gain the host tick at which the input was applied, in the unit of the snapshot's server tick. It settles whether a shell began before the cut.
- **Versions.** A changed entity record advances `SNAPSHOT_VERSION` (30 at read) and `WIRE_VERSION` (48 at read; the stat-driven brief takes the next) by one each. No message variant is added, so the application protocol stays, and so does the tuning epoch. If the roadmap's co-op enemy aim presentation, which extends the same animation-state record, builds alongside, the two share one advance.
