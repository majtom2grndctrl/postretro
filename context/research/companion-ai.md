# Companion AI — Research

> **Status:** research, not a spec. Feeds roadmap planning for NPCs a mod scripts as partners: combat partner, puzzle partner, escort or VIP, guide, support (medic, ammo carrier), pet or drone, and a stand-in for a missing co-op player.
> **Read at:** `c7811675` (2026-12-16).
> **Layout:** §1 verified facts, each tied to a symbol opened in this session. §2 precedent. §3 design options, one recommendation each. §4 doors. §5 candidate briefs.
> **Assumed, not in the repo yet:** the combat-policy brief (players become the nameable built-in faction `player`; a per-faction-pair, script-mutable friendly-fire table scales damage, knockback and dispatch; same faction defaults to 0) and the melee brief that follows it (one melee weapon vocabulary; NPC contact attacks retire into built-in melee weapons). Neither has a draft folder at this commit. Everything here that needs an NPC allied to players depends on the first.

Facts and recommendations are kept apart. Nothing in §3–§5 is decided.

---

## 1. Verified facts

### 1.1 What already serves a companion

| Capability | Evidence |
|---|---|
| An NPC is any brain-bearing non-pawn, ally or foe | `context/lib/entity_model.md` §7c, first paragraph; `NpcGroup` doc comment in `sdk/types/postretro.d.ts` ("whatever their faction sentiment") |
| Hostility is a directional, live, per-pair sentiment | `is_hostile` (`crates/ai/src/targeting.rs`): hostile only when `sentiment(from, to) < 0`. Directional, so A may ignore B while B attacks A |
| Peers are candidates; allied crowds cost a scan nothing | `evaluate_candidate` offers any indexed pawn; §7c "Selection and slot cost track what they inspect": an NPC inspects only buckets it is hostile to, plus recent attackers |
| Attack budget is per target, and an NPC ally is a target | §7c Attack budget: "Every target has its own allowance: each player, NPC ally and infighting monster" |
| Budget profiles are assignable per group | §7c Attack pools: `ai_attack_pool` assigns tag holders to a profile; an attack with an explicit empty token list opts out |
| Full-rate AI when unseen | `alwaysActive` on the archetype, `always_active` on a placement (`AiEnemy` base in `sdk/TrenchBroom/postretro.fgd`, whose comment names escorts and scripted walkers); read in `crates/sim/src/npc_tiers.rs` |
| NPC down and corpse states | `scripting.md` §12 NPC life states: `body: "down"` is quiescent, still population, and may be raised; `target.setLifeState(name, { afterMs? })` from an impact policy |
| NPCs ride movers, board docked lifts, route round closed doors | §7c "Reachability is current, not static"; `movement.md` §6; `crates/sim/src/nav/gate.rs` |
| Per-instance weapons, gear and switching | `context/plans/in-progress/E10--npc-equipment-sets/index.md`: carried state, `wield` action and `npcs().wield`, written with companions and co-op bots as named goals |
| NPC shots respect cover near the gun | §7c "Near paths": body-to-muzzle and the first 2 m, against world and movers |
| Tagged spawn at runtime | `entity_spawner` (`archetype`, `count`, `spawned_tags`); spawner member `fire()` (`scripting.md` §12 Entity addressing) |
| World-anchored markers over teammates | `ui.md` revive marker, `assistableTeammates` source |

### 1.2 What is missing

