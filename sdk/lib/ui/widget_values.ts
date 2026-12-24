// Checks for the values a widget prop holds: numbers, colors, theme tokens and
// text shadows. Each names the factory and field in its error.

import type { TokenCategory } from "./theme";
import { __readTextShadow } from "./text_shadow";
import { __isFontWeight, __unwrapThemeToken } from "./theme";

export function requireFiniteNumber(value: unknown, field: string, factory: string): void {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${factory}: \`${field}\` must be a finite number`);
  }
}

const F32_MAX = 3.4028234663852886e38;

export function requireFiniteF32Number(value: unknown, field: string, factory: string): void {
  requireFiniteNumber(value, field, factory);
  if (Math.abs(value as number) > F32_MAX) {
    throw new Error(`${factory}: \`${field}\` must be representable as a finite f32`);
  }
}

export function unwrapToken(
  value: unknown,
  category: TokenCategory,
  field: string,
  factory: string,
): string | undefined {
  if (value === null || typeof value !== "object") {
    return undefined;
  }
  const token = __unwrapThemeToken(value, category);
  if (token !== undefined) {
    return token;
  }
  if ("__postretroToken" in value) {
    throw new Error(`${factory}: \`${field}\` must be a ${category} token returned by getDesignTokens(theme)`);
  }
  return undefined;
}

export function requireColor(value: unknown, field: string, factory: string): [number, number, number, number] | string {
  const token = unwrapToken(value, "color", field, factory);
  if (token !== undefined) {
    return token;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`${field}\` must be a color token object, not a raw string`);
  }
  if (!Array.isArray(value) || value.length !== 4) {
    throw new Error(
      `${factory}: \`${field}\` must be a [r, g, b, a] tuple or a color token`,
    );
  }
  for (let i = 0; i < 4; i++) {
    const c = value[i];
    if (typeof c !== "number" || !Number.isFinite(c)) {
      throw new Error(`${factory}: \`${field}\` color element ${i} is not a finite number`);
    }
  }
  return value as [number, number, number, number];
}

export function requireF32Color(
  value: unknown,
  field: string,
  factory: string,
): [number, number, number, number] | string {
  const color = requireColor(value, field, factory);
  if (Array.isArray(color)) {
    for (let i = 0; i < 4; i++) {
      requireFiniteF32Number(color[i], `${field}[${i}]`, factory);
    }
  }
  return color;
}

export function requireColorLiteral(value: unknown, field: string, factory: string): void {
  if (!Array.isArray(value) || value.length !== 4) {
    throw new Error(`${factory}: \`${field}\` must be a [r, g, b, a] tuple`);
  }
  for (let i = 0; i < 4; i++) {
    const c = value[i];
    if (typeof c !== "number" || !Number.isFinite(c)) {
      throw new Error(`${factory}: \`${field}\` color element ${i} is not a finite number`);
    }
  }
}

export function requireFontToken(value: unknown, field: string, factory: string): string {
  const token = unwrapToken(value, "font", field, factory);
  if (token !== undefined) {
    return token;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`${field}\` must be a font token object, not a raw string`);
  }
  throw new Error(`${factory}: \`${field}\` must be a font token`);
}

export function requireFontWeight(value: unknown, field: string, factory: string): number | string {
  const token = unwrapToken(value, "fontWeight", field, factory);
  if (token !== undefined) {
    return token;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`${field}\` must be a fontWeight token object, not a raw string`);
  }
  if (!__isFontWeight(value)) {
    throw new Error(`${factory}: \`${field}\` must be a whole number from 1 to 1000 or a fontWeight token`);
  }
  return value;
}

export function requireTextShadow(value: unknown, factory: string): object | string {
  const token = unwrapToken(value, "textShadow", "textShadow", factory);
  if (token !== undefined) {
    return token;
  }
  if (value === "none") {
    return value;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`textShadow\` must be a textShadow token object or "none", not another string`);
  }
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`textShadow\` must be a textShadow token, a shadow object or "none"`);
  }
  return __readTextShadow(
    value,
    (field) => `${factory}: \`textShadow.${field}\``,
    (color) => requireF32Color(color, "textShadow.color", factory),
  );
}
