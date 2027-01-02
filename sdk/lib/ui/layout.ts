// UI layout factories (M13 G1a, Task 3): capitalized constructors for the three
// container widget kinds — VStack, HStack, Grid. Compose/SwiftUI lineage: the
// props object comes first and `children` is a POSITIONAL second argument, not a
// prop. Each does synchronous field-named validation and gives documented
// defaults, a plain descriptor whose keys are the camelCase wire form of the
// matching `postretro-ui` descriptor container variant.
//
// Containers take NO state bind (only text/panel/slider/bar bind). They may
// carry a backdrop `fill`/`border`, a `focus` policy, and focus fields. Field
// emission order matches the Rust struct declaration so the JSON re-serializes
// byte-identically against the descriptor round-trip fixtures.
// See: context/lib/ui.md · context/lib/scripting.md §7

import type { RuntimeValue } from "postretro";
import {
  type WidgetDescriptor,
  type WidgetSpacing,
  type WidgetAlign,
  type WidgetColor,
  type WidgetRole,
  type Predicate,
  type WidgetCondition,
  type BorderProp,
  type FocusNeighborsProp,
  type RepeatPolicyProp,
  validateBorder,
} from "./widgets";
import { __unwrapThemeToken } from "./theme";
import { expressionNode } from "./expressions";
import { buildPredicateCompare } from "./predicate_compare";

// --- Focus policy (container-only) ------------------------------------------

/** Traversal kind for a container's `focus` policy. */
export type FocusKind = "linear" | "spatial";

/**
 * A container focus policy: a bare-string shorthand (`"linear"`/`"spatial"`,
 * default wrap, no repeat) or a detailed object. Mirrors `descriptor.rs`
 * `FocusPolicy` (untagged: string shorthand or object).
 */
export type FocusPolicyProp =
  | FocusKind
  | { policy: FocusKind; wrap?: boolean; repeat?: RepeatPolicyProp };

/**
 * A vertical scroll viewport for a `VStack` or `Grid`: the container sizes to
 * its content up to `maxHeight` logical px, then clips and scrolls. Focus
 * outside the viewport scrolls it into view; the pointer wheel scrolls it. It
 * creates no focus stop or group. On an `HStack` it is ignored with a
 * load-time diagnostic.
 */
export type ScrollProp = { maxHeight: number };

/** Common container props shared by VStack/HStack/Grid (minus children). */
type ContainerCommonProps = {
  gap?: WidgetSpacing;
  padding?: WidgetSpacing;
  align?: WidgetAlign;
  id?: string;
  focusNeighbors?: FocusNeighborsProp;
  focus?: FocusPolicyProp;
  visibleWhen?: WidgetCondition;
  role?: WidgetRole;
};

/** Props for `VStack`/`HStack`. A stack may carry a backdrop `fill`/`border`. */
export type StackProps = ContainerCommonProps & {
  /** Fixed width in logical-reference pixels. Omit for content-driven sizing. */
  width?: number;
  /** Vertical scroll viewport. Honored on `VStack`; ignored with a diagnostic on `HStack`. */
  scroll?: ScrollProp;
  fill?: WidgetColor;
  border?: BorderProp;
  localState?: { scope: string; cells: Record<string, number | boolean | string | [number, number, number, number]> };
};

/** Props for `Grid`. Adds the required `cols`; no backdrop fill/border. */
export type GridProps = ContainerCommonProps & {
  cols: number;
  /** Vertical scroll viewport. */
  scroll?: ScrollProp;
};

// --- Validation helpers (container-local) ------------------------------------

function requireObject(props: unknown, factory: string): void {
  if (props === null || typeof props !== "object") {
    throw new Error(`${factory}: props must be an object`);
  }
}

function requireFiniteNumber(value: unknown, field: string, factory: string): void {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    throw new Error(`${factory}: \`${field}\` must be a finite number`);
  }
}

