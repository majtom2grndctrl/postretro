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

**P2. Policies settle before the sweep that latches their kill.** In-tick hits evaluate policies right after damage (`scripting.md` §2); the death sweep is stage 12 (`entity_model.md` §5), after weapons, projectiles, statuses. Script damage outside a tick evaluates at next tick start or frame end; a frame-end drain can zero and despawn before any sweep (`FrameEndRemoval::depleted`). Remote client hits apply either in-tick, before the tick's sweep, or in the post-tick flush that waited on that tick's authorization, which runs its own sweep (`host_flush_pending_hit_declarations` → `host_run_remote_hit_death_sweep`, before player events in `frame_loop`). So at a sweep, a body's fate queue is known. **Verified, high.** The owner made the sweep the point a death settles; the flush's sweep settles by the same rule.

**P3. Quiescence.** `is_quiescent` = depleted OR terminally committed. AI (`ai::lib`, `apply`), steering separation (`agent_steering`), pin escape and mover blocking skip quiescent agents; `agent_steering::corpse::tick_corpses` gives them gravity and carry, keeping path state for a revival. **Verified, high.**

**P4. How a body takes hits differs by producer.**
- Ray candidates: `hit_zones::for_each_hittable_candidate` walks every Health, Mesh and HitVolume entity; `nearest_entity_hit_ignoring` skips only `inert`. A down or lingering corpse intercepts hitscan, pellets and projectiles. **Verified, high.**
- Hitscan/pellet on a down body: damage and policies run (`weapon/mod.rs` test `zero_hp_entity_on_ray_remains_targetable_before_terminal_removal`). On a removal-committed corpse: the ray stops there, FX spawn, no damage and no policy (`commands/local.rs`; netcode `apply_valid_hit_record` refuses). A 4 s dev-mod corpse is a 4 s shot sponge. **Verified, high** (sponge effect inferred from the two, high).
- Projectile direct hit on a depleted non-player: spent without damage (`projectile_stage` `target_is_damage_eligible`; netcode refuses projectile records on ineligible targets). **Verified, high.**
- Splash: skips depleted non-players (`splash.rs` `is_damage_target_eligible`). **Verified, high.** So rockets cannot gib a downed zombie or corpse today; only hitscan can.
- Crush: raises an impact on a living enemy or a corpse alike (`docs/level_design.md` "Gibbing a crushed corpse"; `movement.md` §6). **Verified (doc), medium.**
- AI attack gate refuses depleted targets (`targeting::selected_target_alive` → `is_damage_target_eligible`); selection itself holds no aliveness policy (`entity_model.md` §7c). **Verified, high.**

**P5. Revive keeps identity.** Positive `set_health_absolute` clears the latch and credit; `impact_effects::resume_recovered_brain_presentation` requests the rest clip; no despawn occurs, so the `NetworkId` and mapping persist. **Verified, high** (network id by construction).

**P5b. Where a revive lands.** `setHealth` without `afterMs` writes at once through `impact_effects::set_health_inner` → `set_health_absolute`; with `afterMs` it queues a `SetHealth` that `tick_deferred_effects` lands through `set_health_absolute`, then requests the rest clip if the body was depleted and recovered. `set_health_absolute` also serves player respawn (E18), so a stateless-revive refusal belongs in the landings, not there. Grants also raise a non-player: `grant::grant_health` writes `current + amount` through `set_health_absolute` with no depletion check; `source.grantHealth` resolves any live source, NPC damagers included (a projectile credits its owner, a status tick its applier); a reaction `grantHealth` with `kind: "npc"` or a raw `tag` passes validation (`group_target`) and `grant::dispatch_health` grants every resolved target. A trigger-bound `grantHealth` lands outside `dispatch_health`: `TriggerCommand::GrantHealth` resolves its group or tag targets and calls `grant_health` directly (`trigger_commands`). The refusal covers those landings too (owner). Group damage refuses negative amounts. Whether a target is stateless is not knowable when a policy binds, because its tag filter matches by map tags, so the refusal is a landing check. **Verified, high.**

**P6. Replication of a body.** Enemies replicate Transform and mesh animation state; Health and Brain are host-only (`networking.md` §Presentation events vs. replicated state, §Connected-client spawn suppression). A client display copy carries a non-damageable hit volume. An unchanged body costs no bytes after ack (`net::replication` `ingest_tick`, wire-mirror equality), but every snapshot walks the replicable set, and a late joiner's backlog holds one `FullBaseline` per body under the 16 KiB join budget. **Verified, high.** A client cannot tell a corpse from a live enemy except by animation name. **Verified, medium-high.**

