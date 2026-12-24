// Pure material-glow builders. Rust validates every value and names its path.
// See: context/lib/scripting.md §7
import type {
  CellGlow,
  ChargeGlow,
  CurveGlow,
  Glow,
  GlowLevel,
  HeatGlow,
  WeaponGlow,
} from "postretro";
import { flickerSamples, pulseSamples } from "./util/glow_shapes";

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
  /** Runs of the 8-step pattern per second. Finite, above 0. Each run dips several times, so a rate of 1 or more can already meet the flash limiter's cap of three flashes a second. */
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
  /** Stutter irregularly between `min` and `max`, looping. It dips several times per cycle, so a fast `rate` meets the flash limiter's cap of three flashes a second. Legal wherever a glow is. */
  flicker(options: FlickerGlowOptions): Glow;
  /** Run through authored strengths, blending between neighbours. Legal wherever a glow is. */
  curve(options: CurveGlow): Glow;
  /** Follow the weapon's heat from `cold` to `hot`. Legal only on `weapon.glow`, and only with a `heat` resource. */
  byHeat(options: HeatGlow): WeaponGlow;
  /** Follow the held charge from `idle` to `full`. Legal only on `weapon.glow`, and only when a lane of the weapon or of one of its modes has `charge`. */
  byCharge(options: ChargeGlow): WeaponGlow;
  /** Follow the weapon's cell from `empty` to `full`. Legal only on `weapon.glow`, and only with a `cell` resource. */
  byCell(options: CellGlow): WeaponGlow;
}>;

// The authored fields pass through untouched, unknown ones included, so the
// engine judges them and names their path; `kind` comes last so none can
// replace it.
function build(kind: string, options: unknown, samples?: number[]): any {
  const fields = typeof options === "object" && !Array.isArray(options) ? options : undefined;
  return Object.freeze(samples === undefined ? { ...fields, kind } : { ...fields, samples, kind });
}

// Bounds that are not numbers leave the samples out; the engine rejects the
// bound itself first.
function shaped(
  kind: string,
  options: { min: number; max: number },
  sample: (min: number, max: number) => number[],
): any {
  const { min, max } = options ?? {};
  const sampled = typeof min === "number" && typeof max === "number";
  return build(kind, options, sampled ? sample(min, max) : undefined);
}

/** Builders for what a model's glowing materials do. Each returns plain data; none runs per frame. */
export const glow: GlowBuilders = Object.freeze({
  steady: (options: GlowLevel): Glow => build("steady", options),
  pulse: (options: PulseGlowOptions): Glow => shaped("pulse", options, pulseSamples),
  flicker: (options: FlickerGlowOptions): Glow => shaped("flicker", options, flickerSamples),
  curve: (options: CurveGlow): Glow => build("curve", options),
  byHeat: (options: HeatGlow): WeaponGlow => build("byHeat", options),
  byCharge: (options: ChargeGlow): WeaponGlow => build("byCharge", options),
  byCell: (options: CellGlow): WeaponGlow => build("byCell", options),
});
