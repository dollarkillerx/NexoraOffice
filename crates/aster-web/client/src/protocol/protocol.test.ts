import { describe, expect, it } from "vitest";
import examples from "../../../api/examples.json";
import type { Methods, Notifications, Op, RpcErrorBody } from "./types";

// Every example is assigned to its type with `satisfies`: a field that is
// missing, misspelt or of the wrong kind makes `npm run typecheck` fail.
// A JSON import widens every string literal to `string`, so the types are
// compared with their literal unions widened too; the few closed sets of
// strings are then checked at run time. The runtime checks also prove the
// set of names is the same on both sides, so a method added to the contract
// without a type fails too.

type Loose<T> = T extends string
  ? string
  : T extends readonly (infer U)[]
    ? Loose<U>[]
    : T extends object
      ? string extends keyof T
        ? { [K in keyof T]: Loose<T[K]> | undefined } // TypeScript merges differing tables in an array
        : { [K in keyof T]: Loose<T[K]> }
      : T;

type MethodExamples = { [K in keyof Methods]: Loose<{ params: Methods[K]["params"]; result: Methods[K]["result"] }> };
type NotificationExamples = { [K in keyof Notifications]: Loose<Notifications[K]>[] };

const methods = examples.methods satisfies MethodExamples;
const ops = examples.ops satisfies Loose<Op>[];
const notifications = examples.notifications satisfies NotificationExamples;
const errors = examples.errors satisfies Loose<RpcErrorBody>[];

// The reverse direction: the type lists exactly the example keys.
const methodNames: Record<keyof Methods, true> = {
  "session.hello": true, "session.join": true, "session.leave": true, "session.presence": true,
  "workbook.list": true, "workbook.create": true, "workbook.rename": true, "workbook.info": true,
  "sheet.cells": true, "op.apply": true, "op.undo": true, "op.redo": true,
  "version.list": true, "version.create": true, "version.restore": true, "history.list": true,
  "token.list": true, "token.create": true, "token.revoke": true,
};
const notificationNames: Record<keyof Notifications, true> = {
  "op.applied": true, "cells.updated": true, "presence.changed": true, "users.changed": true,
  "workbook.renamed": true, "workbook.reset": true, "versions.changed": true,
};

describe("protocol examples", () => {
  it("has a type for every method, and no type without an example", () => {
    expect(Object.keys(methods).sort()).toEqual(Object.keys(methodNames).sort());
  });

  it("has a type for every notification", () => {
    expect(Object.keys(notifications).sort()).toEqual(Object.keys(notificationNames).sort());
  });

  it("covers every kind of change", () => {
    const kinds = new Set(ops.map((o) => o.type));
    expect([...kinds].sort()).toEqual(
      ["add_sheet", "clear", "delete", "delete_sheet", "format", "insert", "rename_sheet", "resize", "set_cells"],
    );
  });

  it("uses only the closed sets of strings the types name", () => {
    const kinds = new Set<string>();
    const walk = (v: unknown): void => {
      if (Array.isArray(v)) v.forEach(walk);
      else if (v && typeof v === "object") {
        for (const [k, x] of Object.entries(v)) {
          if (k === "kind" && typeof x === "string") kinds.add(x);
          walk(x);
        }
      }
    };
    walk(examples);
    const allowed = new Set(["person", "ai", "named", "auto", "before_restore", "number", "date", "error", "bool", "text"]);
    for (const k of kinds) expect(allowed.has(k), k).toBe(true);
  });

  it("lists the application error codes of section 3", () => {
    expect(errors.map((e) => e.data?.code)).toEqual([
      "not_found", "not_joined", "forbidden", "conflict", "invalid_op", "too_large", "unauthorized", "bad_file",
    ]);
  });
});
