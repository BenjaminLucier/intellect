//! Keeping a long thread short: dropping the oldest messages, or summarizing them.
//! Run with `cargo run --example compaction`.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins for models answer at once"
)]

use std::collections::VecDeque;
use std::sync::Mutex;

use intellect::{
    Agent, Assistant, DropOldest, Error, Message, Model, Request, Response, Summarize, Thread,
};

/// Stands in for a model: it gives the replies it was made with, in order, and keeps the
/// requests it was sent.
struct Script {
    replies: Mutex<VecDeque<Assistant>>,
    requests: Mutex<Vec<Request>>,
}

impl Script {
    fn new(replies: impl IntoIterator<Item = Assistant>) -> Self {
        Self {
            replies: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }
}

impl Model for Script {
    async fn complete(&self, request: &Request) -> Result<Response, Error> {
        self.requests.lock().unwrap().push(request.clone());
        let reply = self.replies.lock().unwrap().pop_front();
        reply
            .map(Response::from)
            .ok_or_else(|| Error::model("the script has no more replies"))
    }
}

/// A thread of `turns` questions and answers, numbered from one, and a last question.
fn conversation(turns: usize) -> Thread {
    let mut thread = Thread::new();
    for turn in 1..=turns {
        thread.user(format!("question {turn}"));
        let answer = Assistant::text(format!("answer {turn}"));
        thread.messages.push(Message::Assistant(answer));
    }
    thread.user(format!("question {}", turns + 1));
    thread
}

/// The text of a message, for printing.
fn text(message: &Message) -> &str {
    match message {
        Message::User { text } => text,
        Message::Assistant(assistant) => &assistant.text,
        Message::Tool(result) => &result.content,
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Error> {
    // ANCHOR: drop
    let model = Script::new([Assistant::text("answer 6")]);
    let agent = Agent::new(&model).hook(DropOldest::new(8));

    // Five questions and answers, and a sixth question: 11 messages.
    let mut thread = conversation(5);
    agent.run(&mut thread).await?;

    let requests = model.requests();
    let sent = &requests[0].messages;
    assert_eq!(sent.len(), 4);
    assert_eq!(
        sent[0],
        Message::user("(Earlier messages were dropped to save space.)")
    );
    assert_eq!(sent[1], Message::user("question 5"));
    // ANCHOR_END: drop
    for message in sent {
        println!("{}", text(message));
    }
    // The thread itself was cut, and the reply added after.
    assert_eq!(thread.messages.len(), 5);

    // ANCHOR: summarize
    let summarizer = Script::new([Assistant::text("The person asked questions 1 to 4.")]);
    let model = Script::new([Assistant::text("answer 6")]);
    let agent = Agent::new(&model).hook(Summarize::new(&summarizer, 8));

    let mut thread = conversation(5);
    agent.run(&mut thread).await?;

    let requests = model.requests();
    let sent = &requests[0].messages;
    assert_eq!(
        sent[0],
        Message::user(
            "The conversation so far was summarized to save space:\n\n\
             <summary>\nThe person asked questions 1 to 4.\n</summary>"
        )
    );
    assert_eq!(sent.len(), 4);
    // ANCHOR_END: summarize

    // ANCHOR: transcript
    let asked = &summarizer.requests()[0];
    let [Message::User { text }] = &asked.messages[..] else {
        panic!("the summarizer is asked in one message");
    };
    assert!(text.starts_with("<user>\nquestion 1\n</user>\n<assistant>\nanswer 1\n</assistant>"));
    assert!(text.ends_with("<assistant>\nanswer 4\n</assistant>"));
    // ANCHOR_END: transcript
    println!("{text}");

    // A summary of only spaces stops the run.
    let summarizer = Script::new([Assistant::text("  ")]);
    let model = Script::new([Assistant::text("answer 6")]);
    let agent = Agent::new(&model).hook(Summarize::new(&summarizer, 8));
    let mut thread = conversation(5);
    let error = agent.run(&mut thread).await.unwrap_err();
    assert!(matches!(error, Error::Hook(_)));
    Ok(())
}
