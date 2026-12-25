// UI widget factories: capitalized constructors for the nine non-container
// widget kinds — Text, Panel, Image, Button, Slider, Bar, Ring, Spacer, Announce,
// Glyph.
// (Containers — VStack/HStack/Grid — live in `./layout`.) Each mirrors the
// `emitter()` precedent: a `Props` object validated synchronously, throwing a
// field-named `Error`, returning a plain descriptor object whose keys are the
// camelCase wire form of the matching `postretro-ui` descriptor `Widget` variant.
//
// Pure builders: constructing a widget has no engine side effect — the FFI
// boundary is the eventual `return` of the authored tree. Bound props accept
// state-reference descriptors (`{ slot }`) or presentation-local bind objects.
// Fact refs are legal only when the resulting widget is rooted in a
// presentation template; ordinary UI-tree drains reject them. `Button.onPress`
// accepts a reaction handle or a bare name string.
// See: context/lib/ui.md · context/lib/scripting.md §7

import type { CommandId } from "postretro";
import type { LocalizedText } from "./text";
import type { ColorToken, FontToken, FontWeightToken, SpacingToken, TokenCategory } from "./theme";
import { __isFontWeight, __unwrapThemeToken } from "./theme";
import { buildPredicateCompare } from "./predicate_compare";

// --- Shared wire-shape aliases ----------------------------------------------

/**
 * A widget color slot: an inline linear-RGBA tuple (`[r, g, b, a]`, 0–1) or a
 * color token from `getDesignTokens(theme)`. Mirrors `descriptor.rs`
 * `ColorValue` after SDK unwrapping (untagged: bare array or bare string).
 */
export type WidgetColor = [number, number, number, number] | ColorToken;

/**
 * A spacing slot (gap/padding): an inline logical-px number or a branded spacing
 * token from `getDesignTokens(theme)`. Mirrors `descriptor.rs` `SpacingValue`
 * after SDK unwrapping (untagged: bare number or bare string).
 */
export type WidgetSpacing = number | SpacingToken;

/** Cross-axis alignment of a container's children. Mirrors `Align`. */
export type WidgetAlign = "start" | "center" | "end" | "stretch";

/** Easing curve for a value tween. Mirrors `descriptor.rs` `Easing`. */
export type WidgetEasing = "linear" | "easeIn" | "easeOut" | "easeInOut";

declare const stateRefValueBrand: unique symbol;
declare const writableStateRefBrand: unique symbol;
declare const presentationFactValueBrand: unique symbol;

export type ScalarStateValue = number | boolean | string;
export type NumericArrayStateValue = ReadonlyArray<number>;
export type StateRefKind = "number" | "boolean" | "string" | "enum" | "array";

/** Readable authoritative state reference. Descriptor consumers serialize only `slot`. */
export type ComputedRef<T> = {
  readonly slot: string;
  /** SDK-only value-type tag. Descriptor consumers serialize only `slot`. */
  readonly kind: StateRefKind;
  readonly [stateRefValueBrand]: T;
};

/** Writable authoritative state reference. The writable marker is type-only. */
export type Ref<T> = ComputedRef<T> & {
  readonly [writableStateRefBrand]: T;
};

/**
 * Value-tween config for a text/slider/bar or Ring scalar bind (number shape). Mirrors
 * `descriptor.rs` `TextTween`: eases the resolved numeric value toward each new
 * target over `durationMs` using `easing`. `from` is the optional explicit start
 * value for the first tween.
 */
export type NumberTween = { durationMs: number; easing: WidgetEasing; from?: number };

/**
 * Value-tween config for a panel bind (color shape). Mirrors `descriptor.rs`
 * `PanelTween`: differs from `NumberTween` only in `from`'s type (a length-4
 * linear-RGBA array).
 */
export type ColorTween = {
  durationMs: number;
  easing: WidgetEasing;
  from?: [number, number, number, number];
};

/**
 * A `{ local }` presentation-cell bind reference: the `.get()` result of a
 * `ui.createLocalState()` handle. Names a cell on the nearest declaring
 * `localState` scope; resolved app-side against the cell store, never the
 * authoritative slot table. Mirrors `descriptor.rs` `BindSource::Local`.
 */
export type LocalBindRef = { local: string };

/** A producer-stamped value available only while laying out a presentation template. */
export type FactBindRef<T> = {
  readonly fact: string;
  readonly [presentationFactValueBrand]: T;
};

/**
 * A scalar comparand for a `Predicate` (M13 G2): a number, boolean, or string.
 * Mirrors `descriptor.rs` `PredicateValue`. An array comparand is unrepresentable.
 */
export type PredicateValue = number | boolean | string;

/**
 * The ordered relation a numeric predicate tests. Mirrors `predicate_compare.rs`
 * `CompareOp` (camelCase wire names).
 */
export type PredicateCompareOp = "greaterThan" | "lessThan" | "atLeast" | "atMost";

/** A numeric comparison against a Number source: `{ op, value }`. */
export type PredicateCompare = { op: PredicateCompareOp; value: number };

/**
 * A reactive predicate over a store slot, retained local cell, or stamped
 * presentation fact, with an optional `equals` comparand or a numeric
 * `compare` (never both).
 */
export type Predicate = (
  | (ComputedRef<PredicateValue> & { local?: never })
  | LocalBindRef
  | FactBindRef<PredicateValue>
) &
  ({ equals?: PredicateValue; compare?: never } | { compare: PredicateCompare; equals?: never });

/** A11y role override (M13 G2). Mirrors `descriptor.rs` `Role` (camelCase). */
export type WidgetRole =
  | "tab"
  | "tablist"
  | "checkbox"
  | "radio"
  | "listitem"
  | "button"
  | "slider"
  | "progressbar"
  | "image"
  | "group"
  | "none";

/** Live-region announcement urgency (M13 G2). `"polite"` round-trips to omission. */
export type AnnouncePriority = "polite" | "assertive";

/**
 * State binding for a `text` widget. The source is a store slot, local cell, or
 * stamped presentation fact;
 * `format` is an optional one-`{}` template; `decimalPlaces` rounds numeric
 * display text without changing its source; `tween` eases the resolved numeric
 * value. Mirrors `descriptor.rs` `TextBind`.
 */
export type TextBindProp = (
  | (ComputedRef<ScalarStateValue> & { local?: never })
  | LocalBindRef
  | FactBindRef<ScalarStateValue>
) & {
  format?: string;
  decimalPlaces?: number;
  tween?: NumberTween;
};

