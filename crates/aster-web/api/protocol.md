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
| HTTP | `POST /rpc` | One request per body, `Content-Type: application/json`. Same methods, no notifications. `session.*` methods answer `not_joined`. `auth.*` and `account.*` exist only here, because they set the cookie and carry passwords; on the WebSocket they answer `-32601`. |
| MCP | `POST /mcp` | Streamable HTTP for AI clients, `Authorization: Bearer <token>`. See section 8. |

Files go over plain HTTP:

- `POST /api/workbooks` — body is the bytes of an .xlsx; header
  `X-Aster-Title` (percent-encoded UTF-8, optional). Answers
  `{"workbook": WorkbookSummary}`.
- `GET /api/workbooks/{id}/download` — the current state as .xlsx.
- `GET /api/workbooks/{id}/versions/{version}/download` — one version.

The upload needs an account; the downloads need any role on the workbook
(section 4, "Sharing").

Everything else under `/` is the built client; unknown paths answer
`index.html` (the client routes `/`, `/w/{id}`, `/s/{secret}` and
`/accounts` itself).

### Who is calling

Every caller is one of three:

- **An account**: a person who signed in with a username and a password.
  Accounts are made by an administrator; nobody registers on their own.
- **A guest**: a person without an account who came in through a share link
  that takes guests, and gave a display name. A guest can open only the
  workbooks whose links they came through.
- **An AI token**: `Authorization: Bearer <token>` on `/rpc` or `/mcp`,
  limited to the token's workbook and scope (section 4, "AI access tokens").

Accounts and guests are known by a **session cookie**. `auth.setup`,
`auth.login` and `auth.guest` set it; the browser then sends it with every
request, the WebSocket upgrade included, so the client's code never holds
the secret.

- Name: `aster_session_<port>`, where `<port>` is the port of the server's
  own origin (so two servers on one machine do not overwrite each other's
  cookie). Value: 43 characters of base64url from 32 random bytes; the
  server keeps only its SHA-256.
- Attributes: `Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000`, and
  `Secure` when the server was started with an `https` `--public-url`.
- A session lasts 30 days from its last use. Signing out, changing or
  resetting a password, and disabling an account end sessions (see the
  methods); the server then closes their WebSockets too.

A call with no session and no token answers `unauthorized`, except
`auth.me`, `auth.setup`, `auth.login`, `auth.guest` and `share.peek`.

- WebSocket: the session is read from the cookie when the socket opens.
  The first call must be `session.hello`; until then every other method
  answers `unauthorized`, and so does `session.hello` itself on a socket
  that was opened without a valid session.
- HTTP `/rpc` and the file routes: the cookie, or
  `Authorization: Bearer <token>`.

### The first account

A new server has no accounts. While that is so, `auth.me` says it in
`setup`, and `auth.setup` makes the first account, which is an
administrator. When the server can be reached from other machines (it
listens on an address that is not loopback, or `--public-url` is given),
`auth.setup` also needs the **setup code** that the server prints when it
starts with no accounts; a loopback-only server does not ask for it.
Wrong codes are limited the way failed sign-ins are (`too_many_attempts`).
Workbooks that existed before the first account become that account's.

### Browsers from other sites

The cookie is `SameSite=Lax`, and on top of that the server does not answer
pages of other sites.
`/ws`, `/rpc`, `/mcp` and `/api/*` refuse a request whose `Origin` header is
present and is not the server's own origin (or one given with
`--allow-origin`, which the Vite dev server needs, or the `--public-url`).
`/rpc` and `/mcp` also refuse any `Content-Type` other than
`application/json`.

A page of another site can also reach a local server under a name of its
own that it points at this machine. So every request's `Host` header must
name the server: when it listens on a loopback address, `localhost`,
`127.0.0.1` or `[::1]` with its port; otherwise the address it listens on.
More names are given with `--allow-host`, and the host of `--public-url`
is always allowed. Anything else is answered 403.

