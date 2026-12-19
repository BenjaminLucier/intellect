//! Schemas worked out from Rust types.

mod common;

use common::{Script, call};
use intellect::{Agent, Assistant, Error, Thread, Tool, tool};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct Add {
    /// The first number.
    a: i64,
    /// The second number.
    b: i64,
}

#[derive(Deserialize, JsonSchema, Debug, PartialEq)]
struct Sum {
    sum: i64,
}

#[tokio::test]
async fn a_tool_and_an_answer_get_their_schemas_from_their_types() {
    let add = tool("add", "Adds two whole numbers.", async |Add { a, b }| {
        Ok::<_, Error>(a + b)
    });
    let parameters = Tool::<()>::spec(&add).parameters;
    assert_eq!(parameters["type"], "object");
    assert_eq!(
        parameters["properties"]["a"]["description"],
        "The first number."
    );
    assert_eq!(parameters["required"], json!(["a", "b"]));
    assert!(parameters.get("$schema").is_none());

    let model = Script::new([
        Assistant::calls([call("1", "add", json!({"a": 2, "b": 3}))]),
        Assistant::text(r#"{"sum": 5}"#),
    ]);
    let agent = Agent::new(&model).tool(add);
    let mut thread = Thread::new();
    thread.user("What is 2 + 3?");
    let sum: Sum = agent.extract(&mut thread, |_| Ok(())).await.unwrap();

    assert_eq!(sum, Sum { sum: 5 });
    let output = model.requests()[0].output.clone().unwrap();
    assert_eq!(output.schema["properties"]["sum"]["type"], "integer");
}

#[derive(Deserialize, JsonSchema, Debug, PartialEq)]
struct Place {
    name: String,
    /// Left out by the model when it doesn't know.
    population: Option<u64>,
    position: Position,
}

#[derive(Deserialize, JsonSchema, Debug, PartialEq)]
struct Position {
    latitude: f64,
    longitude: f64,
}

#[tokio::test]
async fn an_answer_gets_a_strict_schema_and_an_optional_field_may_be_null() {
    let model = Script::new([Assistant::text(
        r#"{"name": "Null Island", "population": null,
            "position": {"latitude": 0.0, "longitude": 0.0}}"#,
    )]);
    let mut thread = Thread::new();
    thread.user("Where do bad coordinates end up?");
    let place: Place = Agent::new(&model)
        .extract(&mut thread, |_| Ok(()))
        .await
        .unwrap();

    assert_eq!(place.population, None);
    let schema = model.requests()[0].output.clone().unwrap().schema;
    assert_eq!(
        schema["required"],
        json!(["name", "population", "position"])
    );
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["properties"]["population"]["type"],
        json!(["integer", "null"])
    );
    let position = &schema["$defs"]["Position"];
    assert_eq!(position["required"], json!(["latitude", "longitude"]));
    assert_eq!(position["additionalProperties"], false);
}