/**
 * State binding for a `panel` widget. The source resolves a length-4 linear-RGBA
 * fill from a `{ slot }` store binding or a `{ local }` cell; `tween` eases the
 * resolved color. Mirrors `descriptor.rs` `PanelBind`.
 */
export type PanelBindProp = (
  | (ComputedRef<NumericArrayStateValue> & { local?: never; format?: never })
  | LocalBindRef
) & {
  tween?: ColorTween;
};

/**
 * State binding for a `slider` (a writable numeric `{ slot }` or `{ local }`
 * source + optional number-shape tween). Mirrors `descriptor.rs` `SliderBind`.
 */
export type SliderBindProp = (
  | (Ref<number> & { local?: never; format?: never })
  | LocalBindRef
) & {
  tween?: NumberTween;
};

export type BarBindProp = (
  | (ComputedRef<number> & { local?: never; format?: never })
  | LocalBindRef
  | FactBindRef<number>
) & {
  tween?: NumberTween;
};

/** Readonly numeric bind for `Ring` geometry. Presentation facts are unsupported. */
export type RingBindProp = (
  | (ComputedRef<number> & { local?: never; format?: never })
  | LocalBindRef
) & {
  tween?: NumberTween;
};

export type BarMaxProp = number | ComputedRef<number>;

/** Linear retained-UI exit fade for a `Bar` with `visibleWhen`. */
export type BarExitFade = { durationMs: number };

/** One band in a `styleRanges` map. Mirrors `descriptor.rs` `StyleEntry`. */
export type StyleRangeEntry = {
  upTo?: number;
  color?: WidgetColor;
  pulse?: { periodMs: number };
  flash?: { durationMs: number };
};

/**
 * Continuous value→style map. Text/panel normalize rendered value by `max`;
 * bar normalizes its displayed fill fraction, so bar bands usually use
 * `max: 1.0`. A trailing no-`upTo` band is the default. Mirrors descriptor.rs.
 */
export type StyleRangesProp = { max: number; entries: StyleRangeEntry[] };

/**
 * 9-slice border descriptor. `slice` is `[left, top, right, bottom]` in texture
 * pixels; a corner draws at `slice * scale` layout pixels. `drawCenter: false`
 * leaves the middle to the widget's `fill`. Mirrors `descriptor.rs` `Border`.
 */
export type BorderProp = {
  texture: string;
  slice: [number, number, number, number];
  tint: WidgetColor;
  /** Layout pixels per texture pixel. Defaults to 1. */
  scale?: number;
  /** Draw the texture's middle region over `fill`. Defaults to true. */
  drawCenter?: boolean;
};

/**
 * Per-direction focus-neighbor overrides. Each set direction names the node id
 * focus jumps to. Mirrors `descriptor.rs` `FocusNeighbors` (camelCase keys).
 */
export type FocusNeighborsProp = {
  up?: string;
  down?: string;
  left?: string;
  right?: string;
};

/**
 * Hold-to-repeat timing (shared by container nav repeat and a button's
 * `repeatOnHold`). Mirrors `descriptor.rs` `RepeatPolicy`.
 */
export type RepeatPolicyProp = { initialDelayMs: number; intervalMs: number };

/**
 * A typed reaction handle (`defineReaction` result) — anything carrying a `.name`
 * string. `Button.onPress` accepts one of these or a bare name string.
 */
export type ReactionHandleRef = { name: string };

/**
 * The flat descriptor a widget factory produces: a `kind`-tagged object whose
 * sibling keys are the camelCase wire payload. Containers add a positional
 * `children` array.
 */
export type WidgetDescriptor = { kind: string; [field: string]: unknown };

// --- Internal validation helpers --------------------------------------------

function requireObject(props: unknown, factory: string): void {
  if (props === null || typeof props !== "object") {
    throw new Error(`${factory}: props must be an object`);
  }
}

function requireString(value: unknown, field: string, factory: string): void {
  if (typeof value !== "string") {
    throw new Error(`${factory}: \`${field}\` must be a string`);
  }
}

function requireNonemptyString(value: unknown, field: string, factory: string): void {
  if (typeof value !== "string" || value.length === 0) {
    throw new Error(`${factory}: \`${field}\` must be a nonempty string`);
  }
}

function requireFiniteNumber(value: unknown, field: string, factory: string): void {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${factory}: \`${field}\` must be a finite number`);
  }
}

const F32_MAX = 3.4028234663852886e38;

function requireFiniteF32Number(value: unknown, field: string, factory: string): void {
  requireFiniteNumber(value, field, factory);
  if (Math.abs(value as number) > F32_MAX) {
    throw new Error(`${factory}: \`${field}\` must be representable as a finite f32`);
  }
}

