// Each stand in melee-preview.map loops one embedded clip on an ordinary
// mesh. Nothing here fires a weapon or changes the player's inventory.
import { defineEntity } from "postretro";

function stands(model: string, clips: string[]) {
  return clips.map((clip) => defineEntity({
    canonicalName: `preview_${model}_${clip}`,
    components: {
      mesh: {
        model: `models/${model}/view.gltf`,
        animations: { preview: { clip, loop: true } },
        defaultState: "preview",
      },
    },
  }));
}

export const meleePreviewEntities = [
  ...stands("blade", ["high_idle", "low_idle", "slash", "overhead", "rising"]),
  ...stands("fists", ["idle", "jab", "cross"]),
  ...stands("hammer", ["idle", "slam", "sweep"]),
];
