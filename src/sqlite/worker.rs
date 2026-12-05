//! The one thread that owns a process's store connection, so Diesel's blocking calls stay off
//! the async loop.

use std::{
    io,
    sync::mpsc,
    thread::{self, JoinHandle},
};

use thiserror::Error;
use tokio::sync::oneshot;

use super::Store;

/// One piece of store work, run on the store's thread.
type Job = Box<dyn FnOnce(&mut Store) + Send>;

/// The thread that owns the store. Async code sends it a job and awaits the reply. Dropping the
/// worker lets the job in progress finish, then joins the thread.
#[derive(Debug)]
pub struct Worker {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

/// The store's thread couldn't be started.
#[derive(Debug, Error)]
pub enum SpawnError {
    /// The system refused the thread.
    #[error("cannot start the store's thread")]
    Thread(#[source] io::Error),
}

/// The store's thread has ended, so the job never ran or its reply was lost.
#[derive(Debug, Error)]
#[error("the store's thread has stopped")]
pub struct Stopped;

impl Worker {
    /// Move `store` onto a thread of its own.
    pub fn spawn(mut store: Store) -> Result<Self, SpawnError> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let thread = thread::Builder::new()
            .name("store".to_owned())
            .spawn(move || {
                for job in queue {
                    job(&mut store);
                }
            })
            .map_err(SpawnError::Thread)?;
        Ok(Self {
            jobs: Some(jobs),
            thread: Some(thread),
        })
    }

    /// Run `job` on the store's thread and return what it returns.
    pub async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Store) -> T + Send + 'static,
    ) -> Result<T, Stopped> {
        let (reply, answer) = oneshot::channel();
        let job: Job = Box::new(move |store| {
            // The caller may have stopped waiting; the work is done either way.
            let _ = reply.send(job(store));
        });
        self.jobs
            .as_ref()
            .ok_or(Stopped)?
            .send(job)
            .map_err(|_| Stopped)?;
        answer.await.map_err(|_| Stopped)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            // A job that panicked has already reported itself on standard error.
            let _ = thread.join();
        }
    }
}