function unwrapToken(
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

function requireColor(value: unknown, field: string, factory: string): [number, number, number, number] | string {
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

function requireF32Color(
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

function requireColorLiteral(value: unknown, field: string, factory: string): void {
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

function requireSpacing(value: unknown, field: string, factory: string): number | string {
  const token = unwrapToken(value, "spacing", field, factory);
  if (token !== undefined) {
    return token;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`${field}\` must be a spacing token object, not a raw string`);
  }
  requireFiniteNumber(value, field, factory);
  return value as number;
}

function requireFontToken(value: unknown, field: string, factory: string): string {
  const token = unwrapToken(value, "font", field, factory);
  if (token !== undefined) {
    return token;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`${field}\` must be a font token object, not a raw string`);
  }
  throw new Error(`${factory}: \`${field}\` must be a font token`);
}

function requireFontWeight(value: unknown, field: string, factory: string): number | string {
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

function validateEasing(value: unknown, field: string, factory: string): void {
  const ok = value === "linear" || value === "easeIn" || value === "easeOut" || value === "easeInOut";
  if (!ok) {
    throw new Error(
      `${factory}: \`${field}\` must be one of "linear" | "easeIn" | "easeOut" | "easeInOut"`,
    );
  }
}

function requireDecimalPlaces(value: unknown, field: string, factory: string): asserts value is number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0 || value > 6) {
    throw new Error(`${factory}: \`${field}\` must be an integer between 0 and 6`);
  }
}

/**
 * Resolve a bind prop to its wire source form. Values may come from an
 * authoritative slot, retained local cell, or stamped presentation fact.
 * Validates the optional `tween`; the panel path expects a color-shape `from`,
 * the number path a numeric `from`. Returns `undefined` when no bind was authored
 * so the factory omits the `bind` key (wire identity).
 */
function buildBind(
  bind: unknown,
  factory: string,
  kind: "text" | "panel" | "slider" | "scalar",
): { slot?: string; local?: string; fact?: string; format?: string; decimalPlaces?: number; tween?: unknown } | undefined {
  if (bind === undefined) return undefined;
  if (bind === null || typeof bind !== "object") {
    throw new Error(`${factory}: \`bind\` must be an object`);
  }
  const b = bind as Record<string, unknown>;
  // Source precedence matches the descriptor bridge. Authored SDK refs carry
  // exactly one source key.
  let out: { slot?: string; local?: string; fact?: string; format?: string; decimalPlaces?: number; tween?: unknown };
  if (b.slot !== undefined) {
    requireNonemptyString(b.slot, "bind.slot", factory);
    out = { slot: b.slot as string };
  } else if (b.local !== undefined) {
    requireNonemptyString(b.local, "bind.local", factory);
    out = { local: b.local as string };
  } else {
    if (kind === "scalar") {
      throw new Error(`${factory}: scalar bindings must carry \`slot\` or \`local\``);
    }
    requireNonemptyString(b.fact, "bind.fact", factory);
    out = { fact: b.fact as string };
  }

  if (kind === "text" && b.format !== undefined) {
    requireString(b.format, "bind.format", factory);
    out.format = b.format as string;
  }
  if (kind === "text" && b.decimalPlaces !== undefined) {
    requireDecimalPlaces(b.decimalPlaces, "bind.decimalPlaces", factory);
    out.decimalPlaces = b.decimalPlaces;
  }

  if (b.tween !== undefined) {
    const t = b.tween;
    if (t === null || typeof t !== "object") {
      throw new Error(`${factory}: \`bind.tween\` must be an object`);
    }
    const tw = t as Record<string, unknown>;
    if (kind === "scalar") {
      requireFiniteF32Number(tw.durationMs, "bind.tween.durationMs", factory);
    } else {
      requireFiniteNumber(tw.durationMs, "bind.tween.durationMs", factory);
    }
    if ((tw.durationMs as number) < 0) {
      throw new Error(`${factory}: \`bind.tween.durationMs\` must be non-negative`);
    }
    validateEasing(tw.easing, "bind.tween.easing", factory);
    const tween: Record<string, unknown> = { durationMs: tw.durationMs, easing: tw.easing };
    if (tw.from !== undefined) {
      if (kind === "panel") {
        requireColorLiteral(tw.from, "bind.tween.from", factory);
      } else if (kind === "scalar") {
        requireFiniteF32Number(tw.from, "bind.tween.from", factory);
      } else {
        requireFiniteNumber(tw.from, "bind.tween.from", factory);
      }
      tween.from = tw.from;
    }
    out.tween = tween;
  }

  return out;
}

/** Build one ring geometric scalar: a literal number or a `{ slot }`/`{ local }` bind. */
function buildScalar(
  value: unknown,
  name: string,
  factory: string,
): number | { slot?: string; local?: string; tween?: unknown } {
  if (typeof value === "number") {
    requireFiniteF32Number(value, name, factory);
    return value;
  }
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`${name}\` must be a finite number or a state/local reference`);
  }
  return buildBind(value, factory, "scalar")!;
}

/**
 * Validate + clone a `styleRanges` prop, returning the wire object or
 * `undefined` when absent (so the factory omits the key). Shared by
 * text/panel/bar.
 */
function buildStyleRanges(value: unknown, factory: string): StyleRangesProp | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`styleRanges\` must be an object`);
  }
  const sr = value as Record<string, unknown>;
  requireFiniteNumber(sr.max, "styleRanges.max", factory);
  if (!Array.isArray(sr.entries)) {
    throw new Error(`${factory}: \`styleRanges.entries\` must be an array`);
  }
  const entries: StyleRangeEntry[] = sr.entries.map((raw, i) => {
    if (raw === null || typeof raw !== "object") {
      throw new Error(`${factory}: \`styleRanges.entries[${i}]\` must be an object`);
    }
    const e = raw as Record<string, unknown>;
    const out: StyleRangeEntry = {};
    if (e.upTo !== undefined) {
      requireFiniteNumber(e.upTo, `styleRanges.entries[${i}].upTo`, factory);
      out.upTo = e.upTo as number;
    }
    if (e.color !== undefined) {
      out.color = requireColor(e.color, `styleRanges.entries[${i}].color`, factory) as WidgetColor;
    }
    if (e.pulse !== undefined) {
      const p = e.pulse as Record<string, unknown>;
      if (p === null || typeof p !== "object") {
        throw new Error(`${factory}: \`styleRanges.entries[${i}].pulse\` must be an object`);
      }
      requireFiniteNumber(p.periodMs, `styleRanges.entries[${i}].pulse.periodMs`, factory);
      out.pulse = { periodMs: p.periodMs as number };
    }
    if (e.flash !== undefined) {
      const f = e.flash as Record<string, unknown>;
      if (f === null || typeof f !== "object") {
        throw new Error(`${factory}: \`styleRanges.entries[${i}].flash\` must be an object`);
      }
      requireFiniteNumber(f.durationMs, `styleRanges.entries[${i}].flash.durationMs`, factory);
      out.flash = { durationMs: f.durationMs as number };
    }
    return out;
  });
  return { max: sr.max as number, entries };
}

/** Validate + clone an optional `focusNeighbors` prop, or `undefined` when empty. */
function buildFocusNeighbors(value: unknown, factory: string): FocusNeighborsProp | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`focusNeighbors\` must be an object`);
  }
  const fn = value as Record<string, unknown>;
  const out: FocusNeighborsProp = {};
  for (const dir of ["up", "down", "left", "right"] as const) {
    if (fn[dir] !== undefined) {
      requireNonemptyString(fn[dir], `focusNeighbors.${dir}`, factory);
      out[dir] = fn[dir] as string;
    }
  }
  return Object.keys(out).length === 0 ? undefined : out;
}

function buildRepeatPolicy(value: unknown, field: string, factory: string): RepeatPolicyProp {
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`${field}\` must be an object`);
  }
  const r = value as Record<string, unknown>;
  requireFiniteNumber(r.initialDelayMs, `${field}.initialDelayMs`, factory);
  requireFiniteNumber(r.intervalMs, `${field}.intervalMs`, factory);
  return { initialDelayMs: r.initialDelayMs as number, intervalMs: r.intervalMs as number };
}

