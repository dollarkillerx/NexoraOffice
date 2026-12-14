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

- `POST /api/docs` — body is the bytes of a file; headers `X-Aster-Kind`
  (a `DocKind`, section 2; `sheet` when absent) and `X-Aster-Title`
  (percent-encoded UTF-8, optional). Answers `{"doc": DocSummary}`. An
  unknown kind is HTTP 400.
- `GET /api/docs/{id}/download` — the current state as a file of the
  document's kind, named after its title.
- `GET /api/docs/{id}/versions/{version}/download` — one version.
- `GET /api/docs/{id}/download?format=html` — a Markdown document as one
  standalone HTML page (`text/html; charset=utf-8`), written the way the
  desktop application exports it: raw HTML in the source is shown as text,
  never passed through, and there are no scripts. Other kinds answer 400.
- `GET /api/docs/{id}/media/{media}` — a picture of a Word document or
  of a presentation (section 4, "Word documents"); with `?version=` one
  of a saved version.

| Kind | File | What an upload may be | What a download is |
|---|---|---|---|
| `sheet` | .xlsx | an .xlsx | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet` |
| `markdown` | .md | text in UTF-8 (a byte-order mark is dropped) or in UTF-16 with a byte-order mark, and other encodings as far as the server can tell them; line ends become `\n` | `text/markdown; charset=utf-8`, with `\n` line ends |
| `writer` | .docx | a .docx | `application/vnd.openxmlformats-officedocument.wordprocessingml.document` |
| `slides` | .pptx | a .pptx | `application/vnd.openxmlformats-officedocument.presentationml.presentation` |

The upload needs an account; the downloads need any role on the document
(section 4, "Sharing").

Everything else under `/` is the built client; unknown paths answer
`index.html` (the client routes `/`, `/d/{id}`, `/s/{secret}` and
`/accounts` itself; `/w/{id}` is the older address of `/d/{id}` and the
client still takes it).

### Who is calling

Every caller is one of three:

- **An account**: a person who signed in with a username and a password.
  Accounts are made by an administrator; nobody registers on their own.
- **A guest**: a person without an account who came in through a share link
  that takes guests, and gave a display name. A guest can open only the
  documents whose links they came through.
- **An AI token**: `Authorization: Bearer <token>` on `/rpc` or `/mcp`,
  limited to the token's document and scope (section 4, "AI access tokens").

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
Documents that existed before the first account become that account's.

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

type DocKind = "sheet" | "markdown" | "writer" | "slides";

type DocSummary = {
  id: string;
  kind: DocKind;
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

// Where someone is in a document; the second half goes by the document's kind.
type Presence = { user: User } & (SheetPresence | TextPresence | WriterPresence | SlidesPresence);
// WriterPresence: section 4, "Word documents"; SlidesPresence: "Presentations"

type SheetPresence = {
  sheet: number | null;        // sheet id, null before the first report
  selection: Range | null;
  active: { r: number; c: number } | null;
  editing: boolean;
};

type TextPresence = {
  // Positions in the text as it was after change `seq` (section 4, "Text");
  // `head` is where the caret is, `anchor` where the selection started.
  // null before the first report.
  cursor: { anchor: number; head: number; seq: number } | null;
};
```

A client lists a document whose `kind` it does not know, but does not offer
to open it.

Colours: `session.hello` answers the colour a person usually gets. Inside a
document the room gives everyone present a colour no one else present has,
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
| -32001 | `not_found` | No such document, sheet, version, token, account, member or link. A document the caller has no role on is answered exactly like one that does not exist. `data.reason` is `no_such_account` when `share.add` names nobody. |
| -32002 | `not_joined` | The method needs `session.join` first, or a WebSocket. |
| -32003 | `forbidden` | The caller is known but may not do this. `data.reason`: `read_only` (it needs the `edit` role, or an `edit` token), `owner_only`, `admin_only`, `account_only` (guests and tokens may not), `sign_in_required` (the link does not take guests), `password_change_required`. |
| -32004 | `conflict` | The change no longer fits: its cell was deleted, or an undo would overwrite someone else's later change. Also the answer of `text.changes`, and of an edit whose `base_seq` lies before a restore, when a version was restored in between. In a Word document: the change names a block that is gone or that was split or put back since (section 4, "Word documents"). In a presentation: it names a slide or shape that is gone (section 4, "Presentations"). |
| -32005 | `invalid_op` | The change itself is wrong. `data.reason` says why: `bad_sheet_name`, `name_taken`, `last_sheet`, `out_of_range`, `too_many_cells`, `formula_reaches_outside`, `bad_formula` (it cannot be read, or it refers to its own cell), `structure_blocked` (rows or columns cannot move here, for example through a merged area), `sheet_held` (the sheet cannot be deleted or renamed now), `nothing_to_undo`, `nothing_to_redo`, `bad_style`, `bad_name` (a title, a version's, token's or person's name), `bad_username`, `username_taken`, `bad_password` (shorter than 8 or longer than 128 characters), `own_account` (an administrator changing their own rights), `is_owner` (sharing a document with its owner), `wrong_kind` (the method or the change is for another kind of document), `bad_edits` and `bad_text` (section 4, "Text"), `bad_id`, `id_taken`, `wrong_block` (a table where a paragraph is needed, or the other way round), `bad_link`, `last_cell` (section 4, "Word documents"), `wrong_shape` (section 4, "Presentations"). |
| -32006 | `too_large` | A file or message over the limit. |
| -32007 | `unauthorized` | No valid session, no `session.hello` yet, or a bad or revoked token. A client that gets it goes to the sign-in page. |
| -32008 | `bad_file` | The upload is not a file of that kind that this server can read. |
| -32009 | `auth_failed` | Signing in or setting up did not work. `data.reason`: `bad_credentials` (the same answer for an unknown username and a wrong password), `disabled` (the password was right but the account is disabled), `too_many_attempts` (`data.retry_after` says in how many seconds to try again), `bad_setup_code`, `setup_done` (there is an account already). |

`error.message` is English and for logs. A client shows its own text chosen
by `data.code` and `data.reason`.

Limits: a `/rpc` or WebSocket message is at most 4 MiB; an upload at most
32 MiB; one change touches at most 50,000 cells; `sheet.cells` answers at
most 20,000 cells per call (the range is cut to what fits and `range` in the
result says what was answered); a text document holds at most 2,000,000
UTF-16 code units; a paragraph of a Word document at most 100,000, and a
Word document at most 50,000 blocks; a presentation at most 2,000 slides
of at most 2,000 shapes each, the text of a shape at most 100,000 units.

## 4. Methods

`doc` is always a document id, `sheet` a sheet id. Some methods belong to
one kind of document: `workbook.info` and `sheet.cells` to `sheet`, the
`text.*` methods to `markdown`, the `writer.*` methods to `writer`, the
`slides.*` methods to `slides`; `op.undo` and `op.redo` to `sheet`,
`writer` and `slides`. Called for a document of another kind they answer
`invalid_op` with `wrong_kind`.

### Session (WebSocket only)

| Method | Params | Result |
|---|---|---|
| `session.hello` | `{}` | `{user: User, server: ServerInfo}` |
| `session.join` | `{doc}` | `{doc: DocSummary, users: Presence[], role: Role, info?: WorkbookInfo}` |
| `session.leave` | `{}` | `{}` |
| `session.presence` | a `SheetPresence`, a `TextPresence`, a `WriterPresence` or a `SlidesPresence`, by the document's kind | `{}` |

- `ServerInfo` is `{version: string, public_url?: string}`. `public_url` is
  present only when the server was started with `--public-url`: that
  address's origin, `scheme://host[:port]`, with no trailing slash and the
  port left out when it is the scheme's default. It is absent otherwise (never
  `null`). It comes with `auth.me` too. Clients build links for other people
  (share links) from it, and from the page's own origin when it is absent.
