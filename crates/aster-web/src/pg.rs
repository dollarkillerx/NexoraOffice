//! The PostgreSQL implementation of [`Storage`].
//!
//! Plain SQL through sqlx, no compile-time query checking. The schema comes
//! from the files in `migrations/`, applied in order at start by a small
//! runner (a `schema_migrations` table says which ran; an advisory lock keeps
//! two servers starting together from running one twice).

use std::str::FromStr;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgPool, Row};

use crate::protocol::{Author, DocKind, Grant, Role, Scope, User, UserKind};
use crate::store::{
    AccountPatch, AccountRow, Appended, DocRow, Fut, LinkRow, Listed, MemberRow, Note, OpRow,
    Record, SessionRow, Storage, StoreError, StoreResult, StoredKind, TokenRow, VersionRow,
};

/// SQL built from constants and a checked schema name, never from input.
macro_rules! sql {
    ($($t:tt)*) => {
        sqlx::AssertSqlSafe(format!($($t)*))
    };
}

const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("../migrations/0001_initial.sql")),
    (2, include_str!("../migrations/0002_accounts.sql")),
    (3, include_str!("../migrations/0003_doc_kind.sql")),
    (4, include_str!("../migrations/0004_block_ids.sql")),
    (5, include_str!("../migrations/0005_slide_ids.sql")),
];

/// A number that names the migration lock.
const LOCK_KEY: i64 = 0x4153_5445_5257_4542;

pub struct PgStore {
    pool: PgPool,
}

fn fail(error: sqlx::Error) -> StoreError {
    StoreError(error.to_string())
}

fn bad(what: &str) -> StoreError {
    StoreError(format!("the database holds something unreadable: {what}"))
}

impl PgStore {
    /// Connect and bring the schema up to date. `schema` puts everything in
    /// a schema of its own (the tests do); `None` uses the default one.
    pub async fn connect(url: &str, schema: Option<&str>) -> StoreResult<Self> {
        let options = PgConnectOptions::from_str(url)
            .map_err(|_| StoreError("DATABASE_URL is not a PostgreSQL address".into()))?;
        let search = schema.map(|name| {
            assert!(
                name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "a schema name is plain"
            );
            format!("SET search_path TO \"{name}\"")
        });
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(10))
            .after_connect(move |conn, _| {
                let search = search.clone();
                Box::pin(async move {
                    if let Some(sql) = search {
                        sqlx::query(sqlx::AssertSqlSafe(sql))
                            .execute(&mut *conn)
                            .await?;
                    }
                    Ok(())
                })
            })
            .connect_with(options)
            .await
            .map_err(|e| StoreError(format!("cannot reach the database: {e}")))?;
        if let Some(name) = schema {
            sqlx::query(sql!("create schema if not exists \"{name}\""))
                .execute(&pool)
                .await
                .map_err(fail)?;
        }
        let store = Self { pool };
        store.migrate().await?;
        Ok(store)
    }

    /// Drop the schema of a test.
    pub async fn drop_schema(&self, schema: &str) -> StoreResult<()> {
        sqlx::query(sql!("drop schema if exists \"{schema}\" cascade"))
            .execute(&self.pool)
            .await
            .map_err(fail)?;
        Ok(())
    }

    async fn migrate(&self) -> StoreResult<()> {
        // The lock belongs to one connection: take it, work, give it back.
        let mut conn = self.pool.acquire().await.map_err(fail)?;
        sqlx::query("select pg_advisory_lock($1)")
            .bind(LOCK_KEY)
            .execute(&mut *conn)
            .await
            .map_err(fail)?;
        let result = async {
            sqlx::query(
                "create table if not exists schema_migrations (version bigint primary key, applied_at bigint not null)",
            )
            .execute(&mut *conn)
            .await?;
            for (version, sql) in MIGRATIONS {
                let done = sqlx::query("select 1 from schema_migrations where version = $1")
                    .bind(version)
                    .fetch_optional(&mut *conn)
                    .await?;
                if done.is_some() {
                    continue;
                }
                sqlx::raw_sql(*sql).execute(&mut *conn).await?;
                sqlx::query("insert into schema_migrations (version, applied_at) values ($1, $2)")
                    .bind(version)
                    .bind(crate::now_ms())
                    .execute(&mut *conn)
                    .await?;
            }
            Ok::<(), sqlx::Error>(())
        }
        .await;
        let unlock = sqlx::query("select pg_advisory_unlock($1)")
            .bind(LOCK_KEY)
            .execute(&mut *conn)
            .await;
        result.map_err(fail)?;
        unlock.map_err(fail)?;
        Ok(())
    }
}