const ROLES: ReadonlySet<string> = new Set([
  "tab",
  "tablist",
  "checkbox",
  "radio",
  "listitem",
  "button",
  "slider",
  "progressbar",
  "image",
  "group",
  "none",
]);

/** Validate an optional `role` prop, appending it to `out` when present. */
function applyRole(out: WidgetDescriptor, role: unknown, factory: string): void {
  if (role === undefined) return;
  if (typeof role !== "string" || !ROLES.has(role)) {
    throw new Error(
      `${factory}: \`role\` must be one of "tab" | "tablist" | "checkbox" | "radio" | "listitem" | "button" | "slider" | "progressbar" | "image" | "group" | "none"`,
    );
  }
  out.role = role;
}

/**
 * Validate + clone a `Predicate` prop (`visibleWhen`/`selected`/`checked`, or a
 * Button `bind`), or `undefined` when absent. `equals` is an optional scalar
 * comparand. Source precedence is slot, local, then fact.
 */
function buildPredicate(value: unknown, field: string, factory: string): Predicate | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`${field}\` must be an object`);
  }
  const p = value as Record<string, unknown>;
  let out: Predicate;
  if (p.slot !== undefined) {
    requireNonemptyString(p.slot, `${field}.slot`, factory);
    out = { slot: p.slot as string };
  } else if (p.local !== undefined) {
    requireNonemptyString(p.local, `${field}.local`, factory);
    out = { local: p.local as string } as Predicate;
  } else {
    requireNonemptyString(p.fact, `${field}.fact`, factory);
    out = { fact: p.fact as string } as Predicate;
  }
  if (p.equals !== undefined) {
    const e = p.equals;
    if (typeof e !== "number" && typeof e !== "boolean" && typeof e !== "string") {
      throw new Error(`${factory}: \`${field}.equals\` must be a number, boolean, or string`);
    }
    if (typeof e === "number" && !Number.isFinite(e)) {
      throw new Error(`${factory}: \`${field}.equals\` number must be finite`);
    }
    out.equals = e;
  }
  // `null` is absent, matching the JS bridge's optional-field read.
  if (p.compare !== undefined && p.compare !== null) {
    if (p.equals !== undefined) {
      throw new Error(`${factory}: \`${field}\` cannot carry both \`equals\` and \`compare\``);
    }
    out.compare = buildPredicateCompare(p.compare, field, factory);
  }
  return out;
}

function buildBarMax(value: unknown, factory: string): number | { slot: string } {
  if (typeof value === "number") {
    requireFiniteNumber(value, "max", factory);
    return value;
  }
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`max\` must be a finite number or a state reference`);
  }
  const ref = value as Record<string, unknown>;
  requireNonemptyString(ref.slot, "max.slot", factory);
  return { slot: ref.slot as string };
}

/** Append an optional `visibleWhen` predicate + `role` shared by every widget. */
function applyA11yFields(
  out: WidgetDescriptor,
  props: { visibleWhen?: unknown; role?: unknown },
  factory: string,
): void {
  const visibleWhen = buildPredicate(props.visibleWhen, "visibleWhen", factory);
  if (visibleWhen !== undefined) out.visibleWhen = visibleWhen;
  applyRole(out, props.role, factory);
}

/** Append an optional `focusNeighbors`/`id` to a leaf widget descriptor in place. */
function applyFocusFields(
  out: WidgetDescriptor,
  props: { id?: string; focusNeighbors?: FocusNeighborsProp },
  factory: string,
): void {
  if (props.id !== undefined) {
    requireNonemptyString(props.id, "id", factory);
    out.id = props.id;
  }
  const neighbors = buildFocusNeighbors(props.focusNeighbors, factory);
  if (neighbors !== undefined) out.focusNeighbors = neighbors;
}

// --- Text -------------------------------------------------------------------

/** Props for `Text`. `content` is `LocalizedText`. `bind` is a `TextBindProp`. */
export type TextProps = {
  content: LocalizedText;
  fontSize?: number;
  color?: WidgetColor;
  font?: FontToken;
  /**
   * How heavy the text draws: a token from `getDesignTokens(theme)`, or a whole
   * number from 1 to 1000. Prefer a token: a theme cannot restyle a number.
   * Omitted, the text draws at the theme's `regular` weight.
   */
  fontWeight?: FontWeightToken | number;
  /** Upright or italic. Omitted means `"normal"`. */
  fontStyle?: "normal" | "italic";
  bind?: TextBindProp;
  styleRanges?: StyleRangesProp;
  id?: string;
  focusNeighbors?: FocusNeighborsProp;
  visibleWhen?: Predicate;
  role?: WidgetRole;
  /** Draw one `*` per character in place of the content: a password field. */
  mask?: boolean;
};

/**
 * A `text` leaf. `content` is the literal/fallback string; `fontSize` defaults to
 * 12 (logical px); `color` defaults to opaque white; `fontWeight` and `fontStyle`
 * pick a face of `font`. An optional `bind` resolves the rendered string from a
 * store slot; `styleRanges` recolors by value.
 * `mask: true` draws one `*` per character (grapheme) instead, for a password
 * field, and keeps the content from screen readers.
 * Mirrors `descriptor.rs` `TextWidget`.
 */
export function Text(props: TextProps): WidgetDescriptor {
  requireObject(props, "Text");
  requireString(props.content, "content", "Text");
  const fontSize = props.fontSize ?? 12.0;
  requireFiniteNumber(fontSize, "fontSize", "Text");
  const color = props.color ?? [1.0, 1.0, 1.0, 1.0];
  const resolvedColor = requireColor(color, "color", "Text");

  const out: WidgetDescriptor = { kind: "text", content: props.content, fontSize, color: resolvedColor };
  applyFocusFields(out, props, "Text");
  if (props.font !== undefined) {
    out.font = requireFontToken(props.font, "font", "Text");
  }
  if (props.fontWeight !== undefined) {
    out.fontWeight = requireFontWeight(props.fontWeight, "fontWeight", "Text");
  }
  if (props.fontStyle !== undefined) {
    if (props.fontStyle !== "normal" && props.fontStyle !== "italic") {
      throw new Error('Text: `fontStyle` must be "normal" or "italic"');
    }
    out.fontStyle = props.fontStyle;
  }
  const bind = buildBind(props.bind, "Text", "text");
  if (bind !== undefined) out.bind = bind;
  const styleRanges = buildStyleRanges(props.styleRanges, "Text");
  if (styleRanges !== undefined) out.styleRanges = styleRanges;
  applyA11yFields(out, props, "Text");
  if (props.mask !== undefined) {
    if (typeof props.mask !== "boolean") {
      throw new TypeError("Text: `mask` must be a boolean");
    }
    if (props.mask) out.mask = true;
  }
  return out;
}

