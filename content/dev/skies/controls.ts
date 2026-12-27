// What level scripts move in the sky: 1 is whole, 0 is gone.
import { defineSkyControl } from "postretro/sky";

export const power = defineSkyControl();
export const clouds = defineSkyControl();
export const tower = defineSkyControl();
export const dust = defineSkyControl({ start: 0 });
export const strike = defineSkyControl({ start: 0 });
export const storm = defineSkyControl({ start: 0 });
