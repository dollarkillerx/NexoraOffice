//! The storage interface, on the in-memory store always and on PostgreSQL
//! when `ASTER_WEB_TEST_DATABASE_URL` is set.

mod common;

use std::sync::Arc;

use aster_web::book::{Note, Record};
use aster_web::protocol::{Author, EntryType, Op, Scope, User, UserKind};
use aster_web::store::{
    Appended, MemoryStore, OpRow, Storage, StoredKind, TokenRow, VersionRow, WorkbookRow,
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