// --- Panel ------------------------------------------------------------------

/** Props for `Panel`. `bind` is a `PanelBindProp` (color slot). */
export type PanelProps = {
  fill: WidgetColor;
  border?: BorderProp;
  bind?: PanelBindProp;
  styleRanges?: StyleRangesProp;
  id?: string;
  focusNeighbors?: FocusNeighborsProp;
  visibleWhen?: Predicate;
  role?: WidgetRole;
};

/**
 * A `panel` leaf: a solid `fill` (linear RGBA or token) with an optional 9-slice
 * `border`. An optional `bind` resolves the fill from a length-4 RGBA slot. A
 * border-less panel OMITS the `border` key (TS/Luau parity — the Luau lua→json
 * walker cannot carry an explicit `null`); the Rust `PanelWidget.border` is
 * `#[serde(default)]`, so an absent key deserializes to `None` and re-serializes
 * as `border: null`, byte-identical to the shipped fixtures. Mirrors `PanelWidget`.
 */
export function Panel(props: PanelProps): WidgetDescriptor {
  requireObject(props, "Panel");
  const fill = requireColor(props.fill, "fill", "Panel");

  const out: WidgetDescriptor = { kind: "panel", fill };
  if (props.border !== undefined) {
    out.border = validateBorder(props.border, "Panel");
  }
  applyFocusFields(out, props, "Panel");
  const bind = buildBind(props.bind, "Panel", "panel");
  if (bind !== undefined) out.bind = bind;
  const styleRanges = buildStyleRanges(props.styleRanges, "Panel");
  if (styleRanges !== undefined) out.styleRanges = styleRanges;
  applyA11yFields(out, props, "Panel");
  return out;
}

/** Validate a 9-slice border prop, returning the wire object. */
export function validateBorder(value: unknown, factory: string): BorderProp {
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`border\` must be an object`);
  }
  const b = value as Record<string, unknown>;
  requireString(b.texture, "border.texture", factory);
  if (!Array.isArray(b.slice) || b.slice.length !== 4) {
    throw new Error(`${factory}: \`border.slice\` must be a [left, top, right, bottom] tuple`);
  }
  for (let i = 0; i < 4; i++) {
    requireFiniteNumber(b.slice[i], `border.slice[${i}]`, factory);
    if (b.slice[i] < 0) {
      throw new Error(`${factory}: \`border.slice[${i}]\` must be non-negative`);
    }
  }
  const tint = requireColor(b.tint, "border.tint", factory);
  const out: BorderProp = {
    texture: b.texture as string,
    slice: b.slice as [number, number, number, number],
    tint: tint as WidgetColor,
  };
  if (b.scale !== undefined) {
    requireFiniteNumber(b.scale, "border.scale", factory);
    if ((b.scale as number) <= 0) {
      throw new Error(`${factory}: \`border.scale\` must be greater than zero`);
    }
    out.scale = b.scale as number;
  }
  if (b.drawCenter !== undefined) {
    if (typeof b.drawCenter !== "boolean") {
      throw new Error(`${factory}: \`border.drawCenter\` must be a boolean`);
    }
    out.drawCenter = b.drawCenter;
  }
  return out;
}

// --- Image ------------------------------------------------------------------

/**
 * Props for `Image`. No bind. Name-XOR-decorative (M13 G2): exactly one of
 * `label` or `decorative: true` is required — neither or both throws. The union
 * narrows this at compile time.
 */
export type ImageProps = {
  asset: string;
  /** Logical-reference px. Alone, the height follows the source aspect. */
  width?: number;
  /** Logical-reference px. Alone, the width follows the source aspect. */
  height?: number;
  id?: string;
  focusNeighbors?: FocusNeighborsProp;
  visibleWhen?: Predicate;
  role?: WidgetRole;
} & ({ label: string; decorative?: never } | { decorative: true; label?: never });

/**
 * An `image` leaf referencing a texture asset by key. Without `width` /
 * `height` it takes the asset's natural size; one of them keeps the source
 * aspect; both give an exact box. No bind capability. Exactly one of `label` /
 * `decorative: true` is required (the bridge enforces the same precondition).
 * Mirrors `ImageWidget`.
 */
export function Image(props: ImageProps): WidgetDescriptor {
  requireObject(props, "Image");
  requireNonemptyString(props.asset, "asset", "Image");
  const p = props as { label?: unknown; decorative?: unknown };
  const hasLabel = p.label !== undefined;
  if (p.decorative !== undefined && typeof p.decorative !== "boolean") {
    throw new Error("Image: `decorative` must be a boolean");
  }
  const decorative = p.decorative === true;
  if (hasLabel && decorative) {
    throw new Error("Image: set exactly one of `label` or `decorative: true`, not both");
  }
  if (!hasLabel && !decorative) {
    throw new Error(
      "Image: needs an accessible name: set exactly one of `label` or `decorative: true`",
    );
  }
  const out: WidgetDescriptor = { kind: "image", asset: props.asset };
  for (const field of ["width", "height"] as const) {
    const value = props[field];
    if (value !== undefined) {
      requireFiniteNumber(value, field, "Image");
      if (value <= 0) throw new Error(`Image: \`${field}\` must be greater than zero`);
      out[field] = value;
    }
  }
  applyFocusFields(out, props, "Image");
  if (hasLabel) {
    requireNonemptyString(p.label, "label", "Image");
    out.label = p.label;
  }
  if (decorative) out.decorative = true;
  applyA11yFields(out, props, "Image");
  return out;
}

// --- Spacer -----------------------------------------------------------------

/** Props for `Spacer`. No bind. */
export type SpacerProps = {
  flexGrow?: number;
  id?: string;
  visibleWhen?: Predicate;
  role?: WidgetRole;
};

/**
 * A `spacer` leaf claiming a proportional share of leftover space (`flexGrow`,
 * default 1). No bind capability. Mirrors `SpacerWidget`.
 */
export function Spacer(props: SpacerProps = {}): WidgetDescriptor {
  requireObject(props, "Spacer");
  const flexGrow = props.flexGrow ?? 1.0;
  requireFiniteNumber(flexGrow, "flexGrow", "Spacer");
  const out: WidgetDescriptor = { kind: "spacer", flexGrow };
  if (props.id !== undefined) {
    requireNonemptyString(props.id, "id", "Spacer");
    out.id = props.id;
  }
  applyA11yFields(out, props, "Spacer");
  return out;
}