The file routes and these refusals are not JSON-RPC. Their errors are an
HTTP status (400, 401, 403, 404, 413) with the body
`{"error": {"code", "message", "data"}}`, the same `error` object a JSON-RPC
answer would carry. JSON-RPC answers on `/rpc` are always HTTP 200.

## 2. Shared shapes

Rows and columns are zero-based integers. A range is inclusive at both ends.

```ts
type Range = { r0: number; c0: number; r1: number; c1: number };

type User = {
  id: string;            // stable for an account, a guest session or a token;
                         // reveals nothing a caller could sign in with
  name: string;          // an account's display name, a guest's name, a token's name
  color: string;         // "#rrggbb", chosen by the server from a fixed palette;
                         // see "Colours" below
  kind: "person" | "ai";
  guest?: true;          // present for a guest
};

type Role = "owner" | "edit" | "view";

type WorkbookSummary = {
  id: string;
  title: string;
  seq: number;           // the number of the last change
  updated_at: number;    // milliseconds since 1970 UTC
  role: Role;            // what the caller may do with it
  owner: string;         // the owner's display name
};

type Account = {
  id: string;
  username: string;      // 3 to 32 characters of [a-z0-9_.-]; capitals are
                         // accepted everywhere and lowered
  display_name: string;  // 1 to 40 characters after trimming
  admin: boolean;
  disabled: boolean;
  must_change_password: boolean;
  created_at: number;
};

type Guest = { name: string };   // 1 to 40 characters after trimming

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
| -32001 | `not_found` | No such workbook, sheet, version, token, account, member or link. A workbook the caller has no role on is answered exactly like one that does not exist. `data.reason` is `no_such_account` when `share.add` names nobody. |
| -32002 | `not_joined` | The method needs `session.join` first, or a WebSocket. |
| -32003 | `forbidden` | The caller is known but may not do this. `data.reason`: `read_only` (it needs the `edit` role, or an `edit` token), `owner_only`, `admin_only`, `account_only` (guests and tokens may not), `sign_in_required` (the link does not take guests), `password_change_required`. |
| -32004 | `conflict` | The change no longer fits: its cell was deleted, or an undo would overwrite someone else's later change. |
| -32005 | `invalid_op` | The change itself is wrong. `data.reason` says why: `bad_sheet_name`, `name_taken`, `last_sheet`, `out_of_range`, `too_many_cells`, `formula_reaches_outside`, `bad_formula` (it cannot be read, or it refers to its own cell), `structure_blocked` (rows or columns cannot move here, for example through a merged area), `sheet_held` (the sheet cannot be deleted or renamed now), `nothing_to_undo`, `nothing_to_redo`, `bad_style`, `bad_name` (a title, a version's, token's or person's name), `bad_username`, `username_taken`, `bad_password` (shorter than 8 or longer than 128 characters), `own_account` (an administrator changing their own rights), `is_owner` (sharing a workbook with its owner). |
| -32006 | `too_large` | A file or message over the limit. |
| -32007 | `unauthorized` | No valid session, no `session.hello` yet, or a bad or revoked token. A client that gets it goes to the sign-in page. |
| -32008 | `bad_file` | The upload is not an .xlsx this server can read. |
| -32009 | `auth_failed` | Signing in or setting up did not work. `data.reason`: `bad_credentials` (the same answer for an unknown username and a wrong password), `disabled` (the password was right but the account is disabled), `too_many_attempts` (`data.retry_after` says in how many seconds to try again), `bad_setup_code`, `setup_done` (there is an account already). |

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
| `session.hello` | `{}` | `{user: User, server: ServerInfo}` |
| `session.join` | `{workbook}` | `{info: WorkbookInfo, users: Presence[], role: Role}` |
| `session.leave` | `{}` | `{}` |
| `session.presence` | `{sheet, selection, active, editing}` | `{}` |

- `ServerInfo` is `{version: string, public_url?: string}`. `public_url` is
  present only when the server was started with `--public-url`: that
  address's origin, `scheme://host[:port]`, with no trailing slash and the
  port left out when it is the scheme's default. It is absent otherwise (never
  `null`). It comes with `auth.me` too. Clients build links for other people
  (share links) from it, and from the page's own origin when it is absent.