| Gap | Evidence |
|---|---|
| No NPC can be allied to players | `PLAYER_FACTION_INDEX = 0.0` is "the absent faction carried by player pawns"; `FactionRegistry::index_for_name` resolves authored names only, from index 2 (`crates/entities/src/data_registry.rs`). Unlisted cross-faction pairs default to −1 |
| No follow motion; no second entity relation | `MotionVerb` (`sdk/types/postretro.d.ts`) is `chaseTarget`, `moveToAnchor`, `moveToLastKnown`, `patrol`, `hold`, `freeze`, `strafe`, `reposition`, `leap`. A brain relates to one other entity, its target (`BrainFacts::target`, `crates/ai/src/brain_scope.rs`) |
| A position goal cannot fight | §7c "Motion includes position goals": an activity that can select a position goal cannot declare an action or contain an action-producing layer; a resolved position goal holds no target and takes no combat slot |
| Home anchor is fixed | `BrainComponent::home_anchor` (`crates/entities/src/components/brain.rs`) is written once at spawn (`crates/sim/src/scripting/builtins/data_archetype.rs`); §7c calls re-homing "a separate additive path" |
| Script cannot direct an NPC | `NpcStateUpdateArgs = { aggro?: boolean }`. `NpcGroup` carries `on`, `update`, `damage`, `applyStatus`, `clearStatus`. No target, goal, leader, life-state or per-entity-state write. `done/E18--enemy-group-handle/index.md` names `hostility` and a forced `target` as future `update` keys |
| Guards read no script-written value | The brain scope pairs the fixed `@brain.*` table with `@state.*` per-entity fields (`brain_scope.rs` header). `scripting.md` §11: those fields are written by impact policies and spawn seeding; "marking entity A's per-entity state for entity B's expression to read is not expressible today" |
| Ranking is closed | Nearest hostile plus the retaliation term (`preferred_to`, `targeting.rs`). Candidacy is boolean and only narrows. Candidate facts: `distance`, `health`, `maxHealth`, `died`, `sentiment`, `damageDealtToMe`, `timeSinceDamageFromCandidate`, `tolerance` |
| Fire gate ignores bodies in the lane | Near-path test covers world and movers only (§7c). Shots stop at a living body (§7c Life states, Hits), so an ally in the lane eats the shot |
| AI fire is projectile-only; AI never reloads | Equipment-sets non-goals: hitscan ally fire and NPC reload are "additive later"; a magazine weapon dry-fires once empty |
| NPCs touch nothing | Trigger occupancy and events are keyed by `PlayerId` (`crates/sim/src/trigger_occupants.rs`, `trigger_system.rs`). `use`, `touch`, `occupancy` are player life-state capabilities; load rejects a player capability key on an NPC (`scripting.md` §12) |
| No NPC assist in either direction | Assist accumulates between pawns: a helper pawn holding `assist`, a target pawn whose state declares `assistable` (`scripting.md` §12 Assist). An NPC's life state changes only through an impact policy's `target.setLifeState` |
| No ally-side facts | Every non-self brain fact is about the selected target. The downed-targets draft adds a life-state read for the target and the candidate only |
| No player-to-NPC order path | `Command` (`crates/postretro/src/input/commands.rs`) is a closed 58-member engine set; `CommandId` mirrors it; `configureCommand` configures existing commands |
| NPCs do not cross levels or saves | §7e: "Not supported: non-player crossings". Carried state is the seat's loadout. `done/coop--character-and-run-saves/index.md` non-goal: saving live world state. `entity_model.md` §9: no entity serialization |
| A live NPC in a seam blocks a seamless swap | §7e Seamless crossing (not built): the swap waits while a live NPC, a `down` one included, overlaps the seam, with no timeout |
| No NPC ownership | The pawn-to-seat reverse index covers pawns only (`networking.md` §Session-state ledger). Nothing ties an NPC to a seat |
| Steering does not space NPCs from players | Separation is built from agent snapshots only (`AgentSnapshot`, `crates/sim/src/agent_steering.rs`); player movement has no agent collider (`crates/physics/src/movement/`). A companion neither body-blocks a player nor keeps off one |
| NPC traversal is walk-only | `movement.md` non-goals: NPC vaulting. Roadmap Epic 17: jump hints not drafted. A target on a mover resolves to the floor under it (roadmap Epic 10 playtest defects) |
| Activity sounds are host-only | Roadmap Epic 10 "Co-op enemy telegraph sounds" (`drafts/E10--coop-enemy-telegraph-sounds/`) |
| Names assume enemies | `AiEnemy` FGD base, "Enemy Spawner", `DEFAULT_ENEMY_FACTION_INDEX` |

### 1.3 Roadmap items this area touches