// --- Glyph ------------------------------------------------------------------

/** Props for `Glyph`. `command` is a command ID such as `"nav_confirm"`. */
export type GlyphProps = {
  command: CommandId;
  id?: string;
  visibleWhen?: Predicate;
};

/**
 * The glyph for a command on the player's current device: the mod's art for
 * the input bound to it, else that input's label, else nothing when the command
 * is unbound there or irrelevant. Follows rebinding and the confirm/cancel
 * swap. Mirrors `GlyphWidget`.
 */
export function Glyph(props: GlyphProps): WidgetDescriptor {
  requireObject(props, "Glyph");
  requireNonemptyString(props.command, "command", "Glyph");
  const out: WidgetDescriptor = { kind: "glyph", command: props.command };
  if (props.id !== undefined) {
    requireNonemptyString(props.id, "id", "Glyph");
    out.id = props.id;
  }
  const visibleWhen = buildPredicate(props.visibleWhen, "visibleWhen", "Glyph");
  if (visibleWhen !== undefined) out.visibleWhen = visibleWhen;
  return out;
}

// --- Button -----------------------------------------------------------------

/**
 * One `Button.valueText` case: `text` shows while every predicate in `when`
 * holds. An absent or empty `when` always holds, so a last case can be the
 * default.
 */
export type ValueTextCase = { when?: Predicate[]; text: LocalizedText };

/**
 * Props for `Button`. `onPress` is a reaction handle or a bare name string.
 * Name-XOR (M13 G2): exactly one of `label` (inline accessible name) or
 * `labelledBy` (a node id whose text names this button) is required — neither or
 * both throws, and the union narrows it at compile time. `selected`/`checked` are
 * reactive `Predicate`s; `bind`+`styleRanges` drive the reactive highlight;
 * `disabled` makes it non-interactive. `valueText` makes the visible text follow
 * state: the first case whose predicates all hold is shown, else `label`. A
 * toggle's one control shows its value ("ON") while `labelledBy` names the field.
 */
export type ButtonProps = {
  id: string;
  onPress: ReactionHandleRef | string;
  repeatOnHold?: RepeatPolicyProp;
  focusNeighbors?: FocusNeighborsProp;
  selected?: Predicate;
  checked?: Predicate;
  bind?: Predicate;
  styleRanges?: StyleRangesProp;
  disabled?: boolean;
  visibleWhen?: Predicate;
  role?: WidgetRole;
  valueText?: ValueTextCase[];
} & ({ label: LocalizedText; labelledBy?: never } | { labelledBy: string; label?: never });

/** Validate + clone a Button's `valueText` cases; an empty array is omitted. */
function buildValueText(value: unknown, factory: string): ValueTextCase[] | undefined {
  if (value === undefined) return undefined;
  if (!Array.isArray(value)) {
    throw new Error(`${factory}: \`valueText\` must be an array of { when?, text } cases`);
  }
  const cases = value.map((raw: unknown, i: number) => {
    if (raw === null || typeof raw !== "object") {
      throw new Error(`${factory}: \`valueText[${i}]\` must be an object`);
    }
    const c = raw as Record<string, unknown>;
    requireString(c.text, `valueText[${i}].text`, factory);
    const out: ValueTextCase = { text: c.text as string };
    if (c.when !== undefined) {
      if (!Array.isArray(c.when)) {
        throw new Error(`${factory}: \`valueText[${i}].when\` must be an array of predicates`);
      }
      const when = c.when.map(
        (p: unknown, j: number) =>
          buildPredicate(p, `valueText[${i}].when[${j}]`, factory) as Predicate,
      );
      if (when.length > 0) out.when = when;
    }
    return out;
  });
  return cases.length > 0 ? cases : undefined;
}

/**
 * An interactive `button`. `id` is required (activation resolves the focused
 * node id back to `onPress`). `onPress` accepts a reaction handle (the `.name`
 * is read) or a bare reaction-name string. Exactly one of `label` / `labelledBy`
 * is required (the bridge enforces the same precondition).
 */
export function Button(props: ButtonProps): WidgetDescriptor {
  requireObject(props, "Button");
  requireNonemptyString(props.id, "id", "Button");
  const p = props as { label?: unknown; labelledBy?: unknown };
  const hasLabel = p.label !== undefined;
  const hasLabelledBy = p.labelledBy !== undefined;
  if (hasLabel && hasLabelledBy) {
    throw new Error("Button: set exactly one of `label` or `labelledBy`, not both");
  }
  if (!hasLabel && !hasLabelledBy) {
    throw new Error("Button: needs an accessible name: set exactly one of `label` or `labelledBy`");
  }

  const onPress = resolveReactionName(props.onPress, "Button");
  const out: WidgetDescriptor = { kind: "button", id: props.id, onPress };
  if (hasLabel) {
    requireString(p.label, "label", "Button");
    out.label = p.label;
  } else {
    requireNonemptyString(p.labelledBy, "labelledBy", "Button");
    out.labelledBy = p.labelledBy;
  }
  if (props.focusNeighbors !== undefined) {
    const neighbors = buildFocusNeighbors(props.focusNeighbors, "Button");
    if (neighbors !== undefined) out.focusNeighbors = neighbors;
  }
  if (props.repeatOnHold !== undefined) {
    out.repeatOnHold = buildRepeatPolicy(props.repeatOnHold, "repeatOnHold", "Button");
  }
  const selected = buildPredicate(props.selected, "selected", "Button");
  if (selected !== undefined) out.selected = selected;
  const checked = buildPredicate(props.checked, "checked", "Button");
  if (checked !== undefined) out.checked = checked;
  const bind = buildPredicate(props.bind, "bind", "Button");
  if (bind !== undefined) out.bind = bind;
  const styleRanges = buildStyleRanges(props.styleRanges, "Button");
  if (styleRanges !== undefined) out.styleRanges = styleRanges;
  if (props.disabled !== undefined) {
    if (typeof props.disabled !== "boolean") {
      throw new Error("Button: `disabled` must be a boolean");
    }
    if (props.disabled) out.disabled = true;
  }
  applyA11yFields(out, props, "Button");
  const valueText = buildValueText(props.valueText, "Button");
  if (valueText !== undefined) out.valueText = valueText;
  return out;
}

/**
 * Read a reaction name from a handle (`.name`) or accept a bare name string.
 * Exported so `layout`/callers can reuse it; throws naming the factory.
 */
