# E16--melee

`/draft-session` handoff, not yet a brief. Third stride of Epic 21's weapon-animation sequence: builds after `ready/E21--weapon-clips-and-hands/` and `in-progress/E16--stat-driven-weapon-timings/` land. `done/E16--combat-allegiance/` and `done/E10--npc-equipment-sets/` have landed. The roadmap's Epic 16 `melee` entry holds the 2026-12-15 rulings.

## Handoff

```markdown
Problem: Players have no melee. NPC contact attacks are a separate system: one check on the chosen target, on the ground plane, with no knockback. The roadmap rules one melee vocabulary for every wielder (owner, 2026-12-15).
Outcome: Any wielder swings a melee weapon. A swing hits everyone within its reach and arc during its hit window, once each, whom friendly-fire rows allow. Weapons chain strikes into combos, a universal quick melee works with any weapon in hand, NPC contact attacks become melee weapons, knockback takes an authored direction, and attack speed is a player or NPC stat.
Read at: main caf2a1aa1. Unmerged, read by ref: origin/claude/confident-lovelace-7xhq5e @ 06ad1829f (timings: tasks 1-5 and 8 done), origin/integration/viewmodel-motion-body-spacing @ d7dac9fa3 (body spacing contract). Weapon clips and hands is a design only: no code to check against.

Verified facts: (* = also spot-checked by the orchestrator)
  Hits
  - * `apply_valid_hit_record` (netcode lib.rs) checks target liveness, a finite point, static-world sight from the attacker's live eye, distance to the declared point within range x `HIT_RANGE_TOLERANCE`, and the friendly-fire verdict. It never compares the point with the victim's position, checks no facing, and does not refuse a second record on one victim.
  - * `ingest_hit_declaration` retires the shot on its first declaration and reads at most `pellet_count` records. One declaration per shot id.
  - The host keeps no position history. A client aims at bodies drawn 50-250 ms in the past.
  - * Hitscan knockback direction is declared point minus fire origin, so the client's point sets it. The victim's client adopts the replicated velocity; it does not predict it.
  Cadence
  - `deliver_due_start` (activation_admission.rs) already bounds starts by client ticks and by host time (150 ms tolerance). Lanes are Primary and Secondary, each with its own program. The cadence record is per weapon slot.
  - Timings branch: `host_switch_timing.rs` clamps the client's declared lower and raise to 60 s and never compares them with its own values. The client's switch speed arrives by tuning payload in task 6, not built yet.
  Timing content
  - No digest covers models, clips or clip events. `done/E10--clip-timed-attacks`: a client-predicted use of events must close that gap first.
  - `TuningPayload` already carries host-derived per-weapon values and resends on change. A real change cancels the client's future weapon work.
  - Clips are known only after the level-install model sweep, never when descriptors load. A connected client builds its weapons from the payload, after its own install.
  - A clip event's `end` is accepted and ignored today; clips and hands turns it into a span.
  - NPC clip moments fire on the tick whose window crosses the event (`clip_clock.rs`). A missing event leaves the attack untimed, with a warning.
  Weapon machine
  - `WieldableState` lives on `WeaponComponent`. Burst is a step list `[Shot, Wait, Shot]` walked by one `ActivationCursor`. Blocked presses are consumed, not buffered.
  - * Charge and burst cancel. Shell loading can be preempted. Only a lower abandons a magazine reload. A client does not predict reloads.
  - `run_local_weapon_command_inner` returns without an active wieldable. Shot ids are (pawn, start tick, lane, ordinal), with no weapon. The inventory has one active index and no off-hand.
  - The input command has no spare field: a new button needs an `Action`, a `Command`, a default binding and a wire version.
  - `ResolutionMode` is mostly tested with `==`, so the compiler will not flag a third variant at each site.
  NPC contact attacks
  - * Contact damage applies in the AI stage with a zero impulse. * Range is horizontal, against the chosen target only. Sight and a 15 degree facing check gate it; nothing checks height.
  - * An NPC weapon attack works only with a projectile-resolving weapon.
  - An NPC can hold a weapon with no model: a `mesh.mounts` entry with no `attachments` is built in.
  - `queueRange`, turns, standoff and whiff cooldown read the attack's own fields. `leap` reads standoff.
  - Users: 14 TypeScript and 13 Luau attack declarations in content/dev/scripts, sdk/behaviors/reference, type tests, about 30 docs lines, and roughly 45 test files, most in `ai`.
  Queries
  - `entities_in_sphere` (splash.rs) tests a sphere against body volumes with optional occlusion; no arc, not zone-aware. `nearest_entity_hit_ignoring` is zone-aware, nearest only.
  - Spacing branch: `min_body_distance` owns the spacing floor (player to NPC 0.7 m, player to player 0.5 m at default sizes). No attack or standoff code reads it yet; its contract says melee reach, standoffs and lunge stops read it.
Not verified:
  - That `sample_into_registry` runs before client shot resolution in a frame.
  - Tuning payload growth from added windows (estimated 1-2 KB).
  - Clip timing for NPCs on slow AI tick tiers.

Decisions:
  - (owner, 2026-12-20) The swing clip's span times a hit. The weapon's reach and arc place it, never the drawn blade.
  - (owner, 2026-12-22) A player's swing is timed by its first-person clip; the third-person clip stretches to match. An NPC's swing is timed by its body clip.
  - (owner, 2026-12-22) A weapon may author its hit windows in milliseconds. A clip's span wins where there is one, so a weapon works before it has art.
  - (owner, 2026-12-22) Quick melee swings a real weapon in its own slot, outside the switch cycle, fists by default, on its own button, with any weapon in hand. It interrupts a charge or a reload; a magazine reload loses its progress, as a switch costs today.
  - (owner, 2026-12-22) A converted NPC attack hits everyone in reach and arc whom friendly-fire rows allow, not only its target. Height counts. Existing attacks keep close to today's timing and range.
  - (session, shown to the owner) The attacking client declares hits, as guns do. The host also checks reach, arc, that the victim is near the declared hit, and one hit per victim per swing.
  - (session, shown to the owner) The host reads each weapon's windows from its own clips and sends them as numbers, so differing files cannot disagree.
  - (session, shown to the owner) Swing cadence goes through the existing start admission, bounded by the attack speed the host itself evaluated. `attack` joins `weaponSpeed`.
  - (session, shown to the owner) Each strike of a combo has its own window, reach and arc, plus a chain window. A slightly early press is kept for the next strike.
  - (session, shown to the owner) Reach is authored and checked with the body spacing floor in mind; a reach that can never hit is refused or warned.
  - (session, shown to the owner) One resumable brief; NPC conversion is its last phase, and contact attacks are removed in it.
Conflicts the brief must settle in the open:
  - Clips and hands says a clip never changes gameplay and leaves `clips` out of the tuning payload. A swing's span is gameplay, and its window is sent.
  - The timing rule has the peer that starts an action fix its duration and send it. The host bounds a swing by its own speed. Say what happens when a stat changes between the two.
  - A swing's window outlives one tick, but a shot takes one hit declaration. Say when hits are declared and how a victim's damage arrives without a wait the player feels.
Non-goals: lunge (own roadmap item), executions, hitstop.
Proof: to draft. Both sides of each check: a hit it must refuse and one it must allow, under injected latency; a crowd in one swing; a stat change mid-swing; a swing with no clip.
Open owner questions: the modder-facing surface (melee weapon, combo strikes, quick-melee slot, knockback direction). Propose one shape; show rivals as code in research.md.
Route: brief, resumable
Why this route: a new resolution mode, a wire and prediction surface, a modder-facing vocabulary, and a content migration in ordered phases.
Next action: draft
```
