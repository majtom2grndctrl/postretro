// The text shadow shape shared by `defineTheme` and the widget factories.
// Mirrors `TextShadow` in `postretro-foundation`, limits included.
// See: context/lib/ui.md §2

import type { ColorToken, ThemeColorValue } from "./theme";

type TextShadowOf<Color> = {
  /** Tints the outline and the blurred shadow. Linear RGBA. */
  readonly color: Color;
  /** Width of the crisp outline, 0 to 8. Omitted means 0. */
  readonly outline?: number;
  /** Radius of the blurred shadow, 0 to 32, as in CSS. Omitted means 0. */
  readonly blur?: number;
  /** Moves the blurred shadow by `[x, y]`, each -32 to 32. The outline stays put. */
  readonly offset?: readonly [number, number];
  /** Multiplies the blurred shadow's darkness, 0 to 4. Omitted means 1. */
  readonly strength?: number;
};

/** A theme's text shadow. Lengths are logical px. */
export type ThemeTextShadow = TextShadowOf<ThemeColorValue>;

/** A widget's own text shadow, which may be a `ThemeTextShadow`. Lengths are logical px. */
export type TextShadow = TextShadowOf<ThemeColorValue | ColorToken>;

const FIELDS: readonly PropertyKey[] = ["color", "outline", "blur", "offset", "strength"];
const MAX_OFFSET = 32;

function isIn(value: unknown, min: number, max: number): value is number {
  return typeof value === "number" && value >= min && value <= max;
}

/**
 * Validate + clone a shadow, keeping only the fields it sets. `name` spells a
 * field for an error, and `readColor` checks the color slot.
 */
export function __readTextShadow<Color>(
  value: object,
  name: (field: string) => string,
  readColor: (value: unknown) => Color,
): TextShadowOf<Color> {
  const prototype = Object.getPrototypeOf(value);
  if (Array.isArray(value) || (prototype !== Object.prototype && prototype !== null)) {
    throw new Error(`${name("color")} is required: a shadow is a plain object`);
  }
  for (const key of Reflect.ownKeys(value)) {
    if (!FIELDS.includes(key)) {
      throw new Error(
        `${name(String(key))} is not a shadow field; expected color, outline, blur, offset or strength`,
      );
    }
  }
  const shadow = value as Record<string, unknown>;
  if (!Object.prototype.hasOwnProperty.call(shadow, "color") || shadow.color === undefined) {
    throw new Error(`${name("color")} is required`);
  }
  const out: Record<string, unknown> = { color: readColor(shadow.color) };
  const number = (field: string, max: number): void => {
    if (shadow[field] === undefined) return;
    if (!isIn(shadow[field], 0, max)) {
      throw new Error(`${name(field)} must be a number from 0 to ${max}`);
    }
    out[field] = shadow[field];
  };
  number("outline", 8);
  number("blur", 32);
  if (shadow.offset !== undefined) {
    const offset = shadow.offset;
    if (
      !Array.isArray(offset) ||
      offset.length !== 2 ||
      !isIn(offset[0], -MAX_OFFSET, MAX_OFFSET) ||
      !isIn(offset[1], -MAX_OFFSET, MAX_OFFSET)
    ) {
      throw new Error(`${name("offset")} must be two numbers from -${MAX_OFFSET} to ${MAX_OFFSET}`);
    }
    out.offset = [offset[0], offset[1]];
  }
  number("strength", 4);
  return out as TextShadowOf<Color>;
}
