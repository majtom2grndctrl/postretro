# E10--npc-equipment-sets

Brief · resumable · draft, owner rulings of 2026-12-07 applied, weapon switching added 2026-12-09; `/validate-plan` Reshape on switching accepted 2026-12-10; owner rulings of 2026-12-11 applied; re-anchored on `main` after E16 landed; round-3 owner rulings of 2026-12-11 applied; owner API review pending · Epic 10 · reads: `context/lib/entity_model.md` §2 (Weapon vocabulary, Weapon mounts, Defense layers and damage types), §4, §7c · `context/lib/scripting.md` §1 (Authoring API style), §2, §11, §12 · `context/lib/networking.md` §Weapon placement is content, §Version gates, engine-randomness posture · `context/lib/resource_management.md` §7 (Sockets) · depends on `done/E16--persistent-firing-modes/`, `done/E10--npc-weapon-mounts/`, `done/E21--character-weapon-mounts/` · read at 1f9cf67f

## Problem
Owner-requested capability (2026-11-13 roadmap item "Weapon-gated enemy attacks"; confirmed 2026-11-22): a modder or level designer equips individual NPCs of one archetype differently, and equipment can change during play. One grunt carries a rifle, the next a plasma rifle, armor and a visor. Today an enemy's weapons are fixed in its archetype's attack rows and its armor in its `health` block, and after `E10--npc-weapon-mounts` it mounts every weapon its attacks name. No placement key, spawner key or script step varies any of them, so each combination needs its own archetype and map classname, a spawner releases only one, and nothing can change what an NPC carries at runtime. When done:
- Each NPC instance carries its own weapons, wears its own gear and has its own defense layer capacities.
- An NPC wields one carried weapon at a time and switches on its behavior's or a script's command, as a player does, so a companion or a mixed-arms enemy can carry a rifle and a pistol (owner, 2026-12-09; companions and co-op bots that switch weapons are goals this serves).
- An attack is available only while its weapon is wielded or built into the rig, and only carried weapons and worn gear show on the NPC's rig, the wielded weapon in hand and the rest holstered.
- An archetype declares named equipment sets as authoring bundles, and a placement, spawner or script equips one.
- Co-op clients see what each NPC actually carries and wears.

## Decisions
- **Carried equipment is the runtime state; a set is how it is chosen.** An instance's state is its carried weapons, its worn gear items and its layer stack; its mounted list composes from them. The set it was equipped from does not survive spawn or `equip`. The gate, the guard and the wire read carried equipment only. So later single-item give, take, drop and pickup, of weapons or gear, are additive for the gate, guard and wire, though not for the graph checks (below). "Carried" is named apart from held ownership (`entity_model.md` §3), held enemies (§7c) and the player's carried loadout across level changes (`CarriedLoadoutWire`).
- **Weapons are referenced by identity.** Every weapon reference this brief adds or touches takes the weapon archetype's `defineEntity` value, as `inventory.loadout` and `mesh.mounts` do: set weapons and the guard. `defineAttack`'s `weapon` already takes one, since `done/E16--persistent-firing-modes/` retires its string form.
- **Gear is a first-class carried item.** `defineGear` returns a handle for a non-weapon worn prop and names no model: each character's `mesh.mounts` maps it to props baked for that rig, as for a weapon (`done/E10--npc-weapon-mounts/`), so gear stays rig-independent. Gear needs no `defineMod` registration: load learns gear names from every set an archetype lists, as it learns sets from the archetypes that list them. A mount entry whose `item` is neither a weapon nor such a gear name keeps today's no-weapon warning. The owner chose it as the shape that serves PostRetro longest: a set's gear is a default loadout, which later gear give and take override piece by piece, as for weapons.
- **Equipment set is a descriptor-owned authoring bundle.** `defineEquipment` returns a handle. It names weapons, gear items and capacity overrides for the archetype's defense layers. Sets are rig-independent and shareable across archetypes. An archetype lists its sets; the list needs no `defineMod` registration. A placement selects a declared set and never tunes one (`entity_model.md` §4).
- **Set and gear names are binding-name sugar.** Each is named by its binding, as damage types and defense layers are (`scripting.md` §2), in the forms the Boundary inventory pins. A set name diverges from §2's ghost-style rule, "The name is an explicit field, not binding-name sugar, because map files reference it as a string": the owner accepts it, as a damage type already reaches the map by its binding name through `crush_damage_type` (cost: `research.md` §Set names). No map names gear, so gear diverges from nothing.
- **Mounts compose over carried items, and gear wins its socket.** `E10--npc-weapon-mounts` composes an NPC's mounts and its shot origin from its carried weapons through `mesh.mounts`. Here:
  - A set's weapons are carried and its gear worn. An item neither carried nor worn does not mount.
  - The mounted list composes base `mesh.attachments`, then holstered weapons' `holstered` attachments, then the wielded weapon's `attachments`, then worn gear's mounts, later winning per socket. A holstered weapon whose entry names no `holstered` map draws nothing; an entry may name `holstered` without `attachments`, so nothing draws in hand and shots leave from the eye under the missing-muzzle rule. The owner's rule: a gear set is a default loadout, and it overrides as needed.
  - The shot origin reads the mount table, not the drawn list (`done/E10--npc-weapon-mounts/`), so a weapon whose model gear displaces still fires from where its posed muzzle would be: the hand, where the attack animation aims. Such gear is an authoring mistake that load warns about (Load rules); the engine builds no fallback for it.
  - That brief's one-model-per-socket rule runs per set over the set's weapons' `holstered` maps, which draw together. Their `attachments` never draw together, since one weapon is wielded, so two of a set's weapons may put different models in one hand (Load rules).
- **Equipment is not Inventory.** No `Inventory` component, held ownership, input-driven switching lane, reserve ammo or pickup. The wielded weapon and a switch's target are names in carried state, the counterpart of `Inventory`'s active slot and switch target without registry entities. Switching runs on the shared weapon state machine (`entity_model.md` §2, Weapon state), on each carried weapon's own state, so NPCs and players switch by one set of rules. Weapon state is host-only, per carried weapon, and never a registry entity. `done/E16--enemy-ranged-projectile/`'s rejection of `Inventory` for enemies still holds (`research.md` §Prior commitments), and the one-weapon-vocabulary rule stands.
- **One wielded weapon.** An NPC wields at most one of its carried weapons; the rest are holstered, except built-in weapons (below). Holstered weapons keep their state and their passive update (cooling, refill), and their recovery freezes, as a player's holstered instances do (`entity_model.md` §2).
  - A set's `wield` names the weapon wielded at spawn and after `equip`; absent, its first listed weapon that is not built in. A set without such a weapon wields none.
  - An NPC with one wieldable carried weapon always wields it: nothing holsters it, and a `wield` naming it starts nothing.
  - A down or held NPC keeps its carried weapons, their state (ammo, heat and recovery, the passive update running) and its wielded weapon. A switch in progress runs on its timers to completion, as a downed player's does (owner, 2026-12-11). A revive does not refresh its weapons.
  - A death that settles (zero health without life states, or a body life state) cancels a switch running at that moment, and the hand keeps the weapon then in hand. The corpse keeps its carried weapons, wielded weapon and worn gear. A corpse raised by `setLifeState` comes back carrying and wielding them, with fresh weapon state, as a revive gives today.
  - Without `equipment`, an archetype's attacks may name at most one weapon that is not built into its rig, which it wields; more rejects load, naming the archetype and the weapons, since nothing would say which is in hand (owner, 2026-12-10).
