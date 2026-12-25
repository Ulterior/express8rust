// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Threads.

use std::sync::{Mutex, MutexGuard};

use rayon::prelude::*;
use rayon::{ThreadPool, ThreadPoolBuilder};

/// Runs tasks on several threads. They are handed out one at a time, so that uneven ones balance themselves.
pub struct Workers {
    pool: Option<ThreadPool>,
    pub count: usize,
}

impl Workers {
    pub fn new(count: usize) -> Self {
        // if the system gives no threads, do everything on the calling one
        let pool = if count > 1 { ThreadPoolBuilder::new().num_threads(count).build().ok() } else { None };
        Self { count: if pool.is_some() { count } else { 1 }, pool }
    }

    /// Gives each item to the task, together with the number of the thread, 0 ... count - 1. Returns the results in the
    /// order of the items.
    pub fn run<T: Send, R: Send>(&self, items: Vec<T>, task: impl Fn(T, usize) -> R + Sync) -> Vec<R> {
        match &self.pool {
            Some(pool) if items.len() > 1 => pool.install(|| {
                let numbered = |item| task(item, rayon::current_thread_index().unwrap_or(0));
                items.into_par_iter().with_max_len(1).map(numbered).collect()
            }),
            _ => items.into_iter().map(|item| task(item, 0)).collect(),
        }
    }
}

/// Working memory for each thread.
pub struct PerWorker<T>(Vec<Mutex<T>>);

impl<T> PerWorker<T> {
    pub fn new(workers: &Workers, make: impl Fn() -> T) -> Self {
        Self((0..workers.count).map(|_| Mutex::new(make())).collect())
    }
    /// That of one thread. Nobody else uses it, so this never waits.
    pub fn of(&self, worker: usize) -> MutexGuard<'_, T> {
        self.0[worker].lock().unwrap_or_else(|error| error.into_inner())
    }
}
