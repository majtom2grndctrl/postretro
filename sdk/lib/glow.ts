// Pure material-glow builders. Rust validates every value and names its path.
// See: context/lib/scripting.md §7
import type {
  AmmoGlow,
  ChargeGlow,
  CurveGlow,
  Glow,
  GlowLevel,
  HeatGlow,
  UnchargedGlow,
  WeaponGlow,
} from "postretro";
import { __glowFlickerSamples, __glowPulseSamples } from "./util/glow_shapes";

/** `glow.pulse` options. The engine rejects unknown keys. */
export type PulseGlowOptions = Readonly<{
  /** Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
  min: number;
  /** Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
  max: number;
  /** Milliseconds one full rise and fall takes. Finite, above 0. */
  periodMs: number;
  /** Linear `[r, g, b]` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged. */
  color?: readonly [number, number, number];
}>;

/** `glow.flicker` options. The engine rejects unknown keys. */
export type FlickerGlowOptions = Readonly<{
  /** Lowest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
  min: number;
  /** Highest strength, multiplying the material's `extras.emissive`. Finite, at least 0. */
  max: number;
  /** Runs of the 8-step pattern per second. Finite, above 0. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`. */
  rate: number;
  /** Linear `[r, g, b]` multiplied into the material's own glow colour, each channel in [0, 1]. Defaults to white, which leaves it unchanged. */
  color?: readonly [number, number, number];
}>;

/** Builders for what a model's glowing materials do. */
export type GlowBuilders = Readonly<{
  /** Hold one strength. Strength 0 keeps the material dark; declaring no glow leaves it as authored. Legal wherever a glow is. */
  steady(options: GlowLevel): Glow;
  /** Swell smoothly between `min` and `max`, looping. Legal wherever a glow is. */
  pulse(options: PulseGlowOptions): Glow;
  /** Stutter irregularly between `min` and `max`, looping. On a bright material, a swing from 0 to 1 at `rate` 1 already moves faster than the flash limiter allows, and the instant jump where the pattern restarts can be softened at any `rate`. Legal wherever a glow is. */
  flicker(options: FlickerGlowOptions): Glow;
  /** Run through authored strengths, blending between neighbours. Legal wherever a glow is. */
  curve(options: CurveGlow): Glow;
  /** Follow the weapon's heat from `cold` to `hot`. Legal only on `weapon.glow`, and only with a `heat` resource, or with `visualHeat` on a weapon without one. */
  byHeat(options: HeatGlow): UnchargedGlow;
  /** Follow the held charge from `idle`, a level or any other weapon glow, to `full`. Legal only on `weapon.glow`, and only when a lane of the weapon or of one of its modes has `charge`. */
  byCharge(options: ChargeGlow): WeaponGlow;
  /** Follow the weapon's magazine, or its carried resource count when magazineless, from `empty` to `full`. Legal only on `weapon.glow`, and only with an `ammo` block. */
  byAmmo(options: AmmoGlow): UnchargedGlow;
}>;

// The builder writes these fields, so an authored one is refused rather than
// overwritten.
function __refuseGlowField(kind: string, options: unknown, key: "kind" | "samples"): void {
  if ((options as Partial<Record<typeof key, unknown>> | null | undefined)?.[key] != null) {
    throw new TypeError(`glow.${kind}: \`${key}\` is not a field; the builder writes it. Spread the options, not a built glow`);
  }
}

// The authored fields pass through untouched, unknown ones included, so the
// engine judges them and names their path.
function __buildGlow(kind: string, options: unknown, samples?: number[]): any {
  __refuseGlowField(kind, options, "kind");
  const fields = typeof options === "object" && !Array.isArray(options) ? options : undefined;
  return Object.freeze(samples === undefined ? { ...fields, kind } : { ...fields, samples, kind });
}

// Bounds that are not numbers leave the samples out; the engine rejects the
// bound itself first.
function __buildSampledGlow(
  kind: string,
  options: { min: number; max: number },
  sample: (min: number, max: number) => number[],
): any {
  __refuseGlowField(kind, options, "kind");
  __refuseGlowField(kind, options, "samples");
  const { min, max } = options ?? {};
  const sampled = typeof min === "number" && typeof max === "number";
  return __buildGlow(kind, options, sampled ? sample(min, max) : undefined);
}

/** Builders for what a model's glowing materials do. Each returns plain data; none runs per frame. */
export const glow: GlowBuilders = Object.freeze({
  steady: (options: GlowLevel): Glow => __buildGlow("steady", options),
  pulse: (options: PulseGlowOptions): Glow => __buildSampledGlow("pulse", options, __glowPulseSamples),
  flicker: (options: FlickerGlowOptions): Glow => __buildSampledGlow("flicker", options, __glowFlickerSamples),
  curve: (options: CurveGlow): Glow => __buildGlow("curve", options),
  byHeat: (options: HeatGlow): UnchargedGlow => __buildGlow("byHeat", options),
  byCharge: (options: ChargeGlow): WeaponGlow => __buildGlow("byCharge", options),
  byAmmo: (options: AmmoGlow): UnchargedGlow => __buildGlow("byAmmo", options),
});
