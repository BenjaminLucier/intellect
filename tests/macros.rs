//! The `#[tool]` attribute.

use intellect::{Context, Error, State, Tool, ToolSpec, tool};
use serde::Deserialize;
use serde_json::{Value, json};

/// Adds two whole numbers.
///
/// Use it for sums.
#[tool]
async fn add(
    /// The first number.
    a: i64,
    /// The second number.
    b: i64,
) -> i64 {
    tokio::task::yield_now().await;
    a + b
}

/// Greets someone.
#[tool(name = "say_hello", sequential)]
fn greet(
    /// Who to greet.
    name: String,
    /// A title to put before the name.
    title: Option<String>,
) -> String {
    match title {
        Some(title) => format!("Hello, {title} {name}!"),
        None => format!("Hello, {name}!"),
    }
}

/// Adds to the running total and returns it.
#[tool]
fn add_to_total(
    context: &Context<'_, i64>,
    /// How much to add.
    mut amount: i64,
) -> i64 {
    amount *= 2;
    context.state.update(|total| {
        *total += amount;
        *total
    })
}

/// Where something is.
#[derive(Deserialize, schemars::JsonSchema)]
struct Place {
    city: String,
}

/// Looks up a place, and fails for one it doesn't know.
#[tool]
async fn look_up(
    /// The place to look up.
    #[serde(rename = "where")]
    place: Place,
) -> Result<Value, String> {
    tokio::task::yield_now().await;
    if place.city == "Paris" {
        Ok(json!({"country": "France"}))
    } else {
        Err(format!("{} is not on the map", place.city))
    }
}

/// Says what time it is.
#[tool]
pub fn now() -> &'static str {
    "noon"
}

/// Calls `tool` on a thread with `state`.
async fn call<S>(tool: &impl Tool<S>, state: S, arguments: Value) -> Result<String, Error> {
    let state = State::new(state);
    let context = Context {
        thread_id: "thread",
        call_id: "call",
        state: &state,
    };
    tool.call(&context, arguments).await
}

fn spec(tool: &impl Tool) -> ToolSpec {
    tool.spec()
}

#[test]
fn the_function_and_its_parameters_describe_the_tool() {
    let spec = spec(&AddTool);

    assert_eq!(spec.name, "add");
    assert_eq!(
        spec.description,
        "Adds two whole numbers.\n\nUse it for sums."
    );
    assert!(!spec.sequential);
    let properties = &spec.parameters["properties"];
    assert_eq!(properties["a"]["type"], "integer");
    assert_eq!(properties["a"]["description"], "The first number.");
    assert_eq!(properties["b"]["description"], "The second number.");
    assert_eq!(spec.parameters["required"], json!(["a", "b"]));
    assert_eq!(spec.parameters.get("$schema"), None);
}

#[test]
fn options_set_the_name_and_the_order_of_calls() {
    let spec = spec(&GreetTool);

    assert_eq!(spec.name, "say_hello");
    assert!(spec.sequential);
    // A parameter that may be left out is not required.
    assert_eq!(spec.parameters["required"], json!(["name"]));
}

#[tokio::test]
async fn a_call_fills_the_parameters_and_returns_what_the_function_does() {
    let sum = call(&AddTool, (), json!({"a": 2, "b": 3})).await.unwrap();
    assert_eq!(sum, "5");

    // A string is given as it is, not as JSON.
    let plain = call(&GreetTool, (), json!({"name": "Ada"})).await.unwrap();
    assert_eq!(plain, "Hello, Ada!");
    let titled = json!({"name": "Ada", "title": "Countess"});
    let titled = call(&GreetTool, (), titled).await.unwrap();
    assert_eq!(titled, "Hello, Countess Ada!");

    assert_eq!(
        call(&NowTool, "any state", json!({})).await.unwrap(),
        "noon"
    );
}

#[tokio::test]
async fn a_tool_with_a_context_reads_and_writes_the_state() {
    let state = State::new(10);
    let context = Context {
        thread_id: "thread",
        call_id: "call",
        state: &state,
    };

    let total = AddToTotalTool.call(&context, json!({"amount": 4})).await;

    assert_eq!(total.unwrap(), "18");
    assert_eq!(state.get(|total| *total), 18);
    assert_eq!(
        Tool::<i64>::spec(&AddToTotalTool).parameters["required"],
        json!(["amount"])
    );
}

#[tokio::test]
async fn a_result_is_the_output_or_the_tools_failure() {
    assert_eq!(spec(&LookUpTool).parameters["required"], json!(["where"]));

    let found = call(&LookUpTool, (), json!({"where": {"city": "Paris"}})).await;
    assert_eq!(found.unwrap(), r#"{"country":"France"}"#);

    let lost = call(&LookUpTool, (), json!({"where": {"city": "Atlantis"}})).await;
    let Err(Error::Tool(cause)) = lost else {
        panic!("not a tool error: {lost:?}");
    };
    assert_eq!(cause.to_string(), "Atlantis is not on the map");
}

#[tokio::test]
async fn arguments_that_do_not_fit_are_a_json_error() {
    let wrong = call(&AddTool, (), json!({"a": "two", "b": 3})).await;

    assert!(matches!(wrong, Err(Error::Json(_))), "{wrong:?}");
}

/// Doubles a number.
#[tool]
fn double(
    /// The number, with the function's name.
    double: i64,
) -> i64 {
    double * 2
}

/// Says which way to go.
#[tool]
fn r#move() -> &'static str {
    "north"
}

#[tokio::test]
async fn the_function_stays_as_it_was_and_its_name_is_free() {
    // The function can still be called.
    assert_eq!(add(2, 3).await, 5);
    assert_eq!(greet("Ada".into(), None), "Hello, Ada!");

    // A binding or a parameter may have the function's name.
    let add = 2;
    let greet = |now: i64| now + add;
    assert_eq!(greet(1), 3);

    // A parameter may have it too.
    assert_eq!(
        call(&DoubleTool, (), json!({"double": 4})).await.unwrap(),
        "8"
    );

    // A raw name loses its `r#`.
    assert_eq!(spec(&MoveTool).name, "move");
    assert_eq!(call(&MoveTool, (), json!({})).await.unwrap(), "north");
}
