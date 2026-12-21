# E21--animated-model-glow

Seed for a `/build-session`, not a brief (proposed; owner has not ruled). Pulse, flicker and curves need nothing that is not on `main`; heat- and charge-driven glow needs `viewmodel-motion-layer` landed, whose local weapon signals it extends. Recheck the facts read at c54f2e35d against `main`.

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
  - Emissive volumes already animate glow under a per-source limiter with its own judged input (`EmissiveFlashSource`, render-cpu emissive_flash.rs). A candidate to reuse, not proof it fits models.
  - Model glow strength is a material uniform (`model_material_uniform_plan`, render-cpu material_plan.rs), so every instance of a model shares it.
Not verified:
  - Whether glow animates per material, per model instance, or both.
Decisions (owner, 2026-12-20):
  - All models, not just weapons. Pulse, flicker, custom curves, plus heat- and charge-driven glow.
  - Includes the flash-safety limiter.
  - This work adds heat and charge to the motion layer's local weapon signals, since it is their first consumer.
Non-goals:
  - Per-object bloom control.
  - Static glow (shipped with model materials).
Proof: to draft. Edges: a flicker the limiter must clamp; heat at 0 and at max; a client's late heat; reduced flashing on and off; many instances of one model pulsing out of phase.
To settle in the session's conversation:
  - Per-material or per-instance animation. Recommend per instance, so two of the same NPC do not pulse in step.
  - How an author binds glow to heat or charge.
  - Whether the emissive-volume limiter fits a model instance as it stands.
Open owner questions: none until then.
Route: `/build-session` (proposed)
Why this route: the curve vocabulary, the limiter and static model glow already ship, so the decisions left are few and cheap to reverse. Static model glow was built the same way (done/model-materials-contract.md). Route to a brief instead if the limiter needs a new contract.
Next action: the owner runs `/build-session` with this seed once `viewmodel-motion-layer` is on `main`. Coordinate limiter scope with `drafts/E23--photosensitivity-source-floor/`.
```