function requireNonemptyString(value: unknown, field: string, factory: string): void {
  if (typeof value !== "string" || value.length === 0) {
    throw new Error(`${factory}: \`${field}\` must be a nonempty string`);
  }
}

function unwrapToken(
  value: unknown,
  category: "color" | "spacing",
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

function validateSpacing(value: unknown, field: string, factory: string): WidgetSpacing {
  const token = unwrapToken(value, "spacing", field, factory);
  if (token !== undefined) {
    return token as WidgetSpacing;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`${field}\` must be a spacing token object, not a raw string`);
  }
  requireFiniteNumber(value, field, factory);
  return value as number;
}

function validateAlign(value: unknown, factory: string): WidgetAlign {
  const ok = value === "start" || value === "center" || value === "end" || value === "stretch";
  if (!ok) {
    throw new Error(`${factory}: \`align\` must be one of "start" | "center" | "end" | "stretch"`);
  }
  return value as WidgetAlign;
}

function validateColor(value: unknown, field: string, factory: string): WidgetColor {
  const token = unwrapToken(value, "color", field, factory);
  if (token !== undefined) {
    return token as WidgetColor;
  }
  if (typeof value === "string") {
    throw new Error(`${factory}: \`${field}\` must be a color token object, not a raw string`);
  }
  if (!Array.isArray(value) || value.length !== 4) {
    throw new Error(`${factory}: \`${field}\` must be a [r, g, b, a] tuple or a color token`);
  }
  for (let i = 0; i < 4; i++) {
    requireFiniteNumber(value[i], `${field}[${i}]`, factory);
  }
  return value as WidgetColor;
}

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

function buildFocusPolicy(value: unknown, factory: string): FocusPolicyProp | undefined {
  if (value === undefined) return undefined;
  if (value === "linear" || value === "spatial") return value;
  if (value === null || typeof value !== "object") {
    throw new Error(
      `${factory}: \`focus\` must be "linear" | "spatial" or a { policy, wrap?, repeat? } object`,
    );
  }
  const f = value as Record<string, unknown>;
  if (f.policy !== "linear" && f.policy !== "spatial") {
    throw new Error(`${factory}: \`focus.policy\` must be "linear" | "spatial"`);
  }
  const out: { policy: FocusKind; wrap?: boolean; repeat?: RepeatPolicyProp } = {
    policy: f.policy as FocusKind,
  };
  // `wrap` skip-serializes only when true (its default), so an authored `false`
  // is emitted and an authored/omitted `true` is dropped — matching the Rust
  // `skip_serializing_if = "is_true"`.
  if (f.wrap !== undefined) {
    if (typeof f.wrap !== "boolean") {
      throw new Error(`${factory}: \`focus.wrap\` must be a boolean`);
    }
    if (f.wrap === false) out.wrap = false;
  }
  if (f.repeat !== undefined) {
    const r = f.repeat as Record<string, unknown>;
    if (r === null || typeof r !== "object") {
      throw new Error(`${factory}: \`focus.repeat\` must be an object`);
    }
    requireFiniteNumber(r.initialDelayMs, "focus.repeat.initialDelayMs", factory);
    requireFiniteNumber(r.intervalMs, "focus.repeat.intervalMs", factory);
    out.repeat = {
      initialDelayMs: r.initialDelayMs as number,
      intervalMs: r.intervalMs as number,
    };
  }
  return out;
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

function applyRole(out: WidgetDescriptor, role: unknown, factory: string): void {
  if (role === undefined) return;
  if (typeof role !== "string" || !ROLES.has(role)) {
    throw new Error(
      `${factory}: \`role\` must be one of "tab" | "tablist" | "checkbox" | "radio" | "listitem" | "button" | "slider" | "progressbar" | "image" | "group" | "none"`,
    );
  }
  out.role = role;
}

function buildPredicate(value: unknown, field: string, factory: string): Predicate | RuntimeValue | undefined {
  if (value === undefined) return undefined;
  const node = expressionNode(value);
  if (node !== undefined) return node;
  if (value === null || typeof value !== "object") {
    throw new Error(`${factory}: \`${field}\` must be an object`);
  }
  const p = value as Record<string, unknown>;
  let out: Predicate;
  if (p.slot !== undefined) {
    requireNonemptyString(p.slot, `${field}.slot`, factory);
    out = { slot: p.slot as string } as Predicate;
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

function validateLocalState(value: unknown, factory: string): StackProps["localState"] | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(`${factory}: \`localState\` must be an object`);
  }
  const localState = value as Record<string, unknown>;
  requireNonemptyString(localState.scope, "localState.scope", factory);
  if (localState.cells === null || typeof localState.cells !== "object" || Array.isArray(localState.cells)) {
    throw new Error(`${factory}: \`localState.cells\` must be an object`);
  }
  for (const [name, cell] of Object.entries(localState.cells)) {
    if (name.length === 0) {
      throw new Error(`${factory}: \`localState.cells\` keys must be nonempty`);
    }
    if (typeof cell === "number") {
      requireFiniteNumber(cell, `localState.cells.${name}`, factory);
    } else if (typeof cell !== "boolean" && typeof cell !== "string") {
      if (!Array.isArray(cell) || cell.length !== 4) {
        throw new Error(`${factory}: \`localState.cells.${name}\` must be a number, boolean, string, or color tuple`);
      }
      for (let i = 0; i < 4; i++) {
        requireFiniteNumber(cell[i], `localState.cells.${name}[${i}]`, factory);
      }
    }
  }
  return value as StackProps["localState"];
}

function buildScroll(value: unknown, factory: string): ScrollProp | undefined {
  if (value === undefined) return undefined;
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new Error(`${factory}: \`scroll\` must be a { maxHeight } object`);
  }
  const maxHeight = (value as Record<string, unknown>).maxHeight;
  requireFiniteNumber(maxHeight, "scroll.maxHeight", factory);
  if ((maxHeight as number) <= 0) {
    throw new Error(`${factory}: \`scroll.maxHeight\` must be greater than 0`);
  }
  return { maxHeight: maxHeight as number };
}

