import { describe, expect, it } from "vitest";
import examples from "../../../api/examples.json";
import {
  AUTH_FAILED_REASONS, FORBIDDEN_REASONS, HTTP_METHODS, INVALID_OP_REASONS, NOT_FOUND_REASONS, isSheetPresence, isSlidesPresence, isTextPresence, isWriterPresence,
  type Methods, type Notifications, type Op, type Presence, type RpcErrorBody,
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
// `more_methods` holds further examples of methods whose shapes go by the document's kind.
// A JSON array loses the link between a method's name and its shape, so each example must fit the shape of some method.
type MoreExample = { method: string } & { [K in keyof Methods]: Loose<{ params: Methods[K]["params"]; result: Methods[K]["result"] }> }[keyof Methods];
const moreMethods = examples.more_methods satisfies MoreExample[];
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
  "doc.list": true, "doc.create": true, "doc.get": true, "doc.rename": true, "workbook.info": true,
  "sheet.cells": true, "slides.info": true, "slides.read": true, "op.apply": true, "op.undo": true, "op.redo": true, "text.read": true, "text.changes": true, "writer.info": true, "writer.blocks": true,
  "version.list": true, "version.create": true, "version.restore": true, "history.list": true,
  "token.list": true, "token.create": true, "token.revoke": true,
};
const notificationNames: Record<keyof Notifications, true> = {
  "op.applied": true, "cells.updated": true, "presence.changed": true, "users.changed": true,
  "doc.renamed": true, "doc.reset": true, "versions.changed": true, "access.changed": true,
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
      [
        "add", "add_shape", "add_sheet", "add_slide", "batch", "clear", "columns", "delete", "delete_shapes", "delete_sheet", "delete_slides", "duplicate_shapes",
        "duplicate_slide", "edit", "format", "insert", "join", "look", "move_slides", "order", "para",
        "remove", "rename_sheet", "resize", "rows", "set_cells", "set_shapes", "set_slide", "set_text", "split", "text",
      ],
    );
  });

  it("holds further examples only of methods that have a type", () => {
    expect(moreMethods.length).toBeGreaterThan(0);
    for (const m of moreMethods) expect(Object.keys(methodNames), m.method).toContain(m.method);
  });

  it("has a text presence, a text join and a Markdown document among the further examples", () => {
    const joined = examples.more_methods.find((m) => m.method === "session.join")?.result as Methods["session.join"]["result"] | undefined;
    expect(joined?.doc.kind).toBe("markdown");
    expect(joined?.info).toBeUndefined();
    expect(joined?.users.every((u) => isTextPresence(u))).toBe(true);
    expect(examples.more_methods.filter((m) => m.method === "session.presence").map((m) => "cursor" in m.params)).toEqual([true, true, true, false, false]);
  });

  it("has a Word document among the further examples, with block positions in its presences", () => {
    const joined = examples.more_methods.filter((m) => m.method === "session.join").map((m) => m.result as Methods["session.join"]["result"]);
    const word = joined.find((j) => j.doc.kind === "writer");
    expect(word).toBeDefined();
    expect(word?.users.every((u) => isWriterPresence(u))).toBe(true);
    expect(word?.users.filter((u) => "cursor" in u && u.cursor !== null).every((u) => !isTextPresence(u))).toBe(true);
    expect(examples.more_methods.some((m) => m.method === "writer.blocks")).toBe(true);
  });

  it("has presentation presences, a slides.read with hidden slides and every shape of a patch among the examples", () => {
    const presences = examples.more_methods.filter((m) => m.method === "session.presence").map((m) => m.params as unknown as Presence).filter(isSlidesPresence);
    expect(presences.length).toBe(2);
    expect(presences[0]).toEqual({ slide: 256, shapes: [1048999, 1049000], editing: null });
    expect(presences.every((p) => !isSheetPresence(p) && !isTextPresence(p) && !isWriterPresence(p))).toBe(true);
    const read = examples.more_methods.find((m) => m.method === "slides.read")?.result as Methods["slides.read"]["result"] | undefined;
    expect(read?.slides[0]?.hidden).toBe(true);
    const applied = examples.notifications["op.applied"].filter((n) => "patch" in n && n.patch && ("shapes" in n.patch || "slides" in n.patch));
    expect(applied.length).toBeGreaterThanOrEqual(4);
  });

  it("tells the two presences apart by their fields", () => {
    const sheetJoin = methods["session.join"].result;
    expect(sheetJoin.users.every((u) => isSheetPresence(u as unknown as Presence))).toBe(true);
    expect(sheetJoin.info).toBeDefined();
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
    const allowed = new Set([
      "person", "ai", "named", "auto", "before_restore", "number", "date", "error", "bool", "text", "sheet", "markdown", "writer", "slides",
      // a shape's kind, and the kinds of a new shape
      "shape", "line", "picture", "table", "chart", "other", "rect", "round_rect", "ellipse", "triangle", "right_arrow",
    ]);
    for (const k of kinds) expect(allowed.has(k), k).toBe(true);
  });

  it("lists the application error codes of section 3", () => {
    expect(errors.map((e) => e.data?.code)).toEqual([
      "not_found", "not_joined", "not_found", "forbidden", "forbidden", "conflict", "invalid_op", "too_large",
      "unauthorized", "bad_file", "auth_failed", "auth_failed", "invalid_op", "invalid_op", "invalid_op", "invalid_op", "invalid_op",
      "invalid_op", "invalid_op", "invalid_op",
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
