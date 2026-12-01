# E10--enemy-death-lifecycle — research

Read at a9b80000. Claims cite symbols; each carries **verified** (read this session) or **hypothesis**, with confidence.

## Basis: what an author can express today

The authoring surface for an enemy's death is the impact policy (`defineImpactEvent`, manifest `events`). Its target effects are a closed set (`TargetHandle` in `sdk/types/postretro.d.ts`): `despawn({ afterMs? })`, `setHealth(value, { afterMs? })`, `playAnim`, `setState`, statuses, sentiment. Gates read `healthBefore`, `healthAfter` (unfloored), `maxHealth`, per-entity `state`, damage type, layers. **Verified, high.**

| Variant | Expressible today? | How | Evidence |
|---|---|---|---|
| Timed corpse | Yes | `playAnim("death")` + `despawn({ afterMs })` at the kill edge | `content/dev/scripts/combat-lifecycle.ts` `enemyDeath`, `CORPSE_LINGER_MS = 4_000` — **verified, high** |
| Gib on overkill | Yes, removal only | `healthAfter.le(-3)` → `despawn()`; no gib visuals exist (no "gib" anywhere in `crates/`) | `FINISHER_OVERSHOOT`, `enemyDeath` gib row — **verified, high** |
| Revive in place (Quake zombie) | Yes, timer only | `setHealth(maxHealth, { afterMs })` at the kill edge; gib despawn clears the queue | `combatZombieLifecycle`; `impact_effects::mark_terminal_despawn` clears `pending` — **verified, high** |
| Revive cap | Yes | per-entity `setState`/`state` counter as a gate | `TargetHandle.state` — **verified, high** |
| Permanent corpse | Body yes, kill no | omit `despawn`; the body persists, but its kill is never reported, so `progress` never counts it | `FrameEndRemoval::report_to_progress` is the only caller of `ProgressTracker::on_entity_killed` outside tests (`frame_loop/mod.rs`, `observability/driver.rs`) — **verified, high** |
| Corpse budget | No | nothing counts bodies or evicts them | no such state in `crates/sim` — **verified, medium-high** (absence) |
| React to an enemy's death (wave count) | No | no reaction source fires per NPC death; `npcs()` has no `.on`; impact effects are closed and cannot fire a reaction | `NpcGroup` in `sdk/types/postretro.d.ts`; `scripting.md` §12 — **verified, high** |
| Name, set or read an enemy's stage | No | `lifeStates` requires player movement; `life_state_commands::set_life_state` warns "is not a player pawn" and skips | **verified, high** |
| First-kill and frag awards | Partly | kill edge and overkill are impact facts; awards are store writes to `impact.source`. A policy cannot tell a down body from a corpse (`healthBefore.le(0)` holds for both) | §Kill counting — **verified, high** |
| Condition-based revive (no player near, ally necromancer) | No | `setHealth` is reachable only from an impact policy; reactions have no NPC heal verb; cross-entity writes wait on `scripting.md` §11 | — **verified, medium** |
| Gib a timed corpse during its linger | No | a queued despawn makes the body "terminally committed"; later hits do nothing | `is_terminally_committed_to_removal`; `commands/local.rs` skip; test `local_pellet_policy_stops_after_target_commits_to_queued_despawn` — **verified, high** |

"Revive is implemented" holds on both sides: player revive is `done/E18--player-revive-assist` (assist hold, life states); enemy revive is the zombie's deferred `setHealth`. **Verified, high.**

## Premises (engine mechanics a decision rests on)

**P1. Death fate is already implicit in two components.** `HealthComponent.death_handled` + `pending_kill_credit` (latched by `scripting_systems::health::sweep_deaths`) and `DeferredEffectComponent.pending` (queued `SetHealth` / `Despawn`, `inert`). A depleted body with a queued positive `SetHealth` is "down"; with a queued or immediate `Despawn` it is removal-committed; with neither it is a permanent body. No stored "corpse" marker exists. **Verified, high.** This was the basis of the derived-fate rival (R1); the owner chose named states instead.

**P2. Policies settle before the sweep that latches their kill.** In-tick hits evaluate policies right after damage (`scripting.md` §2); the death sweep is stage 12 (`entity_model.md` §5), after weapons, projectiles, statuses. Script damage outside a tick evaluates at next tick start or frame end; a frame-end drain can zero and despawn before any sweep (`FrameEndRemoval::depleted`). Remote client hits run their own sweep after authorization. So at the sweep, a body's fate queue is known. **Hypothesis, medium-high** — the ordering is documented; the remote-hit sweep path was not traced.

