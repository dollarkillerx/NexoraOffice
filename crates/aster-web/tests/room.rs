//! Rooms on the in-memory store: every kind of change, ordering, moving,
//! idempotence, undo, versions, tokens, and loading again.

mod common;

use aster_web::error::{Kind, reason};
use aster_web::protocol::{
    Axis, ClearWhat, EntryType, Op, Scope, StylePatch, UserKind, VersionKind,
};
use aster_web::protocol::DocKind;
use aster_web::room::{Caller, Cmd, Hub, Outbox};
use common::*;

async fn new_book(hub: &std::sync::Arc<aster_web::room::Hub>) -> String {
    let owner = account(hub, "owner").await;
    hub.create_doc(Some(&owner), DocKind::Sheet, Some("Test".into()), None)
        .await
        .unwrap()
        .id
}

#[tokio::test]
async fn every_kind_of_change_is_applied_numbered_and_listed_in_the_history() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let me = caller(1);
    let mut n = 0;
    let mut go = |op: Op| {
        n += 1;
        (op_id(n), op)
    };
    let steps = vec![
        put(1, &[(0, 0, "10"), (1, 0, "20"), (2, 0, "=SUM(A1:A2)")]),
        Op::Format {
            sheet: 1,
            range: range(0, 0, 0, 0),
            style: StylePatch {
                bold: Some(Some(true)),
                ..StylePatch::default()
            },
        },
        Op::Resize {
            sheet: 1,
            axis: Axis::Col,
            index: 0,
            count: 1,
            size: 150.0,
        },
        Op::Insert {
            sheet: 1,
            axis: Axis::Row,
            index: 0,
            count: 1,
        },
        Op::Clear {
            sheet: 1,
            range: range(1, 0, 1, 0),
            what: ClearWhat::All,
        },
        Op::Delete {
            sheet: 1,
            axis: Axis::Row,
            index: 0,
            count: 1,
        },
        Op::AddSheet {
            name: Some("Two".into()),
        },
        Op::RenameSheet {
            sheet: 2,
            name: "Second".into(),
        },
        Op::DeleteSheet { sheet: 2 },
    ];
    let count = steps.len();
    for (i, op) in steps.into_iter().enumerate() {
        let (id, op) = go(op);
        let seq = hub.apply(&wb, &me, &id, i as u64, op).await.unwrap();
        assert_eq!(seq, i as u64 + 1);
    }
    let history = hub.history(&wb, None, None).await.unwrap();
    assert_eq!(history.entries.len(), count);
    assert!(!history.more);
    // Newest first, with who and what.
    assert_eq!(history.entries[0].seq, count as u64);
    assert_eq!(history.entries[0].kind, EntryType::DeleteSheet);
    assert_eq!(history.entries[8].kind, EntryType::SetCells);
    assert_eq!(history.entries[8].by.name, "Person 1");
    assert_eq!(history.entries[8].cells, 3);
    // Paging.
    let page = hub.history(&wb, Some(4), Some(2)).await.unwrap();
    assert_eq!(
        page.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![3, 2]
    );
    assert!(page.more);
    // After the formula settles: the 10 above it was cleared, so 20 is left.
    let total = settled(|| async { shown(&hub, &wb, 1, 1, 0).await }).await;
    assert_eq!(total.as_deref(), Some("20"));
}

#[tokio::test]
async fn the_later_writer_wins_and_everyone_sees_the_same_order() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let (a, b) = (caller(1), caller(2));
    let (out_a, mut rx_a) = Outbox::new();
    let (out_b, mut rx_b) = Outbox::new();
    for (conn, who, out) in [(1, &a, out_a), (2, &b, out_b)] {
        hub.ask(&wb, |reply| Cmd::Join {
            subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
            role: Default::default(),
            conn,
            user: who.user.clone(),
            out: out.clone(),
            reply,
        })
        .await
        .unwrap();
    }
    hub.apply(&wb, &a, &op_id(1), 0, put(1, &[(0, 0, "from a")]))
        .await
        .unwrap();
    hub.apply(&wb, &b, &op_id(2), 0, put(1, &[(0, 0, "from b")]))
        .await
        .unwrap();
    assert_eq!(shown(&hub, &wb, 1, 0, 0).await.as_deref(), Some("from b"));
    // Both got both, in order, with who made them.
    for rx in [&mut rx_a, &mut rx_b] {
        let mut seqs = Vec::new();
        let mut names = Vec::new();
        while let Ok(text) = rx.try_recv() {
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            if v["method"] == "op.applied" {
                seqs.push(v["params"]["seq"].as_u64().unwrap());
                names.push(v["params"]["by"]["name"].as_str().unwrap().to_owned());
            }
        }
        assert_eq!(seqs, vec![1, 2]);
        assert_eq!(names, vec!["Person 1", "Person 2"]);
    }
}

