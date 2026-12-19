use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::join::join_all;
use crate::{
    Assistant, Context, Decision, Delta, DeltaSink, Error, Hook, Message, Model, One, Output,
    Persist, Request, Thread, Tool, ToolCall, ToolResult, ToolSpec, Tools,
};

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The model gave its answer: this text.
    Done(String),
    /// A hook paused the run before these tool calls: every call of the model's last reply
    /// that has no result yet, in order, as [`Thread::pending_calls`] returns them.
    ///
    /// Nothing in a batch of calls runs until every call in it has been decided, so the list
    /// starts with the first call of the batch the hook paused in, which need not be the call
    /// it paused on: a call a hook refused or let run before that is in the list too, and is
    /// asked about again. The run doesn't say which call paused it; the hook does, by the rule
    /// it decides with, or by recording the call's id where the program can read it, such as
    /// the thread's state. Run the thread again to go on.
    Paused(Vec<ToolCall>),
    /// The model was called this many times and still wanted more tools.
    StepLimit(usize),
}

impl Outcome {
    /// The answer of a run that had to finish.
    ///
    /// # Errors
    ///
    /// [`Error::Paused`] or [`Error::StepLimit`] when it didn't.
    pub fn done(self) -> Result<String, Error> {
        match self {
            Self::Done(text) => Ok(text),
            Self::Paused(_) => Err(Error::Paused),
            Self::StepLimit(steps) => Err(Error::StepLimit(steps)),
        }
    }
}

/// A model, the tools it may call and the hooks that watch it, run as a loop: call the model,
/// run the tools it asks for, give it the results, until it answers without asking for any.
///
/// An agent holds nothing about any conversation. That is all in the [`Thread`], so one agent
/// can run many threads, at the same time if need be.
///
/// ```
/// use intellect::{Agent, Assistant, Error, Model, Request, Response, Thread};
///
/// /// Stands in for a call to a model.
/// struct Fixed;
///
/// impl Model for Fixed {
///     async fn complete(&self, _: &Request) -> Result<Response, Error> {
///         Ok(Assistant::text("Paris").into())
///     }
/// }
///
/// # async fn example() -> Result<(), Error> {
/// let agent = Agent::new(Fixed).system("Answer in one word.");
///
/// let mut thread = Thread::new();
/// thread.user("What is the capital of France?");
/// let answer = agent.run(&mut thread).await?.done()?;
///
/// assert_eq!(answer, "Paris");
/// assert_eq!(thread.messages.len(), 2);
/// # Ok(())
/// # }
/// ```
pub struct Agent<M, T = (), H = ()> {
    model: M,
    tools: T,
    hooks: H,
    system: String,
    max_steps: usize,
    max_reasks: usize,
    streaming: bool,
    extra: Map<String, Value>,
}

impl<M> Agent<M> {
    /// An agent with no tools, no hooks, no system prompt, a limit of 32 steps and one re-ask.
    pub fn new(model: M) -> Self {
        Self {
            model,
            tools: (),
            hooks: (),
            system: String::new(),
            max_steps: 32,
            max_reasks: 1,
            streaming: false,
            extra: Map::new(),
        }
    }
}

impl<M, T, H> Agent<M, T, H> {
    /// Sets the system prompt.
    #[must_use]
    pub fn system(mut self, system: impl Into<String>) -> Self {
        self.system = system.into();
        self
    }

    /// Sets how many times one run may call the model. A run that gets there ends with
    /// [`Outcome::StepLimit`].
    ///
    /// The limit is this agent's alone. A sub-agent has its own, and its whole run is one tool
    /// call to the agent above it. A limit across several agents is a [`Hook`] they share.
    #[must_use]
    pub fn max_steps(mut self, max_steps: usize) -> Self {
        self.max_steps = max_steps;
        self
    }

    /// Sets how many times [`Agent::extract`] may ask again for an answer it couldn't use:
    /// one that isn't JSON of the type, or that the check refused. Zero takes the first answer
    /// or fails.
    #[must_use]
    pub fn max_reasks(mut self, max_reasks: usize) -> Self {
        self.max_reasks = max_reasks;
        self
    }