fn doc_row(row: &sqlx::postgres::PgRow) -> Result<DocRow, sqlx::Error> {
    Ok(DocRow {
        id: row.try_get("id")?,
        kind: {
            let text: String = row.try_get("kind")?;
            DocKind::parse(&text).ok_or_else(|| sqlx::Error::Decode("a document kind".into()))?
        },
        title: row.try_get("title")?,
        seq: row.try_get::<i64, _>("seq")? as u64,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
        owner: row.try_get("owner_id")?,
    })
}

const DOC_COLUMNS: &str = "id, kind, title, seq, created_at, updated_at, owner_id";

fn role_of(text: &str) -> StoreResult<Role> {
    match text {
        "owner" => Ok(Role::Owner),
        "edit" => Ok(Role::Edit),
        "view" => Ok(Role::View),
        _ => Err(bad("a role")),
    }
}

fn grant_of(text: &str) -> StoreResult<Grant> {
    Grant::parse(text).ok_or_else(|| bad("a role"))
}

/// A listed doc: the doc's columns, then `role` and `owner_name`.
fn listed(row: &sqlx::postgres::PgRow) -> StoreResult<Listed> {
    let role: String = row.try_get("role").map_err(fail)?;
    Ok(Listed {
        row: doc_row(row).map_err(fail)?,
        role: role_of(&role)?,
        owner_name: row.try_get("owner_name").map_err(fail)?,
    })
}

const ACCOUNT_COLUMNS: &str =
    "id, username, display_name, admin, disabled, must_change_password, created_at";

fn account_row(row: &sqlx::postgres::PgRow) -> Result<AccountRow, sqlx::Error> {
    Ok(AccountRow {
        id: row.try_get("id")?,
        username: row.try_get("username")?,
        display_name: row.try_get("display_name")?,
        admin: row.try_get("admin")?,
        disabled: row.try_get("disabled")?,
        must_change_password: row.try_get("must_change_password")?,
        created_at: row.try_get("created_at")?,
    })
}

const SESSION_COLUMNS: &str = "id, hash, account_id, guest_name, created_at, last_seen";

fn session_row(row: &sqlx::postgres::PgRow) -> Result<SessionRow, sqlx::Error> {
    Ok(SessionRow {
        id: row.try_get("id")?,
        hash: row.try_get("hash")?,
        account: row.try_get("account_id")?,
        guest_name: row.try_get("guest_name")?,
        created_at: row.try_get("created_at")?,
        last_seen: row.try_get("last_seen")?,
    })
}

const LINK_COLUMNS: &str = "id, workbook_id, secret, role, guests, created_at, opens";

fn link_row(row: &sqlx::postgres::PgRow) -> StoreResult<LinkRow> {
    let role: String = row.try_get("role").map_err(fail)?;
    Ok(LinkRow {
        id: row.try_get("id").map_err(fail)?,
        doc: row.try_get("workbook_id").map_err(fail)?,
        secret: row.try_get("secret").map_err(fail)?,
        role: grant_of(&role)?,
        guests: row.try_get("guests").map_err(fail)?,
        created_at: row.try_get("created_at").map_err(fail)?,
        opens: row.try_get::<i64, _>("opens").map_err(fail)? as u64,
    })
}

fn member_row(row: &sqlx::postgres::PgRow) -> StoreResult<MemberRow> {
    let role: String = row.try_get("m_role").map_err(fail)?;
    Ok(MemberRow {
        doc: row.try_get("m_workbook").map_err(fail)?,
        account: row.try_get("m_account").map_err(fail)?,
        role: grant_of(&role)?,
        via_link: row.try_get("m_via_link").map_err(fail)?,
        added_at: row.try_get("m_added_at").map_err(fail)?,
    })
}

fn kind_text(kind: UserKind) -> &'static str {
    match kind {
        UserKind::Person => "person",
        UserKind::Ai => "ai",
    }
}

fn kind_of(text: &str) -> UserKind {
    if text == "ai" {
        UserKind::Ai
    } else {
        UserKind::Person
    }
}

