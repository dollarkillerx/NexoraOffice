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

use crate::book::{Note, Record};
use crate::protocol::{Author, Scope, User, UserKind};
use crate::store::{
    Appended, Fut, OpRow, Storage, StoreError, StoreResult, StoredKind, TokenRow, VersionRow,
    WorkbookRow,
};

/// SQL built from constants and a checked schema name, never from input.
macro_rules! sql {
    ($($t:tt)*) => {
        sqlx::AssertSqlSafe(format!($($t)*))
    };
}

const MIGRATIONS: &[(i64, &str)] = &[(1, include_str!("../migrations/0001_initial.sql"))];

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

fn workbook_row(row: &sqlx::postgres::PgRow) -> Result<WorkbookRow, sqlx::Error> {
    Ok(WorkbookRow {
        id: row.try_get("id")?,
        title: row.try_get("title")?,
        seq: row.try_get::<i64, _>("seq")? as u64,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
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
        workbook: get("workbook_id")?,
        seq: row.try_get::<i64, _>("seq").map_err(fail)? as u64,
        op_id: get("op_id")?,
        user: User {
            id: get("user_id")?,
            name: get("user_name")?,
            color: get("user_color")?,
            kind: kind_of(&get("user_kind")?),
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
    let by_name: Option<String> = row.try_get("by_name").map_err(fail)?;
    let by_kind: Option<String> = row.try_get("by_kind").map_err(fail)?;
    Ok(VersionRow {
        id: row.try_get("id").map_err(fail)?,
        workbook: row.try_get("workbook_id").map_err(fail)?,
        seq: row.try_get::<i64, _>("seq").map_err(fail)? as u64,
        name: row.try_get("name").map_err(fail)?,
        kind: StoredKind::parse(&kind).ok_or_else(|| bad("a version kind"))?,
        created_at: row.try_get("created_at").map_err(fail)?,
        by: by_name.map(|name| Author {
            name,
            kind: kind_of(by_kind.as_deref().unwrap_or("person")),
        }),
        sheet_ids: serde_json::from_str(&sheet_ids).map_err(|_| bad("sheet ids"))?,
        next_id: row.try_get::<i64, _>("next_id").map_err(fail)? as u32,
        size: row.try_get::<i64, _>("size").map_err(fail)? as u64,
    })
}

const VERSION_COLUMNS: &str = "id, workbook_id, seq, name, kind, created_at, by_name, by_kind, sheet_ids::text as sheet_ids, next_id, size";

fn token_row(row: &sqlx::postgres::PgRow) -> StoreResult<TokenRow> {
    let scope: String = row.try_get("scope").map_err(fail)?;
    Ok(TokenRow {
        id: row.try_get("id").map_err(fail)?,
        workbook: row.try_get("workbook_id").map_err(fail)?,
        name: row.try_get("name").map_err(fail)?,
        scope: if scope == "edit" {
            Scope::Edit
        } else {
            Scope::Read
        },
        hash: row.try_get("hash").map_err(fail)?,
        created_at: row.try_get("created_at").map_err(fail)?,
        last_used_at: row.try_get("last_used_at").map_err(fail)?,
        calls: row.try_get::<i64, _>("calls").map_err(fail)? as u64,
        revoked: row.try_get("revoked").map_err(fail)?,
    })
}

const TOKEN_COLUMNS: &str =
    "id, workbook_id, name, scope, hash, created_at, last_used_at, calls, revoked";

fn json_text<T: serde::Serialize>(value: &T) -> StoreResult<String> {
    serde_json::to_string(value).map_err(|e| StoreError(e.to_string()))
}

async fn insert_version(pool: &PgPool, row: &VersionRow, bytes: &[u8]) -> StoreResult<()> {
    sqlx::query(
        "insert into versions (id, workbook_id, seq, name, kind, created_at, by_name, by_kind, sheet_ids, next_id, size, data) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9::text::jsonb, $10, $11, $12)",
    )
    .bind(&row.id)
    .bind(&row.workbook)
    .bind(row.seq as i64)
    .bind(&row.name)
    .bind(row.kind.as_str())
    .bind(row.created_at)
    .bind(row.by.as_ref().map(|a| a.name.clone()))
    .bind(row.by.as_ref().map(|a| kind_text(a.kind)))
    .bind(json_text(&row.sheet_ids)?)
    .bind(i64::from(row.next_id))
    .bind(bytes.len() as i64)
    .bind(bytes)
    .execute(pool)
    .await
    .map_err(fail)?;
    Ok(())
}

impl Storage for PgStore {
    fn create_workbook<'a>(
        &'a self,
        row: &'a WorkbookRow,
        origin: &'a VersionRow,
        bytes: &'a [u8],
    ) -> Fut<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "insert into workbooks (id, title, seq, created_at, updated_at) values ($1, $2, $3, $4, $5)",
            )
            .bind(&row.id)
            .bind(&row.title)
            .bind(row.seq as i64)
            .bind(row.created_at)
            .bind(row.updated_at)
            .execute(&self.pool)
            .await
            .map_err(fail)?;
            insert_version(&self.pool, origin, bytes).await
        })
    }

    fn list_workbooks(&self) -> Fut<'_, Vec<WorkbookRow>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "select id, title, seq, created_at, updated_at from workbooks order by updated_at desc, id",
            )
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(|r| workbook_row(r).map_err(fail)).collect()
        })
    }

    fn get_workbook<'a>(&'a self, id: &'a str) -> Fut<'a, Option<WorkbookRow>> {
        Box::pin(async move {
            let row = sqlx::query(
                "select id, title, seq, created_at, updated_at from workbooks where id = $1",
            )
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref()
                .map(|r| workbook_row(r).map_err(fail))
                .transpose()
        })
    }

    fn rename_workbook<'a>(&'a self, id: &'a str, title: &'a str, at: i64) -> Fut<'a, ()> {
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
            .bind(&op.workbook)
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
                        .bind(&op.workbook)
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
            .bind(&op.workbook)
            .bind(op.seq as i64)
            .bind(op.at)
            .execute(&mut *tx)
            .await
            .map_err(fail)?;
            tx.commit().await.map_err(fail)?;
            Ok(Appended::Done)
        })
    }

    fn op_seq_by_id<'a>(&'a self, workbook: &'a str, op_id: &'a str) -> Fut<'a, Option<u64>> {
        Box::pin(async move {
            let row = sqlx::query("select seq from ops where workbook_id = $1 and op_id = $2")
                .bind(workbook)
                .bind(op_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.map(|r| r.try_get::<i64, _>("seq").map(|s| s as u64).map_err(fail))
                .transpose()
        })
    }

    fn ops_after<'a>(&'a self, workbook: &'a str, after: u64, limit: u32) -> Fut<'a, Vec<OpRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {OP_COLUMNS} from ops where workbook_id = $1 and seq > $2 order by seq limit $3"
            ))
            .bind(workbook)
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
        workbook: &'a str,
        before: Option<u64>,
        limit: u32,
    ) -> Fut<'a, Vec<OpRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {OP_COLUMNS} from ops where workbook_id = $1 and seq < $2 order by seq desc limit $3"
            ))
            .bind(workbook)
            .bind(before.map_or(i64::MAX, |b| b as i64))
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(op_row).collect()
        })
    }

    fn has_undo_into<'a>(&'a self, workbook: &'a str, seq: u64) -> Fut<'a, bool> {
        Box::pin(async move {
            let row = sqlx::query(
                "select 1 from ops where workbook_id = $1 and seq > $2 and target_seq is not null and target_seq <= $2 limit 1",
            )
            .bind(workbook)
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

    fn all_versions<'a>(&'a self, workbook: &'a str) -> Fut<'a, Vec<VersionRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {VERSION_COLUMNS} from versions where workbook_id = $1 order by seq desc, created_at desc, id desc"
            ))
            .bind(workbook)
            .fetch_all(&self.pool)
            .await
            .map_err(fail)?;
            rows.iter().map(version_row).collect()
        })
    }

    fn get_version<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, Option<VersionRow>> {
        Box::pin(async move {
            let row = sqlx::query(sql!(
                "select {VERSION_COLUMNS} from versions where workbook_id = $1 and id = $2"
            ))
            .bind(workbook)
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(fail)?;
            row.as_ref().map(version_row).transpose()
        })
    }

    fn version_bytes<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            let row = sqlx::query("select data from versions where workbook_id = $1 and id = $2")
                .bind(workbook)
                .bind(id)
                .fetch_optional(&self.pool)
                .await
                .map_err(fail)?;
            row.map(|r| r.try_get::<Vec<u8>, _>("data").map_err(fail))
                .transpose()
        })
    }

    fn prune_auto<'a>(&'a self, workbook: &'a str, keep: usize) -> Fut<'a, usize> {
        Box::pin(async move {
            let done = sqlx::query(
                "delete from versions where id in ( \
                   select id from versions v where v.workbook_id = $1 and v.kind = 'auto' \
                     and not exists (select 1 from ops o where o.workbook_id = v.workbook_id and o.ref_version = v.id) \
                   order by v.seq desc, v.created_at desc, v.id desc offset $2)",
            )
            .bind(workbook)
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
                "insert into tokens (id, workbook_id, name, scope, hash, created_at, last_used_at, calls, revoked) \
                 values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(&row.id)
            .bind(&row.workbook)
            .bind(&row.name)
            .bind(match row.scope {
                Scope::Read => "read",
                Scope::Edit => "edit",
            })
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

    fn list_tokens<'a>(&'a self, workbook: &'a str) -> Fut<'a, Vec<TokenRow>> {
        Box::pin(async move {
            let rows = sqlx::query(sql!(
                "select {TOKEN_COLUMNS} from tokens where workbook_id = $1 order by created_at desc, id desc"
            ))
            .bind(workbook)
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

    fn revoke_token<'a>(&'a self, workbook: &'a str, id: &'a str) -> Fut<'a, bool> {
        Box::pin(async move {
            let done =
                sqlx::query("update tokens set revoked = true where workbook_id = $1 and id = $2")
                    .bind(workbook)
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
}