#[tokio::test]
async fn a_change_made_against_an_old_seq_moves_with_inserted_rows_and_conflicts_with_deleted_ones()
{
    let hub = hub();
    let wb = new_book(&hub).await;
    let (a, b) = (caller(1), caller(2));
    hub.apply(&wb, &a, &op_id(1), 0, put(1, &[(5, 0, "five")]))
        .await
        .unwrap();
    // B saw seq 1 and writes to row 5; A inserts two rows above in between.
    hub.apply(
        &wb,
        &a,
        &op_id(2),
        1,
        Op::Insert {
            sheet: 1,
            axis: Axis::Row,
            index: 0,
            count: 2,
        },
    )
    .await
    .unwrap();
    hub.apply(&wb, &b, &op_id(3), 1, put(1, &[(5, 1, "beside")]))
        .await
        .unwrap();
    assert_eq!(shown(&hub, &wb, 1, 7, 1).await.as_deref(), Some("beside"));
    assert_eq!(shown(&hub, &wb, 1, 7, 0).await.as_deref(), Some("five"));
    // Rows 7 deleted by A; B, still at seq 3, writes there.
    hub.apply(
        &wb,
        &a,
        &op_id(4),
        3,
        Op::Delete {
            sheet: 1,
            axis: Axis::Row,
            index: 7,
            count: 1,
        },
    )
    .await
    .unwrap();
    let error = hub
        .apply(&wb, &b, &op_id(5), 3, put(1, &[(7, 3, "gone")]))
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::Conflict);
    // A sheet deleted: not found.
    hub.apply(&wb, &a, &op_id(6), 4, Op::AddSheet { name: None })
        .await
        .unwrap();
    hub.apply(&wb, &a, &op_id(7), 5, Op::DeleteSheet { sheet: 2 })
        .await
        .unwrap();
    let error = hub
        .apply(&wb, &b, &op_id(8), 5, put(2, &[(0, 0, "x")]))
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::NotFound);
    // Nothing was stored for the failures.
    assert_eq!(
        hub.history(&wb, None, Some(200))
            .await
            .unwrap()
            .entries
            .len(),
        6
    );
}

#[tokio::test]
async fn sending_a_change_again_with_its_op_id_changes_nothing() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let me = caller(1);
    let first = hub
        .apply(&wb, &me, &op_id(1), 0, put(1, &[(0, 0, "1")]))
        .await
        .unwrap();
    let again = hub
        .apply(&wb, &me, &op_id(1), 0, put(1, &[(0, 0, "1")]))
        .await
        .unwrap();
    assert_eq!(first, again);
    hub.apply(&wb, &me, &op_id(2), 1, put(1, &[(0, 1, "2")]))
        .await
        .unwrap();
    // An undo sent twice is one undo.
    let undone = hub.undo(&wb, &me, &op_id(3), true).await.unwrap();
    assert_eq!(hub.undo(&wb, &me, &op_id(3), true).await.unwrap(), undone);
    assert_eq!(shown(&hub, &wb, 1, 0, 1).await, None);
    assert_eq!(shown(&hub, &wb, 1, 0, 0).await.as_deref(), Some("1"));
    // Even with an older base_seq and after the room was dropped.
    let late = hub
        .apply(&wb, &me, &op_id(1), 0, put(1, &[(0, 0, "1")]))
        .await
        .unwrap();
    assert_eq!(late, first);
    assert_eq!(hub.history(&wb, None, None).await.unwrap().entries.len(), 3);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(hub.open_rooms(), 0, "the idle room was dropped");
    let after = hub
        .apply(&wb, &me, &op_id(1), 0, put(1, &[(0, 0, "1")]))
        .await
        .unwrap();
    assert_eq!(after, first);
    assert_eq!(hub.undo(&wb, &me, &op_id(3), true).await.unwrap(), undone);
    assert_eq!(hub.history(&wb, None, None).await.unwrap().entries.len(), 3);
    assert_eq!(shown(&hub, &wb, 1, 0, 1).await, None);
}

