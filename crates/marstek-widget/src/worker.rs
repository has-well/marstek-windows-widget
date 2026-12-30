//! Threads that talk to the batteries, so that the window never waits for the network.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use marstek_core::{
    clock::Now,
    protocol::{
        BatteryError, Command, CommandJob, FoundBattery, PollJob, PollReport, RpcClient, Search, execute,
        find_batteries, poll,
    },
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::PostMessageW,
};

/// Something to do.
#[derive(Debug)]
pub enum Task {
    Poll(Box<PollJob>),
    Command(CommandJob),
}

/// What came out of it, with the number of the battery.
#[derive(Debug)]
pub enum Outcome {
    Poll(u32, Box<PollReport>),
    Command(u32, Command, Result<(), BatteryError>),
    Found(Vec<FoundBattery>),
}

/// Threads for all batteries: one that does not answer must not delay the others.
#[derive(Debug)]
pub struct Workers {
    window: HWND,
    message: u32,
    threads: HashMap<u32, Sender<Task>>,
    outbox: Sender<Outcome>,
    outcomes: Receiver<Outcome>,
}

impl Workers {
    /// The threads post `message` to the window when a task is done.
    pub fn new(window: HWND, message: u32) -> Self {
        let (outbox, outcomes) = channel();
        Self {
            window,
            message,
            threads: HashMap::new(),
            outbox,
            outcomes,
        }
    }

    /// Hands over a task for a battery.
    pub fn send(&mut self, id: u32, task: Task) {
        let outbox = Outbox::new(self);
        let thread = self.threads.entry(id).or_insert_with(|| start(id, outbox));
        if thread.send(task).is_err() {
            log::error!("The connection thread has stopped");
        }
    }

    /// Looks for batteries on the network.
    pub fn search(&self, search: Search) {
        let outbox = Outbox::new(self);
        thread::spawn(move || outbox.send(Outcome::Found(find_batteries(&search))));
    }

    /// Ends the thread of a removed battery.
    pub fn stop(&mut self, id: u32) {
        self.threads.remove(&id);
    }

    /// Next finished task.
    pub fn next(&self) -> Option<Outcome> {
        self.outcomes.try_recv().ok()
    }
}

/// Starts a thread. It ends when nobody can send tasks any more.
fn start(id: u32, outbox: Outbox) -> Sender<Task> {
    let (tasks, inbox) = channel();
    thread::spawn(move || {
        let mut client = RpcClient::default();
        for task in inbox {
            outbox.send(match task {
                Task::Poll(job) => Outcome::Poll(id, Box::new(poll(&mut client, &job, Now::current))),
                Task::Command(job) => {
                    let result = execute(&mut client, &job);
                    Outcome::Command(id, job.command, result)
                }
            });
        }
    });
    tasks
}

/// Delivers results to the window.
struct Outbox {
    results: Sender<Outcome>,
    window: usize,
    message: u32,
}

impl Outbox {
    fn new(workers: &Workers) -> Self {
        Self {
            results: workers.outbox.clone(),
            window: workers.window.0 as usize,
            message: workers.message,
        }
    }

    fn send(&self, outcome: Outcome) {
        if self.results.send(outcome).is_ok() {
            let window = Some(HWND(self.window as *mut _));
            // SAFETY: a message to a window that is already closed only returns an error.
            let _ = unsafe { PostMessageW(window, self.message, WPARAM(0), LPARAM(0)) };
        }
    }
}
