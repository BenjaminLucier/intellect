use std::collections::HashMap;
use std::future::ready;
use std::sync::{Arc, Mutex, PoisonError};

use crate::{Error, Hook, Message, Outcome, Thread};

/// Somewhere threads are kept: a database, files, a cache. A thread is saved whole, messages
/// and state together.
///
/// The crate ships [`MemoryStore`]. Implement this for wherever yours live.
#[expect(
    async_fn_in_trait,
    reason = "requiring Send would rule out single-threaded runtimes"
)]
pub trait Store<S = ()> {
    /// The thread saved under `id`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`Error::Store`] when the store can't be read.
    async fn load(&self, id: &str) -> Result<Option<Thread<S>>, Error>;

    /// Saves the thread under its id, in place of what was there.
    ///
    /// # Errors
    ///
    /// [`Error::Store`] when the store can't be written.
    async fn save(&self, thread: &Thread<S>) -> Result<(), Error>;
}

impl<S, T: Store<S>> Store<S> for &T {
    async fn load(&self, id: &str) -> Result<Option<Thread<S>>, Error> {
        (**self).load(id).await
    }

    async fn save(&self, thread: &Thread<S>) -> Result<(), Error> {
        (**self).save(thread).await
    }
}

impl<S, T: Store<S>> Store<S> for Arc<T> {
    async fn load(&self, id: &str) -> Result<Option<Thread<S>>, Error> {
        (**self).load(id).await
    }

    async fn save(&self, thread: &Thread<S>) -> Result<(), Error> {
        (**self).save(thread).await
    }
}

/// A [`Store`] that keeps threads in memory, for tests and programs that don't outlive their
/// conversations.
#[derive(Debug)]
pub struct MemoryStore<S = ()> {
    threads: Mutex<HashMap<String, Thread<S>>>,
}

impl<S> MemoryStore<S> {
    /// An empty store.
    pub fn new() -> Self {
        Self {
            threads: Mutex::new(HashMap::new()),
        }
    }
}

impl<S> Default for MemoryStore<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Clone> Store<S> for MemoryStore<S> {
    fn load(&self, id: &str) -> impl Future<Output = Result<Option<Thread<S>>, Error>> {
        let threads = self.threads.lock().unwrap_or_else(PoisonError::into_inner);
        ready(Ok(threads.get(id).cloned()))
    }

    fn save(&self, thread: &Thread<S>) -> impl Future<Output = Result<(), Error>> {
        let mut threads = self.threads.lock().unwrap_or_else(PoisonError::into_inner);
        threads.insert(thread.id.clone(), thread.clone());
        ready(Ok(()))
    }
}

/// The [`Hook`] that saves the thread to a [`Store`] after every message a run adds, and when
/// the run ends. [`Agent::store`](crate::Agent::store) adds it.
///
/// It saves the whole thread each time. A store for long threads can compare with what it
/// has and write only what is new.
pub struct Persist<T>(pub T);

impl<S, T: Store<S>> Hook<S> for Persist<T> {
    async fn on_message(&self, thread: &Thread<S>, _: &Message) -> Result<(), Error> {
        self.0.save(thread).await
    }

    async fn on_end(&self, thread: &mut Thread<S>, _: &Outcome) -> Result<(), Error> {
        self.0.save(thread).await
    }
}