function validateChildren(children: unknown, factory: string): WidgetDescriptor[] {
  if (!Array.isArray(children)) {
    throw new Error(`${factory}: \`children\` must be an array of widget descriptors`);
  }
  children.forEach((c, i) => {
    if (c === null || typeof c !== "object" || typeof (c as { kind?: unknown }).kind !== "string") {
      throw new Error(`${factory}: \`children[${i}]\` must be a widget descriptor (a \`kind\`-tagged object)`);
    }
  });
  return children as WidgetDescriptor[];
}

/**
 * Build the shared container fields in Rust declaration order, appending into
 * `out` (which already carries `kind` plus `gap`/`padding`/`align` — and `cols`
 * for a grid). Emits `id`, `focusNeighbors`, `focus` only
 * when authored (matching each field's `skip_serializing_if`), then `children`
 * last (always present, even when empty). Stack-only `fill`/`border` are inserted
 * by the caller BEFORE this runs so the field order stays correct.
 */
function applyCommonTail(
  out: WidgetDescriptor,
  props: ContainerCommonProps,
  children: WidgetDescriptor[],
  factory: string,
  localState?: StackProps["localState"],
): void {
  if (props.id !== undefined) {
    requireNonemptyString(props.id, "id", factory);
    out.id = props.id;
  }
  const neighbors = buildFocusNeighbors(props.focusNeighbors, factory);
  if (neighbors !== undefined) out.focusNeighbors = neighbors;
  const focus = buildFocusPolicy(props.focus, factory);
  if (focus !== undefined) out.focus = focus;
  if (localState !== undefined) out.localState = localState;
  const visibleWhen = buildPredicate(props.visibleWhen, "visibleWhen", factory);
  if (visibleWhen !== undefined) out.visibleWhen = visibleWhen;
  applyRole(out, props.role, factory);
  out.children = children;
}

