// Transaction declarations: `defineTransaction`, what a player pays and what
// they get for it. Pure data; one counts only once `defineMod({ transactions })`
// registers it.
// See: context/lib/items.md §4

import { boolNode, loweredValue } from "../util/expression_refs";
import { lowerGives } from "./entity_references";
import { BINDING_NAME_SUGAR_DIAGNOSTIC } from "./impact_events";

type Transaction = import("postretro").Transaction;
type TransactionOptions = import("postretro").TransactionOptions;

// Declarations `defineMod({ transactions })` resolves each handle through.
const transactionDeclarations = new WeakMap<object, object>();

/** Declare what a player pays and what they get, for a button, a vending machine or a paid door to share. All of it happens or none: it is refused, and costs nothing, when they are short of any part of `cost`, when nothing in `gives` would change a credited player, or when `when` is false. Omit `name` only in a TypeScript direct top-level binding declaration whose only argument is an object literal; scripts-build names it by its binding. Register it with `defineMod({ transactions: [transaction] })`. */
export function defineTransaction(options: TransactionOptions): Transaction;
export function defineTransaction(name: string, options: TransactionOptions): Transaction;
export function defineTransaction(
  nameOrOptions: string | TransactionOptions,
  options?: TransactionOptions,
): Transaction {
  if (typeof nameOrOptions !== "string") throw new TypeError(BINDING_NAME_SUGAR_DIAGNOSTIC);
  const name = nameOrOptions;
  const declaration: Record<string, unknown> = { ...(options ?? {}), kind: "transaction", name };
  for (const key of ["cost", "gives"]) {
    if (declaration[key] !== undefined) declaration[key] = lowerGives(declaration[key], `defineTransaction("${name}").${key}`);
  }
  const when = declaration.when;
  if (when !== undefined) declaration.when = typeof when === "boolean" ? boolNode(when) : loweredValue(when);
  const handle = Object.freeze({ kind: "transaction", name }) as Transaction;
  transactionDeclarations.set(handle, Object.freeze(declaration));
  return handle;
}

/** The declaration a `transactions` entry carries across the manifest. Anything else passes through, and the engine rejects it naming the list entry. */
export function transactionDeclarationOf(entry: unknown): unknown {
  if (entry === null || typeof entry !== "object") return entry;
  return transactionDeclarations.get(entry) ?? entry;
}

/** Whether `value` is a transaction's handle. */
export function isTransaction(value: unknown): value is Transaction {
  return value !== null && typeof value === "object" && (value as { kind?: unknown }).kind === "transaction";
}

/** The name of a transaction's handle. */
export function transactionName(value: unknown, path: string): string {
  if (!isTransaction(value)) throw new TypeError(`${path}: pass a defineTransaction value, never a string`);
  return value.name;
}