- **Built-in weapons are always ready.** A weapon whose `mesh.mounts` entry names a `muzzleSocket` and no `attachments` is built into that rig, an arm cannon say. It is never wielded or holstered: carried means ready, it fires during another weapon's switch, and it never counts toward the one wielded weapon. Built-in is per rig, as a mount is, so one weapon can be built into one archetype and held by another. Sets and graphs are shared across rigs, so naming a built-in weapon is never an error: `wields` reads true while it is carried, a `wield` naming it starts nothing, and a set's `wield` naming it falls through to the rig's first listed weapon that is not built in (owner, 2026-12-11).
- **Switching is explicit.** An attack on a holstered weapon never switches; the author's graph or a script does (owner, 2026-12-09).
  - An activity's own action may be `wield` (`ActionVerb::Wield`), started once per entry. Load rejects `wield` anywhere else (an offense-selector row, or an activity whose action is dropped), since it could never start there; it also rejects a graph `wield` naming a weapon no set lists, or, without `equipment`, any weapon. At runtime a graph `wield` naming a weapon the NPC does not carry starts nothing.
  - A host-only group step `npcs(...).wield(weapon)` starts the same switch on each subject. It queues with `equip` and applies at the start of the next tick, in reaction order, so an equip then a wield in one reaction switches over the post-equip carried state. A graph `wield` on that tick's decide does not retarget a switch the step started: the script wins. The step warns and skips a subject not carrying the weapon, and skips a subject whose death has settled silently, as `equip` does (owner, 2026-12-11). A down or held subject starts the switch, which runs on.
  - A `wield` naming the weapon wielded with no switch running starts nothing. A `wield` during a switch, the weapon being lowered or raised included, does what a player's switch request does in the same machine state (`done/E16--wieldable-switching-inventory/`; owner, 2026-12-11).
  - A switch lowers the wielded weapon and raises the new one through the shared machine's `Lowering` and `Raising` states, on the weapon descriptor's `lowerMs` and `raiseMs`, as a player's switch does. The lower's named ending is the hand swap, which changes the wielded weapon and recomposes the mounts: at the clip's `swap` event, or the event its `at` names, while the NPC is still in the `wield` activity whose clip carries it, neither down nor held; else when the lower's timer expires, so a switch whose activity is left early, by a flinch, a knockback or a row, still completes (owner, 2026-12-11).
  - A row into a `wield` activity is skipped, as a row to an unavailable attack is, when its `wield` would start nothing: its weapon is not carried, is built in, is the lone wieldable weapon or is wielded with no switch running, or the player's switch rules refuse the request mid-switch.
  - An NPC in a `wield` activity leaves it on the next decide, as an unavailable attack's activity does, once its weapon is neither wielded nor the running switch's target: an equip dropped the weapon or cancelled the switch, a step retargeted the switch or suppressed the activity's own `wield`, or a reload cancelled the switch.
  - From switch start to raise end no wieldable weapon's attack is available. The outgoing weapon's running attack cancels at switch start, as the machine's lower cancels a player's, and the active-path gate leaves an activity on it. A switch holds no attack turn and requests no token.
  - `wields(weapon)` is true while that weapon is wielded and fully raised, or carried and built in. A graph switches by entering a `wield` activity and leaves it on `wields`.
- **Layers: capacity overrides on declared layers.** A set's `layers` override the literal capacity of layers the archetype's `health` block declares. Stack shape, drain order, recharge and resist stay archetype-owned, so the stack never changes shape at runtime, keeping `grantLayer`'s existing-layers-only rule (`done/E16--damage-types-and-defense-layers/`). A capacity-0 layer is present and skipped by every hit (`scripting.md` §11), so an archetype declares armor at 0 and a set raises it. Health max, hitbox, model, animations and behavior stay archetype-owned.
  - This is a named exception to §11's "a parameter changes by derivation, never by a write verb". A set is a selection, as a placement's archetype is, and `equip` re-selects; it writes no parameter. The derivation path stays the expert route: a capacity expression over per-entity state, set with `npcs().update`. Sets give the novice route a literal.
- **Gated attacks.** An attack that names a weapon is available only while the instance wields that weapon, fully raised, or carries it built into its rig (Built-in weapons), and AI can fire the attack: the weapon resolves and, in the attack's mode, else the weapon's default, fires projectiles and names one. Fireability belongs to the attack, not the weapon: a hitscan weapon's attack in a projectile mode fires, and its attack in a mode that sets no projectile does not. A row to an unavailable attack is skipped, as a failed guard is: it holds no turn, requests no token, plays no release and never whiffs, and the next row is evaluated. Contact attacks name no weapon and are never gated. An archetype without `equipment` carries every attack weapon, as under `E10--npc-weapon-mounts`, and the fireable rule holds there too: an unfireable attack is unavailable and its rows are skipped, replacing today's turn and whiff, which also set no cooldown. Graph evaluation stays host-only (§7c).
  - The gate applies to the active path too: an activity whose attack becomes unavailable reads as left on the next decide, through its first enabled row, else the graph's initial activity, and its attack turn ends, whether a mark, a hold or a release holds it.
- **Graph checks read availability.** The stances brief rejects a reached rest left with no way out (`done/E10--enemy-stances-and-telegraphs/`). That check, and a new one, run against availability: an attack counts only while it is fireable and its weapon wielded or built in.
  - On an archetype with `equipment`, both run once per declared set and wielded weapon: for each weapon the set carries wielded, or with none wielded for a set without weapons. Without `equipment`, once, its one attack weapon wielded. Built-in weapons count as available under every wielded weapon. A rest's row to a `wield` activity is a way out only under a set that carries that weapon, not built into the rig, and does not wield it.
  - The new check rejects a carried state that leaves the attack of the graph's initial descent (the root's initial activity and each nested initial) unavailable: the active-path fallback ends at the initial activity, so it must stay enterable.
  - A failure rejects load, or the hot reload, naming the archetype, the set if any, and the rest or activity. An unfireable attack alone never rejects; only a graph it leaves stuck does.
  - Give and take will reach carried states no set declares, so these checks need a runtime answer when they arrive.
- **Guard reads.** `carries(weapon)` is true while the instance carries that weapon, wielded or holstered; `wields(weapon)` is above. On an archetype without `equipment`, `carries` reads true for every weapon an attack names. Load rejects a weapon that none of the archetype's sets lists, or, without `equipment`, that no attack names.
- **Selection.** The `equipment` key on a placed enemy names one set. The same key on `entity_spawner` names one set for every copy.
  - With the key absent, on either, each instance draws by weight (default 1) from its per-instance behavior-draw seed. A weight-0 set is never drawn; only a key or `equip` gives it. The draw is host-only, at spawn, consequences-only, and independent of spawn order wherever the behavior draws are.
  - An unknown name warns, naming the key's entity, the archetype and the name, then draws.
  - A key on an entity whose archetype declares no `equipment` warns once, naming the entity, the archetype and the name, and the instance carries every attack weapon.
- **Runtime equip.** `npcs(...).equip(set)` is a host-only group step that replaces carried equipment with the set's.
  - Wielded weapon: the set's `wield`, unless the set carries the weapon already wielded, which stays in hand. A switch in progress cancels, and the hand takes the equip's result without a switch. Recovery a weapon owes, the deploy clamp's included, stays owed when an equip cancels a switch.
  - Weapons: one carried before and after keeps its live state. One not in the set is dropped with its state, and a drawn or running attack on it is cancelled. One newly added arrives fresh.
  - Layers: a layer whose capacity the equip changes arrives full at its new capacity. A layer whose capacity is unchanged keeps its value.
  - Gear: the subject wears the set's gear items; gear the set lacks comes off.
  - The mounted list recomposes and rebinds.
  - A subject whose archetype lacks the set warns and is skipped; the other subjects still switch.
  - A subject whose death has settled is skipped silently, its state unchanged: one at zero health without life states, or in a body life state (`entity_model.md` §7c, Life states and corpses). An equip re-arms the living and the down; a corpse keeps what it carried at death (One wielded weapon), and a squad-wide equip would otherwise warn for each fallen member. A subject in a living or down state is equipped at any health, and so is a held one, so a revived or released NPC carries what its squad carries.
  - An equip applies at the start of the next tick, before every impact phase (mover crush included), so every hit from then on drains the post-equip stack, the same under every frame split. A hit on the reaction's own tick drains the pre-equip stack.
  - Two equips on one tick both apply at the next tick's start, in reaction order.
- **Replication carries carried weapon, wielded weapon and worn gear identities.** An equipment-bearing NPC's snapshot record gains its wielded weapon's canonical name, its carried weapons' canonical names and its worn gear names (Wire format). A hand swap reaches a client on the first snapshot stamped at or after the swap tick; the switch clip replicates as the activity's animation already does.
  - Each client composes the mounts from its own descriptors with `E10--npc-weapon-mounts`'s composer over the listed weapons, the wielded one in hand and the rest holstered, and gear, as it composes a pawn's from `active_weapon_archetype`. With the field absent, it composes as for an NPC without equipment.
  - A listed item the client's table lacks mounts nothing under the missing-entry rule; a mount model the client has not loaded is skipped with one warning (E21).
  - Layers and the gate have no client consumer and stay host-only. Fire sounds and projectiles already carry their own identity.
  - The compatibility digest stays as it is: descriptors resolve locally by name (`entity_model.md` §7d precedent).
