// Shared setup for the tests: a fake server, a doc on it, and a client
// session joined to it. Not used by the app itself.

import type { Account, Op, User } from "../protocol";
import { Client } from "../net/client";
import { FakeServer, type FakeBrowser, type FakeOptions, type FakeTransport } from "../net/fake";
import { DocStore } from "./doc";
import { Session } from "./session";
import type { AppError } from "./shell";

/** Let every queued microtask and zero-delay timer run, so answers and notifications arrive. */
export async function settle(times = 3): Promise<void> {
  for (let i = 0; i < times; i++) await new Promise((r) => setTimeout(r, 0));
}

export type Env = {
  server: FakeServer;
  /** The account that owns the doc and is signed in in the first browser. */
  account: Account;
  browser: FakeBrowser;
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
  const account = server.auth.add({ username: "tester", displayName: name, password: "test-password-1" });
  const wb = server.createDoc("Test", account.id);
  const sheetId = wb.sheets[0]!.id;
  const browser = server.signedInBrowser(account);
  const transport = server.connect(browser);
  const client = new Client(transport);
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
    server, account, browser, wbId: wb.id, sheetId, transport, client, store, session, errors, other,
    otherApply: (op) => server.applyAs(wb.id, other, op),
  };
}

export function textAt(env: Env, r: number, c: number): string | undefined {
  return env.store.resolve(env.sheetId, r, c).view?.t;
}

/** Another person: an account, a browser signed in as it, and a client on a connection of that browser. */
export function addPerson(env: Env, displayName: string, username = displayName.toLowerCase()) {
  const account = env.server.auth.add({ username, displayName, password: "test-password-2" });
  const browser = env.server.signedInBrowser(account);
  const transport = env.server.connect(browser);
  const client = new Client(transport);
  return { account, browser, transport, client };
}

/** Share the test doc with a person by name, as the owner would. */
export function shareWith(env: Env, accountId: string, role: "edit" | "view"): void {
  const wb = env.server.docs.get(env.wbId)!;
  const a = env.server.auth.byId(accountId)!;
  wb.members.set(accountId, { account: accountId, username: a.username, display_name: a.display_name, role, via_link: null, added_at: 1 });
}
