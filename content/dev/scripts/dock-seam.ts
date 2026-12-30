// Dock seam pair script (map dock-seam-a): a platform that rides into a seamless
// `level_seam`, from docs/level-seams.md. Luau twin: dock-seam.luau (map
// dock-seam-b). Either file runs either map: the doors and the platform are the
// same in both, and each map's seam names its own reaction for an arriving
// player in its `on_arrive` key.
import { defineReaction, getMapEntities, read, updateState, wait } from "postretro";
import { onStateCrossing } from "postretro/ui";
import { dockStore } from "./dock-store";

// The shaft door is this far up before the platform sets off under it. At the
// landing it is the time to step aboard.
const DOOR_CLEAR_MS = 900;

// The lamps' colours, in the order arrivals bring them: red, amber, green, blue,
// violet, and red again. There are five so that up to four players arriving at once
// still change them.
const LAMP_COLORS = [
  { x: 1.0, y: 0.05, z: 0.03 },
  { x: 1.0, y: 0.45, z: 0.02 },
  { x: 0.05, y: 1.0, z: 0.1 },
  { x: 0.05, y: 0.15, z: 1.0 },
  { x: 0.7, y: 0.05, z: 1.0 },
];

export function setupLevel(_ctx: unknown) {
  const shaftDoor = getMapEntities("mover", { tag: "dock_door_west" });
  const hallDoor = getMapEntities("mover", { tag: "dock_door_east" });
  const platform = getMapEntities("mover", { tag: "dock_ride" });
  const lamps = getMapEntities("light", { tag: "dock_lamp" });

  const openShaft = shaftDoor.flatMap((d) => d.start());
  const toLanding = platform.flatMap((p) => p.goToPathNode("dock_ride_landing"));

  // The value both maps share. Each arrival, in either one, moves it on...
  const step = read(dockStore.lampStep);
  const nextStep = updateState(
    dockStore.lampStep,
    step.ge(LAMP_COLORS.length).select(1, step.plus(1)),
  );
  // ...and each map lights its own lamps by it.
  const colors = LAMP_COLORS.map((color, i) =>
    defineReaction(`dock.lamps${i + 1}`, {
      sequence: lamps.flatMap((l) => l.colorShift({ values: [color], periodMs: 1000 })),
    }));
  const crossings = colors.map((show, i) => onStateCrossing(step.eq(i + 1), [show]));

  // Map A's start room: the platform waits at the dock, so call it down.
  const call = defineReaction("dock.call", [...openShaft, wait(DOOR_CLEAR_MS), ...toLanding]);
  // The landing's console sends the platform to its other end, or back the way
  // it came if it is under way.
  const ride = defineReaction("dock.ride", [
    ...openShaft,
    wait(DOOR_CLEAR_MS),
    ...platform.flatMap((p) => p.reverse()),
  ]);
  // The platform's `close_event`: it is at the dock, so shut the door behind it.
  const docked = defineReaction("dock.docked", {
    sequence: shaftDoor.flatMap((d) => d.goToPathNode("dock_door_west_low")),
  });
  // Map B's `on_arrive`: the way ahead.
  const openAhead = defineReaction("dock.openAhead", [nextStep, ...hallDoor.flatMap((d) => d.start())]);
  // Map A's `on_arrive`: the ride back. A later arrival finds it sent already.
  const rideDown = defineReaction("dock.rideDown", [
    nextStep,
    ...openShaft,
    wait(DOOR_CLEAR_MS),
    ...toLanding,
  ]);

  return { reactions: [call, ride, docked, openAhead, rideDown, ...colors], crossings };
}