- **Hot reload never re-equips.** Carried weapons, the wielded weapon, worn gear, the mounted list and the layer stack stay as worn, as a live player loadout does (`done/E16--wieldable-switching-inventory/`). Weapon descriptor edits reach carried weapons as today. Set edits reach the next spawn or `equip`. Mount edits, gear's included, apply at the next level load, as every `mesh` edit does. A base-descriptor reload rebuilds the layer stack under the existing match-by-name rule and applies the instance's capacity overrides before kept values clamp, so a value clamps to the override capacity. A carried weapon the reload removes leaves its attacks unavailable.
- **A reload that adds or removes `equipment` applies the new rule at once.** It is a deliberate exception to never re-equipping. Removing `equipment` makes each live instance carry every attack weapon, its gear dropped and its set's layer-capacity overrides dropped: layers return to the archetype's base capacities, values clamping to them, as if spawned without sets. Adding it equips each live instance as at spawn: by its key, else by draw. Either way a switch in progress cancels, and the hand takes what the new rule gives it.
- **Load rules (both runtimes, twin behavior).** Each of these rejects load:
  - an empty list, a duplicated set, or a weight that is not finite and ≥ 0;
  - a list whose weights are all 0;
  - a set's `wield` naming a weapon the set does not list;
  - on an archetype without `equipment`, attacks naming more than one weapon not built into its rig;
  - an entry key other than `set` and `weight`;
  - a capacity override naming a layer the archetype does not declare, a layer whose base capacity is an expression, or a capacity that is not a finite literal ≥ 0 (the rejection names the set and the layer);
  - two weapons of one listed set whose `holstered` maps put different models on one socket. The rejection names the set, the archetype and the socket;
  - a `mesh.mounts` entry naming `holstered` beside `muzzleSocket`: a built-in weapon never holsters;
  - two gear items of one listed set whose mounts put different models on one socket, since only one could ever draw. The rejection names the set, the archetype and the socket;
  - a `mesh.mounts` entry for a gear item that names `muzzleSocket`: gear fires no shot, so the entry would draw nothing. The rejection names the character and the gear item;
  - a gear name equal to a weapon's canonical name, so a mount entry's `item` resolves to one kind. The rejection names both;
  - a set that lists one weapon or gear item twice, overrides one layer twice, or carries a key other than `weapons`, `wield`, `gear` and `layers`. The rejection names the set and the item or key.

  These warn and load:
  - `equipment` on a descriptor without `behavior`; the block drops.
  - An unfireable attack on a set weapon, once per archetype, set and attack: AI cannot fire it, which is unsupported, not invalid. It stays unavailable. An archetype without `equipment` has no set to warn on; its unfireable attack keeps the runtime warn-once.
  - On an archetype that declares `equipment`, a mount entry for a weapon or gear item none of its sets lists, once at load, naming the archetype and the item; it never mounts. An archetype without `equipment` stays silent (Designers over structure, `index.md` §2).
  - A set weapon or gear item without a mount entry, under `E10--npc-weapon-mounts`'s missing-entry rule.
  - A set whose gear's mount covers a socket one of its own weapons' mounts uses, once at load, naming the archetype, the set, the gear item, the weapon and the socket. The gear wins the socket.
- **Non-goals.**
  - Holstering a lone weapon or emptying the hand: an NPC with one wieldable weapon always wields it (owner, 2026-12-10), and `wield` names a weapon, as a player's switch names a slot.
  - Automatic switching: an attack on a holstered weapon is skipped, never a switch (owner, 2026-12-09). A policy that switches for an attack is additive later.
  - Companion behavior and co-op bots (following, orders, ally squads, filling a player slot): this brief gives every NPC switching by the player's rules, and faction sentiment already makes an ally; companion AI is its own work, and whether a co-op bot is an NPC or an AI-driven player pawn is that work's call.
  - Single-item give, take, drop on death, NPC pickup and scavenging, of weapons or gear: later Epic 10 work, additive on carried state; each item brings its own mount. A companion or co-op bot will need pickup, and carried state is where it lands.
  - NPC reload: AI never reloads, so a magazine weapon a companion carries dry-fires once empty (`reference_rocket` after four rounds). Reload is additive on carried weapon state.
  - Gear that grants layers, stats or behavior: a set's `layers` carry armor, and gear is worn identity. Widening gear later breaks no content.
  - A guard on worn gear: `carries` takes a weapon. A gear read is additive later.
  - A set restricting a modal weapon's modes: a set carries a weapon with every mode it declares, and attacks choose modes (`done/E16--persistent-firing-modes/`).
  - Hitscan AI fire: AI fires only projectile attacks, judged per attack in its mode. The reason is enemy policy, readable and dodgeable enemy fire (owner, 2026-11-23); an ally firing hitscan at enemies costs the player nothing, so hitscan fire for allies is additive later. An NPC hitscan weapon or mode is valid content; dev content stays projectile-only.
  - Two of one weapon (dual wield): weapon state is keyed by weapon.
  - Per-set layer kinds, recharge, resist, health max, model or animations. Widening overrides later breaks no content.
  - Generating FGD `choices` from descriptors: the FGD stays hand-written, and the key is a string.
  - Player use: player pawns keep `inventory.loadout`.
  - Replicating NPC weapon resource state: no client consumer, since enemies have no HUD and weapon cues carry resolved sounds.
