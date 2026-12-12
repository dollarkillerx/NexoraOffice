//! The storage interface, on the in-memory store always and on PostgreSQL
//! when `ASTER_WEB_TEST_DATABASE_URL` is set.

mod common;

use std::sync::Arc;

use aster_web::book::{Note, Record};
use aster_web::protocol::{Author, EntryType, Op, Scope, User, UserKind};
use aster_web::protocol::{Grant, Role};
use aster_web::store::{
    AccountPatch, AccountRow, Appended, LinkRow, MemberRow, MemoryStore, OpRow, SessionRow,
    Storage, StoredKind, TokenRow, VersionRow, WorkbookRow,
};

fn user() -> User {
    User {
        id: "u_1".into(),
        name: "Ann".into(),
        color: "#e6194b".into(),
        kind: UserKind::Person,
        guest: false,
    }
}

fn op(wb: &str, seq: u64, record: Record) -> OpRow {
    OpRow {
        workbook: wb.into(),
        seq,
        op_id: format!("op-{seq:016}"),
        user: user(),
        at: 1_000 + seq as i64,
        record,
        note: Note {
            kind: EntryType::SetCells,
            sheet_name: Some("Sheet1".into()),
            range: Some("A1".into()),
            cells: 1,
            detail: None,
        },
    }
}

fn set() -> Record {
    Record::Op {
        op: Op::AddSheet {
            name: Some("Ünï \"quoted\" 文字".into()),
        },
    }
}

fn version(wb: &str, id: &str, seq: u64, kind: StoredKind) -> VersionRow {
    VersionRow {
        id: id.into(),
        workbook: wb.into(),
        seq,
        name: if kind == StoredKind::Named {
            "Named".into()
        } else {
            String::new()
        },
        kind,
        created_at: 5_000 + seq as i64,
        by: (kind != StoredKind::Auto).then(|| Author {
            name: "Ann".into(),
            kind: UserKind::Person,
        }),
        sheet_ids: vec![1, 3, 4],
        next_id: 5,
        size: 3,
    }
}

