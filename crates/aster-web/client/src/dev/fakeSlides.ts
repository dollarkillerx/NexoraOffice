// The demo presentation of the developer page and the second person who works
// in it. Not part of the product: it speaks the contract's shapes so the
// editor can be tried without a server.

import { Client } from "../net/client";
import type { FakeServer } from "../net/fake";
import { SLIDE_SIZE } from "../net/fakeSlides";
import type { Account, ShapeView, SlideView, TextBody } from "../protocol";
import { NEW_FILL, NEW_LINE, outline } from "../slides/outlines";
import { plainBody } from "../slides/text";

export const SLIDES_TITLE = "产品发布 Product launch";

const bullets = (lines: [string, number][], size = 28): TextBody => {
  const body = plainBody(lines.map((l) => l[0]).join("\n"), { size, color: "#262626" });
  body.paras = body.paras.map((p, i) => {
    const level = lines[i]![1];
    return { ...p, list: "bullet", mark: level ? "–" : "•", level, margin: 27 * (level + 1), indent: -27 };
  });
  return body;
};

const textShape = (id: number, x: number, y: number, w: number, h: number, body: TextBody, extra: Partial<ShapeView> = {}): ShapeView =>
  ({ id, kind: "shape", x, y, w, h, text: body, ...extra });

const solid = (color: string) => ({ type: "solid" as const, color });

const shape = (id: number, kind: "rect" | "round_rect" | "ellipse" | "triangle" | "right_arrow", x: number, y: number, w: number, h: number, extra: Partial<ShapeView> = {}, text = ""): ShapeView => ({
  id, kind: "shape", x, y, w, h, paths: outline(kind, w, h)!, fill: solid(NEW_FILL), line: { color: NEW_LINE, width: 1.33 },
  text: plainBody(text, { color: "#ffffff", size: 22 }, { anchor: "middle" }, { align: "center" }), ...extra,
});

export function demoSlides(): SlideView[] {
  const { width: W } = SLIDE_SIZE;
  const footer: ShapeView = textShape(0, 40, 676, 400, 32, plainBody("Aster Office · demo", { size: 12, color: "#8a8a86" }), { placeholder: "footer" });
  const base = { notes: "", background: null, inherited: [footer] };

  const title = plainBody("产品发布 Product launch", { size: 54, color: "#1f2a44", b: true } as never, { anchor: "bottom" }, { align: "center" });
  const sub = plainBody("Q4 路线图 · Roadmap\nAster Office", { size: 26, color: "#5a5a58" }, { anchor: "top" }, { align: "center" });
  const s1: SlideView = {
    ...base, id: 256, layout: 1, notes: "Welcome everyone.\n大家好，欢迎。", background: { type: "gradient", angle: 90, stops: [{ at: 0, color: "#eef2fb" }, { at: 1, color: "#d9e2f7" }] },
    shapes: [
      textShape(2, 120, 190, W - 240, 190, title, { placeholder: "title" }),
      textShape(3, 200, 400, W - 400, 140, sub, { placeholder: "body" }),
    ],
  };

  const s2: SlideView = {
    ...base, id: 257, layout: 2, notes: "Three points; keep it short.",
    shapes: [
      textShape(2, 88, 40, 1104, 110, plainBody("重点 Highlights", { size: 40, color: "#1f2a44", b: true } as never, { anchor: "middle" }), { placeholder: "title" }),
      textShape(3, 88, 180, 1104, 440, bullets([
        ["本地优先的办公套件 Local-first office suite", 0],
        ["表格、文档、演示 Sheets, documents, slides", 0],
        ["实时协作 Real-time collaboration 😀", 0],
        ["AI 与 MCP 内置 Built-in AI and MCP", 0],
        ["开放源代码 AGPL-3.0", 1],
      ]), { placeholder: "body" }),
    ],
  };

  const grad = shape(2, "round_rect", 90, 120, 360, 220, {
    fill: { type: "gradient", angle: 45, stops: [{ at: 0, color: "#7c5ce0" }, { at: 1, color: "#1f9d8b" }] },
    line: { color: "#4b3aa0", width: 2, dash: "dash" },
  }, "渐变 Gradient");
  const arrowLine: ShapeView = {
    id: 3, kind: "line", x: 470, y: 220, w: 220, h: 0, paths: outline("line", 220, 0)!, line: { color: "#c2410c", width: 4, head: "oval", tail: "triangle" },
  };
  const ell = shape(4, "ellipse", 710, 130, 240, 200, { fill: solid("#ed7d31"), line: { color: "#9c4a12", width: 1.33 } }, "Ellipse");
  const tri = shape(5, "triangle", 1000, 140, 180, 170, { rot: 15, fill: solid("#70ad47"), line: { color: "#3f6b22", width: 1.33 } });
  const arr = shape(6, "right_arrow", 90, 420, 300, 140, { fill: solid("#5b9bd5"), line: { color: "#2d6a9f", width: 1.33 } }, "Next →");
  const groupA = shape(7, "rect", 560, 420, 200, 120, { group: 1, fill: solid("#ffc000"), line: { color: "#9a7500", width: 1.33 } }, "A");
  const groupB = shape(8, "rect", 700, 480, 200, 120, { group: 1, fill: solid("#c00000"), line: { color: "#7a0000", width: 1.33 } }, "B");
  const note = textShape(9, 940, 430, 280, 170, plainBody("Click to select. Drag to move. Handles resize; the round one turns. Double click to type.", { size: 18, color: "#5a5a58" }));
  const s3: SlideView = { ...base, id: 258, layout: 4, notes: "", shapes: [grad, arrowLine, ell, tri, arr, groupA, groupB, note] };

  const cellText = (t: string, b = false, color = "#262626"): TextBody => plainBody(t, { size: 20, color, ...(b ? { b: true } : {}) } as never, { insets: [8, 6, 8, 6] } as never);
  const head = ["季度 Quarter", "收入 Revenue", "增长 Growth"];
  const rows = [["Q1", "120", "+8%"], ["Q2", "138", "+15%"], ["Q3", "151", "+9%"]];
  const table: ShapeView = {
    id: 2, kind: "table", x: 70, y: 110, w: 600, h: 280,
    table: {
      cols: [220, 190, 190],
      rows: [
        { height: 60, cells: head.map((h) => ({ fill: solid("#4472c4"), text: cellText(h, true, "#ffffff"), borders: undefined })) },
        ...rows.map((r, i) => ({ height: 60, cells: r.map((c) => ({ fill: solid(i % 2 ? "#e9edf7" : "#f6f8fc"), text: cellText(c) })) })),
        // A merged cell (two columns wide, text centred in the middle) and a covered one: Tab skips the covered, a click on it types in the merged.
        { height: 40, cells: [{ span: 2, fill: solid("#d9e1f2"), text: plainBody("合计 Total (merged)", { size: 20, color: "#262626", b: true } as never, { insets: [8, 6, 8, 6], anchor: "middle" } as never) }, { covered: true as const, text: cellText("") }, { fill: solid("#d9e1f2"), text: cellText("+11%") }] },
      ],
    },
  };
  const picture: ShapeView = { id: 3, kind: "picture", x: 720, y: 110, w: 480, h: 280, picture: { media: "demo-picture", crop: [0.05, 0.05, 0.05, 0.05] } };
  const chart: ShapeView = { id: 4, kind: "chart", x: 70, y: 400, w: 600, h: 250, label: "Column chart" };
  const cap = textShape(5, 720, 410, 480, 80, plainBody("图片由代码绘制 A picture drawn in code", { size: 18, color: "#5a5a58" }));
  const s4: SlideView = { ...base, id: 259, layout: 4, notes: "Numbers are made up.", shapes: [table, picture, chart, cap] };

  const s5: SlideView = {
    ...base, id: 260, layout: 3, hidden: true, notes: "Backup only.",
    shapes: [textShape(2, 88, 40, 1104, 110, plainBody("备用页 Backup slide (hidden)", { size: 40, color: "#1f2a44" }, { anchor: "middle" }), { placeholder: "title" })],
  };
  return [s1, s2, s3, s4, s5];
}