**P7. Linear scans.** Ray queries are a linear scan of candidates (`entity_model.md` §9 non-goal: no spatial partitioning); `tick_corpses` scans every agent. Corpse count multiplies per-pellet and per-tick cost. **Verified, high.** Skinned draw cost of a held death pose: **not measured.**

**P8. Hard limits.** Registry slots are bounded at `u16::MAX` (`EntityRegistry::try_spawn`); a slot retires when its generation overflows. **Verified, high.**

**P9. Level change.** Level unload destroys every entity; seams carry players only; revisited-map state is unsupported (`entity_model.md` §3, §7e). **Verified, high.** Bodies never cross and reset on every load and `restartLevel`.

## Player life states: the shape enemies reuse (owner answer: named enemy life states)

All **verified, high** unless marked.

| Piece | Player today | Enemy |
|---|---|---|
| Declaration | `components.lifeStates` (`LifeStatesDescriptor`: `initial`, `states`, optional `rejoin`); requires player movement (`startup/life_state_validation.rs`); closed `LifeStateProfile` keys, unknown keys reject | Same key and shape on brain-bearing non-player descriptors; a brainless one rejects `lifeStates` (owner: a training dummy is an NPC whose brain does nothing; a breakable stays stateless); `initial` names a living state, and a body state there rejects load (owner: set-dressing corpses are breakable props); `rejoin` rejected; profile keys are the body keys (`body`, `shots`, `splash`), and player keys reject |
| Names | One mod-wide table, at most 255 names (`life_state_names`); `life_state_inputs::resolve_life_state_id` binds a read by name; a name a pawn lacks reads false; `rebuild_life_state_table` on reload, collecting names from descriptor `life_states` blocks only | Same table, so `"down"` means one id for players and enemies; names declared only in `defaultNpcLifeStates` must join it |
| Storage | `PlayerMovementComponent.life_state` (u8), `life_state_elapsed_ticks`, `life_state_table_revision`, capability stamps derived at `enter_life_state` | Host-only field, no movement component; elapsed time not needed (no consumer) |
| Writes | `setLifeState` on `players()` / `on.player` / `on.activators`, `source.setLifeState` in impact policies, `respawn({ lifeState })`; all route `life_state_commands::set_life_state`; current state is a no-op | `target.setLifeState(name, { afterMs? })` in impact policies; deferred form joins the deferred-effect queue beside `SetHealth`/`Despawn` |
| Reads | `inLifeState` in player events and crossings, `source.inLifeState`, `assist.target.inLifeState`, `player.lifeState`, `player.lifeStateMs` | `target.inLifeState(name)` in impact policies |
| Events | `players().on(becomes(inLifeState(…)))` — a condition evaluated per player per tick; discrete `assistReceived()`; `fire` lists named reactions (`player_events.ts` lowers them to names) | Discrete `entersLifeState(name)` on `npcs({ tag }).on`, `fire` likewise named: entries come only from authored writes, so the engine knows each one; a per-tick condition over hundreds of NPCs costs a horde for nothing. `npcs()` resolves Brain holders only (`group_resolution::resolve_group`), which is why life states are brain-bearing |
| HP coupling | "HP never changes a declared pawn's state" (`scripting.md` §12) | Same. Quiescence keeps today's HP rule and adds body states |
| Replication | State byte, elapsed and table revision ride player movement; profiles and the name table ride `TuningPayload`, because client movement replay and input gates read them (`networking.md` §What gates) | No client gate reads an enemy state; only the resolved rays-pass bit replicates |
| Capabilities | movement, look, fire, switchWeapon, reload, use, touch, occupancy, damageable, assistable — all but damageable and assistable gate a player's own input | None apply. `damageable` (gates projectile, splash, AI attack, knockback but not hitscan) is replaced for enemies by `body` plus the corpse hit keys |

## Kill counting (owner: authored counts are entry reactions; `progress` stays here, retimed)

