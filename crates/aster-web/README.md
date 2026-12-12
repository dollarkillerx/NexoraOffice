# aster-web

The server of Aster Office Web: spreadsheets that several people edit at
once, over JSON-RPC on a WebSocket, with an MCP endpoint for AI clients,
PostgreSQL for storage and the built browser client served from the same
binary. It reuses the model crates of the desktop application
(`aster-sheets`, `aster-calc`, `aster-ooxml`), so a workbook reads, calculates
and saves exactly as it does there.

The contract with the client is `api/protocol.md` (with `api/examples.json`,
which the tests check the Rust types against). This file is about the server.

## Running it

You need a PostgreSQL (any recent version). With Apple's `container` tool:

```sh
container run -d --name aster-pg -p 5432:5432 \
  -e POSTGRES_PASSWORD=change-me -e POSTGRES_DB=aster postgres:18
export DATABASE_URL=postgres://postgres:change-me@127.0.0.1:5432/aster
cargo run --release -p aster-web -- --listen 127.0.0.1:8787
```

Any other PostgreSQL works the same; only `DATABASE_URL` changes. There is no
TLS to the database (this version is meant for a trusted network or the same
machine).

| Option | |
|---|---|
| `--listen <addr>` | where to listen, default `127.0.0.1:8787` |
| `--static-dir <dir>` | serve the client from this folder instead of the copy inside the binary |
| `--allow-origin <origin>` | let pages of this origin call the server (repeatable), e.g. `http://localhost:5173` for the Vite dev server |
| `--schema <name>` | keep the tables in this PostgreSQL schema instead of the default one (several servers or tests can share a database) |
| `--allow-host <host[:port]>` | also answer requests whose `Host` header is this name (repeatable), for a proxy or a domain. Without it only the listening address answers: on a loopback address the names `localhost`, `127.0.0.1` and `[::1]` with the listening port; on another address that address with its port; on `0.0.0.0` or `[::]` (the machine's addresses are not known) the loopback names. Any other `Host`, or none, gets 403. This stops DNS rebinding |
| `--memory` | no database: everything lives in memory and is lost at exit. For trying it out |

The tables are created at start from the files in `migrations/`, applied in
order by a small runner (`schema_migrations` says which ran; an advisory lock
keeps two servers starting together from running one twice). If the database
cannot be reached the server prints one line and exits with status 1.

Stop it with Ctrl-C. Every change is already stored when it is answered, so
nothing is lost whenever it stops.

## The client

`build.rs` embeds `client/dist` into the binary when that folder exists
(build the client first: `npm run build` in `client/`); otherwise the server
serves one small "client not built" page. `--static-dir` overrides both.

## Connecting an AI client

Make a token for a workbook (the client's workbook menu does this, or call
`token.create`), then:

```sh
claude mcp add --transport http aster http://127.0.0.1:8787/mcp \
  --header "Authorization: Bearer ast_<the token>"
```

The token is shown once. The server keeps only its SHA-256. A token belongs
to one workbook and is `read` or `edit`. Its tools are `workbook_info`,
`read_sheet`, `write_cells`, `format_cells`, `add_sheet`, `list_versions` and
`save_version`. Its changes are numbered, stored and shown to everyone like a
person's, under the token's name with `kind: "ai"`, and a person can restore
an earlier version to take them back. A formula that could reach outside the
workbook (`WEBSERVICE`, external links) is refused for tokens, not for
people. Every call is counted on the token.

## How it works

### Rooms

One tokio task per open workbook. It is loaded when someone first needs it
and dropped 120 seconds after the last connection has left and no
calculation is outstanding. Everything that changes the workbook, from a
person or an AI token, goes through the room's one queue, so there is one
order: the order of `seq`.

A change is applied (`Book::apply`), then **written to the `ops` table**, and
only then is it announced to the room (`op.applied`) and answered to the
caller. If the write fails the room is thrown away and loaded again from the
database, so a room never runs ahead of what is stored.

Formulas are calculated on a thread of the room's own: the room sends it what
changed, it sends results back as `cells.updated`. A result that belongs to
an older generation (rows were inserted since) is dropped. A formula that the
engine cannot read, or that refers to its own cell (the engine gives up on
the whole workbook for such a formula), is refused when it is typed, with
`invalid_op` reason `bad_formula`.

Each connection has a bounded queue of outgoing messages (512). When it is
full the connection is cut and the client joins again. A connection that
sends more than 200 messages a second for a few seconds is cut. A WebSocket
that sends garbage gets a JSON-RPC error and stays open.

### Storage and replay

Storage is one interface (`store::Storage`) with two implementations, in
memory (`MemoryStore`, for the tests and `--memory`) and PostgreSQL
(`pg::PgStore`, plain SQL through sqlx, no compile-time query checking).

| Table | |
|---|---|
| `workbooks` | id, title, `seq` (the number of the last change), times in ms |
| `ops` | one row per change: `seq`, `op_id` (unique per workbook, so a change sent again is recognised), who, when, the `record` as `jsonb` (what replays it), a `note` for the history, and `target_seq` / `ref_version` for undo, redo and restore |
| `versions` | a full .xlsx (`bytea`) with its `seq`, kind (`origin`, `named`, `auto`, `before_restore`) and the sheet ids it had |
| `tokens` | scope, SHA-256 of the secret, counters, revoked flag |

The state of a workbook is **the latest stored .xlsx plus the changes after
it**. There is one function, `Book::apply`, for a change that has just
arrived and for one read back from the table; it takes no clock and no random
numbers (the time a change was made is stored with it, and a date typed
without a year takes its year from that time; stored changes are the
*resolved* ones, already moved past rows inserted since the author's
`base_seq`). `tests/replay.rs` runs 700 seeded random changes of every kind
(four seeds, and once on PostgreSQL), drops the room, loads it again, and
compares every cell, style, size and sheet name; the same state is also
saved to .xlsx and read back and compared.

The file the load starts from is the newest version that no later undo or
redo reaches back past; the file the workbook started from always qualifies.

Sheet ids are a stable counter stored with each version, never reused. The
file keeps everything the server does not show (charts, pictures,
conditional formats, validation, defined names, other sheets' parts): saving
goes through `aster-ooxml`'s `save`, which rewrites only the parts that
changed.

### Versions and history

An automatic version is taken after every 200 changes and when the last
person leaves a changed workbook (or the room is dropped with changes since
the last version). The newest 20 automatic versions are kept, plus any a
`restore` refers to; named versions and the ones kept before a restore stay
forever. A version is a plain .xlsx, loadable at any time, whatever the code
looked like when it was made. Restoring first saves the current state as
`before_restore`, then makes the workbook equal to the chosen version as a
change of its own; the history and all versions stay.

### Undo and redo

Per caller, **in memory**. They are lost when the room is dropped or the
server restarts (the history in the database is not lost). An undo is a
change of its own, stored as such, that names the change it takes back; it
answers `conflict` when someone changed what it would put back.

### Presence

In memory only. A user's id is a hash of the `client_id` (the id other people
see cannot be used to speak as them); the usual colour is one of 12 fixed
colours chosen from the id (`session.hello` answers it). Inside a room every
present member has a colour of their own while the palette lasts: the usual
one if free, else the first free palette colour, kept until they leave. Tokens
and HTTP callers that change something follow the same rule, so `by.color` in
`op.applied`, `workbook.reset`, `users` and the stored history is the room's
colour.

## What is deliberately missing

- **Accounts.** A person is a `client_id` the browser makes up and a display
  name; anyone who can reach the server can read and change every workbook.
  Run it on a trusted network or behind something that authenticates.
- **HTTPS.** Put a reverse proxy in front. (`Origin` is checked against the
  `Host` header, so the proxy must pass `Host` on, and the domain must be
  given with `--allow-host`.)
- **More than one server process.** Rooms live in the process; two processes
  on one database would each have their own room for the same workbook.
- **Approval of AI edits.** A token with `edit` writes at once; undo is a
  person restoring a version.
- **Undo that survives a restart.**
- Cell comments, filters, tables, charts and pictures are kept in the file
  but not shown or edited.

## Known limits of this version

- A cell that is empty and formatted in a way that shows nothing (bold, a
  number format) is not kept in an .xlsx, as in Excel: a room loaded again
  from a saved version has lost that format of an empty cell, while the room
  that was live still has it.
- `SheetMeta.rows` and `cols` only grow while a room is open; they are exact
  again after it is loaded.
- Whole-row and whole-column formats are not visible to the client (they are
  kept and saved).
- A request over 4 MiB on `/ws` between 4 and 8 MiB is answered with
  `too_large`; over 8 MiB the transport closes the connection.

## Tests

```sh
cargo test -p aster-web                       # without a database: PostgreSQL tests print "skipped"
ASTER_WEB_TEST_DATABASE_URL=postgres://... cargo test -p aster-web
```

The PostgreSQL tests each use a schema of their own and drop it afterwards;
point `ASTER_WEB_TEST_DATABASE_URL` at a throwaway database, never at the one
in use.
