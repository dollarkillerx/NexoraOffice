-- Aster Office Web: the first schema. Times are milliseconds since 1970 UTC
-- in bigint columns, ids are text.

create table workbooks (
    id          text primary key,
    title       text not null,
    seq         bigint not null default 0,
    created_at  bigint not null,
    updated_at  bigint not null
);

-- One row per change, in the order the room accepted them. `record` is what
-- replays the change (see the Rust type `Record`); the other columns are
-- there to be searched or shown.
create table ops (
    workbook_id text not null references workbooks (id),
    seq         bigint not null,
    op_id       text not null,
    user_id     text not null,
    user_name   text not null,
    user_color  text not null,
    user_kind   text not null,
    at          bigint not null,
    record      jsonb not null,
    note        jsonb not null,
    -- for an undo or redo: the seq of the change it points at
    target_seq  bigint,
    -- for a restore: the version the workbook was made equal to
    ref_version text,
    primary key (workbook_id, seq),
    unique (workbook_id, op_id)
);
create index ops_target on ops (workbook_id, target_seq) where target_seq is not null;
create index ops_ref_version on ops (workbook_id, ref_version) where ref_version is not null;

-- A saved .xlsx of a workbook at a seq. The kind `origin` is the file the
-- workbook started from (seq 0, or the upload).
create table versions (
    id          text primary key,
    workbook_id text not null references workbooks (id),
    seq         bigint not null,
    name        text not null,
    kind        text not null,
    created_at  bigint not null,
    by_name     text,
    by_kind     text,
    -- the stable id of each sheet in the file's order, and the next to give
    sheet_ids   jsonb not null,
    next_id     bigint not null,
    size        bigint not null,
    data        bytea not null
);
create index versions_workbook on versions (workbook_id, seq);

create table tokens (
    id           text primary key,
    workbook_id  text not null references workbooks (id),
    name         text not null,
    scope        text not null,
    hash         text not null unique,
    created_at   bigint not null,
    last_used_at bigint,
    calls        bigint not null default 0,
    revoked      boolean not null default false
);
create index tokens_workbook on tokens (workbook_id);
