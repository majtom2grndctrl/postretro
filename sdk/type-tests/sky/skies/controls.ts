// skies/controls.ts
import { defineSkyControl } from "postretro/sky";

export const power = defineSkyControl();            // starts at 1
export const clouds = defineSkyControl();
export const tower = defineSkyControl();
export const dust = defineSkyControl({ start: 0 });
export const strike = defineSkyControl({ start: 0 });
export const storm = defineSkyControl({ start: 0 });