- Epic 10: Runtime-movable home anchor; Patrol routes; playtest defects "Target on a mover" and "Home on a mover"; Optional faction-row tolerance; NPC response to downed targets (`drafts/E10--npc-response-to-downed-targets/`); Cover (`drafts/E10--enemy-cover/`, squad roles out of scope); Weapon-gated enemy attacks (`in-progress/E10--npc-equipment-sets/`); Long-range routing.
- Epic 16: melee; teammate shield bars.
- Epic 17: Enemy door operation; Enemy nav on spinning movers and jump hints.
- Epic 18: co-op activation policy (shipped, player-keyed occupancy); E18 group handle's future `update` keys.
- Epic 25: non-player crossings (hub non-goal); the seamless seam's NPC hold.
- Drafts: `input-contextual-priority` (engine-closed availability for `use` and `assist`); `E10--stealth-opener` (allies and neutrals never qualify).
- Research: `enemy-aggro-model.md` (alert propagation, threat prioritization, both uncommitted).

---

## 2. Genre precedent

Design precedent only. Nothing here is a feature to recreate.

| Game | What it shows | Lesson for the engine |
|---|---|---|
| Half-Life 2 (Alyx, citizen squads) | Follow with slack; get out of the player's way; one send/recall key; squad refills from map placements | Follow needs a spacing band and a yield rule. One coarse order goes a long way. Player shots pass through nothing, so the yield rule is correctness |
| Bioshock Infinite (Elizabeth) | Never a combat target, never needs protecting; hides in fights; tosses resources on a cooldown; contextual prompts (lockpick, tear); teleports when unseen | The cheapest robust partner is one enemies ignore. Support and contextual use carry the role. Unseen catch-up hides every pathing failure |
| Left 4 Dead (survivor bots) | A bot is a player class under an AI controller; revives and heals; teleports to the group when lost; fills a missing human | The stand-in case favors pawn parity. It also shipped with a whole second AI |
| Gears of War, Halo (squadmates) | Squadmates go down, not dead; the player or time revives them; weak damage so the player stays the star | Down-not-dead is the default durability. Partner damage is a tuning axis, not a second system |
| Portal 2 co-op, Ico, The Last Guardian | The partner is the puzzle: stand here, hold that, wait; call and respond | Puzzle partnership is authored spots and waits, not general problem solving |
| Quake 3 (bots) | Bots as pawns with item goals and aim synthesis | Input-synthesizing bots are a full AI stack. Worth it for deathmatch, which this engine does not target |
| Doom Eternal | No companions; single-player pacing owns every encounter | Companions are optional. The budget and pacing machinery must not assume one |

Common threads: unseen catch-up, down-not-dead, authored interaction points, and a coarse order vocabulary appear in nearly every shipped partner. Free-form partner reasoning appears in none.

---

## 3. Design options and recommendations

### 3.1 Leader relation and following

A follower must move relative to an entity that is not its target, and keep fighting while it does. Today both are impossible (§1.2: one relation; position goals cannot act).

| Option | Sketch | Cost |
|---|---|---|
| A. Anchor follows an entity | Runtime-movable home anchor, re-aimed every tick at a player; follow is `moveToAnchor` | Reuses home-distance guards. Loses the home fact for an escort that returns to a post. Still cannot fight: a position goal holds no target |
| B. Leader binding plus a `follow` motion | A second brain relation, the **leader** (a player seat, an NPC, or none). `follow` steers to a slot near the leader and is legal beside an offense layer. Leader facts join the brain table | One new relation, one verb, a few appended facts. Home anchor stays what it is |
| C. Formation system | Named formations with indexed slots | Squad machinery before any squad consumer |

**Recommend B.** The leader is who the NPC stays with; the target is who it fights. Keeping them apart lets one graph say "follow, but break off to fight within 12 m of the leader".

- **Follow keeps its target.** Unlike a position goal, `follow` retains the target and permits an offense layer. It claims no combat slot. This is the one rule change to §7c the area forces.
- **Slots.** Reuse the combat-slot ring machinery around the leader at a follow distance, biased behind the leader's travel direction. Not behind its aim: §7c already rejects reading a target's facing, which lags for remote players.
- **Facts appended:** leader present, leader distance, leader visible, leader reachable, leader life state. All false or sentinel with no leader, as target facts are.
- **Assignment.** A placement key (`leader` = `player` for the nearest seat at spawn) and a script `update` key (§3.3). Unassigned, the NPC behaves as today.
- **Player spacing.** Add player pawns to the separation snapshot for NPCs that hold a leader, so a follower does not stand inside the player.

