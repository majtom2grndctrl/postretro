// skies/rooftop.ts
import { defineSky, drivenBy, horizonLayer, overheadLayer, streak } from "postretro/sky";
import { clouds, dust, power, storm, strike, tower } from "./controls";
import { cloudDeck, downtown } from "./layers";
import { night } from "./tokens";

export const rooftop = defineSky({
  zenith: night.zenith,
  horizon: night.haze,
  wind: 90,                                       // degrees, as TrenchBroom's angle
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
    horizonLayer({ image: "skies/dust", distance: 200, arc: 90, facing: 343, visible: drivenBy(dust, { order: "skies/dust_rise" }) }),
  ],
});