- `session.hello` answers who the socket's session is. It may be called
  again: after the name changed (`auth.guest`, `auth.update_profile`) the
  client calls it again, and everyone in the same workbook gets
  `users.changed`.
- A connection is in at most one workbook. `session.join` while in another
  leaves that one first. Joining again (after a reconnect) is how a client
  catches up: it joins, then reads the cells it shows again.
- A connection that closes leaves.

### Signing in (HTTP only)

| Method | Params | Result |
|---|---|---|
| `auth.me` | `{}` | `{account: Account \| null, guest: Guest \| null, setup: {code_needed: boolean} \| null, server: ServerInfo}` |
| `auth.setup` | `{username, display_name, password, code?}` | `{account: Account}` and the cookie |
| `auth.login` | `{username, password}` | `{account: Account}` and the cookie |
| `auth.logout` | `{}` | `{}`; the cookie is cleared |
| `auth.guest` | `{name, secret?}` | `{guest: Guest}` and, for a new guest, the cookie |
| `auth.change_password` | `{old_password, new_password}` | `{}` |
| `auth.update_profile` | `{display_name}` | `{account: Account}` |

- `auth.me`: at most one of `account` and `guest` is set. `setup` is set
  only while the server has no accounts.
- `auth.setup` works only while there is no account (afterwards
  `setup_done`). It makes an administrator, signs in, and gives that account
  every workbook that has no owner.
- `auth.login`: an unknown username and a wrong password get the same
  `bad_credentials`, after the same amount of work. Six failures for one
  username inside 10 minutes: every further attempt for that username, right
  or wrong, answers `too_many_attempts` until the oldest of them is 10
  minutes old. (Counted in memory; a restart forgets.) Signing in replaces
  whatever session the browser had.
- `auth.logout` ends the session, of an account or a guest.
- `auth.guest`, without a session: `secret` must be a share link that takes
  guests (`not_found` when there is no such link, `sign_in_required` when it
  does not take guests); the new guest may open that link's workbook. With a
  guest session: changes the name, and a `secret` adds that link's workbook.
  With no session and no `secret` the answer is `-32602`. An account gets
  `forbidden` (with no reason): it opens links with `share.open`.
- `auth.change_password`: a wrong `old_password` is `bad_credentials` and
  counts as a failed sign-in. It ends the account's other sessions and
  clears `must_change_password`.
- While an account's `must_change_password` is true, every method except
  `auth.me`, `auth.change_password` and `auth.logout` answers
  `password_change_required`.
- Passwords are 8 to 128 characters and are never trimmed, logged or
  answered.

### Accounts (HTTP only, administrators only)

| Method | Params | Result |
|---|---|---|
| `account.list` | `{}` | `{accounts: Account[]}` by username |
| `account.create` | `{username, display_name, password, admin?}` | `{account: Account}` |
| `account.update` | `{account, display_name?, admin?, disabled?}` | `{account: Account}` |
| `account.set_password` | `{account, password}` | `{}` |

- Anyone else gets `admin_only`.
- `account.create` and `account.set_password` set `must_change_password`:
  the administrator hands the password over and the person replaces it at
  their next sign-in. `account.set_password` also ends that account's
  sessions.
- `account.update` with `disabled: true` ends the account's sessions. A
  disabled account cannot sign in and its AI tokens stop working; its
  workbooks and its place in other people's workbooks stay.
- An administrator cannot change `admin` or `disabled` on their own account
  and cannot use `account.set_password` on it (`own_account`), so one
  working administrator always remains. `account.update` on the caller's
  own account answers `own_account` whenever `admin` or `disabled` is
  given, whatever its value.
- Accounts are not deleted in this version.

### Sharing

