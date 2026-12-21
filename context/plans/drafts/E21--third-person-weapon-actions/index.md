# E21--third-person-weapon-actions

Seed `/draft-session` handoff, not yet a brief. Fourth in Epic 21's weapon-animation sequence; drafts after `E21--viewmodel-clips-and-hands` is a brief.

## Handoff
```markdown
Problem: In co-op a partner never sees another player fire, reload or swing. A player's third-person body plays only locomotion clips; weapon actions show nowhere but the shooter's own viewmodel. Melee needs partners to see the swing.
Outcome: A player's third-person body plays weapon-action clips (fire, reload, raise, lower, later swings) on the upper body over running legs, on every peer, timed to the host's weapon state.
Read at: main d5567dead (docs only; runtime not checked).
Verified facts: (by symbol or doc section)
  - entity_model.md §7b: the engine selects player locomotion states by name (walk, run, crouch, jump tiers); the body splits at the waist, upper body facing aim. Nothing in `context/lib/` names a player weapon-action clip.
  - NPC graphs already play `firing_rifle` and `reloading` from the Mixamo clip library (content/dev/scripts/limitator.ts, equipment-surface.ts). Host enemy animation states queue by server tick and apply at the render tick (networking.md, Enemy animation).
  - Remote avatars queue host states by server tick (networking.md §Host-side remote-pawn presentation). Weapon fire and impact sounds reach observers as reliable cues held to their host tick (audio.md).
  - `PoseModifier::UpperLowerSplit` exists.
Not verified:
  - That no runtime path plays a weapon clip on a player body. Run a co-op session and watch a partner reload.
  - Whether replicated weapon state on a remote pawn carries reload and fire edges, or only `active_weapon_archetype`.
Decisions (owner, 2026-12-20):
  - Its own brief, after viewmodel clips and hands, before melee.
  - Reuses the weapon-state-to-clip link and animation layers that clips and hands builds.
Non-goals:
  - Holstered weapons on player pawns (its own roadmap item).
  - Melee hit resolution.
Proof: to draft. Edges: a reload while running and while crouched; a switch mid-reload; a late-joining observer; fire at the host tick against the observer cue.
Open owner questions: none yet.
Route: brief
Why this route: likely a wire change (weapon action state on remote pawns) and a descriptor surface for player action clips.
Next action: draft, after clips and hands is promoted (Fable agent writes the first draft).
```
