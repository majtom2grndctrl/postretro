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
| Timed respawn of an enemy | No | impact effects cannot spawn; no per-NPC death event source; `respawn` is player-only and denied on npc groups; a `wait` drops subject tokens | `scripting.md` §12 (Context, group table); `done/E18--player-life-states` (deny on npc groups) — **verified, high** |
| Condition-based revive (no player near, ally necromancer) | No | `setHealth` is reachable only from an impact policy; reactions have no NPC heal verb; cross-entity writes wait on `scripting.md` §11 | — **verified, medium** |
| Gib a timed corpse during its linger | No | a queued despawn makes the body "terminally committed"; later hits do nothing | `is_terminally_committed_to_removal`; `commands/local.rs` skip; test `local_pellet_policy_stops_after_target_commits_to_queued_despawn` — **verified, high** |

"Revive is implemented" holds on both sides: player revive is `done/E18--player-revive-assist` (assist hold, life states); enemy revive is the zombie's deferred `setHealth`. **Verified, high.**

## Premises (engine mechanics a decision rests on)

**P1. Death fate is already implicit in two components.** `HealthComponent.death_handled` + `pending_kill_credit` (latched by `scripting_systems::health::sweep_deaths`) and `DeferredEffectComponent.pending` (queued `SetHealth` / `Despawn`, `inert`). A depleted body with a queued positive `SetHealth` is "down"; with a queued or immediate `Despawn` it is removal-committed; with neither it is a permanent body. No stored "corpse" marker exists. **Verified, high.**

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

**P6. Replication of a body.** Enemies replicate Transform and mesh animation state; Health and Brain are host-only (`networking.md` §Presentation events vs. replicated state, §Connected-client spawn suppression). A client display copy carries a non-damageable hit volume. An unchanged body costs no bytes after ack (`net::replication` `ingest_tick`, wire-mirror equality), but every snapshot walks the replicable set, and a late joiner's backlog holds one `FullBaseline` per body under the 16 KiB join budget. **Verified, high.** A client cannot tell a corpse from a live enemy except by animation name. **Verified, medium-high.**

**P7. Linear scans.** Ray queries are a linear scan of candidates (`entity_model.md` §9 non-goal: no spatial partitioning); `tick_corpses` scans every agent. Corpse count multiplies per-pellet and per-tick cost. **Verified, high.** Skinned draw cost of a held death pose: **not measured.**

**P8. Hard limits.** Registry slots are bounded at `u16::MAX` (`EntityRegistry::try_spawn`); a slot retires when its generation overflows. **Verified, high.**

**P9. Level change.** Level unload destroys every entity; seams carry players only; revisited-map state is unsupported (`entity_model.md` §3, §7e). **Verified, high.** Bodies never cross and reset on every load and `restartLevel`.

## Commitments touched

| Commitment | Source | This brief |
|---|---|---|
| Zero HP is inert; the engine holds no death policy | `done/E16--impact-death-lifecycle`; `scripting.md` §10.4, §11 | Kept for behavior. The floor adds accounting (budget), not a death policy. |
| Kill report fires off removal | `done/E16--impact-death-lifecycle` Decisions | Diverges: a permanent body can never be reported, so `progress` gates on bodies never open. Resurrect-inflation stays prevented for down bodies. |
| A corpse's fate (despawn, gib, revive) is mod policy | `movement.md` §6 | Kept; this brief gives that policy the missing verbs and a floor. |
| Death is not a graph transition | `entity_model.md` §7c | Kept. |
| Author-named states with closed capabilities over a closed alive/down/dead set | `done/E18--player-life-states` (rejected alternatives) | Considered as R1; not adopted for enemies (no replay gate needs it). |
| E16 put enemy downed/stagger in modder-owned per-entity state | `done/E18--player-life-states` | Kept. |
| Statuses: a full entity evicts the instance with least time left | `entity_model.md` §2 | Precedent for evict-oldest. |
| Particles: past the budget new spawns drop, live ones never evicted | `entity_model.md` §8 | Rival precedent (R6). |
| Mod-wide default with authored per-map override | `ModManifest.movers` + `auto_close_ms`; worldspawn `ai_wake_lead` | Precedent for budget declaration. |
| Spawned NPCs never count in `progress` totals | `scripting.md` §12 (Spawned NPCs and `progress`) | Respawned copies follow it. |
| Player respawn occupancy rule | `scripting.md` §12; `placement_occupancy.rs` | Precedent for a held respawn. |
| Remote enemy removal presents at the render tick | `ready/coop--remote-presentation-timeline` | Eviction and gib removals ride it unchanged. |