async fn exercise(store: Arc<dyn Storage>) {
    let wb = "wb_store_test";
    let row = WorkbookRow {
        id: wb.into(),
        title: "Títle".into(),
        seq: 0,
        created_at: 10,
        updated_at: 10,
        owner: None,
    };
    store
        .create_workbook(
            &row,
            &version(wb, "v_origin", 0, StoredKind::Origin),
            b"zip",
        )
        .await
        .unwrap();
    assert_eq!(store.get_workbook(wb).await.unwrap(), Some(row.clone()));
    assert_eq!(store.get_workbook("other").await.unwrap(), None);
    let other = WorkbookRow {
        id: "wb_other".into(),
        title: "Other".into(),
        seq: 0,
        created_at: 20,
        updated_at: 20,
        owner: None,
    };
    store
        .create_workbook(
            &other,
            &version("wb_other", "v_o2", 0, StoredKind::Origin),
            b"x",
        )
        .await
        .unwrap();
    let listed = store.list_workbooks().await.unwrap();
    assert_eq!(
        listed.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
        vec!["wb_other", wb]
    );
    store.rename_workbook(wb, "Renamed", 99).await.unwrap();
    assert_eq!(store.list_workbooks().await.unwrap()[0].title, "Renamed");

    // Changes: stored with their record, noted, in order; a repeated op_id
    // is reported, not stored.
    for seq in 1..=6 {
        let record = match seq {
            4 => Record::Undo { target_seq: 2 },
            5 => Record::Redo { target_seq: 2 },
            6 => Record::Restore {
                version: "v_a1".into(),
            },
            _ => set(),
        };
        assert_eq!(
            store.append_op(&op(wb, seq, record)).await.unwrap(),
            Appended::Done
        );
    }
    assert_eq!(
        store.append_op(&op(wb, 9, set())).await.unwrap(),
        Appended::Done
    );
    let mut again = op(wb, 10, set());
    again.op_id = "op-0000000000000002".into();
    assert_eq!(
        store.append_op(&again).await.unwrap(),
        Appended::Duplicate(2)
    );
    assert_eq!(
        store.op_seq_by_id(wb, "op-0000000000000003").await.unwrap(),
        Some(3)
    );
    assert_eq!(store.op_seq_by_id(wb, "nope").await.unwrap(), None);
    assert_eq!(store.get_workbook(wb).await.unwrap().unwrap().seq, 9);
    let after = store.ops_after(wb, 2, 3).await.unwrap();
    assert_eq!(
        after.iter().map(|o| o.seq).collect::<Vec<_>>(),
        vec![3, 4, 5]
    );
    assert_eq!(after[0], op(wb, 3, set()));
    assert_eq!(after[1].record, Record::Undo { target_seq: 2 });
    let before = store.ops_before(wb, Some(5), 2).await.unwrap();
    assert_eq!(before.iter().map(|o| o.seq).collect::<Vec<_>>(), vec![4, 3]);
    assert_eq!(store.ops_before(wb, None, 1).await.unwrap()[0].seq, 9);
    // The undo at 4 and the redo at 5 reach back to 2: a version at 2, 3 or
    // 4 cannot start a replay, one at 5 can.
    for seq in [2, 3, 4] {
        assert!(store.has_undo_into(wb, seq).await.unwrap(), "{seq}");
    }
    assert!(!store.has_undo_into(wb, 5).await.unwrap());
    assert!(!store.has_undo_into(wb, 0).await.unwrap());

    // Versions.
    store
        .add_version(&version(wb, "v_a1", 10, StoredKind::Auto), b"one")
        .await
        .unwrap();
    for i in 2..=24u64 {
        store
            .add_version(
                &version(wb, &format!("v_a{i}"), 10 + i * 10, StoredKind::Auto),
                b"auto",
            )
            .await
            .unwrap();
    }
    store
        .add_version(&version(wb, "v_named", 50, StoredKind::Named), b"named")
        .await
        .unwrap();
    let all = store.all_versions(wb).await.unwrap();
    assert_eq!(all.len(), 26);
    assert!(all.windows(2).all(|w| w[0].seq >= w[1].seq), "newest first");
    let named = store.get_version(wb, "v_named").await.unwrap().unwrap();
    assert_eq!(
        named,
        version(wb, "v_named", 50, StoredKind::Named).tap_size(5)
    );
    assert_eq!(
        store.version_bytes(wb, "v_named").await.unwrap().as_deref(),
        Some(&b"named"[..])
    );
    assert_eq!(store.version_bytes(wb, "v_none").await.unwrap(), None);
    assert_eq!(
        store.get_version("wb_other", "v_named").await.unwrap(),
        None
    );
    // Pruning keeps the newest 20 and the one the restore at seq 6 names (v_a1).
    let gone = store.prune_auto(wb, 20).await.unwrap();
    assert_eq!(
        gone, 3,
        "24 automatic, 20 kept, and v_a1 is named by a restore"
    );
    let autos: Vec<String> = store
        .all_versions(wb)
        .await
        .unwrap()
        .into_iter()
        .filter(|v| v.kind == StoredKind::Auto)
        .map(|v| v.id)
        .collect();
    assert_eq!(autos.len(), 21);
    assert!(autos.contains(&"v_a1".to_owned()));
    assert!(
        store
            .all_versions(wb)
            .await
            .unwrap()
            .iter()
            .any(|v| v.kind == StoredKind::Named)
    );
    assert!(
        store
            .all_versions(wb)
            .await
            .unwrap()
            .iter()
            .any(|v| v.kind == StoredKind::Origin)
    );

    // Tokens.
    let token = TokenRow {
        id: "t_1".into(),
        workbook: wb.into(),
        name: "Claude".into(),
        scope: Scope::Edit,
        maker: None,
        hash: "ab".repeat(32),
        created_at: 7,
        last_used_at: None,
        calls: 0,
        revoked: false,
    };
    store.create_token(&token).await.unwrap();
    assert_eq!(
        store.token_by_hash(&token.hash).await.unwrap(),
        Some(token.clone())
    );
    assert_eq!(store.token_by_hash("nope").await.unwrap(), None);
    store.touch_token("t_1", 123).await.unwrap();
    store.touch_token("t_1", 456).await.unwrap();
    let touched = store.list_tokens(wb).await.unwrap();
    assert_eq!((touched[0].calls, touched[0].last_used_at), (2, Some(456)));
    assert!(store.list_tokens("wb_other").await.unwrap().is_empty());
    assert!(!store.revoke_token("wb_other", "t_1").await.unwrap());
    assert!(store.revoke_token(wb, "t_1").await.unwrap());
    assert!(
        store
            .token_by_hash(&token.hash)
            .await
            .unwrap()
            .unwrap()
            .revoked
    );
}

