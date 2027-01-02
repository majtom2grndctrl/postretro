// DEV FIXTURE — what the supply yard holds (maps/supply-yard.map): items to
// take and to buy, what its shop, machine and vault sell, and a player class
// with few weapon slots and plain armour. `start-script.ts` registers it all;
// scripts/supply-yard.ts is the level script, scripts/supply-yard-hud.ts the HUD.
// See: docs/scripting-reference.md (Items)

import { defineEntity, defineStore, defineTransaction, getGameState, read } from "postretro";
import { armor } from "./defenses";
import { devPunchEntity } from "./dev-fists";
import { playerEntity } from "./player";
import { referencePistolEntity } from "./reference-pistol";
import { cash, plasma, shellsBuck } from "./resources";
import { wieldableFixtureAutoEntity } from "./wieldable-fixture-weapons";

const { occupancy, player } = getGameState();

// Once anyone pays, the vault's door is open for everyone, and stays open for the
// run: a saved game and a return to the map find it open. Each player holds their
// own keys.
export const yardStore = defineStore("supplyYard", {
  vaultOpen: { type: "number", default: 0, range: [0, 1], network: "shared", persist: "run" },
  keys: { type: "number", default: 0, range: [0, 99], perOwner: true, network: "ownerPrivate" },
});

// The dev mod ships no item props, so plain shapes and weapon models stand in.
export const yardMedkitEntity = defineEntity({
  canonicalName: "yard_medkit",
  components: {
    mesh: { model: "models/scripted-run/red-weapon.gltf" },
    touchable: { label: "Medkit", gives: [player.health.amount(25)], sound: "sfx/test_tone" },
  },
});
export const yardArmorEntity = defineEntity({
  canonicalName: "yard_armor",
  components: {
    mesh: { model: "models/scripted-run/slab.gltf" },
    touchable: { label: "Armour", gives: [armor.amount(50)], sound: "weapons/rifle_bolt_release" },
  },
});
export const yardShellsEntity = defineEntity({
  canonicalName: "yard_shells",
  components: {
    mesh: { model: "models/cyberpunk_weapons/grenade/model.gltf" },
    touchable: { label: "Shells", gives: [shellsBuck.amount(8)], sound: "weapons/shotgun_shell_load" },
  },
});
export const yardPlasmaEntity = defineEntity({
  canonicalName: "yard_plasma",
  components: {
    mesh: { model: "models/scripted-run/blue-weapon.gltf" },
    touchable: { label: "Plasma", gives: [plasma.amount(50)], sound: "weapons/rifle_mag_in" },
  },
});
// One player takes it and everyone is paid.
export const yardCashEntity = defineEntity({
  canonicalName: "yard_cash",
  components: {
    mesh: { model: "models/cyberpunk_weapons/c4/model.gltf" },
    touchable: {
      label: "Cash",
      gives: [cash.amount(100)],
      credits: "everyone",
      sound: "weapons/pistol_slide_release",
    },
  },
});
export const yardKeyEntity = defineEntity({
  canonicalName: "yard_key",
  components: {
    mesh: { model: "models/cyberpunk_weapons/melee_baton/model.gltf" },
    touchable: {
      mode: "press",
      label: "Vault key",
      gives: [yardStore.keys.amount(1)],
      sound: "weapons/shotgun_pump_back",
    },
  },
});
// The fixture SMG, taken by button: the third weapon of the pile.
export const yardSmgEntity = defineEntity({
  canonicalName: "yard_smg",
  components: {
    ...wieldableFixtureAutoEntity.components,
    touchable: { mode: "press", label: "SMG" },
  },
});

// Starts with a pistol and three free slots. With all four full, the action key
// leaves a weapon where it lies and the trade key swaps the one in hand for it.
// Its armour never recharges, so the plate in the clinic has something to mend.
// A `player_spawn` picks this class with `entity_class player_yard`.
export const yardPlayerEntity = defineEntity({
  canonicalName: "player_yard",
  ghost: true,
  components: {
    ...playerEntity.components,
    health: { ...playerEntity.components.health, layers: [{ layer: armor, capacity: 100 }] },
    inventory: {
      loadout: [referencePistolEntity],
      slots: 4,
      whenFull: "leave",
      quickMelee: devPunchEntity,
    },
    mesh: {
      ...playerEntity.components.mesh,
      mounts: [
        ...playerEntity.components.mesh.mounts,
        { item: yardSmgEntity, attachments: { hand_r: "models/cyberpunk_weapons/smg/exo_red.gltf" } },
      ],
    },
  },
});

// Only for a player still at the counter, whose trigger is tagged `yard_shop`.
const atShop = read(occupancy.tag("yard_shop").inside);
export const SHELLS_PRICE = 50;
export const PATCH_UP_PRICE = 120;
export const buyYardShells = defineTransaction({
  cost: [cash.amount(SHELLS_PRICE)],
  gives: [shellsBuck.amount(8)],
  when: atShop,
});
export const sellYardShells = defineTransaction({
  cost: [shellsBuck.amount(8)],
  gives: [cash.amount(25)],
  when: atShop,
});
// Sold while either part would help.
export const buyYardPatchUp = defineTransaction({
  cost: [cash.amount(PATCH_UP_PRICE)],
  gives: [player.health.amount(100), armor.amount(100)],
  when: atShop,
});
// A vending machine and a door that costs money, each sold by a trigger.
export const VAULT_PRICE = 300;
export const vendYardShells = defineTransaction({ cost: [cash.amount(SHELLS_PRICE)], gives: [shellsBuck.amount(8)] });
export const openYardVault = defineTransaction({
  cost: [cash.amount(VAULT_PRICE)],
  gives: [yardStore.vaultOpen.amount(1)],
});

export const yardEntities = [
  yardMedkitEntity,
  yardArmorEntity,
  yardShellsEntity,
  yardPlasmaEntity,
  yardCashEntity,
  yardKeyEntity,
  yardSmgEntity,
  yardPlayerEntity,
];
export const yardTransactions = [buyYardShells, sellYardShells, buyYardPatchUp, vendYardShells, openYardVault];