## Precedents

- **Player life states / respawn** (`done/E18--player-life-states`): named states, `respawn({ health?, lifeState? })` next-tick relocation of the same pawn with occupancy-picked placement. Same pawn id because a seat owns it; an enemy has no seat, so respawn as a fresh entity is the closer fit.
- **Spawner** (`done/E18--spawner-and-closet-containment`, `crates/sim/src/spawner.rs`): runtime spawn of a descriptor with `spawned_tags`, host-authoritative, connected clients suppressed. The respawn path reuses its spawn and tagging.
- **Deferred-effect queue** (`impact_effects::enqueue`, `MAX_PENDING_EFFECTS_PER_ENTITY`): per-entity timers die with the entity, which is why a respawn timer cannot live on the body (the body may be evicted or gibbed first).
- **Glory kills** (roadmap E16 "executions"): reuses the deferred-despawn seam; a down body is its natural window.

## Rejected rivals

- **R1 NPC author-named life states** (mirror players: `lifeStates` on NPC descriptors, `target.setLifeState`). E18 made player state engine data because movement replay gates read it; no enemy consumer needs that, and the fate is derivable from health plus the queue (P1). Larger surface for the same three outcomes. Door left: if NPC capability profiles become needed (crawl while down, downed-target reads), named NPC states can layer on and the fate becomes a read of them.
- **R2 Declarative descriptor `death` block** (`death: { linger, gibBelow, revive }`). Death keys on impact facts — overkill, damage type, revive count — which the impact policy already reads. A block would duplicate the policy language with less reach.
- **R3 Explicit corpse verb** (`target.becomeCorpse()`). The no-verb body still needs a fate for the floor; with one, the verb only restates the default.
- **R4 Respawn through a reaction** (NPC death source → `wait` → spawner `fire()`). No per-NPC death source exists; a `wait` drops subject tokens, so the step cannot name what died; map placements are not spawners.
- **R5 Respawn as revive at home** (same entity, teleport home). The body cannot then stay as a corpse; clients see a mapped entity teleport; latch, credit and brain state need a reset path. A fresh entity reuses spawn and the sibling's emergence presentation.
- **R6 Refuse new corpses past the budget** (particle precedent). The newest death is the one a player is watching; dropping it pops in view. Evicting the oldest pops out of view more often.
- **R7 Keep kill-at-removal and require removal for counting.** Makes "permanent within a budget" and an arena gate mutually exclusive.

## Doors

- **Hordes.** AI at scale was measured at 64–128 engaged and 500–1,000 placed (`done/perf-ai-tick-cost`, `done/E10--ai-tick-scheduling`). Spawners and respawn make a level's cumulative deaths unbounded, so body count must be bounded independently of population. Size default and ceiling on a horde stress row, not today's maps.
- **Seamless transitions (E25).** Bodies reset at every load (P9). U3: a body inside the active seam vanishes with its level (E25 draft non-goal). A bounded per-level body set is what a future revisited-map record would persist ("dead enemies stay dead"), so the budget also bounds that record.
- **Saves.** Entity serialization is a non-goal (`entity_model.md` §9); live-state saves are future. Fate stays derivable from health and the queue, plus budget order, so a future save serializes no new concept.
- **Co-op presentation.** `ready/coop--remote-presentation-timeline` presents removal at the render tick; budget eviction and gibs need nothing more there. A corpse flag on the wire is needed only if corpses stop intercepting shots, so host and client agree on what a ray hits (P6).
- **Gibs.** Gib = immediate removal today. A future gib feature attaches its presentation (burst, chunks, sound) to the drawn removal; chunk debris with physics waits on the Destruction rigid-body work (roadmap Future).
- **NPC downed-target reads** (`drafts/E10--npc-response-to-downed-targets`) and ally revive (necromancer): both want an engine-readable body fate; this brief makes it one.
- **Registry capacity** (P8): budget plus respawn keeps a long session's live slots bounded.

## Not verified

- Remote-client hit sweep ordering versus policy evaluation (P2).
- Per-body render cost of a held skinned pose; per-body CPU cost at scale.
- Whether client hitscan prediction includes display-copy hit volumes of bodies (expected yes: Mesh entities are ray candidates).
