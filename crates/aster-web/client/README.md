# aster-web client: the browser editor for Aster Office Web

The browser side of the first web version: a multi-user spreadsheet editor in React 19 and TypeScript (strict), built with Vite, with a hand-painted canvas grid. It talks to the server over JSON-RPC on a WebSocket, as written in `../api/protocol.md` (this directory never edits that file). The only runtime dependencies are `react` and `react-dom`; there is no UI kit, router or state library.

It was built against the protocol and the in-memory fake server in this directory, and then tried against the real server in an integration test. The sections below say what is real and what is not.

```sh
npm install
npm run dev        # Vite; /ws, /rpc, /api and /mcp go to http://127.0.0.1:8787
npm run build      # type-check, then build to dist/ with hashed file names
npm run typecheck
npm test           # vitest, run once
```

With `npm run dev`, open `http://localhost:5173/?fake=1` to use the fake server instead of a real one. Run the commands with `nice -n 15` if you share the machine with other builds.

## The developer page (`?fake=1`)

With `?fake=1` the page uses `src/net/fake.ts`: a whole server in memory that implements the method set of the protocol (join, cells, `op.apply` with `op_id` and idempotence, undo and redo, versions, history, tokens) and sends the notifications. `src/dev/fakeApp.ts` seeds it with a sales workbook (formats, a merge, frozen rows, a sheet that shows every border style, text running over, `####` and wrapped lines), a 100,000 x 200 generated workbook and an empty one, and starts two simulated co-editors: Mika, who moves and edits, and Claude, an AI user who writes rows. A small `dev` button cuts the connection for four seconds or makes them act at once. The data resets when the page reloads, and the workbook ids are new each time.

The fake is also what the store tests run against, so the protocol rules are tested without a network.

## What works

- **Pages.** `/` lists the workbooks (new, upload `.xlsx`, drag and drop on a desktop). `/w/{id}` is the editor. A tiny router on the History API; no library.
- **Grid.** One canvas on top of a native scroll area (a spacer and a sticky canvas), repainted on `requestAnimationFrame`, sharp on HiDPI. Up to 1,048,576 rows and 16,384 columns; the scroll area is capped at 10 million pixels and the scroll position is scaled. Cells are loaded in blocks of 64 x 32 as they come into view, and cells not loaded yet show as a faint placeholder. Frozen panes, merged cells, row and column resize, selection of cells, rows, columns and everything.
- **Cell painting.** Fill, text colour, bold, italic, underline, strike, font size, alignment, number formats the server answers. Borders on every side in all six styles (a merged block takes the borders of its top-left cell). Text runs over empty neighbours, to the right for left-aligned text and to the left for right-aligned text; a number or date that does not fit shows as `####`. A cell with `wrap` shows its lines; without `wrap` a line break shows as a space. The client never changes a row height.
- **Editing.** Typing starts an edit in a transparent textarea over the active cell, so input methods and composition work. Enter, Tab and the arrow keys as in other spreadsheets, including Enter after a run of Tabs going back to the column where the run began. Copy, cut and paste as tab-separated text with quoted fields, in both directions. Undo and redo.
- **Other people.** Their selections in their own colour. Their name tag shows for about three seconds after they move or edit, then fades to the border and a small corner mark, and shows again while the pointer is on their cell. Cells they change flash. Colours come from the room (`users` in `session.join` and `users.changed`, `presence.changed`, `op.applied.by`), never from `session.hello`. A saved version being previewed shows nobody's cursor.
- **Panels.** Versions (save, preview, download, restore), history (tap an entry to select its range, also on another sheet), AI access (create and revoke tokens, copy the `claude mcp add` command), people.
- **Protocol rules** (`src/store/session.ts`): edits show at once and are confirmed or rolled back; an edit that was sent while offline is kept and sent again with the same `op_id` after rejoining; a gap in `seq` starts a rejoin; `reload` re-reads the sheets; `workbook.reset` drops everything; a read answered older than the applied `seq` is read again, at most twice. The answer to `op.apply` and our own `op.applied` may arrive in either order.
- **Desktop and phone.** The desktop layout is used from 900 px wide. The phone layout is used under 700 px, or with a coarse pointer under 900 px; between 700 and 900 px it is the desktop layout with the side panel lying over the grid. The phone layout fills `100dvh`, respects the safe-area insets, keeps an edit bar above the keyboard by following `visualViewport`, has selection handles, a long-press action sheet and full-screen panels, and a slim read-only strip under the top bar showing the address and content of the active cell (tap it to edit).
- **Languages.** `zh-Hans` and `en`. Light and dark colours follow the system.

## Structure

- `src/protocol/`: the protocol types, written by hand, and a test that checks them against `examples.json`.
- `src/net/`: the WebSocket transport (reconnect with back-off, request timeout), `Client` (says `session.hello` again on every connect), the fake server, identity and upload.
- `src/store/`: the document store. `data.ts` caches cells sparsely in blocks; `session.ts` holds the protocol rules above; A1 names, clipboard text and selection statistics.
- `src/grid/`: geometry (prefix sums and binary search), keyboard navigation, the canvas painter, and `GridView` with the input proxy and the phone handles.
- `src/ui/`: top bar, toolbar, formula bar, sheet tabs, status bar, the four panels, home, toasts, confirmations.
- `src/i18n/`: the dictionaries.
- `src/dev/`: the seed data and simulated co-editors of the developer page.

## Adding a language

`src/i18n/en.ts` defines the keys. Copy it to a new file (for example `ja.ts`), type the object as `Dict`, translate the values and keep the `{placeholders}`. Then add one line to `LANGUAGES` in `src/i18n/index.ts`. A missing key is a compile error, and `src/i18n/i18n.test.ts` checks that keys and placeholders match and that every error code the server can answer has a sentence.

## What is not there yet

- No test on a real phone or with a real input method; the phone layout was looked at in a browser with a phone-sized window and with touch pointer events.
- Whole-row and whole-column formats and clears are limited to the used range, because one change may touch at most 50,000 cells.
- After a page reload the undo button is enabled even when there is nothing to undo; the server's answer corrects it.
- Text that runs over neighbours does not do so for centred text; the grid line under the run is still drawn.
- The style field `font` is ignored (the system font is used). Copy uses the text that was typed, so a pasted formula keeps its references.
- Row height is never changed by the client, so a wrapped cell that needs more lines than its row allows is cut off.
- The fake server never sends `cells.updated`, and its undo covers cell and size changes only.
