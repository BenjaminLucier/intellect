use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{Message, ToolCall};

/// One conversation: its messages and your state. It is everything a run needs, so a thread
/// that was saved can be loaded and run again later, by another process if need be.
///
/// ```
/// use intellect::Thread;
///
/// #[derive(Default)]
/// struct Notes(Vec<String>);
///
/// let mut thread = Thread::new().with_state(Notes::default());
/// thread.user("Remember that the meeting moved to Friday.");
///
/// thread.state.update(|notes| notes.0.push("meeting: Friday".into()));
/// assert_eq!(thread.state.get(|notes| notes.0.len()), 1);
/// ```
#[derive(Debug, Serialize, Deserialize)]
pub struct Thread<S = ()> {
    /// What a [`Store`](crate::Store) files the thread under.
    pub id: String,
    /// The conversation so far.
    pub messages: Vec<Message>,
    /// Your own data, saved and loaded with the thread.
    pub state: State<S>,
}

impl Thread {
    /// An empty thread with an id made from the clock and a counter. It is unique within one
    /// process; use [`Thread::with_id`] for an id of your own.
    pub fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self::with_id(format!("{nanos:x}-{count:x}"))
    }

    /// An empty thread with this id.
    pub fn with_id(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            messages: Vec::new(),
            state: State::new(()),
        }
    }

    /// Gives the thread your own state.
    pub fn with_state<S>(self, state: S) -> Thread<S> {
        Thread {
            id: self.id,
            messages: self.messages,
            state: State::new(state),
        }
    }
}

impl Default for Thread {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> Thread<S> {
    /// Adds what the person said.
    pub fn user(&mut self, text: impl Into<String>) -> &mut Self {
        self.messages.push(Message::user(text));
        self
    }

    /// The model's tool calls that have no result yet: the ones a paused run stopped before.
    ///
    /// Running the thread again runs them. To refuse one instead, push a
    /// [`ToolResult::error`](crate::ToolResult::error) for it first.
    pub fn pending_calls(&self) -> Vec<ToolCall> {
        let Some(last) = self
            .messages
            .iter()
            .rposition(|message| matches!(message, Message::Assistant(_)))
        else {
            return Vec::new();
        };
        let Message::Assistant(assistant) = &self.messages[last] else {
            return Vec::new();
        };
        assistant
            .tool_calls
            .iter()
            .filter(|call| {
                !self.messages[last + 1..].iter().any(
                    |message| matches!(message, Message::Tool(result) if result.call_id == call.id),
                )
            })
            .cloned()
            .collect()
    }
}

impl<S: Clone> Clone for Thread<S> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            messages: self.messages.clone(),
            state: State::new(self.state.get(S::clone)),
        }
    }
}

/// A thread's state, which tools running at the same time can all read and change.
///
/// Both methods take an ordinary closure, so the state is never held while a tool waits.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct State<S>(Mutex<S>);

impl<S> State<S> {
    /// Wraps `state`.
    pub fn new(state: S) -> Self {
        Self(Mutex::new(state))
    }

    /// Reads the state.
    pub fn get<R>(&self, read: impl FnOnce(&S) -> R) -> R {
        read(&self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Changes the state.
    ///
    /// Two tools running at the same time change it in whichever order they get here.
    pub fn update<R>(&self, change: impl FnOnce(&mut S) -> R) -> R {
        change(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The state itself, for code that holds the thread alone, as a hook does.
    pub fn get_mut(&mut self) -> &mut S {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the state out.
    pub fn into_inner(self) -> S {
        self.0.into_inner().unwrap_or_else(PoisonError::into_inner)
    }
}
