//! The calculation thread of one room.
//!
//! The formula engine is slow enough to matter and is not async, so each
//! room that has formulas to calculate owns a thread. The room sends it what
//! changed; it sends back every formula's result as a [`Command`] on the
//! room's own queue, marked with the generation it was started for. A
//! workbook that is read again (rows inserted, a sheet deleted) starts a new
//! generation; a result from an older one is dropped by the room.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use aster_calc::Formualizer;
use aster_sheets::{CalcEngine, Cancel, Computed, Edit, Workbook};
use tokio::sync::mpsc as tokio_mpsc;

use crate::room::Cmd;

pub enum Work {
    /// Read the workbook again. `first` is the calculation right after
    /// loading, which only brings values up to date.
    Reload {
        generation: u64,
        workbook: Arc<Workbook>,
        first: bool,
    },
    Edits {
        generation: u64,
        edits: Vec<Edit>,
    },
}

/// What came out of the thread.
pub struct Done {
    pub generation: u64,
    /// How many pieces of [`Work`] this answer stands for (some are merged).
    pub covers: u32,
    pub first: bool,
    pub results: Result<Vec<Computed>, String>,
}

pub struct CalcThread {
    tx: Sender<Work>,
}

impl CalcThread {
    pub fn start(room: tokio_mpsc::Sender<Cmd>) -> Self {
        let (tx, rx) = channel();
        // A thread that cannot start leaves the room without results; it is
        // reported and the room goes on serving what it has.
        if let Err(error) = std::thread::Builder::new()
            .name("aster-calc".into())
            .spawn(move || run(rx, room))
        {
            eprintln!("aster-web: cannot start a calculation thread: {error}");
        }
        Self { tx }
    }

    /// False when the thread is gone.
    pub fn send(&self, work: Work) -> bool {
        self.tx.send(work).is_ok()
    }
}

fn run(rx: Receiver<Work>, room: tokio_mpsc::Sender<Cmd>) {
    let mut engine: Option<(u64, Formualizer)> = None;
    let mut pending: Option<Work> = None;
    loop {
        let work = match pending.take() {
            Some(work) => work,
            None => match rx.recv() {
                Ok(work) => work,
                Err(_) => return,
            },
        };
        // Merge what is already waiting: edits of one generation into one
        // call, and anything before a reload not worth doing.
        let mut covers = 1u32;
        let mut work = work;
        while let Ok(next) = rx.try_recv() {
            match (&mut work, next) {
                (
                    Work::Edits { generation, edits },
                    Work::Edits {
                        generation: g,
                        edits: more,
                    },
                ) if *generation == g => {
                    edits.extend(more);
                    covers += 1;
                }
                (_, next) => {
                    // A different kind of work: answer what we have, then
                    // do this one.
                    pending = Some(next);
                    break;
                }
            }
        }
        let (generation, first, results) = match work {
            Work::Reload {
                generation,
                workbook,
                first,
            } => match Formualizer::load(&workbook) {
                Ok(mut loaded) => {
                    let results = loaded.apply(&[], &Cancel::new()).map_err(|e| e.to_string());
                    engine = results.is_ok().then_some((generation, loaded));
                    (generation, first, results)
                }
                Err(error) => {
                    engine = None;
                    (generation, first, Err(error.to_string()))
                }
            },
            Work::Edits { generation, edits } => {
                let results = match &mut engine {
                    Some((g, loaded)) if *g == generation => Some(
                        loaded
                            .apply(&edits, &Cancel::new())
                            .map_err(|e| e.to_string()),
                    ),
                    _ => None,
                };
                match results {
                    Some(results) => {
                        // An engine that failed is not trusted again until
                        // the workbook is read anew.
                        if results.is_err() {
                            engine = None;
                        }
                        (generation, false, results)
                    }
                    // No engine of that generation: its reload failed or was
                    // replaced. Nothing to say but that this is answered.
                    None => (generation, false, Ok(Vec::new())),
                }
            }
        };
        let done = Done {
            generation,
            covers,
            first,
            results,
        };
        if room.blocking_send(Cmd::CalcDone(done)).is_err() {
            return;
        }
    }
}