fn op_row(row: &sqlx::postgres::PgRow) -> StoreResult<OpRow> {
    let get = |name: &str| -> StoreResult<String> { row.try_get(name).map_err(fail) };
    let record: Record = serde_json::from_str(&get("record")?).map_err(|_| bad("a record"))?;
    let note: Note = serde_json::from_str(&get("note")?).map_err(|_| bad("a note"))?;
    Ok(OpRow {
        doc: get("workbook_id")?,
        seq: row.try_get::<i64, _>("seq").map_err(fail)? as u64,
        op_id: get("op_id")?,
        user: {
            let id = get("user_id")?;
            User {
                guest: id.starts_with("g_"),
                id,
                name: get("user_name")?,
                color: get("user_color")?,
                kind: kind_of(&get("user_kind")?),
            }
        },
        at: row.try_get("at").map_err(fail)?,
        record,
        note,
    })
}

const OP_COLUMNS: &str = "workbook_id, seq, op_id, user_id, user_name, user_color, user_kind, at, record::text as record, note::text as note";

fn version_row(row: &sqlx::postgres::PgRow) -> StoreResult<VersionRow> {
    let kind: String = row.try_get("kind").map_err(fail)?;
    let sheet_ids: String = row.try_get("sheet_ids").map_err(fail)?;
    let block_ids: String = row.try_get("block_ids").map_err(fail)?;
    let slide_ids: String = row.try_get("slide_ids").map_err(fail)?;
    let by_name: Option<String> = row.try_get("by_name").map_err(fail)?;
    let by_kind: Option<String> = row.try_get("by_kind").map_err(fail)?;
    Ok(VersionRow {
        id: row.try_get("id").map_err(fail)?,
        doc: row.try_get("workbook_id").map_err(fail)?,
        seq: row.try_get::<i64, _>("seq").map_err(fail)? as u64,
        name: row.try_get("name").map_err(fail)?,
        kind: StoredKind::parse(&kind).ok_or_else(|| bad("a version kind"))?,
        created_at: row.try_get("created_at").map_err(fail)?,
        by: by_name.map(|name| Author {
            name,
            kind: kind_of(by_kind.as_deref().unwrap_or("person")),
        }),
        sheet_ids: serde_json::from_str(&sheet_ids).map_err(|_| bad("sheet ids"))?,
        block_ids: serde_json::from_str(&block_ids).map_err(|_| bad("block ids"))?,
        slide_ids: serde_json::from_str(&slide_ids).map_err(|_| bad("slide ids"))?,
        next_id: row.try_get::<i64, _>("next_id").map_err(fail)? as u32,
        size: row.try_get::<i64, _>("size").map_err(fail)? as u64,
    })
}

const VERSION_COLUMNS: &str = "id, workbook_id, seq, name, kind, created_at, by_name, by_kind, sheet_ids::text as sheet_ids, block_ids::text as block_ids, slide_ids::text as slide_ids, next_id, size";

fn token_row(row: &sqlx::postgres::PgRow) -> StoreResult<TokenRow> {
    let scope: String = row.try_get("scope").map_err(fail)?;
    Ok(TokenRow {
        id: row.try_get("id").map_err(fail)?,
        doc: row.try_get("workbook_id").map_err(fail)?,
        name: row.try_get("name").map_err(fail)?,
        scope: if scope == "edit" {
            Scope::Edit
        } else {
            Scope::Read
        },
        maker: row.try_get("maker").map_err(fail)?,
        hash: row.try_get("hash").map_err(fail)?,
        created_at: row.try_get("created_at").map_err(fail)?,
        last_used_at: row.try_get("last_used_at").map_err(fail)?,
        calls: row.try_get::<i64, _>("calls").map_err(fail)? as u64,
        revoked: row.try_get("revoked").map_err(fail)?,
    })
}

const TOKEN_COLUMNS: &str =
    "id, workbook_id, name, scope, maker, hash, created_at, last_used_at, calls, revoked";

fn json_text<T: serde::Serialize>(value: &T) -> StoreResult<String> {
    serde_json::to_string(value).map_err(|e| StoreError(e.to_string()))
}

async fn insert_version(pool: &PgPool, row: &VersionRow, bytes: &[u8]) -> StoreResult<()> {
    sqlx::query(
        "insert into versions (id, workbook_id, seq, name, kind, created_at, by_name, by_kind, sheet_ids, block_ids, slide_ids, next_id, size, data) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9::text::jsonb, $10::text::jsonb, $11::text::jsonb, $12, $13, $14)",
    )
    .bind(&row.id)
    .bind(&row.doc)
    .bind(row.seq as i64)
    .bind(&row.name)
    .bind(row.kind.as_str())
    .bind(row.created_at)
    .bind(row.by.as_ref().map(|a| a.name.clone()))
    .bind(row.by.as_ref().map(|a| kind_text(a.kind)))
    .bind(json_text(&row.sheet_ids)?)
    .bind(json_text(&row.block_ids)?)
    .bind(json_text(&row.slide_ids)?)
    .bind(i64::from(row.next_id))
    .bind(bytes.len() as i64)
    .bind(bytes)
    .execute(pool)
    .await
    .map_err(fail)?;
    Ok(())
}

