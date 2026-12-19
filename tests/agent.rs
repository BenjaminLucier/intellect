//! The agent's loop: tools, hooks, pausing, limits, sub-agents and structured answers.

#![expect(
    clippy::unused_async_trait_impl,
    reason = "the stand-ins in these tests answer at once"
)]
mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{Script, call};
use intellect::{
    Agent, Assistant, Context, Decision, Delta, DeltaSink, Error, FnTool, Hook, Message, Model,
    One, Outcome, Request, Response, Thread, Tool, ToolCall, ToolResult, ToolSpec, Tools,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Add {
    a: i64,
    b: i64,
}

fn add<S>() -> impl Tool<S> {
    FnTool::new(
        "add",
        "Adds two whole numbers.",
        json!({"type": "object"}),
        async |Add { a, b }| Ok::<_, Error>(a + b),
    )
}

fn tool_results<S>(thread: &Thread<S>) -> Vec<&ToolResult> {
    thread
        .messages
        .iter()
        .filter_map(|message| match message {
            Message::Tool(result) => Some(result),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn an_answer_without_tools_ends_the_run() {
    let model = Script::new([Assistant::text("Paris")]);
    let agent = Agent::new(&model).system("Answer in one word.");

    let mut thread = Thread::new();
    thread.user("What is the capital of France?");
    let outcome = agent.run(&mut thread).await.unwrap();

    assert_eq!(outcome, Outcome::Done("Paris".into()));
    assert_eq!(
        thread.messages,
        [
            Message::user("What is the capital of France?"),
            Message::Assistant(Assistant::text("Paris")),
        ]
    );
    let requests = model.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].system, "Answer in one word.");
}

#[tokio::test]
async fn a_tool_result_goes_back_to_the_model() {
    let model = Script::new([
        Assistant::calls([call("1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text("5"),
    ]);
    let agent = Agent::new(&model).tool(add());

    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

    assert_eq!(answer, "5");
    assert_eq!(tool_results(&thread), [&ToolResult::ok("1", "5")]);
    let requests = model.requests();
    assert_eq!(requests[0].tools[0].name, "add");
    assert_eq!(
        requests[1].messages.last(),
        Some(&Message::Tool(ToolResult::ok("1", "5")))
    );
}

#[tokio::test]
async fn a_failing_or_missing_tool_is_told_to_the_model() {
    let model = Script::new([
        Assistant::calls([
            call("1", "add", json!({"a": "two"})),
            call("2", "subtract", json!({})),
        ]),
        Assistant::text("I could not work it out."),
    ]);
    let agent = Agent::new(&model).tool(add());

    let mut thread = Thread::new();
    thread.user("What is two plus three?");
    let outcome = agent.run(&mut thread).await.unwrap();

    assert_eq!(outcome, Outcome::Done("I could not work it out.".into()));
    let results = tool_results(&thread);
    assert!(results[0].is_error);
    assert!(
        results[0]
            .content
            .starts_with("the JSON did not fit the type asked for: "),
        "{}",
        results[0].content
    );
    assert_eq!(
        results[1],
        &ToolResult::error("2", "no tool is called \"subtract\"")
    );
}

/// How many calls are running, and the most that ran at once.
#[derive(Default, Clone, Debug, PartialEq)]
struct Running {
    now: usize,
    most: usize,
}

/// Stays running for a few turns of the runtime, so that calls made together overlap.
struct Slow {
    sequential: bool,
}

impl Tool<Running> for Slow {
    fn spec(&self) -> ToolSpec {
        let spec = ToolSpec::new("slow", "Takes a while.", json!({"type": "object"}));
        if self.sequential {
            spec.sequential()
        } else {
            spec
        }
    }

    async fn call(&self, context: &Context<'_, Running>, _: Value) -> Result<String, Error> {
        context.state.update(|running| {
            running.now += 1;
            running.most = running.most.max(running.now);
        });
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }
        context.state.update(|running| running.now -= 1);
        Ok(context.call_id.to_owned())
    }
}

async fn most_at_once(sequential: bool) -> usize {
    let model = Script::new([
        Assistant::calls([
            call("1", "slow", json!({})),
            call("2", "slow", json!({})),
            call("3", "slow", json!({})),
        ]),
        Assistant::text("done"),
    ]);
    let agent = Agent::new(&model).tool(Slow { sequential });

    let mut thread = Thread::new().with_state(Running::default());
    thread.user("Go.");
    agent.run(&mut thread).await.unwrap();

    let ids: Vec<&str> = tool_results(&thread)
        .iter()
        .map(|result| result.content.as_str())
        .collect();
    assert_eq!(
        ids,
        ["1", "2", "3"],
        "results are in the order of the calls"
    );
    thread.state.get(|running| running.most)
}

#[tokio::test]
async fn calls_made_together_run_at_the_same_time() {
    assert_eq!(most_at_once(false).await, 3);
}

#[tokio::test]
async fn a_sequential_tool_runs_one_call_at_a_time() {
    assert_eq!(most_at_once(true).await, 1);
}

/// Refuses the tool `add`.
struct NoAdding;

impl<S> Hook<S> for NoAdding {
    async fn before_tool(&self, _: &mut Thread<S>, call: &mut ToolCall) -> Result<Decision, Error> {
        if call.name == "add" {
            return Ok(Decision::Refuse("adding is not allowed".into()));
        }
        Ok(Decision::Run)
    }
}

#[tokio::test]
async fn a_refused_call_does_not_run_and_the_model_is_told_why() {
    let ran = AtomicUsize::new(0);
    let counted = FnTool::new(
        "add",
        "Adds.",
        json!({"type": "object"}),
        async |_: Value| {
            ran.fetch_add(1, Ordering::Relaxed);
            Ok::<_, Error>("ran")
        },
    );
    let model = Script::new([
        Assistant::calls([call("1", "add", json!({}))]),
        Assistant::text("ok"),
    ]);
    let agent = Agent::new(&model).tool(counted).hook(NoAdding);

    let mut thread = Thread::new();
    thread.user("Add.");
    agent.run(&mut thread).await.unwrap();

    assert_eq!(ran.load(Ordering::Relaxed), 0);
    assert_eq!(
        tool_results(&thread),
        [&ToolResult::error("1", "adding is not allowed")]
    );
}

/// Pauses before any call whose id isn't in the state.
struct AskFirst;

impl Hook<Vec<String>> for AskFirst {
    async fn before_tool(
        &self,
        thread: &mut Thread<Vec<String>>,
        call: &mut ToolCall,
    ) -> Result<Decision, Error> {
        if thread.state.get_mut().contains(&call.id) {
            Ok(Decision::Run)
        } else {
            Ok(Decision::Pause)
        }
    }
}

#[tokio::test]
async fn a_paused_run_goes_on_when_the_thread_is_run_again() {
    let model = Script::new([
        Assistant::calls([call("1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text("5"),
    ]);
    let agent = Agent::new(&model).tool(add()).hook(AskFirst);

    let mut thread = Thread::new().with_state(Vec::new());
    thread.user("What is 2 + 3?");
    let outcome = agent.run(&mut thread).await.unwrap();

    let waiting = vec![call("1", "add", json!({"a": 2, "b": 3}))];
    assert_eq!(outcome, Outcome::Paused(waiting.clone()));
    assert_eq!(thread.pending_calls(), waiting);
    assert_eq!(tool_results(&thread).len(), 0);

    thread.state.update(|approved| approved.push("1".into()));
    let outcome = agent.run(&mut thread).await.unwrap();

    assert_eq!(outcome, Outcome::Done("5".into()));
    assert_eq!(tool_results(&thread), [&ToolResult::ok("1", "5")]);
    assert_eq!(model.requests().len(), 2);
}

#[tokio::test]
async fn a_paused_call_can_be_refused_by_adding_its_result() {
    let model = Script::new([
        Assistant::calls([call("1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text("Never mind."),
    ]);
    let agent = Agent::new(&model).tool(add()).hook(AskFirst);

    let mut thread = Thread::new().with_state(Vec::new());
    thread.user("What is 2 + 3?");
    agent.run(&mut thread).await.unwrap();

    let refused = ToolResult::error("1", "the user said no");
    thread.messages.push(Message::Tool(refused.clone()));
    let outcome = agent.run(&mut thread).await.unwrap();

    assert_eq!(outcome, Outcome::Done("Never mind.".into()));
    assert_eq!(tool_results(&thread), [&refused]);
}

#[tokio::test]
async fn the_step_limit_ends_a_run_that_keeps_calling_tools() {
    let again = || Assistant::calls([call("1", "add", json!({"a": 1, "b": 1}))]);
    let model = Script::new([again(), again(), again()]);
    let agent = Agent::new(&model).tool(add()).max_steps(2);

    let mut thread = Thread::new();
    thread.user("Count for ever.");
    let outcome = agent.run(&mut thread).await.unwrap();

    assert_eq!(outcome, Outcome::StepLimit(2));
    assert_eq!(model.requests().len(), 2);
    assert!(thread.pending_calls().is_empty(), "the last calls were run");
    assert!(matches!(outcome.done(), Err(Error::StepLimit(2))));
}

/// Adds a document to every request.
struct Retrieve;

impl<S> Hook<S> for Retrieve {
    async fn before_model(&self, _: &mut Thread<S>, request: &mut Request) -> Result<(), Error> {
        request.add_context("document", "The office closes at five.");
        Ok(())
    }
}

#[tokio::test]
async fn a_change_to_the_request_is_not_kept_in_the_thread() {
    let model = Script::new([Assistant::text("At five.")]);
    let agent = Agent::new(&model)
        .system("Answer from the documents.")
        .hook(Retrieve);

    let mut thread = Thread::new();
    thread.user("When does the office close?");
    agent.run(&mut thread).await.unwrap();

    assert_eq!(
        model.requests()[0].system,
        "Answer from the documents.\n\n<document>\nThe office closes at five.\n</document>"
    );
    assert_eq!(thread.messages.len(), 2);
}

/// Writes down the hook methods as they are called.
struct Log<'a>(&'a std::sync::Mutex<Vec<String>>);

impl Log<'_> {
    fn note(&self, what: impl Into<String>) {
        self.0.lock().unwrap().push(what.into());
    }
}

impl<S> Hook<S> for Log<'_> {
    async fn on_start(&self, _: &mut Thread<S>) -> Result<(), Error> {
        self.note("start");
        Ok(())
    }

    async fn before_model(&self, _: &mut Thread<S>, _: &mut Request) -> Result<(), Error> {
        self.note("before_model");
        Ok(())
    }

    async fn after_model(
        &self,
        _: &mut Thread<S>,
        _: &mut intellect::Response,
    ) -> Result<(), Error> {
        self.note("after_model");
        Ok(())
    }

    async fn before_tool(&self, _: &mut Thread<S>, call: &mut ToolCall) -> Result<Decision, Error> {
        self.note(format!("before_tool {}", call.name));
        Ok(Decision::Run)
    }

    async fn after_tool(
        &self,
        _: &mut Thread<S>,
        call: &ToolCall,
        _: &mut ToolResult,
    ) -> Result<(), Error> {
        self.note(format!("after_tool {}", call.name));
        Ok(())
    }

    async fn on_message(&self, _: &Thread<S>, message: &Message) -> Result<(), Error> {
        self.note(match message {
            Message::User { .. } => "message user",
            Message::Assistant(_) => "message assistant",
            Message::Tool(_) => "message tool",
        });
        Ok(())
    }

    async fn on_end(&self, _: &mut Thread<S>, _: &Outcome) -> Result<(), Error> {
        self.note("end");
        Ok(())
    }

    async fn on_error(&self, _: &mut Thread<S>, error: &Error) {
        self.note(format!("error: {error}"));
    }
}

#[tokio::test]
async fn hooks_see_every_step_in_order() {
    let log = std::sync::Mutex::new(Vec::new());
    let model = Script::new([
        Assistant::calls([call("1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text("5"),
    ]);
    let agent = Agent::new(&model).tool(add()).hook(Log(&log));

    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    agent.run(&mut thread).await.unwrap();
    // The script is used up, so this run fails.
    thread.user("And again?");
    assert!(matches!(agent.run(&mut thread).await, Err(Error::Model(_))));

    assert_eq!(
        *log.lock().unwrap(),
        [
            "start",
            "before_model",
            "after_model",
            "message assistant",
            "before_tool add",
            "after_tool add",
            "message tool",
            "before_model",
            "after_model",
            "message assistant",
            "end",
            "start",
            "before_model",
            "error: the model call failed",
        ]
    );
}

/// A model that writes its reply a word at a time when asked to stream.
struct Typist(&'static str);

impl Model for Typist {
    fn complete(&self, _: &Request) -> impl Future<Output = Result<Response, Error>> {
        std::future::ready(Ok(Assistant::text(self.0).into()))
    }

    async fn stream(
        &self,
        request: &Request,
        sink: &mut impl DeltaSink,
    ) -> Result<Response, Error> {
        for word in self.0.split_inclusive(' ') {
            sink.delta(Delta::Text(word.to_owned())).await?;
        }
        self.complete(request).await
    }
}

/// Keeps the deltas it is given, and fails on the word "stop".
struct Shown<'a>(&'a std::sync::Mutex<Vec<String>>);

impl<S> Hook<S> for Shown<'_> {
    fn on_delta(&self, _: &Thread<S>, delta: &Delta) -> impl Future<Output = Result<(), Error>> {
        let Delta::Text(text) = delta else {
            return std::future::ready(Ok(()));
        };
        if text.trim() == "stop" {
            return std::future::ready(Err(Error::hook("told to stop")));
        }
        self.0.lock().unwrap().push(text.clone());
        std::future::ready(Ok(()))
    }
}

#[tokio::test]
async fn a_streaming_agent_gives_hooks_the_reply_piece_by_piece() {
    let shown = std::sync::Mutex::new(Vec::new());
    let agent = Agent::new(Typist("At five today."))
        .hook(Shown(&shown))
        .streaming();

    let mut thread = Thread::new();
    thread.user("When does the office close?");
    let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

    assert_eq!(answer, "At five today.");
    assert_eq!(*shown.lock().unwrap(), ["At ", "five ", "today."]);
}

#[tokio::test]
async fn without_streaming_hooks_get_the_reply_in_one_piece() {
    let shown = std::sync::Mutex::new(Vec::new());
    let agent = Agent::new(Typist("At five today.")).hook(Shown(&shown));

    let mut thread = Thread::new();
    thread.user("When does the office close?");
    agent.run(&mut thread).await.unwrap();

    assert_eq!(*shown.lock().unwrap(), ["At five today."]);
}

#[tokio::test]
async fn a_model_that_cannot_stream_gives_its_reply_in_one_piece() {
    let shown = std::sync::Mutex::new(Vec::new());
    let model = Script::new([Assistant::text("At five today.")]);
    let agent = Agent::new(&model).hook(Shown(&shown)).streaming();

    let mut thread = Thread::new();
    thread.user("When does the office close?");
    agent.run(&mut thread).await.unwrap();

    assert_eq!(*shown.lock().unwrap(), ["At five today."]);
}

#[tokio::test]
async fn an_error_from_on_delta_stops_the_reply() {
    let shown = std::sync::Mutex::new(Vec::new());
    let agent = Agent::new(Typist("Please stop now"))
        .hook(Shown(&shown))
        .streaming();

    let mut thread = Thread::new();
    thread.user("Go.");
    let error = agent.run(&mut thread).await.unwrap_err();

    assert!(matches!(error, Error::Hook(_)));
    assert_eq!(*shown.lock().unwrap(), ["Please "]);
    assert_eq!(thread.messages.len(), 1, "the reply was not added");
}

#[tokio::test]
async fn an_agent_is_a_tool_for_another_agent() {
    let researcher = Script::new([Assistant::text("Paris has about two million people.")]);
    let lead = Script::new([
        Assistant::calls([call(
            "1",
            "researcher",
            json!({"prompt": "How big is Paris?"}),
        )]),
        Assistant::text("About two million."),
    ]);
    let agent = Agent::new(&lead).tool(
        Agent::new(&researcher)
            .system("You look things up.")
            .into_tool("researcher", "Looks things up."),
    );

    let mut thread = Thread::new();
    thread.user("How many people live in Paris?");
    let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

    assert_eq!(answer, "About two million.");
    assert_eq!(
        researcher.requests()[0].messages,
        [Message::user("How big is Paris?")]
    );
    assert_eq!(
        tool_results(&thread),
        [&ToolResult::ok("1", "Paris has about two million people.")]
    );
}

#[tokio::test]
async fn a_sub_agent_has_its_own_tools_and_sub_agents() {
    let checker = Script::new([Assistant::text("Yes, 5 is right.")]);
    let researcher = Script::new([
        Assistant::calls([call("a", "add", json!({"a": 2, "b": 3}))]),
        Assistant::calls([call("b", "checker", json!({"prompt": "Is 2 + 3 = 5?"}))]),
        Assistant::text("It is 5, and that was checked."),
    ]);
    let lead = Script::new([
        Assistant::calls([call("1", "researcher", json!({"prompt": "Add 2 and 3."}))]),
        Assistant::text("5"),
    ]);
    let agent = Agent::new(&lead).tool(
        Agent::new(&researcher)
            .tool(add())
            .tool(Agent::new(&checker).into_tool("checker", "Checks sums."))
            .into_tool("researcher", "Works things out."),
    );

    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

    assert_eq!(answer, "5");
    // The lead sees one tool and one result: the sub-agent's work stays in its own thread.
    let names = |request: &Request| -> Vec<String> {
        request.tools.iter().map(|tool| tool.name.clone()).collect()
    };
    assert_eq!(names(&lead.requests()[0]), ["researcher"]);
    assert_eq!(names(&researcher.requests()[0]), ["add", "checker"]);
    assert_eq!(
        tool_results(&thread),
        [&ToolResult::ok("1", "It is 5, and that was checked.")]
    );
    assert_eq!(researcher.requests()[2].messages.len(), 5);
    assert_eq!(
        checker.requests()[0].messages,
        [Message::user("Is 2 + 3 = 5?")]
    );
}

#[tokio::test]
async fn a_sub_agent_that_fails_is_a_failed_tool_call_and_the_run_goes_on() {
    let broken = Script::new([]);
    let stuck = Script::new([Assistant::calls([call(
        "a",
        "add",
        json!({"a": 1, "b": 1}),
    )])]);
    let lead = Script::new([
        Assistant::calls([
            call("1", "broken", json!({"prompt": "Go."})),
            call("2", "stuck", json!({"prompt": "Go."})),
            call("3", "stuck", json!({})),
        ]),
        Assistant::text("Neither helper could do it."),
    ]);
    let agent = Agent::new(&lead)
        .tool(Agent::new(&broken).into_tool("broken", "Has no model."))
        .tool(
            Agent::new(&stuck)
                .tool(add())
                .max_steps(1)
                .into_tool("stuck", "Never finishes."),
        );

    let mut thread = Thread::new();
    thread.user("Ask the helpers.");
    let answer = agent.run(&mut thread).await.unwrap().done().unwrap();

    assert_eq!(answer, "Neither helper could do it.");
    assert_eq!(
        tool_results(&thread),
        [
            &ToolResult::error("1", "the model call failed: the script has no more replies"),
            &ToolResult::error("2", "the run did not finish in 1 steps"),
            &ToolResult::error(
                "3",
                "the JSON did not fit the type asked for: the arguments have no \"prompt\" string"
            ),
        ]
    );
}

#[derive(Deserialize, Debug, PartialEq)]
struct Invoice {
    number: String,
    total: f64,
}

#[tokio::test]
async fn a_structured_answer_is_read_into_a_type() {
    let model = Script::new([Assistant::text(r#"{"number": "A-17", "total": 120.5}"#)]);
    let agent = Agent::new(&model);
    let schema = json!({"type": "object", "required": ["number", "total"]});

    let mut thread = Thread::new();
    thread.user("Invoice A-17, total 120.50.");
    let invoice: Invoice = agent
        .extract_with(&mut thread, schema.clone(), |_| Ok(()))
        .await
        .unwrap();

    assert_eq!(
        invoice,
        Invoice {
            number: "A-17".into(),
            total: 120.5
        }
    );
    assert_eq!(model.requests()[0].output.as_ref().unwrap().schema, schema);
}

#[tokio::test]
async fn an_answer_of_the_wrong_shape_is_asked_for_again_then_is_a_json_error() {
    let model = Script::new([
        Assistant::text("It is invoice A-17."),
        Assistant::text("Invoice A-17, as I said."),
    ]);
    let agent = Agent::new(&model);

    let mut thread = Thread::new();
    thread.user("Invoice A-17.");
    let invoice = agent
        .extract_with::<_, Invoice, _>(&mut thread, json!({}), |_| Ok(()))
        .await;

    assert!(matches!(invoice, Err(Error::Json(_))));
    assert_eq!(model.requests().len(), 2);
    let Message::User { text } = &thread.messages[2] else {
        panic!("expected the re-ask, got {:?}", thread.messages[2]);
    };
    assert!(text.starts_with("Your answer doesn't fit the schema: "));
}

#[tokio::test]
async fn without_re_asks_the_first_answer_decides() {
    let model = Script::new([Assistant::text("It is invoice A-17.")]);
    let agent = Agent::new(&model).max_reasks(0);

    let mut thread = Thread::new();
    thread.user("Invoice A-17.");
    let invoice = agent
        .extract_with::<_, Invoice, _>(&mut thread, json!({}), |_| Ok(()))
        .await;

    assert!(matches!(invoice, Err(Error::Json(_))));
    assert_eq!(model.requests().len(), 1);
}

/// Refuses an invoice without a total.
fn has_total(invoice: &Invoice) -> Result<(), String> {
    if invoice.total > 0.0 {
        Ok(())
    } else {
        Err("the total is zero; read it again".into())
    }
}

#[tokio::test]
async fn an_answer_the_check_refuses_is_asked_for_again() {
    let model = Script::new([
        Assistant::text(r#"{"number": "A-17", "total": 0}"#),
        Assistant::text(r#"{"number": "A-17", "total": 120.5}"#),
    ]);
    let agent = Agent::new(&model);

    let mut thread = Thread::new();
    thread.user("Invoice A-17, total 120.50.");
    let invoice = agent
        .extract_with(&mut thread, json!({}), has_total)
        .await
        .unwrap();

    assert_eq!(invoice.total, 120.5);
    assert_eq!(
        thread.messages[2],
        Message::user(
            "Your answer was not accepted: the total is zero; read it again\n\
             Answer again, in full."
        )
    );
    // The second request carries the refused answer and the problem.
    assert_eq!(model.requests()[1].messages.len(), 3);
}

#[tokio::test]
async fn an_answer_the_check_still_refuses_is_rejected() {
    let refused = || Assistant::text(r#"{"number": "A-17", "total": 0}"#);
    let model = Script::new([refused(), refused(), refused()]);
    let agent = Agent::new(&model).max_reasks(2);

    let mut thread = Thread::new();
    thread.user("Invoice A-17, total 120.50.");
    let invoice = agent.extract_with(&mut thread, json!({}), has_total).await;

    assert!(
        matches!(&invoice, Err(Error::Rejected(problem)) if problem == "the total is zero; read it again")
    );
    assert_eq!(model.requests().len(), 3);
}

/// Runs a thread whose model calls `add` once, with `hook`.
async fn logged_run(hook: impl Hook) {
    let model = Script::new([
        Assistant::calls([call("1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text("5"),
    ]);
    let agent = Agent::new(&model).tool(add()).hook(hook);
    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    agent.run(&mut thread).await.unwrap();
}

#[tokio::test]
async fn a_hook_can_be_borrowed_or_shared() {
    let owned = std::sync::Mutex::new(Vec::new());
    logged_run(Log(&owned)).await;

    let borrowed = std::sync::Mutex::new(Vec::new());
    let hook = Log(&borrowed);
    logged_run(&hook).await;
    // The program still has the hook.
    hook.note("after the run");

    let shared = std::sync::Mutex::new(Vec::new());
    let hook = Arc::new(Log(&shared));
    logged_run(Arc::clone(&hook)).await;

    let mut expected = owned.into_inner().unwrap();
    assert_eq!(*shared.lock().unwrap(), expected);
    expected.push("after the run".into());
    assert_eq!(*borrowed.lock().unwrap(), expected);

    // `on_delta` goes through too.
    let shown = std::sync::Mutex::new(Vec::new());
    let hook = Shown(&shown);
    let agent = Agent::new(Typist("At five.")).hook(&hook).streaming();
    let mut thread = Thread::new();
    thread.user("When?");
    agent.run(&mut thread).await.unwrap();
    assert_eq!(*shown.lock().unwrap(), ["At ", "five."]);
}

/// Runs `agent` on a thread whose model calls `add` once, and returns the call's result.
async fn added<T: Tools, H: Hook>(agent: Agent<&Script, T, H>) -> Vec<ToolResult> {
    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    agent.run(&mut thread).await.unwrap();
    tool_results(&thread).into_iter().cloned().collect()
}

#[tokio::test]
async fn a_tool_or_a_set_of_tools_can_be_borrowed_or_shared() {
    let model = || {
        Script::new([
            Assistant::calls([call("1", "add", json!({"a": 2, "b": 3}))]),
            Assistant::text("5"),
        ])
    };
    let five = [ToolResult::ok("1", "5")];

    let tool = add();
    let script = model();
    assert_eq!(added(Agent::new(&script).tool(&tool)).await, five);
    let script = model();
    assert_eq!(added(Agent::new(&script).tool(Arc::new(add()))).await, five);
    // The program still has the tool.
    assert_eq!(Tool::<()>::spec(&tool).name, "add");

    let set = vec![One(add())];
    let script = model();
    assert_eq!(added(Agent::new(&script).tools(&set)).await, five);
    let script = model();
    assert_eq!(added(Agent::new(&script).tools(Arc::new(set))).await, five);
}
