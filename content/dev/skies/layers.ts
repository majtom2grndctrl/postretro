import {
  blink,
  defineSkyLayer,
  drivenBy,
  horizonLayer,
  overheadLayer,
  type OverheadLayer,
  type SkyControl,
} from "postretro/sky";

type CloudDeckProps = { clear: SkyControl } & Partial<Pick<OverheadLayer, "height" | "texel" | "speed" | "glow">>;

// The clouds open from over the falling tower, which stands at 343.
export const cloudDeck = defineSkyLayer(({ clear, height = 300, texel = 4.5, speed = 8, glow }: CloudDeckProps) =>
  overheadLayer({
    image: "skies/clouds",
    dither: "skies/cloud_dither",
    height,
    texel,
    speed,
    glow,
    visible: drivenBy(clear, { order: "skies/opening", span: 4000, facing: 343 }),
  }));

// Two halves of the horizon: a layer that drifts spans no more. Each thins out
// toward its ends, so the pair parts where the wind comes from and goes to.
export const cloudBank = defineSkyLayer(({ image, speed }: { image: string; speed: number }) =>
  [0, 180].map((facing) => horizonLayer({ image, dither: "skies/cloud_dither", arc: 180, facing, speed })));

// Both skylines and the bank between them, farthest first. The signs hang on the
// near one, so they darken and fall with it.
export const downtown = defineSkyLayer(({ power, tower }: { power: SkyControl; tower: SkyControl }) => {
  const near = {
    distance: 240,
    visible: drivenBy(tower, { order: "skies/near_fall" }),
  };
  const blackout = drivenBy(power, { order: "skies/near_power", transition: "stutter" });
  return [
    horizonLayer({
      image: "skies/far_city",
      distance: 900,
      glow: drivenBy(power, { order: "skies/far_power" }),
    }),
    cloudBank({ image: "skies/far_bank", speed: 5 }),
    horizonLayer({
      ...near,
      image: "skies/near_city",
      emissive: 2.4,
      glow: [blackout, blink({ order: "skies/near_life", seconds: 280 })],
    }),
    horizonLayer({
      ...near,
      image: "skies/signs",
      glow: [blackout, blink({ order: "skies/signs_chase", seconds: 3 })],
    }),
  ];
});
