import { activation, attackMode, defineAttack, defineAttackMode, defineDamageType, defineEntity, defineStance, defineStore, defineStrike, fists, read, type ActionVerb, type ActivationCharge, type AttackModeClips, type InventoryDescriptor, type KnockbackDescriptor, type Strike, type WeaponActivationDescriptor, type WeaponDescriptor, type WeaponSpeedDescriptor } from "postretro";

const steel = defineDamageType({ health: 1 });

// A strike is a handle named by its binding. Only `arc` is required.
const plain: Strike = defineStrike({ arc: 100 });
const slash = defineStrike({
  arc: 100,
  swingMs: 400,
  window: { startMs: 120, endMs: 200 },
  chain: { startMs: 260, endMs: 650 },
});
const overhead = defineStrike({
  arc: 50,
  reach: 2.6,
  damage: 55,
  damageType: steel,
  swingMs: 600,
  window: { startMs: 250, endMs: 330 },
  knockback: { speed: 9, direction: { forward: 1, up: 0.6 } },
  scale: { damage: activation.charge.times(5).plus(1), range: 1.5, knockbackSpeed: 0, resourceCost: 2 },
});
const rising = defineStrike("rising", { arc: 60 });

// One handle stands in many places: twice in a combo, in a mode, in two weapons.
const combo: WeaponActivationDescriptor = { trigger: "press", recoveryMs: 700, steps: [slash, slash, overhead] };
// A mode may hold the weapon in a pose of its own, in the shapes `clips` takes.
const lowPose: AttackModeClips = { view: { idle: { clip: "low_idle", crossfadeMs: 120 } }, body: { idle: { state: "blade_low" } } };
const lowStance = defineAttackMode({ label: "Low", primary: { trigger: "press", recoveryMs: 500, steps: [rising] }, clips: lowPose });
const highStance = defineAttackMode({ label: "High", rangeScale: 1.2, damageType: steel });
const blade = defineEntity({
  canonicalName: "blade",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      range: 2.2,
      knockback: { speed: 3 },
      primary: combo,
      secondary: attackMode.cycle(),
      modes: [highStance, lowStance],
    },
  },
});
const club = defineEntity({
  canonicalName: "club",
  components: {
    weapon: {
      resolution: "melee",
      damage: 12,
      range: 1.8,
      primary: { trigger: "hold", recoveryMs: 300, steps: [plain] },
      secondary: { trigger: "press", recoveryMs: 900, charge: { minMs: 100, fullMs: 800 }, steps: [overhead] },
    },
  },
});

// @ts-expect-error a mode poses the weapon's idle alone
const posedFire = defineAttackMode({ clips: { view: { fire: { clip: "slash" } } } });
// @ts-expect-error a body entry names a state, not a clip
const posedClip = defineAttackMode({ clips: { body: { idle: { clip: "low_idle" } } } });
// @ts-expect-error a strike needs its arc
const noArc = defineStrike({ reach: 2 });
// @ts-expect-error a strike has no pellets
const pellets = defineStrike({ arc: 90, pelletCount: 2 });
// @ts-expect-error a window needs both ends
const openWindow = defineStrike({ arc: 90, window: { startMs: 10 } });
// @ts-expect-error a damage type is a handle, not its name
const namedType = defineStrike({ arc: 90, damageType: "steel" });
// @ts-expect-error a strike has no projectile to scale
const projectileScale = defineStrike({ arc: 90, scale: { projectileSpeed: 2 } });
// @ts-expect-error a strike's name is not a strike
const namedStep: WeaponActivationDescriptor = { trigger: "press", recoveryMs: 0, steps: ["slash"] };
// @ts-expect-error an action holds strikes or shots, not both
const mixed: WeaponActivationDescriptor = { trigger: "press", recoveryMs: 0, steps: [slash, activation.shot()] };

const push = { speed: 4, direction: { right: -1 } } satisfies KnockbackDescriptor;
// @ts-expect-error a direction names right, up and forward
const backward: KnockbackDescriptor = { speed: 4, direction: { back: 1 } };

// Attack speed sits beside the other weapon speeds.
const skills = defineStore({
  fury: { type: "number", default: 0, range: [0, 1], perOwner: true, network: "ownerPrivate" },
});
const literalSpeed: WeaponSpeedDescriptor = { attack: 1.5 };
const furySpeed: WeaponSpeedDescriptor = { attack: read(skills.fury).plus(1) };
// @ts-expect-error a speed is a number or a Number expression
const namedSpeed: WeaponSpeedDescriptor = { attack: "fast" };