    /// Asks the model to stream, so that [`Hook::on_delta`] gets each reply piece by piece as
    /// it is written.
    #[must_use]
    pub fn streaming(mut self) -> Self {
        self.streaming = true;
        self
    }

    /// Sets a parameter that goes into every [`Request::extra`], such as a temperature.
    #[must_use]
    pub fn extra(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.extra.insert(name.into(), value.into());
        self
    }

    /// Adds a tool. Pass `&tool` or an `Arc` to keep the tool while the agent holds it.
    pub fn tool<X>(self, tool: X) -> Agent<M, (T, One<X>), H> {
        self.tools(One(tool))
    }

    /// Adds a set of tools.
    pub fn tools<X>(self, tools: X) -> Agent<M, (T, X), H> {
        Agent {
            model: self.model,
            tools: (self.tools, tools),
            hooks: self.hooks,
            system: self.system,
            max_steps: self.max_steps,
            max_reasks: self.max_reasks,
            streaming: self.streaming,
            extra: self.extra,
        }
    }

    /// Adds a hook. Hooks run in the order they were added. Pass `&hook` or an `Arc` to keep
    /// the hook, and read what it collects, while the agent holds it.
    pub fn hook<X>(self, hook: X) -> Agent<M, T, (H, X)> {
        Agent {
            model: self.model,
            tools: self.tools,
            hooks: (self.hooks, hook),
            system: self.system,
            max_steps: self.max_steps,
            max_reasks: self.max_reasks,
            streaming: self.streaming,
            extra: self.extra,
        }
    }

    /// Saves every thread the agent runs to `store`, with the [`Persist`] hook. Pass `&store`
    /// or an `Arc` to keep the store for loading.
    pub fn store<X>(self, store: X) -> Agent<M, T, (H, Persist<X>)> {
        self.hook(Persist(store))
    }

    /// Makes the agent a [`Tool`] that another agent can call with a prompt, and which
    /// returns this agent's answer. Each call runs on a new thread.
    pub fn into_tool(
        self,
        name: impl Into<String>,
        description: impl Into<String>,
    ) -> SubAgent<M, T, H> {
        SubAgent {
            agent: self,
            name: name.into(),
            description: description.into(),
        }
    }
}

impl<M: Model, T, H> Agent<M, T, H> {
    /// Runs the thread until the model answers, a hook pauses it or the step limit is
    /// reached. Everything the run produces is added to the thread.
    ///
    /// A thread that was paused goes on from the tool calls it stopped before.
    ///
    /// # Errors
    ///
    /// [`Error::Model`] when a model call fails, and whatever a hook returns. A tool's error
    /// doesn't stop the run: the model is told.
    pub async fn run<S>(&self, thread: &mut Thread<S>) -> Result<Outcome, Error>
    where
        T: Tools<S>,
        H: Hook<S>,
    {
        self.run_for(thread, None).await
    }

    /// Runs the thread and reads the answer as an `O`, which `check` must accept. `schema` is
    /// the JSON Schema of `O`, which the model is told to fit.
    ///
    /// `check` is for what a schema can't say: a field that repeats itself, a total that
    /// doesn't add up. It returns `Err` with the problem, written for the model. When the answer
    /// isn't an `O`, or `check` refuses it, the problem is added to the thread as a user message
    /// and the thread is run again, up to [`Agent::max_reasks`] times. Each of those runs is a
    /// run of its own to the hooks, with its own step limit. Pass `|_| Ok(())` to take any `O`.
    ///
    /// # Errors
    ///
    /// As [`Agent::run`]; [`Error::Paused`] or [`Error::StepLimit`] when a run didn't finish;
    /// and, once no re-asks are left, [`Error::Json`] when the answer isn't an `O` and
    /// [`Error::Rejected`] when `check` refuses it.
    pub async fn extract_with<S, O, C>(
        &self,
        thread: &mut Thread<S>,
        schema: Value,
        check: C,
    ) -> Result<O, Error>
    where
        T: Tools<S>,
        H: Hook<S>,
        O: DeserializeOwned,
        C: Fn(&O) -> Result<(), String>,
    {
        let output = Output {
            name: "output".into(),
            schema,
        };
        let mut reasks = self.max_reasks;
        loop {
            let answer = self.run_for(thread, Some(&output)).await?.done()?;
            let problem = match serde_json::from_str(&answer) {
                Ok(value) => match check(&value) {
                    Ok(()) => return Ok(value),
                    Err(problem) if reasks == 0 => return Err(Error::Rejected(problem)),
                    Err(problem) => format!("Your answer was not accepted: {problem}"),
                },
                Err(error) if reasks == 0 => return Err(Error::json(error)),
                Err(error) => format!("Your answer doesn't fit the schema: {error}"),
            };
            reasks -= 1;
            thread.user(format!("{problem}\nAnswer again, in full."));
        }
    }