/** Mika in the presentation: she looks at slide 3 and moves one of its shapes now and then, and types a few words in the note on slide 2. */
export function startSlidesSimulation(server: FakeServer, mikaAccount: Account) {
  const doc = [...server.docs.values()].find((d) => d.title === SLIDES_TITLE);
  if (!doc || !doc.slides) return { stop() {} };
  const model = doc.slides;
  const transport = server.connect(server.signedInBrowser(mikaAccount));
  transport.autoReconnectMs = 1000;
  const mika = new Client(transport);
  let joined = false;
  mika.onStatus((s) => s === "ready" && (joined = false, mika.request("session.join", { doc: doc.id }).then(() => (joined = true), () => {})));
  let step = 0;
  const opId = () => `op_mika_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;
  const tick = () => {
    if (!joined) return;
    step++;
    const slideId = 258;
    const slide = model.doc.slides.get(slideId);
    const ell = slide?.shapes.find((s) => s.id === 4);
    if (step % 3 === 1 && ell) {
      void mika.request("session.presence", { slide: slideId, shapes: [4], editing: null }).catch(() => {});
      const dx = step % 2 ? 40 : -40;
      void mika.request("op.apply", {
        doc: doc.id, op_id: opId(), base_seq: doc.seq,
        op: { type: "set_shapes", slide: slideId, shapes: [{ id: 4, x: Math.max(20, Math.min(1000, ell.x + dx)) }] },
      }).catch(() => {});
    } else if (step % 3 === 2) {
      void mika.request("session.presence", { slide: 257, shapes: [3], editing: 3 }).catch(() => {});
      const body = model.doc.slides.get(257)?.shapes.find((s) => s.id === 3)?.text;
      const last = body?.paras[body.paras.length - 1];
      if (body && last && last.spans.length) {
        const text = last.spans.map((x) => x.t).join("");
        const mark = " ✎";
        const clean = text.endsWith(mark) ? text.slice(0, -mark.length) : text + mark;
        void mika.request("op.apply", {
          doc: doc.id, op_id: opId(), base_seq: doc.seq,
          op: { type: "set_text", slide: 257, shape: 3, paras: body.paras.map((p, i) => ({ spans: [{ t: i === body.paras.length - 1 ? clean : p.spans.map((x) => x.t).join("") }] })) },
        }).catch(() => {});
      }
    } else {
      void mika.request("session.presence", { slide: 256, shapes: [], editing: null }).catch(() => {});
    }
  };
  const timer = setInterval(tick, 5500);
  return { stop() { clearInterval(timer); mika.close(); } };
}
