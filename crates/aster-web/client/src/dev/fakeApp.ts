// The developer page (`?fake=1`): the whole client against an in-memory
// server, with two simulated co-editors so presence, flashes and AI changes
// can be seen without a real server. `&as=` picks who the browser is when the
// page opens (see FAKE_STARTS). Not part of the product.

import { Client } from "../net/client";
import { FakeServer, type FakeBrowser } from "../net/fake";
import { generatePassword } from "../net/password";
import type { Account, Style, User } from "../protocol";

/** The states `?fake=1&as=…` can start in; the first is the default. */
export const FAKE_STARTS = ["admin", "setup", "signedout", "viewer", "guest", "mustchange"] as const;
export type FakeStart = (typeof FAKE_STARTS)[number];

export function parseFakeStart(search: string): FakeStart {
  const v = new URLSearchParams(search).get("as");
  return (FAKE_STARTS as readonly string[]).includes(v ?? "") ? (v as FakeStart) : "admin";
}

/**
 * The people of the developer page. Their passwords, and the setup code, are
 * made at random each time the page starts and shown in its dev menu, so
 * the source holds none.
 */
export const FAKE_PEOPLE = {
  admin: { username: "lin", displayName: "小林" },
  mika: { username: "mika", displayName: "Mika" },
  viewer: { username: "yang", displayName: "杨磊" },
  newcomer: { username: "ana", displayName: "Ana" },
  sleeper: { username: "jun", displayName: "Jun" },
} as const;

export type FakeWorld = {
  server: FakeServer;
  /** The cookie jar of the page itself. */
  browser: FakeBrowser;
  sim: Simulation;
  start: FakeStart;
  /** What to type to sign in as the people the dev menu names, and the code the setup page asks for. */
  passwords: Record<keyof typeof FAKE_PEOPLE, string>;
  setupCode: string;
  /** The sales doc's share links, for the dev menu: one takes guests, one is for accounts only. */
  links: { guests: string; accountsOnly: string };
};

export function createFakeWorld(start: FakeStart): FakeWorld {
  const setupCode = generatePassword(8);
  const passwords = Object.fromEntries(Object.keys(FAKE_PEOPLE).map((k) => [k, generatePassword()])) as FakeWorld["passwords"];
  const server = new FakeServer({ latencyMs: 25, setupCode });
  const auth = server.auth;
  let admin: Account | undefined;
  let mika: Account | undefined;
  let viewer: Account | undefined;
  let newcomer: Account | undefined;
  if (start !== "setup") {
    // With no account at all the first-run page is shown, and the first account takes over the docs.
    const p = FAKE_PEOPLE;
    admin = auth.add({ username: p.admin.username, displayName: p.admin.displayName, password: passwords.admin, admin: true });
    mika = auth.add({ username: p.mika.username, displayName: p.mika.displayName, password: passwords.mika });
    viewer = auth.add({ username: p.viewer.username, displayName: p.viewer.displayName, password: passwords.viewer });
    newcomer = auth.add({ username: p.newcomer.username, displayName: p.newcomer.displayName, password: passwords.newcomer, mustChange: true });
    const sleeper = auth.add({ username: p.sleeper.username, displayName: p.sleeper.displayName, password: passwords.sleeper });
    server.auth.accountUpdate(server.signedInBrowser(admin), { account: sleeper.id, disabled: true });
  }
  const owner = admin?.id ?? null;
  const sales = seedSales(server, owner);
  seedBig(server, owner);
  const project = seedNotes(server, owner);
  server.createDoc("Empty spreadsheet", owner);
  if (mika && admin && viewer) {
    sales.members.set(mika.id, { account: mika.id, username: mika.username, display_name: mika.display_name, role: "edit", via_link: null, added_at: Date.now() - 86_400_000 });
    sales.members.set(viewer.id, { account: viewer.id, username: viewer.username, display_name: viewer.display_name, role: "view", via_link: null, added_at: Date.now() - 3_600_000 });
    project.members.set(mika.id, { account: mika.id, username: mika.username, display_name: mika.display_name, role: "edit", via_link: null, added_at: Date.now() - 86_400_000 });
    const budget = server.createDoc("Mika's budget", mika.id);
    budget.members.set(admin.id, { account: admin.id, username: admin.username, display_name: admin.display_name, role: "edit", via_link: null, added_at: Date.now() - 7_200_000 });
    const notes = server.createDoc("Read-only notes", mika.id);
    notes.members.set(admin.id, { account: admin.id, username: admin.username, display_name: admin.display_name, role: "view", via_link: null, added_at: Date.now() - 7_200_000 });
  }
  sales.links.push(
    { id: "l_1", secret: "GuestsMayUseThisLink1", role: "view", guests: true, created_at: Date.now() - 86_400_000, opens: 3 },
    { id: "l_2", secret: "AccountsOnlyLinkSecret", role: "edit", guests: false, created_at: Date.now() - 3_600_000, opens: 0 },
  );
  sales.nextLink = 3;

  const browser = server.browser;
  if (start === "admin" && admin) auth.signIn(browser, admin.id);
  else if (start === "viewer" && viewer) auth.signIn(browser, viewer.id);
  else if (start === "mustchange" && newcomer) auth.signIn(browser, newcomer.id);
  else if (start === "guest") auth.signInGuest(browser, "Guest", ["l_1"]);

  const sim = startSimulation(server, mika);
  return { server, browser, sim, start, passwords, setupCode, links: { guests: "GuestsMayUseThisLink1", accountsOnly: "AccountsOnlyLinkSecret" } };
}