- **Event pattern.** A named reaction on `entersLifeState("dead")` writes a store slot, as the example's `countKill` writes `waves.kills`; a crossing on that slot fires the gate (`LevelManifest.crossings`). Stores register through `defineMod({ stores })`, as the dev mod registers `progression` (`combat-lifecycle.ts`, `start-script.ts`). A reaction body writes a slot only through `updateState`, a `setState` system-reaction step; `update` returns an impact `Effect`, not a reaction step (`SequenceStep` in `sdk/types/postretro.d.ts`). The increment is `updateState(waves.kills, read(waves.kills).plus(1))`: `read` is core and takes any number `StateRef`, and a same-slot read-modify-write has a precedent (`ir/parity_tests.rs` increment). **Verified, high.**
- **`progress` today.** `ProgressTracker` (`reaction_dispatch/progress.rs`) counts install-time tag members; its only kill feed is `FrameEndRemoval::report_to_progress` at removal (`frame_loop/mod.rs`, `observability/driver.rs`), so a corpse that stays never counts. Runtime spawns never count. **Verified, high.**
- **Retimed here.** `on_entity_killed` moves to the sweep where a member's death settles (owner): a stateless member at zero health, or a member with states in a corpse state, at any health (owner: the state is the author's declaration). A member with states at zero health in a living state is not dead. Removal still counts a member removed dead before any sweep (the frame-end drain case, `FrameEndRemoval::depleted`); one removed not dead takes `on_entity_removed`, and a body with states removed so at zero health logs the undeclared-death warning (owner: a gib declares its death state). A revive and second death do not re-count: `on_entity_killed` returns early when the per-member killed set already holds the member, and `on_entity_removed` is a no-op for a killed one (`progress.rs`). **Verified, high.**
- **Retirement belongs to the encounter brief**, with live wave counts, so `progress` consumers migrate once: `combat-demo-reaction.ts`, `coop-presentation-test.ts` / `.luau`, `teleporters.ts` / `.luau`, `docs/scripting-reference.md` §progress, the map READMEs. **Verified, high** (by grep).
- **Undeclared deaths in the dev mod today.** Under the dev default table every brain-bearing dev enemy has states — `target_dummy` and `coop_target_dummy` included, once each gains a do-nothing brain (today `coop_target_dummy` declares only `mesh` and `health`, `coop-presentation-entities.ts`) — so each row that despawns one at zero health without a corpse state would never count and would warn: the gib rows of `combatDummyLifecycle`, `enemyDeath` and `combatZombieLifecycle` (`combat-lifecycle.ts`), `coopDummyLifecycle`'s timed corpse (`coop-presentation-entities.ts`), and `closetDeath` (`teleporters.ts` / `.luau`), whose closet gate needs the count. Each sets `dead` first. `coopWeaponLifecycle` removes a brainless item and stays as it is. **Verified, high** (by grep for `despawn(` in `content/dev`).
- **XP** rides the impact row that sets the state, which names `impact.source`; an entry event has no killer. Today `ammoOnKill` pays dummies on each down, `secondWind` pays a downed player who kills, `enemyDeath` pays nothing. **Verified, high.**

## `updateState` in `postretro`

A separate change (`claude/updatestate-core`) moves `updateState` from `postretro/ui` to `postretro` and lands first; its consumer inventory and the Luau capture-order constraint travel with it. This brief only imports it from `postretro`.

## Budget exemption (owner: a map placement key, on a character and on a spawner)

| Precedent | What it shows | Source |
|---|---|---|
| `AiEnemy` FGD base: `enabled_on_spawn`, `always_active` | Set-piece keys on any descriptor-backed enemy placement, `0`/`1`; read at spawn; a bad `always_active` value fails the build and, in a PRL anyway, logs an error and takes the default | `sdk/TrenchBroom/postretro.fgd`; `data_archetype::always_active_on_spawn`, `ai_aggro_armed_on_spawn` — **verified, high** |
| Placement-seeded state survives descriptor reload | The aggro gate is placement state the refresh planner does not replace | `ai_aggro_armed_on_spawn` doc comment — **verified, high** |
| Spawner keys handed to spawns | `spawned_tags` is parsed from the raw KVP table (`entity_spawner::spawned_tags_from_entity`), stored on `SpawnerComponent` and stamped on every spawn (`spawner.rs`); the spawner's own `_tags` never pass | **verified, high** |
| Per-instance descriptor overrides | `DescriptorMapOverride` covers light and emitter initial values only | `provenance.rs` — **verified, high**; not the right family |

