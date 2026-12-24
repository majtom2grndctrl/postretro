# E21--observed-weapon-glow

Seed for `/draft-session`, not a brief. The owner split it from animated model glow on 2026-12-23. Recheck its facts against `main` first.

## Handoff
```markdown
Problem: On a connected client, a weapon that another character carries always glows at rest. Teammates and NPCs show no heat, charge or cell, though the host sees them all live.
Outcome: A client sees the heat, charge and cell glow of every weapon that teammates and NPCs carry.
Read at: branch `animated-model-glow`, 60f417fd3.
Verified facts: (by symbol)
  - `WeaponStates::reading` (crates/postretro/src/model_glow/weapon_state.rs) is the one lookup glow reads. Its `Source::Client` half answers for the local pawn alone; any other holder reads empty, which draws `cold`, `idle` or `full`.
  - Filling in that half is the whole presentation change. Mounts already name their weapon on every peer.
  - Heat and cell reach a client only as owner-private samples for its own pawn. Charge is predicted there.
  - An NPC's weapon state lives only in the host's `AiRuntime`.
  - `glow` is absent from the wire, the tuning payload and the mod digest, so each peer draws its own content's.
Not verified:
  - Bytes per tick for a horde of NPCs with heat weapons.
  - Whether holstered weapons need state, or only the one in hand.
Decisions:
  - Wanted (owner, 2026-12-23), as its own brief that depends on animated model glow.
To settle:
  - Shape and rate. A glow needs a coarse fraction, not a meter's precision. Recommend one quantized field for the weapon in hand, sent only for weapons that declare a glow by state.
  - Its place beside the action record in `ready/E21--weapon-clips-and-hands`. Both add a field to entity records. Recommend one version step if both are open at once.
  - The overheat latch: a bit beside the fraction, since a fraction of 1 is not the latch.
Non-goals:
  - Showing a teammate's numbers on the HUD.
Proof: to draft. Edges: a late joiner during an overheat; a switch between two weapons mid-heat; a lost snapshot; an NPC leaving and re-entering relevancy.
Open owner questions: none yet.
Route: brief
Why this route: it adds a wire field, a one-way door.
Next action: `/draft-session` when the owner asks.
```
