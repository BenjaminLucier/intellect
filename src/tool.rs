use std::marker::PhantomData;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{Error, State};

/// What the model is told about a tool.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    /// The name the model calls it by.
    pub name: String,
    /// When and how to use it. The model reads this.
    pub description: String,
    /// The JSON Schema of the arguments.
    pub parameters: Value,
    /// Whether a call of this tool must run alone, in the order the model asked, because of
    /// what it changes outside the thread: two edits to one file, say. Other calls made in
    /// the same reply run at the same time.
    pub sequential: bool,
}

impl ToolSpec {
    /// A tool whose calls may run at the same time as others.
    pub fn new(name: impl Into<String>, description: impl Into<String>, parameters: Value) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
            sequential: false,
        }
    }

    /// Makes calls of this tool run alone, in the order the model asked.
    #[must_use]
    pub fn sequential(mut self) -> Self {
        self.sequential = true;
        self
    }
}

/// What a tool is told about the call it is running.
pub struct Context<'a, S = ()> {
    /// The [`Thread::id`](crate::Thread::id) of the conversation.
    pub thread_id: &'a str,
    /// The [`ToolCall::id`](crate::ToolCall::id) of this call.
    pub call_id: &'a str,
    /// The thread's state.
    pub state: &'a State<S>,
}

impl<S> Clone for Context<'_, S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Context<'_, S> {}

/// One thing a model can call.
///
/// `S` is the state of the threads it works on. A tool that doesn't use state implements
/// `Tool<S>` for every `S`, as [`FnTool`] does.
///
/// ```
/// use intellect::{Context, Error, Tool, ToolSpec};
/// use serde_json::{Value, json};
///
/// /// Counts its own calls in the thread's state.
/// struct Count;
///
/// impl Tool<u32> for Count {
///     fn spec(&self) -> ToolSpec {
///         ToolSpec::new("count", "Adds one to the counter.", json!({"type": "object"}))
///     }
///
///     async fn call(&self, context: &Context<'_, u32>, _: Value) -> Result<String, Error> {
///         let count = context.state.update(|count| {
///             *count += 1;
///             *count
///         });
///         Ok(count.to_string())
///     }
/// }
/// ```
pub trait Tool<S = ()> {
    /// What the model is told about the tool.
    fn spec(&self) -> ToolSpec;

    /// Runs the tool and returns what the model reads.
    ///
    /// # Errors
    ///
    /// Any error. The agent doesn't stop: it tells the model what went wrong, so the model
    /// can try again or do something else.
    #[expect(
        async_fn_in_trait,
        reason = "an async closure's future can't be required to be Send on stable Rust"
    )]
    async fn call(&self, context: &Context<'_, S>, arguments: Value) -> Result<String, Error>;
}

impl<S, T: Tool<S>> Tool<S> for &T {
    fn spec(&self) -> ToolSpec {
        (**self).spec()
    }

    async fn call(&self, context: &Context<'_, S>, arguments: Value) -> Result<String, Error> {
        (**self).call(context, arguments).await
    }
}

impl<S, T: Tool<S>> Tool<S> for Arc<T> {
    fn spec(&self) -> ToolSpec {
        (**self).spec()
    }

    async fn call(&self, context: &Context<'_, S>, arguments: Value) -> Result<String, Error> {
        (**self).call(context, arguments).await
    }
}

/// A set of tools: what an [`Agent`](crate::Agent) holds.
///
/// Sets are built from other sets. `()` is the empty one, [`One`] holds a single [`Tool`], a
/// pair `(A, B)` holds everything in `A` and `B`, and a `Vec` holds a list whose length is
/// only known when the program runs. [`Agent::tool`](crate::Agent::tool) and
/// [`Agent::tools`](crate::Agent::tools) put them together for you.
///
/// Implement it yourself for a set that is found out at run time, such as the tools of an MCP
/// server, or to add something to every call of the set you wrap, such as a retry.
pub trait Tools<S = ()> {
    /// What the model is told about each tool.
    fn specs(&self) -> Vec<ToolSpec>;

    /// Runs the tool called `name`, or returns `None` when the set has no such tool.
    #[expect(
        async_fn_in_trait,
        reason = "an async closure's future can't be required to be Send on stable Rust"
    )]
    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>>;
}

impl<S> Tools<S> for () {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn call(
        &self,
        _: &Context<'_, S>,
        _: &str,
        _: &Value,
    ) -> impl Future<Output = Option<Result<String, Error>>> {
        std::future::ready(None)
    }
}

impl<S, A: Tools<S>, B: Tools<S>> Tools<S> for (A, B) {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.0.specs();
        specs.extend(self.1.specs());
        specs
    }

    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        match self.0.call(context, name, arguments).await {
            Some(result) => Some(result),
            None => self.1.call(context, name, arguments).await,
        }
    }
}

impl<S, T: Tools<S>> Tools<S> for Vec<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        self.iter().flat_map(Tools::specs).collect()
    }

    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        for tools in self {
            if let Some(result) = tools.call(context, name, arguments).await {
                return Some(result);
            }
        }
        None
    }
}

impl<S, T: Tools<S>> Tools<S> for &T {
    fn specs(&self) -> Vec<ToolSpec> {
        (**self).specs()
    }

    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        (**self).call(context, name, arguments).await
    }
}