/// Insert an account; the number of rows made (0 when the username is
/// taken).
async fn insert_account(
    conn: &mut sqlx::PgConnection,
    row: &AccountRow,
    hash: &str,
) -> StoreResult<u64> {
    let done = sqlx::query(
        "insert into accounts (id, username, display_name, password_hash, admin, disabled, must_change_password, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8) on conflict (username) do nothing",
    )
    .bind(&row.id)
    .bind(&row.username)
    .bind(&row.display_name)
    .bind(hash)
    .bind(row.admin)
    .bind(row.disabled)
    .bind(row.must_change_password)
    .bind(row.created_at)
    .execute(conn)
    .await
    .map_err(fail)?;
    Ok(done.rows_affected())
}

impl Storage for PgStore {
    fn create_doc<'a>(
        &'a self,
        row: &'a DocRow,
        origin: &'a VersionRow,
        bytes: &'a [u8],
    ) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "insert into workbooks (id, kind, title, seq, created_at, updated_at, owner_id) values ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(&row.id)
            .bind(row.kind.as_str())
            .bind(&row.title)
            .bind(row.seq as i64)
            .bind(row.created_at)
            .bind(row.updated_at)
            .bind(&row.owner)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            insert_version(&self.pool, origin, bytes).await
        })
    }

    fn list_docs(&self) -> Fut<'_, Vec<DocRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {DOC_COLUMNS} from workbooks order by updated_at desc, id"
            ))
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(|r| doc_row(r).map_err(fail)).collect()
        })
    }

    fn get_doc<'a>(&'a self, id: &'a str) -> Fut<'a, Option<DocRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!("select {DOC_COLUMNS} from workbooks where id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.as_ref().map(|r| doc_row(r).map_err(fail)).transpose()
        })
    }

    fn rename_doc<'a>(&'a self, id: &'a str, title: &'a str, at: i64) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query("update workbooks set title = $2, updated_at = greatest(updated_at, $3) where id = $1")
                .bind(id)
                .bind(title)
                .bind(at)
                .execute(&self.pool)
                .await
                .map_err(fail)?;
            Ok(())
        })
    }

    fn append_op<'a>(&'a self, op: &'a OpRow) -> Fut<'a, Appended> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await.map_err(fail)?;
            let inserted = sqlx::query(
                "insert into ops (workbook_id, seq, op_id, user_id, user_name, user_color, user_kind, at, record, note, target_seq, ref_version) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8, $9::text::jsonb, $10::text::jsonb, $11, $12) \
                 on conflict (workbook_id, op_id) do nothing",
            )
            .bind(&op.doc)
            .bind(op.seq as i64)
            .bind(&op.op_id)
            .bind(&op.user.id)
            .bind(&op.user.name)
            .bind(&op.user.color)
            .bind(kind_text(op.user.kind))
            .bind(op.at)
            .bind(json_text(&op.record)?)
            .bind(json_text(&op.note)?)
            .bind(op.target_seq().map(|t| t as i64))
            .bind(op.ref_version())
            .execute(&mut *tx)
            .await
            .map_err(fail)?;
            if inserted.rows_affected() == 0 {
                let seq: i64 =
                    sqlx::query("select seq from ops where workbook_id = $1 and op_id = $2")
                        .bind(&op.doc)
                        .bind(&op.op_id)
                        .fetch_one(&mut *tx)
                        .await
                        .map_err(fail)?
                        .try_get("seq")
                        .map_err(fail)?;
                return Ok(Appended::Duplicate(seq as u64));
            }
            sqlx::query(
                "update workbooks set seq = greatest(seq, $2), updated_at = greatest(updated_at, $3) where id = $1",
            )
            .bind(&op.doc)
            .bind(op.seq as i64)
            .bind(op.at)
            .execute(&mut *tx)
            .await
            .map_err(fail)?;
            tx.commit().await.map_err(fail)?;
            Ok(Appended::Done)
        })
    }

    fn op_seq_by_id<'a>(&'a self, doc: &'a str, op_id: &'a str) -> Fut<'a, Option<u64>> {
        Box::pin(async move {
            let row = sqlx::query("select seq from ops where workbook_id = $1 and op_id = $2")
                .bind(doc)
                .bind(op_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.map(|r| r.try_get::<i64, _>("seq").map(|s| s as u64).map_err(fail))
                .transpose()
        })
    }

    fn ops_after<'a>(&'a self, doc: &'a str, after: u64, limit: u32) -> Fut<'a, Vec<OpRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {OP_COLUMNS} from ops where workbook_id = $1 and seq > $2 order by seq limit $3"
            ))
            .bind(doc)
            .bind(after as i64)
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(op_row).collect()
        })
    }

    fn ops_before<'a>(
        &'a self,
        doc: &'a str,
        before: Option<u64>,
        limit: u32,
    ) -> Fut<'a, Vec<OpRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {OP_COLUMNS} from ops where workbook_id = $1 and seq < $2 order by seq desc limit $3"
            ))
            .bind(doc)
            .bind(before.map_or(i64::MAX, |b| b as i64))
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(op_row).collect()
        })
    }

    fn has_undo_into<'a>(&'a self, doc: &'a str, seq: u64) -> Fut<'a, bool> {
        Box::pin(async move {
            let row = sqlx::query(
                "select 1 from ops where workbook_id = $1 and seq > $2 and target_seq is not null and target_seq <= $2 limit 1",
            )
            .bind(doc)
            .bind(seq as i64)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            Ok(row.is_some())
        })
    }

    fn add_version<'a>(&'a self, row: &'a VersionRow, bytes: &'a [u8]) -> Fut<'a, ()> {
        Box::pin(async move { insert_version(&self.pool, row, bytes).await })
    }

    fn all_versions<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<VersionRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {VERSION_COLUMNS} from versions where workbook_id = $1 order by seq desc, created_at desc, id desc"
            ))
            .bind(doc)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(version_row).collect()
        })
    }

    fn get_version<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, Option<VersionRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!(
                "select {VERSION_COLUMNS} from versions where workbook_id = $1 and id = $2"
            ))
            .bind(doc)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref().map(version_row).transpose()
        })
    }

    fn version_bytes<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            let row = sqlx::query("select data from versions where workbook_id = $1 and id = $2")
                .bind(doc)
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.map(|r| r.try_get::<Vec<u8>, _>("data").map_err(fail))
                .transpose()
        })
    }

    fn prune_auto<'a>(&'a self, doc: &'a str, keep: usize) -> Fut<'a, usize> {
        Box::pin(async move {
            let done = sqlx::query(
                "delete from versions where id in ( \
                   select id from versions v where v.workbook_id = $1 and v.kind = 'auto' \
                     and not exists (select 1 from ops o where o.workbook_id = v.workbook_id and o.ref_version = v.id) \
                   order by v.seq desc, v.created_at desc, v.id desc offset $2)",
            )
            .bind(doc)
            .bind(keep as i64)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            Ok(done.rows_affected() as usize)
        })
    }

    fn create_token<'a>(&'a self, row: &'a TokenRow) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "insert into tokens (id, workbook_id, name, scope, maker, hash, created_at, last_used_at, calls, revoked) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(&row.id)
            .bind(&row.doc)
            .bind(&row.name)
            .bind(match row.scope {
                Scope::Read => "read",
                Scope::Edit => "edit",
            })
            .bind(&row.maker)
            .bind(&row.hash)
            .bind(row.created_at)
            .bind(row.last_used_at)
            .bind(row.calls as i64)
            .bind(row.revoked)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            Ok(())
        })
    }

    fn list_tokens<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<TokenRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {TOKEN_COLUMNS} from tokens where workbook_id = $1 order by created_at desc, id desc"
            ))
            .bind(doc)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(token_row).collect()
        })
    }

    fn token_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<TokenRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!("select {TOKEN_COLUMNS} from tokens where hash = $1"))
                .bind(hash)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.as_ref().map(token_row).transpose()
        })
    }

    fn revoke_token<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            let done =
                sqlx::query("update tokens set revoked = true where workbook_id = $1 and id = $2")
                    .bind(doc)
                    .bind(id)
                    .execute(&self.pool)
                    .await
                    .map_err(fail)?;
            Ok(done.rows_affected() > 0)
        })
    }

    fn touch_token<'a>(&'a self, id: &'a str, at: i64) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query("update tokens set calls = calls + 1, last_used_at = $2 where id = $1")
                .bind(id)
                .bind(at)
                .execute(&self.pool)
                .await
                .map_err(fail)?;
            Ok(())
        })
    }

    fn list_docs_of<'a>(&'a self, account: &'a str) -> Fut<'a, Vec<Listed>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "select w.id, w.kind, w.title, w.seq, w.created_at, w.updated_at, w.owner_id, \
                        case when w.owner_id = $1 then 'owner' else m.role end as role, \
                        coalesce(o.display_name, '') as owner_name \
                 from workbooks w \
                 left join members m on m.workbook_id = w.id and m.account_id = $1 \
                 left join accounts o on o.id = w.owner_id \
                 where w.owner_id = $1 or m.account_id is not null \
                 order by w.updated_at desc, w.id",
            )
            .bind(account)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(listed).collect()
        })
    }

    fn list_docs_of_guest<'a>(&'a self, session: &'a str) -> Fut<'a, Vec<Listed>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "select w.id, w.kind, w.title, w.seq, w.created_at, w.updated_at, w.owner_id, \
                        case when bool_or(l.role = 'edit') then 'edit' else 'view' end as role, \
                        coalesce((select display_name from accounts where id = w.owner_id), '') as owner_name \
                 from workbooks w \
                 join share_links l on l.workbook_id = w.id and l.guests \
                 join guest_links g on g.link_id = l.id and g.session_id = $1 \
                 group by w.id \
                 order by w.updated_at desc, w.id",
            )
            .bind(session)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(listed).collect()
        })
    }

    fn account_role<'a>(&'a self, doc: &'a str, account: &'a str) -> Fut<'a, Option<Role>> {
        Box::pin(async move {
            let row = sqlx::query(
                "select case when w.owner_id = a.id then 'owner' \
                        else (select m.role from members m where m.workbook_id = w.id and m.account_id = a.id) end as role \
                 from workbooks w join accounts a on a.id = $2 and not a.disabled \
                 where w.id = $1",
            )
            .bind(doc)
            .bind(account)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            let Some(row) = row else { return Ok(None) };
            let role: Option<String> = row.try_get("role").map_err(fail)?;
            role.as_deref().map(role_of).transpose()
        })
    }

    fn guest_role<'a>(&'a self, doc: &'a str, session: &'a str) -> Fut<'a, Option<Grant>> {
        Box::pin(async move {
            let row = sqlx::query(
                "select l.role from guest_links g join share_links l on l.id = g.link_id \
                 where g.session_id = $2 and l.workbook_id = $1 and l.guests \
                 order by (l.role = 'edit') desc limit 1",
            )
            .bind(doc)
            .bind(session)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            let Some(row) = row else { return Ok(None) };
            let role: String = row.try_get("role").map_err(fail)?;
            grant_of(&role).map(Some)
        })
    }

    fn count_accounts(&self) -> Fut<'_, u64> {
        Box::pin(async move {
            let row = sqlx::query("select count(*) as n from accounts")
                .fetch_one(&self.pool)
                .await
                .map_err(fail)?;
            Ok(row.try_get::<i64, _>("n").map_err(fail)? as u64)
        })
    }

    fn create_first_account<'a>(&'a self, row: &'a AccountRow, hash: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await.map_err(fail)?;
            // The lock makes a second request wait until the first one has
            // committed, so it then finds the account and says no.
            sqlx::query("lock table accounts in share row exclusive mode")
                .execute(&mut *tx)
                .await
                .map_err(fail)?;
            let count: i64 = sqlx::query("select count(*) as n from accounts")
                .fetch_one(&mut *tx)
                .await
                .map_err(fail)?
                .try_get("n")
                .map_err(fail)?;
            if count > 0 {
                return Ok(false);
            }
            insert_account(&mut tx, row, hash).await?;
            sqlx::query("update workbooks set owner_id = $1 where owner_id is null")
                .bind(&row.id)
                .execute(&mut *tx)
                .await
                .map_err(fail)?;
            tx.commit().await.map_err(fail)?;
            Ok(true)
        })
    }

    fn create_account<'a>(&'a self, row: &'a AccountRow, hash: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await.map_err(fail)?;
            Ok(insert_account(&mut conn, row, hash).await? == 1)
        })
    }

    fn get_account<'a>(&'a self, id: &'a str) -> Fut<'a, Option<AccountRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!("select {ACCOUNT_COLUMNS} from accounts where id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.as_ref()
                .map(|r| account_row(r).map_err(fail))
                .transpose()
        })
    }

    fn login_record<'a>(&'a self, username: &'a str) -> Fut<'a, Option<(AccountRow, String)>> {
        Box::pin(async move {
            let row = sqlx::query(sql!(
                "select {ACCOUNT_COLUMNS}, password_hash from accounts where username = $1"
            ))
            .bind(username)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref()
                .map(|r| {
                    Ok((
                        account_row(r).map_err(fail)?,
                        r.try_get("password_hash").map_err(fail)?,
                    ))
                })
                .transpose()
        })
    }

    fn account_by_username<'a>(&'a self, username: &'a str) -> Fut<'a, Option<AccountRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!(
                "select {ACCOUNT_COLUMNS} from accounts where username = $1"
            ))
            .bind(username)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref()
                .map(|r| account_row(r).map_err(fail))
                .transpose()
        })
    }

    fn password_hash<'a>(&'a self, id: &'a str) -> Fut<'a, Option<String>> {
        Box::pin(async move {
            let row = sqlx::query("select password_hash from accounts where id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.map(|r| r.try_get("password_hash").map_err(fail))
                .transpose()
        })
    }

    fn list_accounts(&self) -> Fut<'_, Vec<AccountRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {ACCOUNT_COLUMNS} from accounts order by username"
            ))
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(|r| account_row(r).map_err(fail)).collect()
        })
    }

    fn update_account<'a>(
        &'a self,
        id: &'a str,
        patch: &'a AccountPatch,
    ) -> Fut<'a, Option<AccountRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!(
                "update accounts set display_name = coalesce($2, display_name), \
                     admin = coalesce($3, admin), disabled = coalesce($4, disabled), \
                     must_change_password = coalesce($5, must_change_password), \
                     password_hash = coalesce($6, password_hash) \
                 where id = $1 returning {ACCOUNT_COLUMNS}"
            ))
            .bind(id)
            .bind(&patch.display_name)
            .bind(patch.admin)
            .bind(patch.disabled)
            .bind(patch.must_change_password)
            .bind(&patch.password_hash)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref()
                .map(|r| account_row(r).map_err(fail))
                .transpose()
        })
    }

    fn create_session<'a>(&'a self, row: &'a SessionRow) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "insert into sessions (id, hash, account_id, guest_name, created_at, last_seen) \
                 values ($1, $2, $3, $4, $5, $6)",
            )
            .bind(&row.id)
            .bind(&row.hash)
            .bind(&row.account)
            .bind(&row.guest_name)
            .bind(row.created_at)
            .bind(row.last_seen)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            Ok(())
        })
    }

    fn session_by_hash<'a>(&'a self, hash: &'a str) -> Fut<'a, Option<SessionRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!(
                "select {SESSION_COLUMNS} from sessions where hash = $1"
            ))
            .bind(hash)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref()
                .map(|r| session_row(r).map_err(fail))
                .transpose()
        })
    }

    fn get_session<'a>(&'a self, id: &'a str) -> Fut<'a, Option<SessionRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!("select {SESSION_COLUMNS} from sessions where id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.as_ref()
                .map(|r| session_row(r).map_err(fail))
                .transpose()
        })
    }

    fn touch_session<'a>(&'a self, id: &'a str, at: i64) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query("update sessions set last_seen = $2 where id = $1")
                .bind(id)
                .bind(at)
                .execute(&self.pool)
                .await
                .map_err(fail)?;
            Ok(())
        })
    }

    fn set_guest_name<'a>(&'a self, id: &'a str, name: &'a str) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "update sessions set guest_name = $2 where id = $1 and guest_name is not null",
            )
            .bind(id)
            .bind(name)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            Ok(())
        })
    }

    fn delete_session<'a>(&'a self, id: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            let done = sqlx::query("delete from sessions where id = $1")
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(fail)?;
            Ok(done.rows_affected() > 0)
        })
    }

    fn delete_sessions_of<'a>(
        &'a self,
        account: &'a str,
        keep: Option<&'a str>,
    ) -> Fut<'a, Vec<String>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "delete from sessions where account_id = $1 and ($2::text is null or id <> $2) returning id",
            )
            .bind(account)
            .bind(keep)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(|r| r.try_get("id").map_err(fail)).collect()
        })
    }

    fn delete_sessions_before(&self, before: i64) -> Fut<'_, Vec<String>> {
        Box::pin(async move {
            let rows = sqlx::query("delete from sessions where last_seen < $1 returning id")
                .bind(before)
                .fetch_all(&self.pool)
                .await
                .map_err(fail)?;
            rows.iter().map(|r| r.try_get("id").map_err(fail)).collect()
        })
    }

    fn add_guest_link<'a>(&'a self, session: &'a str, link: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            let done = sqlx::query(
                "insert into guest_links (session_id, link_id) values ($1, $2) on conflict do nothing",
            )
            .bind(session)
            .bind(link)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            Ok(done.rows_affected() > 0)
        })
    }

    fn upsert_member<'a>(&'a self, row: &'a MemberRow) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "insert into members (workbook_id, account_id, role, via_link, added_at) \
                 values ($1, $2, $3, $4, $5) \
                 on conflict (workbook_id, account_id) do update set role = excluded.role, via_link = excluded.via_link",
            )
            .bind(&row.doc)
            .bind(&row.account)
            .bind(row.role.as_str())
            .bind(&row.via_link)
            .bind(row.added_at)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            Ok(())
        })
    }

    fn remove_member<'a>(&'a self, doc: &'a str, account: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            let done =
                sqlx::query("delete from members where workbook_id = $1 and account_id = $2")
                    .bind(doc)
                    .bind(account)
                    .execute(&self.pool)
                    .await
                    .map_err(fail)?;
            Ok(done.rows_affected() > 0)
        })
    }

    fn list_members<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<(MemberRow, AccountRow)>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "select m.workbook_id as m_workbook, m.account_id as m_account, m.role as m_role, \
                        m.via_link as m_via_link, m.added_at as m_added_at, \
                        a.id, a.username, a.display_name, a.admin, a.disabled, a.must_change_password, a.created_at \
                 from members m join accounts a on a.id = m.account_id \
                 where m.workbook_id = $1 order by a.display_name, a.username",
            )
            .bind(doc)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter()
                .map(|r| Ok((member_row(r)?, account_row(r).map_err(fail)?)))
                .collect()
        })
    }

    fn create_link<'a>(&'a self, row: &'a LinkRow) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "insert into share_links (id, workbook_id, secret, role, guests, created_at, opens) \
                 values ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(&row.id)
            .bind(&row.doc)
            .bind(&row.secret)
            .bind(row.role.as_str())
            .bind(row.guests)
            .bind(row.created_at)
            .bind(row.opens as i64)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            Ok(())
        })
    }

    fn list_links<'a>(&'a self, doc: &'a str) -> Fut<'a, Vec<LinkRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {LINK_COLUMNS} from share_links where workbook_id = $1 order by created_at, id"
            ))
            .bind(doc)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(link_row).collect()
        })
    }

    fn link_by_secret<'a>(&'a self, secret: &'a str) -> Fut<'a, Option<LinkRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!(
                "select {LINK_COLUMNS} from share_links where secret = $1"
            ))
            .bind(secret)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref().map(link_row).transpose()
        })
    }

    fn update_link<'a>(
        &'a self,
        doc: &'a str,
        id: &'a str,
        role: Option<Grant>,
        guests: Option<bool>,
    ) -> Fut<'a, Option<LinkRow>> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await.map_err(fail)?;
            let row = sqlx::query(sql!(
                "update share_links set role = coalesce($3, role), guests = coalesce($4, guests) \
                 where workbook_id = $1 and id = $2 returning {LINK_COLUMNS}"
            ))
            .bind(doc)
            .bind(id)
            .bind(role.map(Grant::as_str))
            .bind(guests)
            .fetch_optional(&mut *tx)
            .await
            .map_err(fail)?;
            let Some(row) = row else { return Ok(None) };
            let link = link_row(&row)?;
            if role.is_some() {
                sqlx::query("update members set role = $2 where via_link = $1")
                    .bind(id)
                    .bind(link.role.as_str())
                    .execute(&mut *tx)
                    .await
                    .map_err(fail)?;
            }
            if guests == Some(false) {
                sqlx::query("delete from guest_links where link_id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(fail)?;
            }
            tx.commit().await.map_err(fail)?;
            Ok(Some(link))
        })
    }

    fn delete_link<'a>(&'a self, doc: &'a str, id: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            // The members who came through the link and its guests go with
            // it (foreign keys that cascade).
            let done = sqlx::query("delete from share_links where workbook_id = $1 and id = $2")
                .bind(doc)
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(fail)?;
            Ok(done.rows_affected() > 0)
        })
    }

    fn bump_link<'a>(&'a self, id: &'a str) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query("update share_links set opens = opens + 1 where id = $1")
                .bind(id)
                .execute(&self.pool)
                .await
                .map_err(fail)?;
            Ok(())
        })
    }
}