**P3. Quiescence.** `is_quiescent` = depleted OR terminally committed. AI (`ai::lib`, `apply`), steering separation (`agent_steering`), pin escape and mover blocking skip quiescent agents; `agent_steering::corpse::tick_corpses` gives them gravity and carry, keeping path state for a revival. **Verified, high.**

**P4. How a body takes hits differs by producer.**
- Ray candidates: `hit_zones::for_each_hittable_candidate` walks every Health, Mesh and HitVolume entity; `nearest_entity_hit_ignoring` skips only `inert`. A down or lingering corpse intercepts hitscan, pellets and projectiles. **Verified, high.**
- Hitscan/pellet on a down body: damage and policies run (`weapon/mod.rs` test `zero_hp_entity_on_ray_remains_targetable_before_terminal_removal`). On a removal-committed corpse: the ray stops there, FX spawn, no damage and no policy (`commands/local.rs`; netcode `apply_valid_hit_record` refuses). A 4 s dev-mod corpse is a 4 s shot sponge. **Verified, high** (sponge effect inferred from the two, high).
- Projectile direct hit on a depleted non-player: spent without damage (`projectile_stage` `target_is_damage_eligible`; netcode refuses projectile records on ineligible targets). **Verified, high.**
- Splash: skips depleted non-players (`splash.rs` `is_damage_target_eligible`). **Verified, high.** So rockets cannot gib a downed zombie or corpse today; only hitscan can.
- Crush: raises an impact on a living enemy or a corpse alike (`docs/level_design.md` "Gibbing a crushed corpse"; `movement.md` §6). **Verified (doc), medium.**
- AI attack gate refuses depleted targets (`targeting::selected_target_alive` → `is_damage_target_eligible`); selection itself holds no aliveness policy (`entity_model.md` §7c). **Verified, high.**

**P5. Revive keeps identity.** Positive `set_health_absolute` clears the latch and credit; `impact_effects::resume_recovered_brain_presentation` requests the rest clip; no despawn occurs, so the `NetworkId` and mapping persist. **Verified, high** (network id by construction).

**P5b. Where a revive lands.** `setHealth` without `afterMs` writes at once through `impact_effects::set_health_inner` → `set_health_absolute`; with `afterMs` it queues a `SetHealth` that `tick_deferred_effects` lands through `set_health_absolute`, then requests the rest clip if the body was depleted and recovered. `set_health_absolute` also serves player respawn and grants (E18), so a stateless-revive refusal belongs in the two impact-effect landings, not there. No other path raises a non-player's health: `grantHealth` addresses only `impact.source`, group damage refuses negative amounts. Whether a target is stateless is not knowable when a policy binds, because its tag filter matches by map tags. **Verified, high.**

**P6. Replication of a body.** Enemies replicate Transform and mesh animation state; Health and Brain are host-only (`networking.md` §Presentation events vs. replicated state, §Connected-client spawn suppression). A client display copy carries a non-damageable hit volume. An unchanged body costs no bytes after ack (`net::replication` `ingest_tick`, wire-mirror equality), but every snapshot walks the replicable set, and a late joiner's backlog holds one `FullBaseline` per body under the 16 KiB join budget. **Verified, high.** A client cannot tell a corpse from a live enemy except by animation name. **Verified, medium-high.**

**P7. Linear scans.** Ray queries are a linear scan of candidates (`entity_model.md` §9 non-goal: no spatial partitioning); `tick_corpses` scans every agent. Corpse count multiplies per-pellet and per-tick cost. **Verified, high.** Skinned draw cost of a held death pose: **not measured.**

**P8. Hard limits.** Registry slots are bounded at `u16::MAX` (`EntityRegistry::try_spawn`); a slot retires when its generation overflows. **Verified, high.**

**P9. Level change.** Level unload destroys every entity; seams carry players only; revisited-map state is unsupported (`entity_model.md` §3, §7e). **Verified, high.** Bodies never cross and reset on every load and `restartLevel`.

## Player life states: the shape enemies reuse (owner answer: named enemy life states)

All **verified, high** unless marked.

