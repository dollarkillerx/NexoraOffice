-- Aster Office Web: accounts, sessions and sharing. Rows that exist before
-- this file ran (workbooks and tokens of the first version) keep working:
-- they have no owner and no maker until the first account is made, which
-- takes every workbook that has no owner.

create table accounts (
    id                   text primary key,
    username             text not null,
    display_name         text not null,
    password_hash        text not null,
    admin                boolean not null default false,
    disabled             boolean not null default false,
    must_change_password boolean not null default false,
    created_at           bigint not null
);
-- Usernames are stored in lower case: this is what makes "Lin" and "lin"
-- one name.
create unique index accounts_username on accounts (username);

alter table workbooks add column owner_id text references accounts (id);
create index workbooks_owner on workbooks (owner_id) where owner_id is not null;

alter table tokens add column maker text references accounts (id);

-- Who is signed in. `hash` is the SHA-256 of the cookie's value. A session
-- is an account's (`account_id`) or a guest's (`guest_name`), never both.
create table sessions (
    id          text primary key,
    hash        text not null unique,
    account_id  text references accounts (id) on delete cascade,
    guest_name  text,
    created_at  bigint not null,
    last_seen   bigint not null,
    check ((account_id is null) <> (guest_name is null))
);
create index sessions_account on sessions (account_id) where account_id is not null;
create index sessions_last_seen on sessions (last_seen);

-- A link that gives access to a workbook. The secret is kept readable so
-- that the owner can copy the link again.
create table share_links (
    id          text primary key,
    workbook_id text not null references workbooks (id),
    secret      text not null unique,
    role        text not null check (role in ('edit', 'view')),
    guests      boolean not null,
    created_at  bigint not null,
    opens       bigint not null default 0
);
create index share_links_workbook on share_links (workbook_id);

-- An account that can open a workbook other than its own. `via_link` is the
-- link they came through: revoking the link removes them, while a member
-- added by name (null) stays.
create table members (
    workbook_id text not null references workbooks (id),
    account_id  text not null references accounts (id),
    role        text not null check (role in ('edit', 'view')),
    via_link    text references share_links (id) on delete cascade,
    added_at    bigint not null,
    primary key (workbook_id, account_id)
);
create index members_account on members (account_id);
create index members_link on members (via_link) where via_link is not null;

-- The links a guest session came through.
create table guest_links (
    session_id text not null references sessions (id) on delete cascade,
    link_id    text not null references share_links (id) on delete cascade,
    primary key (session_id, link_id)
);
create index guest_links_link on guest_links (link_id);
