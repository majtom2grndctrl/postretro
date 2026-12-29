import { activation, attackMode, becomes, defineAttack, defineAttackMode, defineDamageType, defineEntity, defineStrike, players, type BoolRef } from "postretro";

const shock = defineDamageType({ health: 1 });
const shot = activation.shot();

// Modes are handles named by their bindings; a weapon lists them and names its
// default and a `select` target by handle.
const shockMode = defineAttackMode({ label: "SHOCK", damageType: shock });
const semi = defineAttackMode({ label: "SEMI" });
const burst = defineAttackMode({
  label: "BURST",
  primary: { trigger: "press", recoveryMs: 400, steps: [shot, activation.wait(60), shot] },
});
const pick = defineAttackMode("pick", { secondary: attackMode.select(burst) });
const selectorRifle = defineEntity({
  canonicalName: "selector_rifle",
  components: {
    weapon: {
      damage: 10,
      range: 30,
      resolution: "hitscan",
      primary: { trigger: "press", recoveryMs: 120, steps: [shot] },
      secondary: attackMode.cycle(),
      modes: [semi, burst, shockMode, pick],
      defaultMode: semi,
      modeSwitchMs: 250,
      sounds: { modeSelect: "weapons/selector_click" },
    },
  },
});

// An NPC attack takes the weapon's `defineEntity` value and a mode handle.
const spray = defineAttack({ weapon: selectorRifle, mode: burst, standoffDistance: 6 });

// @ts-expect-error a weapon's name is no longer a weapon reference
const named = defineAttack({ weapon: "selector_rifle", standoffDistance: 6 });
// @ts-expect-error a mode's name is no longer a mode reference
const namedMode = defineAttack({ weapon: selectorRifle, mode: "burst", standoffDistance: 6 });
const claw = defineStrike({ arc: 90, reach: 2, damage: 8 });
// @ts-expect-error a strike attack fires no mode
const strikeMode = defineAttack({ strike: claw, cooldownMs: 400, mode: burst });
// @ts-expect-error `attackMode.select` takes a handle
attackMode.select("burst");

// `attackMode.is` tests the applied mode: a Bool condition for player events.
const inBurst: BoolRef = attackMode.is(burst);
const onBurst = players().on(becomes(inBurst), ["burstReady"]);
// @ts-expect-error `attackMode.is` takes a handle
attackMode.is("burst");

void [spray, named, namedMode, strikeMode, onBurst];
