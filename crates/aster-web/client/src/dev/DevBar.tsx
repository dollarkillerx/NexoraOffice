// Controls of the developer page: cut the connection, make the simulated
// co-editors act now, and the way into the other states (`&as=`) and the two
// share links. Shown only with ?fake=1.

import { useState } from "react";
import type { FakeTransport } from "../net/fake";
import { FAKE_PEOPLE, FAKE_STARTS, type FakeWorld } from "./fakeApp";

export function DevBar({ world, transport }: { world: FakeWorld; transport: FakeTransport | null }) {
  const [open, setOpen] = useState(false);
  const go = (as: string) => {
    window.location.href = `/?fake=1&as=${as}`;
  };
  return (
    <div className="dev-bar">
      <button type="button" className="dev-toggle" onClick={() => setOpen(!open)} aria-expanded={open}>dev</button>
      {open && (
        <div className="dev-menu">
          <button type="button" disabled={!transport} onClick={() => { if (transport) { transport.autoReconnectMs = 4000; transport.drop(); } }}>Cut connection 4 s</button>
          <button type="button" onClick={() => world.sim.mikeEdits()}>Mika edits a cell</button>
          <button type="button" onClick={() => world.sim.claudeWrites()}>Claude (AI) writes</button>
          <button type="button" onClick={() => world.sim.mikaTypes()}>Mika types in the notes</button>
          <button type="button" onClick={() => world.sim.claudeInserts()}>Claude adds a section to the notes</button>
          <hr />
          <span>Start as (reloads the page):</span>
          {FAKE_STARTS.map((s) => <button key={s} type="button" onClick={() => go(s)}>{s}{s === world.start ? " (now)" : ""}</button>)}
          <hr />
          <span>Links to the sales doc:</span>
          <a href={`/s/${world.links.guests}?fake=1&as=signedout`}>takes guests (as signed out)</a>
          <a href={`/s/${world.links.accountsOnly}?fake=1&as=signedout`}>accounts only (as signed out)</a>
          <a href={`/s/does-not-exist?fake=1&as=signedout`}>no such link</a>
          <hr />
          <span>Sign in (the passwords change on every reload):</span>
          {(Object.keys(FAKE_PEOPLE) as (keyof typeof FAKE_PEOPLE)[]).map((k) => (
            <span key={k}>{FAKE_PEOPLE[k].username} / {world.passwords[k]}{k === "admin" ? " (administrator)" : k === "newcomer" ? " (must change it)" : k === "sleeper" ? " (disabled)" : ""}</span>
          ))}
          <span>Setup code: {world.setupCode}</span>
        </div>
      )}
    </div>
  );
}