    /// Runs the thread and reads the answer as an `O`, which `check` must accept. The model is
    /// told the schema of `O`.
    ///
    /// The schema is the strict form providers want: every object lists all its properties as
    /// required and allows no others, so an `Option` field comes back as `null`, not left out.
    ///
    /// ```
    /// use intellect::{Agent, Error, Model, Thread};
    /// use schemars::JsonSchema;
    /// use serde::Deserialize;
    ///
    /// /// A fact, as the source states it.
    /// #[derive(Deserialize, JsonSchema)]
    /// struct Fact {
    ///     statement: String,
    ///     /// The sentence of the source the fact comes from.
    ///     quote: String,
    /// }
    ///
    /// async fn fact(agent: &Agent<impl Model>, source: &str) -> Result<Fact, Error> {
    ///     let mut thread = Thread::new();
    ///     thread.user(source);
    ///     agent
    ///         .extract(&mut thread, |fact: &Fact| {
    ///             if source.contains(&fact.quote) {
    ///                 Ok(())
    ///             } else {
    ///                 Err("the quote isn't in the source; quote it word for word".into())
    ///             }
    ///         })
    ///         .await
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Agent::extract_with`].
    #[cfg(feature = "schemars")]
    #[cfg_attr(docsrs, doc(cfg(feature = "schemars")))]
    pub async fn extract<S, O, C>(&self, thread: &mut Thread<S>, check: C) -> Result<O, Error>
    where
        T: Tools<S>,
        H: Hook<S>,
        O: DeserializeOwned + schemars::JsonSchema,
        C: Fn(&O) -> Result<(), String>,
    {
        self.extract_with(thread, crate::tool::strict_schema_of::<O>(), check)
            .await
    }

    async fn run_for<S>(
        &self,
        thread: &mut Thread<S>,
        output: Option<&Output>,
    ) -> Result<Outcome, Error>
    where
        T: Tools<S>,
        H: Hook<S>,
    {
        match self.steps(thread, output).await {
            Ok(outcome) => {
                self.hooks.on_end(thread, &outcome).await?;
                Ok(outcome)
            }
            Err(error) => {
                self.hooks.on_error(thread, &error).await;
                Err(error)
            }
        }
    }

    async fn steps<S>(
        &self,
        thread: &mut Thread<S>,
        output: Option<&Output>,
    ) -> Result<Outcome, Error>
    where
        T: Tools<S>,
        H: Hook<S>,
    {
        self.hooks.on_start(thread).await?;
        let specs = self.tools.specs();
        let mut steps = 0;
        loop {
            let pending = thread.pending_calls();
            if !pending.is_empty()
                && let Some(paused) = self.run_tools(thread, &pending, &specs).await?
            {
                return Ok(Outcome::Paused(paused));
            }

            if steps == self.max_steps {
                return Ok(Outcome::StepLimit(steps));
            }
            steps += 1;

            let mut request = Request {
                system: self.system.clone(),
                messages: thread.messages.clone(),
                tools: specs.clone(),
                output: output.cloned(),
                extra: self.extra.clone(),
            };
            self.hooks.before_model(thread, &mut request).await?;
            let mut response = {
                let mut sink = ToHooks {
                    hooks: &self.hooks,
                    thread,
                };
                if self.streaming {
                    self.model.stream(&request, &mut sink).await?
                } else {
                    let response = self.model.complete(&request).await?;
                    crate::model::whole(&response.message, &mut sink).await?;
                    response
                }
            };
            self.hooks.after_model(thread, &mut response).await?;

            let Assistant {
                text, tool_calls, ..
            } = &response.message;
            let answer = tool_calls.is_empty().then(|| text.clone());
            self.push(thread, Message::Assistant(response.message))
                .await?;
            if let Some(answer) = answer {
                return Ok(Outcome::Done(answer));
            }
        }
    }

    /// Runs `calls` and adds their results to the thread. Calls next to each other run at the
    /// same time, except a sequential tool's, which run alone. Returns the calls that were
    /// not run when a hook pauses: the whole batch it paused in, and every call after it.
    async fn run_tools<S>(
        &self,
        thread: &mut Thread<S>,
        calls: &[ToolCall],
        specs: &[ToolSpec],
    ) -> Result<Option<Vec<ToolCall>>, Error>
    where
        T: Tools<S>,
        H: Hook<S>,
    {
        let sequential = |call: &ToolCall| {
            specs
                .iter()
                .any(|spec| spec.name == call.name && spec.sequential)
        };

        let mut start = 0;
        while start < calls.len() {
            let mut end = start + 1;
            if !sequential(&calls[start]) {
                while end < calls.len() && !sequential(&calls[end]) {
                    end += 1;
                }
            }

            // Nothing in the batch runs until every call in it has been decided.
            let mut batch = Vec::with_capacity(end - start);
            for call in &calls[start..end] {
                let mut call = call.clone();
                match self.hooks.before_tool(thread, &mut call).await? {
                    Decision::Run => batch.push((call, None)),
                    Decision::Refuse(reason) => {
                        let refused = ToolResult::error(&call.id, reason);
                        batch.push((call, Some(refused)));
                    }
                    Decision::Pause => return Ok(Some(calls[start..].to_vec())),
                }
            }

            let results = {
                let (tools, thread_id, state) = (&self.tools, thread.id.as_str(), &thread.state);
                join_all(batch.iter().map(|(call, refused)| async move {
                    if let Some(refused) = refused {
                        return refused.clone();
                    }
                    let context = Context {
                        thread_id,
                        call_id: &call.id,
                        state,
                    };
                    match tools.call(&context, &call.name, &call.arguments).await {
                        Some(Ok(output)) => ToolResult::ok(&call.id, output),
                        Some(Err(error)) => ToolResult::error(&call.id, error.chain()),
                        None => ToolResult::error(
                            &call.id,
                            format!("no tool is called {:?}", call.name),
                        ),
                    }
                }))
                .await
            };

            for ((call, _), mut result) in batch.iter().zip(results) {
                self.hooks.after_tool(thread, call, &mut result).await?;
                self.push(thread, Message::Tool(result)).await?;
            }
            start = end;
        }
        Ok(None)
    }

    async fn push<S>(&self, thread: &mut Thread<S>, message: Message) -> Result<(), Error>
    where
        H: Hook<S>,
    {
        thread.messages.push(message);
        let message = thread.messages.last().expect("it was just pushed");
        self.hooks.on_message(thread, message).await
    }
}

/// Hands each piece of a reply to the hooks.
struct ToHooks<'a, H, S> {
    hooks: &'a H,
    thread: &'a Thread<S>,
}

impl<H: Hook<S>, S> DeltaSink for ToHooks<'_, H, S> {
    async fn delta(&mut self, delta: Delta) -> Result<(), Error> {
        self.hooks.on_delta(self.thread, &delta).await
    }
}

/// An [`Agent`] as a [`Tool`], made by [`Agent::into_tool`].
pub struct SubAgent<M, T, H> {
    agent: Agent<M, T, H>,
    name: String,
    description: String,
}

impl<S, M: Model, T: Tools, H: Hook> Tool<S> for SubAgent<M, T, H> {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            &self.name,
            &self.description,
            json!({
                "type": "object",
                "properties": {
                    "prompt": {"type": "string", "description": "What to ask or tell the agent."}
                },
                "required": ["prompt"]
            }),
        )
    }

    async fn call(&self, _: &Context<'_, S>, arguments: Value) -> Result<String, Error> {
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::json("the arguments have no \"prompt\" string"))?;
        let mut thread = Thread::new();
        thread.user(prompt);
        self.agent.run(&mut thread).await?.done()
    }
}
