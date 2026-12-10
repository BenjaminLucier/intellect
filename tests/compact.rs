//! The hooks that keep a long thread within a model's context window.

mod common;

use common::{Script, call};
use intellect::{
    Agent, Assistant, DropOldest, Error, FnTool, Message, Summarize, Thread, Tool, ToolResult,
};
use serde_json::{Value, json};

const DROPPED: &str = "(Earlier messages were dropped to save space.)";

/// A thread of `turns` questions and answers, numbered from one.
fn conversation(turns: usize) -> Thread {
    let mut thread = Thread::new();
    for turn in 1..=turns {
        thread.user(format!("question {turn}"));
        thread
            .messages
            .push(Message::Assistant(Assistant::text(format!(
                "answer {turn}"
            ))));
    }
    thread
}

/// A tool that returns `bytes` of text.
fn read<S>(bytes: usize) -> impl Tool<S> {
    FnTool::new(
        "read",
        "Reads a file.",
        json!({"type": "object"}),
        async move |_: Value| Ok::<_, Error>("x".repeat(bytes)),
    )
}

#[tokio::test]
async fn a_thread_within_the_limit_is_left_alone() {
    let model = Script::new([Assistant::text("answer 3")]);
    let agent = Agent::new(&model).hook(DropOldest::new(5));

    let mut thread = conversation(2);
    thread.user("question 3");
    agent.run(&mut thread).await.unwrap();

    assert_eq!(thread.messages.len(), 6);
    assert_eq!(model.requests()[0].messages.len(), 5);
}

#[tokio::test]
async fn the_oldest_messages_are_dropped_down_to_half_the_limit() {
    let model = Script::new([Assistant::text("answer 6")]);
    let agent = Agent::new(&model).hook(DropOldest::new(8));

    let mut thread = conversation(5);
    thread.user("question 6");
    agent.run(&mut thread).await.unwrap();

    let sent = &model.requests()[0].messages;
    assert_eq!(
        sent,
        &[
            Message::user(DROPPED),
            Message::user("question 5"),
            Message::Assistant(Assistant::text("answer 5")),
            Message::user("question 6"),
        ]
    );
    assert_eq!(thread.messages[..4], sent[..], "the thread was cut too");
    assert_eq!(thread.messages.len(), 5);
}

#[tokio::test]
async fn a_reply_is_not_kept_without_the_message_it_answers() {
    let model = Script::new([Assistant::text("answer 4")]);
    let agent = Agent::new(&model).hook(DropOldest::new(6));

    // Half the limit, less the note, has room for two messages: the reply to question 3 and
    // question 4. The reply goes with its question instead.
    let mut thread = conversation(3);
    thread.user("question 4");
    agent.run(&mut thread).await.unwrap();

    assert_eq!(
        model.requests()[0].messages,
        [Message::user(DROPPED), Message::user("question 4")]
    );
}

#[tokio::test]
async fn a_tool_call_and_its_result_stay_together() {
    let model = Script::new([
        Assistant::calls([call("1", "read", json!({}))]),
        Assistant::calls([call("2", "read", json!({}))]),
        Assistant::calls([call("3", "read", json!({}))]),
        Assistant::text("Done."),
    ]);
    let agent = Agent::new(&model).tool(read(10)).hook(DropOldest::new(4));

    let mut thread = Thread::new();
    thread.user("Read the files.");
    let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

    assert_eq!(answer, "Done.");
    for request in model.requests() {
        assert!(request.messages.len() <= 4);
        for (index, message) in request.messages.iter().enumerate() {
            let Message::Tool(result) = message else {
                continue;
            };
            let Some(Message::Assistant(before)) = request.messages[..index]
                .iter()
                .rfind(|message| !matches!(message, Message::Tool(_)))
            else {
                panic!("a result has no call before it: {:?}", request.messages);
            };
            assert!(before.tool_calls.iter().any(|it| it.id == result.call_id));
        }
    }
    // One long turn is cut between its steps, though it has only one user message.
    assert_eq!(
        model.requests()[3].messages,
        [
            Message::user(DROPPED),
            Message::Assistant(Assistant::calls([call("3", "read", json!({}))])),
            Message::Tool(ToolResult::ok("3", "xxxxxxxxxx")),
        ]
    );
}

