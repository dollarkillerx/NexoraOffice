//! A stand-in for the event loop in tests of the whole chain: the thread the
//! assistant runs on posts its work for the interface thread to a channel,
//! and the test's own thread, which owns the window and the shell, carries
//! it out while the other thread runs. The tools, the policy and the host
//! are the ones the program uses; only the way work reaches the interface
//! thread differs.

use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use super::*;

thread_local! {
    static STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A window of the test backend; the backend is set up once per thread.
pub(crate) fn window() -> AppWindow {
    if !STARTED.with(|started| started.replace(true)) {
        i_slint_backend_testing::init_no_event_loop();
    }
    AppWindow::new().expect("the window")
}

type Job = Box<dyn FnOnce(&AppWindow, &mut Shell) + Send>;

pub(crate) struct Bridge {
    sender: Mutex<Sender<Job>>,
}

impl Bridge {
    pub(crate) fn new() -> (Bridge, Receiver<Job>) {
        let (sender, receiver) = mpsc::channel();
        (
            Bridge {
                sender: Mutex::new(sender),
            },
            receiver,
        )
    }
}

impl UiLink for Bridge {
    fn post(&self, job: Job) -> bool {
        self.sender
            .lock()
            .is_ok_and(|sender| sender.send(job).is_ok())
    }
}

impl UiLink for std::sync::Arc<Bridge> {
    fn post(&self, job: Job) -> bool {
        (**self).post(job)
    }
}

/// Run `work` on a thread of its own while this thread carries out what it
/// posts, and give back what it returned.
pub(crate) fn pump<R: Send>(
    ui: &AppWindow,
    shell: &mut Shell,
    jobs: &Receiver<Job>,
    work: impl FnOnce() -> R + Send,
) -> R {
    std::thread::scope(|scope| {
        let handle = scope.spawn(work);
        loop {
            match jobs.recv_timeout(Duration::from_millis(2)) {
                Ok(job) => job(ui, shell),
                Err(RecvTimeoutError::Timeout) if handle.is_finished() => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        // What was posted just before it ended.
        while let Ok(job) = jobs.try_recv() {
            job(ui, shell);
        }
        handle.join().expect("the work thread did not panic")
    })
}