- **Docs amended at promotion:**
  - `entity_model.md`: Components, Weapon vocabulary (identity references), Weapon mounts (an NPC wields one carried weapon; holstered weapons draw their `holstered` map; built-in weapons; the one-model rule per set over `holstered` maps; a set's weapons are carried and its gear worn; worn gear composes last and wins its socket; a weapon gear displaces still fires from its posed muzzle; gear entries never name `muzzleSocket`; weapon and gear names never collide; an unused entry warns under `equipment`), Defense layers (set capacity overrides), §4 equipment selection, §7c the `wield` action, explicit switching and its timing, the gate (the active path included) and graph checks per wielded weapon.
  - `scripting.md`: §2 (equipment sets take binding-name sugar, an exception to the ghost-style explicit-name rule beside damage types; gear is named by binding as damage types are, with no `defineMod` registration), §11 (`wields`, the `wield` action, the set-capacity exception to derivation), §12 (the `equip` and `wield` group steps).
  - `networking.md`: an NPC's wielded weapon, carried weapons and worn gear on its record, composed on each client from identity; §Version gates history; the randomness posture (set draws ride the enemy behavior-draw exception and run at spawn).
  - `build_pipeline.md`: §Custom FGD.
  - Human-facing: `docs/scripting-reference.md`, `docs/level_design.md`, `docs/weapon-mounts.md` (gear entries in `mesh.mounts`), `sdk/TrenchBroom/postretro.fgd`.

### Scripting surface
Owner reviews this surface personally before promotion.
```ts
import { brain, carries, defineAttack, defineEntity, defineEquipment, defineGear, defineReaction, npcs, wields } from "postretro";
import { armor } from "./defenses";
import { rifleBurst, rifleLong, squadRifleEntity as rifle } from "./enemy-rifle";
import { referencePlasmaBoltEntity as plasmaRifle } from "./reference-projectiles";

// A worn item, named by binding. It names no model: each rig's `mesh.mounts` does.
// Luau passes the name: defineGear("visor").
export const visor = defineGear();

// Rig-independent bundles of weapons, gear and layer capacities, named by binding:
// the map key `equipment` reads "rifleKit" / "plasmaKit". Luau passes the name: defineEquipment("rifleKit", { … }).
export const rifleKit = defineEquipment({ weapons: [rifle] });
export const plasmaKit = defineEquipment({
  weapons: [plasmaRifle, rifle], // both carried, one wielded
  wield: plasmaRifle, // in hand at spawn and after equip; defaults to the first listed
  gear: [visor], // a default loadout
  layers: [{ layer: armor, capacity: 40 }], // overrides a declared layer's capacity
});
export const disarmedKit = defineEquipment({ weapons: [] });

// One carried rifle serves both modes: sets choose weapons, attacks choose modes.
const shoot = defineAttack({ weapon: rifle, mode: rifleBurst /* positioning, draws, release… */ });
const longShot = defineAttack({ weapon: rifle, mode: rifleLong /* … */ });
const bolt = defineAttack({ weapon: plasmaRifle /* … */ });

export const grunt = defineEntity({
  canonicalName: "grunt",
  components: {
    // faction as for any NPC
    mesh: {
      model: "models/grunt/model.gltf",
      // Table owned by E10--npc-weapon-mounts. `attachments` draw while wielded, `holstered` while carried
      // but not wielded; gear wins its socket. Two weapons share `hand_r`: only the wielded one draws there.
      mounts: [
        {
          item: rifle, // one entry, both modes
          attachments: { hand_r: "models/ar_4/grunt.gltf" },
          holstered: { spine_upper: "models/ar_4/grunt_back.gltf" }, // slung on the back
        },
        { item: plasmaRifle, attachments: { hand_r: "models/cyberpunk_weapons/rpg/grunt.gltf" } },
        { item: visor, attachments: { head: "models/visor/grunt.gltf" } }, // baked for this rig
      ],
      // animations…
    },
    health: { max: 100, layers: [{ layer: armor, capacity: 0 }] }, // present, skipped until a set raises it
    equipment: [
      { set: rifleKit, weight: 3 },
      { set: plasmaKit }, // weight defaults to 1
      { set: disarmedKit, weight: 0 }, // never drawn; a key or equip gives it
    ],
    behavior: {
      initial: "idle",
      activities: {
        idle: { animation: "idle", motion: "hold" },
        kite: { animation: "walk", motion: "strafe" },
        shoot: { animation: "shoot", motion: "chaseTarget", action: { attack: shoot } }, // skipped unless wielded
        snipe: { animation: "shoot", motion: "hold", action: { attack: longShot } },
        bolt: { animation: "shoot", motion: "hold", action: { attack: bolt } },
        // A switch: lowerMs, the hand swaps at the clip's `swap` event, then raiseMs. No wieldable weapon's attack fires meanwhile.
        drawRifle: { animation: "draw_rifle", motion: "hold", action: { wield: rifle } },
      },
      transitions: {
        "*": [{ to: "idle", when: brain.hasTarget.not() }],
        idle: [
          // `carries` gates a row no attack gate covers: a plasma carrier strafes before it fires up close.
          { to: "kite", when: carries(plasmaRifle).and(brain.hasTarget).and(brain.targetDistance.lt(6)) },
          // A far target: a plasma wielder carrying the rifle draws it. An attack never switches on its own.
          { to: "drawRifle", when: carries(rifle).and(wields(rifle).not()).and(brain.targetDistance.gt(12)) },
          { to: "snipe", when: brain.hasTarget.and(brain.targetDistance.gt(12)) }, // skipped unless the rifle is wielded
          { to: "shoot", when: brain.hasTarget },
          { to: "bolt", when: brain.hasTarget },
        ],
        kite: [
          { to: "idle", when: carries(plasmaRifle).not() }, // an equip that drops the plasma rifle ends the kite
          { to: "bolt", when: brain.timeInActivityMs.gt(1500) },
        ],
        drawRifle: [{ to: "snipe", when: wields(rifle) }],
      },
    },
  },
});

export const rearm = defineReaction("squad.rearm", npcs({ tag: "squad_b" }).equip(plasmaKit));
export const sling = defineReaction("squad.sling", npcs({ tag: "squad_b" }).wield(rifle)); // timing only, no clip
```

### Boundary inventory
Both runtimes ship.

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| set declaration | descriptor equipment table | `"equipment"` (list of `{set, weight}`) | `defineEquipment`, `components.equipment` | `defineEquipment`, `components.equipment` | n/a |
| set name | binding name | string | binding name, inserted at build; may be passed explicitly | explicit first argument, as for `defineDefenseLayer` | `equipment` on `AiEnemy` and `entity_spawner` |
| set wield | the weapon wielded at spawn and equip | `"wield"` in a set: canonical name | `wield` (weapon `defineEntity` value) | `wield` | n/a |
| set gear | gear items a set lists | `"gear"` in a set: list of gear names | `gear` | `gear` | n/a |
| gear item | gear name | string | `defineGear()`, binding name inserted at build; may be passed explicitly | `defineGear("<name>")`, explicit first argument, as for `defineDefenseLayer` | n/a |
| weapon reference | canonical name | canonical name string | weapon `defineEntity` value | weapon `defineEntity` value | n/a |
| mount item | weapon canonical name or gear name; the two never collide | name string in a `mounts` entry's `"item"` | weapon `defineEntity` value or gear handle | weapon `defineEntity` value or gear handle | n/a |
| mounts | defined by `E10--npc-weapon-mounts`; an entry gains `holstered` | `"holstered"` in a `mounts` entry: socket → model map | `holstered` | `holstered` | n/a |
| wield action | `ActionVerb::Wield { weapon, at }` | `{ "wield": <canonical name>, "at"? }` in an activity's `action` | `action: { wield: weapon, at? }` | `action = { wield = weapon, at = … }` | n/a |
| guard read | brain scope, name-keyed leaf | `@carries.<weapon>` | `carries(weapon)` | `carries(weapon)` | n/a |
| wield guard | brain scope, name-keyed leaf | `@wields.<weapon>` | `wields(weapon)` | `wields(weapon)` | n/a |
| group step | typed command | n/a | `npcs(…).equip(set)` | `npcs(…):equip(set)` | n/a |
| wield step | typed command | n/a | `npcs(…).wield(weapon)` | `npcs(…):wield(weapon)` | n/a |
| NPC carried equipment | snapshot record, optional: wielded weapon, carried weapons and worn gear | see Wire format | n/a | n/a | n/a |

### Wire format
NPC carried equipment on the snapshot entity record, bitcode like the record's other fields, mirroring `active_weapon_archetype`'s presence-flag shape:
- A presence flag. Absent: the client composes as for an NPC without equipment. A false flag with a wielded name or a non-empty weapon or gear list is malformed, as for `active_weapon_archetype`.
- Present: the wielded weapon's canonical name, empty for none; then the carried weapons' canonical names, then the worn gear names, each list sorted with no duplicates. An out-of-order or duplicated name in either list is malformed, and so is a wielded name the carried list lacks. An empty list carries none.
- Valid only on records whose class is `descriptor:`. The net crate is registry-blind and checks only the flag's consistency, so netcode rejects a record of any other class carrying it. `validate_active_weapon_metadata`, which rejects misplaced metadata, is the precedent.
- Bumps `WIRE_VERSION` (47 at read, E16's bump) and `SNAPSHOT_VERSION` (29 at read; E16 leaves it).

## Acceptance
### Automated
**Per-instance equipment**
- [ ] Two placements of one archetype, keyed to different sets: each fires only the weapon it wields and any built into its rig, has its set's layer capacities, and mounts the composed list of base attachments, then holstered weapons' `holstered` maps, then the wielded weapon's `attachments`, then worn gear's mounts.
- [ ] One set listed by two archetypes on different rigs mounts each archetype's own bake for the same weapon, and each archetype's own model for the same gear item.
- [ ] A set without `layers` keeps the base capacities. A set that raises a capacity-0 layer makes it drain before health. An instance whose set leaves it at 0 takes every hit on health.
- [ ] An archetype without `equipment` fires and mounts every attack weapon and loads as under `E10--npc-weapon-mounts`.
- [ ] An equipment-bearing NPC holds no `Inventory`, and spawning it or equipping it adds no registry entity for a carried weapon or gear item.

**Gear wins its socket**
- [ ] Gear whose mount names a socket that a base attachment and a carried weapon's mount both use draws the gear there, whatever order its set lists its weapons and gear in.
- [ ] A set whose gear's mount covers a socket its own weapon's mount uses loads in both runtimes and warns once at load, naming the archetype, the set, the gear item, the weapon and the socket. Equipped, the gear draws on that socket, and the weapon's shots still leave its posed muzzle, whether the gear displaces the model carrying the `muzzle` or another of that weapon's models. The same gear on a socket where only another set's weapon mounts loads without that warning.
- [ ] Two gear items of one set whose mounts put different models on one socket reject load in both runtimes, naming the set, the archetype and the socket; the same two naming one model there, or in different sets, load.

**Gate, both sides**
- [ ] With a weapon wielded, its attack fires and its mount shows in hand; one wielded modal weapon fires attacks in two of its modes. With it holstered or not carried, the row is never taken, whether it enters a leaf whose action fires the attack, strikes the attack from its stance's rest, or is a `"*"` row: no turn held, no token requested, no release animation, no whiff, and the next row runs on the same decide tick. Holstered, its `attachments` are absent from the hand and its `holstered` map draws, or nothing without one; not carried, its mount is absent.
- [ ] An offense selector whose first passing row fires an attack on a weapon not wielded passes over that row as a failed guard, and its next passing row fires a wielded weapon's attack on the same tick; with no wielded row passing, the activity fires nothing and requests no turn.
- [ ] A contact attack fires under every set, including an empty-weapon set.
- [ ] On an archetype without `equipment`, an attack whose weapon does not resolve, or does not fire projectiles in the attack's mode, is unavailable: its rows are skipped, with no turn, no whiff and the next row run on the same decide tick, while a projectile attack beside it still fires, the same weapon's fireable attack in another mode included.
- [ ] `carries(weapon)` reads true only while that weapon is carried, and `wields(weapon)` only while it is wielded and fully raised, or carried and built into the rig. Either naming a weapon no set lists rejects load.
- [ ] On an archetype without `equipment`, `carries(weapon)` reads true for every weapon an attack names, and naming a weapon no attack names rejects load.
- [ ] An NPC in its `shoot` activity when an equip drops the rifle leaves `shoot` on the next decide, through its first enabled row, else the graph's initial activity, and its attack turn frees, whether a mark, a hold or a release held it (pin E-1). Under an equip that keeps the rifle, it continues in `shoot` with its turn.

**Wielding and switching**
- [ ] A set carrying two weapons wields its `wield` at spawn, else its first listed weapon not built into the rig; only that weapon's attacks fire, its `attachments` draw in hand, and the other weapon draws its `holstered` map, or nothing without one. A set's `wield` naming a weapon it does not list rejects load.
- [ ] A brute carrying a built-in `arm_cannon` and a rifle in hand fires both, one execution at a time: the cannon fires while the rifle is wielded, while it is holstered and during a switch. On the brute, `wields(armCannon)` reads true while the cannon is carried, a `wield` naming it starts nothing, and a set whose `wield` names it wields the rig's first listed weapon that is not built in; the same set and graph on an archetype that holds the cannon in hand wield and holster it like any other weapon, and both archetypes load.
- [ ] A set carrying only the arm cannon wields none on the brute: its cannon fires, its record's wielded name is empty, and a connected client draws nothing in hand. The same set on an archetype that holds the cannon in hand wields it.
- [ ] An NPC with one wieldable weapon wields it at spawn and after every equip; a `wield` or `npcs(...).wield` naming it starts nothing and its attacks never skip for a switch.
- [ ] Two weapons of one set whose `attachments` put different models on `hand_r` load, and only the wielded one draws there.
- [ ] A weapon whose mount entry names only `holstered` loads in both runtimes. Wielded, it draws nothing in hand and its shots leave from the eye; holstered, its `holstered` map draws.
- [ ] An archetype without `equipment` whose attacks name two weapons not built into its rig rejects load in both runtimes, naming the archetype and both weapons; with one, or with one plus a built-in weapon, it loads and wields the one, as under `E10--npc-weapon-mounts`.
- [ ] Entering a `wield` activity starts one switch, with each weapon's `lowerMs` and `raiseMs` distinct: the outgoing weapon lowers for its own `lowerMs`, the hand swaps (wielded weapon and mounts change on that tick), and the incoming weapon raises for its own `raiseMs`. `wields` turns true on the tick the raise ends, never before. With the activity's clip carrying a `swap` event, or the event `at` names, the hand swaps on the tick the clip reaches it instead, whether that comes before or after `lowerMs`, and the raise runs from there (pin E-16).
- [ ] A switch whose `lowerMs` and `raiseMs` are 0 swaps the hand on the tick it starts. `wields` turns true, and the incoming weapon's attack fires, from the next tick, never on the start tick. Across `lowerMs` and `raiseMs` of 0, one tick and several ticks, the swap tick and the ready tick match a player's switch with the same durations (pin E-18).
- [ ] A dormant NPC that a wield step switches swaps its hand, and shows the swap on a connected client, on the same tick as a full-rate NPC given the same step, and its incoming weapon fires on its first run after the raise ends (pin E-19).
- [ ] From switch start to raise end, every row to a wieldable weapon's attack is skipped as an unavailable one: no turn, no token, no whiff. A contact attack and a built-in weapon's attack fire during the switch. A switch requests no turn and holds none, so a squad member switching never blocks another's turn.
- [ ] A switch started while the outgoing weapon's burst is in flight cancels it, fires no shot from it on the start tick or after, and leaves an activity on its attack on the next decide with its turn freed (pin E-16).
- [ ] A `wield` naming the wielded weapon with no switch running starts nothing. `npcs(...).wield(weapon)` switches each subject carrying the weapon, with timing alone; a subject not carrying it warns and is skipped while the others switch, and a subject whose death has settled is skipped without a warning. A graph `wield` naming a weapon no set lists rejects load. On an archetype without `equipment`, a graph `wield` naming any weapon rejects load. A `wield` in an offense-selector row, or in an activity whose action is dropped, rejects load; as an activity's own action it loads. At runtime, a graph `wield` naming a weapon the NPC does not carry starts nothing.
- [ ] One reaction that equips a squad with a set and then wields a weapon only that set carries switches every subject to it, starting at the next tick's start, with no warning; a wield then an equip ends as the equip alone would. When a step and the graph name different weapons on one tick, the step's weapon reaches the hand (pin E-21).
- [ ] A `wield` activity left before its clip reaches `swap`, by a flinch, a knockback or a `"*"` row, still swaps the hand when the lower's timer expires and raises the new weapon; the NPC is never left lowered. An NPC in a `wield` activity whose weapon an equip drops leaves it on the next decide (pin E-22).
- [ ] A down NPC mid-switch keeps its wielded weapon, and the switch runs on while it is down: the hand swaps when the lower's timer expires, and the swap and ready ticks match the same switch run uninterrupted on its timers. Its weapons keep their ammo, heat and recovery across the down and the revive. The same holds for a held NPC while held and after release (pin E-23).
- [ ] A wield step whose subject is killed later on the reaction's tick is skipped without a warning. One whose subject despawns first, or that a same-map restart or level unload overtakes, switches nothing and warns nothing. One that reaches a down or held NPC starts its switch, which runs on. One queued after an equip that drops the weapon warns and skips that subject (pin E-25).
- [ ] A `wield` activity whose clip places `swap` after `lowerMs`, left by a flinch after `lowerMs` has passed but before the clip reaches `swap`, swaps the hand on the tick it is left and raises the new weapon from there. The same NPC downed, or picked up, while waiting swaps on the tick it goes down or is picked up (pin E-26).
- [ ] An NPC with life states killed into a corpse state mid-lower keeps the outgoing weapon in hand, and one killed mid-raise keeps the incoming one; no switch runs on the corpse, and its mounts stay as they were, on the host and on a connected client. Raised by `setLifeState`, it carries and wields the same weapons and wears the same gear, with fresh ammo, heat and recovery, and no switch resumes (pin E-27).
- [ ] A row into `drawRifle` is skipped, and the next row runs on the same decide, when the rifle is not carried, is wielded with no switch running, is the weapon being lowered mid-switch, or is built into the rig.
- [ ] On an NPC carrying the rifle, the plasma rifle and a third weapon, and wielding the plasma rifle, `drawRifle` is left on the next decide, through its first enabled row, else the graph's initial activity, with the rifle still carried, in each case: it was entered on the tick a wield step started a switch to the third weapon; a wield step mid-lower retargets its switch to the third weapon; an equip to a set carrying all three cancels its switch before the swap. The NPC never holds in `drawRifle` with a target in view (pin E-28).
- [ ] A held NPC wielding the plasma rifle, its rifle holstered and its visor worn, mounts the same list when dropped, on the host and on a connected client: the plasma rifle in hand, the rifle on its back, the visor on its head, and never both guns in hand (pin E-29).
- [ ] Under a set carrying the rifle and the plasma rifle, whatever its `wield`, a rest whose ways out are a row to a `drawRifle` activity and a rifle attack loads: the row is its way out while the plasma rifle is wielded, and the attack while the rifle is. The same rest without the rifle attack rejects load, naming the rifle as the weapon wielded when it sticks. Under a set that does not carry the rifle, a rest whose only way out is the row to `drawRifle` rejects load.
- [ ] A second `wield` mid-lower or mid-raise, naming a third weapon, the weapon being lowered or the one being raised, ends in the hand and on the tick a player's switch request in the same machine state ends in, with the same durations. No wieldable weapon's attack fires until the last raise ends (pin E-20).
- [ ] Holstered weapons keep their state across switches: a plasma rifle whose cell drained, holstered and wielded again a second later, comes back refilled by its passive update; a rocket launcher that fired two of its four rounds comes back with two; and a weapon's recovery owed at the switch, longer than the switch away and back, is still owed when it returns.
- [ ] An equip to a set that carries the wielded weapon keeps it in hand with no switch. An equip to one that does not wields the set's `wield` on the tick it applies, with no lower or raise, and cancels a switch in progress. Mid-lower, the outgoing weapon stays in hand when the set carries it; mid-raise, the incoming one does. The weapon left in hand is available on that tick's decide and fires once any recovery it owes ends, the deploy clamp's included, and a weapon the switch left holstered starts a full switch on a later `wield` (pin E-17).
- [ ] A connected client draws each NPC's wielded weapon in hand and the rest holstered, and redraws the swap on the first snapshot stamped at or after the swap tick, at materialize, after a switch and after an equip. Every snapshot stamped from switch start to the tick before the swap carries the outgoing weapon as wielded.
- [ ] Hot reload keeps the wielded weapon while it stays carried. A switch in progress keeps its running lower's or raise's captured timer, as a player's does; a lower or raise that starts after the commit runs the reloaded `lowerMs` or `raiseMs`.

**Graph checks**
- [ ] Under a set carrying two weapons, a reached rest whose only way out is an attack on one of them rejects load, naming the archetype, the set, the rest and the weapon wielded when it sticks; the same rest with a row to a `wield` activity loads. An initial descent whose attack needs one of them wielded rejects load the same way. A rest whose only way out, or an initial descent whose attack, is a built-in weapon's loads under every wielded weapon, and the built-in weapon is never itself a wielded permutation.
- [ ] A set under which a reached rest has no way out rejects load, naming the archetype, the set and the rest. The same graph with that set removed loads.
- [ ] A set that leaves the attack of the graph's initial descent unavailable, at the root or at a nested initial, rejects load, naming the archetype, the set and the activity. The same graph with that set carrying the weapon loads.
- [ ] A set that carries a weapon whose unfireable attack is a reached rest's only way out rejects load; the same set with a fireable attack there loads, and so does a set carrying the weapon where the unfireable attack is not the only way out. Fireability is judged per attack: a hitscan weapon's attack in a mode that sets no projectile, as the only way out, rejects even beside the same weapon's projectile-mode attack, and that projectile-mode attack there loads.
- [ ] On an archetype without `equipment`, a reached rest whose only way out is an unfireable attack, or an initial descent that ends in one, rejects load, naming the archetype and the rest or activity, even when another attack on the same weapon fires. The same graph with a fireable attack there loads.
- [ ] A hot reload that would leave a reached rest with no way out or the initial descent unavailable, under any set or without `equipment`, is rejected, and the running descriptors stay in force, a reload whose only edit is to a weapon included: a resolution turned hitscan, or a mode's projectile removed, under the rest's only way out.

**Selection**
- [ ] With no key, the same seed gives every placement and spawned copy the same set across two loads, and spawn order does not change it.
- [ ] Over 1,000 drawn copies at weights 3:1:0, the first set's share is within ±5% of 75%, and the weight-0 set is never drawn. A single drawable set always yields that set.
- [ ] A placement key equal to a set's TypeScript binding name, or to its Luau explicit name, equips that set.
- [ ] A key naming a weight-0 set equips it. A spawner key naming a set gives every copy that set. An unknown name on a placement warns, naming the entity, the archetype and the name, then draws.
- [ ] A spawner whose `equipment` key names an unknown set warns once per level load, not once per copy, naming the spawner, the archetype and the name, and every copy draws.
- [ ] An `equipment` key on a placement or spawner whose archetype declares no `equipment` warns once, naming the entity, the archetype and the name, and the instance carries every attack weapon.
- [ ] After a same-map restart, every placement and spawned copy carries its keyed or drawn set again and wields that set's `wield` with no switch in progress, whatever an `equip`, a `wield` or a switch under way gave it before (pin E-6).

**Runtime equip**
- [ ] An equip during a dropped weapon's burst cancels it, and no further shot from that weapon fires; its mount leaves on the tick the equip applies.
- [ ] After an equip, a newly carried weapon's shots launch from its own mount's muzzle.
- [ ] A weapon kept across the equip keeps its ammo or heat, and a burst in flight on it fires its remaining shots (pin E-7). A layer whose capacity the equip changes arrives full at the new capacity; one with an unchanged capacity keeps its value.
- [ ] An equip that keeps the modal rifle while a `rifleBurst` burst is in flight, and whose next decide enters `snipe`, fires the burst's remaining shots in `rifleBurst`, then fires `longShot` in `rifleLong` once the burst and its recovery end. Under the same equip, the kept rifle stays in hand: a row to a newly carried weapon's attack is skipped, and the burst fires its remaining shots (pin E-7).
- [ ] An NPC that entered `snipe` while `shoot`'s `rifleBurst` burst is still in flight, its `longShot` request waiting on that burst, fires no further shot from the rifle once an equip drops it: the burst cancels, `longShot` never starts, the NPC leaves `snipe` on the next decide, and neither attack holds a turn (pin E-14).
- [ ] Equipping a set that matches what is carried and worn changes no weapon state or layer value, and a burst in flight keeps firing.
- [ ] An activity whose offense selector lists a dropped weapon's attack beside a wielded one stays active across the equip and fires the wielded attack. Only an activity whose own action, mark, hold or release names the dropped weapon's attack reads as left.
- [ ] An NPC without life states, alive when a reaction equips it and killed later on that tick, is skipped without a warning when the equip applies. A queued equip whose subject despawns first, or that a same-map restart or level unload overtakes, applies to nothing and warns nothing (pin E-8).
- [ ] An NPC whose AI tier skips ticks, equipped while it holds the dropped weapon's attack turn, fires nothing from that weapon while skipped and frees the turn on its next decide (pin E-9).
- [ ] A reaction that spawns copies and then equips their tag leaves each copy on its spawn set for the spawn tick, any snapshot stamped with the spawn tick included, and on the equipped set from the next tick's start (pin E-10).
- [ ] One `equip` on a squad of two archetypes on different rigs gives each its own mount for the same weapon and its own model for the same gear item, and gear the new set lacks comes off. A subject lacking the set warns and is skipped while the others switch.
- [ ] Two equips on one tick both apply at the next tick's start, in reaction order, and leave the later one's weapons carried and its gear worn; a weapon or layer the first equip dropped or changed and the second restores arrives fresh or full, as two equips on separate ticks leave it (pin E-5).
- [ ] An `equip` whose subjects include an NPC whose death has settled, at zero health without life states or in a body life state, skips it without a warning, leaving its mounts, layers and weapon state as they were, and the other subjects switch. A down NPC at zero health among them is equipped and, once revived, fires and mounts the new set; so is a held NPC once released (pin E-3).
- [ ] A hit on the tick a reaction equips the NPC drains the whole pre-equip stack. Every hit from the next tick on, a mover crush hit included, drains the whole post-equip stack, never a mix, the same under every frame split (pin E-2).
- [ ] An equip to a set whose weapon and gear models no NPC showed at level load draws them on the tick the equip applies, on the host and on a connected client, with no missing-model warning.

**Reload and load rules**
- [ ] Hot reload leaves carried weapons, worn gear, mounts and layer stacks as worn. A weapon descriptor edit reaches a carried weapon. A set edit reaches the next spawn and the next equip, not live instances; a mount model edit, gear's included, applies at the next level load. A base-descriptor reload that edits a layer's recharge reaches equipped instances; their capacity overrides stay applied, and each layer keeps its value: armor at 30 of a set's 40, over a base capacity of 0, reads 30 of 40 after the reload.
- [ ] A hot reload that removes `equipment` from an archetype makes each live instance carry every attack weapon at once, its gear off and its layers back at the archetype's base capacities, values clamped to them: armor at 30 of a set's 40, over a base capacity of 0, reads 0 of 0. One that adds `equipment` equips each live placement by its own `equipment` key and each live spawned copy by its spawner's key, else by draw.
- [ ] Each rejecting rule in Decisions › Load rules rejects in both runtimes and names what its rule names: empty list, duplicate set, bad weight, all-zero weights, an unknown entry key (an `attachments` key on an equipment entry among them), override of an undeclared layer, override of an expression-capacity layer, bad override capacity, a gear mount entry naming `muzzleSocket`, a gear name equal to a weapon's canonical name, a set listing one weapon or gear item twice, a set overriding one layer twice, a set key other than `weapons`, `wield`, `gear` and `layers`, and a mount entry naming `holstered` beside `muzzleSocket`. The per-set socket, set `wield`, graph `wield`, guard-read and one-weapon rejections, proved in their own rows, also reject in both runtimes. `equipment` without `behavior` warns and loads.
- [ ] A hot reload that removes `equipment`, or the descriptor of a switch's target, while an NPC is mid-switch cancels the switch: the NPC wields what the new rule gives it, with no lower or raise left running, and no shot of the removed weapon fires (pin E-24).
- [ ] An equip queued before a hot reload that edits, adds or removes sets applies at the next tick's start with the reloaded set of that name, never another set: a subject whose archetype no longer lists the set warns and is skipped (pin E-13).
- [ ] The shipped FGD declares an `equipment` key on the enemy base and on `entity_spawner`.
- [ ] A set carrying a weapon with an unfireable attack, a hitscan weapon's attack in its hitscan default or in a mode that sets no projectile, loads in both runtimes and warns once per archetype, set and attack that AI cannot fire it. An NPC carrying it never fires that attack: rows to it are skipped as an uncarried weapon's are, and the NPC fires its other available attacks. The same weapon's attack in a projectile mode loads without the warning and fires on that NPC. On an archetype without `equipment`, the same attack logs no load warning and warns once at runtime, as today.
- [ ] A set whose weapons' `holstered` maps put different models on one socket, on an archetype listing it, rejects load, naming the set, the archetype and the socket. The same set loads on an archetype whose `holstered` maps for those weapons use different sockets or name the same model on the shared socket, and whatever models their `attachments` put in one hand. Two weapons in different sets whose `holstered` maps put different models on one socket load.
- [ ] A gear mount naming a socket the rig lacks warns once per archetype, gear item and socket, and draws nothing there; the entry's other sockets mount.
- [ ] On an archetype with `equipment`, a mount entry for a weapon or gear item no set lists warns once at load, naming the archetype and the item, mounts nothing, and the archetype loads. The same entry on an archetype without `equipment` logs nothing.
- [ ] On an archetype with `mesh.mounts`, a set weapon or gear item without an entry warns once at load, naming the archetype and the item, and mounts nothing; the weapon's shots launch from the eye. A later spawn or equip carrying it does not warn again. An archetype without a table carries the same set silently.
- [ ] A set's `weapons` and `wield`, `carries`, `wields`, the `wield` action and `npcs(...).wield` each accept a weapon handle and reject a string, in both runtimes.
- [ ] A hot reload that removes a carried weapon's descriptor, leaving every reached rest a way out, leaves its attacks unavailable as an uncarried weapon's are: rows to them are skipped and the NPC fires its other available attacks. Where one of them is a rest's only way out, the reload is rejected under the graph checks.
- [ ] A hot reload after which a carried weapon's attack no longer fires projectiles in its mode, its weapon turned hitscan or a hitscan weapon's mode stripped of its projectile, while an NPC is in that attack's activity, cancels any burst on the weapon, fires no shot of that attack after the commit, and leaves the activity on the next decide with its turn freed; the weapon stays carried and mounted, and its other attacks that still fire projectiles stay available. A reload removing a mode an attack names is rejected (pin E-15).

**Replication**
- [ ] A connected client mounts each equipment-bearing NPC from the host's wielded weapon, carried weapon and worn gear lists through its own descriptors, at materialize and again after an equip; the first snapshot stamped at or after the tick the equip applies carries the new lists, and a client that joins, or an NPC that re-enters a client's relevance, after the equip mounts the new lists (pin E-4). Empty lists mount no weapon and no gear. An NPC without equipment mounts as under `E10--npc-weapon-mounts`.
- [ ] An equip that applies on a tick no snapshot is stamped with, off the snapshot cadence or inside a frame that runs several ticks, reaches a connected client on the next snapshot it receives, and so does one whose first carrying snapshot is lost. No snapshot stamped before the apply tick carries the new lists (pin E-11).
- [ ] After a host hot reload that removes `equipment` from an archetype, a connected client redraws each live NPC of it as an NPC without equipment, its gear gone; after one that adds it, the client draws each NPC's new lists.
- [ ] Two archetypes on different rigs carrying the same weapon and wearing the same gear each show their own rig's models on a connected client.
- [ ] A listed weapon or gear item the client's table lacks mounts nothing, under `E10--npc-weapon-mounts`'s missing-entry rule; a mount model the client has not loaded is skipped with one warning.
- [ ] A pawn or projectile record carrying the field is rejected. A record whose presence flag is false and that carries a wielded name, weapons or gear is rejected, and so is one with an out-of-order or duplicated name in either list, or with a wielded name its carried list lacks.

**Surface**
- [ ] The Scripting surface example runs as a `content/dev` fixture in both runtimes and lowers to the same IR.

**Capacity**
- [ ] Measure and report AI tick cost and snapshot bytes on a 256-enemy in-test registry fixture: half the enemies on a two-weapon set whose `wield` step re-fires every 2 s, half on a one-weapon set. Report AI tick ns per tick (median of N runs, N reported) and snapshot bytes per NPC record, against the same fixture with `equipment` removed as the baseline, under `context/lib/testing_guide.md` §Resource bounds. This row does not gate.
### Manual
- [ ] On a dev map, two placements of one class visibly carry different guns seated in the hand, one wearing its set's gear, and a trigger reaction swaps one's gun in hand.
- [ ] A grunt carrying both guns draws the rifle: its `draw_rifle` clip plays, the plasma rifle leaves the hand at the clip's `swap` and the rifle slings off its back into the hand, with no frame showing both or neither in hand.
- [ ] Two-client co-op at 150 ms RTT (`POSTRETRO_NET_LAG`): the client sees each NPC's host-carried weapon, its wielded weapon and worn gear, before and after an equip and a switch.

## Path
- Seams (symbols as read at 1f9cf67f):
  - Attacks: `AttackParams.weapon` and `.mode` → `resolve_projectile_attacks` (`brain_programs/projectile_attacks.rs`), per entity in `BrainEntityPrograms` and per attack in its mode (`ResolvedProjectileAttack.mode`); it already drops an unfireable attack with a warn-once. Filter it by carried weapons. No load check exists; the set warning at load is new. The row skip must read that availability on every archetype, not only under `equipment`, since a disabled attack today still takes a turn and whiffs.
  - Row skip: `RowSelection::skips` / `first_enabled_target` (`graph_eval.rs`), with `TurnGate` beside it; it sees only the direct target (`research.md` §Today's binding). Offense-selector rows choose in `selector_action` (`graph_eval.rs`); an unavailable attack's row fails there as a false `when` does, before `record_row`.
  - Cancellation: `arbitrate_attack_turns` cancels an execution whose turn ended, any execution on a reseat, and one whose attack has left the graph (`attack_index`) or whose enemy holds no turn for it. None of these sees weapon resolution, so a dropped weapon's running attack needs its own cancel. A weapon that stops resolving is dropped in `AiWeaponControllers::sync` (`retain`, clearing `active`). `sync`'s early exit keys on graph `Arc::ptr_eq` and `descriptor_generation`; it must also key on carried equipment, or an `equip` never re-syncs.
  - Weapon state: `AiWeaponControllers::sync` derives it from resolved attacks today; it derives from carried weapons after this brief.
  - Graph checks: run the per-set, per-wielded-weapon stuck-rest and initial-descent checks in a post-read pass over typed descriptors, beside `validate_across_components`, and share one fireability function with `resolve_projectile_attacks` so load and runtime agree. `expand_level` (`behavior_lowering/expand.rs`) keeps only its structural rest check and records each rest's ways out (rows, `"*"`, ancestor exits) for that pass to judge. `lower_behavior` runs per entity read and sees only inlined attack handles, so judging fireability there would copy the runtime rule from raw JSON.
  - Spawn: `attach_descriptor_components` (composition, placement key read from `MapEntity.key_values`, as `always_active` and `enabled_on_spawn` are). A placement warning can name its entity by `MapEntity::diagnostic_origin()`; the trap precedent names the `EntityId`.
  - Spawner: the per-copy loop in `spawn_resolved_spawners`. Its synthetic `MapEntity` carries only `enabled_on_spawn` in its KVP bag; read the spawner's own key with `registry.get_map_kvp(spawner_id, "equipment")`, beside the existing key reads in `entity_spawner.rs`. Spawner archetypes resolve at install (`crates/postretro/src/startup/lifecycle_spawners.rs`). `next_spawn_count` is claimed after `attach_descriptor_components`, and only when a Brain exists, so a draw before attach needs the claim moved ahead of it.
  - FGD: `entity_spawner` takes its own `equipment` key (`research.md` §Spawn and composition).
  - Draw seed: `behavior_draw_seed` / `behavior_draw_unit`, counter 0, no stored counter; salts and the `counters` growth in `research.md` §Spawn and composition.
  - Layers: `DefenseLayersComponent::from_descriptor` / `refreshed`, called from `plan_defense_layers_refresh` (`refresh_plan.rs`). `refreshed` clamps a literal-capacity layer's `value` to its `capacity` before any reapply, so the overrides reapply before that clamp or the old value is carried across it. No per-instance override storage exists. Expression capacities re-evaluate every tick (`evaluate_at_tick_start`, through `DefenseParameterSource`) and would overwrite an override. Base expression parameters (`DefenseParameters`) stay keyed by canonical name.
  - Attachments: `descriptor_mesh_component` composes an NPC's mounts through `npc_mounts::compose_attachments` over `behavior.attack_weapons()`, a list fixed per archetype; here the list is per instance, spans weapons and gear, and changes live, on host and client. Rebind via `resolve_mesh_entity_bindings_for_entities`; `update_weapon_mount_attachments` is the live-update precedent, and no client path updates an NPC's attachments after materialize. Model upload: `weapon_presentation_models` already sweeps every table model, so gear entries need no new sweep. Dropping a held NPC rebuilds its mesh with `descriptor_mesh_component(descriptor, None)` (`crates/sim/src/sim/touch.rs`), composing from the archetype's attack weapons; it must compose from carried state (pin E-29).
  - Gear entries: the mount entry, its validation and its SDK lowering (`MountDescriptor`, `validate_mounts`, `lowerMountReferences`) gain gear items. Both SDK lowerings throw today unless `item` has a weapon block; resolving an `item` must tell a weapon from a gear name. An entry takes exactly one of `attachments` and `muzzleSocket` today (`validate_mounts`); `holstered` joins beside `attachments` or alone.
  - One-model rule: `validate_shared_attack_sockets` (from `validate_across_components`) runs over attack weapons' entries; here it runs per set over the set's weapons' `holstered` maps, and over its gear's mounts.
  - Mount warnings: `check_weapon_mount_tables` (`crates/sim/src/scripting_systems/weapon_mounts.rs`) warns on an entry naming no weapon, which a gear entry must pass. Set weapons, set gear, unused entries and gear covering a weapon socket join it. `check_npc_mount_models` (`npc_mounts.rs`) runs the post-sweep model checks.
  - Hot reload: `defer_visual_asset_descriptor_refreshes` covers `mesh` whole, so table edits, gear's included, defer already. It does not cover `equipment`, so a reload that adds or removes the block reaches live instances through the refresh plan (`refresh_plan.rs`).
  - Equip timing: `apply_attack_pool_requests` runs after `ingest_ready_remote_hits` and `projectile_stage::advance` in `crates/sim/src/sim/tick.rs`, so an equip queued like the AttackPool step would land after that tick's hits. The equip drains at the top of the next tick instead, ahead of `impact_effects::tick_deferred_effects`, the tick's first health write; mover crush runs after AI. Snapshots go out on a 30 Hz cadence after a frame's catch-up ticks, so the change rides the first snapshot stamped at or after the apply tick (pin E-11).
  - Spawned copies and reload: a copy keeps no link to its spawner's key today (its synthetic `MapEntity` bag carries only `enabled_on_spawn`; the copy keeps a draw seed and schedule word). The executor stores the key or a link at spawn, or a reload that adds `equipment` cannot equip copies by their spawner's key.
  - Weapon handles: `lowerMountReferences` (`sdk/lib/data_script.ts`, `.luau`) is the closest lowering precedent, and E16's `defineAttack` `weapon` lowering the nearest one.
  - Set and gear names: the `defineDefenseLayer` binding-name insertion and explicit-name overloads are the precedent (`research.md` §Set names, §Gear).
  - Wire: `RawEntityRecord`, `active_weapon_archetype`, `validate_active_weapon_metadata` (`crates/net/src/wire.rs`); the class check is new, since the validator gates on movement (`research.md` §Replication).
  - Guard reads: `carries` and `wields` follow `@attackTurnFree.`'s prefix-namespaced path and its load check, not `BRAIN_INPUTS` (`research.md` §Today's binding).
  - Wielding: `ActionVerb` (`crates/foundation/src/data_descriptors/types/behavior.rs`) has one variant, `Attack`, so `Wield` sits beside it and reuses its `at` clip-event binding. The wielded name and the switch target live in carried state (Carried state and quiescence, below); the timing runs on each `AiWeapon.component.state` (`WieldableState`, `crates/entities/src/components/wieldable_state.rs`). `begin_wieldable_lower` and `finish_wieldable_lower` (`crates/sim/src/sim/weapon_stage.rs`) take only the component and are the only switch entries `sim` exports; the swap calls the latter as the lower's named ending. The rest of the switch does not reach the AI crate: `begin_raising` is `pub(super)`, and the timer advance and the expiry report are private to the sim weapon stage, whose timed-state tick is keyed on a registry entity. The AI loop ticks no `WieldableState` today: `AiWeaponControllers::begin_tick` advances only the passive update, and `advance_actor` only the activation. So the NPC switch needs component-level entries beside `begin_wieldable_lower` and `finish_wieldable_lower`, one that advances a lower or raise timer and reports expiry and one that begins a raise, plus the deploy clamp the player's switch applies to the incoming weapon's recovery (the repoint in `weapon_stage/commands/local.rs`). `Inventory.active_slot` and `switch_target` are the player counterparts. The pawn mount swap in `update_weapon_mount_attachments` is the precedent for recomposing at the swap. Built-in detection reads the archetype's mount entry, as `npc_muzzle_mount` does.
    - Parity means one request policy. The player's request check is caller code keyed on `Inventory`, not a machine row: the accept predicate and switch bookkeeping in `weapon_stage/commands/local.rs`, mirrored for client prediction in `sim/mod.rs`. Extract it (refuse, retarget, origin and target bookkeeping, repoint with the deploy clamp) into an Inventory-free function over the wielded weapon, the switch target and the request, which the local, remote and NPC paths all call. Land it first, in its own behavior-preserving commit, with the existing `o*` switch tests in `weapon_stage.rs` unchanged. Its reload-block clause never applies to an NPC, since AI never reloads, and the down and held rule answers its life-capability clause. The parity reference is the local single-player pawn, whose lower repoints when its timer expires, not `host_switch_timing.rs`.
  - Holstered recovery: `advance_actor` runs `advance_weapon_activation`, which decrements recovery, on every carried AI weapon each tick; holstered NPC weapons must freeze it (One wielded weapon), so the freeze is new code.
  - Carried state and quiescence: carried state (carried weapon names, the wielded name, the switch target, worn gear, layer-capacity overrides, the spawner-key link) is a host-only registry component on the NPC, read by replication and the equip apply. Per-weapon `WeaponComponent`s stay in `AiWeaponControllers`. `AiWeaponControllers::sync` (`crates/ai/src/weapon_controller.rs`) drops every quiescent actor, and `health::is_quiescent` (`crates/entities/src/components/health.rs`) counts depleted health and a body that is not `Living`, so a down NPC's entry goes today; `sync` must keep it. A held NPC is not quiescent, so its entry is kept already. Switch timers and the passive update run while down or held (pin E-23). A settled death drops the entry and cancels the switch (pin E-27). A tick the AI tier skips runs no `advance_actor` for that NPC, while `begin_tick` advances every carried weapon's passive update every tick, skipped or not (pin E-19).
  - Group steps: `NpcGroup` / `BoundTriggerCommand`; an equipment-set kind is new in `HandleRef`; the queued host-only steps are the precedent (`research.md` §No per-instance path today).
- Multi-weapon NPC tests: `a_held_request_for_another_weapon_leaves_the_burst_in_flight_firing`, `a_weapon_switch_decides_its_first_shot_at_the_shots_own_scaled_radius` and `two_attacks_withheld_on_one_tick_both_count_and_neither_spends` (`crates/ai/src/npc_muzzle_tests.rs`) build one archetype whose attacks name two weapons, neither built in. Migrate each to a built-in second weapon (a `muzzleSocket` entry), keeping the regression's meaning, in the commit that lands the one-wielded rule.
- Proof harnesses: parity rows live in sim, driving the shared request policy once through a pawn harness and once through the NPC's component-level entries with the same durations; or export the switch-pair fixture (`spawn_switch_pair`, `#[cfg(test)]` in `weapon_stage.rs`) under `test-support`, which `postretro-ai` already consumes. Client rows extend the host→client harness in `remote_materialize.rs`; dormant rows run it under an AI tier schedule (`tier_tests.rs`). Mixed-rig and brute rows use synthetic test descriptors and in-memory models, not dev bakes.
- Build order (advisory):
  1. Prep, behavior-preserving: split the files past ~800 lines (below); migrate the multi-weapon NPC tests; extract the player's switch-request policy (Wielding).
  2. Availability on today's archetypes: an unfireable attack is unavailable, through `RowSelection::skips` and `selector_action`, with the active-path exit; the one-weapon rule and built-in detection; the post-read graph check without `equipment`. It touches every archetype, so it lands alone.
  3. Switch spike in sim: the component-level NPC switch driven through the shared request policy, with parity tests against the local pawn at zero, one-tick and longer durations.
  4. Carried-state component, Rust set descriptors, key and draw selection, spawn wield, the gate by wielded or built-in weapon, holstered composition on the host, and the per-set, per-wielded-weapon graph checks.
  5. NPC switching in AI: the `wield` action and its row skip, the `carries` and `wields` guards, timers in `begin_tick`, the clip-event swap, the run-on while down or held and the cancel at a settled death, dormant tiers.
  6. Runtime `equip` and `wield` steps at the next tick's start; layer overrides.
  7. SDK surface in both runtimes, load rules, FGD, the example fixture (`research.md` §Example weapons).
  8. Wire and client composition, the held-drop mesh included.
  9. Hot-reload rules.
  10. Capacity measurement; docs.
- Rivals: `research.md` §Rivals weighed.
- First slice: stage 3's switch-parity spike plus stage 2's availability skip, in single player, before carried state, wire or equip work. It falsifies the riskiest assumptions: that one shared machine and request policy switch an NPC on a player's ticks without `Inventory`, and that a skipped row leaves turns, tokens and clip moments clean. The row skip for unfireable attacks on archetypes without `equipment` touches every archetype and can land first as its own commit. No weapon-handle migration remains: E16 moved `defineAttack`'s `weapon` to a handle, and set weapons and `carries` are new.
- Files past ~800 lines this extends: `data_archetype.rs`, `net_descriptor.rs`, `wire.rs`, `graph_eval.rs`, `spawner.rs`, `replication.rs`, `brain_programs.rs`, `compute.rs`. Split a cohesive block out first where this adds one, in its own behavior-preserving commit.
- Derivation and verified facts: `research.md`; mount and shot-origin facts: `done/E10--npc-weapon-mounts/research.md`.

## Open questions
- The tick on which an equip cancels a running burst relative to the fire proposal. — **delegated**
- What "a row to an unavailable attack" means when the row's target activity is compound: `RowSelection::skips` sees only the row's direct target. Recommended: the target activity and its initial-descent chain. — **delegated**
- `drafts/descriptor-instance-overrides/`: a base weapon's `mesh.mounts` entry must count as serving the variants a set lists, for the unused-entry and missing-entry warnings and the per-set one-model rule, while `carries` keys on the variant itself. Whichever of the two briefs builds second reconciles it and reports it in the plan of record. — **delegated**
