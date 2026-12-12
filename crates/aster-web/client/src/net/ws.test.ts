import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Client } from "./client";
import { OfflineError, RpcError } from "./transport";
import { WebSocketTransport, defaultSocketUrl, reconnectDelay, type SocketLike } from "./ws";

class FakeSocket implements SocketLike {
  readyState = 0;
  onopen: SocketLike["onopen"] = null;
  onclose: SocketLike["onclose"] = null;
  onerror: SocketLike["onerror"] = null;
  onmessage: SocketLike["onmessage"] = null;
  sent: { id?: number; method?: string; params?: unknown }[] = [];
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  close() {
    this.readyState = 3;
    this.onclose?.({});
  }
  open() {
    this.readyState = 1;
    this.onopen?.({});
  }
  reply(msg: unknown) {
    this.onmessage?.({ data: JSON.stringify(msg) });
  }
}

describe("reconnectDelay", () => {
  it("grows with each failed attempt, is cut by jitter and stops growing", () => {
    expect(reconnectDelay(0, 1)).toBe(500);
    expect(reconnectDelay(1, 1)).toBe(1000);
    expect(reconnectDelay(3, 1)).toBe(4000);
    expect(reconnectDelay(0, 0)).toBe(250);
    expect(reconnectDelay(20, 1)).toBe(15000);
    expect(reconnectDelay(20, 0)).toBe(7500);
  });

  it("builds the socket address from the page's own origin", () => {
    expect(defaultSocketUrl({ protocol: "https:", host: "a.example:8443" })).toBe("wss://a.example:8443/ws");
    expect(defaultSocketUrl({ protocol: "http:", host: "localhost:5173" })).toBe("ws://localhost:5173/ws");
  });
});

describe("WebSocketTransport", () => {
  let sockets: FakeSocket[];
  beforeEach(() => {
    vi.useFakeTimers();
    sockets = [];
  });
  afterEach(() => vi.useRealTimers());

  const make = () =>
    new WebSocketTransport({
      url: "ws://x/ws",
      random: () => 1,
      factory: () => {
        const s = new FakeSocket();
        sockets.push(s);
        return s;
      },
    });

  it("sends requests, matches answers by id and turns error answers into RpcError", async () => {
    const t = make();
    sockets[0]!.open();
    expect(t.state).toBe("open");
    const ok = t.request("workbook.list", {});
    const bad = t.request("workbook.info", { workbook: "x" });
    const [a, b] = sockets[0]!.sent;
    sockets[0]!.reply({ jsonrpc: "2.0", id: b!.id, error: { code: -32001, message: "no", data: { code: "not_found" } } });
    sockets[0]!.reply({ jsonrpc: "2.0", id: a!.id, result: { workbooks: [] } });
    await expect(ok).resolves.toEqual({ workbooks: [] });
    await expect(bad).rejects.toBeInstanceOf(RpcError);
    await expect(bad).rejects.toMatchObject({ kind: "not_found" });
  });

  it("hands on notifications", () => {
    const t = make();
    sockets[0]!.open();
    const seen: string[] = [];
    t.onNotification((n) => seen.push(n.method));
    sockets[0]!.reply({ jsonrpc: "2.0", method: "versions.changed", params: { workbook: "w" } });
    expect(seen).toEqual(["versions.changed"]);
  });

  it("fails waiting calls when the socket closes and reconnects after a growing delay", async () => {
    const t = make();
    const states: string[] = [];
    t.onState((s) => states.push(s));
    sockets[0]!.open();
    const waiting = t.request("workbook.list", {});
    sockets[0]!.close();
    await expect(waiting).rejects.toBeInstanceOf(OfflineError);
    expect(t.state).toBe("closed");
    await expect(t.request("workbook.list", {})).rejects.toBeInstanceOf(OfflineError);
    vi.advanceTimersByTime(499);
    expect(sockets.length).toBe(1);
    vi.advanceTimersByTime(2);
    expect(sockets.length).toBe(2);
    sockets[1]!.close(); // second failure: 1 s
    vi.advanceTimersByTime(999);
    expect(sockets.length).toBe(2);
    vi.advanceTimersByTime(2);
    expect(sockets.length).toBe(3);
    sockets[2]!.open();
    expect(t.state).toBe("open");
    expect(states).toEqual(["open", "closed", "connecting", "closed", "connecting", "open"]);
  });

  it("gives up on a call that is never answered and reconnects", async () => {
    const t = make();
    sockets[0]!.open();
    const p = t.request("workbook.list", {});
    const caught = p.catch((e) => e);
    vi.advanceTimersByTime(20_001);
    expect(await caught).toBeInstanceOf(OfflineError);
    expect(t.state).toBe("closed");
    vi.advanceTimersByTime(600);
    expect(sockets.length).toBe(2);
  });

  it("nudge tries at once, and close stops everything", () => {
    const t = make();
    sockets[0]!.open();
    sockets[0]!.close();
    t.nudge();
    expect(sockets.length).toBe(2);
    t.close();
    vi.advanceTimersByTime(60_000);
    expect(sockets.length).toBe(2);
    expect(t.state).toBe("closed");
  });
});

describe("Client", () => {
  it("says hello after every connect and becomes ready", async () => {
    vi.useFakeTimers();
    const sockets: FakeSocket[] = [];
    const t = new WebSocketTransport({ url: "ws://x", random: () => 0, factory: () => { const s = new FakeSocket(); sockets.push(s); return s; } });
    const client = new Client(t, { clientId: "c_aaaaaaaaaaaaaaaaaaaa", name: "Ann" });
    expect(client.status).toBe("connecting");
    sockets[0]!.open();
    expect(sockets[0]!.sent[0]).toMatchObject({ method: "session.hello", params: { client_id: "c_aaaaaaaaaaaaaaaaaaaa", name: "Ann" } });
    sockets[0]!.reply({ jsonrpc: "2.0", id: sockets[0]!.sent[0]!.id, result: { user: { id: "u1", name: "Ann", color: "#000000", kind: "person" }, server: { version: "1" } } });
    await vi.advanceTimersByTimeAsync(0);
    expect(client.status).toBe("ready");
    sockets[0]!.close();
    expect(client.status).toBe("offline");
    await expect(client.request("workbook.list", {})).rejects.toBeInstanceOf(OfflineError);
    await vi.advanceTimersByTimeAsync(300);
    sockets[1]!.open();
    expect(sockets[1]!.sent[0]).toMatchObject({ method: "session.hello" });
    vi.useRealTimers();
  });
});
