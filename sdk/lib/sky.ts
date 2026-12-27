// postretro/sky: the sky, layer and control declarations a mod's sky module builds from.
// Everything here is plain data. `crates/sky` checks it and supplies the defaults,
// and no builder throws: a throw would cost every script that imports the file.
// See: context/lib/scripting.md §2 (Sky declarations).

import type { SequenceStep } from "./data_script";

/** Linear RGB. */
export type SkyColor = readonly [number, number, number];

/** How a texel switches as a control passes it: `"stutter"` relights it twice on the way, `"fade"` eases it, `"cut"` switches it once. */
export type SkyTransition = "stutter" | "fade" | "cut";

/** A number from 0 to 1 that level scripts move: 1 is whole, 0 is gone. Declare with `defineSkyControl`. */
export type SkyControl = {
  readonly kind: "skyControl";
  readonly name: string;
  readonly start: number;
  /** Ramp from the current value to `value` (0 to 1) over `periodMs`; with none, at once. */
  set(value: number, options?: { periodMs?: number }): SequenceStep[];
  /** Run from 0 to 1 over `periodMs` once, and rest at 0. */
  play(options: { periodMs: number }): SequenceStep[];
};

/** Where an order map lies on an overhead layer. */
export type SkyOrderPlace = {
  /** Metres of sky the order map covers, centred straight overhead. Absent: the whole layer. */
  span?: number;
  /** Degrees the order map's top points. */
  facing?: number;
};

export type DrivenByOptions = SkyOrderPlace & {
  /** Order map under `textures/`, no extension: black goes first, white last. Absent: every texel together. */
  order?: string;
  /** Default `"cut"`. */
  transition?: SkyTransition;
};

export type StreakOptions = SkyOrderPlace & {
  /** Order map, or a list giving one per play. */
  order: string | readonly string[];
  /** Share of the control's travel that is lit at once, above 0 to 1. */
  width: number;
  /** Default white. */
  color?: SkyColor;
};

export type BlinkOptions = SkyOrderPlace & {
  order?: string;
  /** Length of one loop. */
  seconds: number;
  /** Share of each loop a texel is on. Default 0.8. */
  share?: number;
};

export type DrivenByHelper = DrivenByOptions & { readonly bind: "drivenBy"; readonly control: SkyControl };
export type StreakHelper = StreakOptions & { readonly bind: "streak"; readonly control: SkyControl };
export type BlinkHelper = BlinkOptions & { readonly bind: "blink" };

/** A number that follows a control: `from` with it at 0, `to` with it at 1. */
export type SkyDrivenNumber = {
  readonly bind: "drivenNumber";
  readonly control: SkyControl;
  readonly from: number;
  readonly to: number;
};

/** What decides which texels glow. A list is on where all of its helpers are. */
export type SkyGlow = DrivenByHelper | StreakHelper | BlinkHelper | readonly (DrivenByHelper | StreakHelper | BlinkHelper)[];
/** What decides which texels show. A list is on where all of its helpers are. */
export type SkyVisible = DrivenByHelper | BlinkHelper | readonly (DrivenByHelper | BlinkHelper)[];

type SharedLayer = {
  /** Image under `textures/`, no extension. `name_n.png` holds its normals, `name_e.png` its glow. */
  image: string;
  /** A small grayscale tile under `textures/`, no extension, that stays still in the sky and frays the image's soft edges: where paint is partly clear, its black cells go first and its white ones last. */
  dither?: string;
  /** Metres a second along the sky's wind. A horizon layer takes the part that crosses its centre, and thins toward its ends if it drifts. */
  speed?: number | SkyDrivenNumber;
  /** Scales the `_e` image, as in `materials.toml`. Default 1. */
  emissive?: number;
  glow?: SkyGlow;
  visible?: SkyVisible;
};

/** A flat sheet of the image overhead. */
export type OverheadLayer = SharedLayer & {
  /** Metres above the sky's centre. */
  height: number;
  /** Metres one texel covers. */
  texel: number;
  /** Degrees the sheet leans toward `facing`, 0 to 80. Default 0. */
  tilt?: number;
  /** Bearing a tilted sheet comes down toward. Default 0. */
  facing?: number;
};

/** The image standing round the horizon. */
export type HorizonLayer = SharedLayer & {
  /** Metres away, for parallax. Absent: the layer never shifts. */
  distance?: number;
  /** Degrees the image spans. Default 360. */
  arc?: number;
  /** Bearing of the image's centre. Default 0. */
  facing?: number;
};

/** One layer of a sky, as `overheadLayer` and `horizonLayer` make it. */
export type SkyLayer =
  | (OverheadLayer & { readonly kind: "overhead"; readonly from?: string | null })
  | (HorizonLayer & { readonly kind: "horizon"; readonly from?: string | null })
  | { readonly kind: "failed"; readonly from: string | null; readonly reason: string };

/** Layers farthest first. Lists nest at any depth. */
export type SkyLayers = SkyLayer | readonly SkyLayers[];

