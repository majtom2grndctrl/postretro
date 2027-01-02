// Expression props shared by the widget and container factories: a fluent ref or
// a raw `runtime.*` node lowers to its bare IR node, which is the wire form. The
// Luau factories carry the same checks inline.

import type { RuntimeValue } from "postretro";
import { loweredValue, type BoolRef, type NumberRef } from "../util/expression_refs";

/** A Bool expression, which stands wherever a `Predicate` does. */
export type BoolExpression = BoolRef | RuntimeValue;

/** A Number expression: a value a widget shows. */
export type NumberExpression = NumberRef | RuntimeValue;

/** The IR node behind an expression prop, or `undefined` for any other value. */
export function expressionNode(value: unknown): RuntimeValue | undefined {
  const node = loweredValue(value);
  if (node === null || typeof node !== "object") return undefined;
  return typeof (node as { op?: unknown }).op === "string" ? (node as RuntimeValue) : undefined;
}

/** Build a control's `disabled`: `false` and absent are omitted. */
export function buildDisabled(value: unknown, factory: string): true | RuntimeValue | undefined {
  if (value === undefined || value === false) return undefined;
  if (value === true) return true;
  const node = expressionNode(value);
  if (node === undefined) {
    throw new Error(`${factory}: \`disabled\` must be a boolean or a boolean expression`);
  }
  return node;
}