Precedent to investigate, not mandate: `chaseTarget`'s arrival band, replan cadence and stuck recovery fit a moving goal already.

### 3.2 Catch-up, movers and level carry

- **Catch-up.** The engine owns the mechanism; the author owns the thresholds. When the leader is unreachable or farther than an authored distance for an authored time, relocate the follower to walkable ground near the leader that no player perceives (the id-51 perception the corpse budget already reads). An ordered hold (§3.3) suspends it, or a plate puzzle breaks. Agents need a relocate chokepoint; the pawn one is `crates/physics/src/movement/teleport.rs`.
- **Movers.** Fix "Target on a mover" for leaders first: a follow goal on a mover must resolve to the mover's deck, not the floor under it. A lift that leaves without the partner is then a catch-up case, or an authored wait on partner arrival (§3.5).
- **Level change.** Options: (a) companions do not cross and the next map places its own; (b) a **party record** crosses with the run. Recommend (b), opt-in per NPC: archetype, carried equipment, health, life state, per-entity state and leader seat, written as a named section of the ledger document, which readers already ignore when unknown. Respawn beside the leader's arrival. This is carried state, not live-world saving, so the saves non-goal stands.
- **Seamless seams.** A party member must not hold the swap. Exempt carried NPCs from the seam's NPC hold; they relocate with their leader.

### 3.3 Direction from script

"Declare, don't drive" rules out a script steering an NPC per tick. It does not rule out a script changing what the statechart reads.

| Option | Sketch | Cost |
|---|---|---|
| A. Imperative verbs | `npcs().moveTo(p)`, `.attack(e)`, `.use(x)` override the graph until done | A second behavior authority. Every verb needs interrupt, completion and resume rules against the graph |
| B. Orders are state the graph reads | Script writes bindings and per-entity state; guards read them; the graph decides what an order means | One new write path. The author must write the rows |

**Recommend B.** New `update` keys, all host-only, applied at tick start as `equip` and `wield` are:

| Key | Writes | Graph reads |
|---|---|---|
| `leader` | Leader binding: a player token, a tagged NPC, or none | Leader facts; `follow` |
| `goal` | A named map point (a partner spot, §3.5) or none | Goal present, goal distance; a `moveToGoal` motion |
| `target` | Forced target, held until cleared or lost | Existing target facts |
| `state` | Named per-entity state fields | `@state.*`, as today |

`state` is the order channel: a mod defines `order = 0 follow, 1 hold, 2 go`, and its rows branch on it. `goal` and `target` carry what a number cannot. This closes the cross-writer gap §1.2 cites for the script-to-NPC direction only; entity-to-entity state reads stay unsolved and unneeded here.

Completion flows back as events, not polling: `npcs().on(arrivesAt(goal))` beside `entersLifeState`.

### 3.4 Direction from the player

| Option | Sketch | Cost |
|---|---|---|
| A. Engine order commands | `order_follow`, `order_hold` join `Command` | Bakes one game's order set into the engine |
| B. Mod-declared commands | A mod declares named commands; a press is a player event on the host with `on.player`; a reaction issues §3.3 updates | A general input feature: declaration, bindings, controls panel rows, input wire, digest |
| C. Contextual use only | Use-activated triggers at authored spots command the partner | No new input. No free-aim "go there" |

**Recommend C first, then B.** C needs only §3.3 and §3.5 and covers the Bioshock-style prompt. B is the general answer and is wanted by more than companions (abilities, emotes, pings). When B lands, a press should carry the presser's aim point and aimed entity as dispatch parameters, resolved on the host from that seat's view, so "go there" and "attack that" need no extra machinery. The wire must stay closed: a fixed pool of mod command bits, not a variable-length list. Availability for a shared key follows `drafts/input-contextual-priority/`, with an IR condition where the engine has no closed test.

Addressing: `npcs({ tag })` reaches every tagged NPC. A per-player order needs the presser's own companions, so §3.8's owner must be a filter key.

### 3.5 Puzzle partnership and world interaction

How does an NPC take part in level logic that is keyed to players?