#[tokio::test]
async fn undo_and_redo_belong_to_the_caller_and_stop_at_someone_elses_change() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let (a, b) = (caller(1), caller(2));
    hub.apply(&wb, &a, &op_id(1), 0, put(1, &[(0, 0, "a1")]))
        .await
        .unwrap();
    hub.apply(&wb, &b, &op_id(2), 1, put(1, &[(1, 0, "b1")]))
        .await
        .unwrap();
    hub.apply(&wb, &a, &op_id(3), 2, put(1, &[(0, 0, "a2")]))
        .await
        .unwrap();
    hub.apply(&wb, &b, &op_id(4), 3, put(1, &[(0, 0, "b2")]))
        .await
        .unwrap();
    // A's latest change was overwritten by B: undo is a conflict.
    let error = hub.undo(&wb, &a, &op_id(5), true).await.unwrap_err();
    assert_eq!(error.kind, Kind::Conflict);
    assert_eq!(shown(&hub, &wb, 1, 0, 0).await.as_deref(), Some("b2"));
    // B can undo its own twice; the second touches a cell A wrote after b1.
    hub.undo(&wb, &b, &op_id(6), true).await.unwrap();
    assert_eq!(shown(&hub, &wb, 1, 0, 0).await.as_deref(), Some("a2"));
    let seq = hub.undo(&wb, &b, &op_id(7), true).await.unwrap();
    assert_eq!(seq, 6);
    assert_eq!(shown(&hub, &wb, 1, 1, 0).await, None);
    let error = hub.undo(&wb, &b, &op_id(8), true).await.unwrap_err();
    assert_eq!(error.reason, Some(reason::NOTHING_TO_UNDO));
    hub.undo(&wb, &b, &op_id(9), false).await.unwrap();
    assert_eq!(shown(&hub, &wb, 1, 1, 0).await.as_deref(), Some("b1"));
    // The history says what it was.
    let history = hub.history(&wb, None, Some(3)).await.unwrap();
    assert_eq!(history.entries[0].kind, EntryType::Redo);
    assert_eq!(history.entries[1].kind, EntryType::Undo);
}

