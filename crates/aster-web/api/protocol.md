# Aster Office Web: the protocol

This file is the contract between the server (`crates/aster-web`) and the
browser client (`crates/aster-web/client`). `examples.json` next to it holds
one example of every request, result and notification; the Rust tests and the
TypeScript tests both check their types against it. When the two files
disagree, fix both in one commit.

## 1. Carriers

Every call is JSON-RPC 2.0. No batches. Three carriers share one method set:

| Carrier | Where | Notes |
|---|---|---|
| WebSocket | `GET /ws` | One JSON-RPC message per text frame. The server also sends notifications (messages without `id`). This is what the browser uses. |
| HTTP | `POST /rpc` | One request per body, `Content-Type: application/json`. Same methods, no notifications. `session.*` methods answer `not_joined`. |
| MCP | `POST /mcp` | Streamable HTTP for AI clients, `Authorization: Bearer <token>`. See section 8. |

Files go over plain HTTP:

- `POST /api/workbooks` — body is the bytes of an .xlsx; header
  `X-Aster-Title` (percent-encoded UTF-8, optional). Answers
  `{"workbook": WorkbookSummary}`.
- `GET /api/workbooks/{id}/download` — the current state as .xlsx.
- `GET /api/workbooks/{id}/versions/{version}/download` — one version.

Everything else under `/` is the built client; unknown paths answer
`index.html` (the client routes `/` and `/w/{id}` itself).

### Who is calling

There are no accounts in this version. A person is a `client_id` (a random
string the browser makes once and keeps in `localStorage`, 16 to 64
characters of `[A-Za-z0-9_-]`) and a display name (1 to 40 characters after
trimming).

- WebSocket: the first call must be `session.hello`. Until then every other
  method answers `unauthorized`.
- HTTP `/rpc`: headers `X-Aster-Client` and `X-Aster-Name` (percent-encoded
  UTF-8). Without them the caller is the person `http` named `HTTP`.
  With `Authorization: Bearer <token>` the caller is that AI token, limited
  to the token's workbook and scope.

### Browsers from other sites

The server has no sign-in, so it must not answer pages of other sites.
`/ws`, `/rpc`, `/mcp` and `/api/*` refuse a request whose `Origin` header is
present and is not the server's own origin (or one given with
`--allow-origin`, which the Vite dev server needs). `/rpc` and `/mcp` also
refuse any `Content-Type` other than `application/json`.

A page of another site can also reach a local server under a name of its
own that it points at this machine. So every request's `Host` header must
name the server: when it listens on a loopback address, `localhost`,
`127.0.0.1` or `[::1]` with its port; otherwise the address it listens on.
More names are given with `--allow-host`. Anything else is answered 403.

The file routes and these refusals are not JSON-RPC. Their errors are an
HTTP status (400, 401, 403, 404, 413) with the body
`{"error": {"code", "message", "data"}}`, the same `error` object a JSON-RPC
answer would carry. JSON-RPC answers on `/rpc` are always HTTP 200.

## 2. Shared shapes

Rows and columns are zero-based integers. A range is inclusive at both ends.

```ts
type Range = { r0: number; c0: number; r1: number; c1: number };

type User = {
  id: string;            // stable for a client_id or a token; not the client_id itself
  name: string;
  color: string;         // "#rrggbb", chosen by the server from a fixed palette;
                         // see "Colours" below
  kind: "person" | "ai";
};

type WorkbookSummary = {
  id: string;
  title: string;
  seq: number;           // the number of the last change
  updated_at: number;    // milliseconds since 1970 UTC
};

type SheetMeta = {
  id: number;            // stable inside a workbook, never reused; not the position
  name: string;
  rows: number;          // 1 + last used row, 0 for an empty sheet
  cols: number;          // 1 + last used column
  default_row_height: number;   // CSS pixels
  default_col_width: number;
  row_heights: [number, number][];  // [index, pixels], only those that differ
  col_widths: [number, number][];
  frozen_rows: number;
  frozen_cols: number;
  merges: Range[];
};

type WorkbookInfo = {
  id: string;
  title: string;
  seq: number;
  sheets: SheetMeta[];   // in tab order; hidden sheets are left out
};

type Style = {           // every field optional; absent means the default
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  color?: string;        // text, "#rrggbb"
  fill?: string;         // background, "#rrggbb"
  align?: "left" | "center" | "right";
  valign?: "top" | "middle" | "bottom";
  wrap?: boolean;
  font?: string;
  font_size?: number;    // points
  number_format?: string; // Excel format code, e.g. "0.00%"
  border?: {             // each side optional
    top?: Border; right?: Border; bottom?: Border; left?: Border;
  };
};
type Border = { style: "thin" | "medium" | "thick" | "dashed" | "dotted" | "double"; color: string };

type CellView = {
  r: number;
  c: number;
  t?: string;            // what the cell shows; absent for a blank cell
  k?: "text" | "number" | "bool" | "error" | "date";  // absent means text
  i?: string;            // what the edit box starts with, when it differs from t
                         // (a formula "=A1+1", the full precision of a number)
  s?: number;            // style id; absent means the default style
  tc?: string;           // text colour the number format asks for ("[Red]")
};

type Presence = {
  user: User;
  sheet: number | null;        // sheet id, null before the first report
  selection: Range | null;
  active: { r: number; c: number } | null;
  editing: boolean;
};
```