- `session.hello` answers who the socket's session is. It may be called
  again: after the name changed (`auth.guest`, `auth.update_profile`) the
  client calls it again, and everyone in the same document gets
  `users.changed`.
- `session.join` answers `info` for a `sheet` only. For a text document
  the client reads the content next, with `text.read`; for a Word document
  with `writer.info` and `writer.blocks`; for a presentation with
  `slides.info` and `slides.read`.
- A connection is in at most one document. `session.join` while in another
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
  every document that has no owner.
- `auth.login`: an unknown username and a wrong password get the same
  `bad_credentials`, after the same amount of work. Six failures for one
  username inside 10 minutes: every further attempt for that username, right
  or wrong, answers `too_many_attempts` until the oldest of them is 10
  minutes old. (Counted in memory; a restart forgets.) Signing in replaces
  whatever session the browser had.
- `auth.logout` ends the session, of an account or a guest.
- `auth.guest`, without a session: `secret` must be a share link that takes
  guests (`not_found` when there is no such link, `sign_in_required` when it
  does not take guests); the new guest may open that link's document. With a
  guest session: changes the name, and a `secret` adds that link's document.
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
  documents and its place in other people's documents stay.
- An administrator cannot change `admin` or `disabled` on their own account
  and cannot use `account.set_password` on it (`own_account`), so one
  working administrator always remains. `account.update` on the caller's
  own account answers `own_account` whenever `admin` or `disabled` is
  given, whatever its value.
- Accounts are not deleted in this version.

### Sharing

A document has one owner: the account that made or uploaded it. Everyone
else who can open it has the role `edit` or `view`, as a **member** (an
account) or through a **share link**.

| Needs | Methods |
|---|---|
| any role | `doc.get`, `session.join`, `session.presence`, `workbook.info`, `sheet.cells`, `text.read`, `text.changes`, `writer.info`, `writer.blocks`, `slides.info`, `slides.read`, `version.list`, `history.list`, the downloads (pictures included) |
| `edit` or `owner` | `op.apply`, `op.undo`, `op.redo`, `doc.rename`, `version.create`, `version.restore` |
| `edit` or `owner`, and an account | `token.list`, `token.create`, `token.revoke` |
| `owner` | `share.list`, `share.add`, `share.remove`, `share.link_create`, `share.link_update`, `share.link_revoke` |
| an account | `doc.create`, `POST /api/docs` |

An AI token counts as `view` (scope `read`) or `edit` (scope `edit`) on its
one document and is never an account. Whatever its scope, a token may not
call `doc.rename`, `version.restore`, `doc.list` or
`doc.create` (`account_only`): those stay with people. Without any role the document is
`not_found`; with too low a one the answer is `forbidden` with the reason
from section 3.

| Method | Params | Result |
|---|---|---|
| `share.list` | `{doc}` | `{owner: {username: string, display_name: string}, members: Member[], links: ShareLink[]}` |
| `share.add` | `{doc, username, role}` | `{member: Member}` |
| `share.remove` | `{doc, account}` | `{}` |
| `share.link_create` | `{doc, role, guests}` | `{link: ShareLink}` |
| `share.link_update` | `{doc, link, role?, guests?}` | `{link: ShareLink}` |
| `share.link_revoke` | `{doc, link}` | `{}` |
| `share.peek` | `{secret}` | `{role: "edit" \| "view", guests: boolean, title: string \| null}` |
| `share.open` | `{secret}` | `{doc: DocSummary}` |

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
  guest card and the sign-in page. `title` is the document's title when the
  link takes guests and null when it does not. An unknown secret is
  `not_found`.
- `share.open`, from an account: the owner, and a member who was added by
  name, are not changed by any link (the role the owner chose stands).
  Otherwise, when the caller already has the link's role or a higher one,
  nothing changes; if not, they become a member with the link's role and
  `via_link` set. From a guest: the link must take guests
  (`sign_in_required`); the guest may then open the document with the
  link's role. An unknown secret is `not_found`. Calling it again changes
  nothing and answers the document: a client uses it to learn which
  document a link leads to (a guest calls it right after `auth.guest`).
- `opens` counts arrivals, not calls: one for each time `share.open` or
  `auth.guest` gives an account or a guest session the link for the first
  time.
- A guest's role on a document is the highest among the links of that
  document that the guest came through and that still take guests.
- `share.link_update`: a new `role` becomes the role of the members who
  came through the link and of its guests; `guests: false` shuts its guests
  out. `share.link_revoke` deletes the link, removes the members who came
  through it and shuts its guests out. `share.remove` removes a member
  however they came; while a link stays live they can come back through it.
- A change of someone's role reaches the connections they have in the
  document at once, as `access.changed`.
- `doc.list` answers every document the caller has a role on.

### Documents

| Method | Params | Result |
|---|---|---|
| `doc.list` | `{}` | `{docs: DocSummary[]}` newest change first |
| `doc.create` | `{kind?, title?}` | `{doc: DocSummary}` |
| `doc.get` | `{doc}` | `{doc: DocSummary}` |
| `doc.rename` | `{doc, title}` | `{}` and `doc.renamed` to everyone in it |
| `workbook.info` | `{doc, version?}` | `{info: WorkbookInfo}` |

- `doc.get` answers one document the caller has a role on. A client asks
  it before opening a document, to learn its kind.
- `doc.create`: `kind` is `sheet` when absent. A new sheet document has one
  empty sheet; a new Markdown document is empty; a new Word document has
  one empty paragraph; a new presentation has one slide with a title and
  a subtitle to fill in. An unknown kind is `-32602`.
- With `version` (a version id), `workbook.info`, `sheet.cells`,
  `text.read`, `writer.info`, `writer.blocks`, `slides.info` and
  `slides.read` answer from that saved version instead of the current
  state: this is the read-only preview.

### Cells (kind `sheet`)

| Method | Params | Result |
|---|---|---|
| `sheet.cells` | `{doc, sheet, range, version?}` | `{seq, range, cells: CellView[], styles: {[id]: Style}}` |

Only cells that have content or a style of their own are listed. `styles`
holds every style id the listed cells use.

### Changes

| Method | Params | Result |
|---|---|---|
| `op.apply` | `{doc, op_id, base_seq, op: Op}` | `{seq}` |
| `op.undo` | `{doc, op_id}` | `{seq}` |
| `op.redo` | `{doc, op_id}` | `{seq}` |

- `op_id` is made by the caller (16 to 64 characters of `[A-Za-z0-9_-]`),
  unique per change. Sending the same `op_id` again answers the first result
  and changes nothing: a client that lost its connection sends its unanswered
  changes again after joining.
- `op` is a change of the document's kind: a `SheetOp`, a `TextOp`, a
  `WriterOp` or a `SlidesOp`. One of another kind is `wrong_kind`.
- `base_seq` is the document's `seq` the caller had seen when the person made
  the change. One above the document's `seq` is `out_of_range`. Changes that were applied after it do not make the change
  wrong: the server moves it through them.
  - In a sheet: if rows or columns of that sheet were inserted or deleted
    after `base_seq`, the server moves the change's cells and ranges with
    them; if the place it pointed at was deleted the answer is `conflict`.
    Two people writing the same cell: the later one in the server's order
    wins.
  - In a text document: see "Text" below; there is never a `conflict`
    while the edit is not too old.
  - In a Word document: see "Word documents" below.
  - In a presentation nothing is moved: see "Presentations" below.
- Every accepted change gets the next `seq`, is stored, and is then sent to
  everyone in the document, the caller included, as `op.applied`. The caller
  recognises its own by `op_id`. The `op` in `op.applied` is the change as it
  was applied: already moved, when `base_seq` was old. The answer to
  `op.apply` and the caller's own `op.applied` may arrive in either order.
