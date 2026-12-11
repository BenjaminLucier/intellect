/// Makes a tool of a function.
///
/// The function's name is the tool's name, its doc comment is the description the model
/// reads, and its parameters are what the model fills in, each described by its own doc
/// comment. The tool is a unit struct named after the function, `add` giving `AddTool`, a
/// value to give to [`Agent::tool`](crate::Agent::tool). The function stays as it was.
///
/// ```
/// use intellect::{Agent, Error, tool};
/// # use intellect::{Model, Request, Response};
/// # struct Silent;
/// # impl Model for Silent {
/// #     async fn complete(&self, _: &Request) -> Result<Response, Error> {
/// #         Err(Error::model("silent"))
/// #     }
/// # }
/// # let model = Silent;
///
/// /// Adds two whole numbers.
/// #[tool]
/// async fn add(
///     /// The first number.
///     a: i64,
///     /// The second number.
///     b: i64,
/// ) -> i64 {
///     a + b
/// }
///
/// let agent = Agent::new(model).tool(AddTool);
/// ```
///
/// # The function
///
/// - **Parameters** are read from the model's JSON, so each type needs serde's `Deserialize`
///   and schemars' `JsonSchema`. An `Option` is a parameter the model may leave out.
///   Attributes for serde and schemars on a parameter work as on a struct's field.
/// - **The context** of the call comes with a parameter of the type
///   [`&Context<'_, S>`](crate::Context). The tool is then one for threads with the state
///   `S`, and without such a parameter one for any thread.
/// - **What it returns** is given to the model as it is when it's a string, and as JSON
///   otherwise. A function that returns a `Result` fails as a tool with its error, which the
///   agent tells the model about.
/// - It can be `async` or not, but not generic.
///
/// ```
/// use intellect::{Context, tool};
///
/// /// Adds to the running total and returns it.
/// #[tool(name = "add_to_total", sequential)]
/// fn add_to_total(
///     context: &Context<'_, i64>,
///     /// How much to add.
///     amount: i64,
/// ) -> i64 {
///     context.state.update(|total| {
///         *total += amount;
///         *total
///     })
/// }
/// ```
///
/// # Options
///
/// - `name = "..."`: the name the model calls the tool by, where it isn't the function's.
/// - `sequential`: calls of this tool run alone, in the order the model asked. See
///   [`ToolSpec::sequential`](crate::ToolSpec::sequential).
///
/// # What it writes
///
/// A unit struct that implements [`Tool`](crate::Tool), with the function's visibility and
/// doc comment. Its name is the function's in `UpperCamelCase` with `Tool` after it:
/// `add_to_total` gives `AddToTotalTool`, and `r#move` gives `MoveTool`.
///
/// The function itself stays as it was written, without the attributes on its parameters, so
/// it can still be called by its name, and its name is free for a `let` binding or a closure
/// parameter elsewhere in the module.
pub use intellect_macros::tool;

/// What the code written by `#[tool]` calls. Not part of the public API.
#[doc(hidden)]
pub mod __private {
    pub use schemars;
    pub use serde;
    pub use serde_json::Value;

    use crate::Error;

    /// The JSON Schema of a tool's arguments.
    pub fn schema_of<T: schemars::JsonSchema>() -> Value {
        crate::tool::schema_of::<T>()
    }

    /// Reads a tool's arguments from the model's JSON.
    ///
    /// # Errors
    ///
    /// [`Error::Json`] when they don't fit.
    pub fn arguments<T: serde::de::DeserializeOwned>(arguments: Value) -> Result<T, Error> {
        serde_json::from_value(arguments).map_err(Error::json)
    }

    /// What the model reads of a tool's output.
    ///
    /// # Errors
    ///
    /// [`Error::Json`] when the output can't be written as JSON.
    pub fn output(output: impl serde::Serialize) -> Result<String, Error> {
        crate::tool::written(output)
    }
}
