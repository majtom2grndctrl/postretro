import { defineReaction, getMapGroups } from "postretro";

export function setupLevel() {
  const traps = getMapGroups("dart_trap").map((trap) => {
    const plates = trap.getMapEntities("trigger", { tag: "plate" });
    const launchers = trap.getMapEntities("trap", { tag: "launcher" });
    const lamps = trap.getMapEntities("light", { tag: "warning" });
    const spring = defineReaction([
      lamps.map((lamp) => lamp.fade({ from: 0, to: 1, periodMs: 800 })),
      launchers.map((launcher) => launcher.fire()),
    ]);
    return { spring, steps: plates.map((plate) => plate.on("enter", [spring])) };
  });
  return {
    reactions: traps.map((t) => t.spring),
    triggerEvents: traps.flatMap((t) => t.steps),
  };
}