- `op.undo` and `op.redo` are for sheets, Word documents and
  presentations; what follows is the sheet's rules, the others' are in
  "Word documents" and "Presentations". (In a
  text document the client undoes by sending the edit that takes its own
  change back; see "Text".)
  `op.undo` undoes the caller's own latest change that is not undone yet;
  `op.redo` puts back the caller's latest undone change. Each is a change of
  its own with a new `seq`. Undo answers `conflict` when someone else has
  since changed a cell it would put back, or changed the structure of the
  sheet; that change then leaves the caller's undo list. Undoing an insert or
  delete of rows or columns, or a change to the sheets, answers `conflict`
  when anything at all has changed since. The undo lists are kept while the
  document is open on the server, not for ever.

```ts
type Op = SheetOp | TextOp | WriterOp | SlidesOp;   // see "Text", "Word documents", "Presentations"

type SheetOp =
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

### Text (kind `markdown`)

The content of a Markdown document is one string. Positions and lengths
count UTF-16 code units (what a JavaScript string counts), from 0. Line
ends are `\n`.

| Method | Params | Result |
|---|---|---|
| `text.read` | `{doc, version?}` | `{seq, text}` |
| `text.changes` | `{doc, after_seq, limit?}` | `{changes: TextChange[], more: boolean}` oldest first |

```ts
type TextOp = { type: "edit"; edits: TextEdit[] };
type TextEdit = { at: number; del: number; ins: string };
type TextChange = { seq: number; op_id: string; by: User; op: TextOp };
```

- An edit takes `del` units out at `at` and puts `ins` in their place. All
  edits of one op are positions in the same text, the document as it was at
  `base_seq`.
- The edits of an op are in **normal form**: there is at least one and at
  most 1,000; none is empty (`del` 0 with `ins` ""); they are in rising
  order and do not touch, so every `at` is greater than the `at + del` of
  the edit before it. Anything else is `bad_edits`. Both sides keep every
  edit list in this form, the ones they compute too (a computed one may
  have no edit left): where two edits would touch they are one edit (the
  first's `at`, the sum of the `del`s, the `ins`es joined).
- `ins` is well-formed UTF-16 (no half of a surrogate pair) and holds no
  `\r` and no U+0000 (`bad_text`). An edit does not reach past the end of
  the text and cuts no surrogate pair in two: neither `at` nor `at + del`
  falls inside one (`out_of_range`). The text after the change is at most
  2,000,000 units (`too_large`, which is an error code of its own, not a
  reason of `invalid_op`). A message whose JSON holds half a surrogate pair
  may be turned away as malformed (`-32700`) before `bad_text` can be said.
- **Moving an edit through earlier changes.** When changes were applied
  after `base_seq`, the server moves the incoming op through them one by
  one, in `seq` order, and applies what comes out. With `B` the change
  applied first and `A` the one being moved:
  - `A`'s positions move with what `B` put in and took out before them.
  - What `B` took out, `A` does not take out again. What `B` put in inside
    a stretch that `A` takes out stays: `A` then takes out the parts on both
    sides of it.
  - Where both put text in at the same place, `B`'s text stands first. Text
    that `A` puts in inside, or at either end of, a stretch that `B` took out
    goes right after what `B` put there.

  Exactly: write each op as a walk over the text it was made on (for each
  edit: keep the gap before it, then put in `ins`, then take out `del`;
  after the last edit keep the rest). Walk both together. While `B`'s next
  step puts text in, `B'` puts it in and `A'` keeps that much. Otherwise,
  while `A`'s next step puts text in, `A'` puts it in and `B'` keeps that
  much. Otherwise take the shorter of the two next steps from both: kept by
  both, both keep it; taken out by both, nothing; taken out by one, the
  other's result takes it out. `A'` and `B'` are then brought into normal
  form (a put-in that follows a take-out with nothing kept between them
  goes before it). `A'` is `A` moved through `B`; `B'` is what a client
  that had `A` pending applies when `B` arrives.
  `text-vectors.json` next to this file holds cases of this, of joining two
  ops into one and of turning one round; the tests of both sides run them.
- An op that has nothing left after being moved (someone else already took
  out all it took out) is still a change: it gets a `seq` and is sent as
  `op.applied` with an empty `edits`.
- `op.applied` for a text document has no `patch`; its `op` is the edit as
  applied, with positions in the text as it was at `seq - 1`.
- `text.read` answers the whole text and the `seq` it belongs to. With
  `version` the `seq` is the version's.
- An edit whose `base_seq` lies before a `version.restore` is `conflict`:
  the text it was made on is gone. So is one whose `base_seq` is more than
  10,000 changes behind: the server does not move an edit that far. A
  `base_seq` above the document's `seq` is `out_of_range`, in an edit and
  in `text.changes` (`after_seq`) alike.
- `text.changes` answers the edits with `seq` above `after_seq`, at most
  `limit` of them (default 500, at most 1,000). A client that fell behind
  (a gap in `seq`, a lost connection) catches up with it. When a version
  was restored after `after_seq` the answer is `conflict`: the client reads
  the text again.
- Undo and redo are the client's: it keeps, for each of its own changes,
  the edit that takes it back, moves those through every change it applies
  afterwards, and sends one as an ordinary `op.apply` when the person
  undoes. `op.undo` and `op.redo` answer `wrong_kind`.

### Word documents (kind `writer`)

A Word document is a list of **blocks**: paragraphs and tables. A table
cell holds blocks of its own. The server keeps the document as the desktop
application's Writer model and the file it came from, so what the web
editor does not show (see `WriterInfo.kept`) is still in the file that is
downloaded.

| Method | Params | Result |
|---|---|---|
| `writer.info` | `{doc, version?}` | `{info: WriterInfo}` |
| `writer.blocks` | `{doc, from?, limit?, version?}` | `{seq, total, blocks: BlockView[]}` |

```ts
type BlockId = string;   // 1 to 40 characters of [A-Za-z0-9_-]

type WriterInfo = {
  id: string;
  title: string;
  seq: number;
  blocks: number;        // blocks of the body, tables counted as one
  page: {                // the first section, CSS pixels (96 to the inch)
    width: number; height: number;
    margin: { top: number; right: number; bottom: number; left: number };
  };
  styles: { id: string; name: string; heading?: number; default?: true }[];
                         // paragraph styles a person can choose, in the
                         // order to list them; heading is 1 to 9; default
                         // marks the style of a paragraph that names none
  kept: {                // in the file, kept, and not shown by a client
    headers_footers: boolean;
    footnotes: number;   // footnotes and endnotes
    comments: number;
    tracked_changes: boolean;
    drawings: number;    // text boxes, shapes, charts and other objects
                         // shown as a placeholder
  };
};

// How text looks. In a ParaView's `look` every field that applies is given;
// a Span gives only the fields that differ from its paragraph's `look`.
type Look = {
  font?: string;
  size?: number;         // points
  b?: boolean; i?: boolean; u?: boolean; s?: boolean;
  va?: "sup" | "sub" | null;
  color?: string | null; // "#rrggbb"; null is the automatic colour
  bg?: string | null;    // highlight or shading behind the text
};

type Span = Look & {
  t: string;             // may hold "\t" and "\n" (a line break inside the
                         // paragraph); an object is the one character U+FFFC
  link?: string;         // http:, https: or mailto: address
  obj?:                  // with t === "\uFFFC"
    | { type: "picture"; media: string; width: number; height: number; alt?: string }
    | { type: "note"; label: string }     // a footnote or endnote mark
    | { type: "other"; label: string };   // anything else, named in English
};

type ParaView = {
  id: BlockId;
  type: "p";
  style?: string;        // a style id; absent for the default style
  heading?: number;      // 1 to 9 when the paragraph is a heading
  align?: "left" | "center" | "right" | "justify";   // absent means left
  indent?: { left: number; right: number; first: number };  // CSS pixels;
                         // first is negative for a hanging indent
  space?: { before: number; after: number };   // CSS pixels
  line?: number;         // line height as a multiple of the font's; absent
                         // means 1
  list?: { kind: "bullet" | "number"; level: number; label: string };
                         // level from 0; label is the bullet or number as
                         // it shows ("•", "2.", "(a)")
  page_break?: true;     // the paragraph starts a new page
  look: Look;
  spans: Span[];         // empty for an empty paragraph
};

