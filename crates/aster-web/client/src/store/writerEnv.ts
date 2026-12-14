// Shared setup for the Word tests: a fake server with a Word document and any
// number of people, each with a client, a WriterStore and a WriterSession joined
// to it. Not used by the app itself.

import type { Account, BlockView, Look, ParaView, Role, User } from "../protocol";
import { Client } from "../net/client";
import { FakeServer, type FakeOptions, type FakeTransport } from "../net/fake";
import { PLAIN_LOOK } from "../net/fakeWriter";
import { settle } from "./testEnv";
import type { AppError, SessionEvent } from "./shell";
import { WriterSession } from "./writerSession";
import { WriterStore } from "./writerStore";

export type WPeer = {
  account: Account;
  transport: FakeTransport;
  client: Client;
  store: WriterStore;
  session: WriterSession;
  errors: AppError[];
  events: SessionEvent[];
};

export type WriterEnv = {
  server: FakeServer;
  docId: string;
  owner: WPeer;
  peers: WPeer[];
  ai: User;
  add(name: string, role?: Role): Promise<WPeer>;
  /** Wait until every peer has nothing unanswered, no call is on its way and all have the server's last change. */
  quiet(): Promise<void>;
  /** The server's blocks. */
  serverBlocks(): BlockView[];
};

/** A plain paragraph as the server's model makes them. */
export function para(id: string, text: string, extra: Partial<ParaView> = {}, look: Look = PLAIN_LOOK): ParaView {
  return { id, type: "p", look: { ...look }, spans: text === "" ? [] : [{ t: text }], ...extra };
}

export async function makeWriterEnv(options: FakeOptions = {}, blocks: BlockView[] = [para("b1", "Hello world"), para("b2", "Second paragraph")]): Promise<WriterEnv> {
  const server = new FakeServer(options);
  const peers: WPeer[] = [];
  const doc = { id: "" };

  const connect = async (account: Account): Promise<WPeer> => {
    const browser = server.signedInBrowser(account);
    const transport = server.connect(browser);
    const client = new Client(transport);
    const store = new WriterStore();
    let n = 0;
    const session = new WriterSession(client, store, doc.id, undefined, undefined, () => `n${account.username}${String(++n).padStart(8, "0")}`);
    const errors: AppError[] = [];
    const events: SessionEvent[] = [];
    session.errors.on((e) => errors.push(e));
    session.events.on((e) => events.push(e));
    session.start();
    const peer = { account, transport, client, store, session, errors, events };
    peers.push(peer);
    for (let i = 0; i < 200 && store.loadState === "loading"; i++) await new Promise((r) => setTimeout(r, 2));
    await settle();
    return peer;
  };

  const ownerAccount = server.auth.add({ username: "owner", displayName: "Owner", password: "test-password-1" });
  doc.id = server.createDoc("Report", ownerAccount.id, "writer", "", blocks).id;
  const owner = await connect(ownerAccount);

  const quiet = async () => {
    for (let i = 0; i < 400; i++) {
      await new Promise((r) => setTimeout(r, 2));
      const seq = server.docs.get(doc.id)!.seq;
      if (peers.every((p) => p.store.unsaved === 0 && p.session.live && p.transport.state === "open" && p.store.appliedSeq === seq)) {
        await settle();
        if (peers.every((p) => p.store.unsaved === 0 && p.session.live && p.store.appliedSeq === server.docs.get(doc.id)!.seq)) return;
      }
    }
  };

  return {
    server, docId: doc.id, owner, peers, ai: server.aiUser("Claude"),
    async add(name, role = "edit") {
      const account = server.auth.add({ username: name.toLowerCase(), displayName: name, password: "test-password-2" });
      const wb = server.docs.get(doc.id)!;
      wb.members.set(account.id, { account: account.id, username: account.username, display_name: name, role: role === "owner" ? "edit" : role, via_link: null, added_at: 1 });
      return connect(account);
    },
    quiet,
    serverBlocks: () => server.docs.get(doc.id)!.writer!.doc.body,
  };
}
