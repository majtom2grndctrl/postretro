# E16--melee

Seed `/draft-session` handoff, not yet a brief. Third stride of Epic 21's weapon-animation sequence: drafts after `E21--weapon-clips-and-hands` is promoted, and builds after it lands and after `in-progress/E16--combat-allegiance/`. The roadmap's Epic 16 `melee` entry holds the 2026-12-15 rulings.

## Handoff
```markdown
Problem: No wielder can melee. NPC contact attacks resolve once against a target; players have no melee at all. The roadmap rules one melee vocabulary for every wielder (owner, 2026-12-15).
Outcome: A melee resolution mode for every wielder: hits land during a clip span, within the weapon's reach and arc, once per victim per swing, through the allegiance check. Combos, a universal quick melee that interrupts reload and charge, NPC contact attacks retired into built-in melee weapons, knockback with an authored direction, and attack speed as a playback rate.
Read at: main d5567dead.
Verified facts: (by symbol or doc section)
  - `ResolutionMode` (foundation data_descriptors/types/combat.rs) has hitscan and projectile; no melee.
  - `ClipEvent` ignores a span's `end` today (crates/model/src/clip_events.rs); clips and hands keeps it.
  - Client hit authority: the client declares hits against the interpolated poses it renders; the host validates against static world geometry only, with no rewind (networking.md §World-LOS-only validation). No lag compensation (index.md §4).
  - `screenShake` exists as a presentation verb with reduce-motion scaling (player_options.md). Animation runs on one global `time_scale` clock (rendering_pipeline.md, Pose sampling).
  - NPC attacks already have phases: windup, release with a timed moment, repeat passes, recover (entity_model.md, Release exit).
  - `content/dev/models/cyberpunk_weapons/melee_baton` exists, unused, with no `muzzle`.
Not verified:
  - How a declared melee hit is validated on the host (reach, arc and span against the host's own view of the swing).
  - How a client that predicts a swing from its clip agrees with the host. Each peer resolves clips from its own content, and clips sit outside the co-op compatibility digest; `done/E10--clip-timed-attacks` says a client-predicted use must close that gap first.
  - How the host bounds a swing rate a client declares. A swing rate sets damage per second, so accepting any rate in range is weaker than the shot-cadence check fire has. `E16--stat-driven-weapon-timings` research names a rival, revision-stamped speeds.
Decisions:
  - (owner, 2026-12-20) Hit timing comes from the swing clip's span; where it hits is the weapon's reach and arc, never the drawn blade. An animator moving a strike moves its hit window; widening a swing needs a wider arc.
  - (session 2026-12-20, not separately ruled) A combo marks each strike's span and a chain window in its clip. Reach and arc may be set per strike.
  - (session 2026-12-20, not separately ruled) Combo and quick-melee state extends the weapon state machine on the host, predicted by the client like fire. Share one strike-sequence vocabulary with NPC attack phases rather than a player-only one.
  - (session 2026-12-20, not separately ruled) A melee weapon follows the weapon-leads, hands-follow rule from clips and hands; fists and quick melee are arms-led.
  - Attack speed uses the start rule from `E16--stat-driven-weapon-timings`: the peer that starts a swing fixes its playback rate and sends it with the start. `E21--weapon-clips-and-hands` implies a fitted clip's rate from its latched duration, so a swing may send the duration instead (owner, 2026-12-21). The rate comes from an `attack` entry added to the wielder's `weaponSpeed` block.
Candidate ideas, not decided:
  - An arc that sweeps across the span (left to right) instead of checking all at once.
  - A `postretro` CLI check that traces the blade tip during each span and warns when it leaves the arc.
  - Hitstop: freeze one character or the whole clock.
Non-goals:
  - Lunge (its own roadmap item, can build beside melee).
  - Executions and glory kills.
Proof: to draft.
Open owner questions (with recommendations to bring):
  - Which clip times a player's swing, first- or third-person? Recommend one host-resolved span both views fit to.
  - Is quick melee universal fists, or an equipped melee item?
Route: brief (likely resumable)
Why this route: a new resolution mode, weapon state-machine change, wire and prediction surface, and a modder-facing combo vocabulary.
Next action: draft after `E21--weapon-clips-and-hands` is promoted (Fable agent writes the first draft).
```