type TableView = {
  id: BlockId;
  type: "table";
  cols: number[];        // column widths, CSS pixels
  rows: {
    height?: number;     // a least height, CSS pixels
    cells: {
      span?: number;     // columns it covers, when more than 1
      merge?: "start" | "cont";   // a cell joined downwards: where it
                         // starts, and the cells below that it covers
      bg?: string;
      valign?: "top" | "middle" | "bottom";
      borders?: [Line, Line, Line, Line];   // top, right, bottom, left
      blocks: BlockView[];   // at least one paragraph
    }[];
  }[];
};
type Line = { width: number; color: string } | null;   // CSS pixels

type BlockView = ParaView | TableView;
```

- **Ids.** Every block has an id, the blocks in table cells too. It stays
  with the block for as long as the block exists and is not used again
  while anything (an undo list) can bring the block back. The ids of a
  file's blocks and of blocks the server makes are `b` and a number. A
  client makes the ids of the blocks it creates: `n` and 12 or more random
  characters of `[A-Za-z0-9]`. Another form from a client is `bad_id`; an
  id that is in use is `id_taken`.
- **Positions** in a paragraph count UTF-16 code units of its text: the
  `t` of its spans joined, so a tab, a line break and an object count one
  each. A position falls inside no surrogate pair.
- `writer.blocks` answers the blocks of the body from index `from`
  (default 0), at most `limit` of them (default 500, at most 2,000), each
  whole: a table with every cell and the blocks in it. `total` is the
  number of body blocks. A client reads page after page until it has
  `total`; when a page comes with another `seq` than the first it starts
  again. With `version` both methods answer from that saved version (the
  read-only preview); its ids are for that preview only.
- A picture is fetched with `GET /api/docs/{id}/media/{media}` (any role;
  with `?version=` for a preview). PNG, JPEG, GIF, WebP and BMP pictures
  are served; one in another format is an `other` object. `width` and
  `height` are the size it shows at, CSS pixels.
- A client shows a document as one column of the page's text width (or
  the screen's, when that is narrower), without page breaks, headers,
  footers or footnote texts. Text of a tracked insertion shows as ordinary
  text, text of a tracked deletion not at all, and changes made here are
  not tracked, whatever the file's setting.

```ts
type WriterOp =
  | { type: "text"; block: BlockId; edits: TextEdit[] }
  | { type: "look"; block: BlockId; from: number; to: number; set: LookPatch }
  | { type: "para"; blocks: BlockId[]; set: ParaPatch }
  | { type: "split"; block: BlockId; at: number; id: BlockId }
  | { type: "join"; block: BlockId; next: BlockId }
  | { type: "add"; at: { after: BlockId } | { before: BlockId }; blocks: NewBlock[] }
  | { type: "remove"; blocks: BlockId[] }
  | { type: "rows"; table: BlockId; at: number; count: number; do: "insert" | "delete" }
  | { type: "columns"; table: BlockId; at: number; count: number; do: "insert" | "delete" }
  | { type: "batch"; ops: WriterOp[] };

// Fields present are set; the others stay.
type LookPatch = {
  b?: boolean; i?: boolean; u?: boolean; s?: boolean;
  va?: "sup" | "sub" | null;
  color?: string | null;
  bg?: string | null;
  size?: number;         // 1 to 400 points, in halves
  font?: string;         // 1 to 64 characters
  link?: string | null;  // null takes the link away
  clear?: true;          // first take away all direct formatting, so the
                         // text looks as its paragraph's style says
};

type ParaPatch = {
  style?: string;        // a style id from WriterInfo.styles
  align?: "left" | "center" | "right" | "justify";
  list?: "bullet" | "number" | null;
  level?: 1 | -1;        // one list level, or one indent step, in or out
  page_break?: boolean;
};

type NewBlock =
  | { id: BlockId; type: "p"; text?: string; style?: string; look?: LookPatch }
  | { id: BlockId; type: "table"; rows: number; cols: number };
```

- `text`: `edits` as in "Text" (normal form, the same errors), with
  positions in the paragraph. `ins` may hold `\t` and `\n` (a line break
  in the paragraph); it holds no `\r`, U+0000 or U+FFFC (`bad_text`). Text
  put in looks like the character before it (at the start of a paragraph,
  like the one after it; in an empty paragraph, like the paragraph), and
  is part of a link only when the characters on both sides of it are part
  of that link. Taking out an object's character takes the object out. A
  paragraph holds at most 100,000 units (`too_large`).
- `look` changes how the text from `from` up to `to` looks
  (`from` < `to`, both inside the paragraph, else `out_of_range`). A link
  is `http:`, `https:` or `mailto:` and at most 2,000 characters
  (`bad_link`). An empty `set` is `-32602`.
- `para` changes whole paragraphs (1 to 2,000 ids). `list` puts them in a
  bullet or number list, continuing the list of the paragraph before when
  that has one of the same kind, or takes them out. `level` moves list
  paragraphs one level and others one indent step, never below none. An
  unknown style is `bad_style`. Ids of tables are `wrong_block`.
- `split` ends the paragraph at `at`; what came after `at` is a new
  paragraph with the id `id`, placed right after it. The server decides
  how the new paragraph is styled, the way the desktop application does
  on Return (after a heading comes body text; a list goes on). It always
  makes the block: a client that wants Return in an empty list paragraph
  to leave the list sends `para` with `list: null` instead.
- `join` puts the paragraph `next` at the end of `block` and takes `next`
  away. `next` must be the block right after `block` in the same body or
  cell (else `conflict`); both are paragraphs (`wrong_block`). The joined
  paragraph keeps `block`'s properties.
- `add` puts new blocks, in the order given, right after or right
  before a block that exists (1 to 500 blocks). A new paragraph without
  `style` has the default style. A new table has `rows` × `cols` cells
  (1 to 200 × 1 to 30) of equal width across the text width, each with one
  empty paragraph whose id the server makes.
- `remove` takes whole blocks away, wherever they are (1 to 2,000 ids). A
  body or cell that would be left with no block gets an empty paragraph
  from the server.
- `rows` and `columns` insert `count` rows or columns before index `at`
  (`at` may be the number of rows or columns: at the end), like their
  neighbour before (after, at the start), or delete `count` from `at`
  (1 to 100; `out_of_range`). A table keeps at least one row and one
  column (`last_cell`); a table with joined cells that a column change
  would cut is `structure_blocked`.
- `batch` is several changes as one: 1 to 500 ops, none of them a batch.
  They are applied in order, each to what the ones before left, so a
  position in a later one counts in the text as the earlier ones made it.
  If one is refused, none is applied.
- A block that an op names and that is not there (any more) is `conflict`,
  except in `para` and `remove`, which leave it out.

**Moving a change through earlier ones.** `A` is the incoming change,
made at `base_seq`; `L` the changes applied after `base_seq`. The server
keeps the newest 1,000 changes for this; a `base_seq` older than that is
`conflict`.

1. A block that `A` names and `L` took away: a `para` or `remove` leaves
   it out (and is still a change when none is left); any other op is
   `conflict`.
2. A paragraph that both `A` and `L` changed, where `L` only made `text`,
   `look` and `para` changes to it or joined the next paragraph onto its
   end: `A`'s `text` edits are moved through `L`'s `text` edits of that
   paragraph one by one, exactly as in "Text". A `look` range moves with
   them: its `from` and its `to` both stay before text `L` put in at them;
   a range left empty does nothing. A `split` position moves past text put
   in at it. The members of a batch are moved in order, and `L`'s edits
   are themselves moved through each `text` member before the next member
   is moved (as a client does with its waiting change). After a `split`
   or `join` of `A` that named a paragraph whose text `L` changed (for a
   `join`: either of the two), a later member of the same batch that
   names one of the halves, or the joined paragraph, with `text`, `look`,
   `split` or `join` is `conflict`: its places were counted in other text.
3. A `text`, `look`, `split` or `join` that names a paragraph which `L`
   split, or which an undo or redo in `L` changed or brought back:
   `conflict`. So is `rows` or `columns` on a table whose rows or columns
   `L` changed.
4. `join`: `next` no longer right after `block` is `conflict`. `add`:
   new blocks go right after (before) the block named, in front of (behind)
   anything `L` put there.

A client that gets `conflict` reads the document again (section 6).

**What was applied.** `op.applied` for a Word document carries the op as
applied and a `patch`:

```ts
type WriterPatch = {
  blocks: BlockView[];   // every block the change made or changed, as it
                         // is after it, also one the op did not name
                         // (the numbers of a list after a new item).
                         // A block inside a table comes by
                         // itself; a table comes whole when its rows or
                         // columns changed or it is new.
  placed: ({ id: BlockId; after: BlockId } | { id: BlockId; before: BlockId })[];
                         // where each new block of `blocks` goes; one
                         // named as a place is there already or comes
                         // earlier in this list. Blocks inside a new or
                         // whole table are not listed.
  removed: BlockId[];
};
```

A client takes the views in, then `placed`, then `removed`.

**Undo and redo** are the server's (`op.undo`, `op.redo`), as in a sheet:
each caller has a list of its own changes. One `op.apply` is one step (a
`batch` too), but a `text` op joins the step before it when that step is
only `text` ops in the same paragraph by the same caller and the last of
them is less than a second old. Undo makes every block the step changed
as it was before, puts back the ones it took away and takes away the ones
it made. It answers `conflict`, and the step leaves the list, when
someone else has since made a change that names one of those blocks, or a
block it would put back has lost the place it was in (the block it stood
after is gone). `op.applied` for an undo or redo
has the op `{type: "undo" | "redo", target_seq}` and a `patch`.

**Where people are.**

```ts
type WriterPresence = {
  // anchor and head as in TextPresence, each a place in a paragraph as it
  // was after change `seq`. null before the first report.
  cursor: { anchor: WriterPos; head: WriterPos; seq: number } | null;
};
type WriterPos = { block: BlockId; at: number };
```

Pictures can be seen and deleted, not yet put in.

**History.** The `type` of an entry is the op's type (`batch` for a
batch); `added` and `removed` count the text its `text` ops put in and
took out. Changes by one author that follow each other with less than
60 s between them, and with no one else's change in between, are one
entry, whatever their types: `from_seq` to `seq`, `at` and `type` of the
newest, the counts summed.

### Presentations (kind `slides`)

A presentation is a list of slides; a slide is a list of shapes in drawing
order. Slides and shapes have ids and a change names what it changes, so
nothing is moved through earlier changes: of two changes to the same
thing, the later one in the server's order stands. The server keeps the
presentation as the desktop application's model and the file it came
from, so what a client does not show or change (animations, transitions,
charts, masters) is still in the file that is downloaded.

| Method | Params | Result |
|---|---|---|
| `slides.info` | `{doc, version?}` | `{info: SlidesInfo}` |
| `slides.read` | `{doc, from?, limit?, version?}` | `{seq, total, slides: SlideView[]}` |

```ts
type SlideId = number;   // stays with the slide while slides move
type ShapeId = number;   // unique among the shapes of one slide; above 0

