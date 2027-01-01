// Entity addressing: map members, groups and subject tokens.
// See: context/lib/scripting.md §12 (Entity addressing)
import * as Postretro from "postretro";
import {
  type GroupCommand,
  type MapGroupHandle,
  type SequenceStep,
  type SubjectTokenCommand,
  type TriggerEventParams,
  defineReaction,
  defineResource,
  defineTriggerEvent,
  getGravity,
  getMapEntities,
  getMapGroups,
  npcs,
  players,
  setGravity,
  wait,
} from "postretro";

// Members: each map kind yields its own handle, with exactly its verbs.
const doors = getMapEntities("mover", { tag: "door" });
const plates = getMapEntities("trigger");
const lights = getMapEntities("light", { tag: "alarm" });
const fogs = getMapEntities("fog");
const signs = getMapEntities("emissive", { tag: "bar_sign" });
const emitters = getMapEntities("emitter");
const closets = getMapEntities("spawner", { tag: "closet_spawner" });

const memberSteps: SequenceStep[] = [
  ...doors.flatMap((m) => m.start()),
  ...lights.flatMap((l, i) => l.pulse({ min: 0.3, max: 1, periodMs: 400 + i * 50 })),
  ...fogs.flatMap((f) => f.pulseSaturation({ min: 0, max: 1, periodMs: 500 })),
  ...signs.flatMap((e) => e.flicker({ min: 0.3, max: 1, rate: 6 })),
  ...signs.flatMap((e) => e.fade({ from: 1, to: 0, periodMs: 750 })),
  ...closets.flatMap((s) => s.fire()),
];
const spawnedTags: ReadonlyArray<string> = closets[0].spawnedTags;
const thrown: string = emitters[0].component.particles;
const rateScale: number = emitters[0].component.rateScale;
// An emissive member reads its authored range and scripted state.
const glow = signs[0].component;
const glowRange: [number, number, number, ReadonlyArray<number>] = [glow.min, glow.max, glow.brightness, glow.color];
// Static writes are tag-targeted primitives; none carries the authored range.
defineReaction("powerCut", { primitive: "setEmissiveBrightness", tag: "bar_sign", args: { brightness: 0 } });
defineReaction("doorLocked", { primitive: "setEmissiveColor", tag: "status_lamp", args: { color: [1, 0.05, 0.02] } });
// Descriptor-only lights resolve by tag when the reaction fires. Null clears.
defineReaction("alarm.clear", {
  primitive: "setLightAnimation", tag: "alarm", args: null,
});
// Members are plain arrays the author inspects.
const sorted = lights.sort((a, b) => a.position.x - b.position.x);

// @ts-expect-error NPCs are a group, not a map kind.
getMapEntities("npc");
// @ts-expect-error `transform` is not a map kind.
getMapEntities("transform");
// @ts-expect-error A light member has no mover verbs.
lights[0].start();
// @ts-expect-error An emitter member is a snapshot with no verbs.
emitters[0].fire();
// @ts-expect-error A spawner member has no light verbs.
closets[0].pulse({ min: 0, max: 1, periodMs: 1 });
// @ts-expect-error An emissive member has no fog saturation verbs.
signs[0].pulseSaturation({ min: 0, max: 1, periodMs: 1 });
// @ts-expect-error An emissive step's brightness is a number.
const badBrightness: Postretro.SetEmissiveBrightnessStep = { id: signs[0].id, primitive: "setEmissiveBrightness", args: { brightness: "0" } };

// Map groups: each answers `getMapEntities` for what stands inside it.
const dartTraps: MapGroupHandle[] = getMapGroups("dart_trap");
const trapSteps: SequenceStep[] = dartTraps.flatMap((trap) => [
  ...trap.getMapEntities("trap", { tag: "launcher" }).flatMap((launcher) => launcher.fire()),
  ...trap.getMapEntities("light").flatMap((lamp) => lamp.fade({ from: 0, to: 1, periodMs: 800 })),
]);
// @ts-expect-error A map group is found by name.
getMapGroups();
// @ts-expect-error A map group has no tags of its own.
dartTraps[0].tags;
// @ts-expect-error A map group's members are map kinds only.
dartTraps[0].getMapEntities("npc");