const HEADER = ["Name", "Region", "Q1", "Q2", "Q3", "Q4", "Total"];
const ROWS: [string, string, number, number, number, number][] = [
  ["杨磊", "East", 98.5, 102, 87.25, 120],
  ["Mika", "West", 76, 81.5, 90, 95.75],
  ["小林", "North", 130, 125, 142.5, 150],
  ["Ana", "South", 64.5, 70, 72, 68],
  ["Jun", "East", 110, 99, 105, 118.25],
  ["Lea", "West", 88, 91, 79, 85.5],
];

function seedSales(server: FakeServer, ownerId: string | null) {
  const wb = server.createDoc("销售统计 Sales", ownerId);
  const sheet = wb.sheets[0]!;
  const author = { id: "u_seed", name: "Aster", color: "#7c5ce0", kind: "person" as const };
  const sid = sheet.id;
  const set = (r: number, c: number, input: string) => server.applyAs(wb.id, author, { type: "set_cells", sheet: sid, cells: [{ r, c, input }] });
  set(0, 0, "销售统计 · Sales by person");
  HEADER.forEach((h, c) => set(2, c, h));
  ROWS.forEach((row, i) => {
    row.forEach((v, c) => set(3 + i, c, String(v)));
    set(3 + i, 6, `=SUM(C${4 + i}:F${4 + i})`);
  });
  set(10, 0, "Total");
  set(10, 6, "=SUM(G4:G9)");
  const fmt = (r0: number, c0: number, r1: number, c1: number, style: Record<string, unknown>) =>
    server.applyAs(wb.id, author, { type: "format", sheet: sid, range: { r0, c0, r1, c1 }, style: style as never });
  fmt(0, 0, 0, 0, { bold: true, font_size: 16 });
  fmt(2, 0, 2, 6, { bold: true, fill: "#ddd5f7", align: "center" });
  fmt(3, 2, 9, 6, { number_format: "#,##0.00" });
  fmt(10, 0, 10, 6, { bold: true });
  fmt(10, 6, 10, 6, { fill: "#fdf3c4" });
  server.applyAs(wb.id, author, { type: "resize", sheet: sid, axis: "col", index: 0, count: 1, size: 150 });
  server.applyAs(wb.id, author, { type: "resize", sheet: sid, axis: "row", index: 0, count: 1, size: 34 });
  sheet.merges.push({ r0: 0, c0: 0, r1: 0, c1: 3 });
  sheet.frozenRows = 3;
  server.applyAs(wb.id, author, { type: "add_sheet", name: "Notes 备注" });
  server.applyAs(wb.id, author, {
    type: "set_cells", sheet: wb.sheets[1]!.id,
    cells: [
      { r: 0, c: 0, input: "This is the developer page: an in-memory server with two simulated co-editors." },
      { r: 1, c: 0, input: "Mika moves around and edits; Claude (AI) writes a row now and then." },
    ],
  });
  seedShowcase(server, wb, author);
  // A named version to play with.
  server.saveNamedVersion(wb.id, "First draft", author);
  return wb;
}