export function resolveReactionName(value: unknown, factory: string): string {
  if (typeof value === "string") {
    if (value.length === 0) {
      throw new Error(`${factory}: \`onPress\` must be a nonempty reaction name`);
    }
    return value;
  }
  if (value !== null && typeof value === "object" && typeof (value as { name?: unknown }).name === "string") {
    const name = (value as { name: string }).name;
    if (name.length === 0) {
      throw new Error(`${factory}: \`onPress\` handle has an empty \`.name\``);
    }
    return name;
  }
  throw new Error(`${factory}: \`onPress\` must be a reaction handle or a reaction-name string`);
}

// --- Slider -----------------------------------------------------------------

export type SliderValueDisplay = {
  min: number;
  max: number;
  suffix?: string;
  decimalPlaces?: number;
};

/**
 * Props for `Slider`. `bind` is a `SliderBindProp` (numeric slot). Name-XOR
 * (M13 G2): exactly one of `label` / `labelledBy` is required, mirroring
 * `Button`. `disabled` makes it non-interactive.
 */
export type SliderProps = {
  id: string;
  bind: SliderBindProp;
  min: number;
  max: number;
  step: number;
  /** Maps the raw slider range into a presentation-only numeric readout. */
  valueDisplay?: SliderValueDisplay;
  capturesNav?: string[];
  focusNeighbors?: FocusNeighborsProp;
  disabled?: boolean;
  visibleWhen?: Predicate;
  role?: WidgetRole;
} & ({ label: LocalizedText; labelledBy?: never } | { labelledBy: string; label?: never });

/**
 * An interactive `slider`. Pressing or dragging the track with the left mouse
 * button sets the value; list nav wires in `capturesNav` so keyboard and gamepad
 * can step it too. Values land on `min` plus whole steps, or on `max`. A slider
 * bound to a local cell displays it, but input cannot change it. `id` is required.
 * Exactly one of `label` / `labelledBy` is required (the bridge enforces the same
 * precondition).
 */
export function Slider(props: SliderProps): WidgetDescriptor {
  requireObject(props, "Slider");
  requireNonemptyString(props.id, "id", "Slider");
  const p = props as { label?: unknown; labelledBy?: unknown };
  const hasLabel = p.label !== undefined;
  const hasLabelledBy = p.labelledBy !== undefined;
  if (hasLabel && hasLabelledBy) {
    throw new Error("Slider: set exactly one of `label` or `labelledBy`, not both");
  }
  if (!hasLabel && !hasLabelledBy) {
    throw new Error("Slider: needs an accessible name: set exactly one of `label` or `labelledBy`");
  }
  requireFiniteNumber(props.min, "min", "Slider");
  requireFiniteNumber(props.max, "max", "Slider");
  requireFiniteNumber(props.step, "step", "Slider");
  const bind = buildBind(props.bind, "Slider", "slider");
  if (bind === undefined) {
    throw new Error("Slider: `bind` is required");
  }

  const out: WidgetDescriptor = { kind: "slider", id: props.id };
  if (hasLabel) {
    requireString(p.label, "label", "Slider");
    out.label = p.label;
  } else {
    requireNonemptyString(p.labelledBy, "labelledBy", "Slider");
    out.labelledBy = p.labelledBy;
  }
  out.bind = bind;
  out.min = props.min;
  out.max = props.max;
  out.step = props.step;
  if (props.valueDisplay !== undefined) {
    requireObject(props.valueDisplay, "Slider.valueDisplay");
    requireFiniteNumber(props.valueDisplay.min, "valueDisplay.min", "Slider");
    requireFiniteNumber(props.valueDisplay.max, "valueDisplay.max", "Slider");
    const display: Record<string, unknown> = {
      min: props.valueDisplay.min,
      max: props.valueDisplay.max,
    };
    if (props.valueDisplay.suffix !== undefined) {
      requireString(props.valueDisplay.suffix, "valueDisplay.suffix", "Slider");
      if (props.valueDisplay.suffix.length > 0) display.suffix = props.valueDisplay.suffix;
    }
    if (props.valueDisplay.decimalPlaces !== undefined) {
      const places = props.valueDisplay.decimalPlaces;
      requireFiniteNumber(places, "valueDisplay.decimalPlaces", "Slider");
      if (!Number.isInteger(places) || places < 0 || places > 6) {
        throw new Error("Slider: `valueDisplay.decimalPlaces` must be an integer between 0 and 6");
      }
      display.decimalPlaces = places;
    }
    out.valueDisplay = display;
  }
  if (props.capturesNav !== undefined) {
    if (!Array.isArray(props.capturesNav)) {
      throw new Error("Slider: `capturesNav` must be a string array");
    }
    props.capturesNav.forEach((n, i) => requireNonemptyString(n, `capturesNav[${i}]`, "Slider"));
    if (props.capturesNav.length > 0) out.capturesNav = props.capturesNav.slice();
  }
  if (props.focusNeighbors !== undefined) {
    const neighbors = buildFocusNeighbors(props.focusNeighbors, "Slider");
    if (neighbors !== undefined) out.focusNeighbors = neighbors;
  }
  if (props.disabled !== undefined) {
    if (typeof props.disabled !== "boolean") {
      throw new Error("Slider: `disabled` must be a boolean");
    }
    if (props.disabled) out.disabled = true;
  }
  applyA11yFields(out, props, "Slider");
  return out;
}

// --- Bar --------------------------------------------------------------------

/** Props for `Bar`. `bind` is a `SliderBindProp` (numeric slot). */
export type BarProps = {
  bind: BarBindProp;
  max: BarMaxProp;
  fill: WidgetColor;
  background: WidgetColor;
  /** Logical-reference px; omitted preserves the 120px default. */
  width?: number;
  /** Logical-reference px; omitted preserves the 12px default. */
  height?: number;
  styleRanges?: StyleRangesProp;
  id?: string;
  visibleWhen?: Predicate;
  /** Requires `visibleWhen`; the retained UI fades the terminal bar linearly. */
  exitFade?: BarExitFade;
  role?: WidgetRole;
};

/**
 * A passive `bar`: fill fraction is `value/max` clamped to `[0, 1]`.
 * `styleRanges` recolors the fill from that displayed fraction.
 */
