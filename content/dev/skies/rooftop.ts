import { defineSky, drivenBy, horizonLayer, overheadLayer, streak } from "postretro/sky";
import { clouds, dust, power, storm, strike, tower } from "./controls";
import { cloudBank, cloudDeck, downtown } from "./layers";
import { night } from "./tokens";

// tools/measure_sky.py picks layers by their place in this list, farthest 0.
export const rooftop = defineSky({
  zenith: night.zenith,
  horizon: night.haze,
  wind: 90,
  moon: { angles: [-40, 200, 0], color: night.moon },
  cityGlow: { color: night.sodium, strength: drivenBy(power, { from: 0.14, to: 1 }) },
  layers: [
    overheadLayer({ image: "skies/stars", height: 2000, texel: 23 }),
    cloudDeck({ clear: clouds, height: 780, texel: 8, speed: 3 }),
    cloudDeck({
      clear: clouds,
      speed: drivenBy(storm, { from: 8, to: 60 }),
      glow: streak(strike, { order: ["skies/bolt_a", "skies/bolt_b"], width: 0.1, color: night.bolt }),
    }),
    downtown({ power, tower }),
    cloudBank({ image: "skies/near_bank", speed: 3 }),
    horizonLayer({
      image: "skies/dust",
      distance: 200,
      arc: 90,
      facing: 343,
      visible: drivenBy(dust, { order: "skies/dust_rise" }),
    }),
  ],
});