// --- Stacks -----------------------------------------------------------------

/**
 * A vertical stack (`vstack`): lays `children` top-to-bottom with `gap` between
 * them, `padding` inside, cross-axis `align`. `gap`/`padding` default to 0,
 * `align` to `"start"`. `children` is a positional second argument. May carry a
 * backdrop `fill`/`border`. Mirrors `descriptor.rs` `ContainerWidget`.
 */
export function VStack(props: StackProps = {}, children: WidgetDescriptor[] = []): WidgetDescriptor {
  return buildStack("vstack", "VStack", props, children);
}

/**
 * A horizontal stack (`hstack`): lays `children` left-to-right. Same props and
 * defaults as `VStack`. `children` is a positional second argument. Mirrors
 * `descriptor.rs` `ContainerWidget`.
 */
export function HStack(props: StackProps = {}, children: WidgetDescriptor[] = []): WidgetDescriptor {
  return buildStack("hstack", "HStack", props, children);
}

function buildStack(
  kind: "vstack" | "hstack",
  factory: string,
  props: StackProps,
  children: WidgetDescriptor[],
): WidgetDescriptor {
  requireObject(props, factory);
  const gap = validateSpacing(props.gap ?? 0.0, "gap", factory);
  const padding = validateSpacing(props.padding ?? 0.0, "padding", factory);
  const align = validateAlign(props.align ?? "start", factory);
  const kids = validateChildren(children, factory);

  const out: WidgetDescriptor = { kind, gap, padding, align };
  if (props.width !== undefined) {
    requireFiniteNumber(props.width, "width", factory);
    if (props.width <= 0) throw new Error(`${factory}: \`width\` must be greater than 0`);
    out.width = props.width;
  }
  // An HStack's `scroll` is still emitted: the engine's drain diagnoses and
  // ignores it, so the authoring mistake surfaces in the load log.
  const scroll = buildScroll(props.scroll, factory);
  if (scroll !== undefined) out.scroll = scroll;
  // width/scroll/fill/border come before the common tail in the Rust struct order.
  if (props.fill !== undefined) out.fill = validateColor(props.fill, "fill", factory);
  if (props.border !== undefined) out.border = validateBorder(props.border, factory);
  const localState = validateLocalState(props.localState, factory);
  applyCommonTail(out, props, kids, factory, localState);
  return out;
}

// --- Grid -------------------------------------------------------------------

/**
 * A `grid` container: flows `children` across `cols` columns with `gap`,
 * `padding`, and cross-axis `align`. `cols` is required (an integer ≥ 1). No
 * backdrop fill/border (a grid carries none in the wire model). `children` is a
 * positional second argument. Mirrors `descriptor.rs` `GridWidget`.
 */
export function Grid(props: GridProps, children: WidgetDescriptor[] = []): WidgetDescriptor {
  requireObject(props, "Grid");
  const gap = validateSpacing(props.gap ?? 0.0, "gap", "Grid");
  const padding = validateSpacing(props.padding ?? 0.0, "padding", "Grid");
  const align = validateAlign(props.align ?? "start", "Grid");
  if (
    typeof props.cols !== "number" ||
    !Number.isFinite(props.cols) ||
    props.cols < 1 ||
    Math.floor(props.cols) !== props.cols
  ) {
    throw new Error("Grid: `cols` must be an integer >= 1");
  }
  const kids = validateChildren(children, "Grid");

  const out: WidgetDescriptor = { kind: "grid", gap, padding, align, cols: props.cols };
  const scroll = buildScroll(props.scroll, "Grid");
  if (scroll !== undefined) out.scroll = scroll;
  applyCommonTail(out, props, kids, "Grid");
  return out;
}
