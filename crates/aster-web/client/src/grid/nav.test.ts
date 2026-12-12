import { describe, expect, it } from "vitest";
import { MAX_COLS, MAX_ROWS } from "../protocol";
import { MergeIndex } from "./geometry";
import { enterStep, jumpToEdge, stepCell, stepInSelection, tabStep } from "./nav";

const none = new MergeIndex([]);
const merged = new MergeIndex([{ r0: 2, c0: 1, r1: 3, c1: 2 }]);

describe("stepCell", () => {
  it("moves one cell and stops at the edges", () => {
    expect(stepCell({ r: 0, c: 0 }, -1, 0, none)).toEqual({ r: 0, c: 0 });
    expect(stepCell({ r: 5, c: 5 }, 1, 0, none)).toEqual({ r: 6, c: 5 });
    expect(stepCell({ r: MAX_ROWS - 1, c: MAX_COLS - 1 }, 1, 1, none)).toEqual({ r: MAX_ROWS - 1, c: MAX_COLS - 1 });
  });

  it("steps over merged blocks", () => {
    expect(stepCell({ r: 1, c: 1 }, 1, 0, merged)).toEqual({ r: 2, c: 1 });
    expect(stepCell({ r: 2, c: 1 }, 1, 0, merged)).toEqual({ r: 4, c: 1 });
    expect(stepCell({ r: 2, c: 1 }, 0, 1, merged)).toEqual({ r: 2, c: 3 });
    expect(stepCell({ r: 4, c: 2 }, -1, 0, merged)).toEqual({ r: 2, c: 1 });
  });
});

describe("jumpToEdge", () => {
  const filled = (set: string[]) => (r: number, c: number) => set.includes(`${r},${c}`);
  const col = filled(["0,0", "1,0", "2,0", "5,0", "6,0", "9,0"]);

  it("goes to the end of a run of filled cells", () => {
    expect(jumpToEdge({ r: 0, c: 0 }, "down", col, 9, 0)).toEqual({ r: 2, c: 0 });
    expect(jumpToEdge({ r: 5, c: 0 }, "down", col, 9, 0)).toEqual({ r: 6, c: 0 });
  });

  it("goes to the next filled cell from an empty one or the end of a run", () => {
    expect(jumpToEdge({ r: 2, c: 0 }, "down", col, 9, 0)).toEqual({ r: 5, c: 0 });
    expect(jumpToEdge({ r: 3, c: 0 }, "down", col, 9, 0)).toEqual({ r: 5, c: 0 });
    expect(jumpToEdge({ r: 7, c: 0 }, "up", col, 9, 0)).toEqual({ r: 6, c: 0 });
  });

  it("goes to the end of the used area with nothing ahead, then to the edge of the sheet", () => {
    expect(jumpToEdge({ r: 9, c: 0 }, "right", col, 9, 3)).toEqual({ r: 9, c: 3 });
    expect(jumpToEdge({ r: 9, c: 3 }, "right", col, 9, 3)).toEqual({ r: 9, c: MAX_COLS - 1 });
    expect(jumpToEdge({ r: 6, c: 0 }, "up", col, 9, 3)).toEqual({ r: 5, c: 0 });
    expect(jumpToEdge({ r: 0, c: 0 }, "up", col, 9, 3)).toEqual({ r: 0, c: 0 });
  });
});

describe("stepInSelection", () => {
  const range = { r0: 1, c0: 1, r1: 2, c1: 2 };

  it("does nothing for a single cell", () => {
    expect(stepInSelection({ r: 1, c: 1 }, { r0: 1, c0: 1, r1: 1, c1: 1 }, false, true)).toBeNull();
  });

  it("walks along rows with Tab and wraps", () => {
    expect(stepInSelection({ r: 1, c: 1 }, range, false, true)).toEqual({ r: 1, c: 2 });
    expect(stepInSelection({ r: 1, c: 2 }, range, false, true)).toEqual({ r: 2, c: 1 });
    expect(stepInSelection({ r: 2, c: 2 }, range, false, true)).toEqual({ r: 1, c: 1 });
    expect(stepInSelection({ r: 1, c: 1 }, range, true, true)).toEqual({ r: 2, c: 2 });
  });

  it("walks down columns with Enter and wraps", () => {
    expect(stepInSelection({ r: 1, c: 1 }, range, false, false)).toEqual({ r: 2, c: 1 });
    expect(stepInSelection({ r: 2, c: 1 }, range, false, false)).toEqual({ r: 1, c: 2 });
    expect(stepInSelection({ r: 2, c: 2 }, range, false, false)).toEqual({ r: 1, c: 1 });
  });
});

describe("Tab runs and Enter", () => {
  it("goes back to the column where the run of Tabs began", () => {
    // Typing "Item⇥Price⇥Qty⇥Total⏎" from A1.
    let at = { r: 0, c: 0 };
    let run: number | null = null;
    for (let i = 0; i < 3; i++) {
      const t = tabStep(at, run, false, none);
      at = t.cell;
      run = t.run;
    }
    expect(at).toEqual({ r: 0, c: 3 });
    expect(run).toBe(0);
    expect(enterStep(at, run, false, none)).toEqual({ r: 1, c: 0 });
    expect(enterStep(at, run, true, none)).toEqual({ r: 0, c: 0 });
    expect(enterStep({ r: 4, c: 3 }, 1, true, none)).toEqual({ r: 3, c: 1 });
  });

  it("moves plainly down or up when no run is going, and keeps the first column of a run", () => {
    expect(enterStep({ r: 2, c: 5 }, null, false, none)).toEqual({ r: 3, c: 5 });
    expect(enterStep({ r: 0, c: 5 }, null, true, none)).toEqual({ r: 0, c: 5 });
    const first = tabStep({ r: 0, c: 2 }, null, false, none);
    expect(first).toEqual({ cell: { r: 0, c: 3 }, run: 2 });
    expect(tabStep(first.cell, first.run, false, none).run).toBe(2);
    expect(tabStep({ r: 0, c: 0 }, null, true, none).cell).toEqual({ r: 0, c: 0 });
  });

  it("lands on the top-left of a merged block", () => {
    expect(enterStep({ r: 1, c: 5 }, 1, false, merged)).toEqual({ r: 2, c: 1 });
  });
});
