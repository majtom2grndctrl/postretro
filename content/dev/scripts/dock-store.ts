// Shared store declaration for the dock seam pair.
// Separate from level reactions so the mod manifest can register it safely.

import { defineStore } from "postretro";

// Which colour the lamps beyond the dock's doors show, from 1; 0 until the
// first arrival. Each arrival in either map (dock-seam.ts) moves it on by one.
export const dockStore = defineStore("dockSeam", {
  lampStep: { type: "number", default: 0, network: "shared" },
});