| Option | Sketch | Cost |
|---|---|---|
| A. NPCs become trigger activators | Opt-in NPCs enter occupancy, touch and use | Occupancy, activator tokens, latches and co-op occupancy facts are all `PlayerId`-keyed. Every "all players present" puzzle must then decide whether a partner counts |
| B. Partner spots | A point entity the partner is sent to. Arrival, an optional clip-timed `use`, and leaving fire the spot's reactions. Triggers never see the NPC | New entity, one action verb, two events. A plate that is "really" pressed by weight needs the reaction to do what the trigger would |
| C. Both | B for authored puzzles; A for pressure plates and teleporters | A's cost, later and scoped |

**Recommend B, then a scoped A.**

- **`partner_spot`** (point entity): `name`, `_tags`, facing, optional `animation`, `on_arrive`, `on_use`, `on_leave`, optional `archetype` or tag filter. The compiler has the navmesh: a spot off walkable ground is a build error naming the entity, so an agent learns at compile time, not in play. Placed and edited through `postretro map` verbs; no editor needed.
- **`use` action.** An activity's own action, clip-timed as an attack is (`at`), legal only where a goal is bound. It fires the spot's `on_use` at the clip moment. This is the mechanism roadmap Epic 17 "Enemy door operation" asks for; one brief should serve both, with the operable-door nav cost.
- **Occupancy (scoped A).** A separate partner-occupancy count per tag beside the player one, so existing all-players logic is untouched and an author adds partners explicitly. A stand-in bot (§3.9) is the case that needs partners to count as players; decide it there.
- **Items.** Handing the player ammo or health is a grant through the existing chokepoints, sourced from the NPC (§3.7). Carrying a puzzle object waits on NPC pickup, which equipment sets left as later work.
- **Nav limits to design maps around.** Walk-only partners; closed doors cut routes; a spot across a jump is unreachable. Catch-up (§3.2) is the escape hatch for following, never for an ordered goal: an unreachable goal should report through a fact and a load-time or scripted-run warning.

### 3.6 Combat partnership