impl<S, T: Tools<S>> Tools<S> for Arc<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        (**self).specs()
    }

    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        (**self).call(context, name, arguments).await
    }
}

/// The set that holds one [`Tool`].
pub struct One<T>(pub T);

impl<S, T: Tool<S>> Tools<S> for One<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![self.0.spec()]
    }

    async fn call(
        &self,
        context: &Context<'_, S>,
        name: &str,
        arguments: &Value,
    ) -> Option<Result<String, Error>> {
        if self.0.spec().name == name {
            Some(self.0.call(context, arguments.clone()).await)
        } else {
            None
        }
    }
}

/// A [`Tool`] made from an async function or closure.
///
/// The arguments are read into the function's argument type. What it returns is given to the
/// model as it is when it's a string, and as JSON otherwise. With the `schemars` feature,
/// [`tool`] works out the schema too.
///
/// ```
/// use intellect::{Error, FnTool};
/// use serde::Deserialize;
/// use serde_json::json;
///
/// #[derive(Deserialize)]
/// struct Add {
///     a: i64,
///     b: i64,
/// }
///
/// let add = FnTool::new(
///     "add",
///     "Adds two whole numbers.",
///     json!({
///         "type": "object",
///         "properties": {"a": {"type": "integer"}, "b": {"type": "integer"}},
///         "required": ["a", "b"]
///     }),
///     async |Add { a, b }| Ok::<_, Error>(a + b),
/// );
/// ```
pub struct FnTool<F, A> {
    spec: ToolSpec,
    run: F,
    arguments: PhantomData<fn(A)>,
}

impl<F, A> FnTool<F, A> {
    /// A tool called `name` that runs `run`. `parameters` is the JSON Schema of `run`'s
    /// argument.
    pub fn new<R, E>(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Value,
        run: F,
    ) -> Self
    where
        F: AsyncFn(A) -> Result<R, E>,
    {
        Self {
            spec: ToolSpec::new(name, description, parameters),
            run,
            arguments: PhantomData,
        }
    }

    /// Makes calls of this tool run alone, in the order the model asked. See
    /// [`ToolSpec::sequential`].
    #[must_use]
    pub fn sequential(mut self) -> Self {
        self.spec.sequential = true;
        self
    }
}

impl<S, F, A, R, E> Tool<S> for FnTool<F, A>
where
    F: AsyncFn(A) -> Result<R, E>,
    A: DeserializeOwned,
    R: Serialize,
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn call(&self, _: &Context<'_, S>, arguments: Value) -> Result<String, Error> {
        let arguments = serde_json::from_value(arguments).map_err(Error::json)?;
        let output = (self.run)(arguments).await.map_err(Error::tool)?;
        written(output)
    }
}

/// What the model reads of a tool's output: a string as it is, anything else as JSON.
pub(crate) fn written(output: impl Serialize) -> Result<String, Error> {
    match serde_json::to_value(output).map_err(Error::json)? {
        Value::String(text) => Ok(text),
        other => Ok(other.to_string()),
    }
}

/// A [`FnTool`] whose parameters are worked out from the function's argument type.
///
/// ```
/// use intellect::{Error, tool};
/// use schemars::JsonSchema;
/// use serde::Deserialize;
///
/// #[derive(Deserialize, JsonSchema)]
/// struct Add {
///     /// The first number.
///     a: i64,
///     /// The second number.
///     b: i64,
/// }
///
/// let add = tool("add", "Adds two whole numbers.", async |Add { a, b }| Ok::<_, Error>(a + b));
/// ```
#[cfg(feature = "schemars")]
#[cfg_attr(docsrs, doc(cfg(feature = "schemars")))]
pub fn tool<F, A, R, E>(
    name: impl Into<String>,
    description: impl Into<String>,
    run: F,
) -> FnTool<F, A>
where
    F: AsyncFn(A) -> Result<R, E>,
    A: schemars::JsonSchema,
{
    FnTool::new(name, description, schema_of::<A>(), run)
}

/// The JSON Schema of `T`, without the `$schema` line that some providers refuse.
#[cfg(feature = "schemars")]
pub(crate) fn schema_of<T: schemars::JsonSchema>() -> Value {
    let mut schema = Value::from(schemars::schema_for!(T));
    if let Value::Object(fields) = &mut schema {
        fields.remove("$schema");
    }
    schema
}

/// The JSON Schema of `T` in the strict form providers want for structured output: every
/// object lists all its properties as required and allows no others. An optional field stays
/// optional by being nullable, which is how schemars writes an `Option`.
#[cfg(feature = "schemars")]
pub(crate) fn strict_schema_of<T: schemars::JsonSchema>() -> Value {
    let mut schema = schema_of::<T>();
    close(&mut schema);
    schema
}

/// Makes every object under `schema` strict.
#[cfg(feature = "schemars")]
fn close(schema: &mut Value) {
    match schema {
        Value::Object(fields) => {
            if let Some(Value::Object(properties)) = fields.get("properties") {
                let names: Vec<Value> = properties.keys().cloned().map(Value::from).collect();
                fields.insert("required".into(), names.into());
                fields
                    .entry("additionalProperties")
                    .or_insert(Value::Bool(false));
            }
            fields.values_mut().for_each(close);
        }
        Value::Array(items) => items.iter_mut().for_each(close),
        _ => {}
    }
}
