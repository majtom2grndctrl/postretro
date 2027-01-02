import { equipmentSurfaceEntities, equipmentSurfaceReactions } from "./scripts/equipment-surface";
import {
  becomes,
  defineFluid,
  defineGhostStyle,
  defineMod,
  defineTriggerPool,
  defineViewmodelMotion,
  getGameState,
  players,
  read,
} from "postretro";
import { defineFaction, friendlyFire, playerFaction, sentiment } from "postretro/combat";
import { kingHill } from "./scripts/coop-hill";
import { onStateCrossing } from "postretro/ui";
import { armor, shield } from "./scripts/defenses";
import { devResources } from "./scripts/resources";
import { heavy, melee, ranged } from "./scripts/attack-tokens";
import {
  acid,
  ballistic,
  corrosive,
  explosive,
  fireDamage,
  flechette,
  plasma,
  shock,
} from "./scripts/damage-types";
import { broken, burning, burningEmbers, corroding, posed, scalding, wet } from "./scripts/statuses";
import {
  burnTrapFire,
  burnTraps,
  cure,
  ignite,
  incendiaryRifleEntity,
  lava,
} from "./scripts/status-hazards";
import { elementalRifleEntity, overload, shieldedEnemyEntity } from "./scripts/damage-triangle";
import { devBladeEntity } from "./scripts/dev-blade";
import { devFistsEntity, devPunchEntity } from "./scripts/dev-fists";
import { devHammerEntity } from "./scripts/dev-hammer";
import { selectorRifleEntity } from "./scripts/selector-rifle";
import { playerEntity } from "./scripts/player";
import { setupPlayerDeath } from "./scripts/player-death";
import { coopPresentationEntities, coopDummyLifecycle, coopPropSmoke, coopWeaponLifecycle } from "./scripts/coop-presentation-entities";
import { referencePistolEntity } from "./scripts/reference-pistol";
import { magSeated, referenceRifleEntity, rifleButtEntity } from "./scripts/reference-rifle";
import { referenceShotgunEntity } from "./scripts/reference-shotgun";
import {
  referencePlasmaBoltEntity,
  referenceRocketEntity,
} from "./scripts/reference-projectiles";
import { rocketBlast, rocketSmoke } from "./scripts/rocket-effects";
import { wood, woodChips } from "./scripts/surfaces";
import {
  wieldableFixtureAutoEntity,
  wieldableFixturePressEntity,
} from "./scripts/wieldable-fixture-weapons";
import { animDemoGruntEntity } from "./scripts/anim-demo-grunt";
import { meleePreviewEntities } from "./scripts/melee-preview";
import { targetDummyEntity } from "./scripts/target-dummy";
import { cyberpunkWarriorEntity } from "./scripts/cyberpunk-warrior";
import { sciFiTrooperEntity } from "./scripts/sci-fi-trooper";
import { referenceEnemyEntity } from "./scripts/reference-enemy";
import { stanceSurfaceEntity } from "./scripts/stance-surface";
import { enemyRifleEntity, enemyRifleTrail, squadRifleEntity } from "./scripts/enemy-rifle";
import { particleGallery } from "./scripts/particle-gallery-effects";
import { mapParticles } from "./scripts/particles";
import { limitatorEntity } from "./scripts/limitator";
import { armCannonEntity, cannonBruteEntity } from "./scripts/arm-cannon";
import { cannonChampionEntity, closetChampionEntity, poise } from "./scripts/cannon-champion";
import { shadowHunterEntity } from "./scripts/shadow-hunter";
import { climberPlayerEntity, slopeBruteEntity } from "./scripts/slope-course";
import { yardEntities, yardStore, yardTransactions } from "./scripts/supply-yard-items";
import { itemPrompts } from "./scripts/supply-yard-hud";
import {
  RIFLE_TOLERANCE,
  RIFLE_TROOPERS_FACTION,
  RIFLE_WARRIORS_FACTION,
  rifleTrooperEntity,
  rifleWarriorEntity,
} from "./scripts/rifle-squads";
import {
  CROSSFIRE_RAIDERS_FACTION,
  CROSSFIRE_SENTINELS_FACTION,
  MAX_RETALIATION_TOLERANCE,
  RAIDER_TOLERANCE,
  crossfireRaiderEntity,
  crossfireSentinelEntity,
} from "./scripts/faction-crossfire";
import {
  SENTIMENT_CABAL_FACTION,
  SENTIMENT_DECAY,
  SENTIMENT_RESISTANCE_FACTION,
  SENTIMENT_TOLERANCE,
  factionSentimentBackstab,
  factionSentimentCabalEntity,
  factionSentimentReactions,
  factionSentimentResistanceEntity,
  factionSentimentTriggerEvents,
} from "./scripts/faction-sentiment";
import { referenceEntities } from "../../sdk/behaviors/reference/entities";
import {
  positionalSoundAttenuation,
  positionalSoundGruntEntity,
  positionalSoundReactions,
  positionalSoundShotgunEntity,
} from "./scripts/positional-sound";
import {
  ammoReadout,
  beingRevivedMeterTree,
  bleedOutMeterTree,
  dockLampReadout,
  hud,
  hudTheme,
  openSeatsReadout,
  playerListReadout,
  reloadMeterTree,
  revivingMeterTree,
  spreadReticle,
  statusReadout,
  xpReadout,
} from "./scripts/hud";
import { pauseMenu } from "./scripts/pause-menu";
import {
  loadingImages,
  loadingPlain,
  loadingPool,
  mapLoadingTrees,
} from "./scripts/loading-screens";
import { devInput } from "./scripts/input";
import {
  CHARACTER_SLOTS,
  RUN_SLOTS,
  devKeyboard,
  devLevelSelectMenu,
  exitConfirm,
  frontendMenu,
  frontendReactions,
  hostMenu,
  joinMenu,
  mapCatalog,
  optionsMenu,
  quitConfirm,
} from "./scripts/frontend-menu";
import { saveScreens } from "./scripts/frontend-saves";
import {
  ammoOnKill,
  booster,
  boosterPads,
  combatDummyLifecycle,
  combatZombieLifecycle,
  defaultNpcLifeStates,
  enemyDeath,
  progression,
  shieldBreak,
} from "./scripts/combat-lifecycle";
import { runCounter } from "./scripts/run-counter";
import { hordeEnemyEntity, waves } from "./scripts/e10-enemy-death-wave-state";
import { closetStore } from "./scripts/closet-store";
import { dockStore } from "./scripts/dock-store";
import { leveling } from "./scripts/leveling";
import { a11yStrobeStore } from "./scripts/a11y-strobe-store";
import {
  damagedEnemyBar,
  damagedEnemyOverlay,
  damageNumberTemplates,
} from "./scripts/combat-presentation";
import { reviveMarker, reviveMarkerOverlay } from "./scripts/revive-marker";
import { betrayal, drones, mend, mendPistolEntity, mending } from "./scripts/mend-weapon";
import { droneCompanionEntity } from "./scripts/drone-companion";
import { markSwimming, splashSound, swimStats } from "./scripts/swim-events";