- **Being on the player's side.** Combat policy supplies it. Authors pick durability by sentiment direction: enemies neutral toward the partner faction never acquire it (Elizabeth); hostile both ways makes it a target (Alyx).
- **Assist targeting.** Ranking stays the engine's. Add an **assist** term shaped like retaliation: authored scalars weight "is attacking my leader" and "my leader damaged it recently", both host facts already (enemy targets; attacker ledgers). No authored ranking expression. Two candidate facts for narrowing ride along: targeting-my-leader and damaged-by-my-leader.
- **Not shooting allies.** Extend the fire gate: a shot is held when the first body on its lane, within the near distance, is one the shooter is not hostile to. It counts as held (`attacksHeldInActivity`), so the graph can reposition. Per-attack opt-out for attacks meant to land on allies (the owner's healing knife).
- **Not blocking the player.** Shots stop at living bodies, so a partner in the lane absorbs player fire even at friendly-fire scale 0. Two parts: the follow slot bias (§3.1), and a decision for combat policy on whether a pair the table scales to 0 still stops the shot. The corpse rays-pass bit (`networking.md` §Combat authority) is per entity, not per pair, and client-authoritative hit resolution reads it; a per-pair rule needs the client to resolve it from replicated faction and table state.
- **Attack budget.** No engine change. A partner draws against its own target's allowance, never the player's. Budgets tuned for pressure on a player will throttle partners attacking one grunt; the answer is content: a partner pool with its own profile, or token-free partner attacks. Note the other direction: each partner is one more target with its own allowance, so total incoming fire grows with the party. That reads as correct; a party-wide allowance is possible later and not recommended now.
- **Weapons.** Hitscan fire and reload for NPCs, both named as additive in equipment sets. Without reload a partner with a magazine weapon stops firing; that is a visible bug in a companion and merely odd in an enemy.
- **Cover and roles.** Partners use enemy cover as-is once it ships. Squad roles stay out, as the cover draft rules.

### 3.7 Durability, revive and support

- **Down, not dead.** Expressible today in outline: an impact policy sets a `down` state at zero health and queues a living state with `afterMs`. Prove it in a fixture before relying on it.
- **Player revives partner.** Assist needs an NPC subject. The interaction-pair scope takes its side kinds from the consumer (`scripting.md` §11), so this widens a consumer, not the scope.
- **Partner revives player.** An `assist` action verb whose subject is the leader or an allied pawn in an `assistable` state, accumulating by the same pair values. Needs the leader life-state fact (§3.1).
- **Script raise.** `npcs().setLifeState(name)`, mirroring the player verb. Today only an impact policy can write it.
- **Essential NPCs.** A partner the story cannot lose needs more than friendly-fire scale 0, since enemy splash still lands. Recommend an authored floor through existing levers (a last-stand heal in the impact policy; `down` instead of death) over a new invulnerability flag. Add a flag only if a fixture shows the levers leak.
- **Support actions.** Heal, resupply and buff are actions aimed at the leader. Under the owner's ruling that authors decide what a zero-scaled hit still does, a heal is an attack whose impact policy grants; a resupply is a grant sourced from the NPC. Start with leader-only aim. Choosing among several allies is a second target selection and should wait for a consumer.
- **Despawn and respawn.** Spawner plus tags covers summon and dismiss. A dead partner's corpse needs `keep_corpse` or it competes in the corpse budget.

### 3.8 Ownership, co-op and persistence

| Question | Options | Recommendation |
|---|---|---|
| Whose companion | Shared party NPC; per-player companion | Both, as data: an optional **owner seat** on the NPC. Unowned is shared. The leader may differ from the owner (a shared guide leads to the nearest player) |
| Owner leaves | Despawn; hold; hand to another seat | Follow the seat's harvest-and-hold: the companion holds with the seat and returns on rejoin. Authored override later |
| Replication | NPC records already replicate | Add owner and leader only if a HUD needs "mine". Order input rides §3.4 |
| HUD | Health bar, marker | Extend the teammate marker source to owned and shared partners; partner health needs a replication decision, the same one "teammate shield bars" asks |
| Persistence | Run-owned (story partner); character-owned (pet) | Run-owned first, in the party record (§3.2). Character-owned follows gear's rule (it travels with the character to any host) and is a separate decision with host-validation cost |

Graph evaluation, orders and catch-up stay host-only. Clients draw replicated state, as for every NPC.

### 3.9 Stand-in bot: NPC or AI-driven pawn

The equipment-sets brief left this call to companion work.

| | NPC with a player-like loadout | AI-driven player pawn |
|---|---|---|
| Brain | The statechart, unchanged | A second AI that synthesizes input, or motion verbs re-plumbed to emit input |
| Movement | Agent controller: walk, step, ride | Full player movement: dash, slide, vault, crouch |
| Weapons | Equipment sets; needs reload, hitscan, pickup | Inventory, ammo, pickup, modes: already there |
| World | Needs §3.5 | Triggers, occupancy, teleporters, seams: already there |
| Revive | Needs §3.7 | Assist both ways: already there |
| Seat | None; invisible to `players()`, roster, per-owner slots | Occupies a seat; needs a connectionless slot, saves and roster rules |
| Enemy AI | Targeted as a peer | Targeted as a player |
| Cost | Sum of the companion briefs | A new input-producing controller plus seat lifecycle work, and none of the companion briefs is saved |

**Recommend the NPC.** §7c names one brain authoring surface; an input-synthesizing bot is a second. The motion verbs are engine behaviors, not inputs, so the pawn route either forks them or builds a parallel steering stack on the player controller. Every capability the NPC route lacks is one the other partner roles need anyway. The pawn route's real advantage is seat parity: per-owner progression and "counts as a player" for free. Recover the second with explicit partner occupancy (§3.5) and accept the loss of the first.

What the NPC bot cannot do: player-only movement, so a map that requires a dash or vault to progress strands it without catch-up. That is acceptable for PvE co-op with catch-up; it would not be for competitive modes, which are not a target.

### 3.10 Perception, knowledge and barks

- **Own senses plus the party's.** A partner perceives as any NPC does. Add sharing: one party member's acquisition fills the others' awareness meters for that candidate. This is the alert-propagation row of `enemy-aggro-model.md`; build one mechanism keyed by sentiment (allies share), so enemy packs get it too.
- **No omniscience.** A partner that knows what its player knows needs the player's knowledge modeled, which nothing does. Sharing through the leader's damage (the assist term, §3.6) is the cheap proxy.
- **Barks.** Events, not engine speech logic: `npcEvents` sources for target acquired, target lost, leader downed, order received, goal reached, held shot. The mod owns lines, cooldowns and priority. Delivery to clients rides the co-op telegraph-sound route once it exists.

### 3.11 Scale and cost

- A leader binding should imply always-active. A partner ordered to hold far from every player would otherwise go dormant and act at 2 Hz. Tiers are cost machinery, so this is an engine rule, not an authored one.
- Follow replans at chase cadence. A party of four is noise beside a horde; a "citizen squad" of twelve is one more arena's worth. No new budget.
- Catch-up needs one walkable-point query per trigger, not per tick.
- `ai_pathfinding_mt_readiness.md` applies unchanged: leader position is one more registry-derived request input, snapshotted before any fan-out.

### 3.12 Proof without eyes

Every brief below needs a headless fixture and a scripted run (`testing_guide.md`; `in-progress/E20--scripted-run-capture/`): a follower keeps within its band through a route with a lift; a held shot counts when the leader stands in the lane; a spot's reactions fire once on arrival; a party member appears beside its leader after a level change. Load must reject what play would silently ignore: an unknown leader token, a `use` with no goal, a spot off the navmesh, a `follow` with no way to get a leader.

---

## 4. Doors

**Opens**
- A leader relation serves escorts, guides, pets, squads and enemy bodyguards alike. Enemy packs that follow a boss are the same graph vocabulary.
- Orders-as-state gives set-pieces forced targets, goals and re-homing through one `update` path, replacing three separately planned keys.
- Partner spots give enemies door operation and scripted walkers a destination vocabulary.
- Mod-declared commands serve abilities and pings beyond companions.
- A party section in the ledger is the first non-player carried state, and a small precedent for revisited-map state.

**Closes or constrains**
- Choosing the NPC bot defers pawn parity for bots indefinitely. Keep it reopenable: express partner capabilities as opt-ins on an entity, never as "is a player" branches, so a pawn under AI control could adopt them later.
- A separate partner occupancy means "all players" never silently includes a partner. Reversing that later changes existing maps' meaning.
- Follow-keeps-target bends "a position goal is non-engaged". State it as a named third motion class, or later verbs will blur the rule.
- An assist ranking term commits the engine to a second authored-scalar ranking input. A third request should prompt a general weighted-term design instead.
- Run-owned companions first means a character-owned pet later must add host validation, as gear did.
- Naming: `AiEnemy`, "Enemy Spawner" and `DEFAULT_ENEMY_FACTION_INDEX` mislead once allies are placed. Pre-stable, rename when the first ally fixture lands rather than bridging.

**Must not happen by accident**
- A following companion standing in a seamless seam holds the swap forever (§1.2).
- A companion in the default attack pool is throttled by budgets tuned for enemies.
- An unowned companion's corpse is evicted by the corpse budget mid-revive window. Down bodies are outside the budget; corpses are not.

---

## 5. Candidate briefs

Ordered. Each depends on combat policy (player faction nameable, friendly-fire table) unless noted. "Overlaps" names roadmap or draft items to reconcile when the brief is drafted.

1. **Leader binding and follow** — *thin first slice.*
   Outcome: a placed or spawned NPC allied to players follows a leader in a spacing band and fights while it follows; the dev mod gains one companion on a campaign map, proven by a scripted run through an arena and a lift.
   Depends on: combat policy.
   Overlaps: Epic 10 "Runtime-movable home anchor" (kept distinct; shares the re-aimed position goal), playtest defects "Target on a mover" and "Home on a mover" (the mover-deck goal fix lands here or first).
   Why first: it adds the one new relation and the one rule change (follow keeps its target) everything else reads, with a real consumer and no new script surface beyond a placement key.

2. **NPC orders as state** — script direction.
   Outcome: `npcs().update` gains `leader`, `goal`, `target` and per-entity `state` writes, and `npcs().on(arrivesAt(...))` reports completion, so a script directs an NPC by changing what its graph reads.
   Depends on: 1.
   Overlaps or supersedes: the E18 group handle's future `target` and `hostility` keys; Epic 10 "Runtime-movable home anchor" (an `anchor` key here would close it); Epic 10 "Patrol routes" script assignment.

3. **Catch-up and party carry**
   Outcome: a follower that loses its leader relocates unseen, and an opted-in party member crosses a level change and a checkpoint with its equipment and state, arriving beside its leader.
   Depends on: 1.
   Overlaps: Epic 25 hub non-goal "Non-player entities crossing"; `ready/E25--seamless-seam` NPC hold (needs an exemption); the saves brief's ledger sections; Epic 10 "Long-range routing" (catch-up reduces its urgency for followers).

4. **Partner combat floor**
   Outcome: a partner holds fire when an ally is in its lane, prefers what threatens or was hit by its leader, reloads, and may fire hitscan; the friendly-fire table decides whether a zero-scaled ally stops a player's shot.
   Depends on: 1; melee brief for melee partners.
   Overlaps: equipment-sets non-goals (NPC reload, hitscan ally fire); `enemy-aggro-model.md` threat prioritization; combat policy (shot pass-through is a table question).

5. **Partner spots and NPC use**
   Outcome: a map author places `partner_spot` entities, checked against the navmesh at compile; an NPC sent to one fires its arrive, use and leave reactions, so a partner holds a switch or opens a door.
   Depends on: 2.
   Overlaps or supersedes: Epic 17 "Enemy door operation" (same `use` action and operable-door nav cost; draft as one brief).

6. **Partner down, revive and support**
   Outcome: a player revives a downed partner, a partner revives a downed player, a script raises one, and a partner heals or resupplies its leader through the grant chokepoints.
   Depends on: 1, 4; `drafts/E10--npc-response-to-downed-targets/` (life-state reads).
   Overlaps: Epic 18 player revive (assist widens to NPC sides); Epic 18 "Defense-layer reads in interaction-pair expressions".

7. **Party ownership and co-op presentation**
   Outcome: an NPC may carry an owner seat; group commands filter by owner; an owner's leave and rejoin hold and restore its companion; each client's HUD marks and shows health for its party.
   Depends on: 1, 2.
   Overlaps: Epic 16 "teammate shield bars" (same replication decision); `drafts/coop--bound-presentation-despawn/`.

8. **Mod-declared player commands**
   Outcome: a mod declares commands that bind, rebind and list like engine ones; a press fires a host player event carrying the presser's aim point and aimed entity, so a mod builds its own order keys.
   Depends on: 2 for the companion consumer; independent as an input feature.
   Overlaps: `drafts/input-contextual-priority/` (availability and shared keys); `player_options.md` §6 controls panel.

9. **Partner occupancy and touch**
   Outcome: opted-in NPCs count in a per-tag partner occupancy beside the player one and may take teleporters, so pressure plates and count puzzles can include a partner by an author's choice.
   Depends on: 5.
   Overlaps: Epic 18 co-op activation policy (player-keyed occupancy stays untouched).

10. **Party awareness and barks**
    Outcome: allies share awareness of a candidate one of them acquired, and NPC events for acquisition, loss, leader down, order and goal let a mod author callouts that reach every co-op peer.
    Depends on: 1.
    Overlaps: `enemy-aggro-model.md` alert propagation (one mechanism for packs and parties); `drafts/E10--coop-enemy-telegraph-sounds/` (delivery route).

11. **Stand-in bot**
    Outcome: a mod fills an empty co-op seat's role with an NPC built from briefs 1–9 and a player-like equipment set; the brief records the NPC-versus-pawn decision and what a bot cannot do.
    Depends on: 1–7, 9; equipment sets.
    Overlaps: equipment-sets non-goal "whether a co-op bot is an NPC or an AI-driven player pawn" (answers it).

**Sequencing note.** 1 → 2 is the spine. 3, 4 and 5 are independent of each other after it and can be ordered by which partner role the owner wants first: combat (4, 6), puzzle (5, 9), or campaign continuity (3). 8 and 10 have consumers outside companions and can move earlier on their own merits. 11 is a capstone and mostly content.