A workbook has one owner: the account that made or uploaded it. Everyone
else who can open it has the role `edit` or `view`, as a **member** (an
account) or through a **share link**.

| Needs | Methods |
|---|---|
| any role | `session.join`, `session.presence`, `workbook.info`, `sheet.cells`, `version.list`, `history.list`, the downloads |
| `edit` or `owner` | `op.apply`, `op.undo`, `op.redo`, `workbook.rename`, `version.create`, `version.restore` |
| `edit` or `owner`, and an account | `token.list`, `token.create`, `token.revoke` |
| `owner` | `share.list`, `share.add`, `share.remove`, `share.link_create`, `share.link_update`, `share.link_revoke` |
| an account | `workbook.create`, `POST /api/workbooks` |

An AI token counts as `view` (scope `read`) or `edit` (scope `edit`) on its
one workbook and is never an account. Whatever its scope, a token may not
call `workbook.rename`, `version.restore`, `workbook.list` or
`workbook.create` (`account_only`): those stay with people. Without any role the workbook is
`not_found`; with too low a one the answer is `forbidden` with the reason
from section 3.

| Method | Params | Result |
|---|---|---|
| `share.list` | `{workbook}` | `{owner: {username: string, display_name: string}, members: Member[], links: ShareLink[]}` |
| `share.add` | `{workbook, username, role}` | `{member: Member}` |
| `share.remove` | `{workbook, account}` | `{}` |
| `share.link_create` | `{workbook, role, guests}` | `{link: ShareLink}` |
| `share.link_update` | `{workbook, link, role?, guests?}` | `{link: ShareLink}` |
| `share.link_revoke` | `{workbook, link}` | `{}` |
| `share.peek` | `{secret}` | `{role: "edit" \| "view", guests: boolean, title: string \| null}` |
| `share.open` | `{secret}` | `{workbook: WorkbookSummary}` |

```ts
type Member = {
  account: string;              // account id
  username: string;
  display_name: string;
  role: "edit" | "view";
  via_link: string | null;      // the link they came through, null when added by name
  added_at: number;
};

type ShareLink = {
  id: string;
  secret: string;               // the link is `<origin>/s/<secret>`
  role: "edit" | "view";
  guests: boolean;              // false: only signed-in accounts may use it
  created_at: number;
  opens: number;                // how many accounts and guests came through it
};
```

- `share.add` names an account by its exact username (there is no search).
  An unknown or disabled one is `not_found` with `no_such_account`; the
  owner is `is_owner`. Naming someone who is already a member sets their
  role and makes them a member by name (`via_link: null`). Members are
  listed by display name.
- A link's `secret` is 22 characters of base64url from 16 random bytes. The
  server keeps it readable, so that the owner can copy the link again;
  `share.list` is the only place it is answered. Links are listed oldest
  first.
- `share.peek` needs no session: it lets the client decide between the
  guest card and the sign-in page. `title` is the workbook's title when the
  link takes guests and null when it does not. An unknown secret is
  `not_found`.
- `share.open`, from an account: the owner, and a member who was added by
  name, are not changed by any link (the role the owner chose stands).
  Otherwise, when the caller already has the link's role or a higher one,
  nothing changes; if not, they become a member with the link's role and
  `via_link` set. From a guest: the link must take guests
  (`sign_in_required`); the guest may then open the workbook with the
  link's role. An unknown secret is `not_found`. Calling it again changes
  nothing and answers the workbook: a client uses it to learn which
  workbook a link leads to (a guest calls it right after `auth.guest`).
- `opens` counts arrivals, not calls: one for each time `share.open` or
  `auth.guest` gives an account or a guest session the link for the first
  time.
- A guest's role on a workbook is the highest among the links of that
  workbook that the guest came through and that still take guests.
- `share.link_update`: a new `role` becomes the role of the members who
  came through the link and of its guests; `guests: false` shuts its guests
  out. `share.link_revoke` deletes the link, removes the members who came
  through it and shuts its guests out. `share.remove` removes a member
  however they came; while a link stays live they can come back through it.