| Piece | Player today | Enemy |
|---|---|---|
| Declaration | `components.lifeStates` (`LifeStatesDescriptor`: `initial`, `states`, optional `rejoin`); requires player movement (`startup/life_state_validation.rs`); closed `LifeStateProfile` keys, unknown keys reject | Same key and shape on non-player descriptors; `rejoin` rejected; profile keys are the body keys (`body`, `shots`, `splash`), and player keys reject |
| Names | One mod-wide table, at most 255 names (`life_state_names`); `life_state_inputs::resolve_life_state_id` binds a read by name; a name a pawn lacks reads false; `rebuild_life_state_table` on reload | Same table, so `"down"` means one id for players and enemies |
| Storage | `PlayerMovementComponent.life_state` (u8), `life_state_elapsed_ticks`, `life_state_table_revision`, capability stamps derived at `enter_life_state` | Host-only field, no movement component; elapsed time not needed (no consumer) |
| Writes | `setLifeState` on `players()` / `on.player` / `on.activators`, `source.setLifeState` in impact policies, `respawn({ lifeState })`; all route `life_state_commands::set_life_state`; current state is a no-op | `target.setLifeState(name, { afterMs? })` in impact policies; deferred form joins the deferred-effect queue beside `SetHealth`/`Despawn` |
| Reads | `inLifeState` in player events and crossings, `source.inLifeState`, `assist.target.inLifeState`, `player.lifeState`, `player.lifeStateMs` | `target.inLifeState(name)` in impact policies |
| Events | `players().on(becomes(inLifeState(…)))` — a condition evaluated per player per tick; discrete `assistReceived()` | Discrete `entersLifeState(name)` on `npcs({ tag }).on`: entries come only from authored writes, so the engine knows each one; a per-tick condition over hundreds of NPCs costs a horde for nothing |
| HP coupling | "HP never changes a declared pawn's state" (`scripting.md` §12) | Same. Quiescence keeps today's HP rule and adds body states |
| Replication | State byte, elapsed and table revision ride player movement; profiles and the name table ride `TuningPayload`, because client movement replay and input gates read them (`networking.md` §What gates) | No client gate reads an enemy state; only the resolved rays-pass bit replicates |
| Capabilities | movement, look, fire, switchWeapon, reload, use, touch, occupancy, damageable, assistable — all but damageable and assistable gate a player's own input | None apply. `damageable` (gates projectile, splash, AI attack, knockback but not hitscan) is replaced for enemies by `body` plus the corpse hit keys |

**Door for `drafts/E10--npc-response-to-downed-targets`.** That draft reads a target's life state (`brain.targetInLifeState`, `candidate.inLifeState`), reading false for a non-player, and lists downed NPC targets as a non-goal held in per-entity state. With enemy life states its reads can resolve NPC targets by the shared name table, so an infighting NPC can skip a downed zombie, and its non-goal's premise no longer holds. Not edited here.

## Kill counting (owner: authored counts are entry reactions; `progress` stays here, retimed)

- **Event pattern.** A reaction on `entersLifeState("dead")` runs `updateState(slot, read(slot).plus(1))`; a crossing on that slot fires the gate. `updateState` (`player-events.ts`); `LevelManifest.crossings`. **Verified, high.**
- **`progress` today.** `ProgressTracker` (`reaction_dispatch/progress.rs`) counts install-time tag members; its only kill feed is `FrameEndRemoval::report_to_progress` at removal (`frame_loop/mod.rs`, `observability/driver.rs`), so a corpse that stays never counts. Runtime spawns never count. **Verified, high.**
- **Retimed here.** `on_entity_killed` moves to the tick a member becomes a corpse (corpse-state entry, or zero health in no body state); removal at zero health still counts a member that never became one (the frame-end drain case, `FrameEndRemoval::depleted`). A revive and second death must not re-count: the tracker's per-member killed set already de-duplicates (hypothesis, medium — not traced).
- **Retirement belongs to the encounter brief**, with live wave counts, so `progress` consumers migrate once: `combat-demo-reaction.ts`, `coop-presentation-test.ts` / `.luau`, `teleporters.ts` / `.luau`, `docs/scripting-reference.md` §progress, the map READMEs. **Verified, high** (by grep).
- **XP** rides the impact row that sets the state, which names `impact.source`; an entry event has no killer. Today `ammoOnKill` pays dummies on each down, `secondWind` pays a downed player who kills, `enemyDeath` pays nothing. **Verified, high.**

## Budget exemption (owner: a map placement key, on a character and on a spawner)

