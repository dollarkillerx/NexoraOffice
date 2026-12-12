// Controls of the developer page: cut the connection, make the simulated
// co-editors act now. Shown only with ?fake=1.

import { useState } from "react";
import type { FakeControls } from "../ui/ctx";
import type { Simulation } from "./fakeApp";

export function DevBar({ fake, sim }: { fake: FakeControls; sim: Simulation }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="dev-bar">
      <button type="button" className="dev-toggle" onClick={() => setOpen(!open)} aria-expanded={open}>dev</button>
      {open && (
        <div className="dev-menu">
          <button type="button" onClick={() => { fake.transport.autoReconnectMs = 4000; fake.transport.drop(); }}>Cut connection 4 s</button>
          <button type="button" onClick={() => sim.mikeEdits()}>Mika edits a cell</button>
          <button type="button" onClick={() => sim.claudeWrites()}>Claude (AI) writes</button>
        </div>
      )}
    </div>
  );
}
