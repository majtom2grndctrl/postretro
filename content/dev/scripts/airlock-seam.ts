// Airlock seam pair script (map airlock-seam-a): a worked seamless `level_seam`
// from docs/level-seams.md. Luau twin: airlock-seam.luau (map airlock-seam-b).
// Either file runs either map: each map's seam names its own reaction for an
// arriving player in its `on_arrive` key.
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel(_ctx: unknown) {
  const airlock = getMapEntities("seam", { tag: "airlock" });
  const lamps = getMapEntities("light", { tag: "airlock_lamp" });
  const westDoor = getMapEntities("mover", { tag: "airlock_door_west" });
  const eastDoor = getMapEntities("mover", { tag: "airlock_door_east" });
  const cover = getMapEntities("mover", { tag: "airlock_cover" }); // map A only

  // The lamps pulse while the door waits for the next map.
  const powering = defineReaction("airlock.powering", {
    sequence: lamps.flatMap((l) => l.pulse({ min: 0.2, max: 1.0, periodMs: 600 })),
  });
  // A fade that plays once leaves its last value in place, so this returns each
  // lamp to its authored brightness at once, before the maps change.
  const idle = defineReaction("airlock.idle", {
    sequence: lamps.flatMap((l) => l.fade({ from: 1.0, to: 1.0, periodMs: 1 })),
  });

  // Map B's `on_arrive`: the way ahead.
  const openAhead = defineReaction("airlock.openAhead", { sequence: eastDoor.flatMap((d) => d.start()) });
  // Map A's `on_arrive`. A is loaded fresh for a player who comes back, guards
  // and all, so the plate goes too: the button must work from the room again.
  const letOut = defineReaction("airlock.letOut", {
    sequence: [...westDoor, ...cover].flatMap((m) => m.start()),
  });
  const reactions = [powering, idle, openAhead, letOut];

  if (cover.length > 0) {
    // The last guard's death slides the plate off the button.
    const uncover = defineReaction("airlock.uncover", { sequence: cover.flatMap((c) => c.start()) });
    const guardsDown = defineReaction("airlock.guardsDown", {
      progress: { tag: "airlock_guard", at: 1, fire: "airlock.uncover" },
    });
    reactions.push(uncover, guardsDown);
  }

  return {
    reactions,
    seamEvents: airlock.flatMap((s) => [
      s.on("waiting", [powering]),
      s.on("ready", [idle]),
      s.on("cancelled", [idle]),
    ]),
  };
}