#[tokio::test]
async fn named_automatic_and_before_restore_versions() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let me = caller(1);
    hub.apply(&wb, &me, &op_id(1), 0, put(1, &[(0, 0, "old")]))
        .await
        .unwrap();
    let named = hub.create_version(&wb, &me, "  First  ").await.unwrap();
    assert_eq!(named.name, "First");
    assert_eq!(named.kind, VersionKind::Named);
    assert_eq!(named.seq, 1);
    assert_eq!(named.by.as_ref().unwrap().name, "Person 1");
    assert!(named.size > 100);
    let error = hub.create_version(&wb, &me, "   ").await.unwrap_err();
    assert_eq!(error.kind, Kind::InvalidParams);
    hub.apply(
        &wb,
        &me,
        &op_id(2),
        1,
        put(1, &[(0, 0, "new"), (1, 0, "extra")]),
    )
    .await
    .unwrap();
    // Previewing the version reads it, and the current state is untouched.
    let info = hub.info(&wb, Some(named.id.clone())).await.unwrap();
    assert_eq!(info.sheets.len(), 1);
    let old = hub
        .cells(&wb, 1, range(0, 0, 3, 3), Some(named.id.clone()))
        .await
        .unwrap();
    assert_eq!(old.cells.len(), 1);
    assert_eq!(old.cells[0].t.as_deref(), Some("old"));
    assert_eq!(shown(&hub, &wb, 1, 0, 0).await.as_deref(), Some("new"));
    let error = hub.info(&wb, Some("v_nothing".into())).await.unwrap_err();
    assert_eq!(error.kind, Kind::NotFound);
    // Restore.
    let (out, mut rx) = Outbox::new();
    hub.ask(&wb, |reply| Cmd::Join {
        subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
        role: Default::default(),
        conn: 1,
        user: me.user.clone(),
        out: out.clone(),
        reply,
    })
    .await
    .unwrap();
    let seq = hub.restore(&wb, &me, &named.id).await.unwrap();
    assert_eq!(seq, 3);
    assert_eq!(shown(&hub, &wb, 1, 0, 0).await.as_deref(), Some("old"));
    assert_eq!(shown(&hub, &wb, 1, 1, 0).await, None);
    let mut methods = Vec::new();
    while let Ok(text) = rx.try_recv() {
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        methods.push(v["method"].as_str().unwrap().to_owned());
    }
    assert!(
        methods.contains(&"doc.reset".to_owned()),
        "{methods:?}"
    );
    assert!(methods.contains(&"versions.changed".to_owned()));
    let versions = hub.versions(&wb).await.unwrap();
    let kinds: Vec<VersionKind> = versions.iter().map(|v| v.kind).collect();
    assert!(kinds.contains(&VersionKind::BeforeRestore));
    let before = versions
        .iter()
        .find(|v| v.kind == VersionKind::BeforeRestore)
        .unwrap();
    assert_eq!(before.seq, 2);
    // The before-restore version holds what was there.
    let kept = hub
        .cells(&wb, 1, range(0, 0, 3, 3), Some(before.id.clone()))
        .await
        .unwrap();
    assert_eq!(kept.cells.len(), 2);
    // The history is kept and says so; the change after the restore works.
    let history = hub.history(&wb, None, None).await.unwrap();
    assert_eq!(history.entries.len(), 3);
    assert_eq!(history.entries[0].kind, EntryType::Restore);
    assert_eq!(history.entries[0].detail.as_deref(), Some("First"));
    hub.apply(&wb, &me, &op_id(3), 3, put(1, &[(2, 2, "after")]))
        .await
        .unwrap();
    // Undo after a restore cannot go back past it.
    let error = hub.undo(&wb, &me, &op_id(4), true).await;
    assert!(error.is_ok());
    let error = hub.undo(&wb, &me, &op_id(5), true).await.unwrap_err();
    assert_eq!(error.reason, Some(reason::NOTHING_TO_UNDO));
    // And all of it loads again: restore replays from the stored version.
    drop(rx);
    hub.ask(&wb, |reply| Cmd::Inspect {
        f: Box::new(|_, _| serde_json::json!(1)),
        reply,
    })
    .await
    .unwrap();
    hub.tell_open(&wb, Cmd::Leave { conn: 1 }).await;
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert_eq!(hub.open_rooms(), 0);
    assert_eq!(shown(&hub, &wb, 1, 0, 0).await.as_deref(), Some("old"));
    assert_eq!(shown(&hub, &wb, 1, 1, 0).await, None);
    let error = hub.restore(&wb, &me, "v_missing").await.unwrap_err();
    assert_eq!(error.kind, Kind::NotFound);
}

