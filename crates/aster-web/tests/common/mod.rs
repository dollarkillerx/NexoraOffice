//! Helpers the integration tests share.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use aster_web::protocol::{CellInput, Op, Range};
use aster_web::room::{Caller, Hub, person};
use aster_web::store::MemoryStore;

pub fn caller(n: u32) -> Caller {
    Caller {
        user: person(&format!("client-number-{n:08}"), &format!("Person {n}")),
        ai: false,
    }
}

pub fn hub() -> Arc<Hub> {
    Hub::new(Arc::new(MemoryStore::new()), Duration::from_millis(40))
}

pub fn op_id(n: u64) -> String {
    format!("op-{n:016}")
}

pub fn put(sheet: u32, cells: &[(u32, u32, &str)]) -> Op {
    Op::SetCells {
        sheet,
        cells: cells
            .iter()
            .map(|(r, c, input)| CellInput {
                r: *r,
                c: *c,
                input: (*input).to_owned(),
            })
            .collect(),
    }
}

pub fn range(r0: u32, c0: u32, r1: u32, c1: u32) -> Range {
    Range { r0, c0, r1, c1 }
}

/// What a cell shows, `None` for a blank one.
pub async fn shown(hub: &Arc<Hub>, wb: &str, sheet: u32, r: u32, c: u32) -> Option<String> {
    let result = hub.cells(wb, sheet, range(r, c, r, c), None).await.unwrap();
    result
        .cells
        .into_iter()
        .find(|cell| cell.r == r && cell.c == c)
        .and_then(|cell| cell.t)
}

/// Wait until what `read` gives stops changing (the calculation thread
/// answers a little after a change does).
pub async fn settled<T: PartialEq + std::fmt::Debug, F, Fut>(mut read: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let mut last = read().await;
    let mut same = 0;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(15)).await;
        let now = read().await;
        if now == last {
            same += 1;
            if same >= 4 {
                return now;
            }
        } else {
            same = 0;
            last = now;
        }
    }
    last
}

/// A PostgreSQL store in a schema of its own, if the test database is set;
/// otherwise the test says it was skipped and returns `None`.
pub struct PgTest {
    pub store: Arc<aster_web::pg::PgStore>,
    schema: String,
}

pub async fn pg(test: &str) -> Option<PgTest> {
    let Ok(url) = std::env::var("ASTER_WEB_TEST_DATABASE_URL") else {
        println!("skipped: {test} (ASTER_WEB_TEST_DATABASE_URL is not set)");
        return None;
    };
    let schema = aster_web::ids::new_id("aster_test").unwrap();
    let store = aster_web::pg::PgStore::connect(&url, Some(&schema))
        .await
        .unwrap_or_else(|e| panic!("the test database: {e}"));
    Some(PgTest {
        store: Arc::new(store),
        schema,
    })
}

impl PgTest {
    pub fn hub(&self) -> Arc<Hub> {
        Hub::new(self.store.clone(), Duration::from_millis(40))
    }

    pub fn schema(&self) -> &str {
        &self.schema
    }

    /// Remove the schema of the test.
    pub async fn finish(self) {
        self.store.drop_schema(&self.schema).await.unwrap();
    }
}