export function Bar(props: BarProps): WidgetDescriptor {
  requireObject(props, "Bar");
  const bind = buildBind(props.bind, "Bar", "slider");
  if (bind === undefined) {
    throw new Error("Bar: `bind` is required");
  }
  const max = buildBarMax(props.max, "Bar");
  const fill = requireColor(props.fill, "fill", "Bar");
  const background = requireColor(props.background, "background", "Bar");

  const out: WidgetDescriptor = {
    kind: "bar",
    bind,
    max,
    fill,
    background,
  };
  for (const field of ["width", "height"] as const) {
    const value = props[field];
    if (value !== undefined) {
      requireFiniteNumber(value, field, "Bar");
      if (value <= 0) throw new Error(`Bar: \`${field}\` must be greater than zero`);
      out[field] = value;
    }
  }
  if (props.id !== undefined) {
    requireNonemptyString(props.id, "id", "Bar");
    out.id = props.id;
  }
  const styleRanges = buildStyleRanges(props.styleRanges, "Bar");
  if (styleRanges !== undefined) out.styleRanges = styleRanges;
  applyA11yFields(out, props, "Bar");
  if (props.exitFade !== undefined) {
    if (!("visibleWhen" in out)) {
      throw new Error("Bar: `exitFade` requires `visibleWhen`");
    }
    requireObject(props.exitFade, "Bar.exitFade");
    requireFiniteNumber(props.exitFade.durationMs, "exitFade.durationMs", "Bar");
    if (props.exitFade.durationMs <= 0) {
      throw new Error("Bar: `exitFade.durationMs` must be greater than zero");
    }
    out.exitFade = { durationMs: props.exitFade.durationMs };
  }
  return out;
}

// --- Ring -------------------------------------------------------------------

/** Presentation-only linear map for a bound `Ring.radius`. */
export type RingRadiusRange = { inputMax: number; min: number; max: number };

/** Props for `Ring`. Geometry is literal or a readonly state/local bind. */
export type RingProps = {
  diameter: number;
  radius: number | RingBindProp;
  radiusRange?: RingRadiusRange;
  thickness: number | RingBindProp;
  startAngle?: number | RingBindProp;
  sweep?: number | RingBindProp;
  fill: WidgetColor;
  track?: WidgetColor;
  id?: string;
  visibleWhen?: Predicate;
  role?: WidgetRole;
};

/** Build a passive annulus or angular arc descriptor. */
export function Ring(props: RingProps): WidgetDescriptor {
  requireObject(props, "Ring");
  requireFiniteF32Number(props.diameter, "diameter", "Ring");
  if (props.diameter <= 0) {
    throw new Error("Ring: `diameter` must be greater than zero");
  }
  const radius = buildScalar(props.radius, "radius", "Ring");
  if (props.radiusRange !== undefined) {
    if (typeof radius === "number") {
      throw new Error("Ring: `radiusRange` requires a bound `radius`");
    }
    requireObject(props.radiusRange, "Ring.radiusRange");
    requireFiniteF32Number(props.radiusRange.inputMax, "radiusRange.inputMax", "Ring");
    requireFiniteF32Number(props.radiusRange.min, "radiusRange.min", "Ring");
    requireFiniteF32Number(props.radiusRange.max, "radiusRange.max", "Ring");
    if (props.radiusRange.inputMax <= 0 || props.radiusRange.min <= 0) {
      throw new Error("Ring: `radiusRange.inputMax` and `radiusRange.min` must be greater than zero");
    }
    if (props.radiusRange.max < props.radiusRange.min || props.radiusRange.max > props.diameter / 2) {
      throw new Error("Ring: `radiusRange.max` must be at least `min` and no greater than half of `diameter`");
    }
  }
  const thickness = buildScalar(props.thickness, "thickness", "Ring");
  if (typeof radius === "number") {
    if (radius <= 0) throw new Error("Ring: `radius` must be greater than zero");
    if (radius > props.diameter / 2) {
      throw new Error("Ring: `radius` must not exceed half of `diameter`");
    }
  }
  if (typeof thickness === "number") {
    if (thickness <= 0) throw new Error("Ring: `thickness` must be greater than zero");
    if (typeof radius === "number" && thickness > radius) {
      throw new Error("Ring: `thickness` must not exceed `radius`");
    }
  }
  const fill = requireF32Color(props.fill, "fill", "Ring");

  const out: WidgetDescriptor = {
    kind: "ring",
    diameter: props.diameter,
    radius,
    thickness,
  };
  if (props.radiusRange !== undefined) out.radiusRange = props.radiusRange;
  if (props.startAngle !== undefined) {
    out.startAngle = buildScalar(props.startAngle, "startAngle", "Ring");
  }
  if (props.sweep !== undefined) {
    const sweep = buildScalar(props.sweep, "sweep", "Ring");
    if (typeof sweep === "number" && (sweep <= 0 || sweep > 360)) {
      throw new Error("Ring: `sweep` must be within (0, 360]");
    }
    out.sweep = sweep;
  }
  out.fill = fill;
  if (props.track !== undefined) out.track = requireF32Color(props.track, "track", "Ring");
  if (props.id !== undefined) {
    requireNonemptyString(props.id, "id", "Ring");
    out.id = props.id;
  }
  applyA11yFields(out, props, "Ring");
  return out;
}

// --- Announce ---------------------------------------------------------------

/**
 * Props for `Announce`. `text` is the positional second argument (not a prop);
 * `priority` defaults to `"polite"` and round-trips to omission. `visibleWhen`
 * gates the announcement reactively.
 */
export type AnnounceProps = {
  priority?: AnnouncePriority;
  visibleWhen?: Predicate;
};

/**
 * A non-visual `announce` widget (M13 G2): lays out as nothing; its `text` is a
 * live-region message routed to the platform a11y layer at the declared
 * `priority`. `text` is the POSITIONAL second argument. `priority` is emitted
 * ONLY for `"assertive"`; `"polite"` (and an omitted value) drop the key,
 * matching the Rust `skip_serializing_if = "is_polite"`. Mirrors `AnnounceWidget`.
 */
export function Announce(props: AnnounceProps, text: LocalizedText): WidgetDescriptor {
  requireObject(props, "Announce");
  requireString(text, "text", "Announce");
  const out: WidgetDescriptor = { kind: "announce", text };
  if (props.priority !== undefined) {
    if (props.priority !== "polite" && props.priority !== "assertive") {
      throw new Error('Announce: `priority` must be "polite" or "assertive"');
    }
    if (props.priority === "assertive") out.priority = "assertive";
  }
  const visibleWhen = buildPredicate(props.visibleWhen, "visibleWhen", "Announce");
  if (visibleWhen !== undefined) out.visibleWhen = visibleWhen;
  return out;
}
