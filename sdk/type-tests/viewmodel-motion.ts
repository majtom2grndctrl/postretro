import { defineMod, defineViewmodelMotion } from "postretro";
import type { ModManifest, ViewmodelMotionDescriptor, WeaponDescriptor } from "postretro";

// Every group with the fields it takes.
const rifleMotion = defineViewmodelMotion({
  lowered: { positionFromCenter: { up: -0.45 }, rotation: { pitch: -20 } },
  vault: { easeIn: 0.1, easeOut: 0.1 },
  quickMelee: { positionFromCenter: { right: 0.1, up: -0.2 }, rotation: { roll: 20 }, easeIn: 0.2, easeOut: 0.3 },
  lookLag: { yaw: 2, pitch: 1.5, settleRate: 14 },
  fireKick: { positionFromCenter: { forward: -0.03 }, rotation: { pitch: 1.5 }, tension: 18 },
  landingKick: { positionFromCenter: { up: -0.04 }, rotation: { pitch: -2 }, tension: 12 },
  reloadDip: { positionFromCenter: { up: -0.12 }, rotation: { roll: 12 }, easeIn: 0.2, easeOut: 0.2 },
  idleDrift: { positionFromCenter: { right: 0.004, up: 0.006 }, frequency: 0.25 },
});
// `false` turns a group off, and every group is optional.
const off = {
  lowered: false, vault: false, quickMelee: false, lookLag: false, fireKick: false, landingKick: false, reloadDip: false, idleDrift: false,
} satisfies ViewmodelMotionDescriptor;
const sparse = { vault: {}, quickMelee: {} } satisfies ViewmodelMotionDescriptor;
const weapon: Pick<WeaponDescriptor, "viewmodelMotion"> = { viewmodelMotion: rifleMotion };
const manifest: Pick<ModManifest, "defaultViewmodelMotion"> = { defaultViewmodelMotion: off };
const mod = defineMod({ name: "Motion", id: "motion", version: "1", defaultViewmodelMotion: rifleMotion });

// @ts-expect-error `true` names no pose.
const lit: ViewmodelMotionDescriptor = { lowered: true };
// @ts-expect-error A dip springs back over its shares, not by a tension.
const dipTension: ViewmodelMotionDescriptor = { quickMelee: { tension: 18 } };
// @ts-expect-error Unknown group.
const groupTypo: ViewmodelMotionDescriptor = { lookLagg: false };
// @ts-expect-error Unknown rotation field.
const typo: ViewmodelMotionDescriptor = { lowered: { rotation: { pich: 1 } } };
// @ts-expect-error Look lag needs its settle rate.
const noRate: ViewmodelMotionDescriptor = { lookLag: { yaw: 2 } };
// @ts-expect-error A kick needs its tension.
const noTension: ViewmodelMotionDescriptor = { fireKick: { rotation: { pitch: 1 } } };
// @ts-expect-error Idle drift needs its frequency.
const noFrequency: ViewmodelMotionDescriptor = { idleDrift: {} };
// @ts-expect-error Only a whole group can be `false`.
const partOff: ViewmodelMotionDescriptor = { lowered: { rotation: false } };
void [sparse, weapon, manifest, mod, lit, dipTension, groupTypo, typo, noRate, noTension, noFrequency, partOff];