So `keep_corpse` sits on the `AiEnemy` FGD base, beside `always_active`, and on `entity_spawner`. The budget counts brain-bearing bodies only (owner), and spawners resolve only AI descriptors (`startup/lifecycle_spawners.rs`, `non_ai_archetype` diagnostic), so breakables need neither the key nor a reader. `SpawnerComponent` carries it beside `spawned_tags`, and every spawn is stamped with it. Nothing else needed the dropped `budget: false` state key: exemption is per body, not per state.

## Corpse-hit default precedent

| Mod default | Per-descriptor field | Resolution | Source |
|---|---|---|---|
| `ModManifest.defaultDamageType` | weapon `damageType` | omitted field takes the mod default | **verified, high** |
| `ModManifest.defaultWeaponPlacement` | weapon placement | whole-value tiers: per-weapon > mod default > engine | **verified, high** |
| — | worldspawn `ai_wake_lead` | a level setting with an engine default, capped with a warning; no mod-level default. (`movers.autoCloseMs` / `auto_close_ms` is per mover, uncapped: not the precedent) | `sdk/TrenchBroom/postretro.fgd`; `level-compiler` `parse.rs` — **verified, high** |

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
| Kill report fires off removal; a revive never inflates kills | `done/E16--impact-death-lifecycle` | Diverges on timing; narrows the guarantee. `progress` counts when a death settles at the sweep, so a corpse that stays counts. A stateless body counts at zero health, which E16 avoided because a zombie could then count per down; allowed here because a settled stateless body can no longer revive (health writes and grants on it are refused), so it has no second down to count. A body with states counts in a corpse state, at any health, and only there; down states and zero health in a living state never count. Raising a body out of a corpse state is author policy and does not uncount it. |
| HP never changes a declared state; names select closed profiles | `done/E18--player-life-states`; `scripting.md` §12 | Extended to enemies. |
| `postretro/ui` holds the UI reactions, `updateState` among them | `scripting.md` §5 (Engine State SDK), §7 | Assumes the separate change that moves `updateState` to `postretro` has landed. |
| E16 put enemy downed/stagger in modder-owned per-entity state | `done/E18--player-life-states` | Diverges for down and dead: they become engine-known states so budget, hits and events can read them. Stagger stays per-entity state. |
| A corpse's fate (despawn, gib, revive) is mod policy | `movement.md` §6 | Kept. |
| Death is not a graph transition | `entity_model.md` §7c | Kept: life states are not behavior-graph activities. |
| Statuses evict least time left; particles refuse new spawns | `entity_model.md` §2, §8 | Evict-oldest follows statuses (R3). |
| Worldspawn level setting with an engine default and a cap | `ai_wake_lead` | Followed for the map budget; the mod-level `corpses.budget` default above it is new. |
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
- **`drafts/E10--npc-response-to-downed-targets`.** This brief breaks that draft's premise that a downed NPC's state is modder-owned per-entity state (its non-goal "Downed NPC targets"). The draft reads a target's life state (`brain.targetInLifeState`, `candidate.inLifeState`), reading false for a non-player; with enemy life states its reads can resolve NPC targets by the shared name table, so an infighting NPC can skip a downed zombie. The AI read stays that draft's (non-goal here). Not edited here.
- **Necromancer, group `setLifeState` on NPCs, revive by condition.** Named states give them a target; each waits for a consumer.
- **Encounter waves.** Gate on entry events, and retire `progress` with live wave counts.
- **Registry capacity** (P8): the budget keeps a long wave session's live slots bounded.

## Pins