- A change of someone's role reaches the connections they have in the
  workbook at once, as `access.changed`.
- `workbook.list` answers every workbook the caller has a role on.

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
  by: string;                   // display name of the account that made it
};
```

`secret` is `ast_` followed by 43 characters of base64url. It is answered
this one time; the server keeps only its SHA-256. Guests and callers that
are themselves tokens get `account_only` from all three methods.

The owner sees and may revoke every token of the workbook; another account
with `edit` sees and may revoke only the ones it made (someone else's is
`not_found` to it). A token works only
while the account that made it is enabled and could still do the same
itself: `view` or more for a `read` token, `edit` or more for an `edit`
token. Tokens made before there were accounts count as the owner's.

## 5. Notifications (WebSocket, server to client)

Sent to every connection that has joined the workbook, except
`access.changed`, which goes only to the connections it is about.

| Method | Params |
|---|---|
| `op.applied` | `{workbook, seq, op_id, by: User, op: AppliedOp, patch: Patch}` |
| `cells.updated` | `{workbook, seq, patch: Patch}` |
| `presence.changed` | `{workbook, presence: Presence}` |
| `users.changed` | `{workbook, users: Presence[]}` |
| `workbook.renamed` | `{workbook, title}` |
| `workbook.reset` | `{workbook, seq, by: User, info: WorkbookInfo}` |
| `versions.changed` | `{workbook}` |
| `access.changed` | `{workbook, role: Role \| null}` |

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
- `access.changed`: the caller's role on the workbook is now `role`. With
  `null` the server has already taken the connection out of the workbook;
  the client says so and goes back to its list.

## 6. What a client does (normative for the React client)

0. `auth.me` over `/rpc`. With `setup`: the page that makes the first
   account. With neither `account` nor `guest`: the sign-in page, or on
   `/s/{secret}` what `share.peek` allows (a name card for a guest, with a
   way to sign in instead). With `must_change_password`: the page that
   changes it. On `/s/{secret}` with a session: `share.open` (an account)
   or `auth.guest` with the secret (a guest), then on to the workbook.
1. Open the WebSocket, `session.hello`, `session.join`, then `sheet.cells`
   for the visible range plus a margin. With the role `view` the client
   offers nothing that changes the workbook.
2. On a local edit: show it at once as pending, send `op.apply` with a new
   `op_id` and the last `seq` it has applied as `base_seq`.
3. On `op.applied`: apply the patch; if `op_id` is one of its own, drop the
   pending mark.
4. On an error answer to `op.apply`: drop the pending edit, show why.
5. On a lost connection: show it, reconnect with a growing delay, then
   `session.hello`, `session.join`, send unanswered changes again with their
   old `op_id`, read the visible range again.
6. On `unauthorized` from any call: the session has ended; go back to
   step 0.

## 7. Storage (normative for the server)

PostgreSQL. A change is written to the `ops` table before `op.apply`
answers. The current state of a workbook is its latest stored .xlsx (a
version, or the upload it started from) plus every later change applied in
`seq` order; loading a workbook this way must give exactly the state the
room had, cell for cell, and a test proves it.

Accounts, sessions, members, share links and the links a guest session
came through are tables of their own. A password is stored as
`pbkdf2-sha256$<rounds>$<salt>$<hash>` (PBKDF2-HMAC-SHA256, 600,000 rounds,
a 16-byte random salt, a 32-byte result; salt and hash in base64url).
Checking one runs off the async threads, at most four at a time. Sessions
past their 30 days are deleted when the server starts and every hour.

## 8. MCP

`POST /mcp` speaks MCP over Streamable HTTP with plain JSON answers (no SSE
stream): `initialize`, `notifications/initialized`, `ping`, `tools/list`,
`tools/call`. `GET /mcp` answers 405. Every request needs
`Authorization: Bearer <token>`; without a valid one the answer is HTTP 401
(also when the account that made the token has lost its access or is
disabled).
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
