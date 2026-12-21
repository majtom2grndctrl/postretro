# E21--weapon-clips-and-hands

Seed `/draft-session` handoff, not yet a brief. Second stride of Epic 21's weapon-animation sequence: drafts after `viewmodel-motion-layer` and `E16--stat-driven-weapon-timings` are promoted, builds after both land. It absorbs the former third-person weapon actions seed, so the animation system ships with both of its views. Recheck the verified facts against `main` before drafting: most were read at c54f2e35d, before model materials landed.

## Handoff
```markdown
Problem: Weapon actions have no authored animation in either view. The viewmodel draws rigid: no shipped weapon has a clip, a skin or a separate magazine, and no first-person arms exist. In co-op a partner never sees another player reload, because a player's third-person body plays only locomotion clips. Melee (Epic 16) has no clip system to time its swings on.
Outcome: One animation system plays authored weapon-action clips in both views, picked by weapon state. In third person, every peer sees a player fire, reload, raise and lower on the upper body over running legs. In first person, authored clips replace the motion layer's procedural stand-ins. One arms model per character has its hands pulled by IK to grip points on the weapon. Clip spans and events drive sounds and effects, and the clip clock runs on the game tick with a playback rate, so melee can time hits on it.
Read at: c54f2e35d (draw path, weapon state, content); main d5567dead (clip events, `collect_viewmodel`, third-person docs).
Verified facts: (by symbol or doc section)
  - `MeshRenderCollector::collect_viewmodel` (scripting/frame_systems/mesh_render.rs) hard-codes `MeshSampleParams::rigid()`, `pose_inputs: None`, `capture: None`, `resample: false`, cache key `Attachment { holder: weapon_seed, attachment_index: usize::MAX }`. It shares the skinned pipeline; a skinned viewmodel would draw in bind pose (inferred, not run). Unchanged on main d5567dead.
  - The draw planner accepts several models, but a second needs a distinct palette key. The key omits the model: a latent hazard when two models share a seed and differ in joint count. The loader takes one mesh per glTF.
  - Animation state lives on `MeshComponent.animation`: one active state, crossfades, no layers. `AnimationState` (entities components/animation/state.rs) holds clip, loop, `crossfadeMs`, interrupt policy, `playbackRate`, `scaleWithSpeed`. `animate_entity(&MeshAnimation, anim_time, phase)` needs no registry; switching verbs do.
  - All skeletal timing derives from one game-layer clock, `frame_dt × time_scale` (rendering_pipeline.md, Pose sampling). The NPC clip clock (`crates/ai/src/clip_clock.rs`, `clip_clock/wield.rs`) runs clip time on game ticks.
  - `ClipEvent { name, time }` (crates/model/src/clip_events.rs): an `end` field is accepted and ignored (test `read_clip_events_loads_name_and_time_and_ignores_span_end`).
  - `PoseModifier`: `AimPitchBend`, `UpperLowerSplit`, `FootIk`. `solve_two_bone` (crates/model/src/pose_modifier.rs) is private, positional only, no pole vector. `PoseInputs` has no hand target.
  - Sockets load for every swept model; weapons carry at most `muzzle`, no grip sockets; characters have `hand_l`/`hand_r`. `clipLibrary` on an arms-only rig can fail to load (needs a matching locomotion root); embedded clips avoid it. Root XZ drift is stripped from clips.
  - Third-person art exists: `clip_libraries/mixamo_rifle` has 52 clips, including `reloading`, `firing_rifle`, `idle`, and NPC graphs already play the first two (content/dev/scripts/limitator.ts, equipment-surface.ts). First-person art does not: six dev viewmodels (`content/dev/models/cyberpunk_weapons/{pistol,rifle,shotgun,rpg,sci_fi_weapon,smg}`), one rigid mesh each. `exo_red` and `limitator` have finger bones.
  - The engine selects player locomotion states by name (walk, run, crouch, jump tiers); the body splits at the waist, the upper body facing aim (entity_model.md §7b). Nothing in `context/lib/` names a player weapon-action clip.
  - Remote avatars and host NPCs queue host animation states by server tick and apply them at the render tick (networking.md §Host-side remote-pawn presentation, Enemy animation). Weapon fire and impact sounds reach observers as reliable cues held to their host tick (audio.md).
  - Reload styles `Magazine` and `PerShell`. A connected client predicts lower/raise, charge, shots and mode, but not reload or heat/cell, which arrive about one round trip late. Client reload edges are derived for sounds in `App::observe_client_weapon_edges`.
  - Scripted-run capture (`in-progress/E20--scripted-run-capture`) adds opt-in viewmodel capture on the same draw path.
Not verified:
  - That no runtime path plays a weapon clip on a player body. Run a co-op session and watch a partner reload.
  - Whether replicated weapon state on a remote pawn carries reload, fire and switch edges and their durations, or only `active_weapon_archetype`.
  - Exact shape of the motion layer's local weapon signals; take them from that brief.
  - Whether a weapon's own built-in arms and the shared arms model compose in one draw.
Decisions (owner, 2026-12-20, unless noted):
  - One brief covers both views, so the animation layers are proved by both consumers before anything rests on them.
  - Animation layers: one active state per layer, shared by both views.
  - (session, not separately ruled) Each weapon names a clip per weapon state; the engine switches on state changes, as the player locomotion selector does. Both views use the link. No authored animation graph or blend space.
  - Clip time runs on the game tick with a playback rate, not only the render clock, so melee times hits on it.
  - Clip spans (`end`) are parsed and kept; clip events trigger sounds and effects, and reload sounds follow clip marks.
  - Clips stretch to the transition's latched duration, in both views: art never changes balance, a longer flourish needs a longer duration, and a stat that speeds the action speeds the clip.
  - (session, not separately ruled) That includes an NPC's `wield` clip, which times the hand swap by its `swap` event: it plays at the wielder's switch speed, so the event comes sooner. Until this lands, an NPC's speed scales only its raise there (`E16--stat-driven-weapon-timings`, Not doing).
  - A weapon may name a draw clip (cocking a pistol) that replaces the procedural raise, a put-away clip that replaces the lower, or either alone. Reload and idle clips replace the reload dip and idle drift.
  - Authored clips always play in full, whatever the view-feel slider or reduced motion says.
  - A connected client's own reload starts about a round trip late, as reload sounds do now (accepted).
  - One shared arms model per character. IK pulls each hand to two grip points on the weapon: the weapon leads, the hands follow. A clip may take a hand off its grip (a reload's magazine hand). A weapon may still ship its own built-in arms.
  - The arms take the motion layer's offset with the weapon, so a lower never stretches them.
  - Epic 21's "no full-body IK beyond legs" non-goal now excepts first-person arms.
  - First art: this work uses Blender to split the rifle's magazine, key a reload, and cut arms from an existing character after checking its licence.
Suggested phases (non-binding):
  1. Layers, clip clock, spans, events and the weapon-state link, proved in third person on the existing Mixamo clips.
  2. First-person weapon clips: idle, fire, reload, draw, put away.
  3. Arms and hand IK. Last, because the art and the solver feel are the least certain parts.
Non-goals:
  - Melee hits, combos and quick melee (Epic 16 melee).
  - Holstered weapons on player pawns (its own roadmap item).
  - Blend spaces and authored transition graphs.
  - Camera recoil.
Proof: to draft. Edges to cover:
  - Both views: a reload stretched to a short and a long duration; a per-shell reload cancelled by fire; a switch mid-reload; a stat change between two reloads.
  - Third person: a reload while running and while crouched; a late-joining observer mid-reload; fire at the host tick against the observer cue.
  - First person: a client's late reload start; IK grips at extreme placements; a weapon with no clips keeps the motion layer's procedural motion.
Open owner questions: none yet.
Route: brief (resumable)
Why this route: modder-facing descriptor and asset contract (clip names, grip points, arms model), a new animation-layer model, a likely wire change for remote pawns' weapon actions, and an IK surface; decisions need review before code.
Next action: draft, after both first-stride briefs are promoted (a Fable agent writes the first draft).
```