#[tokio::test]
async fn an_automatic_version_every_200_changes_and_when_the_last_person_leaves() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let me = caller(1);
    let (out, _rx) = Outbox::new();
    hub.ask(&wb, |reply| Cmd::Join {
        subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
        role: Default::default(),
        conn: 1,
        user: me.user.clone(),
        out: out.clone(),
        reply,
    })
    .await
    .unwrap();
    for i in 0..199u64 {
        hub.apply(&wb, &me, &op_id(i), i, put(1, &[((i % 50) as u32, 0, "1")]))
            .await
            .unwrap();
    }
    assert!(hub.versions(&wb).await.unwrap().is_empty());
    hub.apply(&wb, &me, &op_id(199), 199, put(1, &[(0, 1, "1")]))
        .await
        .unwrap();
    let versions = hub.versions(&wb).await.unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].kind, VersionKind::Auto);
    assert_eq!(versions[0].seq, 200);
    assert_eq!(versions[0].by, None);
    assert_eq!(versions[0].name, "");
    // Leaving with nothing changed since adds none; with a change it does.
    hub.apply(&wb, &me, &op_id(200), 200, put(1, &[(0, 2, "1")]))
        .await
        .unwrap();
    hub.ask(&wb, |reply| Cmd::Inspect {
        f: Box::new(|_, _| serde_json::json!(1)),
        reply,
    })
    .await
    .unwrap();
    hub.tell_open(&wb, Cmd::Leave { conn: 1 }).await;
    let versions = settled(|| async { hub.versions(&wb).await.unwrap().len() }).await;
    assert_eq!(versions, 2);
    let versions = hub.versions(&wb).await.unwrap();
    assert_eq!(versions[0].seq, 201);
}

#[tokio::test]
async fn only_the_newest_20_automatic_versions_stay_and_one_a_restore_names_is_kept() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let me = caller(1);
    let mut n = 0u64;
    // 3 automatic versions, then restore the first one.
    for _ in 0..600 {
        hub.apply(
            &wb,
            &me,
            &op_id(n),
            n,
            put(1, &[((n % 40) as u32, (n % 3) as u32, "7")]),
        )
        .await
        .unwrap();
        n += 1;
    }
    let versions = hub.versions(&wb).await.unwrap();
    assert_eq!(versions.len(), 3);
    let first = versions.iter().find(|v| v.seq == 200).unwrap().clone();
    hub.restore(&wb, &me, &first.id).await.unwrap();
    n += 1;
    // Many more automatic versions: far more than 20.
    for _ in 0..(200 * 24) {
        hub.apply(
            &wb,
            &me,
            &op_id(n + 1000),
            n,
            put(1, &[((n % 40) as u32, (n % 3) as u32, "8")]),
        )
        .await
        .unwrap();
        n += 1;
    }
    let versions = hub.versions(&wb).await.unwrap();
    let autos: Vec<_> = versions
        .iter()
        .filter(|v| v.kind == VersionKind::Auto)
        .collect();
    // The newest 20, plus the one a restore refers to.
    assert_eq!(
        autos.len(),
        21,
        "{:?}",
        autos.iter().map(|v| v.seq).collect::<Vec<_>>()
    );
    assert!(autos.iter().any(|v| v.id == first.id));
    // It still loads: the whole thing replays from the version.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let _ = hub.info(&wb, Some(first.id.clone())).await.unwrap();
    let history = hub.history(&wb, None, Some(1)).await.unwrap();
    assert_eq!(history.entries[0].seq, n);
}

#[tokio::test]
async fn tokens_have_a_scope_a_counter_and_can_be_revoked() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let owner = owner_of(&hub, &wb).await;
    let (info, secret) = hub
        .create_token(&wb, Some(&owner), " Claude ", Scope::Edit)
        .await
        .unwrap();
    assert_eq!(info.name, "Claude");
    assert_eq!(info.calls, 0);
    assert!(secret.starts_with("ast_") && secret.len() == 47);
    let row = hub.authenticate(&secret).await.unwrap();
    assert_eq!(row.doc, wb);
    assert_eq!(row.scope, Scope::Edit);
    hub.authenticate(&secret).await.unwrap();
    let listed = hub.tokens(&wb, None).await.unwrap();
    assert_eq!(listed[0].calls, 2);
    assert!(listed[0].last_used_at.is_some());
    // An AI token's changes are by an AI, with the token's name.
    let who = aster_web::room::token_caller(&row);
    hub.apply(&wb, &who, &op_id(1), 0, put(1, &[(0, 0, "robot")]))
        .await
        .unwrap();
    let history = hub.history(&wb, None, None).await.unwrap();
    assert_eq!(history.entries[0].by.kind, UserKind::Ai);
    assert_eq!(history.entries[0].by.name, "Claude");
    // It cannot write a formula that reaches outside.
    let error = hub
        .apply(
            &wb,
            &who,
            &op_id(2),
            1,
            put(1, &[(1, 0, "=WEBSERVICE(\"http://x.example\")")]),
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason, Some(reason::FORMULA_REACHES_OUTSIDE));
    // Revoked, it is not known any more; another token still is.
    let (_, other) = hub
        .create_token(&wb, Some(&owner), "Other", Scope::Read)
        .await
        .unwrap();
    hub.revoke_token(&wb, &info.id, None).await.unwrap();
    assert_eq!(
        hub.authenticate(&secret).await.unwrap_err().kind,
        Kind::Unauthorized
    );
    hub.authenticate(&other).await.unwrap();
    assert_eq!(
        hub.authenticate("ast_nonsense").await.unwrap_err().kind,
        Kind::Unauthorized
    );
    assert_eq!(
        hub.authenticate("nonsense").await.unwrap_err().kind,
        Kind::Unauthorized
    );
    let error = hub.revoke_token(&wb, "t_missing", None).await.unwrap_err();
    assert_eq!(error.kind, Kind::NotFound);
    assert!(hub.tokens(&wb, None).await.unwrap()[1].revoked);
}