type SlidesInfo = {
  id: string;
  title: string;
  seq: number;
  size: { width: number; height: number };   // of every slide, CSS pixels
                                              // (96 to the inch)
  slides: SlideId[];                          // in order
  layouts: { id: number; name: string }[];    // what a new slide can take
};

type SlideView = {
  id: SlideId;
  hidden?: true;         // left out of a show
  layout?: number;       // SlidesInfo.layouts[].id
  notes: string;         // speaker notes, "\n" between paragraphs
  background: Fill | null;   // null is white
  inherited: ShapeView[];    // what the layout and the master draw behind
                             // the slide's own shapes; shown, never changed
  shapes: ShapeView[];   // the slide's own, in drawing order
};

type ShapeView = {
  id: ShapeId;           // 0 in `inherited`
  kind: "shape" | "line" | "picture" | "table" | "chart" | "other";
  placeholder?: "title" | "body" | "footer" | "other";
  group?: number;        // shapes of one group on a slide carry the same
                         // number; it may be another one after a reload
  x: number; y: number; w: number; h: number;   // CSS pixels, before turning
  rot?: number;          // degrees clockwise about the centre
  flip_h?: true; flip_v?: true;
  paths?: ShapePath[];   // the outline, in the shape's own box (0..w, 0..h);
                         // absent: the box itself
  fill?: Fill;           // absent: none
  line?: Stroke;         // absent: none
  text?: TextBody;       // for a shape that takes text
  picture?: { media: string; crop?: [number, number, number, number] };
                         // shares cut off left, top, right, bottom
  table?: TableGrid;
  label?: string;        // for "chart" and "other": what it is, in English
};

type ShapePath = {
  d: string;             // SVG path data
  fill: boolean;         // painted with the shape's fill
  stroke: boolean;       // drawn with the shape's line
  shade?: "darken" | "darken_less" | "lighten" | "lighten_less";
                         // a client draws it when present; this server
                         // does not send it yet
};

type Color = string;     // "#rrggbb" or "#rrggbbaa"
type Fill =
  | { type: "solid"; color: Color }
  | { type: "gradient"; angle: number; stops: { at: number; color: Color }[] }
                         // angle in degrees clockwise from left-to-right;
                         // at from 0 to 1; a gradient of another form
                         // comes as this one
  | { type: "picture"; media: string };
type Stroke = {
  color: Color;
  width: number;         // CSS pixels
  dash?: "dash" | "dot" | "dash_dot";
  head?: ArrowHead; tail?: ArrowHead;   // at the start and at the end
};
type ArrowHead = "triangle" | "arrow" | "stealth" | "diamond" | "oval";

type TextBody = {
  box?: { x: number; y: number; w: number; h: number };   // where the text
                         // goes inside the shape's box; absent: all of it
  insets: [number, number, number, number];   // left, top, right, bottom
  anchor: "top" | "middle" | "bottom";
  wrap: boolean;         // lines break at the box's width
  scale?: number;        // every size is multiplied by it ("shrink on
                         // overflow"), when not 1
  vertical?: true;       // lines run top to bottom; a client may show such
                         // text horizontally
  paras: SlidePara[];    // at least one
};

type SlidePara = {
  align: "left" | "center" | "right" | "justify";
  level: number;         // 0 to 8
  list?: "bullet" | "number";
  mark?: string;         // the bullet or number as it shows ("•", "2.")
  margin: number;        // left edge of the text, CSS pixels
  indent: number;        // of the first line against it; negative when the
                         // mark hangs
  line?: number;         // line height as a multiple of the font's
  before?: number; after?: number;   // space, CSS pixels
  spans: SlideSpan[];    // empty for an empty paragraph
  end_size: number;      // points: the height of an empty paragraph's line
};

type SlideSpan = {
  t: string;             // a line break inside the paragraph is a span of
                         // its own whose t is "\n"
  size: number;          // points
  b?: true; i?: true; u?: true; s?: true;
  va?: "sup" | "sub";
  color: Color;
  bg?: Color;
  font?: string;
  link?: string;         // http:, https: or mailto:
};

