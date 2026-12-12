// Shared setup for the tests: a fake server, a workbook on it, and a client
// session joined to it. Not used by the app itself.

import type { Op, User } from "../protocol";
import { Client } from "../net/client";
import { FakeServer, type FakeOptions, type FakeTransport } from "../net/fake";
import { DocStore } from "./doc";
import { Session, type AppError } from "./session";

/** Let every queued microtask and zero-delay timer run, so answers and notifications arrive. */
export async function settle(times = 3): Promise<void> {
  for (let i = 0; i < times; i++) await new Promise((r) => setTimeout(r, 0));
}

export type Env = {
  server: FakeServer;
  wbId: string;
  sheetId: number;
  transport: FakeTransport;
  client: Client;
  store: DocStore;
  session: Session;
  errors: AppError[];
  /** Someone else, writing straight into the server. */
  other: User;
  otherApply(op: Op): number;
};

export async function makeEnv(options: FakeOptions = {}, name = "Tester"): Promise<Env> {
  const server = new FakeServer(options);
  const wb = server.createWorkbook("Test");
  const sheetId = wb.sheets[0]!.id;
  const transport = server.connect();
  const client = new Client(transport, { clientId: "c_testtesttesttesttest01", name });
  const store = new DocStore();
  const session = new Session(client, store, wb.id);
  const errors: AppError[] = [];
  session.errors.on((e) => errors.push(e));
  session.start();
  // With a latency the join takes a few timer turns.
  for (let i = 0; i < 100 && store.loadState === "loading"; i++) await new Promise((r) => setTimeout(r, 2));
  await settle();
  const other: User = { id: "u_other", name: "Mika", color: "#1f9d8b", kind: "person" };
  return {
    server, wbId: wb.id, sheetId, transport, client, store, session, errors, other,
    otherApply: (op) => server.applyAs(wb.id, other, op),
  };
}

export function textAt(env: Env, r: number, c: number): string | undefined {
  return env.store.resolve(env.sheetId, r, c).view?.t;
}
