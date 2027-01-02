# Scripting

> **Read this when:** adding new primitives, wiring scripts into game logic, extending the SDK type definitions, or integrating scripting with new subsystems.
> **Key invariant:** scripts access engine state only through registered primitives. No engine data structure is directly visible to script code.
> **Related:** [Architecture Index](./index.md) · [Entity Model](./entity_model.md) · [Development Guide](./development_guide.md)

---

## 1. Design

**Scripts declare; Rust executes.** Mod-authored scripts register entity types, reactions, and parameters at load time. The VM is not live during normal gameplay — Rust reads the registrations and runs the game. There is no live-VM escape hatch: behavior that the primitive surface cannot express belongs in Rust, not in scripts.

**Engine owns the floor; scripts own the taste.** The engine owns what has one right answer: hardware-bound subsystems (renderer, collision, audio), frame order, determinism, the wire format, the primitive surface itself. It owns no game's taste. Every feel detail — movement accel, view sway, enemy aggression, difficulty pacing — lives on a spectrum; the engine bakes in no point on it. Primitives and descriptor parameters expose the *axis*; the engine seeds a default; a different taste picks a different point through data and script, never an engine change. PostRetro's own game is one valid path the SDK keeps open, not the only one.

When adding a feel detail, design to the spectrum: name its axis, expose it as a tunable or scriptable parameter, seed the default. Expose the axis, not a catalog of points along it — breadth grows with demand, not ahead of it. The spectrum is bounded by quality: every point is a valid feel, not a degenerate one. A jitter bug is not the low end of a sway range. This governs taste, not correctness: the floor above has no spectrum — owned, not exposed.

**Authoring API style.** The shape follows Vue 3's Composition API. A `define*` call returns a typed value that editors, type checkers and agents all see. An entry point reads as setup: typed inputs, room for the author's own logic, then a typed return, so only valid values reach the next consumer. `defineMod` takes `ModManifestInput` and returns `ModManifest`; `setupLevel(ctx)` returns its bundle the same way. It guides new surfaces without binding every one. Within it, an author writes intent once, in their own terms:
- **Handles over strings.** A name shared across files or archetypes is a `define*` handle named by its binding, as damage types and attack tokens are (§2). Handle names are camelCase, never ALL-CAPS; CapCase is acceptable. Strings remain where a map or content resolves the name: activity keys, animation states, sounds, map-referenced styles.
- **The dependent names its prerequisite.** An attack lists the tokens it draws; a token never lists its attacks. One prerequisite then serves many dependents.
- **References carry their obvious rules.** A reference implies the gates any author would write beside it. A list the SDK can infer from references is optional. An explicit list replaces the inferred one, so a variant reuses its parent with fewer entries.
- **No assembly steps.** Authors point at what they mean; the SDK and load-time lowering build the plumbing. A builder, a merge and a lookup for one idea is the smell.
- **Paired options read as a pair.** The second defaults to the first where that is the common case.
- **Names work in both runtimes.** No Luau keywords, such as `then`.
- **Events pass data to verbs** (owner). An event says when, a query says which things, and a verb takes both. A flag on the thing answers for one occasion; the second turns it into a list of modes and breaks the games that set it.
- **Names come from the engine, never from a map format** (owner). `build_pipeline.md` §Source-format neutrality.

**Mistakes reach the author early** (owner). Report a mistake at the first point that can see it: script evaluation, build, boot, hot reload or level load. Never leave it to surface in play or on a second machine. One run lists every case, each naming the thing and its fix. A bad start script stops boot. A bad reload is rejected, and the last good version runs on. A release engine logs a broken part and plays on without it where it can.

Two runtimes run side by side: **QuickJS** (TypeScript/JavaScript, via rquickjs) and **Luau** (via mlua). Each serves the same primitive surface. Scripts dispatch by file extension: `.ts`/`.js` → QuickJS, `.luau` → Luau. Both runtimes are always present; no runtime selection. A game is written in one of them (owner): each is fully supported alone, and a mix of the two is not. The dev mod mixes them to test both, so check a feature that spans scripts in each language alone too. The QuickJS and Luau descriptor parsers are behavioral twins — same validation, same degradation: a malformed field that warns-and-degrades on one must never abort on the other. An optional block whose loss leaves a legitimate design may drop alone: a `movement.swim` or `movement.vault` block failing validation is dropped with a warning naming the field, and the player wades or cannot vault while the rest of the descriptor loads (`movement.md` §4). Both lower authored values through one JSON bridge, which rejects non-finite numbers (`Infinity`, `-Infinity`, `NaN`) and names the path to the field. JSON cannot spell them, so degrading would emit null — indistinguishable from an unauthored optional field, and a silent default where every other bad number is a clean error.

All engine capabilities are exposed through a **primitive registry** — a shared table of registered Rust functions. Register a primitive once and it installs in every future QuickJS and Luau context. Scripts call primitives as global functions.

Scripting is **strictly single-threaded**. Both rquickjs contexts and mlua states are `!Send`/`!Sync`. The shared engine-state handle uses `Rc<RefCell<_>>` by design. Never call from background threads or integrate into parallel systems.

---

## 2. Context Model

| Context | Purpose | Lifetime |
|---------|---------|----------|
| Definition | Cross-script data declarations | Engine lifetime |
| Mod-init | One-time mod entry-point run: `start-script.ts` default-exports a `ModManifest`; `start-script.luau` returns a `ModManifest` from the chunk. That manifest carries engine-global entity-type registrations, store declarations, UI trees, UI theme data, the mod map catalog, and required mod name/id/version metadata | Engine init only — created and dropped within `run_mod_init` |
| Data | One-time data-script run: `setupLevel(ctx)` returns the level manifest carrying behavior descriptors | Level load only — created once, dropped after the data script completes |

Both are the authoring path: scripts run once at load time and register intent. The shared Definition context accumulates definitions across calls; cross-script globals are intentional. All persistent state flows through Rust primitives, not script globals.

**Data context lifecycle.** At level load, after geometry and entities are ready, the engine runs the data script in a short-lived VM of its own: primitives, prelude and sandbox as in the definition context, never shared with another level or used twice. It is built in units, so a level held beside the running one has its VM stand ready before the swap (`boot_sequence.md` §3); anywhere else it is built whole on the spot, by the same units in the same order. Nothing of the mod's files is read before the script runs, so an edit made meanwhile is seen. The script must export a `setupLevel(ctx)` function. Its return bundle carries behavior only: `{reactions, events, crossings, triggerEvents, triggerPools}`. Impact events define hit policies; crossings watch state transitions; trigger events observe trigger-volume enter/exit fires, keyed by volume in a level and by tag in the mod manifest; trigger pools declaratively select tagged trigger volumes for seeded arming. Those are level-local definitions. Per-map classification metadata does not belong here; catalog `tags`, when authored, are the authoritative classification source. Per-level entity-type registration is not supported — entity types are engine-global and arrive through the mod manifest, not `setupLevel`.

The context is dropped after the data script completes. No live reference to the data VM remains. Active reactions, impact events, crossings, trigger events, and trigger pools are per-level and clear on unload. Entity types, the map catalog, and mod-global reaction/impact-event/crossing/trigger-event/trigger-pool definitions are engine-global. Level-scope and engine-global registries can be cleared and repopulated independently.

**The map's embedded copy is what runs.** The engine runs the compiled script `prl-build` embedded at bake time and never reads the source at load. A map baked before a script edit keeps the old behavior. After an SDK break, its stale copy throws in `setupLevel`, and the level loads with none of its own behavior. When the entry script on disk is newer than the `.prl`, level load logs an error naming both. Edits confined to an imported module or the SDK go undetected.

**Compile-time light membership.** For both QuickJS and Luau map data scripts, the build evaluates `setupLevel` against the map lights and derives targets of `setLightAnimation` across returned reactions. `getMapEntities("light")` faithfully preserves runtime-present authored map-light order: `_bake_only` lights and buried lights (static lights whose origin is inside solid, which the compiler drops with a warning) are omitted, while each surviving member retains its raw `MapData::lights` source index for build-side identity. Mover, trigger and spawner queries answer identity snapshots from the light table's `mapMembers`: the members runtime places, in authored order within each kind, with build ids in a range disjoint from light indexes. `getMapGroups` answers from the table's `mapGroups` (`build_pipeline.md` §Map groups). Every other non-light kind returns `[]` and appears in the stub inventory. A group command step carries no id and never hides the id-baked light steps beside it. Runtime-only primitives are non-throwing stubs; store reads return neutral values. Static targets reserve animated baked-light membership; dynamic targets remain runtime-only. A step the runtime refuses by its target's kind, a direction channel on an area light, reserves nothing and sets no start state. Runtime appends spawned dynamic lights after the compact authored list without shifting authored indices. A baked target drives its reserved compose slot and never enters the dynamic-direct buffer. Curves remain a runtime contract and are never baked.

**Reaction composition.** `ModManifest.reactions`, `ModManifest.crossings`, and `ModManifest.triggerEvents` declare mod-global definitions. Each entry may carry `levels: string[]`, a tag selector matched against the loaded map's catalog tags. Empty or absent `levels` means every level. Non-empty `levels` match by exact, case-sensitive set intersection. At level install, active reactions, crossings, and trigger events are composed as `(matching mod-global definitions) + (setupLevel definitions)`. Composition is additive. Same-name reactions are not deduplicated; all matching entries fire, and the loader warns because the collision is usually an authoring mistake. Unnamed reactions with the same body are the exception: they collapse to one, after `levels` are matched, each time a set is composed, so a loop over map groups plays a shared sound once. A named reaction never collapses, even one built from an unnamed handle. Use disjoint `levels` scopes to separate campaign, deathmatch, or other mode-specific behavior. Crossings and trigger events use the same tiering and scope selector.

**Impact-policy composition.** `ModManifest.events` declares mod-global impact policies; `setupLevel`'s `events` adds level-local policies after them. Mod-global `levels` uses the same exact, case-sensitive map-tag selector as reactions. Empty or absent `levels` applies globally. Level-local entries apply to their declaring level. Composition is additive across distinct author-assigned ids. For one id, the base supplies the affected-entity filter. A matching override replaces the whole policy; the last registered matching override wins. Its filter narrows the base filter: a target must satisfy both the base tag and the override's additional tag. An override never broadens its base or runs alongside it.

**Impact-policy evaluation.** Each in-tick hit freezes one pre-effect snapshot. Before the freeze, the authoritative host publishes the owning local pawn's current and maximum health from the same post-damage registry borrow. Ambient `player.health` reads therefore see fire-time health, while target-specific reads use `@impact.*`. All gates and operands for that fire read the snapshot; effects then apply before the next fire, in authored order: policies in composition order, each policy's groups, each group's list, every kind of effect alike. So `playAnim` after a heal lands on a living enemy, and before it on a dead one. `healthAfter` is the unfloored subtraction result, while stored health remains floored at zero. Unset per-entity numeric state reads as zero. `playAnim` names a declared mesh animation state. `despawn`, `setHealth` and NPC `target.setLifeState` accept `afterMs`. Omission applies immediately. A present zero uses the deferred queue. `setHealth` clamps the evaluated value into the target's health range. A finite positive stored result re-arms the HP death latch and clears kill credit for eligible targets. An NPC in a corpse state keeps its latch and credit until it leaves that state. A write that would revive a settled stateless NPC warns and skips (§12, NPC life states). Zero preserves the latch and credit. Depleted NPCs and NPCs in a body state pause AI and steering. Body hit rules govern whether each shot or blast reaches them (`entity_model.md` §7c, Life states and corpses). When a brain recovers, a mesh left showing a script's clip goes to the graph's rest animation at once, and the next AI tick redraws the brain's own state (`entity_model.md` §7c, Pose ownership and stagger). `grantHealth` and `grantResource` add, and `takeResource` takes, through the same chokepoint on `@impact.source` (the damager); `grantHealth` alone also addresses `@impact.target` (Allegiance in policies). The source also carries a life-state read and effect. `source.inLifeState(name)` holds while the source pawn is in `name` and reads false, unwarned, for a non-player source. `source.setLifeState(name)` applies §12's `setLifeState` to the source pawn in-tick. The target carries `target.inLifeState(name)` and `target.setLifeState(name, { afterMs? })` for an NPC (§12, NPC life states). A name absent from the mod's name table skips that policy at bind with a warning naming the policy and the state; the mod's other policies still bind. Authored numeric literals must be finite; non-finite IR arithmetic resolves to zero before the effect runs. `update(ref, build)` lowers to `slot.set` with an explicit frozen input read, while `set(ref, value)` has no implicit read. Multiple writes to one slot in a fire are last-writer-wins, so update is not an atomic accumulator. Every impact runs its policies, script damage and status ticks included. Script damage evaluates on the host where it lands, in landing order: inside a fixed tick right after its damage applies, outside one at the next tick's start or at frame end, whichever comes first. A policy's live reads (`@state`, `player.health`) see whatever landed before it evaluates. A connected client discards script impacts unevaluated.

**Allegiance in policies.** `impact.target.grantHealth` adds health to the hit entity through the grant chokepoint, so a weapon can heal allies while it damages foes. It follows every chokepoint rule: clamp to max, a settled stateless NPC refuses revival, and named life states stay put. `impact.damageScale` is the friendly-fire row's damage scale on that hit (1 with no row); `impact.raw` stays the amount before the row. Target layer and ammo grants stay refused at bind: no consumer yet.

**Allegiance authoring.** `postretro/combat` (§7) builds the manifest's `friendlyFire` rows, `{ fromFaction, toFaction, damage, knockback?, dispatch?, shots? }`, one per directed pair, and `friendlyFireDefaults: { sameFaction?, crossFaction? }`, written with a row's keys. One parser reads both runtimes' rows and `setFriendlyFire`'s `{ from, to, ...row }` step args alike (`scripting-core/src/data_descriptors/allegiance.rs`), so a `dispatch` list holds damage-type handles that lower as `{ kind, name }` and resolve by name. Every faction-name argument accepts the two reserved names. `shots` is the per-pair pass-through the host, client prediction and hit validation all read (`networking.md` §Combat authority, Bodies a friendly-fire row passes). Row semantics: `entity_model.md` §Components (Allegiance).

**Trigger-pool composition.** `ModManifest.triggerPools` and `setupLevel`'s `triggerPools` use `{tag, arm XOR armPercentage, levels?}`. Drains warn and skip malformed entries and later duplicate tags. Each runtime accepts at most 4,096 array slots (JS `0..4095`, Luau `1..4096`); holes within that range are valid, while an oversized array warns and the whole field is ignored. For mod-global pools, empty/absent `levels` matches every level and non-empty values use exact, case-sensitive catalog-tag intersection. The active order is matching globals first, then level-local pools; a local pool with the same tag replaces the matching global. Level-local `levels` is retained for parity but does not filter the declaring level. One host-only arming pass runs at level install before `levelLoad`; its selection is neither script-observable nor wire behavior. Staged mod reload replaces global definitions and immediately recomposes active definitions without re-rolling the live level. The next install performs the new roll. Decided, not yet built: a remembered map keeps its roll, and a reset of any trigger in a pool rolls that pool alone again (`entity_model.md` §7f).

