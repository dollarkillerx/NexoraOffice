import { describe, expect, it } from "vitest";
import examples from "../../../api/examples.json";
import {
  AUTH_FAILED_REASONS, FORBIDDEN_REASONS, HTTP_METHODS, INVALID_OP_REASONS, NOT_FOUND_REASONS,
  type Methods, type Notifications, type Op, type RpcErrorBody,
} from "./types";

// Every example is assigned to its type with `satisfies`: a field that is
// missing, misspelt or of the wrong kind makes `npm run typecheck` fail.
// A JSON import widens every string literal to `string`, so the types are
// compared with their literal unions widened too; the few closed sets of
// strings are then checked at run time. The runtime checks also prove the
// set of names is the same on both sides, so a method added to the contract
// without a type fails too.

type Loose<T> = T extends string
  ? string
  : T extends boolean
    ? boolean // `guest: true` is read from JSON as a plain boolean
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
  "auth.me": true, "auth.setup": true, "auth.login": true, "auth.logout": true, "auth.guest": true,
  "auth.change_password": true, "auth.update_profile": true,
  "account.list": true, "account.create": true, "account.update": true, "account.set_password": true,
  "share.list": true, "share.add": true, "share.remove": true, "share.link_create": true,
  "share.link_update": true, "share.link_revoke": true, "share.peek": true, "share.open": true,
  "workbook.list": true, "workbook.create": true, "workbook.rename": true, "workbook.info": true,
  "sheet.cells": true, "op.apply": true, "op.undo": true, "op.redo": true,
  "version.list": true, "version.create": true, "version.restore": true, "history.list": true,
  "token.list": true, "token.create": true, "token.revoke": true,
};
const notificationNames: Record<keyof Notifications, true> = {
  "op.applied": true, "cells.updated": true, "presence.changed": true, "users.changed": true,
  "workbook.renamed": true, "workbook.reset": true, "versions.changed": true, "access.changed": true,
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
      "not_found", "not_joined", "not_found", "forbidden", "forbidden", "conflict", "invalid_op", "too_large",
      "unauthorized", "bad_file", "auth_failed", "auth_failed",
    ]);
  });

  it("uses only reasons from the closed lists of section 3", () => {
    const known = new Set<string>([...INVALID_OP_REASONS, ...FORBIDDEN_REASONS, ...AUTH_FAILED_REASONS, ...NOT_FOUND_REASONS]);
    const reasons = errors.map((e) => e.data?.reason).filter((r): r is string => r !== undefined);
    expect(reasons.length).toBeGreaterThan(4);
    for (const r of reasons) expect(known.has(r), r).toBe(true);
    // `too_many_attempts` is the one answer that says how long to wait.
    expect(errors.find((e) => e.data?.reason === "too_many_attempts")?.data?.retry_after).toBeGreaterThan(0);
  });

  it("sends session.hello with no parameters", () => {
    expect(methods["session.hello"].params).toEqual({});
  });

  it("names the methods that go over HTTP, and they all have an example", () => {
    for (const m of HTTP_METHODS) expect(methods, m).toHaveProperty(m);
    expect([...HTTP_METHODS].sort()).toEqual(
      [...Object.keys(methods).filter((m) => m.startsWith("auth.") || m.startsWith("account.")), "share.peek", "share.open"].sort(),
    );
  });

  it("marks a guest, and only a guest, in a person list", () => {
    const joined = methods["session.join"].result.users.map((u) => u.user.guest);
    expect(joined).toEqual([undefined, true]);
  });
});
