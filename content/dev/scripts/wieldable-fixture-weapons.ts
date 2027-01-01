import { activation, defineEntity } from "postretro";
import { ballistic } from "./damage-types";
import { fixtureAutoBullets, fixturePressShells } from "./resources";

const SMG_MODEL = "models/cyberpunk_weapons/smg/model.gltf";
const SHOTGUN_MODEL = "models/cyberpunk_weapons/shotgun/model.gltf";

export const wieldableFixtureAutoEntity = defineEntity({
  canonicalName: "wieldable_fixture_auto",
  components: {
    weapon: {
      damage: 8.0,
      damageType: ballistic,
      range: 48.0,
      primary: { trigger: "press", recoveryMs: 240.0, steps: [activation.shot()] },
      resolution: "hitscan",
      viewmodel: SMG_MODEL,
      // Authored from the SMG viewmodel's rigid `muzzle` socket.
      muzzleOffset: [0.0, 0.274, -0.567],
      clips: { body: { reload: { state: "rifle_reload" } } },
      ammo: {
        resource: fixtureAutoBullets,
        magazine: 9,
        reserve: 27,
        reloadMs: 450,
        reloadStyle: "magazine",
      },
    },
    mesh: { model: SMG_MODEL },
    touchable: { mode: "auto", radius: 1.0 },
  },
});

export const wieldableFixturePressEntity = defineEntity({
  canonicalName: "wieldable_fixture_press",
  components: {
    weapon: {
      damage: 18.0,
      damageType: ballistic,
      range: 48.0,
      primary: { trigger: "press", recoveryMs: 600.0, steps: [activation.shot()] },
      resolution: "hitscan",
      viewmodel: SHOTGUN_MODEL,
      // Authored from the shotgun viewmodel's rigid `muzzle` socket.
      muzzleOffset: [0.0, 0.34, -1.137],
      clips: { body: { reload: { state: "rifle_reload" } } },
      ammo: {
        resource: fixturePressShells,
        magazine: 5,
        reserve: 15,
        reloadMs: 550,
        reloadStyle: "perShell",
      },
    },
    mesh: { model: SHOTGUN_MODEL },
    touchable: { mode: "press", radius: 1.0 },
  },
});
