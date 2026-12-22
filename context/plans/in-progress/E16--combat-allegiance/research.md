# E16--combat-allegiance — research

Read at c7811675. Derivation and findings behind the brief; the brief's Decisions are normative.

## Producers
Every producer, its exclusion today, and whether it names an attacker.

| Producer | Path (symbol) | Excludes today | Attacker |
|---|---|---|---|
| Player hitscan and pellets | `resolve_nearest_hit_with_world` (crates/sim/src/weapon/mod.rs) | the shooter | yes |
| Remote hit declaration | `apply_valid_hit_record` (crates/netcode/src/lib.rs) | nothing by target kind | yes |
| Projectiles | `projectile_collision_excludes` (crates/sim/src/sim/projectile_stage.rs) | owner, projectiles, presentation entities | yes |
| Splash | `emit_shot_splash_damage`, `entities_in_sphere` (crates/sim/src/sim/splash.rs) | owner only via `SplashDescriptor.self_damage` | yes |
| NPC ranged | `AttackOutcome::Projectile` (crates/ai/src/apply.rs) | as projectiles | yes |
| NPC contact | `AttackOutcome::Contact` (crates/ai/src/apply.rs) | hits only the selected target | yes |
| Status ticks | `run_status_stage` (crates/sim/src/sim/status_stage.rs) | — | the applier |
| Mover crush | crates/physics/src/kinematic_mover/blocking.rs | — | none |
| Script damage | crates/sim/src/health/reactions.rs | — | none |
| Trap shots | `ProjectileTrap` | — | none (`entity_model.md` §Components) |

Not verified: that every status tick and splash path carries the attacker id the gate needs.

## Order inside a hit today
- Knockback lands in `apply_weapon_impact_damage_with_source` → `apply_hit_knockback` before `apply_damage_with_context`, gated only on `is_damage_target_eligible` (test `direct_knockback_is_independent_of_damage_and_target_resistance`).
- `apply_damage_with_context` gates on raw > 0. Past the gate a hit dealing 0 points still pushes `ImpactDispatch`, fills awareness (`awareness.record_hit`) and resets damage recency. It records no retaliation (`BrainComponent::record_attacker_damage_in_life` returns early at ≤ 0) and no credit (`ContributorLedger::record`).
- So a row cannot be a damage multiplier alone: scaling raw to 0 before the chokepoint silences dispatch, scaling inside it still alerts, and knockback ignores both. The gate decides all three before either step.

## Factions
- Faction is an f32 in entity state (`FACTION_STATE_FIELD`): player 0 (`PLAYER_FACTION_INDEX`), default enemy 1, authored from 2. A player pawn leaves the field unset and reads 0; `apply_adjust_sentiment` (crates/sim/src/impact_policy.rs) uses `get_opt`, so a player side is a no-op today.
- `FactionRegistry::index_for_name` resolves authored names only. The prefix `@postretro.` is already reserved (`ENGINE_RESERVED_FACTION_NAME_PREFIX`), and run saves key the built-ins as `@postretro.player` and `@postretro.default-enemy` (crates/sim/src/scripting/state_persistence/mod.rs).
- No runtime branch keys player-ness on faction 0: the remaining references are the digest, save keys and the default spawn faction.
- Hostility lives only in targeting (`is_hostile`, `evaluate_candidate`, crates/ai/src/targeting.rs). `evaluate_candidate` rejects sentiment ≥ 0 unless the candidate has a retaliation rank.

## Live state precedent
Live sentiment is `FactionSentimentState`: host-only writes, a sparse snapshot record (`faction_sentiment_record` in crates/net/src/wire.rs; `FactionSentimentRecord` in crates/net/src/state_slots.rs), at most 4,096 diverged pairs, saved with the run, reset by a new run, rebased on content refresh (`networking.md` §Admission and content parity). Authored rows are hashed by `hash_faction_registry` (crates/postretro/src/mod_digest.rs).

## Healing
- Grants (`scripting.md` §10.8) add, clamp to capacity, warn on negatives and refuse to revive a settled stateless body. `grantLayer` refills a defense layer without restarting recharge.
- `setHealth` is absolute and refuses revival of a settled body as grants do; `setHealth(healthAfter + raw)` would heal an ally today. Target `grantHealth` wins on one chokepoint shared with pickups, so a later overheal or cap rule reaches every heal. No target-addressed write refills a layer; that waits for a consumer.
- Signed damage would ask every damage reader what a negative means: layer drain order, type multipliers and resist, retaliation, the contributor ledger, kill credit, the death latch. A heal against armor resist ×2 would refill the shield first at double rate and anger the target at its healer.
- Impact policies today read amount, raw, absorbed, broke, type, status and target facts. They cannot read faction, attacker identity or weapon (`IMPACT_DISPATCH_INPUTS`, crates/entities/src/components/impact_dispatch.rs). `impact.damageScale` lets a policy tell a protected hit apart without exposing faction.

