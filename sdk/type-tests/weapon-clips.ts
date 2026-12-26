import { defineEntity, defineMod, defineReaction, defineWeaponPlacement } from "postretro";
import type { ArmsDescriptor, EntityTypeComponents, WeaponClips, WeaponDescriptor } from "postretro";
import { rumble } from "postretro/ui";

const magSeated = defineReaction("magSeated", rumble(0.3, 60));

// One body block, shared by every weapon of its kind.
const rifleBody = {
  idle: { state: "rifle_hold" },
  fire: { state: "rifle_fire" },
  reload: { state: "rifle_reload", events: { swap: { sound: "weapons/rifle_mag_in" } } },
};
const clips = {
  view: {
    idle: { clip: "idle" },
    fire: { clip: "fire", crossfadeMs: 0 },
    reload: {
      clip: "reload",
      events: {
        mag_out: { sound: "weapons/rifle_mag_out" },
        mag_in: { sound: "weapons/rifle_mag_in", emits: "magSeated" },
        slap: { emits: "magSeated" },
      },
    },
    draw: { clip: "draw" },
    putAway: { clip: "put_away" },
  },
  body: rifleBody,
} satisfies WeaponClips;
const arms = {
  model: "models/exo_red/arms.gltf",
  placement: defineWeaponPlacement({ positionFromCenter: { up: -0.25 } }),
} satisfies ArmsDescriptor;

const rifle = defineEntity({
  canonicalName: "rifle",
  components: {
    weapon: {
      damage: 12, range: 64, resolution: "hitscan",
      primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }] },
      viewmodel: "models/rifle/view.gltf",
      clips,
    },
  },
});
const mod = defineMod({ name: "Clips", id: "clips", version: "1", reactions: [magSeated], entities: [rifle] });

// Every entry, both views and the placement are optional.
const empty: Pick<WeaponDescriptor, "clips"> = { clips: {} };
const bodyOnly: WeaponClips = { body: { putAway: { state: "rifle_lower" } } };
const armsAlone: Pick<EntityTypeComponents, "arms"> = { arms: { model: "models/arms.gltf" } };

// @ts-expect-error Unknown view.
const viewTypo: WeaponClips = { veiw: {} };
// @ts-expect-error Unknown action.
const actionTypo: WeaponClips = { view: { holster: { clip: "idle" } } };
// @ts-expect-error A view entry needs its clip.
const noClip: WeaponClips = { view: { fire: { crossfadeMs: 0 } } };
// @ts-expect-error A view entry names a clip, not a state.
const stateInView: WeaponClips = { view: { fire: { state: "rifle_fire" } } };
// @ts-expect-error A body entry needs its state.
const noState: WeaponClips = { body: { fire: {} } };
// @ts-expect-error A body state owns its own fade.
const bodyFade: WeaponClips = { body: { fire: { state: "rifle_fire", crossfadeMs: 40 } } };
// @ts-expect-error A body event emits nothing.
const bodyEmits: WeaponClips = { body: { reload: { state: "r", events: { swap: { sound: "s", emits: "magSeated" } } } } };
// @ts-expect-error A body event needs its sound.
const silentBody: WeaponClips = { body: { reload: { state: "r", events: { swap: {} } } } };
// @ts-expect-error Arms need their model.
const noModel: ArmsDescriptor = { placement: {} };
// @ts-expect-error Unknown placement field.
const placementTypo: ArmsDescriptor = { model: "models/arms.gltf", placement: { offset: {} } };
void [
  arms, mod, empty, bodyOnly, armsAlone, viewTypo, actionTypo, noClip, stateInView, noState, bodyFade, bodyEmits,
  silentBody, noModel, placementTypo,
];