type TableGrid = {
  cols: number[];        // widths, CSS pixels
  rows: {
    height: number;
    cells: {
      span?: number; row_span?: number;
      covered?: true;    // under a neighbour that spans
      fill?: Fill;
      borders?: [Stroke | null, Stroke | null, Stroke | null, Stroke | null];
                         // top, right, bottom, left
      text: TextBody;
    }[];
  }[];
};
```

- `slides.read` answers the slides from index `from` (default 0), at most
  `limit` (default 20, at most 100), each whole. A client reads page after
  page until it has `total`; a page with another `seq` than the first:
  start again. With `version`, both methods answer from that saved
  version.
- A picture is fetched as in a Word document
  (`GET /api/docs/{id}/media/{media}`).
- The server makes the outline of every preset shape and custom geometry
  as path data, so a client needs no table of shapes. A client draws the
  paths in order, scaled with the shape, and the text over them. While a
  shape it resized is unanswered it stretches the paths it has.
- Charts, diagrams, embedded objects and media are `chart` or `other`: a
  client shows a labelled box. They can be moved, resized and deleted.

```ts
type SlidesOp =
  | { type: "add_slide"; id: SlideId; after: SlideId | null; layout?: number }
  | { type: "duplicate_slide"; slide: SlideId; id: SlideId }
  | { type: "delete_slides"; slides: SlideId[] }
  | { type: "move_slides"; slides: SlideId[]; after: SlideId | null }
  | { type: "set_slide"; slide: SlideId; hidden?: boolean; notes?: string;
      layout?: number; background?: { type: "solid"; color: Color } | null }
  | { type: "add_shape"; slide: SlideId; id: ShapeId; shape: NewShape }
  | { type: "duplicate_shapes"; slide: SlideId; shapes: ShapeId[]; ids: ShapeId[];
      to?: SlideId; dx: number; dy: number }
  | { type: "set_shapes"; slide: SlideId; shapes: ShapeSet[] }
  | { type: "delete_shapes"; slide: SlideId; shapes: ShapeId[] }
  | { type: "order"; slide: SlideId; shapes: ShapeId[];
      to: "front" | "back" | "forward" | "backward" }
  | { type: "set_text"; slide: SlideId; shape: ShapeId;
      cell?: { row: number; col: number }; paras: ParaSet[] }
  | { type: "batch"; ops: SlidesOp[] };   // 1 to 500, no batch inside

type NewShape = {
  kind: "text" | "rect" | "round_rect" | "ellipse" | "triangle" | "right_arrow" | "line";
  x: number; y: number; w: number; h: number;
  text?: string;         // "\n" between paragraphs
};

type ShapeSet = {        // fields present are set
  id: ShapeId;
  x?: number; y?: number; w?: number; h?: number;
  rot?: number; flip_h?: boolean; flip_v?: boolean;
  fill?: { type: "solid"; color: Color } | null;
  line?: { color: Color; width: number } | null;
};

type ParaSet = {
  align?: "left" | "center" | "right" | "justify";
  level?: number;
  list?: "bullet" | "number" | null;
  spans: SpanSet[];
};
type SpanSet = {
  t: string;
  size?: number; b?: boolean; i?: boolean; u?: boolean; s?: boolean;
  va?: "sup" | "sub" | null; color?: Color; bg?: Color | null;
  font?: string; link?: string | null;
};
```

- **Ids of new things are the client's**: a whole number from 1,048,576 to
  2,147,483,647, picked at random. One in use (among the slides of the
  presentation, or among the shapes of the slide) is `id_taken`; one
  outside the range is `bad_id`. The placeholders a new slide gets from
  its layout have ids the server makes; a client learns them from the
  change's patch.
- `add_slide` puts a new slide after `after` (null: first) with the
  placeholders of its layout (default: the layout of the slide before it,
  or the first). `duplicate_slide` puts a copy right after the slide, its
  shapes keeping their ids. `move_slides` puts the slides named, in their
  present order, after `after`, which is not one of them (`out_of_range`).
  An `after` that is gone is `conflict`, in every change that has one. A
  presentation may have no slide, and at most 2,000.
- `set_slide`: `notes` are at most 100,000 units (`too_large`); `layout`
  changes the layout the way the desktop application
  does (placeholders are matched, their text stays); `background` null
  gives the slide its layout's background again.
- `add_shape`: a text box (kind `text`; in the views it is a `shape`) or
  one of the shapes named, looking the
  way the desktop application makes a new one on that slide, on top of
  the others. Sizes are at least 1 pixel (a line may have a width or a
  height of 0); a shape lies within 10 slide widths of the slide
  (`out_of_range`). A slide has at most 2,000 shapes (`too_large`).
- `duplicate_shapes` copies shapes, to the same slide or to `to`, moved by
  `dx`, `dy`, on top of the others; `ids` are the copies' ids, one for
  each of `shapes`. Shapes of one group that are all named stay a group.
  Copies to another slide are new shapes there, with the look they had
  (a chart or a diagram cannot be copied that way: `wrong_shape`).
- `set_shapes` moves, resizes, turns and paints shapes (1 to 500). A
  picture or table takes no `fill` or `line`, and a table no turn or flip
  (`wrong_shape`). A client
  moves and resizes the shapes of a group together.
- `order` moves the shapes named within the drawing order of the slide's
  own shapes.
- `set_text` replaces the whole text of a shape (or of one table cell):
  1 to 2,000 paragraphs and at most 100,000 units. A field that is absent
  keeps what the text had: the server finds what stayed (the longest
  common start and end of the old and new text of the shape), keeps the
  runs and paragraphs of those parts as they are, and gives new text the
  look of the text before it (in an empty shape: of its paragraph's
  level); fields that are present are then set on their spans and
  paragraphs. Old and new text are compared as their characters with one
  paragraph mark between paragraphs. A `level` that is the paragraph's own
  changes nothing; another one gives the paragraph that level's looks
  where it has none of its own. A shape that takes no text is
  `wrong_shape`. No `\r`, no
  U+0000 (`bad_text`).
- `batch` applies its members in order as one change (one `seq`, one
  undo step); if any member fails, none is applied and the answer is that
  member's error. A later member may name what an earlier one made.
- A change that names a slide or shape which is gone: `set_shapes`,
  `delete_shapes`, `delete_slides`, `move_slides` and `order` leave it out
  (and are still a change when nothing is left); any other is `conflict`.
  `base_seq` is checked (not above `seq`) and otherwise not used.
- A number that is not finite, a size or a place outside what is allowed:
  `out_of_range`. More slides, shapes, paragraphs or units than allowed:
  `too_large`. A list that may not be empty and is: `-32602`. A change
  that changes nothing (a move by nothing) is still a change with a `seq`,
  but makes no undo step.
- New `data.reason`s: `wrong_shape`.

**What was applied.** `op.applied` carries the op as applied and

```ts
type SlidesPatch = {
  order?: SlideId[];     // present when slides were added, removed or
                         // moved: all of them, in order
  slides?: SlideView[];  // slides that are new, or changed in more than
                         // their own shapes: whole
  shapes?: {             // for slides not in `slides`
    slide: SlideId;
    set: ShapeView[];    // shapes that are new or changed
    order?: ShapeId[];   // present when shapes were added, removed or
                         // moved in the drawing order: the slide's own
                         // shapes, all of them; one not in it is gone
  }[];
};
```

**Undo and redo** are the server's (`op.undo`, `op.redo`). One `op.apply`
is one step; a `set_text` joins the step before it when that is a
`set_text` of the same shape (and cell) by the same caller less than 2 s
old. Undo makes the shapes and slide settings the step changed as they
were before, puts back what it took away and takes away what it made. It
answers `conflict`, and the step leaves the list, when someone else has
since changed one of those shapes (or, for a step that added, removed or
moved slides, the list of slides).

**Where people are.**

```ts
type SlidesPresence = {
  slide: SlideId | null;   // the slide being looked at
  shapes: ShapeId[];       // selected on it
  editing: ShapeId | null; // the one whose text is being typed in
};
```

**History.** The `type` of an entry is the op's type. Entries are joined
as in a Word document.

### Versions and history

| Method | Params | Result |
|---|---|---|
| `version.list` | `{doc}` | `{versions: Version[]}` newest first |
| `version.create` | `{doc, name}` | `{version: Version}` |
| `version.restore` | `{doc, version}` | `{seq}` |
| `history.list` | `{doc, before_seq?, limit?}` | `{entries: HistoryEntry[], more: boolean}` newest first |

```ts
type Version = {
  id: string;
  seq: number;                  // the change it was taken after
  name: string;                 // "" for automatic ones
  kind: "named" | "auto" | "before_restore";
  created_at: number;
  by: { name: string; kind: "person" | "ai" } | null;   // null for automatic ones
  size: number;                 // bytes of the file
};