## Content relying on same-faction damage
- `content/dev/start-script.ts`: row raiders → raiders `{ sentiment: 0, tolerance: 4 }`; `content/dev/scripts/faction-crossfire.ts`.
- `docs/scripting-reference.md` §Infighting.
- Tests: `projectile_peer_hit_reaches_retaliation_selection_in_the_same_simulation_tick`, `faction_crossfire_reference_content_reprioritizes_holds_and_stands_down`, `over_tolerance_same_and_cross_faction_attackers_beat_nearer_hostile`, the infight variant in `replan_stress_tests.rs`, and `multi_arena_tests` (`crossfire_factions`).
- `content/dev/scripts/faction-sentiment.ts` damages across a sentiment-allied pair of different factions; cross-faction defaults keep it working.

## Client prediction
Client resolution (`resolve_client_shot`, crates/sim/src/weapon/client_resolution.rs) is geometric and checks no faction. The predicted hit marker (`PredictedShotRecord.hitmarker_visible`) is bookkeeping only; nothing draws it yet. Impact bursts play locally at every contact and are never taken back.

## Pins
Orderings the Decisions imply but do not write. Acceptance rows cite them by id.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | A reaction on tick T calls `setFriendlyFire`; hits land on T, on a later tick of the same frame, and on the first tick of the next frame | The write queues to the frame-end drain, as the sentiment verbs do (`scripting.md` §12 system reactions; `SetSentiment` arm in `main.rs`) | Hits through the end of that frame read the old row; the first tick after the drain reads the new one. |
| P2 | Two `setFriendlyFire` writes to one pair drain in one frame | Drain applies steps in authored order; a `fire` target's steps after the firing body | The later write stands on the host, in the snapshot record and in the run save |
| P3 | A projectile launches on T; a reaction on T writes its pair's row; it lands after the drain | Faction stamped at launch; row read at landing | It takes the new row. A launch before a respawn or disconnect keeps the launch-time faction |
| P4 | The host changes a row; a client predicts with the previous snapshot's table and declares | Host reads its live table when the record applies; validation checks no entity occlusion (`networking.md` §Combat authority, Corpses that pass shots) | A record naming a body the live table passes is refused, with no damage or policy. A record naming a target behind a body that now stops lands. The client's local burst stands |
| P5 | A rocket lands after its player disconnected and applies a burn | The applying hit has no attacker entity (`splash.rs` `attacker`); the burn's applier keys by source id | The burn instance carries the rocket's stamped faction; each tick takes that pair's row at landing |
| P6 | A blast's receivers are 0 bodies, only protected bodies, or one hostile plus protected bodies | Candidate collection before damage; one post-blast policy drain if any receiver registered | 0 or only protected: no drain, `hit_accepted` false. One hostile: one drain; protected receivers change nothing |
| P7 | A rocket stops on a drone under `{ damage: 0, knockback: 1 }` | Direct push, then blast (`splash_march.rs`); each is one hit | Each passes the gate; both pushes land, as direct and radial pushes compose |
| P8 | A hit the row reduces to nothing reaches a shielded body | Gate before knockback and the chokepoint | The layer's last-hit stamp is unchanged. A dispatch-only hit leaves it unchanged too (owner) |
| P9 | A content refresh changes an authored row while the overlay holds that pair | Rebase before replication resets (`networking.md` §Admission and content parity) | An overlay row equal, after canonicalizing defaults, to the refreshed row leaves the sparse set; a diverged one stays |
| P10 | A connected client runs a reaction with `setFriendlyFire`; later its session ends | Host-only write; client converges on the host record; session end restores the boot world (`scripting.md` §5) | No local change before the host record; after the session ends, the client reads its authored table |
| P11 | A staged reload drops a damage type a live row's `dispatch` names, or reorders the mod's damage types, while the overlay holds that row | Rebase resolves live rows by type name before the next snapshot encodes them | A dropped type removes the whole live row with one warning, and the pair reads its authored row; a reorder keeps the row naming the same type, and a loopback client's next record decodes it as that type |
