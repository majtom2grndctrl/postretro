# E21--animated-model-glow

Seed `/draft-session` handoff, not yet a brief. In Epic 21's weapon-animation sequence; may draft any time after `viewmodel-motion-layer` is a brief, whose weapon signals it reads. Recheck the facts read at c54f2e35d against `main`.

## Handoff
```markdown
Problem: Model glow is static. Model materials (done/model-materials-contract.md) gave every model glow maps and a fixed per-material strength, and the viewmodel now blooms, but nothing animates a model's glow or ties it to weapon state.
Outcome: Pulse, flicker and authored curves on any model's glow, and glow driven by weapon heat and charge, all under the photosensitivity limiter.
Read at: main d5567dead (model materials); c54f2e35d (instance layout, curves, limiter).
Verified facts: (by symbol)
  - Model glow strength is the glTF material's `extras.emissive` (resource_management.md §7); a model material's identity is (bundle key, glow strength). No emissive volume scales models.
  - Bloom is one global pass (threshold 1.0, intensity 0.35), no per-object control; windowed bloom runs after the viewmodel pass, and capture excludes the viewmodel.
  - Per-instance `Instance` is 80 bytes; its z/w lanes are zero on world and viewmodel draws (ghost draws use them). The mesh shader already binds curve buffers for lights.
  - Reusable vocabulary: `EmissiveAnimation`, `LightAnimation`, SDK `pulse`/`fade`/`flicker`. `ValueClamp` is pub, `KeyedClamp` `pub(super)`; `GhostLookClamp` is the per-entity limiter precedent.
  - On a connected client, heat and charge state for the local weapon: charge is predicted; heat arrives with the owner projection about one round trip late.
Not verified:
  - Whether glow animates per material, per model instance, or both.
Decisions (owner, 2026-12-20):
  - All models, not just weapons. Pulse, flicker, custom curves, plus heat- and charge-driven glow.
  - Includes the flash-safety limiter.
  - This brief adds heat and charge to the motion layer's local weapon signals, since it is their first consumer.
Non-goals:
  - Per-object bloom control.
  - Static glow (shipped with model materials).
Proof: to draft. Edges: a flicker the limiter must clamp; heat at 0 and at max; a client's late heat; reduced flashing on and off; many instances of one model pulsing out of phase.
Open owner questions: per-material or per-instance animation, if source does not settle it.
Route: brief
Why this route: modder-facing animation surface on models, a per-instance GPU layout change and a photosensitivity contract.
Next action: draft when the owner schedules it (Fable agent writes the first draft). Coordinate limiter scope with `drafts/E23--photosensitivity-source-floor/`.
```