fn account_row(id: &str, username: &str) -> AccountRow {
    AccountRow {
        id: id.into(),
        username: username.into(),
        display_name: format!("{username} D"),
        admin: false,
        disabled: false,
        must_change_password: false,
        created_at: 5,
    }
}

fn workbook_row(id: &str, owner: Option<&str>, updated: i64) -> WorkbookRow {
    WorkbookRow {
        id: id.into(),
        title: id.into(),
        seq: 0,
        created_at: 1,
        updated_at: updated,
        owner: owner.map(str::to_owned),
    }
}

fn session_row(id: &str, hash: &str, account: Option<&str>, last_seen: i64) -> SessionRow {
    SessionRow {
        id: id.into(),
        hash: hash.into(),
        account: account.map(str::to_owned),
        guest_name: account.is_none().then(|| "Guest".to_owned()),
        created_at: 1,
        last_seen,
    }
}

async fn put_workbook(store: &Arc<dyn Storage>, id: &str, owner: Option<&str>, updated: i64) {
    store
        .create_workbook(
            &workbook_row(id, owner, updated),
            &version(id, &format!("v_{id}"), 0, StoredKind::Origin),
            b"zip",
        )
        .await
        .unwrap();
}

/// Accounts, sessions, members and links.
async fn exercise_accounts(store: Arc<dyn Storage>) {
    // An old workbook and an old token, from before accounts.
    put_workbook(&store, "wb_old", None, 5).await;
    let old_token = TokenRow {
        id: "t_old".into(),
        workbook: "wb_old".into(),
        name: "Old".into(),
        scope: Scope::Read,
        maker: None,
        hash: "cd".repeat(32),
        created_at: 1,
        last_used_at: None,
        calls: 0,
        revoked: false,
    };
    store.create_token(&old_token).await.unwrap();
    assert_eq!(store.count_accounts().await.unwrap(), 0);
    // The first account takes the ownerless workbooks, once.
    let mut first = account_row("a_1", "lin");
    first.admin = true;
    assert!(store.create_first_account(&first, "hash-1").await.unwrap());
    assert!(
        !store
            .create_first_account(&account_row("a_x", "other"), "h")
            .await
            .unwrap()
    );
    assert_eq!(store.count_accounts().await.unwrap(), 1);
    assert_eq!(
        store
            .get_workbook("wb_old")
            .await
            .unwrap()
            .unwrap()
            .owner
            .as_deref(),
        Some("a_1")
    );
    assert_eq!(
        store
            .token_by_hash(&old_token.hash)
            .await
            .unwrap()
            .unwrap()
            .maker,
        None
    );
    // Accounts: one name once, whatever its case in the call.
    assert!(
        store
            .create_account(&account_row("a_2", "mika"), "hash-2")
            .await
            .unwrap()
    );
    assert!(
        !store
            .create_account(&account_row("a_3", "mika"), "hash-3")
            .await
            .unwrap()
    );
    assert_eq!(
        store.get_account("a_2").await.unwrap(),
        Some(account_row("a_2", "mika"))
    );
    assert_eq!(store.get_account("a_missing").await.unwrap(), None);
    assert_eq!(
        store.account_by_username("mika").await.unwrap().unwrap().id,
        "a_2"
    );
    assert_eq!(store.account_by_username("nobody").await.unwrap(), None);
    let (record, hash) = store.login_record("mika").await.unwrap().unwrap();
    assert_eq!((record.id.as_str(), hash.as_str()), ("a_2", "hash-2"));
    assert_eq!(
        store.password_hash("a_2").await.unwrap().as_deref(),
        Some("hash-2")
    );
    assert_eq!(store.password_hash("a_missing").await.unwrap(), None);
    assert!(
        store
            .create_account(&account_row("a_4", "zoe"), "hash-4")
            .await
            .unwrap()
    );
    let names: Vec<_> = store
        .list_accounts()
        .await
        .unwrap()
        .into_iter()
        .map(|a| a.username)
        .collect();
    assert_eq!(names, ["lin", "mika", "zoe"]);
    let patched = store
        .update_account(
            "a_2",
            &AccountPatch {
                display_name: Some("Mika M".into()),
                must_change_password: Some(true),
                password_hash: Some("hash-2b".into()),
                ..AccountPatch::default()
            },
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            patched.display_name.as_str(),
            patched.must_change_password,
            patched.admin
        ),
        ("Mika M", true, false)
    );
    assert_eq!(
        store.password_hash("a_2").await.unwrap().as_deref(),
        Some("hash-2b")
    );
    assert!(
        store
            .update_account("a_missing", &AccountPatch::default())
            .await
            .unwrap()
            .is_none()
    );
    // Sessions.
    store
        .create_session(&session_row("s_1", "h1", Some("a_2"), 100))
        .await
        .unwrap();
    store
        .create_session(&session_row("s_2", "h2", Some("a_2"), 200))
        .await
        .unwrap();
    store
        .create_session(&session_row("s_3", "h3", None, 50))
        .await
        .unwrap();
    assert_eq!(
        store.session_by_hash("h1").await.unwrap().unwrap().id,
        "s_1"
    );
    assert_eq!(store.session_by_hash("nope").await.unwrap(), None);
    store.touch_session("s_1", 150).await.unwrap();
    assert_eq!(
        store.get_session("s_1").await.unwrap().unwrap().last_seen,
        150
    );
    store.set_guest_name("s_3", "Gerd").await.unwrap();
    assert_eq!(
        store
            .get_session("s_3")
            .await
            .unwrap()
            .unwrap()
            .guest_name
            .as_deref(),
        Some("Gerd")
    );
    assert_eq!(store.delete_sessions_before(100).await.unwrap(), ["s_3"]);
    assert_eq!(
        store.delete_sessions_of("a_2", Some("s_2")).await.unwrap(),
        ["s_1"]
    );
    assert!(store.get_session("s_2").await.unwrap().is_some());
    assert!(store.delete_session("s_2").await.unwrap());
    assert!(!store.delete_session("s_2").await.unwrap());
    // Roles: owner, member by name, member by link, nobody, disabled.
    put_workbook(&store, "wb_a", Some("a_2"), 300).await;
    put_workbook(&store, "wb_b", Some("a_1"), 400).await;
    let link = LinkRow {
        id: "l_1".into(),
        workbook: "wb_b".into(),
        secret: "secret-one".into(),
        role: Grant::Edit,
        guests: true,
        created_at: 9,
        opens: 0,
    };
    store.create_link(&link).await.unwrap();
    store
        .create_link(&LinkRow {
            id: "l_2".into(),
            secret: "secret-two".into(),
            role: Grant::View,
            guests: false,
            created_at: 10,
            ..link.clone()
        })
        .await
        .unwrap();
    assert_eq!(
        store.link_by_secret("secret-one").await.unwrap(),
        Some(link.clone())
    );
    assert_eq!(store.link_by_secret("secret-nine").await.unwrap(), None);
    let ids: Vec<_> = store
        .list_links("wb_b")
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    assert_eq!(ids, ["l_1", "l_2"]);
    store.bump_link("l_1").await.unwrap();
    store.bump_link("l_1").await.unwrap();
    assert_eq!(
        store
            .link_by_secret("secret-one")
            .await
            .unwrap()
            .unwrap()
            .opens,
        2
    );
    let named = MemberRow {
        workbook: "wb_b".into(),
        account: "a_2".into(),
        role: Grant::View,
        via_link: None,
        added_at: 11,
    };
    store.upsert_member(&named).await.unwrap();
    let by_link = MemberRow {
        workbook: "wb_b".into(),
        account: "a_4".into(),
        role: Grant::Edit,
        via_link: Some("l_1".into()),
        added_at: 12,
    };
    store.upsert_member(&by_link).await.unwrap();
    assert_eq!(
        store.account_role("wb_a", "a_2").await.unwrap(),
        Some(Role::Owner)
    );
    assert_eq!(
        store.account_role("wb_b", "a_2").await.unwrap(),
        Some(Role::View)
    );
    assert_eq!(
        store.account_role("wb_b", "a_4").await.unwrap(),
        Some(Role::Edit)
    );
    assert_eq!(store.account_role("wb_a", "a_4").await.unwrap(), None);
    assert_eq!(store.account_role("wb_missing", "a_2").await.unwrap(), None);
    // Naming a member again changes the role and keeps when they came.
    store
        .upsert_member(&MemberRow {
            role: Grant::Edit,
            added_at: 99,
            ..named.clone()
        })
        .await
        .unwrap();
    let members = store.list_members("wb_b").await.unwrap();
    assert_eq!(
        members
            .iter()
            .map(|(m, a)| (a.username.as_str(), m.role, m.added_at))
            .collect::<Vec<_>>(),
        [("mika", Grant::Edit, 11), ("zoe", Grant::Edit, 12)]
    );
    // Listing is the caller's own, newest change first.
    let listed = store.list_workbooks_of("a_2").await.unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|l| (l.row.id.as_str(), l.role))
            .collect::<Vec<_>>(),
        [("wb_b", Role::Edit), ("wb_a", Role::Owner)]
    );
    assert_eq!(listed[0].owner_name, "lin D");
    assert!(store.list_workbooks_of("a_3").await.unwrap().is_empty());
    // Changing the link changes those who came through it.
    let updated = store
        .update_link("wb_b", "l_1", Some(Grant::View), None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.role, Grant::View);
    assert_eq!(
        store.account_role("wb_b", "a_4").await.unwrap(),
        Some(Role::View)
    );
    assert_eq!(
        store.account_role("wb_b", "a_2").await.unwrap(),
        Some(Role::Edit),
        "named members are not touched"
    );
    assert!(
        store
            .update_link("wb_a", "l_1", None, None)
            .await
            .unwrap()
            .is_none(),
        "another workbook's link"
    );
    // Guests.
    store
        .create_session(&session_row("s_g", "hg", None, 1))
        .await
        .unwrap();
    assert!(store.add_guest_link("s_g", "l_1").await.unwrap());
    assert!(!store.add_guest_link("s_g", "l_1").await.unwrap());
    assert_eq!(
        store.guest_role("wb_b", "s_g").await.unwrap(),
        Some(Grant::View)
    );
    assert_eq!(store.guest_role("wb_a", "s_g").await.unwrap(), None);
    assert_eq!(store.list_workbooks_of_guest("s_g").await.unwrap().len(), 1);
    store
        .update_link("wb_b", "l_1", None, Some(false))
        .await
        .unwrap();
    assert_eq!(
        store.guest_role("wb_b", "s_g").await.unwrap(),
        None,
        "closed to guests"
    );
    assert!(
        store
            .list_workbooks_of_guest("s_g")
            .await
            .unwrap()
            .is_empty()
    );
    // A guest session that ends takes its links; a link that is revoked
    // takes its members.
    assert!(store.delete_link("wb_b", "l_1").await.unwrap());
    assert!(!store.delete_link("wb_b", "l_1").await.unwrap());
    assert_eq!(store.account_role("wb_b", "a_4").await.unwrap(), None);
    assert_eq!(
        store.account_role("wb_b", "a_2").await.unwrap(),
        Some(Role::Edit)
    );
    assert!(store.remove_member("wb_b", "a_2").await.unwrap());
    assert!(!store.remove_member("wb_b", "a_2").await.unwrap());
    // A disabled account has no role anywhere, even as an owner.
    store
        .update_account(
            "a_2",
            &AccountPatch {
                disabled: Some(true),
                ..AccountPatch::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(store.account_role("wb_a", "a_2").await.unwrap(), None);
    // Tokens remember their maker.
    let made = TokenRow {
        id: "t_new".into(),
        maker: Some("a_1".into()),
        hash: "ef".repeat(32),
        ..old_token
    };
    store.create_token(&made).await.unwrap();
    assert_eq!(
        store
            .token_by_hash(&made.hash)
            .await
            .unwrap()
            .unwrap()
            .maker
            .as_deref(),
        Some("a_1")
    );
}

trait Tap {
    fn tap_size(self, size: u64) -> Self;
}

impl Tap for VersionRow {
    fn tap_size(mut self, size: u64) -> Self {
        self.size = size;
        self
    }
}

#[tokio::test]
async fn the_memory_store_keeps_what_it_is_given() {
    exercise(Arc::new(MemoryStore::new())).await;
}

#[tokio::test]
async fn postgres_keeps_what_it_is_given() {
    let Some(pg) = common::pg("postgres_keeps_what_it_is_given").await else {
        return;
    };
    exercise(pg.store.clone()).await;
    pg.finish().await;
}

#[tokio::test]
async fn the_memory_store_keeps_accounts_and_sharing() {
    exercise_accounts(Arc::new(MemoryStore::new())).await;
}

#[tokio::test]
async fn postgres_keeps_accounts_and_sharing() {
    let Some(pg) = common::pg("postgres_keeps_accounts_and_sharing").await else {
        return;
    };
    exercise_accounts(pg.store.clone()).await;
    pg.finish().await;
}

#[tokio::test]
async fn the_accounts_migration_applies_on_top_of_a_database_that_has_rows() {
    use sqlx::Executor;
    let Ok(url) = std::env::var("ASTER_WEB_TEST_DATABASE_URL") else {
        println!("skipped: the_accounts_migration (ASTER_WEB_TEST_DATABASE_URL is not set)");
        return;
    };
    let schema = aster_web::ids::new_id("aster_test").unwrap();
    // A database as the first version left it: migration 1 only, with a
    // workbook and a token in it.
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    conn.execute(sqlx::AssertSqlSafe(format!("create schema \"{schema}\"")))
        .await
        .unwrap();
    conn.execute(sqlx::AssertSqlSafe(format!(
        "set search_path to \"{schema}\""
    )))
    .await
    .unwrap();
    sqlx::raw_sql(include_str!("../migrations/0001_initial.sql"))
        .execute(&mut *conn)
        .await
        .unwrap();
    conn.execute(
        "create table schema_migrations (version bigint primary key, applied_at bigint not null)",
    )
    .await
    .unwrap();
    conn.execute("insert into schema_migrations values (1, 1)")
        .await
        .unwrap();
    conn.execute("insert into workbooks (id, title, seq, created_at, updated_at) values ('wb_before', 'Before', 0, 1, 2)").await.unwrap();
    conn.execute("insert into tokens (id, workbook_id, name, scope, hash, created_at) values ('t_before', 'wb_before', 'Old', 'edit', 'aa', 1)").await.unwrap();
    drop(conn);
    // The new server starts on it.
    let store = aster_web::pg::PgStore::connect(&url, Some(&schema))
        .await
        .unwrap();
    let kept = store.get_workbook("wb_before").await.unwrap().unwrap();
    assert_eq!((kept.title.as_str(), kept.owner), ("Before", None));
    assert_eq!(
        store.token_by_hash("aa").await.unwrap().unwrap().maker,
        None
    );
    assert_eq!(store.count_accounts().await.unwrap(), 0);
    // The first account takes it, and everything of accounts works.
    assert!(
        store
            .create_first_account(&account_row("a_1", "lin"), "hash")
            .await
            .unwrap()
    );
    assert_eq!(
        store
            .get_workbook("wb_before")
            .await
            .unwrap()
            .unwrap()
            .owner
            .as_deref(),
        Some("a_1")
    );
    assert_eq!(
        store.account_role("wb_before", "a_1").await.unwrap(),
        Some(Role::Owner)
    );
    store.drop_schema(&schema).await.unwrap();
}

#[tokio::test]
async fn postgres_migrations_run_once_and_a_second_server_starting_is_fine() {
    let Some(pg) = common::pg("postgres_migrations_run_once").await else {
        return;
    };
    // A second connection to the same schema runs the runner again.
    let url = std::env::var("ASTER_WEB_TEST_DATABASE_URL").unwrap();
    let schema = pg_schema(&pg);
    let second = aster_web::pg::PgStore::connect(&url, Some(&schema))
        .await
        .unwrap();
    assert!(second.list_workbooks().await.unwrap().is_empty());
    pg.finish().await;
}

fn pg_schema(pg: &common::PgTest) -> String {
    pg.schema().to_owned()
}