Colours: `session.hello` answers the colour a person usually gets. Inside a
workbook the room gives everyone present a colour no one else present has,
for as long as the palette lasts, keeping the usual one when it is free. So
a client takes every colour, its own included, from `users` (in
`session.join` and `users.changed`), `presence.changed` and `op.applied`,
not from `session.hello`.

A `CellView` with only `r` and `c` is a blank cell with the default style: a
client that receives one removes what it had there.

Style ids are per workbook and are only ever added. A result or notification
that mentions a style id the receiver may not know yet carries it in a
`styles` object (`{ "7": Style }`); a client keeps every style it was sent
for as long as it stays in the workbook.

## 3. Errors

Standard JSON-RPC codes for malformed calls (`-32700`, `-32600`, `-32601`,
`-32602`, `-32603`). Application errors:

| Code | `data.code` | Meaning |
|---|---|---|
| -32001 | `not_found` | No such workbook, sheet, version or token. |
| -32002 | `not_joined` | The method needs `session.join` first, or a WebSocket. |
| -32003 | `forbidden` | The token's scope or workbook does not allow it. |
| -32004 | `conflict` | The change no longer fits: its cell was deleted, or an undo would overwrite someone else's later change. |
| -32005 | `invalid_op` | The change itself is wrong. `data.reason` says why: `bad_sheet_name`, `name_taken`, `last_sheet`, `out_of_range`, `too_many_cells`, `formula_reaches_outside`, `bad_formula` (it cannot be read, or it refers to its own cell), `structure_blocked` (rows or columns cannot move here, for example through a merged area), `sheet_held` (the sheet cannot be deleted or renamed now), `nothing_to_undo`, `nothing_to_redo`, `bad_style`, `bad_name`. |
| -32006 | `too_large` | A file or message over the limit. |
| -32007 | `unauthorized` | No `session.hello` yet, or a bad or revoked token. |
| -32008 | `bad_file` | The upload is not an .xlsx this server can read. |

`error.message` is English and for logs. A client shows its own text chosen
by `data.code` and `data.reason`.

Limits: a `/rpc` or WebSocket message is at most 4 MiB; an upload at most
32 MiB; one change touches at most 50,000 cells; `sheet.cells` answers at
most 20,000 cells per call (the range is cut to what fits and `range` in the
result says what was answered).

## 4. Methods

`workbook` is always a workbook id, `sheet` a sheet id.

### Session (WebSocket only)

| Method | Params | Result |
|---|---|---|
| `session.hello` | `{client_id, name}` | `{user: User, server: {version: string}}` |
| `session.join` | `{workbook}` | `{info: WorkbookInfo, users: Presence[]}` |
| `session.leave` | `{}` | `{}` |
| `session.presence` | `{sheet, selection, active, editing}` | `{}` |

- `session.hello` may be called again to change the name; everyone in the
  same workbook gets `users.changed`.
- A connection is in at most one workbook. `session.join` while in another
  leaves that one first. Joining again (after a reconnect) is how a client
  catches up: it joins, then reads the cells it shows again.
- A connection that closes leaves.

### Workbooks

| Method | Params | Result |
|---|---|---|
| `workbook.list` | `{}` | `{workbooks: WorkbookSummary[]}` newest change first |
| `workbook.create` | `{title?}` | `{workbook: WorkbookSummary}` one empty sheet |
| `workbook.rename` | `{workbook, title}` | `{}` and `workbook.renamed` to everyone in it |
| `workbook.info` | `{workbook, version?}` | `{info: WorkbookInfo}` |

With `version` (a version id), `workbook.info` and `sheet.cells` answer from
that saved version instead of the current state: this is the read-only
preview.

### Cells

| Method | Params | Result |
|---|---|---|
| `sheet.cells` | `{workbook, sheet, range, version?}` | `{seq, range, cells: CellView[], styles: {[id]: Style}}` |

Only cells that have content or a style of their own are listed. `styles`
holds every style id the listed cells use.

### Changes

| Method | Params | Result |
|---|---|---|
| `op.apply` | `{workbook, op_id, base_seq, op: Op}` | `{seq}` |
| `op.undo` | `{workbook, op_id}` | `{seq}` |
| `op.redo` | `{workbook, op_id}` | `{seq}` |