#[tokio::test]
async fn a_request_and_its_first_step_are_not_pulled_apart_and_a_note_is_not_cut_twice() {
    let model = Script::new([
        Assistant::calls([call("1", "read", json!({}))]),
        Assistant::text("It is long."),
    ]);
    let agent = Agent::new(&model).tool(read(10)).hook(DropOldest::new(2));

    let mut thread = Thread::new();
    thread.user("Read the file.");
    agent.run(&mut thread).await.unwrap();

    assert_eq!(
        model.requests()[1].messages,
        [
            Message::user("Read the file."),
            Message::Assistant(Assistant::calls([call("1", "read", json!({}))])),
            Message::Tool(ToolResult::ok("1", "x".repeat(10))),
        ]
    );

    // Over the limit, with nothing but the note left to drop.
    let model = Script::new([Assistant::text("Go on.")]);
    let agent = Agent::new(&model).hook(DropOldest::new(1));
    let mut thread = Thread::new();
    thread.user(DROPPED).user("And then?");
    let before = thread.messages.clone();
    agent.run(&mut thread).await.unwrap();

    assert_eq!(model.requests()[0].messages, before);
}

#[tokio::test]
async fn a_summary_takes_the_place_of_the_oldest_messages() {
    let summarizer = Script::new([
        Assistant::text("  They discussed questions 1 to 4.\n"),
        Assistant::text("They discussed questions 1 to 7."),
    ]);
    let model = Script::new([
        Assistant::text("answer 6"),
        Assistant::text("answer 7"),
        Assistant::text("answer 8"),
        Assistant::text("answer 9"),
    ]);
    let agent = Agent::new(&model).hook(Summarize::new(&summarizer, 8).instructions("Sum up."));

    let mut thread = conversation(5);
    thread.user("question 6");
    agent.run(&mut thread).await.unwrap();

    let summary = "The conversation so far was summarized to save space:\n\n\
        <summary>\nThey discussed questions 1 to 4.\n</summary>";
    assert_eq!(
        model.requests()[0].messages,
        [
            Message::user(summary),
            Message::user("question 5"),
            Message::Assistant(Assistant::text("answer 5")),
            Message::user("question 6"),
        ]
    );
    assert_eq!(thread.messages.len(), 5);

    let asked = &summarizer.requests()[0];
    assert_eq!(asked.system, "Sum up.");
    assert_eq!(asked.tools.len(), 0);
    let [Message::User { text }] = &asked.messages[..] else {
        panic!("the summarizer is asked in one message");
    };
    assert!(text.starts_with("<user>\nquestion 1\n</user>\n<assistant>\nanswer 1\n</assistant>"));
    assert!(text.ends_with("<assistant>\nanswer 4\n</assistant>"));

    // The next summary is made from the last one and what came after it.
    for turn in 7..=9 {
        thread.user(format!("question {turn}"));
        agent.run(&mut thread).await.unwrap();
    }
    assert_eq!(summarizer.requests().len(), 2);
    let [Message::User { text }] = &summarizer.requests()[1].messages[..] else {
        panic!("the summarizer is asked in one message");
    };
    assert!(text.starts_with(&format!("<user>\n{summary}\n</user>")));
    let Message::User { text } = &thread.messages[0] else {
        panic!("the thread starts with the summary");
    };
    assert!(text.contains("questions 1 to 7"));
}

#[tokio::test]
async fn a_summary_shows_tool_calls_and_a_failed_summary_stops_the_run() {
    let summarizer = Script::new([Assistant::text("The file was read.")]);
    let model = Script::new([
        Assistant::calls([call("1", "read", json!({"path": "a.txt"}))]),
        Assistant::calls([call("2", "read", json!({"path": "b.txt"}))]),
        Assistant::text("Done."),
    ]);
    let agent = Agent::new(&model)
        .tool(read(3))
        .hook(Summarize::new(&summarizer, 4));

    let mut thread = Thread::new();
    thread.user("Read the files.");
    agent.run(&mut thread).await.unwrap();

    let [Message::User { text }] = &summarizer.requests()[0].messages[..] else {
        panic!("the summarizer is asked in one message");
    };
    assert_eq!(
        text,
        "<user>\nRead the files.\n</user>\n\
         <tool_call>\nread {\"path\":\"a.txt\"}\n</tool_call>\n\
         <tool_result>\nxxx\n</tool_result>"
    );

    let empty = Script::new([Assistant::text("  ")]);
    let model = Script::new([Assistant::text("unused")]);
    let agent = Agent::new(&model).hook(Summarize::new(&empty, 2));
    let mut thread = conversation(2);
    let before = thread.messages.clone();
    let error = agent.run(&mut thread).await.unwrap_err();

    assert!(matches!(error, Error::Hook(_)));
    assert_eq!(thread.messages, before);
    assert_eq!(model.requests().len(), 0);
}