const player = getGameState().player;
const playerDeath = setupPlayerDeath();

export default defineMod({
  name: "dev",
  id: "postretro.dev",
  version: "dev",
  defaultNpcLifeStates,
  switching: {
    commitOnDirectSelect: true,
    cycleCommitDwellMs: 128,
    blockDuringReload: false,
  },
  // Subtle first-person weapon feel for every dev weapon. `lowered` and `vault`
  // are left out so switches and climbs show the engine's own lower.
  defaultViewmodelMotion: defineViewmodelMotion({
    lookLag: { yaw: 2, pitch: 1.5, settleRate: 14 },
    fireKick: { positionFromCenter: { forward: -0.03 }, rotation: { pitch: 1.5 }, tension: 18 },
    landingKick: { positionFromCenter: { up: -0.04 }, rotation: { pitch: -2 }, tension: 12 },
    reloadDip: { positionFromCenter: { up: -0.12 }, rotation: { roll: 12 }, easeIn: 0.2, easeOut: 0.2 },
    idleDrift: { positionFromCenter: { right: 0.004, up: 0.006 }, frequency: 0.25 },
  }),
  maps: mapCatalog,
  // Characters and runs the frontend keeps (scripts/frontend-saves.ts).
  saves: { characterSlots: CHARACTER_SLOTS, runSlots: RUN_SLOTS },
  // Dogfoods the mod-authored bloom surface on every dev launch. `resolution`
  // is left at the engine default (`half`); `pixelated: true` is the non-default
  // field, so a regression in the pixelated wire is visible here. (Set
  // `resolution` to `quarter`/`eighth` to also exercise the resolution wire.)
  render: {
    bloom: {
      resolution: "quarter",
      pixelated: false,
    },
    // Ghost-link ghosts alpha-blend, the engine default, named here so the dev
    // mod dogfoods the field. The ghost capture test covers "dither" too.
    ghosts: "blend",
  },
  // Dogfoods the mod-wide positional attenuation surface (`audio.md` §5) and
  // the Ghost bus mix ghost-link echoes play through (maps/ghost-links.map):
  // band-limited and lightly driven, so the partner's fire reads punchy but
  // muffled.
  audio: {
    attenuation: positionalSoundAttenuation,
    ghost: { volume: 0.7, highPassHz: 250, lowPassHz: 3000, drive: 0.3 },
  },
  input: devInput,
  frontend: {
    menuTree: frontendMenu.name,
    backgroundLevel: "combat-demo",
    camera: {
      position: [-3.25, 1.25, -0.25],
      yaw: 0.0,
      pitch: -0.08,
    },
  },
  uiTrees: [
    hud,
    xpReadout,
    ammoReadout,
    itemPrompts,
    openSeatsReadout,
    dockLampReadout,
    playerListReadout,
    spreadReticle,
    statusReadout,
    reloadMeterTree,
    bleedOutMeterTree,
    revivingMeterTree,
    beingRevivedMeterTree,
    pauseMenu,
    exitConfirm,
    quitConfirm,
    frontendMenu,
    devLevelSelectMenu,
    hostMenu,
    joinMenu,
    devKeyboard,
    optionsMenu,
    ...saveScreens,
    loadingPlain,
    ...mapLoadingTrees,
  ],
  // DEV FIXTURE: mod loading screens. Each catalog entry names a tree that
  // draws its map's screenshot; path loads fall back to the mod-wide pool
  // (scripts/loading-screens.ts).
  uiImages: loadingImages,
  loading: { tree: loadingPool },
  // DEV FIXTURE — these remain global so any dev map using the shared combat
  // policies exposes floating damage and recently-damaged enemy feedback.
  presentationTemplates: [...damageNumberTemplates, damagedEnemyBar, reviveMarker],
  presentationOverlays: [damagedEnemyOverlay, reviveMarkerOverlay],
  theme: hudTheme,
  reactions: [
    ...equipmentSurfaceReactions,
    ...playerDeath.reactions,
    ...frontendReactions,
    ...factionSentimentReactions,
    ...positionalSoundReactions,
    markSwimming,
    splashSound,
    // The mark the reference rifle's reload clip emits (scripts/reference-rifle.ts).
    magSeated,
    booster,
    overload,
    cure,
    burnTrapFire,
    // Turns the drone companion on the players (scripts/mend-weapon.ts).
    betrayal,
  ],
  // Host decisions per player, with own-state feedback local to each machine.
  playerEvents: [
    ...playerDeath.playerEvents,
    players().on(becomes(read(player.swimming)), [markSwimming]),
  ],
  crossings: [
    ...playerDeath.crossings,
    onStateCrossing(read(player.swimming), [splashSound]),
  ],
  // The combat demo's unique target tags make these mod-global policies work
  // for both catalog and direct CLI map loads. `enemyDeath` must precede its
  // `combatZombieLifecycle` override: registration order is iteration order, and
  // an override registered before its base is dropped as targeting an unknown
  // event.
  events: [
    combatDummyLifecycle,
    coopDummyLifecycle,
    coopWeaponLifecycle,
    enemyDeath,
    ammoOnKill,
    combatZombieLifecycle,
    factionSentimentBackstab,
    ...playerDeath.events,
    shieldBreak,
    // Statuses (scripts/status-hazards.ts): fire ignites enemies.
    ignite,
    // A mend hit on a protected ally heals it (scripts/mend-weapon.ts).
    mending,
    // Poise for enemies tagged `champion` (scripts/cannon-champion.ts).
    poise,
  ],
  triggerEvents: [...factionSentimentTriggerEvents, boosterPads, burnTraps],
  stores: [runCounter, progression, closetStore, dockStore, leveling, a11yStrobeStore, swimStats, kingHill, waves, yardStore],
  resources: devResources,
  // What the supply yard sells (scripts/supply-yard-items.ts).
  transactions: yardTransactions,
  // Registration lists each handle, as `stores` does; the default is one of
  // them, dealt by anything that names no type.
  defenseLayers: [shield, armor],
  damageTypes: [ballistic, plasma, explosive, shock, corrosive, flechette, fireDamage, acid, mend],
  defaultDamageType: ballistic,
  // Damage over time and markers (scripts/statuses.ts), applied by `ignite`,
  // the burn trap and lava; `broken` by `poise`, `posed` by the closet reveal.
  statuses: [burning, scalding, corroding, wet, broken, posed],
  // Every effect the mod throws: the maps' emitters (scripts/particles.ts), then
  // those of one descriptor each.
  particles: [
    ...mapParticles, ...particleGallery,
    burningEmbers, coopPropSmoke, enemyRifleTrail, rocketSmoke, rocketBlast, woodChips,
  ],
  surfaces: [wood],
  // Attack tokens: three melee draws, two rifle bursts and one heavy attack
  // per target at once (scripts/attack-tokens.ts). An `ai_attack_pool` whose
  // `budget_profile` is `arena` gives its members one melee and one ranged
  // attacker at a time on each player.
  attackTokens: [melee, ranged, heavy],
  attackBudgets: {
    arena: [melee.with({ limit: 1 }), ranged.with({ limit: 1 })],
  },
  // Ghost styles a map's `ghost_link` names through its `ghost_style` key. The
  // ghost-link fixture (maps/ghost-links.map) names `echo`, which carries the
  // partner's sounds through the Ghost bus above.
  ghostStyles: [
    defineGhostStyle({ name: "echo", tint: [0.6, 0.8, 1.0], opacity: 0.45, saturation: 0.2,
      audio: true, impactAudio: false }),
  ],
  // Fluids a map's `fluid_volume` names through its `fluid` key. The stress
  // fixture (maps/stress-env-volumes.map) and the playtest map
  // (maps/e24-environment-test.map) name water and sludge; the playtest map
  // also has a lava pool. Sounds reuse existing dev keys.
  fluids: [
    defineFluid({
      name: "water",
      viscosity: 2.0, // 1/s drag while swimming; >= 0
      viewTint: [0.1, 0.3, 0.4, 0.35], // rgb + strength, each 0..=1
      muffle: 0.8, // 0 = none, 1 = maximum low-pass
      surfaceOpacity: 0.75, // 0..=1
      fogDistance: 3.0, // metres seen into it from outside; omitted = clear
      fogColor: [0.16, 0.22, 0.19], // murk rgb, viewTint's space; omitted = viewTint rgb
      wavePeriod: 7.875, // seconds per crest cycle; omitted = no wave (amplitude 8, length [64, 80] by default)
      enterSound: "fixtures/land",
      exitSound: "fixtures/jump",
    }),
    defineFluid({
      name: "sludge",
      viscosity: 6.0, // thick: a swimmer slows three times as fast as in water
      viewTint: [0.25, 0.3, 0.08, 0.85],
      muffle: 0.95,
      surfaceOpacity: 0.95,
      enterSound: "fixtures/land",
    }),
    lava,
  ],
  // Fixture-only mod-global tier: this composes on the tagged trap-pools map
  // while its level-local script owns the independent closet_trap count pool.
  triggerPools: [
    defineTriggerPool({
      tag: "ambush_trap",
      armPercentage: 50,
      levels: ["trap-pools"],
    }),
  ],
  // Reference relationship content for the two crossfire archetypes below.
  // Same-raider hits are neutral until damage exceeds the raider's local
  // tolerance; sentinel relations are directional hostile defaults so maps can
  // also stage cross-faction provokers. The per-archetype values in the entity
  // module deliberately win over these pair fallbacks. Raiders hurt each other
  // in full, so their crossfire can cross that tolerance; every other
  // same-faction pair keeps the engine's default, where nothing lands.
  factions: [
    defineFaction(CROSSFIRE_RAIDERS_FACTION),
    defineFaction(CROSSFIRE_SENTINELS_FACTION),
    defineFaction(SENTIMENT_CABAL_FACTION),
    defineFaction(SENTIMENT_RESISTANCE_FACTION),
    defineFaction(RIFLE_TROOPERS_FACTION),
    defineFaction(RIFLE_WARRIORS_FACTION),
    drones,
  ],
  sentiment: [
    sentiment(CROSSFIRE_RAIDERS_FACTION, CROSSFIRE_RAIDERS_FACTION, {
      sentiment: 0,
      tolerance: RAIDER_TOLERANCE,
    }),
    sentiment(CROSSFIRE_RAIDERS_FACTION, CROSSFIRE_SENTINELS_FACTION, {
      sentiment: -1,
      tolerance: RAIDER_TOLERANCE,
    }),
    sentiment(CROSSFIRE_SENTINELS_FACTION, CROSSFIRE_RAIDERS_FACTION, {
      sentiment: -1,
      tolerance: MAX_RETALIATION_TOLERANCE,
    }),
    sentiment(CROSSFIRE_SENTINELS_FACTION, CROSSFIRE_SENTINELS_FACTION, {
      sentiment: 0,
      tolerance: MAX_RETALIATION_TOLERANCE,
    }),
    // Mutable reference pair: they begin sympathetic, but the backstab impact
    // policy above crosses negative on one normal hit and opens crossfire.
    sentiment(SENTIMENT_CABAL_FACTION, SENTIMENT_RESISTANCE_FACTION, {
      sentiment: 0.25,
      tolerance: SENTIMENT_TOLERANCE,
      decay: SENTIMENT_DECAY,
    }),
    sentiment(SENTIMENT_RESISTANCE_FACTION, SENTIMENT_CABAL_FACTION, {
      sentiment: 0.25,
      tolerance: SENTIMENT_TOLERANCE,
      decay: SENTIMENT_DECAY,
    }),
    // Rifle squads treat each other and the raiders as hostile, so groups that
    // start apart on a dev map fight when they meet.
    sentiment(RIFLE_TROOPERS_FACTION, RIFLE_WARRIORS_FACTION, { sentiment: -1, tolerance: RIFLE_TOLERANCE }),
    sentiment(RIFLE_WARRIORS_FACTION, RIFLE_TROOPERS_FACTION, { sentiment: -1, tolerance: RIFLE_TOLERANCE }),
    sentiment(RIFLE_TROOPERS_FACTION, CROSSFIRE_RAIDERS_FACTION, { sentiment: -1, tolerance: RIFLE_TOLERANCE }),
    sentiment(RIFLE_WARRIORS_FACTION, CROSSFIRE_RAIDERS_FACTION, { sentiment: -1, tolerance: RIFLE_TOLERANCE }),
    sentiment(CROSSFIRE_RAIDERS_FACTION, RIFLE_TROOPERS_FACTION, {
      sentiment: -1,
      tolerance: RAIDER_TOLERANCE,
    }),
    sentiment(CROSSFIRE_RAIDERS_FACTION, RIFLE_WARRIORS_FACTION, {
      sentiment: -1,
      tolerance: RAIDER_TOLERANCE,
    }),
    // The drone companion (maps/allegiance-companion.map) takes the
    // allegiance example's side (scripts/mend-weapon.ts) until its betrayal.
    sentiment(drones.name, playerFaction, { sentiment: 1 }),
  ],
  friendlyFire: [
    friendlyFire(CROSSFIRE_RAIDERS_FACTION, CROSSFIRE_RAIDERS_FACTION, { damage: 1 }),
    // The allegiance example's table: drones and players land nothing on each
    // other and shots pass, but a player's mend hit registers on a drone or a
    // teammate, and the `mending` policy heals it.
    friendlyFire(drones.name, playerFaction, { damage: 0 }),
    friendlyFire(playerFaction, drones.name, { damage: 0, dispatch: [mend] }),
    friendlyFire(playerFaction, playerFaction, { damage: 0, dispatch: [mend] }),
  ],
  entities: [
    ...equipmentSurfaceEntities,
    playerEntity,
    ...coopPresentationEntities,
    // DEV FIXTURE: positional sound events. Descriptor sounds on a weapon and
    // an enemy; see scripts/positional-sound.ts.
    positionalSoundShotgunEntity,
    positionalSoundGruntEntity,
    referencePistolEntity,
    referenceRifleEntity,
    referenceShotgunEntity,
    referencePlasmaBoltEntity,
    referenceRocketEntity,
    wieldableFixtureAutoEntity,
    wieldableFixturePressEntity,
    // DEMO: M10 skinned-animation grunt. Map-placeable via
    // `"classname" "anim_demo_grunt"`; see content/dev/maps/anim-demo.map.
    animDemoGruntEntity,
    // DEMO: M10 entity health + damage target. Map-placeable via
    // `"classname" "target_dummy"`; see content/dev/maps/combat-demo.map.
    targetDummyEntity,
    // Character meshes for map-cast variety. Map-placeable via
    // `"classname" "cyberpunk_warrior_f"` / `"sci_fi_trooper_m"`; see
    // content/dev/maps/campaign-test.map.
    cyberpunkWarriorEntity,
    sciFiTrooperEntity,
    referenceEnemyEntity,
    hordeEnemyEntity,
    // The Stances section of docs/scripting-reference.md as dev content: poses
    // that telegraph a mix-up of strikes. `"classname" "stance_surface_brute"`; in no map.
    stanceSurfaceEntity,
    // DEV FIXTURE: the damage-triangle playtest (scripts/damage-triangle.ts).
    shieldedEnemyEntity,
    elementalRifleEntity,
    // Statuses: fires `fire`, igniting enemies (scripts/status-hazards.ts).
    incendiaryRifleEntity,
    // DEV FIXTURE: four attack modes cycled on alt-fire (scripts/selector-rifle.ts).
    selectorRifleEntity,
    // DEV FIXTURE: the melee weapons and the quick melees (scripts/dev-blade.ts, dev-fists.ts,
    // dev-hammer.ts and reference-rifle.ts).
    devBladeEntity,
    devFistsEntity,
    devPunchEntity,
    rifleButtEntity,
    devHammerEntity,
    // The traps' single shot, and the limitator's and rifle squads' modal rifle.
    enemyRifleEntity,
    squadRifleEntity,
    limitatorEntity,
    // A mutant with a built-in modal cannon: `"classname" "cannon_brute"`.
    armCannonEntity,
    cannonBruteEntity,
    // The brute with poise and a knockdown: `"classname" "cannon_champion"`,
    // and the same on the closet residents' side.
    cannonChampionEntity,
    closetChampionEntity,
    // Fast melee skirmisher: `"classname" "shadow_hunter"`.
    shadowHunterEntity,
    // DEV FIXTURE: a player class and an enemy with their own `slopes`
    // (scripts/slope-course.ts), placed in maps/slope-course.map.
    climberPlayerEntity,
    slopeBruteEntity,
    // DEV FIXTURE: items to take and buy, and a player class with four weapon
    // slots and armour (scripts/supply-yard-items.ts), for maps/supply-yard.map.
    ...yardEntities,
    // Rifle squads: `"classname" "rifle_trooper"` / `"rifle_warrior"`.
    rifleTrooperEntity,
    rifleWarriorEntity,
    // Crossfire reference controls. Place `crossfire_raider` with either a
    // raider or sentinel peer to observe retaliation; `crossfire_sentinel`
    // remains on its player target under the same incoming damage.
    crossfireRaiderEntity,
    crossfireSentinelEntity,
    // Mutable-sentiment reference pair. Map-placeable via
    // `faction_sentiment_cabal` / `faction_sentiment_resistance`; tag both
    // `faction-sentiment-target` so their harm reaches the backstab policy.
    factionSentimentCabalEntity,
    factionSentimentResistanceEntity,
    // The allegiance co-op playtest (maps/allegiance-companion.map): a mend
    // sidearm pickup, `"classname" "mend_pistol"`, and the drone companion,
    // `"classname" "drone_companion"`.
    mendPistolEntity,
    droneCompanionEntity,
    ...referenceEntities,
    // Display-only mesh loops in maps/melee-preview.map.
    ...meleePreviewEntities,
  ],
});