// Groups: one descriptor per verb, legal as a body and directly as a step.
const shells = defineResource("shells");
const closet = npcs({ tag: "closet" });
const everyNpc = npcs();
const resupply = defineReaction("closet.resupply", players().grantResource(shells, 8));
const reveal = defineReaction("closet.reveal", {
  sequence: [...memberSteps, closet.update({ aggro: true }), closet.damage(5), everyNpc.damage(1)],
});
const groupStep: GroupCommand = players().grantHealth(10);

// @ts-expect-error A group has no length.
closet.length;
// @ts-expect-error A group has no members to map over.
closet.map((npc: unknown) => npc);
// @ts-expect-error A group is not indexable.
players()[0];
// @ts-expect-error `fire` is not an NPC-group verb.
npcs().fire();
// @ts-expect-error NPC groups have no resource grants.
npcs().grantHealth(5);
// @ts-expect-error `update` is an NPC verb, not a player verb.
players().update({ aggro: true });
// Retired spellings are reached by element access so the retired-name grep
// gate over `sdk/` stays clean; each must still fail to compile.
// @ts-expect-error The free target-taking verbs retired with plain tag targets: `damage` taking a tag string.
Postretro["damage"]("boss", 10);
// @ts-expect-error `enemies` retired; NPCs are `npcs({ tag })`.
Postretro["enemies"]({ tag: "closet" });
// @ts-expect-error `world` dissolved into `getMapEntities`, `getGravity` and `setGravity`.
Postretro["world"];
// @ts-expect-error The raw world query stays out of the author-facing typedefs.
Postretro["worldQuery"]({ component: "light" });
// @ts-expect-error Group-step updates are a closed, typed partial.
closet.update({ aggression: true });

// Subject tokens: one descriptor per verb, legal as a body and, unspread, as a
// step before any `wait` — the same dual use a group command has.
const patchUp = defineReaction((on: TriggerEventParams) => on.activators.grantHealth(25));
const shut = defineReaction((on: TriggerEventParams) => on.trigger.disarm());
const ambush = defineReaction((on: TriggerEventParams) => ({
  sequence: [on.activators.grantHealth(10), on.trigger.disarm(), closet.damage(5), ...wait(800), everyNpc.damage(1)],
}));
declare const fired: TriggerEventParams;
const tokenStep: SubjectTokenCommand = fired.activators.grantHealth(5);
const armStep: SequenceStep = fired.trigger.arm();
defineReaction((on: TriggerEventParams) => ({
  // @ts-expect-error A token command is one descriptor, not a step array to spread.
  sequence: [...on.trigger.disarm()],
}));

// Trigger events: a member's `on` is volume-keyed for `setupLevel`; a mod
// rule is tag-keyed for `ModManifest`.
const memberEvents = plates.flatMap((t) => [t.on("enter", [reveal]), t.on("exit", ["closet.patchUp"])]);
const level: Postretro.LevelManifest = { reactions: [reveal, resupply], triggerEvents: memberEvents };
const modRule = defineTriggerEvent({ tag: "story", event: "enter", fire: [resupply], levels: ["campaign"] });
// @ts-expect-error A tag-keyed rule belongs in `ModManifest.triggerEvents`, not a level.
const badLevel: Postretro.LevelManifest = { reactions: [], triggerEvents: [modRule] };
// @ts-expect-error Trigger events publish only enter and exit.
plates[0].on("stay", [reveal]);

// Gravity.
setGravity(getGravity() * 0.5);

void spawnedTags;
void [thrown, rateScale];
void glowRange;
void badBrightness;
void sorted;
void groupStep;
void patchUp;
void shut;
void ambush;
void tokenStep;
void armStep;
void level;
void badLevel;
