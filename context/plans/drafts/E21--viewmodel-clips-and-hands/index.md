# E21--viewmodel-clips-and-hands

Seed `/draft-session` handoff, not yet a brief. Third in Epic 21's weapon-animation sequence; drafts after `E16--stat-driven-weapon-timings` is promoted. Recheck the verified facts against `main` before drafting: most were read at c54f2e35d, before model materials landed.

## Handoff
```markdown
Problem: The viewmodel draws rigid. No shipped weapon has a clip, a skin or a separate magazine, and no first-person arms exist. So reloads, idles and hand grips cannot be shown, and melee (Epic 16) has no clip system to time its swings on.
Outcome: Authored viewmodel clips (idle, fire, reload, raise, lower) picked by weapon state, layered over and under the motion layer. One arms model per character, hands pulled by IK to grip points on the weapon. Clip spans and clip events drive sounds and effects. The clip clock runs on the game tick with a playback rate, so melee can time hits on it later.
Read at: c54f2e35d (draw path, weapon state, content); main d5567dead (clip events, `collect_viewmodel`).
Verified facts: (by symbol)
  - `MeshRenderCollector::collect_viewmodel` (scripting/frame_systems/mesh_render.rs) hard-codes `MeshSampleParams::rigid()`, `pose_inputs: None`, `capture: None`, `resample: false`, cache key `Attachment { holder: weapon_seed, attachment_index: usize::MAX }`. It shares the skinned pipeline; a skinned viewmodel would draw in bind pose (inferred, not run). Unchanged on main d5567dead.
  - The draw planner accepts several models, but a second needs a distinct palette key. The key omits the model: a latent hazard when two models share a seed and differ in joint count. The loader takes one mesh per glTF.
  - Animation state lives on `MeshComponent.animation`: one active state, crossfades, no layers. `AnimationState` (entities components/animation/state.rs) holds clip, loop, `crossfadeMs`, interrupt policy, `playbackRate`, `scaleWithSpeed`. `animate_entity(&MeshAnimation, anim_time, phase)` needs no registry; switching verbs do.
  - All skeletal timing derives from one game-layer clock, `frame_dt × time_scale` (rendering_pipeline.md, Pose sampling). The NPC clip clock (`crates/ai/src/clip_clock.rs`, `clip_clock/wield.rs`) runs clip time on game ticks.
  - `ClipEvent { name, time }` (crates/model/src/clip_events.rs): an `end` field is accepted and ignored (test `read_clip_events_loads_name_and_time_and_ignores_span_end`).
  - `PoseModifier`: `AimPitchBend`, `UpperLowerSplit`, `FootIk`. `solve_two_bone` (crates/model/src/pose_modifier.rs) is private, positional only, no pole vector. `PoseInputs` has no hand target.
  - Sockets load for every swept model; weapons carry at most `muzzle`, no grip sockets; characters have `hand_l`/`hand_r`. `clipLibrary` on an arms-only rig can fail to load (needs a matching locomotion root); embedded clips avoid it. Root XZ drift is stripped from clips.
  - Six dev viewmodels (`content/dev/models/cyberpunk_weapons/{pistol,rifle,shotgun,rpg,sci_fi_weapon,smg}`): one rigid mesh each. `exo_red` and `limitator` have finger bones. `clip_libraries/mixamo_rifle` has 52 third-person clips, including `reloading`, `firing_rifle`, `idle`.
  - Reload styles `Magazine` and `PerShell`. A connected client predicts lower/raise, charge, shots and mode, but not reload or heat/cell, which arrive about one round trip late. Client reload edges are derived for sounds in `App::observe_client_weapon_edges`.
  - Scripted-run capture (`in-progress/E20--scripted-run-capture`) adds opt-in viewmodel capture on the same draw path.
Not verified:
  - Exact shape of the motion layer's weapon signals; take them from the motion-layer brief.
  - Whether a weapon's own built-in arms and the shared arms model compose in one draw.
Decisions (owner, 2026-12-20):
  - One shared arms model per character. IK pulls each hand to two grip points on the weapon: the weapon leads, the hands follow. A clip may take a hand off its grip (a reload's magazine hand). A weapon may still ship its own built-in arms.
  - A reload clip stretches to the weapon's `reloadMs`, so art never changes balance. A connected client's reload starts about a round trip late, as reload sounds do now (accepted).
  - Clips override the motion layer's procedural reload dip and idle drift.
  - A weapon may name a draw clip (cocking a pistol) that replaces the procedural raise, a put-away clip that replaces the lower, or either alone. Each stretches to the transition's latched duration, so a longer flourish needs a longer `raiseMs`, and a stat that speeds the switch speeds the clip.
  - Authored clips always play in full, whatever the view-feel slider or reduced motion says.
  - The arms take the motion layer's offset with the weapon, so a lower never stretches them.
  - (session, not separately ruled) Each weapon names a clip per weapon state; the engine switches on state changes, as the player locomotion selector does. No authored animation graph or blend space.
  - Clip time runs on the game tick with a playback rate, not only the render clock, so melee times hits on it.
  - Clip spans (`end`) are parsed and kept; clip events trigger sounds and effects, and reload sounds follow clip marks.
  - Animation layers: one active state per layer, built for both views, since third-person weapon actions reuse them.
  - Epic 21's "no full-body IK beyond legs" non-goal now excepts first-person arms.
  - First art: the owner's session uses Blender to split the rifle's magazine, key a reload, and cut arms from an existing character after checking its licence.
Non-goals:
  - Melee hits, combos and quick melee (Epic 16 melee).
  - Third-person player actions (`E21--third-person-weapon-actions`).
  - Blend spaces and authored transition graphs.
  - Camera recoil.
Proof: to draft. Edges to cover: a reload stretched to a short and a long `reloadMs`; a reload cancelled mid-clip (per-shell fire); a client's late reload start; a switch mid-reload; IK grips at extreme placements; a weapon with no clips keeps the motion layer's procedural motion.
Open owner questions: none yet.
Route: brief (likely resumable)
Why this route: modder-facing descriptor and asset contract (clip names, grip points, arms model), a new animation-layer model shared with third person, and an IK surface; decisions need review before code.
Next action: draft, after `E16--stat-driven-weapon-timings` is promoted (Fable agent writes the first draft).
```