#[tokio::test]
async fn limits_and_missing_things() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let me = caller(1);
    let many: Vec<(u32, u32, &str)> = (0..50_001).map(|i| (i, 0, "1")).collect();
    let error = hub
        .apply(&wb, &me, &op_id(1), 0, put(1, &many))
        .await
        .unwrap_err();
    assert_eq!(error.reason, Some(reason::TOO_MANY_CELLS));
    let error = hub.info("wb_missing", None).await.unwrap_err();
    assert_eq!(error.kind, Kind::NotFound);
    let error = hub
        .cells(&wb, 9, range(0, 0, 1, 1), None)
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::NotFound);
    // A range over 20,000 cells is cut, and the answer says to what.
    let cut = hub.cells(&wb, 1, range(0, 0, 999, 99), None).await.unwrap();
    assert!(
        u64::from(cut.range.r1 - cut.range.r0 + 1) * u64::from(cut.range.c1 - cut.range.c0 + 1)
            <= 20_000
    );
    assert_eq!(hub.history(&wb, None, None).await.unwrap().entries.len(), 0);
    let error = hub
        .create_doc(None, DocKind::Sheet, None, Some(b"not a zip".to_vec()))
        .await
        .unwrap_err();
    assert_eq!(error.kind, Kind::BadFile);
}

#[tokio::test]
async fn a_room_loaded_again_answers_with_its_formulas_already_calculated() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let me = caller(1);
    hub.apply(
        &wb,
        &me,
        &op_id(1),
        0,
        put(1, &[(0, 0, "4"), (1, 0, "=A1*A1"), (2, 0, "=SUM(A1:A2)")]),
    )
    .await
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(hub.open_rooms(), 0);
    // No waiting for the calculation: the first read already has it.
    assert_eq!(shown(&hub, &wb, 1, 1, 0).await.as_deref(), Some("16"));
    assert_eq!(shown(&hub, &wb, 1, 2, 0).await.as_deref(), Some("20"));
}

/// Two people whose usual colours are the same.
fn colliding() -> (Caller, Caller) {
    let first = person("collide-first-0000", "First");
    for n in 0..500 {
        let other = person(&format!("collide-other-{n:04}"), "Second");
        if other.color == first.color {
            let wrap = |user| Caller { user, ai: false };
            return (wrap(first), wrap(other));
        }
    }
    panic!("no colliding id found");
}

async fn join(
    hub: &std::sync::Arc<Hub>,
    wb: &str,
    conn: u64,
    who: &Caller,
) -> Vec<aster_web::protocol::Presence> {
    let (out, rx) = Outbox::new();
    std::mem::forget(rx);
    hub.ask(wb, |reply| Cmd::Join {
        subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
        role: Default::default(),
        conn,
        user: who.user.clone(),
        out: out.clone(),
        reply,
    })
    .await
    .unwrap()
    .users
}