**Mod-init context lifecycle.** Engine init runs `start-script.{ts,luau}` at the selected mod root (`content/<name>` for `--mod <name>`, the loaded map's derived content root, or the default dev root). TypeScript authors write `export default defineMod({...})`; `scripts-build` lowers that default export to the engine-reserved script-mode slot `globalThis.__postretroModManifest` before stripping module declarations. Luau authors `return defineMod({...})` from `start-script.luau`. `defineMod` is a pure SDK helper whose parameter is the generated `ModManifestInput` type and whose output is `ModManifest`. Importing a module that defines manifest data performs no FFI; only the default export / chunk return crosses into Rust. Entity-type registrations arrive as `entities: EntityTypeDescriptor[]` on the manifest; the engine drains them into the engine-global type registry after manifest validation. Store declarations, UI trees, passive presentation templates, theme data, map catalog entries, and frontend declarations arrive as manifest data, not import-time side effects, and commit only after script evaluation and manifest validation succeeds. UI trees and presentation templates use the same per-runtime widget bridge. Template validation then narrows the vocabulary to passive widgets and permits producer-stamped facts; ordinary UI trees reject fact sources. Rust clones and retains valid descriptors before the VM drops. A failed attempt changes neither registry. Repeated init after platform resume accepts identical store schemas without resetting values. They survive level loads. Each descriptor declares an optional `canonicalName`; the second dispatch sweep (see `build_pipeline.md §Built-in Classname Routing`) matches map placements only when that value belongs to a descriptor with a placeable component. Absence, or a descriptor with no placeable component, means the archetype is not directly placeable from a map source. Weapon-only descriptors still use `canonicalName` as equip targets for player/default weapon selection. The engine errors at init if: both `.js` and `.lua[u]` start-scripts exist; in release builds, neither exists; the TypeScript default manifest export is missing or not an object; the Luau chunk returns no manifest or a non-table value; manifest initialization throws; or the manifest is missing required `name`, `id`, or `version`. In debug builds, an absent start-script commits an empty mod snapshot without creating a mod-init context. Retained live slots stay intact and current declaration membership clears; a valid full ledger snapshot remains available for changed-key protection (or is `None` when absent). Domain scripts (actors, weapons, UI builders, map catalogs, etc.) are pulled in by the start-script via `import` (TS) or `require` (Luau) — there is no auto-scan.

Presentation template ids below `postretro.builtin.` are engine-owned. QuickJS and
Luau manifest validation reject author templates in that namespace before commit.

**Mod identity.** Every manifest requires `name`, `id`, and `version`. The id gates multiplayer admission. The version is display-only and never compared. The first committed id and version remain active across staged reloads.

**Fluid declarations.** `ModManifest.fluids` declares the mod's fluids with `defineFluid`, a pure SDK identity helper: `name`, `viscosity` (drag while swimming, 1/s, ≥ 0), `viewTint` (rgb plus strength, each in [0, 1]), `muffle` and `surfaceOpacity` (each in [0, 1]), optional `enterSound` and `exitSound` keys, and the optional reflectivity, fog and wave fields below. A map's `fluid_volume` names a fluid; declaration order assigns its index. Policy is warn-and-drop: a malformed or out-of-range entry, or a later duplicate name, is dropped with a warning naming `fluids[i].<field>`, the first declaration of a name stands, and the rest of the manifest commits. The array holds at most 4,096 slots, holes included; past that the whole field warns once and is ignored. Both runtimes judge each entry through one shared parser. Fluids commit with the manifest and replace on staged reload; a reload that changes the fluid table re-resolves the level's volumes. Fluid declarations stay out of the mod compatibility digest: a client never resolves level fluids against its own registry (`networking.md` §What gates, and what replicates instead), so a differing declaration cannot desync prediction. Every field but `name` and `viscosity` is presentation: it resolves locally by name, stays out of the replicated movement tuning, and never feeds surface drift. An optional `status` (Status declarations, below) is the exception: host-only gameplay data that also stays out of the replicated movement tuning.

**Fluid reflectivity, fog and wave fields.** Six optional presentation fields declare how strongly the surface reflects, depth fog seen from outside the fluid, and a slow surface wave (`rendering_pipeline.md` §7.3a). Texels count the face's texture texels at its texture scale. TS writes pairs as arrays, Luau as positional tables.

| Field | Meaning | Omitted | Valid |
|---|---|---|---|
| `surfaceReflectivity` | Scales the surface's Fresnel base reflectance (0.02 × value): 0 none, 1 water, 50 a mirror at every angle | 1 | Finite, in [0, 50] |
| `fogDistance` | Metres of view path into the fluid that hide 95% of what lies beyond | Clear: draws as without fog | Finite, > 0 |
| `fogColor` | Murk rgb, in `viewTint`'s space | `viewTint`'s rgb | Three finite values in [0, 1] |
| `wavePeriod` | Seconds per cycle of an average-length crest | No wave | Finite, ≥ 6 |
| `waveAmplitude` | Peak sideways shift, texels; 0 means no wave | 8 | Finite, in [0, 16] |
| `waveLength` | Crest to crest, texels: L (meaning [L, L]) or [min, max] | [max(48, 8A), max(80, 8A)] for amplitude A | Finite; 0 < min ≤ max ≤ 128; min ≥ 8 × amplitude |

Validation follows the fluid policy above: a rule broken drops that fluid with a warning naming the field. Wave rules apply whether or not a period is set. The amplitude range is checked before the length rules, and the 8× rule binds a defaulted amplitude as it does a written one. A defaulted length always passes, so a warning never names a length the author did not write.

**Ghost style declarations.** `ModManifest.ghostStyles` declares named ghost presentation with `defineGhostStyle`, a pure identity helper: `name`, `tint`, `opacity`, `saturation`, and whether sound and impact sound carry (`entity_model.md` §7d). A map's `ghost_link` names a style. Validation, local resolution by name, staged reload and the digest stance all follow fluids. The name is an explicit field, not binding-name sugar, because map files reference it as a string. A link naming no style uses the engine floor style: neutral and legible, carrying no sound. An undeclared name uses it too and warns once at install. Which archetypes can ghost is a descriptor attribute, `ghost`, defaulting to false; a malformed value rejects mod init like any descriptor field.

**Attack token declarations.** `defineAttackToken` follows the binding-name rule below and, like a damage type carrying its matrix, carries data: its object is the token's default budget, `{ limit, refreshMs }`. A token reference elsewhere is the handle, or `token.with({ ... })` with the fields its position allows: `limit` and `refreshMs` in a profile override, `cost` in an attack's draw. A reference crosses as `{ kind, name }`; the budget rides the declaration `defineMod` resolves. The SDK declares and registers `defaultToken`, which a mod never lists. Contract: `entity_model.md` §7c, Attack budget.

**Attack and stance declarations (decided, not yet built).** `defineAttack` and `defineStance` follow the binding-name rule below. Their handles carry their declarations. `scripting-core` lowering resolves them once per mod load, for `defineEntity` and bare `defineMod` entities alike. A stance is a pose an enemy rests in. An attack names its `beginningStance` and an optional `endingStance`, which defaults to the beginning. It owns its `release` and `recover`. A release fires at a clip event, `at`, which defaults to `hit` when its clip carries one; `at: false` fires on entry (`entity_model.md` §7c, Clip-timed attacks). It lasts until its moment resolves, or with none until its clip plays through, and an authored `ms` only holds it longer. A moment not reached within one pass of its clip resolves as a whiff. An impact flinch cancels the hit, plays through, and returns the enemy to its ending stance. A row to an attack waits out the attack's cooldown before it requests, so a tell never whiffs on its own cooldown. An omitted `recover` holds the release's state until its clip plays through, capped by a default duration; an authored one lasts its `ms`, or without `ms` leaves the same way, on its own state's clip. A row's `to` takes a `Stance` or an `Attack`. A row to an attack is legal only from its beginning stance's rest, and queues for its turn (`entity_model.md` §7c). A behavior's attacks are inferred from its references; an explicit `attacks` list is exhaustive. A row's `when` is optional; omitted, the row is always enabled. Lowering rejects any authored lowering-only field (`entity_model.md` §7c, Stances and attacks). It warns when a stance's hold can start below the co-op floor: the remote interpolation ceiling plus a reaction budget.

**Strike declarations.** `defineStrike` follows the binding-name rule below. A melee action's `steps` and an attack's `strike` take the handle; a name string fails load. The name is a label for diagnostics, not a registry key, so names may repeat and one handle may serve many weapons and attacks. Contract: `entity_model.md` §Components (Melee).

**Attack-mode declarations.** `defineAttackMode` follows the binding-name rule below; Luau passes the name, nonempty ASCII of at most 64 bytes in `[A-Za-z0-9_.:-]`. A handle crosses as `{ kind: "attackMode", name, ...declaration }`; a declaration key outside `label`, `primary`, `secondary`, `rangeScale`, `damageType`, `projectile`, `splash` and `clips` fails load at its path. A weapon lists handles in `modes` and names `defaultMode` by handle; `secondary` on a weapon or mode takes an activation or a route, `attackMode.cycle()` or `attackMode.select(mode)`, crossing as `{ kind: "attackModeRoute", route, mode? }`. `scripting-core` lowering inlines each listed declaration with its name, resolves the default and a `select` target to names, and moves a route to the descriptor's `secondaryRoute`; an empty list installs as no list. Every identity reference is a handle: a name string fails load at its field. Load learns modes from weapons' lists: one name is one mode game-wide, equal declarations merge, and differing ones fail load naming both sites. A declaration also takes `clips`, holding only an `idle` entry for each view. `defineAttack` takes the weapon's `defineEntity` value as `weapon`, lowered to its canonical name, and an optional `mode` handle the weapon lists. Contract: `entity_model.md` §Components (Weapon activations).

**Effect and surface declarations.** `defineParticles(name, layers)` declares a named particle effect and `defineSurface(name, { textures, impact })` a surface's response to a hit; `defineMod` lists both in `particles` and `surfaces`, and its `impact` sets the defaults for a surface and a body. Local resolution by name, staged reload, the digest stance and dropping a bad entry alone follow ghost styles. The names are explicit because maps and reactions carry them as strings. The engine's own start with `@postretro.`, which mods are refused, as with factions. `defaultParticles` exposes the engine's effects with readable layers, so a mod copies and edits one (`entity_model.md` §8, `resource_management.md` §3).

**Damage type and defense layer declarations.** `defineDamageType` and `defineDefenseLayer` declare a mod's damage vocabulary (§11, Defense layers). Unlike ghost styles, each is named by the binding it is declared under: TS binding-name sugar inserts the name at build, as it does for `defineStore`, `defineImpactEvent` and `definePresentationTemplate`; TS may pass the name explicitly, and Luau always does. A handle carries its name from creation, as a store ref carries its dotted name, so a level script or a repeated Luau `require` references the vocabulary by name, and renaming a binding renames the type or layer. The map's one reference, a mover's FGD `crush_damage_type`, uses the same name. The mover keeps the name and resolves it on each hit, so a hot reload that reorders `damageTypes` never retypes a crusher; an unknown name warns once per level load and deals the default type. `defineMod({ damageTypes, defenseLayers, defaultDamageType? })` registers the vocabulary, as `stores` registers stores. The manifest's declaration is the one in force: a re-run declaration yields only handles, and every reference resolves by name. A duplicate name fails load rather than warn-and-drop, since a silent drop would hide which declaration a reference reaches. A bad reference (an unregistered name, a bare string, or a handle of the other kind) is caught by the surface that holds it: load fails on a descriptor, a brain guard included, install drops that one reaction, impact policy or condition, a UI binding warns once at tree build, and an overlay skips that shield pair.

**Equipment set and gear declarations.** `defineEquipment` and `defineGear` are named by binding as damage types are: TS inserts the name at build and may pass it, and Luau passes it first. A set name is a deliberate exception to the ghost-style explicit-name rule, since a map's `equipment` key names it, as `crush_damage_type` names a damage type. Neither needs `defineMod` registration: load learns sets from the archetypes listing them and gear from those sets. A set body rides inlined in each listing descriptor, so one name is one body mod-wide, and differing bodies fail load naming both archetypes. A set names weapons by handle, an optional `wield`, gear and capacity overrides of declared literal layers. Contract: `entity_model.md` §2 (Equipment sets).

**Sky declarations.** `postretro/sky` holds `defineSky`, `defineSkyLayer` and `defineSkyControl`, named by binding as damage types are. `skies.ts` (or `.luau`) at the mod root exports the mod's skies, and `materials.toml` names one. The build evaluates that module alone, in the script evaluator, with the clock and `Math.random` pinned. A development engine evaluates it the same way, for live preview (`resource_management.md` §4.9). One validator serves both. A mod with both files warns and gets no skies, as two start scripts are refused.
- `defineSkyLayer` takes a function and catches its error, returning a failed-layer note that costs one layer. Without that, a broken sky would throw in every level script that imports it, and the level would lose all its reactions.
- A control is mod-shared and separate from any sky, so a level script imports only the controls. One name is one control; two start values warn and the first stands.
- A property says what changes and a helper on it says what decides it: `glow: drivenBy(power)`. A new effect adds a property or a helper, never a flat key for each pairing.
- TypeScript refuses an unknown property and a `streak` outside `glow`. Luau's checker refuses neither, so there the build's warning is the only guard.
- Contract: `resource_management.md` §4.9.

**Transaction declarations.** `defineTransaction` is named by its binding as a damage type is. `defineMod({ transactions })` registers it, at most 256; `transact`, `transacted`, `refused`, a control and `fire` name only a registered one, or load fails. `transact` is a verb of `on.activators` and `on.player` alone: a sale has one payer. Contract: `items.md` §4.

**Player requests.** `definePlayerRequest` is named by its binding as a damage type is. `defineMod({ playerRequests })` registers it, at most 256; `requested`, a control and `fire` name only a registered one, or load fails. Contract: `items.md` §5.

**Status declarations.** `defineStatus` declares a status kind, damage over time or a zero-damage marker, named by its binding as a damage type is. `defineMod({ statuses })` registers it; load fails past 64. A bad reference fails per surface as a bad damage-type reference does. Parameters are literals. `stacking: "refresh"`, the default, resets an instance's time left; `"stack"` also adds a stack up to `maxStacks`, and each tick deals `damage × stacks`. Impact policies apply and clear statuses through `impact.target.applyStatus(h)` and `impact.target.clearStatus(h)`; reaction subjects carry host-only `.applyStatus(h)` and `.clearStatus(h)`. A clear removes every instance of the kind, whoever applied it. Either verb skips a subject without health. A fluid applies its `status` each tick to a player pawn inside it. An application made outside a fixed tick takes effect at the next tick's start. `impact.target.hasStatus(h)` and a brain guard's `hasStatus(h)` hold while the entity carries `h`; `impact.status(h)` holds when the impact is a tick of `h`. An optional `presentation` attaches an emitter to each afflicted entity but the local pawn and plays a one-shot `tickSound` every `tickMs`. A handle's `.active` reads the local pawn's presence through the local-only slot `player.status.<name>`; it takes no `byPlayer`, and a player event rejects it as it does the other local-only slots (§12).

**Mod render profile.** `ModManifest.render` is optional static mod data.
`bloom` accepts `resolution: "half" | "quarter" | "eighth"` and
`pixelated: boolean`; omitted fields use half and smooth defaults.
`reflections.style` accepts `"pixel" | "smooth"`,
default pixel, and sets the look of every fluid reflection layer and of
glossy world reflections (`rendering_pipeline.md` §7.3a). `specular.style` accepts
`"pixel" | "smooth"`, default pixel, and sets whether world and mover
highlights take one point per texel (`rendering_pipeline.md` §4, Texel-centre
highlight). It applies live: the commit is a per-frame uniform write, with no
pipeline or bind-group rebuild. Capture loads no manifest and takes it from a
scene key instead (`rendering_pipeline.md` §7.8). `ghosts` accepts
`"blend" | "dither"`, default blend, and sets how every ghost draw is made
translucent (`rendering_pipeline.md` §7.9). Malformed optional profile fields warn and
degrade to those defaults without rejecting an otherwise valid manifest;
`bloom`, `reflections`, `specular` and `ghosts` degrade independently, in TS and
Luau alike. Boot mod init and every committed staged mod-init commit the
reflection and specular styles together; a committed init with no start script
restores the defaults. Failed, rejected, and stale attempts preserve the active
profile. The profile is not a level script, reaction, or
player setting.

**Map catalog.** `ModManifest.maps` is the mod's pre-load-discoverable home for per-map metadata. Authors may inline it or build it with `defineMapCatalog(entries)`, another pure SDK identity helper that gives `ModMapEntry[]` type hints without changing the wire shape. Each entry has three required v1 fields plus optional classification: `id` is the stable logical handle used by catalog-driven loads and future references; `path` is authored relative to the content root; `name` is the display name; `tags`, when present, are authoritative classification strings for frontend filtering and reaction composition. Missing or `nil`/`null` tags normalize to an empty list. The engine validates and commits the catalog during mod init into `DataRegistry.maps`; it is engine-global, survives level unload and platform suspend, and is available before any level loads. Catalog id loads resolve `id` through this committed snapshot and carry the resolved entry on the in-flight load. Direct raw-path loads bypass the catalog and synthesize non-catalog metadata (`catalog_id = None`, name from file stem, empty tags). A `path` written as a string literal is also what packaging can see — an assembled one ships no level and reports none (`build_pipeline.md` §Shipped level set).

**Frontend manifest block.** `ModManifest.frontend` declares the mod's startup menu surface. `menuTree` is the UI registry name to present; `backgroundLevel`, when present, is a map catalog id loaded behind the menu; `camera` is a required static pose (`position`, `yaw`, `pitch`) held while the frontend menu is topmost. Missing or malformed camera fields make the frontend block structurally invalid and abort mod init like a malformed map catalog or theme. The frontend block is replaced whole on successful staged mod init. Omission clears the mod frontend and presents the engine fallback menu.

**Luau `require` resolver.** The mod-init Luau VM installs a `require` global rooted at the mod root. `require("./actors/player")` reads `content/<mod>/actors/player.luau`, compiles it, and returns its export. `..` segments and absolute paths are rejected (mods must not escape their root). Module caching, init-file conventions, and upward search are deliberately omitted — the resolver is the minimum needed to share descriptors across files. The long-lived definition Luau state has no `require` (the deny-list nil's it out); only short-lived VMs with a known mod root install the resolver.

Data-script Luau VMs install the same mod-root `require` resolver as mod-init
VMs. File-backed `require` keeps no cache: each call reads and evaluates the
target `.luau` file. A player payload resolves them the same way, so it ships
the mod's Luau files (`build_pipeline.md` §Shipped scripts).

**Luau virtual SDK modules.** Short-lived require-enabled Luau VMs also install
engine-owned virtual modules for `require("postretro")` and
`require("postretro/ui")`. Virtual module lookup is exact and runs before
mod-root file lookup, so mod files cannot shadow those IDs. Virtual modules are
VM-local read-only singletons; repeated requires in one VM return the same
table, and mutation attempts fail under `pcall`. Nested namespace tables owned
by the module are read-only too. Virtual module loads are not file dependencies
for staged hot reload.

---

## 3. Context Scope

Each primitive declares one of two scopes: `DefinitionOnly` or `Both`. Both the definition context and the data context install all primitives as real functions — there is no stub install. Scope is advisory metadata: the typedef generator uses it to document which contexts a primitive is available in, producing accurate SDK type definitions and developer guidance.

`DefinitionOnly` marks declaration-time APIs such as `defineStore` and `setLightAnimation`. `Both` marks APIs intended for definition and data contexts, including store reads and writes. The distinction guides authors and generated SDK documentation; it is not a runtime security boundary.

**One call-time check: map members.** The queries behind `getMapEntities` and `getMapGroups` (§12) raise, naming the call, unless a level data script is running. Scope metadata cannot express it — a mod start script runs in a context that installs the same primitive — so the level data-script run (module evaluation and `setupLevel`) holds a level-data-context guard, and each query checks it. Mod-global definitions therefore can never capture map entities, which do not exist before a level installs.

---

## 4. Primitive Registration

Register primitives before constructing the runtime. Each registration captures the Rust implementation, context scope, parameter names and types (for SDK generation), and a doc string.

Once registered, the runtime installs each primitive into every context it creates. Primitives cannot be added after construction.

**Naming convention:** Primitive names are camelCase, matching the idiom of the target languages (TypeScript, JavaScript, Luau). Wire format field names match the script-facing API; internal Rust representation may differ. Named entity instance constants in user scripts follow the same camelCase rule (`const exhaustPort = defineEntity({...})`, `const campfire = defineEntity({...})`). PascalCase is reserved for types and interfaces only.

`postretro-scripting-core` owns primitive registry machinery, VM runtimes, type generation, marshalling/newtype substrate, and canonical durable-store contract helpers. `crates/sim/src/scripting/primitives/mod.rs` owns shared registration ordering and the engine primitive entry point. Light primitive logic and wiring live in `crates/lighting/src/script_primitives.rs` behind `postretro-lighting`'s off-by-default `script-ffi` feature; `crates/sim/src/scripting/primitives/light.rs` is a compatibility barrel. That lighting module also carries the member-query shared type registrations (`WorldQueryComponent`, `WorldQueryFilter`, `Entity`, `EmitterEntity`, `LightEntity`, `MoverEntity`, `TriggerVolumeEntity`) to preserve typedef emission order; splitting them back out is deliberate future work, not a casual cleanup. State-store primitive registration and wiring live in `crates/sim/src/scripting/state_store.rs`; durable-store contract helpers live in scripting-core, with a compatibility barrel at `crates/sim/src/scripting/primitives/store.rs`. World/entity primitive logic lives in `crates/sim/src/scripting/entity_world_primitives.rs`, with compatibility barrels at `crates/sim/src/scripting/primitives/{world,entity}.rs`.

**Raw primitives the SDK wraps.** The member query (`worldQuery`), the map group query (`worldGroupQuery`) and the gravity pair (`worldGetGravity`, `worldSetGravity`) are registered primitives, but authors reach them only through the SDK's `getMapEntities`, `getMapGroups`, `getGravity` and `setGravity` (§7). The two queries are hidden from the author-facing typedefs — their kindless component spelling is what `getMapEntities` replaces — and the SDK library declares them privately.

**Import rule.** Floor/core APIs import directly from `postretro_foundation`, `postretro_entities`, or `postretro_scripting_core`. Do not route those APIs through `crate::scripting::*`. Use `crate::scripting` only for retained `scripting/typedef` fixture and down-edge paths, plus postretro-owned real modules and compatibility paths.

---

## 5. Shared Engine State

Primitive closures access engine state through a shared handle (`ScriptCtx`) captured at registration time. It holds `Rc<RefCell<_>>` references to the entity registry and other mutable engine state. All script-visible state flows through this handle — never through globals or statics.

**Where state belongs.** Choose by what the value is for, not by its type.

| State | Home | Changed by | Seen by | Saved with |
|---|---|---|---|---|
| What the engine simulates, and any count a player carries and spends: health, layers, weapons, ammo, cash | engine, on the pawn or enemy | host, through an engine verb, never above its limit | its own player | the character; an enemy's never |
| A player's progress: XP, upgrades, skill levels | per-owner slot | host | its own player, when `network: "ownerPrivate"` | the character, when `persist: true` |
| A fact everyone shares: a door paid for, a wave count | global slot, `network: "shared"` | host | everyone | the run or the world, by `persist` |
| One machine's own: a menu page, a filter | global slot with no `network` | that machine | that machine | the world, when `persist: true` |

Decided, not yet built: counts beyond ammo, and limits on all of them (`items.md` §1).

**Map or slot** (owner; decided, not yet built). What only its own map needs stays in that map, which remembers it (`entity_model.md` §7f). What another map, the HUD or the story needs is a slot, puzzle progress included. No script reads another map's things, and no slot is private to one map.

### Durable State Store

The state store has engine-global lifetime and is never cleared on level unload, platform suspend, or hot reload. Slots use stable dotted names grouped into unique namespaces. An `occupancy` family that only a level's script references is the one exception, and lives for that level (Engine State SDK, Occupancy).

Authored dotted names are in-memory addresses, not durable identity. Every mod-owned persisted writable or replicated slot requires `<mod-root>/identity.json` version 1, with `slots` mapping each dotted name to its opaque key. Run `postretro mint-identity <mod>` after adding one (`build_pipeline.md` §Distribution packaging); the tool execs the `mint-identity` binary rather than linking it. A rename moves the authored-name side and keeps the key. The engine only reads and validates this snapshot. Missing durable identity rejects the declaration attempt; ordinary malformed saved values still warn and degrade to defaults. Persistence uses the bare durable key. Replicated schemas use the mod-qualified durable identity.

`defineStore` is a pure SDK builder. It returns a frozen store handle whose enumerable top-level keys are the schema's references: `store.key`, not a nested state tree. Pass that handle through `defineMod({ stores: [store] })`; `defineMod` resolves its declaration data by object identity before the manifest crosses the FFI. Calling either helper performs no FFI and changes no engine state. An unreturned store handle commits no slots when the short-lived setup VM drops. `state` and `declaration` are ordinary valid slot names — the identity map, not an author-visible property, carries the declaration.

Names beginning with `@` are reserved for ephemeral dispatch inputs (§12). Store declarations reject a namespace or slot name beginning with `@`. They also reject `occupancy` and any namespace overlapping it, with or without a level loaded, because the engine declares that namespace at runtime (`EngineReservedNamespace`).

Engine-owned slots may be readonly to scripts while remaining writable by engine systems. Engine writes bypass readonly but still apply declared type, enum, finite-number, and range validation. Mod-owned slots are script-writable unless declared otherwise. Scripts and engine systems address slots by dotted name so references remain valid after the authoring VM drops.

Numeric slots use `f32` end to end. Integer-shaped producers remain exact only
through 2^24. `player.ammo` and `player.ammoReserve` expose the full authored
`u32` domain without clamping, so extreme counts above that boundary may round
in HUD and owner-private state projection. Exact full-width integer slots need
a separate state-store and replication contract; ammo does not widen the global
numeric value type.

An engine-owned numeric slot may gain its declared range after registration: the producing engine system attaches it when the governing data materializes (`player.health` carries `[0, max HP]` once a player with health spawns). Range attachment is engine-side only; readonly gating for scripts is unchanged.

Declaration attempts validate as a whole before commit. Repeating an identical schema preserves current values. New non-overlapping namespaces may commit during staged hot reload. Changed schemas, duplicate declarations, and namespace overlap reject the whole staged result. Removed declarations do not clear committed stores.

Per-owner slots hold one host-side value per player seat. They may be host-local or use owner-private replication. Shared replication is global-scalar-only and cannot combine with per-owner cardinality. Legacy `setState` writes only global slots; per-owner writes require an owner-addressed impact write or `addSlot` reaction.

Each successful commit also replaces current declaration membership. Persistence and replicated schemas filter the add-only live table through that membership. The full identity ledger remains retained for rename protection, including orphan entries.

Declarations establish slot schemas and defaults before saved values restore. Saves load once per process, after the first successful mod-init commit. An unreadable file leaves defaults active and never blocks a later save. Failed or absent mod init cannot overwrite a save.

**Saves.** Three kinds of file, each a form of the durable ledger document (`networking.md` §Session-state ledger), each replaced whole and atomically:

| Kind | Holds | Count |
|---|---|---|
| Character | per-owner `persist: true` slots, display name, whole carried loadout | `characterSlots` |
| Run | its character, the level and checkpoint last reached, `persist: "run"` globals, faction sentiment, live friendly-fire rows, each map's taken items and dropped weapons (`items.md` §6) | `runSlots` |
| World | `persist: true` globals: progress no run resets | one per mod |

A mod's `saves` block may declare `characterSlots` and `runSlots`, each capped at 16, and `onQuit`; any other key fails load. With neither count the mod gets one character and one run, created and selected at boot; that run never ends. A per-owner slot cannot declare `persist: "run"`. A single-file save from before saves existed migrates once into that shape, world file last, so an interrupted migration retries. A hot reload applies `onQuit`; the slot counts are read at boot alone. The menu reads the `saves.characters` and `saves.runs` lists and the selected indices `saves.character` and `saves.run` (-1 for none).

A run is active from Continue or `newRun` until the frontend is entered by any path. `loadLevel` starts no run. The host or single player saves at:

| Save point | Run | Character and world |
|---|---|---|
| Level start, after the outgoing level's gear is read, before install | at the destination level; through a level seam, at that seam's checkpoint (`entity_model.md` §7e) | yes |
| `checkpoint(name)` | at that checkpoint | yes |
| `saveRun()` | where it last was: its checkpoint or seam stands | yes |
| A quit (frontend entry from a played level, a join, clean exit, suspend), `onQuit: "keep"` | where it last was | yes |
| The same, `onQuit: "revert"` | no | world only |

A seam crossing selects the seam's spawn set even when no run is active or saving is unavailable.

A seam swap's level start reads what it saves on the swap frame. The next frame hands the files to a writer thread, and logs their outcome once a later one finds them done; the `saves.*` rows change then too. One save is on its way at a time. Everything else that reads or writes a save file (the next save, a character or run pick, the frontend, suspend, exit) waits for it first, so files land in the order asked and leaving loses none.

The run writes first. A failed run write skips the character, and no later save writes the character until one has written the run: a run never pairs one level, or one set of takes and payments, with another's gear. `SaveSlots::character_write` holds that rule for every caller. A character write that fails where the run's succeeded is tried again at the next save, reload or exit. Until it lands, this process reads that character as the save had it. A level loaded by path saves the run where it last was. The world is written either way. Gear saves from a played level's pawns, never a frontend backdrop's. A character never saves downed or dead: life state saves initial, and health at or below zero restores full. One with nothing in hand saves as empty-handed, so the mod's loadout is not granted again. A crash loses play since the last save point, under either rule.

Under `"revert"`, entering the frontend reloads the character, its gear and the run's slots from their files, so the menu shows none of what was lost and no later save writes it back. Any way out of play with the run unsaved does the same under either rule, in a mod with the automatic run too: a quit whose run write failed, or a level that fails to load after its level start could not save. A quit with no active run saves the character and world under either rule.

**Saves and remembered maps** (owner; decided, not yet built; `entity_model.md` §7f). A run that keeps its maps keeps every mod slot, or a door whose key was used up would stay shut after Continue.

- `persist: false`, written out, opts a slot out.
- A slot with `persist` left off saves with the run, under its authored name. It returns to default whenever every map is forgotten, a Continue that resets them all included. A reset in play touches no slot.
- A per-owner slot with no `persist`, or with `"run"`, saves in the run under the player's character, a guest's too. For these alone, a host saves a guest's state.
- `saves.onContinue` says what Continue does, as data and conditions over global slots, since no script is alive then. It may reset every map, reset what a query matches, or put the host where they stood. By default maps are as they were and the host is at the last checkpoint, so quitting is no free reset.

Selecting or creating a character, Continue and `newRun` reload the store (§10.4). Each first saves the live world, so a frontend write to a `persist: true` global survives. Then every mod-owned slot resets to its default, and the world file, the character and, for Continue, the run overlay it. While hosting only seat 0 reloads. Crossing watchers re-arm on the reloaded values without firing. Continue arrives at the run's checkpoint spawn set when it reached one (`entity_model.md` §7b).

Per-owner values key by the selected character's id, never a session seat; that id is the claim a client joins with. Each player saves only their own character. A connecting client carries its character's per-owner values and loadout as a join seed on the Control channel, so progress and gear move between hosts. A connected client writes only its character file: periodically, at each loadout its host returns (level start, checkpoint, `saveRun`) and after its leave. The host's world and run never reach its disk.

When its session ends (`networking.md` §Slot lifecycle), a client applies the final character its host returned, saves its character only if it participated on that connection, then restores its store as single-player:

- Replicated globals, faction sentiment and live friendly-fire rows return to its boot world.
- Per-owner values move from its session seat to seat 0. A slot that never replicates keeps the client's write; a replicated persisted one keeps the latest character. A value it never received or never held comes from its saved rows.
- Non-replicated globals keep the client's writes.
- Crossing watchers re-arm on the restored values without firing.

Live faction sentiment saves with the run as a directional sparse set. Authored factions use their names. The player and default-enemy indices use engine-reserved keys in a namespace authored faction names cannot enter. Unknown or renamed authored names warn and drop without aborting the remaining restore.

Live friendly-fire rows save the same way, in the run's `friendlyFire` section, each with every default written out and its `dispatch` types by name. A row naming an undeclared faction or damage type drops whole with one warning; its pair reads the table. A row equal to its pair's table row is never saved. A run ended at the frontend keeps its live sentiment and friendly-fire rows until the next new run, Continue, or session end.

### Engine State SDK

Scripts obtain engine-owned state references with `getGameState()` from `"postretro"`. It returns an immutable generated tree of descriptor references such as `getGameState().player.health`, not live values. Property access never reads current engine state.

State leaves carry a stable dotted slot name, an SDK-only `kind` tag used to choose the expression type, and a type-level capability. `Ref<T>` is writable; `ComputedRef<T>` is readonly. The split is per slot: `getGameState().ui.textEntry` is a writable `Ref<string>`, while `getGameState().player.health` is a readonly `ComputedRef<number>`. `kind` never reaches descriptor wire data; consumers serialize only `slot`. Runtime validation remains authoritative.

There is no `.get()`, `.set()`, `gameState` global, `playerState` global, `gameState.query()`, or `"postretro/game-state"` module. Nouns select state. Helpers describe how a reference is used:

- `bindState(ref, options)` adds bind-only options such as `format` or `tween`;
- `stateEquals(ref, value)` builds an equality predicate;
- `stateCompare(ref, op, value)` builds a numeric comparison predicate on a number ref (`ui.md` §3);
- `updateState(ref, value)` builds a `setState` reaction descriptor. `value` is a literal or a fluent value — any `read(…)` expression, `byPlayer` reads included — in TypeScript and Luau.

The first three are `postretro/ui` helpers. `updateState` is a core `postretro` export (also a bare global in Luau, §7): a general reaction step for game state. The text-entry helpers `appendText`, `backspaceText` and `clearText` also write store slots but stay in `postretro/ui`: they serve text-field controls.

The retained wire stays dotted-name based. State references are SDK authoring descriptors, not live values. `read(ref)` lifts a number or boolean ref into the fluent impact-expression algebra; `fromRuntime.number(...)` and `.bool(...)` bridge a raw `runtime.*` node into that public algebra; `set(ref, value)` builds an absolute impact slot write; and `update(ref, cur => expression)` builds a frozen-snapshot read-modify-write while naming the slot once. `when(condition, effects)` is the deferred impact guard — a native `if` would inspect the author-time descriptor object, not a live value. The four helpers above remain separate from that algebra: each builds its own descriptor and dispatch path.

TypeScript and Luau expose the same vocabulary. Luau reserves `and`, `or`, and `not`, so boolean fluent composition uses bracket spelling: `ref["and"](ref, other)` rather than method syntax.

Engine state paths are generated from an explicit catalog. The catalog owns stable wire names, SDK path segments, value type, default, and read/write capability. Examples:

| SDK path | Stable wire name |
| --- | --- |
| `getGameState().player.health` | `player.health` |
| `getGameState().player.maxHealth` | `player.maxHealth` |
| `getGameState().player.weapon.current` | `player.weapon.current` |
| `getGameState().player.weapon.pending` | `player.weapon.pending` |
| `getGameState().player.weapon.switching` | `player.weapon.switching` |
| `getGameState().player.swimming` | `player.swimming` |
| `getGameState().player.immersion` | `player.immersion` |
| `getGameState().session.openSeats` | `session.openSeats` |
| `getGameState().session.hostAddress` | `session.hostAddress` |
| `getGameState().session.hosting` | `session.hosting` |
| `getGameState().session.passwordProtected` | `session.passwordProtected` |
| `getGameState().session.joinAddress` | `session.joinAddress` |
| `getGameState().session.hostPassword` | `session.hostPassword` |
| `getGameState().session.joinPassword` | `session.joinPassword` |
| `getGameState().session.connection` | `session.connection` |
| `getGameState().session.waitReason` | `session.waitReason` |
| `getGameState().session.endCause` | `session.endCause` |
| `getGameState().screen.flash` | `screen.flash` |
| `getGameState().input.mode` | `input.mode` |
| `getGameState().ui.textEntry` | `ui.textEntry` |

The catalog also declares entries the host computes and shares with every machine, families keyed by data and reached through a generated accessor, and lists: families keyed by row, each row carrying a `present` flag. Families and lists install through generated runtime helpers in both languages, mirrored at build time and held to the runtime copies by a drift guard.

The runtime installs the generated tree before SDK prelude evaluation, captures it into a language-native `getGameState()` closure, and hides the bridge global before author code runs. Calling `getGameState()` invokes no host callback or FFI.

`player.health` and `player.maxHealth` are direct readonly refs for HUD authors. `player.health` is current HP. `player.maxHealth` is maximum HP. The engine does not publish `player.healthFraction`; consumers derive fractions from the two direct refs. Use `bindState(ref, options)` for bind-only options such as text formatting or bar tweening, and use `player.maxHealth` directly as the health bar denominator. The same contract applies in Luau. Do not import `"postretro/game-state"` and do not call `.get()` on state refs.

`player.weapon.current`, `player.weapon.pending`, and `player.weapon.switching` are readonly local display slots on every role. `current` names the committed active wieldable and changes only when the inventory repoints; `switching` is true while that inventory has an in-flight target. `pending` is the input-layer cursor's display value and defaults to an empty string until its producer is present. These values are not host-authoritative and do not replicate; HUD crossing behavior follows the local machine's publication cadence.

`player.weaponCharging` and `player.weaponChargeProgress` are readonly local HUD facts for the active weapon on every role. Progress is normalized `[0, 1]`, derived from fixed-tick charge time, and remains full while held. Render-only frames do not advance it. Release, cancellation, switching, life-state fire refusal, and input suspension clear charging and reset progress to zero; zero-HP death alone does not cancel a declared `fire: true` pawn's charge (§12). These facts do not replicate and are distinct from the cell resource's stored charge.

**Per-player engine slots.** The catalog marks the owner-private engine player slots (health, the ammo and heat numbers, `player.swimming` / `player.immersion`, `player.lifeStateMs`, and the assist progress slots). On the host each is per-player through one lookup from pawn to value that reads the pawn's components (`scripting-core` `player_slots`). Owner-private replication, the host HUD publisher, player-event condition reads and `byPlayer` reads (§12) all call it, so no stored per-player copy can drift; replication keeps only its wire shaping, and the HUD and replication keep their own reload-feedback cursors while per-tick readers read the weapon's current state. A value the pawn has no source for is absent, never a default: health needs a health component, every weapon slot a live active weapon, and each ammo or heat number a weapon fed that way (`overheated` reads false for any other weapon). The swim slots need no weapon: `player.swimming` (bool) reads the movement state and `player.immersion` (0..=1) the output-only immersion component written after each authoritative movement tick (`entity_model.md` §7b). These readonly slots expose medium state, not movement control. Life-state reads are described below and in §12. Outside a player-event condition a plain read keeps meaning the local player: HUD binds, `bindState`, local crossings and impact-policy ambient reads are unchanged. `byPlayer` on these refs takes `on.player` or `impact.source`, and `assist.helper` or `assist.target` in an interaction-pair expression (§11). Every recognizing site (both runtimes' engine-leaf installers and the store `storeRef`) checks the handle's `__wire` against one engine list of owner tokens, which a drift guard holds them to.

**Defense layer slots.** Each registered layer adds an owner-private pair, `player.defense.<name>` and `player.defense.<name>.capacity`, read through the same pawn lookup; a pawn without that layer reads absent, never the host pawn's value, and on a connected client the host's absence clears the slot (`networking.md` §Combat authority). An absent read follows its surface's rule for any absent per-player value: a player-event condition does not observe that player, `byPlayer(on.player)` warn-skips, and `byPlayer(impact.source)` reads 0 and warns once per read, as an absent engine owner read does. A layer handle's `.current` / `.capacity` reads them as a per-player ref, but its `byPlayer` takes only `on.player` or `impact.source`, so an interaction-pair expression cannot read a layer. A layer parameter reads no engine per-player slot (§11).

**Life-state time.** `player.lifeStateMs` is an owner-private readonly Number: whole milliseconds floored from elapsed host ticks, without per-tick rounding. Conditions, crossings and the store use that exact tick value. Only UI reads substitute a continuous presentation clock following predicted elapsed plus render alpha. It advances on every positive-duration frame through bounded positive rate correction, never holds or steps backwards on an ordinary correction, and never drives gameplay deadlines. Each frame's advance caps at the sim's catch-up cap (`MAX_ACCUMULATOR`), so a stall never runs the display ahead of gameplay. It resets only for a real pawn/state/teleport reset or accepted authoritative elapsed decrease; kept-name reload remaps preserve continuity. `player.lifeState` is a local readonly String naming the own pawn's state, empty when undeclared or when no own pawn exists. Clients resolve it from the matching host table (`networking.md` §What gates, and what replicates instead).

**Assist progress.** `player.assistProgress` is the pawn's progress as an assist helper; `player.assistReceivedProgress` is the highest progress among its helpers, 0 with none or while the pawn's state declares no `assistable`. Both are owner-private readonly Numbers in 0..1, read from the pawn's components like every other per-player slot. There are two because owner-private slots never reach another player's machine: a target's client cannot read its helper's slot, and a pawn helping while being helped needs both. Conditions, crossings and the store see only host values; only UI reads substitute a predicted or projected display value (`ui.md` §3, `networking.md` §What gates, and what replicates instead).

`session.openSeats` is a readonly client-local projection of the host's roster. It is absent before admission and after a leave. The roster Control message remains its only transport path.

**Session players.** The host derives one status per seat, its own included: `loading` (connected, no live pawn), `inPlay` (live pawn counted by the life-state `occupancy` rule, §12), `down` (live pawn not counted), `reconnecting` (held after a disconnect).
- `session.playerCounts` holds readonly Numbers `connected`, `loading`, `inPlay`, `down` and `reconnecting`, host-computed and shared with every machine; `connected` sums the first three. Gameplay reads these.
- `session.players` is a display list: one row per seat, dense and in seat order up to the session's player capacity, each `present`, `name`, `status` and `isLocal`. Every machine holds the same rows; clients fill them from the roster (`networking.md` §Session-state ledger). A seat's name is its claim's; the host's own seat takes its selected character's. An empty name reads `Player N`, N being the seat plus 1.
- Counts and rows hold no players from unload until the next install writes them, and on a machine with no session level. A frontend backdrop is not a session level. The one exception is a host at the frontend: its rows list every seat for a lobby, and its counts stay 0.

**Occupancy.** `occupancy.tag(tag)` reads `occupiedCount` (player-occupied trigger volumes and level seams carrying the tag, armed or not; a seam counts by its own inside test) and `occupants` (distinct counted players inside any of them), host-computed and shared, and `inside`, each player's own.
- `inside` is an owner-private readonly Bool: whether that player's body is in any of them. It follows the body, so a downed or dead player lying there is inside though the counts leave them out.
- The registry holds the one record of whose bodies are in which volume. The trigger stage settles every volume and seam before any trigger fires, so no answer depends on map order. Conditions, `byPlayer` and owner-private replication read it live through the per-player lookup; no slot feeds them. Pair expressions and layer parameters refuse it.
- While a level is held nobody is inside anything: whoever stands in a volume as the hold ends enters it then. A level change leaves every `inside` false.
- A family exists for each tag the scripts reference, collected from what they evaluate to, never from source text. What transactions and items read counts. Mod-scope references are replaced at each mod commit; a level's `setupLevel` references live that level.
- A family reads 0 where no trigger volume or seam carries its tag; a level reference to such a tag warns once at install.
- Every machine derives the set from the scripts it runs, so a peer running different scripts gets a different replicated schema and drops every replicated slot (`networking.md` §What gates).
- Player counts and the two occupancy counts are written once per authoritative tick, after the trigger stage and before accumulators and crossing detection; a set completing on a tick crosses in that tick's frame.
- Through a swap a mod-scope family's counts keep their values until the new level's first tick, so a condition on it does not end and start again. A family the new level adds reads 0 until then.
- `occupants <= inPlay` on every tick. "Everyone is in" is `loading == 0 && inPlay > 0 && occupants >= inPlay`.

---

## 6. Error and Panic Contract

All primitives return `Result<_, ScriptError>`. The registry translates `ScriptError` to the host VM's exception type before returning to script. Script callers see a thrown exception, not a Rust error.

Wrap primitive closures in `catch_unwind` at the FFI boundary. Caught panics surface as `ScriptError` and rethrow as script exceptions. Panics must not unwind through C/C++ frames.

---

## 7. SDK Type Definitions

Type-definition files are generated from the primitive registry via `cargo run -p postretro-sim --bin gen-script-types`:

- `sdk/types/postretro.d.ts` — TypeScript declarations
- `sdk/types/postretro.d.luau` — Luau type annotations

`cargo run -p xtask -- run` regenerates both before it launches the engine, so an editor sees the surface the running engine registers. A committed-types test fails when the files drift from the registry. No engine writes them: a debug engine ships in every SDK bundle, and a path it could write would be baked in at compile time, naming the build machine's checkout (`build_pipeline.md` §SDK bundle).

**Editors read a project copy.** Every mod root's `tsconfig.json`, the template's and `content/dev`'s alike, maps each module ID to `../../.postretro/types/postretro.d.ts`. `postretro run` refreshes `<project>/.postretro/types/` from the install's `sdk/types/` before every launch, and `postretro types` does the same without launching, for CI and headless `tsc`. Both read every source before writing, write only changed files, replace each by rename, and add a self-ignoring `.gitignore`. A failed refresh under `run` warns and launches anyway. `xtask run` copies the same files in the checkout after regenerating; there the repository's root `.gitignore` covers the folder, and a failure also only warns. `sdk-dist` fills in the bundle root's copy, so a freshly unpacked bundle resolves before its first run. One template therefore resolves in a bundle, the checkout and an external project with no hand-edited paths. The declarations describe the engine, so every project on one install gets the same files. A hand-run `gen-script-types` updates `sdk/types/` only; the checkout copy follows on the next `xtask run`.

The TypeScript declaration file declares both SDK module IDs:
`"postretro"` for non-UI authoring APIs and `"postretro/ui"` for UI factories,
tree/state helpers, UI reactions, game-state refs used by UI, and theme token
helpers. A third, `"postretro/audio"`, holds audio subsystem APIs:
`setGhostAudio` first, then music layering. It is not re-exported from
`"postretro"`. Moving `playSound` there is a later breaking change. A
fourth, `"postretro/combat"` (`sdk/lib/combat.{ts,luau}`), holds allegiance
authoring: `defineFaction`, `sentiment` and `friendlyFire` rows, the built-in
faction names `playerFaction` and `defaultEnemyFaction`, and the live verbs
`setSentiment`, `adjustSentiment` and `setFriendlyFire`. None of them is on
`"postretro"`, `"postretro/ui"` or a Luau bare global; damage types and impact
policies stay in `"postretro"`. A fifth, `"postretro/sky"`, holds sky
declarations (§2) and is likewise found nowhere else. A mod-root
`tsconfig.json` covers `start-script.ts` and every script below it, and
resolves every module ID to the same generated declaration file. The dev mod's
config is a byte copy of `sdk/templates/tsconfig.json`; a script-compiler test
fails when they differ, a tool test pins the template's paths to the folder the
tool writes, and `sdk-check` resolves them in a project made from a bundle. A config under
`scripts/` alone leaves the start script in an inferred editor project with no
SDK types. Luau exposes the same split through literal
`require("postretro")`, `require("postretro/ui")`,
`require("postretro/audio")`, `require("postretro/combat")` and
`require("postretro/sky")` overloads in `postretro.d.luau`. Each new module
ID also joins the script compiler's specifier allowlist and build-side Luau
`require`. Decided, not yet built: the UI preview module (`ui.md` §5.1) is the
exception. It has its own declaration file, mapped only for preview scripts,
because an ambient module in the shared file resolves for every script. Game
script bundling refuses it.

Scripts written against the SDK get IDE completions and type checking.

**Hover documentation.** Every author-facing scripting API addition or change includes short hover documentation in both SDK type surfaces. State what the API does and, where relevant, accepted value shape, units, defaults, and constraints. Descriptor builders preserve that context so hovering an individual key shows its description.

### SDK library globals

Higher-level vocabulary (`getMapEntities`, `npcs`, `timeline`, `sequence`, etc.) is provided by the SDK library, evaluated as a prelude in every scripting context before user scripts load. The TypeScript prelude's top-level names share a bundle's global scope, so no top-level binding in a TS bundle may reuse one (`fire`, `wait`, `players`, `npcs`): the bundle fails to load with a redeclaration error. Luau binds locals and is unaffected.

**Module layout.** SDK source under `sdk/lib/` is organized as:

- `sdk/lib/map_entities.{ts,luau}` — `getMapEntities(kind, { tag? })`: maps each member kind to its engine component, runs the private raw query, and wraps every snapshot in that kind's member handle from `entities/`. `getMapGroups(name)` wraps each map group with the same query, kept to its members.
- `sdk/lib/gravity.{ts,luau}` — `getGravity()` and `setGravity(v)` over the raw gravity primitives. They read and set the level default gravity: the gravity outside every gravity volume. A gravity volume's value is absolute and holds inside it whatever `setGravity` sets.
- `sdk/lib/entities/lights.{ts,luau}` — light vocabulary: `LightEntityHandle` wrapper with `pulse`, `fade`, `flicker`, `colorShift`, `sweep` methods.
- `sdk/lib/entities/fog_volumes.{ts,luau}` — fog volume vocabulary: `FogVolumeHandle` wrapper with density-curve methods.
- `sdk/lib/entities/movers.{ts,luau}` — mover vocabulary: `MoverEntityHandle` wrapper with closed motion-command builders.
- `sdk/lib/entities/triggers.{ts,luau}` — trigger vocabulary: `TriggerVolumeHandle` wrapper with closed `arm`/`disarm` builders and the per-volume `on` event source.
- `sdk/lib/entities/spawners.{ts,luau}` — spawner vocabulary: `SpawnerEntityHandle` wrapper with `fire()`.
- `sdk/lib/glow.{ts,luau}` — model glow vocabulary: the `glow` namespace of pure builders for a `glow` field on a mesh, an animation state, a weapon or a projectile's model body. The weapon-state forms (`byHeat`, `byCharge`, `byAmmo`) are legal on a weapon alone, and `byCharge` can build on any other weapon glow.
- `sdk/lib/util/glow_shapes.{ts,luau}` — the pulse and flicker sample shapes that emissive volumes and `glow` share.
- `sdk/lib/util/keyframes.{ts,luau}` — structurally generic keyframe utilities: the `Keyframe` type alias, `timeline`, and `sequence`. Not light-specific; usable for any keyframed animation.
- `sdk/lib/data_script.{ts,luau}` — definition-context vocabulary: shared descriptor types, impact events, stores and their `updateState` reaction write, and mod/entity builders. Its parts live under `sdk/lib/data_script/`:
  - `reactions.{ts,luau}` — `defineReaction`, the shared dispatch params and their opaque target tokens, `wait`/`fire`, `scopeReactions`.
  - `commands.{ts,luau}` — command targets: the `npcs` and `players` groups and the `on.activators` / `on.trigger` subject tokens, each carrying exactly its kind's verbs.
  - `trigger_events.{ts,luau}` — `defineTriggerEvent`, `defineTriggerPool`.

  TypeScript imports the parts and `data_script.ts` re-exports their builders. In Luau each part is its own chunk, evaluated before `data_script.luau` and published through the temporary `__postretroDataScriptParts` bridge; `data_script.luau` merges their builders into its returned table and the host clears the bridge (`luau_prelude::evaluate_data_script_sdk`, mirrored in `script-compiler`'s `light_membership.rs`). Part files are `--!nocheck` because their type names live in `data_script.luau`.
- `sdk/lib/ui/tree.{ts,luau}` — pure UI tree helpers: `Tree(...)` builds the placement envelope and `defineUiTree(...)` builds the returned registration entry without changing the manifest wire shape.
- `sdk/lib/ui/theme.{ts,luau}` — pure theme authoring helpers. `defineTheme` preserves the flat theme maps accepted by `ModManifest.theme`; `getDesignTokens(theme)` returns nested token leaves that widget factories unwrap to flat token strings. Token leaves are runtime-authenticated in both runtimes; hand-built token-shaped records are rejected, and missing authored token paths throw instead of defaulting.

### Animation capabilities

Animatable channels on entity handles are typed through two capability interfaces:

```typescript
interface AnimatableScalar<Channel extends string> {
  pulse(opts: { min: number; max: number; periodMs: number }): SequenceStep[];
  fade(opts: { from: number; to: number; periodMs: number }): SequenceStep[];
  flicker(opts: { min: number; max: number; rate: number }): SequenceStep[];
}

interface AnimatableVec3<Channel extends string> {
  cycle(opts: { values: Vec3[]; periodMs: number }): SequenceStep[];
}
```

Handle types compose them by channel: `LightEntityHandle extends AnimatableScalar<"brightness">` and adds `colorShift`/`sweep` directly; `FogVolumeHandle extends AnimatableScalar<"density">` and adds `pulseSaturation`/`fadeSaturation` directly. The `Channel` type parameter is type-level documentation — it does not affect runtime dispatch.

**Rule for future entity types.** When adding an animatable scalar or vec3 channel to a new handle type, compose the existing capability interface rather than introducing free-function constructors. The handle method is the canonical way to construct animation step descriptors. See `sdk/lib/entities/*.ts` for reference implementations.

**TypeScript:** `cargo build` bundles `sdk/lib/**/*.ts` into one script, never committed, which the build script of `postretro-scripting-core` embeds in the binary (via `postretro-script-compiler`). Every QuickJS context of the engine evaluates it, always in the same pieces: the build cuts it between top-level statements into runs of about 4 KB. All pieces share one global scope, so a `const` of one is seen by the next. A top-level statement of the prelude must stay cheap and short, since a piece holds one at least. Authors import SDK symbols as bare specifiers: `import { getMapEntities, npcs, timeline, sequence, defineReaction, defineEntity } from "postretro"`. UI authors import from `"postretro/ui"`. The import is stripped at bundle time; the symbol resolves from the prelude-installed global.

**Luau:** Each SDK library file under `sdk/lib/` is embedded via `include_str!`, compiled to bytecode once per process, and evaluated in a fixed order in every Luau context. Non-UI return values are destructured into bare globals during the transition; UI return values populate only the `require("postretro/ui")` virtual module and are not promoted as bare globals. Evaluation order matters. After `game_state.luau`, `util/glow_shapes.luau` evaluates and is published as a temporary global, and `glow.luau` captures it. The member-handle wrappers under `entities/` evaluate next, in the order `luau_prelude.rs` lists them, each installing its `wrap…` function as a temporary global; the emissive-volume wrapper captures the shapes too. The host then nils the shapes global. `map_entities.luau` evaluates next and captures the wrappers as closure upvalues; the host then nils those temporaries so author scripts never see them as bare globals. `gravity.luau` follows, then the remaining modules; the `data_script/` part chunks evaluate immediately before `data_script.luau` (above). Member verbs live on the handles; no wrapper or verb is promoted to a bare global. No lifted name may shadow a Luau builtin. Type-only symbols (`export type` declarations) serve luau-lsp completions only — never promoted to runtime globals.

Luau authors may opt into SDK modules with
`local Postretro = require("postretro")` or
`local UI = require("postretro/ui")`. This is the Luau idiom; it intentionally
differs from TypeScript named imports. Symmetry between the runtimes is module
IDs and export vocabulary, not syntax. Non-UI bare globals remain available
while the project transitions; UI authors use `require("postretro/ui")`.

Both preludes are baked at compile time. SDK library changes require an engine restart.

---

## 8. Compilation Tooling

`.ts` scripts compile to `.js` via `scripts-build` (`postretro-script-compiler` crate) — the sole TypeScript compiler. No tsc or npx dependency. `scripts-build` bundles the entry file with its relative imports, strips TypeScript-only syntax, and removes bare-specifier imports. Engine APIs and SDK library symbols arrive as QuickJS globals, not module imports.

When an entry exports `setupLevel`, the bundle evaluates in a function scope and publishes only that export, as `globalThis.setupLevel`. An entry can therefore import another script's `setupLevel` under an alias and call it.

Bake, level load, mod-init (staged included) and sky modules share one QuickJS native stack limit, so a script that bakes does not then fail to load. Runaway recursion is a script error naming the source. The main thread has 1 MiB on Windows, and the engine's own frames take up to half before a level script runs. The limit must fit in the rest, or the process overflows before QuickJS can throw.

CLI: `scripts-build --in <entry.ts> --out <output.js>`

The canonical development launch path is `cargo run -p xtask -- run [engine args...]`. To pass Cargo-level flags to the inner engine run, use `cargo run -p xtask -- run [cargo-run flags...] -- [engine args...]`; for example, `cargo run -p xtask -- run --features dev-tools -- content/dev/maps/campaign-test.prl`. Cargo flags before `--` go to the engine `cargo run`; profile and target flags are also mirrored to the `scripts-build` sidecar build. xtask builds the sidecar first, then launches the engine. Raw `cargo run -p postretro-engine -- ...` is a lower-level engine run and assumes the sidecar is already present and fresh.

Debug builds auto-compile at startup when `scripts-build` is available: any `.ts` with a same-stem `.js` sibling is recompiled before the engine loads it. Runtime sidecar detection is pure — the running engine does not invoke Cargo to build `scripts-build`. If the sidecar is missing, TS startup compilation and TS hot reload log clear diagnostics and degrade/fail through the same paths as other missing compiler cases; `.luau` hot reload still works. `prl-build` compiles the map's worldspawn `data_script` at map compile time and embeds it in the PRL; TypeScript and JavaScript sources compile through `scripts-build`, while Luau sources pass through unchanged.

**The runtime binary never links `swc_*`.** That is what the sidecar split buys, and it is a binary-size decision rather than a layering one. A release engine therefore holds no TypeScript compiler: the startup compile pass and the stale-source scan are debug-only, and a `.ts` reaching a release engine is handed to QuickJS as plain JavaScript. Every script a shipped build runs is compiled ahead of that build, by a launcher or by the packaging command (`build_pipeline.md` §Distribution packaging).

Does not type-check. Use `tsc --noEmit` separately.

### Prelude generation

`sdk/lib/prelude.js` is generated by the script-compiler at build time and embedded in the engine binary. `cargo build` regenerates it automatically; no manual step required.

Two non-obvious consequences of how prelude generation works:

**`globalThis.<name>` rewrite.** After bundling `sdk/lib/prelude.ts`, the compiler runs an extra AST pass that rewrites every surviving named export as `globalThis.<name> = <name>`. This is what makes SDK symbols available as bare globals in user scripts — it is not a standard module mechanism and cannot be replicated by ordinary bundler output. `sdk/lib/index.ts` is the public root `postretro` module entry; `prelude.ts` may temporarily export extra implementation-only globals, including TypeScript UI globals, while imports are stripped without alias rewriting. Default exports, namespace re-exports, and bare-specifier re-exports are unsupported in the prelude entry and bail with a clear panic.

**`const enum` across file boundaries is unsupported.** SWC strips `const enum` declarations without inlining their values into consumers in other files, producing `undefined` at runtime — silently, with no error. Use `enum` or `as const` objects instead. Enforce with `"isolatedModules": true` in `tsconfig.json`.

The Luau prelude is not pre-bundled — each `sdk/lib/` source file is embedded directly and evaluated during Lua state construction; return values are promoted to globals. See §7 for the evaluation order and the full list of files.

---

## 9. External API Shape

External scripting APIs stay close to internal data shapes by default. When internal naming, hardware constraints, or usability concerns diverge, the external API simplifies rather than exposes the constraint. The mapping should be traceable, not required to be identical. Examples: a `[f32; 3]` origin field becomes `transform.position` on an entity handle; a GPU loop-count convention (`0` = infinite) becomes `playCount` where omitting the field means forever.

Light entity handles expose `isDynamic` at the top level of the handle object and inside the nested `component` sub-object. The top-level copy is intentional — scripts gate animation on it without unpacking the component.

**One setting, one home.** A field that means the same thing for players and NPCs lives in one component block that both author, never as a copy in each kind's own block. `movement` says how a body moves; `behavior` says what an NPC decides. An NPC descriptor takes an optional `movement` block with only the shared fields: `slopes`, `knockback` and `spacingRadius`. A descriptor with `behavior` is an NPC everywhere, `movement` or not, and a player-only movement field on it rejects. So does a field left in its old home, naming the new one.

**Movement reloads reach live bodies.** A script reload updates a live player's and a live NPC's whole `movement` block; an entry it drops returns to its default. It reaches a player at any world height. A capsule that changes size keeps its feet where they were, with no headroom check, since a reload has no collision world.

---

## 10. Reaction Primitives

### 10.1 Emitter and Particles

`BillboardEmitter` is a built-in engine entity type: the level loader handles `classname "billboard_emitter"` through the built-in classname dispatch table, and authors do not register it. An emitter is a named effect and a scale over its rates: `components.emitter: { particles, rateScale? }`, `particles` a `defineParticles` handle that crosses as its name. Every look and motion field belongs to a layer, and an emitter, trail or status naming one fails load with an error that says so.

A projectile's `visual.trail` and a status's `presentation.particles` take the same handle. Authors compose emitter and light as sibling components on one entity; neither owns the other.

**Thrown effects.** `impact.target.spawnParticles(effect)` throws at the hit's point, along its normal and shot direction, on every peer. A hit with no point, as from script damage, throws at the target's body centre, upward. The place is read before anything leaves the registry, so `despawn` may come first. The reaction `spawnParticles(effect, { at: on.emitter, audience })` throws once at its event's emitter, or once at each contact of a shot's `impact`. `at` is required: install drops a reaction without it. With no `audience` it reaches whom `playSound` would (§12). A throw is dated by the tick and order of its hit or event, never by the frame that drains it, so it repeats at every frame rate. Both name the effect, and each peer resolves the name itself (`networking.md` §Presentation events vs. replicated state).

**Per-entity-type vocabulary convention.** `sdk/lib/entities/fog_volumes.{ts,luau}` and `sdk/lib/entities/lights.{ts,luau}` are instances of the same pattern: each file owns its entity-type's handle wrapper, vocabulary helpers, and presets. `sdk/lib/map_entities.{ts,luau}` is a thin member-query router that delegates to entity-type-specific handle wrappers in `entities/`. Structurally generic utilities (keyframe validation) live in `sdk/lib/util/`. Add new entity types by following this same layout.

**Scripts configure, Rust simulates.** Per-particle `on_tick` callbacks are not supported; the simulation runs in Rust once per rendered frame. Scripts never observe individual particles. Particles are not entities and have no component kind (`entity_model.md` §8); `particle_state` and its `particle` alias are unknown component kinds in the FFI and absent from both SDK type surfaces. The emitter bridge owns spawning; scripts never spawn or remove particles directly.

A particle takes its layer's values at spawn and keeps them, spin included; a rate scale reaches only later spawns. The emitter plays **no part in render-collect culling**. Each billboard is located from *its own* world position and culled against the frame's portal-visible cell set — so a puff that has drifted into a visible cell draws even when its emitter sits behind a wall, and a puff that drifted out is culled even when its emitter is on-screen. (An earlier per-emitter decision dropped drifted-in-view particles; that was a correctness bug.)

**Per-emitter spawn cap:** 4096 concurrent live particles per emitter, enforced at spawn time by the emitter bridge. Overflow spawns are dropped with a rate-limited `log::warn!`. This is not a render-time cap — the billboard pass draws all live sprites from a single frame-sized instance buffer with no per-collection truncation.

**Reaction primitive:** `setEmitterRate` writes `{ scale }`, a multiple of the authored rates (`0` is the inactive state; there is no separate `setEmitterActive`). It is a tag-targeted named primitive in the Rust reaction registry. `setSpinRate` is a mover's alone.

**Gravity scale:** `1` falls at the gravity where the particle is, `0` floats, a negative value rises. World gravity is seeded from worldspawn `initialGravity` and mutable at runtime via `setGravity()`.

### 10.2 Fog Reaction Primitives

Six tag-targeted reaction primitives operate on `FogVolumeComponent`: `setFogDensity`, `setFogGlow`, `setFogEdgeSoftness`, `setFogFalloff`, `setFogParams`, and `setFogAnimation`. Each resolves the reaction tag to a set of entities and applies the change to every matching fog volume.

`setFogParams` is the partial-update path: any subset of `{density, glow, edgeSoftness, falloff, tint, saturation, minBrightness, lightRange}` may be supplied; absent fields are left unchanged. Valid fields are merged in a single component write per target.

**Script-facing keys and naming asymmetries.** The wire/serde layer uses `#[serde(rename_all = "camelCase")]` — script authors use camelCase keys throughout. Two fields have deliberate naming asymmetries between the script surface and the underlying representation:

- `edgeSoftness` (script key) → `edge_softness` (Rust component field)
- `falloff` (script key) → `radial_falloff` (WGSL/wire field)

**Validation.** All invalid inputs emit `log::warn!` before taking effect.

| Field | Constraint | On violation |
|-------|-----------|--------------|
| `density` | `[0, +∞)`, finite | Clamp to `0.0` |
| `glow` | `[0, 1]`, NaN treated as `0.0` | Clamp to range |
| `edgeSoftness` | `[0, +∞)`, finite | Clamp to `0.0` |
| `falloff` | `(0, +∞)`, finite | Drop field (component value preserved) |
| `tint` | each channel `[0, +∞)`, finite | Clamp to `0.0` |
| `saturation` | `[0, +∞)`, finite | Clamp to `0.0` |
| `minBrightness` | `[0, +∞)`, finite | Clamp to `0.0` |
| `lightRange` | `(0, +∞)`, finite | Clamp to `0.001` |

`falloff` is the only field that drops on invalid input rather than clamping — clamping to zero or a small epsilon would silently change shader output in ways that are harder to diagnose than an explicit drop.

**`setFogAnimation`** installs (or, when args is `null`, clears) a `FogAnimation` curve on every target. `FogAnimation` carries four independent channels — `density`, `saturation`, `minBrightness`, and `lightRange` — that share `periodMs`, `phase`, and `playCount`. Any channel may be `null`; at install time the validator rejects an animation that has none of the four curves when `playCount` is finite, since it would have nothing to settle to. Each channel's per-sample validation: `density`, `saturation`, and `minBrightness` accept `[0, +∞)` and clamp negative or non-finite samples to `0.0`; `lightRange` accepts `(0, +∞)` and clamps non-positive or non-finite samples to `0.001` (a `light_range` of zero would collapse the shader's distance term, so the channel cannot pass through zero). An empty curve on any channel is rejected — use `null` to omit a channel. `phase` is normalized into `[0, 1)` via `rem_euclid`; non-finite phase coerces to `null`. `playCount = 0` coerces to `1` (one-shot). On completion of a finite-count animation the bridge writes back each channel's final keyframe as static `density` / `saturation` / `minBrightness` / `lightRange` on the component; channels with `null` curves leave the corresponding component field unchanged.

### 10.2a Emissive Reaction Primitives

Three tag-targeted reaction primitives, `setEmissiveBrightness`, `setEmissiveColor` and `setEmissiveAnimation`, write every matching `emissive_volume`, mirroring the fog primitives (§10.2). Brightness in [0, 1] maps onto the volume's authored min–max; colour channels are linear in [0, 1]. Out-of-range values clamp. No primitive writes min or max: the map owns the range (`resource_management.md` §4.5).

- A brightness write clears a running animation, unlike fog's static setters. A colour write leaves brightness and its animation alone.
- `setEmissiveAnimation` installs a brightness curve, or clears it with args `null`. Clearing holds the last sampled brightness: the script's value, before the flash limiter (`rendering_pipeline.md` §7.8). A finite `playCount` settles on its last sample.
- Installing the curve already running keeps its timing. Any other install restarts from the first sample, including the same curve after a brightness write or a `null` clear in the same drain.
- Scripts, `component` reads and the wire see scripted values; only the presented table is limited.

### 10.3 Mesh Animation

`setAnimationState` is a tag-targeted reaction primitive: it switches each matching mesh entity's animation state by name. States are declared as descriptor data on `components.mesh` — state name → clip name, loop, crossfade, interrupt policy — with a required `defaultState`. The animation runtime plays whatever state is set and never decides transitions: selection logic stays caller-side. Reactions, impact policies, and the enemy behavior graph (`entity_model.md` §7c) all wrap the same engine switch path — an enemy state names the animation state it requests, and an unresolvable name warns and keeps the prior animation rather than aborting.

On a living enemy a script's switch, this one or an impact policy's `playAnim`, is a flinch that always ends, and it does nothing to a staggered one (`entity_model.md` §7c, Pose ownership and stagger). A shot the flinch withholds never counts in `attacksHeldInActivity` (§11).

### 10.4 System Reactions (no entity targets)

One event namespace, two targeting arms (E13 HUD dynamics): entity-targeted
primitives resolve tags and mutate the `EntityRegistry`; **system reactions**
(`playSound`, `spawnParticles`, `rumble`, `flashScreen`, `showDialog` / `openMenu` /
`closeDialog`, `setState`, the text-edit reactions, `vignette`,
`screenShake`, and the game-flow verbs) carry no `tag` (the descriptor's
`tag` is optional; absent = system-targeted). Targeting does not choose an
execution surface. Crossing-, named-event-, and level-fired system reactions
enqueue typed commands for the app-side drain after post-tick events;
audio/input/UI/lifecycle subsystems consume them without threading engine
services into scripting. Their store writes skip that queue and apply at
dispatch (§12, Body order). Trigger `on_fire` /
`on_exit` `setState` writes instead execute in the simulation tick against
the tick-context slot table. Only slot writes have that in-tick trigger
surface: a consequential system reaction that
writes an engine-owned overlay rather than a tick-context slot — the runtime
sentiment verbs and `setFriendlyFire` — drains at frame-end from every source,
trigger fires included, so it lands the next tick with no same-tick visibility.
`setGhostAudio` is another target-less system reaction,
from `postretro/audio`. Like ghost-link handle steps, it applies on the host
at its next tick and replicates (`networking.md` §Current contract).

**Sky control steps.** `control.set(value, { periodMs? })`
ramps from the current value; `control.play({ periodMs })` runs 0 to 1 once and
rests at 0. Both are target-less system reactions, applied on the host at its
next tick. Unlike `setGhostAudio`, each call in a tick starts from what the
last one left. A level load restores start values, and a `set` without
`periodMs` from `levelLoad` lands before the host's first drawn frame; at a
seam, `levelLoad` runs a few frames after the swap. An out-of-range argument
warns and drops that step.

**System steps.** Every system reaction is also a
sequence step, unspread, and does what the same reaction does as a body on the
machine that runs it. On the wire a system step is `{ primitive, args }` with
no `id`, `kind`, `target`, `tag` or `onComplete`; parse rejects a malformed one
in both runtimes, naming the reaction and the step. Steps queued for the
frame-end drain apply there in authored order; a `fire` target's steps apply
after every step of the body that fires it. A step before a `wait` inherits
the fire's context: `at: on.emitter`, dispatch inputs, `audience` and origin.
A step after one reads at its landing and lands per §12 (Steps after a `wait`).

**Ghost-link steps.** `arm`, `disarm`, `setMembers` and `setColorFilter` are
sequenced steps on a `ghostLink` member, host-only, applied at the host's next
tick in call order; on a connected client they do nothing. `setMembers`
changes only the categories it names. `setColorFilter` and `setGhostAudio`
ramp each named field over `periodMs` (default 0) on script time; an omitted
field keeps its value and any ramp in flight. A link's look resolves per
field: floor style, its named style, then `setColorFilter`. An out-of-range or
non-finite argument, a non-boolean `setMembers` field, a call naming no field,
or a `setGhostAudio` leaving `highPassHz` at or above `lowPassHz` warns and
drops that step or reaction.

Crossing watchers (`onStateCrossing`) may return through `setupLevel`'s
manifest or through `ModManifest.crossings`. Mod-global watchers compose into
the active level by the same `levels` selector as reactions.

**State crossings are edge watchers.** The threshold form
`onStateCrossing(ref, { above | below }, fire)` watches one Number slot. The
predicate overload `onStateCrossing(predicate, fire)` watches a Bool predicate
over live store slots: a fluent value such as `read(player.swimming)`, which
lowers to its IR node, or a raw `RuntimeValue`. Both forms observe their initial state
only to arm; an initially satisfied condition does not fire. Thereafter a
predicate fires on a false-to-true transition and re-arms after returning
false. A predicate that cannot bind or does not produce Bool warns and does
not register a watcher. The threshold form retains its existing above/below
edge behavior.

A crossing runs on every machine over that machine's own view, so on the host
it sees only the host's player. A crossing on a mod per-owner slot is rejected
at bind. A per-player edge evaluated on the host is a player event (§12).

Game-flow helpers are system reactions. `loadLevel(map)` carries a map catalog
id and requests a lifecycle load. `restartLevel()` reloads the active map from
the retained catalog id or raw dev path. `returnToFrontend()` is navigation
outside a session: it unloads to the frontend menu and reloads the declared
backdrop if the frontend has one. A host and a connected client refuse it
(Session membership, below). Mods bind `playerDied` to whichever game-flow
policy they want; the engine has no built-in death policy.

`loadLevel` and `restartLevel` are host-only. A connected client drops them
from every source it runs (levelLoad, crossings, UI presses), including before
its connection establishes, leaves its modal stack untouched, and warns once
per firing source and verb. The client still changes level, but only by
following the host's relevel (`networking.md` §Slot lifecycle).

**Save verbs.** `selectCharacter`, `createCharacter`, `deleteCharacter`, `continueRun`, `newRun` and `deleteRun` take a slot index. They are machine-local and run only at the frontend. In a played level and on a connected client each is refused with a warning, changing nothing. A host at its frontend may only Continue its own character's run or start a `newRun`; connected players follow into the level. Once `continueRun` or `newRun` queues its level, later verbs in that reaction are refused. A slot whose file this build cannot read stays occupied; only a delete touches it. `createCharacter` takes its name from `ui.textEntry` when its step fires, so a later step that empties the entry keeps the name. `newRun` needs a selected character and starts with it as it stands, resets run-scoped slots, faction sentiment and live friendly-fire rows, and writes only into an empty slot or that character's own run. A run whose character or level is gone refuses Continue. A failed run load ends the run and returns to the frontend. What each reload restores: §5.

`checkpoint(name)` is a host consequence. Inside a played level on the host or in single player, it makes the named spawn set active and saves (§5). Elsewhere it does nothing. `saveRun()` is the same but for the spawn set: where the player returns does not move. Outside a played level and on a client it does nothing and warns once per reason. Both send each guest their loadout to save.

**Session membership.** `leaveSession()` and `endSession()` change membership
and never navigate. Navigation never changes membership, and the frontend is
outside every session, so a run's end composes the two: `endSession()` then
`returnToFrontend()` runs in every role.

| Role | `leaveSession` | `endSession` | `returnToFrontend` | `ui.quitToMenu` |
|---|---|---|---|---|
| Single-player | no-op | no-op | frontend | frontend |
| Host | warned no-op | end; stays in its level as single-player | refused | end, then frontend |
| Connected client | leave | refused | refused | leave |

Role alone decides what a step does. Single-player no-ops log at debug. A host
warns once per source and verb, naming the membership verbs. A client follows
the rule its tail landings already use (§12, Steps after a `wait`): it warns
once per source and verb when its own input or own state fired a step only its
host can take, and logs at debug when its host fires the same step. A client's
refused `endSession` names `leaveSession`, at the drain and when a landing
drops it. Every refusal latch clears with a role change.

Once a leave lands in the frame-end command drain, the rest of that drain drops
at debug: the drain cannot tell which reaction queued a command, and what
remains belongs to the level being unloaded. Session entry verbs are the one
exception (below). Store writes and grants have already applied at dispatch
(§12, Body order). After a `wait`, a client landing drops the steps after a kept
`leaveSession` at debug. What leave and end do to the connection:
`networking.md` §Slot lifecycle; to a client's store and saves: §5.

**Session entry.** `hostSession()` and `joinSession()` enter a role from
single-player at the frontend. A host reads `session.hostPassword`; a join
reads `session.joinPassword` and `session.joinAddress` (IPv4, port optional).
The two passwords are separate slots, so one typed to join never becomes the
one a game hosts with. In any other role or scene,
or while another press waits, they are refused with a warning and change
nothing. A press made while a left level unloads or an ended host closes waits,
publishing `session.connection` `connecting`, then runs with the address and
password it captured when pressed. A later navigation, load or suspend cancels
it, publishing `offline`. An entry verb after `leaveSession` in one reaction
belongs to the next session, so it survives the drop and defers; a press still
queued when its level unloads survives the unload. With a `saves` block both
need a selected character (§5). Both are machine-local, and
a late joiner skips them (`networking.md` §Role model).

The session facts are client-local, nonpersistent engine slots. Writable:
`session.joinAddress` (seeded at boot from the address the last admitted join
dialed), `session.hostPassword` and `session.joinPassword` (never replicated,
persisted or logged). The host password clears when hosting starts and stays
on `hostFailed`. The join password clears when a host admits the join and
stays through every ending before that, `refusedPassword` included, so the
player can correct it. `--password` seeds the slots no boot endpoint consumed
(`networking.md` §Role model). Readonly: `session.passwordProtected` (true on
a live listen host whose run challenges for a password, since the host
password slot empties once hosting starts), `session.connection` (`offline`, `connecting`,
`waiting`, `playing`), `session.waitReason` (while `waiting`: `host`,
`modDiffers`, `levelDiffers`; else empty) and `session.endCause` (why the last
session or attempt ended: `sessionEnded`, `hostLost`, `connectFailed`,
`refusedMod`, `refusedPassword`, `badAddress`, `hostFailed`; empty until one
does and once the next press starts). Before admission every ending but an
explicit refusal reads `connectFailed`; a client's own leave and a host's own
`endSession` set none. The value lists are append-only data; the mod supplies
the wording.

`openTextEntry(onCommit?, target?)` takes an optional writable String slot the
entry is for, so one screen can hold several fields. Both input paths still
edit `ui.textEntry`: the keyboard opens with it set to the target's text,
commit copies it into the target before `onCommit` fires and empties it, and
cancel empties it and leaves the target as it was. A field whose tree closes
any other way is dropped with its entry.

A button's `onPress` may hold a transaction or a player request, which the host
answers (`ui.md` §4). A name in `onPress` splits into two paths. Ordinary names dispatch through
the named-reaction registry. Reserved `ui.*` values are closed engine actions
intercepted before named-reaction dispatch; they are not reactions a mod
registers. `CLOSE_DIALOG_ACTION` exports the exact wire value
`"ui.closeDialog"` for the "close the active modal" button pattern,
`EXIT_TO_DESKTOP_ACTION` exports `"ui.exitToDesktop"` for UI-initiated clean
shutdown, and `QUIT_TO_MENU_ACTION` exports `"ui.quitToMenu"` for quitting to
the frontend menu, resolved by role (membership table above).

### 10.5 Damage

`applyDamage` is a reaction primitive: applies a damage amount to every resolved target carrying health. Authors reach it as a method on a group or subject token (§12): `npcs(…).damage(n)`, `players().damage(n)`, `on.activators.damage(n)`. Negative or non-finite amounts warn and no-op (no healing path); targets without health warn and skip. There is no imperative script damage/health API — runtime damage flows through reactions; engine systems (weapons, future AI) call the Rust damage chokepoint directly. The death sweep settles brain-bearing NPC deaths (§12, NPC life states). Authored `despawn` controls removal. Brainless entities still report their kills at removal. The player pawn never despawns from damage: HP latches at zero and a one-shot `playerDied` event fires through the reaction system.

**Typed damage.** The verb is `.damage(amount, options?)`, with a damage-type handle as `options.type`; a bad type or an unknown options key drops that reaction at install with a log. Every producer can carry a type — weapon (hitscan, projectiles, splash, NPC ranged attacks and traps), NPC melee attack, mover crush and this verb — and a hit that names none deals the mod's optional `defaultDamageType`, or stays untyped, ×1 on every pool. The one damage chokepoint, for every producer, drains the target's defense layers in order before health (§11, Defense layers). Everything downstream of it counts points dealt, the total drained after type multipliers and resistances: `@impact.amount`, the contributor ledger, kill credit and brain threat. Points dealt and health loss stay finite, capped where a large multiplier would overflow, so the ledger still credits the hit. NPC life-state profiles govern death settlement for declared NPCs. Stateless NPCs use health.

### 10.6 Mover Commands

Map movers are members (§12): `getMapEntities("mover", { tag })`. Each snapshot (`id`, position, tags) is wrapped in a mover handle that builds id-targeted reaction steps. `start`, `stop`, `reverse`, `goToPathNode(node)`, `setSpinRate(rate)`, and `setBlockPolicy(policy)` map to the closed Rust command vocabulary. `setSpinRate(rate)` emits the `moverSetSpinRate` primitive and the `set_spin_rate` command verb. `rate` is a finite target in degrees per second at every author-facing surface; the shared command applier converts it to radians per second. A nonzero target requires the map mover to author a finite, nonzero `spin_axis`; otherwise the command warns and leaves phase unchanged. Zero remains valid for legacy or translation-only movers, but only resets the spin target; use `stop()` to freeze linear motion. The command changes only target rate, so the deterministic driver ramps through signed reversals and toward rest. `setBlockPolicy(policy)` emits `moverSetBlockPolicy` and the `set_block_policy` command verb, changing the mover's host-only collision response (`displace`, `reverse`, `stop`, or `crush`). A client may apply that reaction through the shared applier, but never reads this off-wire field, so its replicated phase is unchanged. Commands are declarative reaction data, not a per-tick script-control path: the deterministic mover driver owns motion every tick.

### 10.7 Trigger Commands

Trigger volumes are members (§12): `getMapEntities("trigger", { tag })` returns trigger handles with snapshot `id`, position, and tags. Switches carry a trigger component and appear here too; a tag convention separates them. Armed state and activation phase remain engine-owned. `arm()` and `disarm()` build closed, entity-targeted sequence steps using the handle ID; `on(event, fire)` binds that volume's edge (§12, Per-member sources). Trigger-event reactions use `on.trigger.arm()` and `on.trigger.disarm()` to target the volume that fired. `on.trigger` is an opaque command-target token, not an entity reference. `armTrigger` fully re-arms — it clears a `once` latch and cancels a running re-arm timer — while `disarmTrigger` blocks future enters without cancelling an exit already paired with an earlier enter. Arming reopens a Touch trigger for players already standing in it; Use still requires a press. Scripts cannot mutate trigger components or poll their runtime state.

### 10.8 Additive Resource Grants

`grantHealth`, `grantResource` and `takeResource` are the reaction registry's path for health and carried counts. They are methods on a group or subject token (§12): `players().grantHealth(amount)` resolves when its command takes effect and credits every seat-bound player once, while `on.activators.grantResource(resource, amount)` in a trigger-event reaction credits only the players that fired that edge. The resource verbs take a `defineResource` handle. A grant stops at the recipient's limit and a take at zero; a take does not restart the refill delay.

These primitives call the one grant chokepoint per resolved recipient. Amounts must be finite author-time numbers; negative amounts are accepted by trigger binding so the chokepoint can warn and no-op consistently across all entry points. A recipient missing the needed `HealthComponent` or `AmmoReserve` warns and is skipped without aborting grants to its siblings. Empty target sets are debug no-ops. A reaction grant needs no impact, so a pickup or healing trigger can grant to any resolved set. The health grant chokepoint refuses revival of a settled stateless brain-bearing body from every path (§12, NPC life states). A source-addressed impact grant on script damage grants nothing, since script damage has no damager (§2, Impact-policy evaluation).

`grantLayer(layer, amount?)` joins `grantHealth` and `grantResource` through the same chokepoint, on the same tokens and on `impact.source`, where the amount may be a Number expression, refilling a defense layer (§11). An omitted amount fills to capacity. A grant evaluates the layer's capacity when it applies, so it sees its body's earlier store writes; the value clamps to that capacity, then the grant adds, and that evaluation stays the entity's last good capacity. A negative amount warns and does nothing; a recipient without that layer warns and is skipped. A grant never restarts the layer's recharge delay; only a hit does. Decided, not yet built: `grantResource` and `takeResource` replace `grantAmmo`, take a resource handle, and stop at its limit; one function decides for every grant whether it would change anything (`items.md` §2).

---

## 11. Typed Command Buffer

**Weapon activation adopter.** Required `primary` and optional `secondary` actions own `trigger`, `recoveryMs`, optional charge tuning, and steps. Weapon-level `fireMode` and `fireRateMs` are rejected. TypeScript and Luau export `activation.shot()` and `activation.wait(ms)` as author-time builders of closed tagged data. Ordinary language composition assembles sequences; no burst opcode, runtime repetition, or retained gameplay closure exists. Programs bind at install and run in the fixed-tick weapon machine, independently of the frame-end reaction scheduler.

`activation.charge` is the only numeric input in this read-only scope: normalized `[0, 1]`, or 1 for an uncharged action. It has no state-store, write, or randomness capability. Shot scales independently multiply damage, range, projectile speed/radius/visual size, knockback speed, and resource cost; omitted scales are 1. A strike scales only damage, `reach`, knockback speed and resource cost. Charge works with ammo, heat, cell, or no resource. A 10× charged shot is authored tuning, not an engine charge rule. Visual size changes neither collision nor splash radius.

Programs contain at most 64 steps and 16 shots, begin/end with a shot, and require positive waits between shots. Durations are finite and at most 60000 ms; only recovery and charge minimum may be zero. Charge requires `press` and minimum ≤ full duration; its optional `interruptedBy` map accepts only the closed interrupt sources, each a boolean (`entity_model.md` §Components, Weapon vocabulary). Waits round up to fixed ticks; total quantized waits cannot exceed 60 seconds. Scale expressions bind only this scope and are bounded to depth 32 / 256 nodes. Damage/knockback scales use `[0, 64]`; other scales use `(0, 64]`. Invalid structure or literals reject content. Checked evaluation preserves non-finite arithmetic and division-by-zero failures, then validates final scaled values and integer ammo conversion before debit. Failure cancels execution and warns once per descriptor/field. Positive ammo cost rounds up; heat/cell costs retain fractions.

Action `sounds.fire` / `sounds.impact` override weapon defaults. Action `emits.activate` / `emits.impact` dispatch alongside the built-in address at the same captured emitter; aliases must be nonempty, at most 256 UTF-8 bytes, and differ from that address. Each shot dispatches activate once; impact aggregates that shot's contacts per tick. Originating action and effective sounds survive delayed projectile contacts (`audio.md` §4).

**Authored behavior crosses the FFI as data, never as a retained function.** A closed vocabulary is not a small one. The engine owns the evaluator; the author owns a description the evaluator runs. Expressiveness comes from how rich the vocabulary is, not from shipping code the engine executes at runtime — cf. shader graphs, SQL, GraphQL, the WebGPU command encoder, all arbitrarily expressive yet closed.

**The mechanism.** At load time the author calls an engine-provided builder API. Calling it looks like writing a function, but it does not produce one — it constructs a **typed, serializable IR**: a tree of closed-vocabulary opcodes whose leaf nodes reference engine-provided inputs by name. That IR crosses the FFI as plain data. The VM drops; Rust owns the IR and a **total evaluator** that binds the named input leaves to live state and evaluates the tree each tick. The author thus expresses behavior that depends on live state — `boost = f(speed, charges, grounded)` — with no retained closure and no live VM.

**Reactive graph, compiled not run.** The builder API mirrors Vue's composition API: named sources composed into derived values and effects. But the graph compiles to IR that Rust evaluates each tick — it never runs in JS. The consequences:

- no `.value` — a reference builds an input leaf, never reads a value;
- `if`/`&&` over a reference collapses to a constant at author time, so a condition is a deferred `select`, not a branch;
- a derived value is an IR subtree, not a cached cell.

**This generalizes patterns already in the engine.** Two existing instances:

- **Reactions** cross the FFI as `{name, JSON args}` and dispatch to a Rust handler keyed by name (§10). A reaction is a one-instruction command buffer: a single opcode plus its serialized arguments.
- **Light/fog animation** crosses as keyframe sample arrays (`FogAnimation` channels, §10.2; keyframe utilities, §7) and is evaluated by a Rust/WGSL sampler each frame. The authored curve is data; the engine owns the sampler.

The typed command buffer is the shape these already take, extended from a fixed opcode to a vocabulary of composable ones.

**Ownership split — nouns vs. verbs.** The engine owns the nouns (entity components, store slots) and the evaluator; the author owns the verbs — behavior expressed as IR the evaluator runs. Authored *policy* lives here: how fast shields recharge (fast like Halo, slow like Borderlands), elemental damage interactions, derived display values. The engine ships the component and its per-tick system; the author ships the policy as data and command buffers. Health and shield policy join movement (`movement.md` §2) as candidate adopters.

**Defense layers** draw that line for damage. Shields and armor are one engine noun: a stack of author-named layers that drain before health. The engine owns each layer's value, the drain order and the per-tick recharge step. The author owns the vocabulary (mod-registered damage types and layer kinds, §2), a mod-wide type × pool-kind matrix, pool-scoped resistances (a layer's resist scales that layer only, health's resist health only) and each layer parameter (Adopters, below). Two rules are deliberate exceptions to §1's taste rule, each a Borderlands-correct default a novice can use untouched: delay-then-rate recharge, and spillover that passes on only the raw remainder a layer could not absorb, so a type's bonus never carries past the pool it targets. Each grows along a named axis, authored recharge shape and overflow, whose extensions default to the engine rule. A per-entity read of a layer the entity lacks (`impact.target.defense(h)`, a brain guard's `defense(h)`, the overlay's `entity.defense(h)`) reads 0 / 0. A capacity-0 layer is present at 0 / 0: every hit skips it, and the overlay's hide-at-full counts it as full.

**The named-state surface is the binding namespace.** The evaluator binds leaf nodes to live state by name. Those named leaves are the engine's addressable state — entity component fields and global store slots (the mod state store). A command buffer reads an input like `timeSinceDamage` and writes an output like `player.shield` by name; the store is the namespace it binds against, and the same names the UI projects. Entity components (nouns), store slots (named state), command buffers (verbs), and reactions (one-instruction buffers) are one architecture: declare as data, Rust evaluates, the VM drops.

> **Invariant — the evaluator is engine-owned.** Authors never ship code the engine executes at runtime. Behavior crosses as a typed command buffer. This is the durable form of "scripts declare, Rust executes" (§1) for behavior that depends on live state.

**Preserves the two hard rules.** The VM still drops after load (§1, §2) — the IR is plain data that outlives it, so no live VM is needed at tick time. The vocabulary still arrives through generated typedefs (§7): builder opcodes are registered like any primitive and emitted into `postretro.d.ts` / `postretro.d.luau`.

**IR substrate.** Two value types: number (`f32`) and boolean. No string type. An identity compared in the IR (an attack mode, say) binds as an engine-interned number; its name stays the identity on every author and data surface. Numbers are game-wide and append-only, so a hot reload never renumbers an installed name. The number is never authored, persisted or carried, follows host interning in co-op, and an undeclared name fails install. Two-phase evaluator: **bind** (once — type-checks the tree against a static type table, resolves named inputs and outputs to scope-provided handles) and **eval** (per tick — pure, total, bounded; zero heap allocation during the value-computing pass). Names bind through a pluggable **scope abstraction**, not a hardwired global namespace: the mod state store is one scope, a movement-local input set is another, an enemy brain's fact namespace is a third. A movement scope binds engine-internal inputs engine-side without routing through the script-facing slot table — the `entity_model.md` §7b invariant holds by construction. Write-path capability is a bind-time scope decision: engine-capability scopes bypass readonly for engine-owned slots; script-capability scopes are readonly-gated — mirroring the store's existing engine-bypass vs script-gated write split. The IR envelope carries an exact-match version epoch validated at load. Unsupported versions are ignored with a warning and the adopter falls back to its native behavior. This shares one epoch story with the state-store persist format and the deferred `setState` IR — not three separate schemes. Adopt full semver only if a persisted behavior format needs encoded compatibility ranges or migrations.

**Node constraints — determinism and totality.** Every node must be **pure, total, and bounded**:

- No wall-clock, no unseeded RNG, no unbounded loops, no per-eval heap allocation.
- Guaranteed termination. Turing-incompleteness is a feature, not a limitation.
- A request for a `while` / unbounded-loop node is the signal the design is drifting back toward a forbidden runtime expression language — reject it.

Ordinary evaluation totalizes division by zero and non-finite arithmetic to zero. Activation scaling uses the same bounded walk with checked failure evidence, so numeric faults cancel a shot even when later arithmetic would produce a valid scale. Other adopters retain their existing totalization semantics.

Start the node set minimal: named-input leaves, arithmetic, `clamp`, `lerp`, `select(cond, a, b)`, comparisons. Add richer or stateful nodes only when a concrete use case demands one. Prefer a field on the named thing over a condition comparing its identity.

**The typedef is the contract.** The generated `.d.ts` / `.d.luau` (§7) *is* the vocabulary — and therefore the documentation of its limits. If a node is not in the typedef the author cannot type it, so the boundary is clear by construction. No separate "what's allowed" list to drift out of sync.

**Author-facing naming.** Scripts see the vocabulary as the `runtime` namespace — one builder per opcode, `read(name | ref)` for an input leaf — and the emitted union type `RuntimeValue`. Builder operands accept bare state references and number/boolean literals. State references auto-wrap into input nodes; literals auto-wrap into constant nodes. SDK naming rule: `State` in a name means stored (slots, `StateValue`); `Runtime` means computed by the engine, never stored. Rust internals keep the IR names (`IrNode`, `BakedIr`); the adopting plan's boundary inventory records the mapping.

**Adopters.** This is a cross-cutting engine pattern, adopted incrementally rather than all at once.

- **Movement** — the first adopter: authored movement policy over a movement-local scope.
- **Impact policies** — authored hit policy over an entity/impact scope, including writes to per-entity numeric state fields.
- **Enemy behavior graphs** — authored transition guards over a brain scope, and authored target candidacy over a candidate scope (`entity_model.md` §7c). Both are read-only: neither resolves any output.
  - The **brain scope** pairs a fixed table of engine-computed facts about the evaluating enemy and its selected target (target presence and distance, whether the target is hostile and whether it is nav-reachable, the target's health and whether its death latch has fired, the enemy's distance from its home anchor, time in state, attack cooldown, damage and sight recency, `distanceToLastKnown` with a no-memory sentinel, `damageBearing` meaningful only while damage is recent and its source is known, whether the latest damaging hit supplied a spatial source, whether this is a decide tick (`acquisitionDue`), own health) with the same per-entity state fields impact policies write. Facts are no longer only target-relative — home-anchor distance and damage provenance are about the enemy's relation to the world. The table is append-only: new facts extend it at the tail, never reorder.
  - **Attack turn facts:** `hasAttackTurn` in the fixed table (a turn is held, for any attack), and the named reads `attackTurnHeld(attack)` and `attackTurnFree(attack)`, free Bool functions beside `state(name)` and `defense(layer)` whose argument is checked against the archetype's attacks at load. Each fact means one thing wherever a guard reads it; none depends on the active path. Decided, not yet built: both named reads take attack handles. `animationDone` follows `hasAttackTurn`. It is entity-wide, not scope-relative: true from the tick after the path's non-looping clip reaches its duration, false on a loop (`entity_model.md` §7c, Clip-timed attacks). `activityRoll` (uniform in [0, 1)) and `damageInActivity` follow `animationDone`. Like time in state, both are scope-relative and span a pose. `awareness` follows them: the NPC's highest awareness of any candidate, 0 to 1, and 1 with a target.
  - **Equipment facts:** the named reads `carries(weapon)` and `wields(weapon)`, Bool functions on the attack-turn path, take a weapon handle; a weapon none of the archetype's sets lists, or without sets none of its attacks names, fails load. `wields` is true only once the weapon is fully raised, or while a built-in weapon is carried. An activity's own action may be `wield`, which starts a switch once per entry (`entity_model.md` §7c, Equipment and switching).
  - **Fire facts:** `targetVisible` is the eye's shared, debounced sight verdict, the one the fire gate also reads. `attacksFiredInActivity` counts successful attack fires since the evaluated activity was entered; it is scope-relative and host-only, and a fire shows on the next tick's guard refresh. The fire gate also tests the gun's near path, a test `targetVisible` does not include, so `targetVisible` can read true while every shot is held (`entity_model.md` §7c, Sight sees movers). `attacksHeldInActivity` sits beside `attacksFiredInActivity`, scoped, refreshed and host-only alike, and counts shots the near path held. Each held shot counts once: a whiffed clip moment, a skipped burst shot, or an attack with no clip moment (or one its clip cannot time) when it becomes held and again at each activity entry while still held, never per tick. Holds are per attack: each attack's hold counts once per nesting depth and ends only on that attack's own launched shot. An eye-gate failure, a missing muzzle, a shot withheld while not aiming and an obstacle past the near distance count nothing.
  - The **candidate scope** is a second scope over its own fixed fact table, resolved against a *different* entity than the one evaluating — refreshed per (enemy, candidate) pair during a ranking scan. It is the only per-pair context over a fixed fact table: any enemy × candidate relation that reduces to a number or a boolean belongs there as a fact, not as new per-pair storage on the brain.
- **Player assist** (the scope, its value-free twin, host pair evaluation and the host accumulator that consumes them are built) — authored per-pair values over an **interaction-pair scope** (`scripting-core` `ir/pair_scope.rs`), a second per-pair context with two roles, actor and subject, over player sides rather than a fixed fact table. The consumer supplies the role tokens and side kinds, so a later hold-to-interact reuses the scope; assist binds `assist.helper` and `assist.target` (§12). Each side reads engine per-player slots, its seat's per-owner store values and `inLifeState`; global store values read as everywhere. No per-entity state, local-only player slot or assist progress slot is readable, and the `@pair.` prefix is reserved for facts about the pair itself and holds no names. Only the host evaluates it; clients receive results and never evaluate pair IR.
- **Defense layers** — each layer parameter (capacity, recharge delay and rate, a resist value) is a literal or a Number expression over global store values, the entity's own per-entity state and, on the player entity only, its seat's per-owner values. A parameter changes by derivation, never by a write verb: leveling and gear raise a store slot the expression reads, so persistence and co-op stay single-source. Only the host evaluates. A literal binds to a constant and never evaluates per tick. At tick start, before that tick's hits, an expression that reads only global slots and constants evaluates once per descriptor and field, and every entity of that descriptor takes the result, so its cost scales with descriptors, not entities; one that reads the entity's own state or a per-owner value evaluates per entity. Spawn, seat bind, respawn, the join seed and grants evaluate on demand, per entity and unshared, so each sees the store as it stands; a per-owner read on a pawn whose seat has not bound keeps the value in force without faulting. A hot reload rebinds, re-arming the fault warnings, and evaluates nothing itself: its first evaluation is the next tick start. Results clamp into the literal ranges. A fault, a non-finite result included, keeps each entity's own last good value and warns once per descriptor and field, unlike assist's fall to zero, which would clamp a live layer empty.
  - An equipment set's capacity override is a named exception to "a parameter changes by derivation, never by a write verb". A set is a selection, as a placement's archetype is, and `equip` re-selects; it writes no parameter. The derivation path stays the expert route.
- **Carried limits** (decided, not yet built) — a resource's `max` and `refill`, `health.max`, `inventory.slots`, and give and cost amounts, under the defense-layer rules (`items.md` §1).
- **Weapon speed** — a player or NPC descriptor's `weaponSpeed.switch`, `weaponSpeed.reload` and `weaponSpeed.attack`, each a literal or a Number expression under the defense-layer rules: scope, refusals, evaluation times and faults. A hot reload differs: it re-evaluates at the commit, not at the next tick start. A speed is 1 until its first good value. The expression never reaches a client, because it may read host-local slots; a client receives only its own pawn's evaluated switch and attack speeds. What a speed does: `entity_model.md` §Components (Weapon speed).
- **Widget values and conditions** — a UI tree's Bool and Number expressions, over store and engine slots as the local player sees them (`ui.md` §3). Each machine evaluates its own. They bind once the tree's slots exist, after parsing, and a failed bind drops that tree alone.

  Each scope has two implementations sharing one name-resolution rule — a value-free one both descriptor parsers bind against at declaration time, so a bad expression is a parse error naming the authored path, and a live one the tick refreshes. The interaction-pair scope's value-free twin binds after parsing instead, where a mod's store schemas and life-state names meet before commit on first load and on reload, because its expressions read per-owner store values the parsers never see; a rejection still fails loading with the authored key path. The SDK ships pre-wrapped input leaves for each fixed namespace plus a builder for per-entity state leaves, so an expression reads as one over named facts rather than hand-built IR.

Both fixed fact tables are **append-only**: a name's position in the table is its runtime read handle, so an insertion or reorder silently re-points every bound program.

Per-entity state fields are the composition seam between adopters: an impact policy writes one, a behavior guard reads it, and neither names the other. That seam is same-entity by construction — per-entity-state writes target the entity an impact landed on, so writer and reader are always the same entity. Component writes are broader: source-addressed resource grants, and (decided, not yet built) source-addressed life-state sets, may write the damager. Marking entity A's per-entity state for entity B's expression to read is not expressible today, and a scope that needs it must settle that write path first.

---

## 12. Reaction Dispatch Model

**A reaction is a named, sourceless, deferred effect bundle.** `defineReaction(name?, body)` returns plain descriptor data (§10, §11); the bundle has no knowledge of what fires it. `name` is the bundle's **dispatch address** — the string a firing source names to run it — *not* the event it reacts to. Addressing is many-to-one: several reactions may share an address, and firing that address runs all of them (five `defineReaction("levelLoad", …)` in one script all fire at load). `"levelLoad"` is the world-sourced special case — a reserved address the engine auto-fires once after level install; it reads like "react to levelLoad" but means "everything addressed `levelLoad` runs now."

**Body shapes.** A body is one primitive, a `{ sequence }` or `{ progress }`. An array, plain or returned from the tracer, is SDK sugar for `{ sequence }`: it may hold `wait` and `fire`; nested arrays flatten at any depth, in `sequence` lists too; an empty array, Luau's empty table included, is an inert empty sequence. A non-step entry in a list — `progress`, a nested `{ sequence }`, a reaction handle, a runtime value, `onComplete`, a missing entry — throws at author time naming `defineReaction`, with identical messages in both runtimes, and fails TS compilation. A whole body of no known shape (a misspelled key, TypeScript `{}`) passes through, and the manifest parser skips that one reaction with a warning. Arrays lower in the SDK, so the manifest carries only sequences.

**Explicit names are required only for out-of-script referrers.** When the only thing that fires a reaction lives in the same script, reference the const handle directly. Omit the name; `defineReaction` derives a body-hashed id, and the const *is* the identity. An explicit string name is load-bearing only when a referrer cannot hold a reference. Two cases: a map brush KVP such as `on_fire`/`on_exit` (a literal string authored across the FFI), and cross-runtime TS↔Luau agreement (the derived id differs per runtime — §7). Pulling causality into script — binding through a trigger member's `on` rather than a brush KVP — collapses the name to an implementation detail.

**A dispatch source is a call site; the reaction is the callee.** Each event type publishes a typed **dispatch scope** — the ephemeral inputs that exist *because* this fire happened. A reaction that reads those inputs is *typed by the scope it requires*; a source accepts a reaction iff its scope satisfies the reaction's used inputs. This is the §11 `resolve_input` binding contract lifted into the SDK type system.

| Event type | Source spelling | Params type | Published inputs |
|---|---|---|---|
| **levelLoad** | engine auto-fire (`"levelLoad"` address) | *(none)* — `Reaction<{}>` | — |
| **crossing** | `onStateCrossing(ref, cond, [r])` | `CrossingParams` | `rising: Bool` |
| **trigger event** | `t.on("enter" \| "exit", [r])` on a trigger member; `defineTriggerEvent({ tag, … })` in the mod manifest; both return through a `triggerEvents` manifest key | `TriggerEventParams` | `activators`, `trigger` opaque command-target tokens; `occupancy: Number` |
| **teleport event** | `t.on("teleport", [r])` on a teleporter member, returned through a `teleportEvents` manifest key; brush `on_teleport` | `TeleportEventParams` | `activators`, `teleporter` opaque command-target tokens; no `occupancy` |
| **seam event** | `s.on("arrive" \| "waiting" \| "ready" \| "cancelled", [r])` on a seam member, returned through a `seamEvents` manifest key; brush `on_arrive`, `on_waiting`, `on_ready`, `on_cancelled` | `SeamEventParams` | `activators`, `seam` opaque command-target tokens; no `occupancy` |
| **item event** | `s.on("taken", [r])` on an item point member, returned through an `itemEvents` manifest key; the point's `on_taken` | `ItemTakenParams` | `activators`, `itemSpawn` opaque command-target tokens; no `occupancy` |
| **named gameplay event** | weapon, reload, impact, enemy, movement and mover event addresses | `EmitterParams` | `emitter` opaque sound-anchor token |
| **weapon clip event** | `emits` on an event of a weapon's `clips.view` entry | `EmitterParams` | `emitter`, at the pawn |
| **player event** | `players().on(becomes \| ceases(cond), [r], options?)`; discrete `assistReceived()` / `assistGiven()` / `pickedUp(item?)` / `shotFired(weapon?)` / `transacted(transaction?)` / `refused(transaction \| item?)` / `requested(request, { when? })`; returned through a `playerEvents` manifest key | `PlayerEventParams` | `player` opaque command-target and owner token |
| **tick** *(accumulators only)* | number slot schema `accumulate` tracer | `TickParams` | `dt: Number` |

**Two kinds of parameter, one spelling each.**

- *Author-time* — a value the author picks before the customs-gate. A plain JS factory returning a descriptor: `const p = (side) => defineReaction(seq([…]))`. Baked to frozen literals; the engine never learns it was parameterized. **Not an engine concept** — adding one would violate §1's "closed vocabulary, not shipped code." Do not fold the factory into `defineReaction`.
- *Dispatch-time* — a value known only when a source fires. The body is an IR template with named input holes (§11) that the firing source fills. Spelled through an **author-time tracer** such as `defineReaction((on: CrossingParams) => … on.rising …)`. The tracer runs once while the script declares data; no callback survives and the VM still drops (§1, §2). Every tracer receives the same frozen merged params object. Exported params types narrow that object to the inputs legal for the authoring site. The values are IR nodes, so scripts compose them with runtime builders rather than plain arithmetic.

**Ephemeral dispatch context vs. ambient refs.** Params carry only values that exist because this source fired. Persistent values — store slots, engine-owned readonly refs, and player state — remain ambient and are read through their own refs (§5). Ambient refs compose with ephemeral inputs but do not enlarge a reaction's dispatch scope. This keeps scopes small and keeps zero-param reactions (`Reaction<{}>`) fireable from every source, including `levelLoad`. The one exception is an owner-addressed read of a per-owner slot (`ref.byPlayer(token)`): it binds an ambient slot against an ephemeral owner token, so it *does* enlarge the scope and cannot appear in a sourceless reaction — a per-owner value has no meaning without an owner.

**Scope enforcement has two gates.** Author-facing types prevent a scoped reaction from being treated as sourceless. At install, binding rejects input names outside that site's vocabulary. At dispatch sites shared by several sources, a source runs a reaction only when it publishes every ephemeral input the program reads. A mismatch skips that reaction and warns once for the program/source pair; it never evaluates with missing or stale values. Luau relies on these engine gates.

**Crossings publish direction as a boolean.** Threshold and Bool-IR predicate crossings publish `CrossingParams.rising`. Threshold form reports the watched value's direction; predicate form reports the condition transition (`false` to `true` is rising). A source with `edge: "both"` fires on both transitions and publishes the actual direction. A single-edge source still publishes its authored sense. Persistent watched values remain ambient refs; the crossing does not publish threshold or value snapshots.

**Per-tick is accumulator-only.** There is no bare per-tick reaction source. A Number slot may declare `accumulate: (t: TickParams) => delta`; the engine adds that delta each authoritative tick and clamps the result to the slot's declared range. `TickParams.dt` is available only to this schema tracer, never to `defineReaction`. A bare `onTick` reaction is added only if a concrete case blocks on it.

**Trigger-event params have two channels.** `activators` and `trigger` are opaque command-target tokens. They are legal only in trigger-event reactions, `activators` in teleport events too; other sources publish their own tokens (`emitter` and `player`, below). `on.activators` targets the fire's activators (verbs: Entity addressing, below); `on.trigger` carries `arm` and `disarm` and targets the firing volume. `occupancy` is a numeric runtime input: the effective occupant count at the enter or exit fire. It composes through `runtime` like other numeric inputs. Trigger events publish only `enter` and `exit`; occupancy-based conditions use crossings over the `occupancy` family (§5).

**Teleport events.** The host fires a teleporter's `teleport` once per pawn per authoritative teleport, never from prediction or replay, dispatched inside the tick after every pawn has moved, so a disarm it queues governs the very next tick, even within one catch-up frame. `on.activators` resolves to the teleported player; `on.teleporter` carries `arm` and `disarm` for the teleporter that fired. Install drops, with a warning, a bound reaction that reads an input the event does not publish, `occupancy` and `on.trigger` included. A brush's `on_teleport` KVP names a reaction as `on_fire` does. Teleporter `arm` and `disarm`, from a member step, a named primitive or the token, queue in listed order and apply on the host only, at the start of its next movement tick, before the firing test (`movement.md` §6, Teleport). On a connected client they are dropped by the shared role predicate below, whatever path issued them.

**Item events.** The host fires `taken` once per take from an item point, in the tick's touch stage, after every take of that tick has given and settled. `on.activators` is the taker, for an item that `credits` everyone too; `on.itemSpawn` carries `fire`. The point's `on_taken` runs first, then the script's bindings. A refusal fires nothing, and neither does a dropped weapon, which has no point. Binding rules are a teleport's. An item its own event puts back is judged on the next tick (`items.md` §3).

**Named gameplay events publish an emitter token.** Weapon, reload, impact, enemy, movement and mover event sources publish `emitter` in their dispatch scope. `emitter` is an opaque token like `activators`, legal only as the `at` of `playSound` and `spawnParticles`: `playSound(sound, { bus, at: on.emitter })` plays at that event's anchor (`audio.md` §4), and `spawnParticles` throws there (§10.1). `at` accepts nothing but the token, so no Vec3 value type enters the IR; the token resolves against the firing source's emitter on the app drain, never in IR. A reaction that reads it is scoped. A source that publishes no emitter (`levelLoad`, crossings, trigger events, deaths, completion follow-ups) skips it, warning once per source and sound or effect, and never plays it dry. Install drops, and logs, a reaction whose `at` is anything other than the token, one that pairs `at` with a bus other than SFX, one that reads the token after a `wait`, and one whose `fire` step targets a reaction that reads it — `fire` dispatches with no emitter. Omitting `at` plays a sound unpositioned on the named bus; a throw without it is dropped at install.

**Entity addressing: members, groups, subject tokens.** The addressing form follows whether a kind's membership can change after install. Every SDK command is a method on its target, and each target carries exactly the verbs its kind supports.

| Target | Form | Verbs |
|---|---|---|
| mover member | `getMapEntities("mover")` | `start`, `stop`, `reverse`, `goToPathNode`, `setSpinRate`, `setBlockPolicy` |
| light member | `getMapEntities("light")` | `pulse`, `fade`, `flicker`, `colorShift`, `sweep` |
| fog member | `getMapEntities("fog")` | `pulse`, `fade`, `flicker`, `pulseSaturation`, `fadeSaturation` |
| emissive member | `getMapEntities("emissive")` | `pulse`, `fade`, `flicker`; values are brightness in [0, 1] |
| trigger member | `getMapEntities("trigger")` | `arm`, `disarm`, `on` |
| teleporter member | `getMapEntities("teleporter")` | `arm`, `disarm`, `on("teleport", …)` |
| seam member | `getMapEntities("seam")` | `arm`, `disarm`, `on(event, …)` |
| ghost link member | `getMapEntities("ghostLink")` | `arm`, `disarm`, `setMembers`, `setColorFilter` |
| spawner member | `getMapEntities("spawner")` | `fire`; snapshot adds `spawnedTags` |
| item point member | `getMapEntities("itemSpawn")` | `fire`, `on("taken", …)` |
| trap member | `getMapEntities("trap")` | `fire`, `start({ intervalMs?, phaseMs? })`, `stop` |
| attack pool member | `getMapEntities("attackPool")` | `start` (also re-assigns while running), `stop` |
| emitter member | `getMapEntities("emitter")` | none; snapshot only |
| NPC group | `npcs({ tag? })` | `update`, `damage`, `applyStatus`, `clearStatus`, `on(entersLifeState(name), fire)`, `equip(set)`, `wield(weapon)` |
| player group | `players()` | `damage`, `grantHealth`, `grantResource`, `takeResource`, `grantLayer`, `applyStatus`, `clearStatus`, `addSlot`, `setLifeState`, `respawn` |
| activators token | `on.activators` | `damage`, `grantHealth`, `grantResource`, `takeResource`, `grantLayer`, `applyStatus`, `clearStatus`, `addSlot`, `setLifeState`, `respawn` |
| trigger token | `on.trigger` | `arm`, `disarm` |
| teleporter token | `on.teleporter` | `arm`, `disarm` |
| seam token | `on.seam` | `arm`, `disarm` |
| item point token | `on.itemSpawn` | `fire` |
| player token | `on.player` | `damage`, `grantHealth`, `grantResource`, `takeResource`, `grantLayer`, `applyStatus`, `clearStatus`, `addSlot`, `setLifeState`, `respawn` |

- **Members.** `getMapEntities(kind, { tag? })` returns the map-placed instances of one kind, in authored map order, as an array the author inspects in JS. No match returns an empty array; an unknown kind (`npc`, `transform`) fails to compile in TS and raises in Luau.
  - Handle methods bake the instance id into steps, returned as step arrays that nest unspread in a body or sequence. A stale id warn-skips at dispatch, generation-checked.
  - Membership is fixed at install. Members are the only form the build-time light pass sees, and the only form that allows per-member authored arguments, because the IR has no iteration. Members never convert to groups.
  - An area light is a light member: its `lightType` reads `"Area"`, `falloffModel` `"InverseSquared"`, `position` its emitting faces' area-weighted centroid and `falloffRange` its resolved reach. `sweep` on it is refused with `InvalidArgument`. Every light but a dynamic spot will refuse one the same way (decided, not yet built); the build's light membership must refuse the same steps, or it bakes a light for an animation that never runs. A tagged or group `setLightAnimation` checks every target before writing any, so one refused target leaves every target unchanged and captures nothing to replicate.
  - The query keeps map placements and entities with no spawn provenance, for every kind. A light, emitter or other instance carried by a runtime spawn or a player pawn never appears.
  - Callable in a level's data script (module evaluation or `setupLevel`); in a mod start script it raises (§3). Mod-global definitions therefore cannot name map entities, except through trigger-event rules (below).
  - A spawner member's `fire()` spawns one batch from that spawner only, never from a sibling sharing its tag — on named dispatch, after a `wait`, and in a trigger's tick. Two `fire()` steps spawn two batches; steps are not deduplicated.
  - A trap member's `fire()` runs one execution and is dropped while one runs (`entity_model.md` §Components), so two `fire()` steps with no `wait` between give one. `start` on a running trap is a no-op. Its options apply to that run only; a `start` without them, or a field it omits, takes the authored value. Interval rounds up to whole ticks as `wait` does, minimum one; phase rounds up with no floor, so phase 0 fires on the start tick. A request issued during a tick before the trap stage — a trigger- or teleport-bound step — acts on that tick. Every other request latches to the next authoritative tick: player-event-bound steps, named and `levelLoad` dispatch, post-`wait` steps, and `start_on_spawn`, the install's first request. On a tick, latched requests apply first, then the tick's own, each in issue order, all before the due check.
- **Map groups.** `getMapGroups(name)` returns every map group with that name, nested ones included, in map order (`build_pipeline.md` §Map groups gives the name rule). Each answers `getMapEntities(kind, { tag? })` with the members anywhere inside it and none outside.
  - The copy is what a script repeats over, so it is what a script holds. One loop wires every copy, and a missing group has nothing to call, so a script never falls back to the whole map.
  - The member rules apply: fixed at install, a plain array, level scripts only. A group holding nothing a kind answers is not returned; the build warns when a name returns nothing.
  - The build and the level answer alike for map lights and for every member kind the build answers (§2, Compile-time light membership), else a copy's baked lamp stays dark.
  - A map group is not a group below: its members are known, and it carries no verbs of its own.
- **Groups.** Nouns for kinds whose membership changes: `npcs({ tag? })` and `players()`.
  - `npc` resolves brain-bearing entities minus any player pawn (seat-bound, or the local pawn): a brained pawn is a player, never an NPC. Faction sentiment plays no part; hostility is relational, never a kind.
  - `player` resolves seat-bound pawns plus the marked local pawn, so single player always reaches its own pawn. A disconnect hold clears the seat binding, so a held player's pawn resolves to nothing until reclaim.
  - `tag`, when present, keeps only entities carrying it. Resolution walks registry slots in order, so identical registry histories give identical match orders, slot reuse included. One chokepoint resolves groups for named dispatch, scheduled steps and trigger ticks.
  - A group is opaque, with no members and no length. TS types expose neither; in Luau a frozen metatable makes `#g`, `g[1]` and `g.length` raise.
  - Each verb returns one descriptor carrying `kind` and the optional `tag`. It is legal as a reaction body and, unspread, as a sequence entry anywhere — including after a `wait`, where it resolves against whoever exists when the step runs. Zero matches is a debug no-op.
  - **Role check.** Group commands apply on host and single player only, decided by one predicate shared with owner-slot writes. On a connected client they apply nothing — not even to the client's own pawn — and log nothing above debug, because every machine runs the same reactions. Member steps in the same reaction still apply on the client: map members resolve on every machine from its local install. The exceptions apply on the host only, whatever path issues them: teleporter `arm` and `disarm`, because their armed state replicates; spawner `fire`, because spawns are host-authoritative; and every trap step, before the first `wait` too, because traps fire only on the host (`networking.md` §Current contract). After a `wait`, a client lands only machine-local steps; every other step runs on the host only (Steps after a `wait`, below). A light, fog, or emitter change from a host-only step, or any change to a networked entity's light or emitter, still reaches clients as replicated state (`networking.md` §Current contract).
  - **Equipment steps.** `npcs(…).equip(set)` replaces each subject's carried equipment with the set's; `npcs(…).wield(weapon)` starts the same switch a graph `wield` does. Both are host-only, queue, and apply at the next tick's start in reaction order, ahead of that tick's impact phases and AI; on that tick the step wins over the subject's graph. A subject lacking the set or the weapon warns and is skipped; one whose death has settled, or one without life states that is dead when the step applies, is skipped silently, while a down or held one is reached. A wield then an equip reaching one subject in one drain ends with the hand the equip alone would leave, though the wield's lower still cancels the outgoing burst. Contract: `entity_model.md` §2 (Equipment sets), §7c (Equipment and switching).
- **Subject tokens.** The entity a fire is about: `on.activators`, `on.trigger`, `on.teleporter` for teleport events, `on.itemSpawn` for item events (above), and `on.player` for player events (below). Each verb returns one descriptor usable as a reaction body or, unspread, as a sequence entry. Legal only before any `wait`, because the fire context does not survive it; install drops a reaction that reads one after a `wait`, with an error naming it.
- **Presentation audience.** The six presentation builders (`playSound`, `spawnParticles`, `rumble`, `flashScreen`, `vignette`, `screenShake`) and the two that open a menu (`openMenu`, `showDialog`) take an optional `audience`: a subject token in the reaction's scope (`on.activators`; `on.trigger`, meaning the players inside that volume; `on.player`) or `"everyone"`. A token scopes the reaction like any token read, so TS types and install reject it under a source that does not publish it, and a shared named-event site skips it with one warning. Install drops a reaction whose step after a `wait`, its own or a `fire` target's, reads an audience token. `"everyone"` names no subject: it survives a wait and routes as the same step does before it. Defaults and delivery follow the fire's origin (`networking.md` §Presentation events vs. replicated state). A weapon clip event ignores `audience`: it presents on its own player's machine alone. Hosted trigger bindings warn at install when `closeDialog` or text/cell verbs are reachable, including through `fire`, `wait` and completion follow-ups; they still run only on the host. A menu reached through a `fire` or a completion follow-up warns too unless it names `"everyone"`, since it has no subject left to open for. Single-player and connected-client installs do not emit that warning.

**Steps after a `wait`.** A wait changes when a step lands, never who sees or hears it. One `ReactionScheduler` runs on every machine. Each instance carries its fire's origin, source class and clock, and keys by class and clock: fires of one reaction under one class and clock share an instance, and fires under different ones never absorb each other. A `fire` target takes the class and clock of the body that fires it.

| Class | Sources | Clock |
|---|---|---|
| Host-only: parks on the host | trigger, teleport, player event, mover, NPC, death, kill-progress threshold, any other host drain with no subject | the host's |
| Host-mirrored: the host decides, each machine fires | `levelLoad`; crossings reading only shared slots; weapon events, NPC shots and observer cues | `levelLoad`: host timeline; the rest: each machine's own |
| Own-state: each machine fires for its own player | crossings reading any own, owner-private or local slot; movement events; UI presses | each machine's own |
| Clip mark: one machine fires for its own player | weapon clip events | that machine's own |

- **Clip marks only present.** A weapon clip event's reaction runs only the six presentation builders, `wait` and `fire`. Its emitter is the pawn, so a `spawnParticles` there throws from the player. The rule holds after a wait and in every reaction it fires. Any other step is skipped with one warning per level. Its tails fill a pending cap of their own, so none takes the room of a tail gameplay fired.

- **Menus open for a player.** `openMenu` and `showDialog` default as `flashScreen` does: a trigger's activators, a player event's player, else this machine. An `onCommit` runs on the machine the dialog opened on. Delivery to another machine is reliable (`networking.md` §Presentation events vs. replicated state), and a wait in between changes neither the audience nor the promise. Whatever opens a menu counts as an event, a `levelLoad` or a crossing among them; only a press, or what a press runs after a wait, does not. An event never opens a menu that is already up with the same commit. A level change tells the two apart (`ui.md` §1). `openTextEntry` fills a slot on the machine that opens it, so it is not sent to another player and warns.
- **Machine-local** is one shared predicate: never replicated and not consequential. It holds for presentation and machine-local system reactions, cell writes included, for `setState` on a non-replicated slot, and on a client for `returnToFrontend` and `leaveSession`. Level flow, sentiment and `setGhostAudio` are otherwise never machine-local. The client tail filter and the player-event install rule share it.
- **Where tails land.** An own-state tail parks on every machine its source fires on. A host-mirrored or host-timeline tail parks on a client only when it holds a machine-local step or a `fire`; otherwise the host lands it alone. The host lands every step. A client lands only machine-local steps, dispatches a post-wait `fire` through the same filter, and treats an interruptible wait as non-interruptible. A segment enrolled during a landing is due at its parent's due tick plus its wait, on the parent's clock, and lands in the same drain if already overdue, so chain timing follows the tick timeline, not frame rate; a drain takes landings in (due tick, enrollment id) order, and a client lands a reading's host-timeline catch-up first, then the frame's other landings in enrollment order. Only an own-state landing's drop warns: once per reaction, naming the first dropped step and the `fire` target holding it, re-armed at level teardown, suspend, hot reload and role change. Every other client tail path logs at debug.
- **Audience.** A landing presents to the audience the same step reaches before the wait. A step routed to the host's own player presents on the host; one routed to a departed player presents nowhere, though a trigger's or teleport's default-audience sound still plays everywhere. On the host, host-only and host-mirrored landings record light, fog and emitter steps as host-only overrides; an own-state landing captures a networked target and applies a client-local one uncaptured on the host; a client that crossed drops a non-machine-local step and warns once.
- **Context.** A wait drops subject tokens, `on.emitter` and dispatch inputs and keeps the origin, which routes the landing. Install drops a reaction whose post-wait step, its own or a `fire` target's, reads any of them.
- **Host timeline.** A `levelLoad`-class tail counts the host's fixed ticks since the current level installed, where `levelLoad` fires, never the previous level's. A client reads that count from the level tick every snapshot carries, plus its own time since the newest snapshot and half the RTT, that extrapolation capped at three snapshot intervals (`networking.md` §Presentation state). A host stall longer than that cap therefore holds the client too: its reading runs at most the cap past the host's stamped tick plus transit, and the next snapshot re-anchors it, so only a beat due within that margin of the stall can land early. Otherwise a client lands a beat on the host's landing tick, off by about the error of its half-RTT transit estimate.
- **Late joiner.** A client that revealed after a segment's due host tick converges state and skips presentation. Its reveal tick is fixed once per level, at its first host-clock reading less its level clock (unclamped time since its reveal, the clock the reading extrapolates on) in ticks, so a client live before a beat lands it even when that reading comes after the beat fell due, or after a hitch cost it fixed ticks. Because the join subtracts the client's wall-clock time since reveal, a host stall past the tick clamp between this client's reveal and its first reading puts the join early by the ticks the host lost, and beats the host landed just before the reveal replay live. A late joiner applies due UI-stack verbs, text and cell edits and non-replicated `setState` in authored order; due sounds, screen effects, rumbles, `returnToFrontend` and `leaveSession` skip at debug. Later segments land on schedule. Pre-wait steps run at the joiner's own install.
- **Teardown.** Level teardown, suspend and hot reload drop client tails at debug; a role change drops every tail without a log. Teardown, suspend and role change restart the level tick and the join tick; a hot reload keeps the level, so its tick keeps counting. A host `restartLevel` on a catalog map tears each connected client's level down and reinstalls it too, so no tail or join tick crosses into the new life; an uncatalogued host level is not followed (`networking.md` §Slot lifecycle). Exit cancel and re-fire restart cover system steps.

**Group wire.** A primitive descriptor or sequence entry may carry `kind` (`npc` or `player`) beside an optional `tag`. Parse rejects, naming the reaction, an entry carrying both `id` and `kind`, or any other `kind` — in both runtimes. A kindless tag-keyed descriptor stays valid raw wire data and resolves over every tagged entity, as before; the SDK emits none. The NPC state primitive is `updateNpcState`. The net wire is unchanged: group commands are host-side manifest data, and `NetworkId` never reaches scripts.

**Spawned NPCs and `progress`.** A spawned NPC carries the tags its spawner names in `spawned_tags`; the spawner's own tags never pass to its spawns. A spawner then keeps its own addressing tag while its output joins `npcs({ tag })` beside map-placed residents, and a `progress` over the NPCs' tag never counts the spawner, which cannot die. A tag-keyed `progress` counts kills only among the map-placed entities that carried its tag at level install (map placement or no provenance; runtime spawns and player pawns never count), so later spawns neither raise its total nor count toward it. Install snapshots every map-placed entity's distinct tags once, after every placement materializes (descriptor NPCs, player pawns, spawner resolve) and before `levelLoad`; a tag repeated on one entity counts once, and nothing `levelLoad` spawns joins. A recompose (below) never re-reads the live registry, so a tag first subscribed at a recompose resolves against that same install-time set, with members already killed counted as killed. For brainless members, removal above zero HP leaves every set the entity was in. Removal at zero HP counts as a kill, including when damage and removal land in the same drain before the sweep. A brain-bearing member counts once, when its death settles (`entity_model.md` §7c, Life states and corpses): on the sweep that finds it dead, or at removal if it leaves dead before any sweep sees it, a corpse state above zero health included. One removed not dead leaves every set uncounted, and one raised and killed again does not count twice. A `progress` fires at most once per level for each `(tag, fire)` pair: two thresholds naming one pair share that fire, and editing `at`, reordering the composed set or dropping and re-adding the subscription never re-fires it. Install and recompose each fire once any threshold the set already meets. Parsing rejects `at` outside `[0, 1]`, NaN and infinities included, in both runtimes. `at: 0` fires at install, which logs a `[Scripting]` warning for it. A `progress` whose tag no map-placed entity carried at install logs a `[Scripting]` warning instead, since it can never fire. `progress` is host-authoritative: a connected client captures no membership and subscribes nothing.

**Per-member sources are methods.** A source that fires once per member or group member is spelled `.on(…)` on its target and publishes a subject token named for its kind.
- In a level, a trigger member binds `t.on("enter" | "exit", fire)`, keyed by that volume's id. A sibling volume sharing its tag neither fires nor cancels.
- In `ModManifest`, where no level exists yet, `defineTriggerEvent({ tag, event, fire, levels? })` is a standing rule keyed by tag. It binds every volume carrying the tag in each level its `levels` selector matches (§2), and nothing elsewhere.
- Each form is rejected at load where the other belongs, with a warning naming the level script or the manifest; the valid entries beside it install.
- On one edge, bound work runs brush `on_fire`/`on_exit` first, then mod-global rules, then level member events, each in authored order. The order holds within each dispatch path: commands bound into the fixed tick run in that order inside the tick, and residual work runs in that order at the frame-end drain. A level member's tick-bound command can therefore run before a brush reaction's residual steps.
- A `wait` tail runs once per player who fires the trigger: each activator's fire parks its own instance. In co-op, a group command after a `wait` on a non-`once` volume runs once per activating player.
- Manifest bindings dedupe by resolved `(volume, edge, reaction)`: any two — a mod rule and a member event, or two mod rules with different tags — that reach one triple bind once, with one warning naming both. Running the reaction twice would double its effects and restart its `wait`. Brush KVP bindings are not deduped against manifest events.
- A member binding counts as Enter provenance for install validation: an interruptible `wait` bound only through `t.on("enter", …)` installs, its exit edge is derived for that volume only, and a `once` volume drops the reaction.
- A member event survives a mod hot reload recompose and still fires for its volume alone.

Tag-keyed declarations (`defineTriggerPool`, `defineImpactEvent`, `progress`) and `onStateCrossing` sit outside this rule.

**Player events.** The group form of the per-member rule: `players().on(becomes(cond) | ceases(cond), fire, options?)` fires once per player per edge of that player's state. Discrete sources bind the same `on.player` with no condition: `assistReceived()` and `assistGiven()` (Assist, below), `pickedUp(item?)`, `shotFired(weapon?)`, `transacted(transaction?)`, `refused(transaction | item?)` and `requested(request, { when? })`. The wire entry is `{ edge, fire, levels? }`, with `item?`, `weapon?`, `transaction?` or `request` naming the one thing it hears; one carrying a condition is skipped as malformed. `pickedUp` fires for the taker once per take, after its gives, dropped weapons included and enemies not. `shotFired` fires once per shot however many pellets, once per melee swing whether or not it hits, and never for a dry fire. Each attempt to buy fires exactly one of `transacted` and `refused`, for the payer (`items.md` §4). `requested` fires for a player whose press asked for its request and for whom `when`, a Bool read as a condition is, holds (`items.md` §5). In the tick's pass assists apply first, then takes, then shots, then the sales triggers and takes made, in the order tried, then asks one at a time, each with the events of its own sale, all before the condition snapshot, so a condition sees their writes on their own tick. Sales that condition fires make are heard after those fires, on the same tick. What a `transacted` or `refused` fire tries to buy is heard last on the next tick, and equal tries by one player are heard as one, with an equal sale of that tick's own if it has one. So a loop runs once per tick and never grows. A save or the level's end hears it first (`items.md` §4).
- **Declaration.** A pure descriptor, effective only when returned under `playerEvents` from `setupLevel` or `ModManifest`. It iterates the player group and takes no filter. `options.levels` scopes a `ModManifest` entry as crossings' `levels` does; a level entry carrying `levels` warns, naming the level script, and does not install, while its siblings do. Composition and dedupe follow trigger bindings: mod-global entries, then the level's, each in authored order; two entries resolving to one condition, edge and reaction, or to one discrete source and reaction, bind once, with one warning naming both.
- **Host only.** Registers and evaluates on host and single player only; a connected client registers nothing and fires nothing. Crossings keep their meaning (§10.4).
- **Evaluation.** Once per authoritative tick, after the tick settles — after the fixed-tick sim, the slot accumulators, and the remote hits that waited on the tick's fire authorization with their death sweep — as a snapshot: every (event, player) condition reads the settled tick before any fire applies, so outcomes do not depend on player or event order. A condition fire's writes are seen next tick. Discrete assist fires apply before the snapshot, so that tick's conditions see their writes; a revive must land before a same-tick bleed-out condition reads the downed state. Frame-rate independent and inside the determinism gate. The player set is the `players()` group's, in its resolution order, one pawn per seat; fires order by event in composed order, then player.
- **Fires.** Consequential work in the fire list — `on.player` verbs, `setState`, group commands — applies in-tick, right after the snapshot, in listed order; `byPlayer(on.player)` reads at that point, and a command or read whose pawn is gone warn-skips rather than using a default. Presentation and other frame-end work drain after the frame's trigger residuals, each source in tick order. A `wait` reached in that drain keys its instance to the reaction and the event player, so one tail parks per (reaction, player) across every player event; an interruptible `wait` is rejected for this source, since only a trigger's exit cancels one.
- **Condition and edge.** An edge source's condition is a Bool fluent expression; a non-Bool one is rejected at install, naming the event. `becomes` fires false→true, `ceases` true→false. No threshold form: a threshold is `read(x).ge(t)`. Discrete sources carry no condition and keep no edge memory, so First sight does not apply to them.
- **Plain per-player reads bind lexically.** Inside the condition, a plain read of a per-player slot — engine per-player (§5) or mod per-owner — means the player being evaluated; global slots read as everywhere. The binding stops at the condition. A reaction stays sourceless, so a plain per-player read in a reaction this source fires is rejected at install, naming the slot and pointing to `byPlayer(on.player)`. The local-only player slots each machine publishes for its own pawn (`player.spread`, `player.weaponCharging`, `player.weaponChargeProgress`, `player.weaponFeed`, `player.weapon.*`) have no per-player source: a condition reading one does not install, and a fired reaction reading one is rejected. Decided, not yet built: status `.active` slots (§2, Status declarations) join them. A fired reaction reading `on.occupancy` is rejected too; only trigger events publish it.
- **First sight.** An unobserved player counts as false. A player is unobserved at an install behind a loading screen, without a pawn, during a disconnect hold, and while their pawn has no value for a slot the condition reads. Becoming unobserved fires nothing. A tick whose condition divides by zero or goes non-finite is no observation either: the player keeps last tick's value and fires nothing. At first observation `becomes` fires if the condition holds; `ceases` never does. Edge memory holds the players observed last tick, keyed by seat, so seat release, holds and reclaims need no separate bookkeeping. A recompose keeps it for every (condition, edge) that survives, keyed by content, so editing a fire list re-fires nothing; a new or changed condition starts every player unobserved. This diverges from crossings' arm-only rule. A milestone over a value that outlives edge memory guards itself: the condition goes false once handled (`xp ≥ 100` and `level < 2`, with the fire raising `level`).
- **`on.player`.** `PlayerEventParams.player` is the event's player as command target and read owner. A subject token carrying `on.activators`' verbs, it resolves to that player's pawn or seat and is legal only before any `wait`. `ref.byPlayer(on.player)` reads that player's value in the fired reaction. Both are legal only in reactions this source fires; under any other source, install rejects that subscription, naming the reaction and the source: a trigger does not bind the address, a crossing drops it, and a `levelLoad` reaction using it is reported and never runs its `on.player` work. Seats never reach the authoring surface.
- **Rejection unit is the address.** When any reaction at an address in a player event's fire list breaks a rule here, the event drops that whole address, with an error naming the address, the reaction and the rule; the address still runs under every other source. A reaction-wide drop for a token read after a `wait` is unchanged.
- **Context-free routes are checked at install.** A `fire` step and a completion follow-up (`onComplete`) dispatch with no context. A player-event reaction from which either route, at any depth, reaches presentation, a machine-local effect or a plain per-player read is rejected at install, naming both reactions.
- **Presentation plays on the event player's machine.** Presentation in a fired body (`playSound`, `spawnParticles`, `rumble`, `flashScreen`, `vignette`, `screenShake`) play locally for the host's or single player's own player, else on that client alone (`networking.md` §Presentation events vs. replicated state). A menu opens there the same way. By default routing reaches the subject only; `audience: "everyone"` sends it to every machine, a host-decided announcement about one player. Default routing is internal to the fire: the fire's context names the player's seat and the ordered command queue resolves recipients for the app to route. A machine-local effect it cannot forward — `closeDialog`, a text edit, a cell write, a `setState` on a non-replicated slot — is rejected at install, naming the reaction. One exhaustive classification sorts every system reaction kind into presentation, opening a menu, machine-local, host consequence, or slot write (decided by the slot's replication).
- **No emitter.** `playSound` with `at: on.emitter` warn-skips, as for other emitterless sources; sounds play unpositioned on the player's machine.

**Player life states.** `components.lifeStates` declares author-named `states`, an `initial` name and an optional `rejoin` map on player descriptors; NPCs take the same shape (NPC life states, below). Names select profiles; they add no movement state or component kind. Capabilities are engine-closed: `movement.speedScale` (finite [0, 1]), `movement.abilities`, `movement.posture` (`"stand"`/`"crouch"`), `movement.cameraEaseRate` (decided, not yet built: `movement.md` §2, Eye easing), `look`, `fire`, `switchWeapon`, `reload`, `use`, `touch`, `occupancy`, `damageable`. `switchWeapon: false` also refuses weapon drop, which repoints the active slot. Missing booleans permit, speed defaults to 1 and posture to stand. `occupancy` decides both trigger occupant counts and whether the pawn takes up space (`movement.md` §6, Body spacing); a state others should walk through, down or dead, sets it false. Both runtimes reject unknown keys, invalid references, more than 255 distinct names across the final descriptor set, or forced crouch without crouch support. A state may also declare the profile key `assistable: { radius?, holdMs? }`, not a capability (Assist, below). State transitions are host-authoritative and come only from authored verbs: `setLifeState`, `respawn` and an impact policy's `source.setLifeState`; an assist completion changes state only through its fire lists. HP never changes a declared pawn's state or overrides its capabilities, including `fire: true` at zero HP. Undeclared pawns retain each consumer's existing HP rules; removal remains terminal. Movement semantics: `movement.md` §2.

**Capability cost across a transition.** A connected client learns life state only from snapshots and tuning tables, never by prediction. Capabilities the client also gates read its snapshot-stamped bits: `look`, `fire`, `switchWeapon`, `reload`, `movement.*`, `touch` (teleporter entry in movement prediction) and `use` (the client-predicted assist hold). Each misjudges input for the snapshot delay at a transition between states that differ in it: a switch predicted as the pawn goes down is refused and snaps back (`refuse_local_switch`), and a switch pressed just after leaving a refusing state is dropped client-side and never sent. Only `occupancy` and `damageable` are judged by the host alone. The host sends each client the resulting space taken up, never the capability (`networking.md`, Space taken up); body spacing predicted against it lags a transition like any record. Rule for dev content and doc examples: differ between states in a client-gated capability only where the difference is the point; a downed state permits weapon switching (owner, 2026-11-30). Gates refuse new requests: a lone switch already in flight when its gate closes completes, but a later declaration the host refuses inside that switch's lower window abandons it (`host_switch_timing` `apply`).

`setLifeState(name)` is a player verb on `on.player`, `on.activators` and `players()`. It applies in-tick where consequential work runs; an actual change resets elapsed, and setting the same state is a no-op. `inLifeState(name)` reads the evaluated pawn in player-event conditions and the own pawn in local crossings. Unknown mod-wide names reject binding/install; a runtime target lacking the named state warn-skips. Spawn, first join, restart and level change enter `initial` at elapsed zero. Participation exits harvest the state by name; rejoin enters `rejoin[leavingName]` or `initial`, always at elapsed zero. Level unload clears carried names, while suspend preserves them; host suspend keeps the host pawn's state and elapsed because no ticks run (`networking.md` §Slot lifecycle).

Authority hot reload remaps every retained player pawn by name, even when movement refresh is skipped or keeps the old component. Kept names retain elapsed and adopt the new profile; removed names enter new `initial` with a warning, removed blocks become undeclared, and newly declared pawns enter `initial`. Validate the final retained descriptor union and live posture support before any commit mutation. A retained movement component may gain only missing crouch support that fits the retained capsule (`staged_preflight`): crouch half-height and eye height each at most the standing values, and crouch eye height at most crouch half-height plus capsule radius; otherwise reject the reload atomically. Connected-client local reload never remaps host-owned state or profiles; matching host tuning and snapshots adopt them (`networking.md` §What gates, and what replicates instead).

`respawn({ health?, lifeState? })` queues next-tick relocation, with the last request per pawn winning. It retains inventory, restores health (max by default), cancels activations, resets movement/velocity, and enters the named state or `initial` with elapsed zero. Requests retain names across reload and clear on level unload. Respawn placements republish when a hot reload commits, since spawn eligibility can change. Tick start drains teleporter arm changes before respawns; relocation precedes movement and command admission. Arrival uses the teleport cut and yaw identity with no teleporter cue (`movement.md` §6). Respawn selects, in seat order, the seat placement if free, else the lowest free map placement, else the lowest placement no live pawn overlaps, even one another seat holds; failing all three it warns and uses the seat placement. Join, reconnect and respawn share one occupancy rule: a placement is free when no live pawn overlaps it and no other seat holds it, so no two pawns share a placement while a free one exists. Invalid health warns and normalizes to max. The HP death latch and `playerDied` contract remain independent of life states.

**NPC life states.** A brain-bearing NPC (`npcs()`, Entity addressing) takes the player shape: `components.lifeStates`, an `initial` name and named `states`, from the same mod-wide name table, so `"down"` is one id for players and NPCs. The engine side — quiescence, hit rules, settling, the corpse budget — is `entity_model.md` §7c (Life states and corpses).
- **Declaration.** `initial` names a living state; one naming a body state rejects load, since a placed corpse is a breakable prop. An NPC profile holds body keys only: `body` (absent for a living state, else `"down"` or `"corpse"`), and on a corpse state `shots` (`"pass"`/`"stop"`) and `splash` (`"hit"`/`"pass"`). Load rejects `rejoin` or a player capability key on an NPC, a body key on a player, and `lifeStates` on a brainless non-player descriptor: a training dummy that goes down is an NPC whose brain does nothing, and a breakable stays stateless.
- **Mod default.** `ModManifest.defaultNpcLifeStates` applies to every brain-bearing descriptor that declares none; a descriptor's own `lifeStates` replaces it whole, as a weapon's placement replaces `defaultWeaponPlacement`. It follows the declaration rules above, and its names join the name table and its 255 limit.
- **Writes and reads.** Only an impact policy's `target.setLifeState(name, { afterMs? })` changes an NPC's state; health never does. Setting the current state is a no-op. A target lacking the state warns and skips. Both SDKs lower the public `afterMs` option to `after_ms` in this effect's raw arguments. `target.inLifeState(name)` reads it in impact policies; a name no descriptor declares drops the policy at bind with a warning, as `source.inLifeState` does. An NPC spawns in `initial`, placed or spawned, with no entry. The state is host-only, and no client reads it.
- **Entry events.** `npcs({ tag? }).on(entersLifeState(name), fire)`, returned under `npcEvents` from `ModManifest` or `setupLevel`, fires its named reactions once per NPC per entry in host entry order, after the tick's accumulator and remote-hit work. Entries captured in the frame-end impact drain dispatch the next gameplay frame. It is discrete, like `assistReceived`, not a per-tick condition, so two entries in one tick both fire. The tag matches the tags the NPC held at entry, so a body gone by dispatch still matches. An entry names no killer, so a reward rides the impact row that sets the state. Removal fires no event.
- **Kill counting.** Deaths count in `progress` when they settle (Spawned NPCs and `progress`, above); an author's own count is an entry reaction on the corpse state.
- **Gib.** A corpse entry plus `despawn()`: the entry fires, the death counts, and the body leaves at frame end.
- **Undeclared death.** A body with states that leaves at zero health outside a corpse state adds no count and warns once per descriptor, naming it.
- **No states, no revive.** A brain-bearing body with no states, its own or the default, cannot be revived once its death settles. A write that would raise it from zero is refused when it lands, warn-and-skip, one warning per descriptor: `setHealth`, immediate or deferred, and any health grant, impact, reaction or trigger-bound. A write landing before the sweep is no revive: a last-stand `setHealth(1)` on the killing hit stands. A body with states may be raised from any state; when is author policy.
- **Lifetime and reload.** Unload and `restartLevel` clear states and queued changes and fire nothing. Hot reload remaps NPC states by name as for players: a removed state enters `initial` with a warning, and no remap fires an entry. A queued change naming a removed state warns and skips when it lands.

**Assist.** The engine owns the mechanism: who is in range, how long the `assist` command (`input.md` §2) is held, and one completion per target. The mod owns every consequence — the state a revive enters, health, bonuses, cues — and each pair's numbers.
- **Profile.** `assistable.radius` and `.holdMs` are each a literal or a Number expression over the interaction-pair scope (§11), helper as actor and target as subject. Omitted values take the engine defaults, 1.5 m and 3000 ms. A literal outside (0, 16 m] or [0, 60 s], a non-finite one, an unknown key, or a bad expression rejects loading with the full key path. The defaults, caps and accumulation rule are modder contract.
- **Pair values.** The host evaluates both values every accumulator pass for each helper whose state permits `use` and each other pawn whose state declares `assistable`; a fire list's store write in tick N is seen by tick N+1's pass. An evaluated radius above the cap clamps to it, and at or below zero means this helper cannot assist this target. An evaluated `holdMs` above the cap clamps; zero completes on the first held tick. A fault warns once per (descriptor, state, field): a bad radius reads out of range, a bad `holdMs` keeps progress without advancing it.
- **Accumulation.** A helper holding `assist` accumulates on the nearest other pawn, between origins, whose state declares `assistable` and lies within the pair radius; ties go to `players()` order and a pawn never assists itself. No line-of-sight or facing test. Progress is fixed point: the required count rounds `holdMs` up to whole ticks, at least one, and each advancing tick adds an integer increment, so a constant hold completes on exactly its required-count-th advancing tick on host and client alike. A changed pair value keeps the progress fraction. Only a real command advances progress (`networking.md` §Host input command queue). Progress resets on release, target switch, either pawn changing or re-entering a life state, respawn included, and completion. A completion ends the hold until a real release.
- **Completion.** Host and single player only, in the fixed tick after the death sweep (`entity_model.md` §5). At most one per target per tick: the earlier helper in `players()` order wins and the others reset. In the tick's player-event pass, completions apply before the condition snapshot in `players()` order of the target. Each is re-checked just before it applies and drops unless the target still holds the recorded state, has not re-entered it, and that state still declares `assistable`. Re-entry, here and in the accumulation reset, is read from a host-local count of the pawn's state entries, never from elapsed, which a re-entry within one tick can leave at a continuation's value. Each fires every `assistReceived()` subscription with `on.player` bound to the target, then every `assistGiven()` subscription with `on.player` bound to the helper, each in composed order. Fire-list rules and presentation routing are the player-event rules unchanged.
- **Candidate query.** Target selection is a standalone pure query. The accumulator, the revive marker and the action key's choice (`items.md` §5) share it, so they never disagree on who is in reach.

**Own state or host decision.** Presentation of a player's own replicated state — a low-health vignette, an ammo warning, a swim splash — is a local `onStateCrossing` on that player's machine: no host round trip, no loss. Presentation that follows a host decision — a level-up fanfare, a scald on overheat — goes directly in a player event's fire list, never behind `fire`.

**Starting and resuming** (owner; decided, not yet built). Once maps are remembered (`entity_model.md` §7f), `levelLoad` retires. Setup that runs again over a remembered map is the bug this prevents.

- **Two lists.** `onStart` runs when a map starts: a first visit, a forgotten record or a whole reset. `onResume` runs at any other load. Each is a list of reactions from `setupLevel` or `defineMod`. Exactly one runs at each load, where `levelLoad` runs today.
- **`setupLevel` only describes the level.** It still runs at every load, and in the compiler with no live level, so it cannot do `onStart`'s work.
- **A listener remembers what it last saw.** What came true while players were away fires once after `onResume`. What had already fired does not. A mod-level listener's memory belongs to the run, so it fires once for the game and not once in each map.
- **`whenTrue(condition, fire)`** fires when a fact becomes true, or is true already when first seen. It reads global slots, runs on the host, and returns under `crossings`. `onStateCrossing` never fires on what is already true.
- **A parked `wait` belongs to its map.** It stops when players leave and goes on with the time it had left. A delay that must run everywhere is a slot that counts itself down with `accumulate`, which a mod-level `whenTrue` watches.

**The active reaction set is a derived view, not storage.** The engine recomposes it from retained mod-global and level-scoped sources whenever the active level tags change — level load, hot reload, return to frontend. A recompose erases whatever was written into the composed set and re-derives positions within it. Addresses survive it; positions do not. Durable per-reaction state lives outside the composed set.

**Commands to a held level.** While a level that swapped in is held (`boot_sequence.md` §3, The hold), only the mod's own reactions fire. A command that addresses something the map placed waits: one on a tag, on `npcs()` or on a held entity. It keeps its arguments and fire context, and resolves its targets when it runs, after `levelLoad`, in the order issued. Its `onComplete` runs right after it, or never if the level ends first. Nothing else waits for it: each later step of its body, and each reaction a `fire` names, runs or waits by its own target. Commands on `players()` or `on.player`, store writes, and system, sound and presentation steps apply at once, `addSlot` whatever it addresses. A tag waits even when only players carry it. The target decides, not the verb: the wait sits in the two dispatch paths below, and tests list every verb. The mod's own crossings and player events keep what they last observed across a swap, through both recomposes: a condition already met fires nothing until it is met anew, and a crossing made between two looks still fires. One met during the hold spends its edge even if the reaction it names is the level's, which cannot fire yet. Behind a loading screen both start over. So does, at a swap, a mod crossing whose condition reads a `session.playerCounts` slot, alone or among others: it arms on the counts the swap frame publishes, with every guest loading, and fires for the next change. The level's own crossings arm on the stepper's last frame and compare with the slot values the swap frame left: one whose condition was met since then fires once on that frame, one met by then or met and unmet again fires nothing. Behind a loading screen they arm on what they find.

The mod's set composes alone first, so a check that needs the level's names or trigger bindings waits for the whole set. The level's data script runs during the hold: a `setGravity` in it moves the players from then on, before `levelLoad`.

**Dispatch has two paths, and only one walks a body at runtime.** Firing a reaction by address walks its steps at dispatch time. Binding one to a trigger partitions it at install instead: consequential steps become bound commands that run inside the fixed tick, and the rest becomes a residual the frame end drains. A pass that must see every step handles both — the install-time partition never reaches the runtime walker.

**Body order.** A body's store writes (`setState`, `addSlot`, and the text edits `appendText`, `backspaceText` and `clearText`), grants and damage apply at dispatch, in body order, on every source and every machine, so each step sees the ones before it. Authors read a body top to bottom, and a body that ran differently on a client is one a modder cannot see or test from one machine. Each machine's write gates stay where they are: a connected client still refuses `addSlot` and writes only its own global slots. In-tick fire lists hold this order; by-address dispatch (crossings, `levelLoad`, `fire` targets, UI presses) writes at dispatch too, never at the frame-end drain, and `fire` targets still run after the firing body. `levelLoad` fires at install, which is the frame that first draws the level (`boot_sequence.md` §1 Commit edge): its store writes land there, and its queued commands dispatch later in that same frame. A load cancelled before then never fires it, so it writes nothing. On a connected client a `levelLoad` that reads a host-replicated slot reads its local value, because the host baseline applies after install. Text-entry keystrokes are not body steps, but they write the bound slot through the same path when the game-logic phase resolves them, so they land in intent order with on-screen keys and before a same-frame commit fires. Slider steps stay on the drain. Every session installs the store-write sink that carries `setState` and text edits; only a sim-level harness runs without one, and there those writes queue for the frame-end drain.

**Named dispatch returns chained work; dropping the return value drops the chain.** Firing by address yields the follow-up addresses the body queued. A caller that discards them completes the first hop only, silently. Chaining callers feed those addresses back into the deferred dispatcher.

**Deferred effects run at the frame-end drain, never inside the fixed tick.** The tick applies bound commands only, which is what keeps it free of VM invocation. Presentation and every later-resolved effect run once per frame, after the tick loop.

---

## 13. Crate Architecture

The engine data sits in a **VM-free two-layer floor** beneath the VM-coupled runtime, so routine engine edits stop recompiling the VM bindings. Dependency flows one way, top to bottom:

- **`postretro-foundation` (lower).** The IR evaluation substrate core, the movement/IR cluster (`MovementScope` + `PlayerMovementComponent`), the *foundation-clean* leaf data the subsystems share — value types (the glam-wrapping newtypes), the descriptors that reference only foundation types, the pure validators, and the sunk subsystem PODs (damage/nav/map-entry). Default build pulls no VM.
- **`postretro-entities` (upper).** The entity registry and `ComponentValue`, the components, `ScriptCtx` and its backing registries (slot table, command queue, data registry), and the descriptors that reference an entities-resident type. Depends on the foundation.
- **VM-coupled runtime** (`postretro-scripting-core`). Primitive registry, the QuickJS and Luau subsystems, the marshalling converters and the script-store scope adapter, the typedef generator. Depends on both floor crates with VM marshalling enabled.

Gameplay subsystems (movement, nav, weapon, ai) and non-scripting consumers (netcode, sim, startup) depend *up* on the floor and treat `EntityId` as an opaque handle.

**Descriptor partition rule.** A descriptor type belongs in `postretro-foundation` only if *every type it references* is foundation-resident; if it references any entities-resident type — `EntityId`, a component, or a component's state enum — it belongs in `postretro-entities` with the registry. ("`EntityId`-free" is necessary but not sufficient: an aggregate like the entity-type descriptor is `EntityId`-free yet embeds components, so it lives up.)

**IR-bearing descriptors carry the raw node, not the bound program.** A descriptor that accepts a command-buffer value (§11) — a reaction `setState` arg, a crossing predicate — holds only the raw foundation `IrNode`, which every crate can name. The *bound*, scope-specialized `BoundProgram<Scope>` is **not** a descriptor field: `Scope` (e.g. `StoreScope`) is a `scripting-core` type, so an `entities`-crate descriptor cannot name `BoundProgram<StoreScope>` without inverting the dependency. The bound program lives on the runtime state that binds it (the crossing `Watcher`, an install-time side map) in `scripting-core` or the `postretro-engine` binary. Bind once at install (surfacing type/readonly rejection at load), store the program beside its runtime state, eval per tick — never re-bind per fire.

**FFI marshalling is an orphan-rule boundary.** A VM marshalling impl for a floor-owned type lives in that floor crate when Rust's orphan rule requires ownership. Floor crates keep those impls behind optional `script-ffi` features, off by default; the runtime enables the upper floor feature, which forwards as needed. Foreign types wrap in local newtypes. Runtime-side descriptor converter functions that are VM-coupled live in `postretro-scripting-core`; subsystem handler wiring calls down into that substrate for script argument/result newtypes.

The floor crates' default builds stay VM-free. The `postretro-engine` binary still depends on scripting VM crates through the runtime and current compatibility/test surfaces. The firewall target is warm incremental edit loops: changing binary-side handler or bridge code should not recompile `postretro-scripting-core` or VM `-sys` crates. Cold-build reduction and final binary slimming are separate follow-ups.

**Handler placement.** Script-callable handlers co-locate with the subsystem they expose. Distinguish two things. The **marshalling substrate** — the marshalling newtypes + their FFI impls, the registry types, the converters, the VM runtimes, the typedef generator — lives in the VM crate (`scripting-core`). The **handler wiring** — the `register_*` registrar functions + their per-primitive closures — co-locates with the owning subsystem module/crate, alongside the pure logic. If a subsystem has been extracted into a lower crate, its script-facing wiring may live there behind an off-by-default `script-ffi` feature. Reaction handlers (VM-free) relocate whole; primitive handlers relocate their pure logic **and** their wiring, leaving the marshalling newtypes + registry machinery in the substrate — the subsystem wiring decodes script args via those newtypes, calls same-crate subsystem fns with native Rust args (never VM types), and encodes the result via those newtypes. Shared world-query/type aggregation stays explicit at the runtime construction/aggregation site (no `inventory` / `linkme`); registrars are invoked from `Session::build` or the explicit aggregate registrar.

## 14. Non-Goals

- General-purpose scripting host (only explicitly registered Rust functions are callable)
- Synchronous cross-VM communication (QuickJS and Luau are independent runtimes)
- Script persistence across level unloads: no VM or script variable outlives its level. What listeners saw and parked waits will, as engine data (§12, Starting and resuming)
- Runtime primitive registration after construction
- Multithreaded script execution
- Side-effect FFI from script imports: every cross-FFI value must flow through manifest data (`ModManifest` / `setupLevel`)