| Precedent | What it shows | Source |
|---|---|---|
| `AiEnemy` FGD base: `enabled_on_spawn`, `always_active` | Set-piece keys on any descriptor-backed enemy placement, `0`/`1`; read at spawn; a bad `always_active` value fails the build and, in a PRL anyway, logs an error and takes the default | `sdk/TrenchBroom/postretro.fgd`; `data_archetype::always_active_on_spawn`, `ai_aggro_armed_on_spawn` — **verified, high** |
| Placement-seeded state survives descriptor reload | The aggro gate is placement state the refresh planner does not replace | `ai_aggro_armed_on_spawn` doc comment — **verified, high** |
| Spawner keys handed to spawns | `spawned_tags` is parsed from the raw KVP table (`entity_spawner::spawned_tags_from_entity`), stored on `SpawnerComponent` and stamped on every spawn (`spawner.rs`); the spawner's own `_tags` never pass | **verified, high** |
| Per-instance descriptor overrides | `DescriptorMapOverride` covers light and emitter initial values only | `provenance.rs` — **verified, high**; not the right family |

So `keep_corpse` is offered on any placed entity with health — enemies, breakables, any body the budget could evict — through a new FGD base class `Damageable` that `AiEnemy` inherits and a mod's health-bearing classes extend (mod classes already inherit engine bases: "every concrete AI-enemy FGD class must inherit `AiEnemy`"), and directly on `entity_spawner`. `SpawnerComponent` carries it beside `spawned_tags`, and every spawn is stamped with it. Nothing else needed the dropped `budget: false` state key: exemption is per body, not per state.

## Corpse-hit default precedent

| Mod default | Per-descriptor field | Resolution | Source |
|---|---|---|---|
| `ModManifest.defaultDamageType` | weapon `damageType` | omitted field takes the mod default | **verified, high** |
| `ModManifest.defaultWeaponPlacement` | weapon placement | whole-value tiers: per-weapon > mod default > engine | **verified, high** |
| `ModManifest.movers.autoCloseMs` | map `auto_close_ms` | authored map value overrides | **verified, high** |

With named states, corpse hits are corpse-state profile keys, and the mod default is a default state table, `defaultNpcLifeStates`, resolved whole-value. Clients do not pick splash receivers: the host marches a client splash shot and applies splash from its own detonation (`networking.md` §Combat authority), so only "shots pass" replicates. **Verified (doc), high.**

## Encounter waves (owner: separate brief, drafted later)

What authors can express today, for that brief. Seams: spawner members (`fire()`, host-only, `crates/sim/src/spawner.rs`), `progress`, level `reactions` / `events` / `crossings`, `wait` / `fire`, store slots.

| Example | Today | How, or the gap | Confidence |
|---|---|---|---|
| Next wave after all map-placed enemies die | Expressible | `progress { tag, at: 1 }` → spawner `fire()`; fires at removal | verified, high |
| Next wave after a spawned wave dies | Small gap | `progress` ignores runtime spawns; an impact-policy store relay plus a crossing works with a hard-coded size | verified (pieces), medium |
| Champion after a wave / fodder after the champion | Expressible or small gap | as above, by placed or spawned | verified, medium-high |
| Spawn on champion health below a threshold | Small gap | no NPC health source; impact-policy relay to a slot and a crossing | verified (pieces), medium |
| Time-based | Expressible | `wait` steps; a `wait` then `fire` chain repeats (repeat across a `wait` not traced) | medium |
| Recursive spawning | Small gap | spawned NPCs carry `spawned_tags`; spawns still come from fixed spawners | verified, medium-high |
| Spawn at the dying enemy | Missing | no effect spawns | verified, high |

This brief's entry events replace the store relays for every death-gated row.

## Commitments touched