export type SkyDeclaration = {
  zenith: SkyColor;
  horizon: SkyColor;
  /** Degrees the wind blows toward, as TrenchBroom's angle. */
  wind: number;
  moon: { angles: readonly [number, number, number]; color: SkyColor };
  cityGlow: { color: SkyColor; strength: number | SkyDrivenNumber };
  layers: readonly SkyLayers[];
};

export type Sky = SkyDeclaration & { readonly kind: "sky"; readonly name: string };

const NAME_DIAGNOSTIC =
  " takes its name from a direct top-level const in TypeScript compiled by scripts-build; otherwise pass the name first";

/**
 * Declare a control. `start` (0 to 1, default 1) is its value when a level loads.
 * Omit `name` only in a direct top-level `const`.
 */
export function defineSkyControl(options?: { start?: number }): SkyControl;
export function defineSkyControl(name: string, options?: { start?: number }): SkyControl;
export function defineSkyControl(
  nameOrOptions?: string | { start?: number },
  options?: { start?: number },
): SkyControl {
  if (typeof nameOrOptions !== "string") throw new TypeError("defineSkyControl" + NAME_DIAGNOSTIC);
  const name = nameOrOptions;
  const control = { kind: "skyControl" as const, name, start: options?.start ?? 1 };
  // Not enumerable: the sky document carries a control's data alone.
  Object.defineProperties(control, {
    set: {
      value: (value: number, setOptions?: { periodMs?: number }): SequenceStep[] => {
        const args: Record<string, unknown> = { control: name, value };
        if (setOptions?.periodMs !== undefined) args.periodMs = setOptions.periodMs;
        return [{ primitive: "setSkyControl", args } as SequenceStep];
      },
    },
    play: {
      value: (playOptions: { periodMs: number }): SequenceStep[] => [
        { primitive: "playSkyControl", args: { control: name, periodMs: playOptions?.periodMs } } as SequenceStep,
      ],
    },
  });
  return Object.freeze(control) as SkyControl;
}

/** Declare a sky. `materials.toml` names it. Omit `name` only in a direct top-level `const`. */
export function defineSky(sky: SkyDeclaration): Sky;
export function defineSky(name: string, sky: SkyDeclaration): Sky;
export function defineSky(nameOrSky: string | SkyDeclaration, sky?: SkyDeclaration): Sky {
  if (typeof nameOrSky !== "string") throw new TypeError("defineSky" + NAME_DIAGNOSTIC);
  return { ...(sky as SkyDeclaration), kind: "sky", name: nameOrSky };
}

/** Marks each layer `build` made with its function's name, keeping an inner function's. */
function markLayers(made: unknown, from: string | null): SkyLayers {
  if (Array.isArray(made)) return made.map((layer) => markLayers(layer, from));
  if (made === null || typeof made !== "object") {
    return { kind: "failed", from, reason: "it returned no layer" };
  }
  return ("from" in made ? made : { ...made, from }) as SkyLayer;
}

/**
 * Wrap a function that builds one layer or a list of them. A throw inside it costs
 * that layer alone: the sky builds without it, and every script that imports the
 * sky still runs.
 */
export function defineSkyLayer<Props = void>(build: (props: Props) => SkyLayers): (props: Props) => SkyLayers;
export function defineSkyLayer<Props = void>(name: string, build: (props: Props) => SkyLayers): (props: Props) => SkyLayers;
export function defineSkyLayer<Props = void>(
  nameOrBuild: string | ((props: Props) => SkyLayers),
  build?: (props: Props) => SkyLayers,
): (props: Props) => SkyLayers {
  const from = typeof nameOrBuild === "string" ? nameOrBuild : null;
  const make = (typeof nameOrBuild === "string" ? build : nameOrBuild) as (props: Props) => SkyLayers;
  return (props: Props): SkyLayers => {
    try {
      return markLayers(make((props ?? {}) as Props), from);
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      return { kind: "failed", from, reason };
    }
  };
}

export function overheadLayer(layer: OverheadLayer): SkyLayer {
  return { ...layer, kind: "overhead" };
}

export function horizonLayer(layer: HorizonLayer): SkyLayer {
  return { ...layer, kind: "horizon" };
}

/** On `speed` and light `strength`: a number that follows `control`. */
export function drivenBy(control: SkyControl, range: { from: number; to: number }): SkyDrivenNumber;
/** On `glow` and `visible`: a texel is on while `control` has not fallen past its place in the order. */
export function drivenBy(control: SkyControl, options?: DrivenByOptions): DrivenByHelper;
export function drivenBy(
  control: SkyControl,
  options?: DrivenByOptions | { from: number; to: number },
): DrivenByHelper | SkyDrivenNumber {
  const given = (options ?? {}) as { from?: number; to?: number };
  if (given.from !== undefined || given.to !== undefined) {
    return { ...(given as { from: number; to: number }), bind: "drivenNumber", control };
  }
  return { ...(given as DrivenByOptions), bind: "drivenBy", control };
}

/** On `glow`: only the texels `control` is passing are lit. */
export function streak(control: SkyControl, options: StreakOptions): StreakHelper {
  return { ...options, bind: "streak", control };
}

/** On `glow` and `visible`: a texel is on for `share` of each loop, from its place in the order. */
export function blink(options: BlinkOptions): BlinkHelper {
  return { ...options, bind: "blink" };
}