// An enemy swings its own strike, or a melee weapon it carries.
const claw = defineStrike({ arc: 90, reach: 2, damage: 8 });
const jab = defineAttack({ strike: claw, cooldownMs: 0, release: { animation: "punch_strike" } });
const leap = defineAttack({ strike: claw, cooldownMs: 6000, queueRange: 50, standoffDistance: 1.5 });
const cut = defineAttack({ weapon: blade, mode: lowStance, queueRange: 4 });
// @ts-expect-error a strike's name is not a strike
const namedStrike = defineAttack({ strike: "claw", cooldownMs: 800 });
// @ts-expect-error a strike attack keeps its own cooldown
const noCooldown = defineAttack({ strike: claw });
// @ts-expect-error damage belongs on the strike
const attackDamage = defineAttack({ strike: claw, cooldownMs: 800, damage: 4 });
// @ts-expect-error so does how far it reaches
const attackRange = defineAttack({ strike: claw, cooldownMs: 800, maxRange: 4 });
// @ts-expect-error and its damage type
const attackType = defineAttack({ strike: claw, cooldownMs: 800, damageType: steel });
// @ts-expect-error an attack names a strike or a weapon
const neither = defineAttack({ cooldownMs: 800 });
// @ts-expect-error a strike or a weapon, not both
const strikeAndWeapon = defineAttack({ strike: claw, cooldownMs: 800, weapon: blade });

// `at` names one clip event or a list of them, on a release and on an action.
const rest = defineStance({ animation: "idle" });
const flurry = defineAttack({ strike: claw, cooldownMs: 800, beginningStance: rest, release: { animation: "flurry", at: ["hit", "hit_2"] } });
const sweeping: ActionVerb = { attack: jab, at: ["hit", "hit_2"] };
const single: ActionVerb = { attack: jab, at: "hit" };
// @ts-expect-error `false` fires on entry, so it stands in no list
const entryInList = defineAttack({ strike: claw, cooldownMs: 800, beginningStance: rest, release: { animation: "flurry", at: ["hit", false] } });
// @ts-expect-error a wield swaps the hand at one event
const twoSwaps: ActionVerb = { wield: blade, at: ["swap", "swap_2"] };

void [flurry, sweeping, single, entryInList, twoSwaps];
void [jab, leap, cut, namedStrike, noCooldown, attackDamage, attackRange, attackType, neither, strikeAndWeapon];

// Quick melee swings a weapon handle, the SDK's `fists` among them, or nothing.
const punches: InventoryDescriptor = { loadout: [blade], quickMelee: fists };
const clubs: InventoryDescriptor = { loadout: [blade], quickMelee: club };
const none: InventoryDescriptor = { loadout: [blade], quickMelee: false };
// @ts-expect-error a weapon is a handle, not its name
const namedQuick: InventoryDescriptor = { loadout: [blade], quickMelee: "club" };
// @ts-expect-error only `false` turns quick melee off
const switchedOn: InventoryDescriptor = { loadout: [blade], quickMelee: true };
// So does a weapon, for as long as it is in hand. Omitted, the player's own answers.
const rifleShot: WeaponActivationDescriptor = { trigger: "hold", recoveryMs: 100, steps: [activation.shot()] };
const rifleBase = { resolution: "hitscan", damage: 10, range: 90, primary: rifleShot } satisfies WeaponDescriptor;
const butting: WeaponDescriptor = { ...rifleBase, quickMelee: club };
const punching: WeaponDescriptor = { ...rifleBase, quickMelee: fists };
const unarmed: WeaponDescriptor = { ...rifleBase, quickMelee: false };
// @ts-expect-error a weapon is a handle, not its name
const namedButt: WeaponDescriptor = { ...rifleBase, quickMelee: "club" };
// @ts-expect-error only `false` turns quick melee off
const buttOn: WeaponDescriptor = { ...rifleBase, quickMelee: true };

// A wind-up takes the entries that `clips` takes, on a strike's charge or a shot's.
const windUp: ActivationCharge = {
  minMs: 100,
  fullMs: 800,
  view: { clip: "windup", crossfadeMs: 60, events: { full: { sound: "sfx/hum", emits: "shiver" } } },
  body: { state: "windup", events: { full: { sound: "sfx/hum" } } },
};
const smash: WeaponActivationDescriptor = { trigger: "press", recoveryMs: 900, charge: windUp, steps: [overhead] };
const railShot: WeaponActivationDescriptor = { trigger: "press", recoveryMs: 900, charge: windUp, steps: [activation.shot()] };
// @ts-expect-error a wind-up in the view names a clip
const noWindUpClip: ActivationCharge = { minMs: 0, fullMs: 500, view: { crossfadeMs: 60 } };
// @ts-expect-error one on the body names a state
const bodyWindUpClip: ActivationCharge = { minMs: 0, fullMs: 500, body: { clip: "windup" } };

// A charge may refuse to be cancelled by a quick swing.
const stubborn: WeaponActivationDescriptor = {
  trigger: "press", recoveryMs: 0, steps: [activation.shot()],
  charge: { minMs: 0, fullMs: 500, interruptedBy: { quickMelee: false } },
};

void [butting, punching, unarmed, namedButt, buttOn, smash, railShot, noWindUpClip, bodyWindUpClip];
void [posedFire, posedClip, punches, clubs, none, namedQuick, switchedOn, stubborn, blade, club, noArc, pellets, openWindow, namedType, projectileScale, namedStep, mixed, push, backward, literalSpeed, furySpeed, namedSpeed];