/** A sheet that shows what the painter can draw: every border style, text that runs over, ####, wrapped lines. */
function seedShowcase(server: FakeServer, wb: ReturnType<FakeServer["createDoc"]>, author: User): void {
  const wbId = wb.id;
  server.applyAs(wbId, author, { type: "add_sheet", name: "Style 样式" });
  const sid = wb.sheets[wb.sheets.length - 1]!.id;
  const set = (r: number, c: number, input: string) => server.applyAs(wbId, author, { type: "set_cells", sheet: sid, cells: [{ r, c, input }] });
  const fmt = (r: number, c: number, style: Record<string, unknown>) =>
    server.applyAs(wbId, author, { type: "format", sheet: sid, range: { r0: r, c0: c, r1: r, c1: c }, style: style as never });
  const styles = ["thin", "medium", "thick", "dashed", "dotted", "double"] as const;
  set(0, 0, "Borders, each side");
  styles.forEach((style, i) => {
    set(2 + i * 2, 1, style);
    fmt(2 + i * 2, 1, { border: { top: { style, color: "#0b0b0b" }, right: { style, color: "#7c5ce0" }, bottom: { style, color: "#c2410c" }, left: { style, color: "#1f9d8b" } } });
  });
  set(0, 3, "Text runs over empty cells on its right, until a neighbour has content.");
  set(1, 3, "A long text that has to stop at the next filled cell");
  set(1, 6, "stop");
  set(2, 3, "Right-aligned text runs to the left");
  fmt(2, 3, { align: "right" });
  set(3, 5, "Right-aligned long text over empty cells to the left");
  fmt(3, 5, { align: "right" });
  set(5, 3, "1234567890123");
  set(5, 4, "0.123456789012345");
  set(6, 3, "TRUE");
  set(8, 3, "multi\nline");
  set(8, 4, "multi\nline");
  fmt(8, 4, { wrap: true });
  set(9, 3, "A long sentence that wraps inside a cell of a fixed height, 这是一段会在单元格里自动换行的中文。");
  fmt(9, 3, { wrap: true });
  server.applyAs(wbId, author, { type: "resize", sheet: sid, axis: "col", index: 3, count: 1, size: 90 });
  server.applyAs(wbId, author, { type: "resize", sheet: sid, axis: "col", index: 4, count: 1, size: 90 });
  server.applyAs(wbId, author, { type: "resize", sheet: sid, axis: "row", index: 8, count: 1, size: 44 });
  server.applyAs(wbId, author, { type: "resize", sheet: sid, axis: "row", index: 9, count: 1, size: 70 });
}

function seedNotes(server: FakeServer, ownerId: string | null) {
  return server.createDoc(NOTES_TITLE, ownerId, "markdown", NOTES_TEXT);
}

function seedBig(server: FakeServer, ownerId: string | null): void {
  const wb = server.createDoc("Big sheet · 100,000 × 200", ownerId);
  const sheet = wb.sheets[0]!;
  sheet.base = {
    rows: 100_000,
    cols: 200,
    input: (r, c) => {
      if (r === 0) return `Column ${c + 1}`;
      if (c === 0) return String(r);
      if ((r * 31 + c * 17) % 7 === 0) return `text ${r}-${c}`;
      return String(((r * 7919 + c * 104729) % 100_000) / 100);
    },
  };
  sheet.frozenRows = 1;
  sheet.frozenCols = 1;
}

/** The Markdown document of the demo: headings, a table, a task list, a code block, CJK text and emoji, and a line where the simulated collaborator types. */
export const NOTES_TITLE = "项目笔记 Notes";
export const NOTES_TEXT = `# 项目笔记 Project notes

这是一份 **Markdown** 文档：左边写源码，右边看预览。Write on the left, read on the right. 😀

## 进度 Progress

| 事项 | Owner | 状态 |
|:-----|:-----:|-----:|
| 表格 Sheets | Lin | 完成 ✅ |
| 文档 Docs | Mika | 进行中 |
| 幻灯片 Slides | — | 未开始 |

## 待办 To do

- [x] 写好第一版 first draft
- [ ] 请 Claude 帮忙检查 ask Claude to review
  - [ ] 术语表 glossary
- [ ] 发布 ship it 🚀

## 代码 Code

\`\`\`ts
const total = rows.reduce((sum, r) => sum + r.q1, 0);
\`\`\`

> 好记性不如烂笔头。A short pencil beats a long memory.

链接 Link: [Aster](https://example.org/aster) · 图片 Picture: ![logo](https://example.org/logo.png)

---

## Mika's notes

Mika: `;

