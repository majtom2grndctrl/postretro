// skies/layers.ts
import { blink, defineSkyLayer, drivenBy, horizonLayer, overheadLayer, type OverheadLayer, type SkyControl } from "postretro/sky";

type CloudDeckProps = { clear: SkyControl } & Partial<Pick<OverheadLayer, "height" | "texel" | "speed" | "glow">>;

export const cloudDeck = defineSkyLayer(({ clear, height = 300, texel = 4.5, speed = 8, glow }: CloudDeckProps) =>
  overheadLayer({
    image: "skies/clouds",                        // clouds.png, clouds_n.png
    height,                                       // metres
    texel,                                        // metres
    speed,                                        // metres a second
    glow,
    visible: drivenBy(clear, { order: "skies/opening", span: 4000, facing: 343 }),
  }));

export const downtown = defineSkyLayer(({ power, tower }: { power: SkyControl; tower: SkyControl }) => [
  horizonLayer({ image: "skies/far_city", distance: 900, glow: drivenBy(power, { order: "skies/far_power" }) }),
  horizonLayer({
    image: "skies/near_city",                     // near_city.png, near_city_e.png
    distance: 240,                                // metres; absent: no parallax
    emissive: 2.4,                                // scales near_city_e.png, as in materials.toml
    glow: [
      drivenBy(power, { order: "skies/near_power", transition: "stutter" }),
      blink({ order: "skies/near_life", seconds: 280 }),
    ],
    visible: drivenBy(tower, { order: "skies/near_fall" }),
  }),
]);
