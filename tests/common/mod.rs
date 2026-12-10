#![allow(dead_code, reason = "each test binary uses some of these")]

use std::collections::VecDeque;
use std::future::ready;
use std::sync::Mutex;

use intellect::{Assistant, Error, Model, Request, Response, ToolCall};
use serde_json::Value;

/// A model that gives the replies it was made with, in order, and keeps the requests it got.
pub(crate) struct Script {
    replies: Mutex<VecDeque<Assistant>>,
    requests: Mutex<Vec<Request>>,
}

impl Script {
    pub(crate) fn new(replies: impl IntoIterator<Item = Assistant>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }
}

impl Model for Script {
    fn complete(&self, request: &Request) -> impl Future<Output = Result<Response, Error>> {
        self.requests.lock().unwrap().push(request.clone());
        let reply = self.replies.lock().unwrap().pop_front();
        ready(
            reply
                .map(Response::from)
                .ok_or_else(|| Error::model("the script has no more replies")),
        )
    }
}

/// A reply that calls `name` once, with the call id `id`.
pub(crate) fn call(id: &str, name: &str, arguments: Value) -> ToolCall {
    ToolCall::new(id, name, arguments)
}
