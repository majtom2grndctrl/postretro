// What an item gives: handles make entries with `amount`, a weapon lists itself.
import {
  defineDefenseLayer, defineEntity, defineResource, defineStore, getGameState, read,
} from "postretro";
import type { AmountEntry, GiveEntry, TouchableDescriptor, WeaponDescriptor } from "postretro";

declare const weapon: WeaponDescriptor;
const { player } = getGameState();
const shells = defineResource("shells", { max: 50 });
const armor = defineDefenseLayer("armor");
const skills = defineStore("skills", {
  xp: { type: "number", default: 0, range: [0, 1000], perOwner: true },
  ready: { type: "boolean", default: false },
});
const shotgun = defineEntity({ canonicalName: "shotgun", components: { weapon } });
const prop = defineEntity({ canonicalName: "prop", components: { mesh: { model: "prop.glb" } } });

const entries: AmountEntry[] = [
  player.health.amount(25),
  shells.amount(read(skills.xp).plus(1)),
  armor.amount(50),
  skills.xp.amount(10),
];
const supplies: TouchableDescriptor = {
  gives: [...entries, shotgun], takeWhen: read(player.health).lt(50), credits: "everyone",
};
const owned: TouchableDescriptor = { ifOwned: [shells.amount(8)], takeWhen: true };

// @ts-expect-error only a weapon may be listed by itself
const notAWeapon: GiveEntry = prop;
// @ts-expect-error `ifOwned` cannot list a weapon
const weaponIfOwned: TouchableDescriptor = { ifOwned: [shotgun] };
// @ts-expect-error a Number is no rule
const numberRule: TouchableDescriptor = { takeWhen: read(player.health) };
// @ts-expect-error a boolean slot holds no amount
skills.ready.amount(1);
// @ts-expect-error the engine counts ammo by resource
player.ammo.amount(1);
// @ts-expect-error nobody else can be credited
const teamRule: TouchableDescriptor = { credits: "team" };

void [supplies, owned, notAWeapon, weaponIfOwned, numberRule, teamRule];