- `op_id` is made by the caller (16 to 64 characters of `[A-Za-z0-9_-]`),
  unique per change. Sending the same `op_id` again answers the first result
  and changes nothing: a client that lost its connection sends its unanswered
  changes again after joining.
- `base_seq` is the workbook `seq` the caller had seen when the person made
  the change. If rows or columns of that sheet were inserted or deleted after
  `base_seq`, the server moves the change's cells and ranges with them; if
  the place it pointed at was deleted the answer is `conflict`.
- Two people writing the same cell: the later one in the server's order wins.
- Every accepted change gets the next `seq`, is stored, and is then sent to
  everyone in the workbook, the caller included, as `op.applied`. The caller
  recognises its own by `op_id`. The `op` in `op.applied` is the change as it
  was applied: already moved, when `base_seq` was old. The answer to
  `op.apply` and the caller's own `op.applied` may arrive in either order.
- `op.undo` undoes the caller's own latest change that is not undone yet;
  `op.redo` puts back the caller's latest undone change. Each is a change of
  its own with a new `seq`. Undo answers `conflict` when someone else has
  since changed a cell it would put back, or changed the structure of the
  sheet; that change then leaves the caller's undo list. Undoing an insert or
  delete of rows or columns, or a change to the sheets, answers `conflict`
  when anything at all has changed since. The undo lists are kept while the
  workbook is open on the server, not for ever.

```ts
type Op =
  | { type: "set_cells"; sheet: number; cells: { r: number; c: number; input: string }[] }
  | { type: "clear"; sheet: number; range: Range; what: "contents" | "formats" | "all" }
  | { type: "format"; sheet: number; range: Range; style: StylePatch }
  | { type: "resize"; sheet: number; axis: "row" | "col"; index: number; count: number; size: number }
  | { type: "insert"; sheet: number; axis: "row" | "col"; index: number; count: number }
  | { type: "delete"; sheet: number; axis: "row" | "col"; index: number; count: number }
  | { type: "add_sheet"; name?: string }
  | { type: "rename_sheet"; sheet: number; name: string }
  | { type: "delete_sheet"; sheet: number };

// Fields present are set; a field given as null goes back to the default.
type StylePatch = {
  bold?: boolean | null; italic?: boolean | null; underline?: boolean | null;
  strike?: boolean | null; color?: string | null; fill?: string | null;
  align?: "left" | "center" | "right" | null;
  valign?: "top" | "middle" | "bottom" | null;
  wrap?: boolean | null; font_size?: number | null; number_format?: string | null;
};
```

- `set_cells.input` is what a person would type: `"12.5"`, `"2026-12-12"`,
  `"=SUM(A1:A9)"`, `"hello"`. The server reads it the way the desktop
  application reads typed text. `""` empties the cell and keeps its format.
  A paste is one `set_cells` with many cells.
- `resize.size` is CSS pixels for each of `count` rows or columns from
  `index`.

### Versions and history

| Method | Params | Result |
|---|---|---|
| `version.list` | `{workbook}` | `{versions: Version[]}` newest first |
| `version.create` | `{workbook, name}` | `{version: Version}` |
| `version.restore` | `{workbook, version}` | `{seq}` |
| `history.list` | `{workbook, before_seq?, limit?}` | `{entries: HistoryEntry[], more: boolean}` newest first |

```ts
type Version = {
  id: string;
  seq: number;                  // the change it was taken after
  name: string;                 // "" for automatic ones
  kind: "named" | "auto" | "before_restore";
  created_at: number;
  by: { name: string; kind: "person" | "ai" } | null;   // null for automatic ones
  size: number;                 // bytes of the .xlsx
};

type HistoryEntry = {
  seq: number;
  at: number;
  by: { id: string; name: string; color: string; kind: "person" | "ai" };
  type: Op["type"] | "undo" | "redo" | "restore";
  sheet_name: string | null;
  range: string | null;         // "B2:D9", "3:5", "C:C" as the sheet was then
  cells: number;                // how many cells it touched, 0 when that makes no sense
  detail: string | null;        // a sheet's new name, a version's name
};
```

- A version is a full .xlsx of the state at that moment. `named` ones are
  made by `version.create`; `auto` ones by the server (after every 200
  changes and when the last person leaves a changed workbook);
  `before_restore` ones just before a restore.
- `version.restore` first saves the current state as a `before_restore`
  version, then makes the workbook equal to the chosen one. It is a change
  with its own `seq`, appears in the history, and deletes nothing: the
  history and all versions stay. Everyone in the workbook gets
  `workbook.reset`.
- `history.list` answers at most `limit` entries (default 50, at most 200)
  with `seq` below `before_seq`.

### AI access tokens

| Method | Params | Result |
|---|---|---|
| `token.list` | `{workbook}` | `{tokens: TokenInfo[]}` newest first |
| `token.create` | `{workbook, name, scope}` | `{token: TokenInfo, secret: string}` |
| `token.revoke` | `{workbook, token}` | `{}` |

