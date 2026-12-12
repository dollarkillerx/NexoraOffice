// The developer page (`?fake=1`): the whole client against an in-memory
// server, with two simulated co-editors so presence, flashes and AI changes
// can be seen without a real server. Not part of the product.

import { Client } from "../net/client";
import { FakeServer, type FakeTransport } from "../net/fake";
import type { Style, User } from "../protocol";

export function createFakeServer(): { server: FakeServer; transport: FakeTransport } {
  const server = new FakeServer({ latencyMs: 25 });
  seedSales(server);
  seedBig(server);
  server.createWorkbook("Empty spreadsheet");
  const transport = server.connect();
  transport.autoReconnectMs = 1500;
  return { server, transport };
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

function seedSales(server: FakeServer): void {
  const wb = server.createWorkbook("销售统计 Sales");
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
}

/** A sheet that shows what the painter can draw: every border style, text that runs over, ####, wrapped lines. */
function seedShowcase(server: FakeServer, wb: ReturnType<FakeServer["createWorkbook"]>, author: User): void {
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

function seedBig(server: FakeServer): void {
  const wb = server.createWorkbook("Big sheet · 100,000 × 200");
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

export type Simulation = { stop(): void; mikeEdits(): void; claudeWrites(): void };

/** Two co-editors on the sales workbook: Mika (a person) and Claude (an AI token). */
export function startSimulation(server: FakeServer): Simulation {
  const wb = [...server.workbooks.values()].find((w) => w.title.startsWith("销售统计"));
  if (!wb) return { stop() {}, mikeEdits() {}, claudeWrites() {} };
  const sheetId = wb.sheets[0]!.id;
  const transport = server.connect();
  transport.autoReconnectMs = 1000;
  const mika = new Client(transport, { clientId: "c_mika_simulated_user01", name: "Mika" });
  let joined = false;
  const join = () => {
    joined = false;
    mika.request("session.join", { workbook: wb.id }).then(() => (joined = true), () => {});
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
      workbook: wb.id, op_id: `op_mika_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`,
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
    },
    mikeEdits,
    claudeWrites,
  };
}