| Commitment | Source | This brief |
|---|---|---|
| Zero HP is inert; the engine holds no death policy | `done/E16--impact-death-lifecycle`; `scripting.md` §10.4, §11 | Kept. States change only by authored verbs; the budget is accounting, not policy. |
| Kill report fires off removal; a revive never inflates kills | `done/E16--impact-death-lifecycle` | Diverges on timing, keeps the guarantee. `progress` counts at the corpse transition, so a corpse that stays counts. A stateless body counts at zero health, which E16 avoided because a zombie could then count per down; that is allowed here exactly because a stateless body can no longer revive (positive health writes on it are refused), so it has no second down to count. Down states, the only revivable bodies, never count. |
| HP never changes a declared state; names select closed profiles | `done/E18--player-life-states`; `scripting.md` §12 | Extended to enemies. |
| E16 put enemy downed/stagger in modder-owned per-entity state | `done/E18--player-life-states` | Diverges for down and dead: they become engine-known states so budget, hits and events can read them. Stagger stays per-entity state. |
| A corpse's fate (despawn, gib, revive) is mod policy | `movement.md` §6 | Kept. |
| Death is not a graph transition | `entity_model.md` §7c | Kept: life states are not behavior-graph activities. |
| Statuses evict least time left; particles refuse new spawns | `entity_model.md` §2, §8 | Evict-oldest follows statuses (R3). |
| Mod-wide default with per-map override | `movers.autoCloseMs` + `auto_close_ms` | Followed for the budget. |
| Mod default under a per-descriptor field, whole-value | `defaultWeaponPlacement` | Followed for `defaultNpcLifeStates`. |
| Remote enemy removal presents at the render tick | `ready/coop--remote-presentation-timeline` | Eviction and gib ride it unchanged. |

## Rejected rivals

- **R1 Engine-named facts, no author stages** — the strongest rival (validate-plan): an engine `down` fact (a revive is queued), a `corpse` fact set by an effect such as `target.becomeCorpse()`, and a `becameCorpse` entry event. It covers revivable, corpse, gib, budget and kill counting with less surface. Named states win on three things it cannot give. One vocabulary: `inLifeState` already reads players (`source.inLifeState`, player events, `assist.target.inLifeState`), and one name table makes `"down"` one id for both. Author-defined stages: a mod can add `stunned`, `burning`, `storyDead` and attach reactions to entering each, where the rival fixes two engine stages and one event. The door: `drafts/E10--npc-response-to-downed-targets` reads a target's life state by name; with named NPC states those reads cover enemy targets with no new fact. Cost accepted: a declared table per enemy, softened by `defaultNpcLifeStates`.
- **R2 Declarative descriptor `death` block** (`death: { linger, gibBelow, revive }`). Death keys on impact facts the policy already reads; a block duplicates the policy language with less reach.
- **R3 Refuse new corpses past the budget** (particle precedent). The newest death is the one a player watches; evicting the oldest unseen pops out of view.
- **R4 Per-tick condition events for NPCs** (`becomes(inLifeState(…))` as players have). Exact entries are known at write time; a condition per NPC per tick costs a horde and misses an entry and exit within one tick.
- **R5 Retire `progress` in this brief.** Its consumers would migrate to hard-coded counts now and again when live wave counts arrive; the encounter brief retires it once, with the replacement.
- **R6 Exemption as a `budget: false` corpse state, or an impact effect.** Exemption is per character, and a spawner must hand it to its spawns; a map key does both with the `spawned_tags` hand-down.

## Doors

- **Hordes.** AI at scale was measured at 64–128 engaged and 500–1,000 placed (`done/perf-ai-tick-cost`, `done/E10--ai-tick-scheduling`). Waves make cumulative deaths unbounded; the budget bounds bodies independently. Size default and ceiling on a horde stress row.
- **Seamless transitions (E25).** Bodies reset at every load (P9). A bounded per-level corpse set is what a future revisited-map record would persist.
- **Saves.** Entity serialization is a non-goal (`entity_model.md` §9). A future live-world save adds the state id per NPC and the budget order.
- **Co-op presentation.** Removal presents at the render tick (`ready/coop--remote-presentation-timeline`); a client-visible NPC state (a downed marker) would add the state byte and tables to the wire, as players have.
- **Gore and gibs.** Separate brief. It attaches its presentation to the drawn removal of a corpse entry.
- **Finer hit keys.** `shots` covers hitscan, pellets and projectiles as one switch, and down states take no hit keys (validate-plan foreclosure). "A down body ignores splash" and "rockets pass a corpse, pellets stop" are not expressible. Accepted; a split key or a down-state hit key is additive later.
- **Necromancer, group `setLifeState` on NPCs, revive by condition.** Named states give them a target; each waits for a consumer.
- **Encounter waves.** Gate on entry events, and retire `progress` with live wave counts.
- **Registry capacity** (P8): the budget keeps a long wave session's live slots bounded.

## Not verified

- Remote-client hit sweep ordering versus policy evaluation (P2).
- Per-body render cost of a held skinned pose; per-body CPU cost at scale.
- Whether client hitscan prediction includes display-copy hit volumes of bodies (expected yes: Mesh entities are ray candidates).
- Whether `rebuild_life_state_table` remaps any non-player holder today (none exist).