```ts
type TokenInfo = {
  id: string;
  name: string;                 // 1 to 40 characters; shown as who made a change
  scope: "read" | "edit";
  created_at: number;
  last_used_at: number | null;
  calls: number;
  revoked: boolean;
};
```

`secret` is `ast_` followed by 43 characters of base64url. It is answered
this one time; the server keeps only its SHA-256. A caller that is itself a
token gets `forbidden` from all three methods.

## 5. Notifications (WebSocket, server to client)

Sent to every connection that has joined the workbook.

| Method | Params |
|---|---|
| `op.applied` | `{workbook, seq, op_id, by: User, op: AppliedOp, patch: Patch}` |
| `cells.updated` | `{workbook, seq, patch: Patch}` |
| `presence.changed` | `{workbook, presence: Presence}` |
| `users.changed` | `{workbook, users: Presence[]}` |
| `workbook.renamed` | `{workbook, title}` |
| `workbook.reset` | `{workbook, seq, by: User, info: WorkbookInfo}` |
| `versions.changed` | `{workbook}` |

```ts
type AppliedOp = Op | { type: "undo"; target_seq: number } | { type: "redo"; target_seq: number };

type Patch = {
  cells: { sheet: number; cells: CellView[] }[];   // the cells as they are now
  styles: { [id: string]: Style };                  // styles those cells use
  sheets?: SheetMeta[];        // present when any sheet's meta changed: the full list
  reload?: number[];           // sheet ids whose cells must be read again
};
```

- `op.applied` arrives in `seq` order with no gaps. A client that sees a gap
  joins again.
- `patch.cells` lists every cell whose content, display or style the change
  altered, already moved and recalculated as far as the server knows at that
  moment. When more than 5,000 cells changed, or rows or columns moved, the
  sheet id is in `reload` instead and the client reads its visible range
  again.
- Formulas are recalculated off the room's thread. Their new results come in
  `cells.updated`, whose `seq` is the change they belong to. A client applies
  its `patch` exactly like the one in `op.applied`.
- `presence.changed` is not sent back to the connection that reported it.
- `workbook.reset`: the client drops every cell and style it holds and reads
  again.

## 6. What a client does (normative for the React client)

1. Open the WebSocket, `session.hello`, `session.join`, then `sheet.cells`
   for the visible range plus a margin.
2. On a local edit: show it at once as pending, send `op.apply` with a new
   `op_id` and the last `seq` it has applied as `base_seq`.
3. On `op.applied`: apply the patch; if `op_id` is one of its own, drop the
   pending mark.
4. On an error answer to `op.apply`: drop the pending edit, show why.
5. On a lost connection: show it, reconnect with a growing delay, then
   `session.hello`, `session.join`, send unanswered changes again with their
   old `op_id`, read the visible range again.

## 7. Storage (normative for the server)

PostgreSQL. A change is written to the `ops` table before `op.apply`
answers. The current state of a workbook is its latest stored .xlsx (a
version, or the upload it started from) plus every later change applied in
`seq` order; loading a workbook this way must give exactly the state the
room had, cell for cell, and a test proves it.

## 8. MCP

`POST /mcp` speaks MCP over Streamable HTTP with plain JSON answers (no SSE
stream): `initialize`, `notifications/initialized`, `ping`, `tools/list`,
`tools/call`. `GET /mcp` answers 405. Every request needs
`Authorization: Bearer <token>`; without a valid one the answer is HTTP 401.
A token belongs to one workbook, so tools take no workbook argument.

| Tool | Scope | Arguments |
|---|---|---|
| `workbook_info` | read | none |
| `read_sheet` | read | `sheet` (name), `range?` ("A1:F40"; default: the used range, at most 2,000 cells) |
| `write_cells` | edit | `sheet`, `start` ("B2"), `rows` (array of arrays of strings, numbers, booleans or null) |
| `format_cells` | edit | `sheet`, `range`, and any of `bold`, `italic`, `underline`, `color`, `fill`, `align`, `number_format` |
| `add_sheet` | edit | `name` |
| `list_versions` | read | none |
| `save_version` | edit | `name` |

- Cells are addressed in A1 notation and sheets by name, as in the desktop
  application's tools.
- A change made through MCP goes through the same path as `op.apply`: it gets
  a `seq`, is stored, is sent to everyone as `op.applied` with
  `by.kind = "ai"` and the token's name, and its author can be seen in the
  history. A person can restore an earlier version to take it back.
- A formula that could reach outside the workbook once the file is opened in
  Excel (`WEBSERVICE`, `DDE`, external links and the like) is refused with
  `formula_reaches_outside`, as on the desktop.
- Every call counts on the token (`calls`, `last_used_at`).
