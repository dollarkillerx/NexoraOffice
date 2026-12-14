// Shared setup for the text tests: a fake server with a Markdown document and
// any number of people, each with a client, a TextStore and a TextSession
// joined to it. Not used by the app itself.

import type { Account, Role, User } from "../protocol";
import { Client } from "../net/client";
import { FakeServer, type FakeOptions, type FakeTransport } from "../net/fake";
import { settle } from "./testEnv";
import type { AppError, SessionEvent } from "./shell";
import { TextSession } from "./textSession";
import { TextStore } from "./textStore";

export type Peer = {
  account: Account;
  transport: FakeTransport;
  client: Client;
  store: TextStore;
  session: TextSession;
  errors: AppError[];
  events: SessionEvent[];
};

export type TextEnv = {
  server: FakeServer;
  docId: string;
  owner: Peer;
  /** Someone with no connection, writing straight into the server (an AI token, say). */
  ai: User;
  add(name: string, role?: Role, now?: () => number): Promise<Peer>;
  /** Wait until every peer has nothing unanswered and no call is on its way. */
  quiet(): Promise<void>;
  /** The server's text. */
  serverText(): string;
};

export async function makeTextEnv(options: FakeOptions = {}, text = "", now?: () => number): Promise<TextEnv> {
  const server = new FakeServer(options);
  const peers: Peer[] = [];
  const doc = { id: "" };

  const connect = async (account: Account, clock?: () => number): Promise<Peer> => {
    const browser = server.signedInBrowser(account);
    const transport = server.connect(browser);
    const client = new Client(transport);
    const store = new TextStore();
    const session = new TextSession(client, store, doc.id, clock);
    const errors: AppError[] = [];
    const events: SessionEvent[] = [];
    session.errors.on((e) => errors.push(e));
    session.events.on((e) => events.push(e));
    session.start();
    const peer = { account, transport, client, store, session, errors, events };
    peers.push(peer);
    for (let i = 0; i < 100 && store.loadState === "loading"; i++) await new Promise((r) => setTimeout(r, 2));
    await settle();
    return peer;
  };

  const ownerAccount = server.auth.add({ username: "owner", displayName: "Owner", password: "test-password-1" });
  doc.id = server.createDoc("Notes", ownerAccount.id, "markdown", text).id;
  const owner = await connect(ownerAccount, now);

  const quiet = async () => {
    for (let i = 0; i < 200; i++) {
      await new Promise((r) => setTimeout(r, 1));
      if (peers.every((p) => p.store.unsaved === 0 && p.transport.state === "open")) {
        await settle();
        if (peers.every((p) => p.store.unsaved === 0 && p.store.appliedSeq === server.docs.get(doc.id)!.seq)) return;
      }
    }
  };

  return {
    server,
    docId: doc.id,
    owner,
    ai: server.aiUser("Claude"),
    async add(name, role = "edit", clock) {
      const account = server.auth.add({ username: name.toLowerCase(), displayName: name, password: "test-password-2" });
      const wb = server.docs.get(doc.id)!;
      wb.members.set(account.id, { account: account.id, username: account.username, display_name: name, role: role === "owner" ? "edit" : role, via_link: null, added_at: 1 });
      return connect(account, clock);
    },
    quiet,
    serverText: () => server.docs.get(doc.id)!.text,
  };
}