/** The same simulated people in the Markdown document: Mika types on her own line, Claude adds a section now and then. */
function startNotesSimulation(server: FakeServer, mikaAccount: Account) {
  const doc = [...server.docs.values()].find((d) => d.title === NOTES_TITLE);
  if (!doc) return { stop() {}, mikaTypes() {}, claudeInserts() {} };
  const transport = server.connect(server.signedInBrowser(mikaAccount));
  transport.autoReconnectMs = 1000;
  const mika = new Client(transport);
  let joined = false;
  mika.onStatus((s) => s === "ready" && (joined = false, mika.request("session.join", { doc: doc.id }).then(() => (joined = true), () => {})));
  const WORDS = ["今天 ", "把 ", "表格 ", "和 ", "文档 ", "连起来 ", "了。 ", "Next: ", "slides ", "😀 "];
  let step = 0;
  /** Mika types the next word at the end of her line, and her caret goes with it. */
  const mikaTypes = () => {
    if (!joined) return;
    const marker = doc.text.indexOf("Mika: ");
    if (marker === -1) return;
    const nl = doc.text.indexOf("\n", marker);
    const at = nl === -1 ? doc.text.length : nl;
    const ins = WORDS[step++ % WORDS.length]!;
    mika.request("op.apply", {
      doc: doc.id, op_id: `op_mika_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`,
      base_seq: doc.seq, op: { type: "edit", edits: [{ at, del: 0, ins }] },
    }).then((r) => mika.request("session.presence", { cursor: { anchor: at + ins.length, head: at + ins.length, seq: r.seq } })).catch(() => {});
  };
  const claude = server.aiUser("Claude");
  let n = 0;
  /** Claude puts a short section in before Mika's notes. */
  const claudeInserts = () => {
    n++;
    const at = doc.text.indexOf("## Mika's notes");
    if (at === -1) return;
    server.applyAs(doc.id, claude, { type: "edit", edits: [{ at, del: 0, ins: `## 摘要 Summary ${n}\n\n- 表格已经能多人一起编辑 Sheets are multi-user.\n- 文档正在接上 Docs are next. ✨\n\n` }] });
  };
  const typing = setInterval(mikaTypes, 4000);
  const inserts = setInterval(claudeInserts, 40_000);
  return {
    stop() {
      clearInterval(typing);
      clearInterval(inserts);
      mika.close();
    },
    mikaTypes,
    claudeInserts,
  };
}

export type Simulation = { stop(): void; mikeEdits(): void; claudeWrites(): void; mikaTypes(): void; claudeInserts(): void };

/** Two co-editors on the sales doc: Mika (a person with an account) and Claude (an AI token). Nobody, when there is no Mika yet. */
export function startSimulation(server: FakeServer, mikaAccount: Account | undefined): Simulation {
  const wb = [...server.docs.values()].find((w) => w.title.startsWith("销售统计"));
  if (!wb || !mikaAccount) return { stop() {}, mikeEdits() {}, claudeWrites() {}, mikaTypes() {}, claudeInserts() {} };
  const notes = startNotesSimulation(server, mikaAccount);
  const sheetId = wb.sheets[0]!.id;
  const transport = server.connect(server.signedInBrowser(mikaAccount));
  transport.autoReconnectMs = 1000;
  const mika = new Client(transport);
  let joined = false;
  const join = () => {
    joined = false;
    mika.request("session.join", { doc: wb.id }).then(() => (joined = true), () => {});
  };
  mika.onStatus((s) => s === "ready" && join());
  let step = 0;
  const move = setInterval(() => {
    if (!joined) return;
    step++;
    const r = 3 + ((step * 5) % 7);
    const c = (step * 3) % 7;
    const editing = step % 4 === 0;
    mika.request("session.presence", {
      sheet: sheetId,
      selection: { r0: r, c0: c, r1: r, c1: c },
      active: { r, c },
      editing,
    }).catch(() => {});
  }, 6500);
  const claude = server.aiUser("Claude");
  let n = 0;
  const mikeEdits = () => {
    if (!joined) return;
    const r = 3 + Math.floor(Math.random() * 6);
    const c = 2 + Math.floor(Math.random() * 4);
    mika.request("op.apply", {
      doc: wb.id, op_id: `op_mika_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`,
      base_seq: wb.seq, op: { type: "set_cells", sheet: sheetId, cells: [{ r, c, input: String(Math.round(Math.random() * 20000) / 100) }] },
    }).catch(() => {});
  };
  const claudeWrites = () => {
    n++;
    server.applyAs(wb.id, claude, {
      type: "set_cells", sheet: sheetId,
      cells: [{ r: 12, c: 0, input: `Claude note ${n}` }, { r: 12, c: 2, input: String(100 + n) }],
    });
    const style: Style = { fill: "#d0efe9" };
    server.applyAs(wb.id, claude, { type: "format", sheet: sheetId, range: { r0: 12, c0: 0, r1: 12, c1: 2 }, style });
  };
  const edits = setInterval(mikeEdits, 9000);
  const writes = setInterval(claudeWrites, 27000);
  return {
    stop() {
      clearInterval(move);
      clearInterval(edits);
      clearInterval(writes);
      mika.close();
      notes.stop();
    },
    mikeEdits,
    claudeWrites,
    mikaTypes: notes.mikaTypes,
    claudeInserts: notes.claudeInserts,
  };
}