#[tokio::test]
async fn each_member_of_a_room_has_a_colour_of_their_own() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let (a, b) = colliding();
    assert_eq!(a.user.color, b.user.color);
    let users = join(&hub, &wb, 1, &a).await;
    assert_eq!(users[0].user.color, a.user.color, "the usual one when free");
    let users = join(&hub, &wb, 2, &b).await;
    assert_eq!(users.len(), 2);
    assert_ne!(users[0].user.color, users[1].user.color);
    let theirs = users
        .iter()
        .find(|p| p.user.id == b.user.id)
        .unwrap()
        .user
        .color
        .clone();
    assert!(aster_web::ids::PALETTE.contains(&theirs.as_str()));
    // A change made by the second person is shown in the room's colour.
    let (out, mut rx) = Outbox::new();
    hub.ask(&wb, |reply| Cmd::Join {
        subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
        role: Default::default(),
        conn: 3,
        user: caller(9).user,
        out: out.clone(),
        reply,
    })
    .await
    .unwrap();
    hub.apply(&wb, &b, &op_id(1), 0, put(1, &[(0, 0, "x")]))
        .await
        .unwrap();
    let mut by = None;
    while let Ok(text) = rx.try_recv() {
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        if v["method"] == "op.applied" {
            by = Some(v["params"]["by"]["color"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(by.as_deref(), Some(theirs.as_str()));
    let history = hub.history(&wb, None, Some(10)).await.unwrap().entries;
    assert_eq!(history[0].by.color, theirs);
    // A token that is not a member also avoids the colours of the present.
    let token = Caller {
        user: aster_web::protocol::User {
            kind: aster_web::protocol::UserKind::Ai,
            ..a.user.clone()
        },
        ai: true,
    };
    let token = Caller {
        user: aster_web::protocol::User {
            id: "t_other".into(),
            ..token.user
        },
        ai: true,
    };
    hub.apply(&wb, &token, &op_id(2), 1, put(1, &[(1, 0, "y")]))
        .await
        .unwrap();
    let history = hub.history(&wb, None, Some(10)).await.unwrap().entries;
    let ai = history.iter().find(|e| e.by.id == "t_other").unwrap();
    let present: Vec<String> = join_colors(&hub, &wb).await;
    assert!(
        !present.contains(&ai.by.color),
        "{present:?} {}",
        ai.by.color
    );
}

async fn join_colors(hub: &std::sync::Arc<Hub>, wb: &str) -> Vec<String> {
    let (out, rx) = Outbox::new();
    std::mem::forget(rx);
    let me = caller(77);
    let users = hub
        .ask(wb, |reply| Cmd::Join {
            subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
            role: Default::default(),
            conn: 99,
            user: me.user.clone(),
            out: out.clone(),
            reply,
        })
        .await
        .unwrap()
        .users;
    hub.tell(wb, Cmd::Leave { conn: 99 }).await;
    users
        .into_iter()
        .filter(|p| p.user.id != caller(77).user.id)
        .map(|p| p.user.color)
        .collect()
}

#[tokio::test]
async fn a_colour_is_free_again_when_its_member_leaves() {
    let hub = hub();
    let wb = new_book(&hub).await;
    let (a, b) = colliding();
    join(&hub, &wb, 1, &a).await;
    let users = join(&hub, &wb, 2, &b).await;
    assert_ne!(users[0].user.color, users[1].user.color);
    hub.tell(&wb, Cmd::Leave { conn: 1 }).await;
    hub.tell(&wb, Cmd::Leave { conn: 2 }).await;
    // Alone again: the usual colour. A rejoin of the first keeps theirs, and
    // the second is moved aside again.
    let users = join(&hub, &wb, 3, &b).await;
    assert_eq!(users[0].user.color, b.user.color);
    let users = join(&hub, &wb, 4, &a).await;
    let mine = users.iter().find(|p| p.user.id == a.user.id).unwrap();
    assert_ne!(mine.user.color, b.user.color);
    hub.tell(&wb, Cmd::Leave { conn: 3 }).await;
    let users = join(&hub, &wb, 5, &caller(5)).await;
    assert_eq!(users.len(), 2);
}