Orderings the Acceptance rows cite. Stage facts: deferred effects land at the next tick's start in insertion order, `afterMs: 0` included, and a landing `Despawn` clears the rest of the queue (`sim::tick`, `impact_effects::tick_deferred_effects`); in-tick order is remote hits, projectiles, perception, weapons, statuses, then the death sweep; after the tick, hits that waited on that tick's authorization flush and run their own sweep, then player events; frame-end script impacts and the once-per-frame removal pass come last (`frame_loop`). Each in-tick fire freezes its own snapshot (`scripting.md` §2).

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P-R1 | Queued setLifeState crosses a hot reload that adds or removes a state name | queue at t → reload re-sorts ids → landing at t+delay | Lands in the state it named; a name the reload removed warns and skips at landing |
| P-R2 | NPC in dead, hot reload changes the name table, then setLifeState("dead") | reload remap → later write naming the current state | Reload fires no entry; kept names stay put; the later write is a no-op and fires nothing; an NPC whose state the reload removed enters initial with a warning and fires nothing |
| P-R3 | Down body with a queued revive is set to a corpse state without despawn | down + queue at t → corpse entry → queue lands at t+3 s, or eviction first | Queue lands: body enters alive at full health, leaves the budget, progress does not count it again; if evicted first, it never rises and fires nothing |
| P-R4 | Enemy with states: queued setLifeState and queued despawn landing on one tick, or the despawn first | landing in insertion order; Despawn clears the rest | State first: entry fires, the next sweep counts it once, then removal. Despawn first or earlier: the state change is dropped and no entry fires; the body never entered a corpse state, so it never counts, leaves the progress set, and logs the undeclared-death warning once for its descriptor |
| P-R5 | Stateful NPC set to dead and despawned by script damage evaluated at frame end | entry at frame-end evaluation → removal pass same frame → entry dispatch next frame | Entry fires once, matched by the tags the NPC held at entry; no sweep saw it, so progress counts it once at removal, dead |
| P-R6 | Enemy with states zeroed by a row that sets no corpse state: a deferred setLifeState("down", { afterMs }), a deferred setHealth only, or a despawn | zero at tick N → sweep N → deferred landing at N+1 or later, or removal | Not dead at sweep N: neither counted nor in the budget, never evicted; the deferred down lands. Despawned at zero health in a living or down state, it never counts, leaves the progress set, and logs the undeclared-death warning once for its descriptor; a stateless body despawned at zero health counts and does not warn |
| P-R7 | A death cancelled within its tick | (a) projectile-stage splash zeros a stateless enemy, then a later weapon-stage pellet's row writes setHealth(1); (b) a weapon-stage row sets dead, then a later status-tick row sets alive and heals → sweep | Settled at the sweep: (a) alive at 1, not counted, no stateless-revive warning; (b) alive, neither counted nor evicted at budget 0, though the dead and alive entries both fire, so a count kept on dead's entry exceeds progress |
| P-R8 | Stateless enemy's killing-hit row writes setHealth(1) (last stand) | damage to 0 → policy writes 1 in the same fire → sweep | Not refused, no warning; alive at 1 at the sweep, not counted |
| P-R9 | Stateless enemy: positive setHealth queued while alive, killed before it lands | enqueue above zero → zero → sweep settles the death → landing | Refused at landing with the descriptor's one warning; stays at zero, counted once |
| P-R10 | Dead stateless NPC receives a health grant | sweep settles its death → its projectile or status impact runs source.grantHealth; or a reaction grantHealth addresses NPCs | Each refused with the stateless warning; the body stays at zero |
| P-R11 | Member counted at its settling sweep, later revived, re-killed, or removed above zero | count at the sweep → any later kill report or removal | Counts once; a later on_entity_killed is a no-op; on_entity_removed of a killed member is a no-op (verified, high: progress.rs on_entity_killed / on_entity_removed) |
| P-R12 | One multi-pellet shell downs then frags a zombie on one tick | pellet n: alive→down, queue revive → pellet n+1: snapshot reads down, frag row | 5 then 15 XP; entries down then dead in that order; queued revive cleared |
| P-R13 | Eviction on a tick with no perception sample (no schedule, no id 51, no perceiver, perceivers outside camera cells) | perception step skipped or perceive-all → eviction | Every corpse reads perceived; the oldest goes |
| P-R14 | Eviction marked in an early catch-up tick of a multi-tick frame | tick 1 marks X → ticks 2..n → frame-end removal | X stops counting and stops intercepting rays when marked; later ticks evict only past B among unmarked corpses; X is reaped at that frame's end |
| P-R15 | Age of a corpse across a state change | dead → another corpse state; corpse → living → corpse within one tick; or across sweeps | Age runs from the sweep that last found it newly dead: unchanged by a move that keeps it a corpse or by a round trip inside one tick, which no sweep sees; newest once a sweep finds it out of corpse status and a later sweep finds it back |
| P-R16 | Stateless enemy at zero health with a queued despawn | killing row queues despawn → hits during the delay | A body: a pellet, projectile, splash and crush each damage it, run its policy and stop the shot; an overkill gibs it |
| P-R17 | Client hit applied after the tick, in the post-tick flush that waited on that tick's FIRE authorization | tick sweep → post-tick flush applies hit, policy runs → flush's own sweep → player events | The flush's sweep settles by the same rule: a dead body counts in progress, enters the budget and (budget 0) is evicted on that tick; its entry fires with that tick's entries |
| P-R18 | rays_pass reaches a client with no pose change | corpse settled before join; or reload flips shots on a still corpse | Late joiner's baseline carries the bit; a still corpse's flip reaches acked clients as a delta |
| P-R19 | Client hitscan record built on a stale rays_pass bit | host flips the body's rule at tick N → record from the client's older view applies after N | A record naming a body that passes shots on the host when it applies is refused, as a host ray never stops there; a record naming the target behind a body that now stops shots is accepted, as the host checks no entity occlusion |
| P-R20 | Dead stateless NPC reached by a trigger-bound grantHealth (a `{ primitive: "grantHealth", kind: "npc" }` or `tag` body in a trigger event's fire list) | sweep settles its death → trigger fires → trigger_commands resolves targets and calls grant_health directly, not through grant::dispatch_health | Refused with the stateless warning, as the impact-effect and reaction-dispatch grants are; the body stays at zero |
| P-R21 | Gib at a full budget | tick N: a row sets a corpse state and calls despawn() → sweep N → frame-end removal | The gib counts once in progress at sweep N but never takes a budget slot, because it is already leaving, as an evicted corpse stops counting when marked (P-R14); no other corpse is evicted for it |
| P-R22 | Body with states whose corpse status and health disagree | setLifeState("dead") at full health → sweep; or a corpse in dead healed by setHealth or a grant → sweep | State alone decides: a corpse state at any health is dead, counted once, in the budget, evictable, under its corpse hit rule; a heal leaves a corpse in its state and in the budget with its age, and no stateless-revive warning logs |
| P-R23 | NPC spawn | placement load or spawner fire → spawns in initial → first tick | No entry fires for initial; a later setLifeState naming initial is a no-op and fires nothing |
| P-R24 | despawn() before a corpse entry in one fire | a do-list, or an earlier matching row, calls despawn() → a later immediate setLifeState(corpse) → sweep → frame-end removal | The immediate entry lands on the body, still in the registry: its entry fires, it counts once, no undeclared-death warning. A deferred setLifeState queued after despawn() is refused by the inert queue, so that body counts nothing and warns |
| P-R25 | Health grant to a stateless body zeroed earlier in the same tick | projectile stage zeros it → statuses stage: its status's policy runs source.grantHealth on it → sweep | Not yet dead: the grant heals it, no warning, not counted; the same grant after that sweep is refused (P-R10) |
| P-R26 | Stateless enemy zeroed by frame-end script damage, its row queuing setHealth(max, { afterMs: 0 }) | frame-end zeroing → no sweep that frame → next tick: deferred landing at tick start → sweep | The death settles at the next tick's sweep, and the write lands first: it heals, as a last stand would; not refused, no warning, not counted |
| P-R27 | Body with states counted dead, then set to a living state at zero health and despawned | sweep N counts it in dead → row sets alive, no heal → despawn → removal at zero health outside a corpse state | Logs the undeclared-death warning once for its descriptor, as the state at removal decides; its one count stands, as progress never uncounts |
| P-R28 | Body with states set to a corpse state above zero health and despawned at once | (a) an in-tick row sets dead and calls despawn() above zero health → sweep N → frame-end removal; (b) the same row in a frame-end script impact → removal pass, no sweep | Dead by its state, not its health: (a) counts once at sweep N, though already inert; (b) counts once at removal, though not depleted. Neither takes a budget slot (P-R21) or logs the undeclared-death warning |
| P-R29 | Hot reload changes which bodies are corpses | reload removes or renames a corpse state, or flips a state's body key into or out of corpse → next sweep | The next sweep judges by the reloaded table and fires no entry. A body that left corpse status leaves the budget and keeps its progress count; it stays quiescent only at zero health or in a down state. A body newly in a corpse state is dead: it counts once in progress if it is a placed member not yet counted, and it joins the budget as the newest |
| P-R30 | Two bodies found newly dead by one sweep | tick N: body A becomes dead, then body B (a corpse entry, or the hit that last zeroed a stateless body) → sweep N → eviction | They tie on P-R15's sweep and break the tie by the order they became dead in tick N, the earlier being older. Both are newer than every corpse an earlier sweep found, and a body the post-tick flush sweep finds is newer than both |

## Not verified

- Per-body render cost of a held skinned pose; per-body CPU cost at scale.
- Whether client hitscan prediction includes display-copy hit volumes of bodies (expected yes: Mesh entities are ray candidates).
- Whether `rebuild_life_state_table` remaps any non-player holder today (none exist).
