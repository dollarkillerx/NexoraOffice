import { describe, expect, it } from "vitest";
import { makeEnv, settle } from "../store/testEnv";
import { commitAndEditNext, commitEdit } from "./actions";

describe("commitAndEditNext (Return in the phone's edit bar)", () => {
  it("commits, moves one row down and edits that cell, with its content", async () => {
    const env = await makeEnv();
    const { store, session } = env;
    env.session.setCells([{ r: 1, c: 0, input: "below" }]);
    await settle();
    store.select({ r: 0, c: 0 });
    store.beginEdit("first", "bar");
    const next = commitAndEditNext(store, session);
    expect(next).toEqual({ r: 1, c: 0 });
    expect(store.active).toEqual({ r: 1, c: 0 });
    expect(store.edit).toMatchObject({ r: 1, c: 0, text: "below", origin: "bar" });
    await settle();
    expect(store.resolve(store.activeSheet, 0, 0).view?.t).toBe("first");
    // Again: an empty cell starts with no text.
    store.setEditText("second");
    commitAndEditNext(store, session);
    expect(store.edit).toMatchObject({ r: 2, c: 0, text: "" });
    await settle();
    expect(store.resolve(store.activeSheet, 1, 0).view?.t).toBe("second");
  });

  it("notifies the bar so that an edit is there after each call, never absent at the end", async () => {
    const env = await makeEnv();
    env.store.select({ r: 0, c: 0 });
    env.store.beginEdit("x", "bar");
    commitAndEditNext(env.store, env.session);
    expect(env.store.edit).not.toBeNull();
  });

  it("does nothing when there is no edit", async () => {
    const env = await makeEnv();
    expect(commitAndEditNext(env.store, env.session)).toBeNull();
    expect(env.store.edit).toBeNull();
  });

  it("the check button (commit without a move) closes and stays on the cell", async () => {
    const env = await makeEnv();
    env.store.select({ r: 0, c: 0 });
    env.store.beginEdit("x", "bar");
    expect(commitEdit(env.store, env.session, null)).toBeNull();
    expect(env.store.edit).toBeNull();
    expect(env.store.active).toEqual({ r: 0, c: 0 });
  });
});