type HistoryEntry = {
  seq: number;                  // of the newest change the entry stands for
  from_seq?: number;            // of the oldest, when it stands for more than one
  at: number;
  by: { id: string; name: string; color: string; kind: "person" | "ai" };
  type: Op["type"] | "undo" | "redo" | "restore";
  sheet_name: string | null;
  range: string | null;         // "B2:D9", "3:5", "C:C" as the sheet was then
  cells: number;                // how many cells it touched, 0 when that makes no sense
  detail: string | null;        // a sheet's new name, a version's name
  added?: number;               // text documents: UTF-16 units put in ...
  removed?: number;             // ... and taken out
};
```

- A version is a full file of the document's kind (.xlsx, .md, .docx)
  holding the state at that moment. `named` ones are made by
  `version.create`; `auto` ones by the server (after every 200 changes of
  a sheet, 400 of a text document or 300 of a Word document, and when the
  last person leaves a changed document);
  `before_restore` ones just before a restore.
- `version.restore` first saves the current state as a `before_restore`
  version, then makes the document equal to the chosen one. It is a change
  with its own `seq`, appears in the history, and deletes nothing: the
  history and all versions stay. Everyone in the document gets
  `doc.reset`. In a Word document the undo lists are emptied.
- `history.list` answers at most `limit` entries (default 50, at most 200)
  with `seq` below `before_seq`. For the next page a client passes the
  `from_seq` of the last entry it got, or its `seq` when it has none.
- In a text document, `sheet_name` and `range` are null and `cells` is 0.
  Edits by one author that follow each other with less than 60 s between
  them, and with no one else's change in between, are answered as one
  entry: `from_seq` to `seq`, `at` of the newest, `added` and `removed`
  summed.
- In a Word document likewise (`sheet_name` and `range` null, `cells` 0);
  see "Word documents" for the entries.

### AI access tokens

| Method | Params | Result |
|---|---|---|
| `token.list` | `{doc}` | `{tokens: TokenInfo[]}` newest first |
| `token.create` | `{doc, name, scope}` | `{token: TokenInfo, secret: string}` |
| `token.revoke` | `{doc, token}` | `{}` |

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

The owner sees and may revoke every token of the document; another account
with `edit` sees and may revoke only the ones it made (someone else's is
`not_found` to it). A token works only
while the account that made it is enabled and could still do the same
itself: `view` or more for a `read` token, `edit` or more for an `edit`
token. Tokens made before there were accounts count as the owner's.

## 5. Notifications (WebSocket, server to client)

Sent to every connection that has joined the document, except
`access.changed`, which goes only to the connections it is about.

| Method | Params |
|---|---|
| `op.applied` | `{doc, seq, op_id, by: User, op: AppliedOp, patch?: Patch \| WriterPatch \| SlidesPatch}` |
| `cells.updated` | `{doc, seq, patch: Patch}` |
| `presence.changed` | `{doc, presence: Presence}` |
| `users.changed` | `{doc, users: Presence[]}` |
| `doc.renamed` | `{doc, title}` |
| `doc.reset` | `{doc, seq, by: User, info?: WorkbookInfo}` |
| `versions.changed` | `{doc}` |
| `access.changed` | `{doc, role: Role \| null}` |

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
  joins again (in a text document it may ask `text.changes` instead).
  `patch` comes with a sheet's change (a `Patch`) and with a Word
  document's (a `WriterPatch`, section 4), never with a text document's.
- `cells.updated` is sent for sheets only.
- `patch.cells` lists every cell whose content, display or style the change
  altered, already moved and recalculated as far as the server knows at that
  moment. When more than 5,000 cells changed, or rows or columns moved, the
  sheet id is in `reload` instead and the client reads its visible range
  again.
- Formulas are recalculated off the room's thread. Their new results come in
  `cells.updated`, whose `seq` is the change they belong to. A client applies
  its `patch` exactly like the one in `op.applied`.
- `presence.changed` is not sent back to the connection that reported it.
- `doc.reset`: the client drops what it holds of the document (cells and
  styles, or the text and its own unanswered edits, or the blocks and its
  own unanswered changes) and reads again. `info` comes with a sheet only.
- `access.changed`: the caller's role on the document is now `role`. With
  `null` the server has already taken the connection out of the document;
  the client says so and goes back to its list.

## 6. What a client does (normative for the React client)

0. `auth.me` over `/rpc`. With `setup`: the page that makes the first
   account. With neither `account` nor `guest`: the sign-in page, or on
   `/s/{secret}` what `share.peek` allows (a name card for a guest, with a
   way to sign in instead). With `must_change_password`: the page that
   changes it. On `/s/{secret}` with a session: `share.open` (an account)
   or `auth.guest` with the secret (a guest), then on to the document.
1. Open the WebSocket, `session.hello`, `session.join`, then `sheet.cells`
   for the visible range plus a margin. With the role `view` the client
   offers nothing that changes the document.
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

Steps 1 to 5 above are for a sheet. In a text document:

1. `session.join`, then `text.read`. Notifications that arrive in between
   are kept and those with a `seq` above the one `text.read` answered are
   applied after it, in order.
2. At most one `op.apply` is unanswered at a time. What the person types
   meanwhile is joined into one waiting op, and the text on screen is the
   server's text with the unanswered op and the waiting op applied.
3. On `op.applied` from someone else: move it through the unanswered op and
   the waiting op (and those through it), apply the result to the text on
   screen, and move the caret, the others' carets and the undo list with
   it.
4. On its own `op.applied` (told by `op_id`): the unanswered op is done; the
   waiting op, if any, is sent with that `seq` as `base_seq`. The answer to
   `op.apply` itself carries nothing more and may come before or after.
5. On an error answer to `op.apply`: the text on screen no longer follows
   from the server's. Drop the unanswered and the waiting op, read the text
   again, and say that the last edits were not saved.
6. On a lost connection: reconnect, `session.hello`, `session.join`, then
   `text.changes` from the last `seq` applied, and apply them as in step 3
   (the client's own unanswered op may be among them: step 4). If it was
   not, send it again as it stands now, with the same `op_id` and the last
   `seq` applied as `base_seq`. If catching up fails (`conflict`, or more
   than 5,000 changes behind), do as in step 5.
7. Remote changes are not applied to the text field while the person is in
   the middle of composing with an input method: they wait until the
   composition ends.

### A Word document

1. After `session.join` the client asks `writer.info` and reads all
   blocks with `writer.blocks`. Notifications that arrive meanwhile are
   kept and, once the blocks are there, those with a `seq` above the one
   the blocks came with are applied in order.
2. The client keeps two things apart: **the server's document**, the
   blocks exactly as the server has them after the last change the client
   applied, and **its own changes** the server has not answered yet, in
   order. What it shows is the server's document with its own changes
   made on top, by its own rules for how new text looks (the exact views
   come with the answer). It never changes the server's document except
   by a `patch`.
3. At most one change of its own is unanswered at a time. What the person
   does meanwhile waits in a list, in order (consecutive `text` ops in one
   paragraph are joined into one, as in a text document). Return in an
   empty list paragraph, and Backspace at the start of a list paragraph,
   take the paragraph out of its list (`para` with `list: null`). When the
   unanswered change is answered, the waiting ones are sent as one change
   (a `batch` when there are several) with `base_seq` the `seq` the client
   has applied up to. Ids of the cells of a new table are the server's: a
   client lets the person type in a table it made only once the answer
   has brought them.
4. A change of someone else arrives as `op.applied` with a `patch`. The
   client
   - moves its own changes, the unanswered one and then the waiting ones
     as one sequence, through the arriving change by the rules the server
     has ("Moving a change through earlier ones", the arriving change
     being `L`). What it needs of `L` is in the notification and in the
     server's document as it was before: the members of the op as
     applied, the ids in `patch.removed`, the length a joined paragraph
     had. An undo or redo counts as having changed every block of its
     patch (rule 3);
   - applies the patch to the server's document: a view replaces the
     block of its id, the entries of `placed` are done in order, then
     `removed`;
   - shows the server's document with its moved changes on top.

   When moving ends in `conflict`, the waiting changes are dropped and
   the person is told that the last change was not taken; the unanswered
   one is no longer shown, and its answer (a `conflict`, by the same
   rules) is awaited as usual. The person's caret and the carets of
   others move with the text edits; a caret in a block that went away is
   put at the start of the block after it.
5. Its own change comes back as `op.applied` with the same `op_id`. The
   client applies the patch to the server's document, takes the change
   off its list and shows the server's document with the waiting changes
   on top: that is how text it formatted by its own guess, and ids the
   server made, become exact.
6. An `op.apply` answered `conflict` (or any other error): the client
   drops what was unanswered and waiting, shows the server's document,
   and tells the person that the last change was not taken. It need not
   read anything again.
7. Before `op.undo` or `op.redo` the client sends what is waiting and
   lets it be answered. It applies the undo from its `op.applied` like
   any other change, and puts the caret at the first place where a block
   it changed differs from before.
8. While the connection is lost the editor takes no input. When it is
   back the client joins again. If the document's `seq` in the answer is
   the last one the client applied, nothing was missed: it sends an
   unanswered change again (same `op_id` and `base_seq`) and goes on.
   Otherwise it sends the unanswered change again all the same, drops the
   waiting ones (and tells the person if there were any), and reads the
   document again as in step 1: there is no call for the changes it
   missed.
9. While the person composes with an input method, changes of others wait
   and are applied in order when the composition ends.
10. `doc.reset`: the client drops its own changes, reads the document
    again as in step 1, and tells the person if a change was lost.

### A presentation

1. After `session.join`: `slides.info`, then `slides.read` until every
   slide is there; notifications kept meanwhile and applied as for a Word
   document.
2. As for a Word document the client keeps **the server's presentation**,
   changed only by patches, apart from **its own changes** the server has
   not answered, and shows the one with the others made on top by its own
   rules. Nothing is moved: an own change that names a slide or shape the
   server's presentation no longer has is left out of what is shown (the
   server will leave it out or answer `conflict`).
3. A change is shown at once and sent with `op.apply`; at most one is
   unanswered, the others wait in order and are sent one by one. Moving
   or resizing by dragging is one `set_shapes` when the drag ends.
4. While the person types in a shape the client keeps the text as a
   waiting `set_text` of that shape (one: the newest replaces it) and
   sends it when they have stopped for 400 ms, when they leave the shape,
   and before any other change.
5. `op.applied`, its own or someone else's: the client applies the patch
   to the server's presentation (`order`; whole slides; shapes replaced
   or added by id, and the drawing order), takes its own change off the
   list when it was the unanswered one, and shows the result with what
   still waits on top. A shape the person has selected that is gone is
   deselected; a slide being looked at that is gone: the one that took
   its place.
6. `conflict` or another error: drop what was unanswered and waiting,
   show the server's presentation, tell the person.
7. Others are shown where they are: their colour on the thumbnails of
   the slides they look at, a frame in their colour around the shapes
   they have selected, and their name on a shape they type in. Before
   the person starts typing in a shape someone else types in, the client
   says so: of two people typing in one shape, the text sent last stands.
8. Undo and redo: send what is waiting first, then `op.undo`/`op.redo`.
9. Lost connection: no input meanwhile; join again, send an unanswered
   change again with its `op_id`; when the `seq` in the answer is not the
   last one applied, read everything again.
10. A slide show is the client's: every slide scaled to the screen, hidden
    ones left out, forward and back by key, click and swipe. Animations
    and transitions are not played.

## 7. Storage (normative for the server)

PostgreSQL. A change is written to the `ops` table before `op.apply`
answers. The current state of a document is its latest stored file (a
version, or the upload it started from; an .xlsx, an .md, a .docx or a
.pptx by its kind)
plus every later change applied in `seq` order; loading a document this
way must give exactly the state the room had, cell for cell or character
for character, and a test proves it for each kind.

A Word document's stored file is a .docx. With each of its versions the
server stores the ids of the blocks in it, in document order, and the
number its next id starts from; a block of a first upload gets its id by
counting. An undo or redo is stored as the `seq` it takes back, and a
document is loaded from the newest version that no later undo or redo
reaches back past, as for a sheet. Loading must give the blocks, ids and
views the room had; a test proves it. Automatic versions: every 300
changes and when the last person leaves.

A presentation's stored file is a .pptx. The ids of its slides and shapes
are kept through saving and loading, in the file where it can hold them
and beside each version where it cannot; a shape or slide of a first
upload without an id gets one by counting. Undo, redo and loading as for
a Word document; a test proves that loading gives the slides, ids and
views the room had. Automatic versions: every 200 changes and when the
last person leaves.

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
A token belongs to one document, so tools take no document argument, and
`tools/list` answers the tools of that document's kind. `initialize` says
in `instructions` what kind of document the token is for and its title.

For a `sheet`:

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

For a `markdown` document. The names and arguments are those of the
desktop application's Markdown tools, without the ones that need a
selection:

| Tool | Scope | Arguments |
|---|---|---|
| `read_document` | read | `start_line?` (from 1; default 1), `max_lines?` (default 400, at most 2,000) |
| `get_outline` | read | none |
| `search_document` | read | `query`, `regex?`, `case_sensitive?` |
| `insert_text` | edit | `text`, `position` (`"start"`, `"end"` or `"line"`), `line?` (with `"line"`: the text goes in before this line) |
| `replace_lines` | edit | `start_line`, `end_line` (inclusive), `text` (`""` deletes the lines) |
| `find_and_replace` | edit | `find`, `replace`, `regex?`, `case_sensitive?`, `all?` (default false: exactly one match must exist), `limit?` |
| `list_versions` | read | none |
| `save_version` | edit | `name` |

- Lines are counted from 1. `read_document` answers the lines with their
  numbers, how many lines the document has, and whether more follow.
  `get_outline` answers the headings with their level and line.
  `search_document` answers at most 200 matching lines with their numbers.
- A tool that changes the text reads it and writes it inside the room at
  one moment, as one `edit` op holding only what differs, so it goes
  through the same path as a person's typing: it gets a `seq`, is stored
  and is sent as `op.applied` with `by.kind = "ai"`. People who are typing
  at that moment keep what they typed.
- The answer to a changing tool says what it did in a line (how many lines
  or matches) so that the model need not read the document again to check.

Kind `writer`: the desktop application's Word tools, with the same names,
descriptions and arguments as its catalogue (`aster-tools`) minus the
`document` argument: `read_word`, `get_outline`, `search_document`,
`insert_paragraphs`, `replace_paragraphs`, `delete_blocks`,
`find_and_replace`, `format_text`, `edit_table`, and `list_versions`,
`save_version`. Blocks are numbered from 1 in the order of the body, a
table counting as one. Each call that changes the document is one change
(one undo step of the token's own list, one history entry). Where the
catalogue's description speaks of something this server does not do
(recording tracked changes, a selection), the server says what it does
instead.

Kind `slides`: the desktop application's presentation tools from its
catalogue, minus the `document` argument: `read_slides`, `get_outline`,
`search_document`, `add_slide`, `edit_slides`, `set_slide_text`,
`format_slide_text`, `add_shape`, `move_shape`, `delete_shape`,
`set_table_cells`, and `list_versions`, `save_version`. Slides are
numbered from 1; shapes are named by the handles `read_slides` gives. The
same holds as for a Word document: one call is one change, and where a
description speaks of what this server does not do, it says what it does.
