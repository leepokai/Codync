use crate::request::{replies, reread_reply};
use crate::{Notification, Request, Status};
use schemars::SchemaGenerator;
use schemars::generate::SchemaSettings;
use schemars::transform::RecursiveTransform;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const FIXTURES: &str = include_str!("../fixtures.json");

fn fixtures() -> Vec<Value> {
    serde_json::from_str(FIXTURES).unwrap()
}

/// Every number as a float, so `30` and `30.0` are one value as they are in JSON.
fn floats(value: Value) -> Value {
    match value {
        Value::Number(n) => n.as_f64().into(),
        Value::Array(items) => items.into_iter().map(floats).collect(),
        Value::Object(fields) => fields.into_iter().map(|(k, v)| (k, floats(v))).collect(),
        other => other,
    }
}

fn reread<T: DeserializeOwned + serde::Serialize>(value: &Value) -> Value {
    let read: T = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{e}: {value}"));
    serde_json::to_value(read).unwrap()
}

/// Reading a fixture and writing it back loses and adds nothing, so each field of it is one the types know.
#[test]
fn every_fixture_is_exactly_what_the_types_say() {
    for f in fixtures() {
        let name = &f["name"];
        if f["notification"].is_object() {
            assert_eq!(floats(reread::<Notification>(&f["notification"])), floats(f["notification"].clone()), "{name}");
            continue;
        }
        let request = &f["request"];
        assert_eq!(floats(reread::<Request>(request)), floats(request.clone()), "{name}");
        let reply = reread_reply(request["method"].as_str().unwrap(), f["reply"].clone()).unwrap();
        assert_eq!(floats(reply), floats(f["reply"].clone()), "{name}'s reply");
    }
}

/// The methods named in a schema's tagged union.
fn methods(schema: &Value) -> BTreeSet<String> {
    let one_of = schema["oneOf"].as_array().unwrap().iter();
    one_of.map(|s| s["properties"]["method"]["const"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn every_message_has_a_fixture() {
    let schema = schema();
    for (kind, key) in [("Request", "request"), ("Notification", "notification")] {
        let shown: BTreeSet<String> =
            fixtures().iter().filter_map(|f| f[key]["method"].as_str().map(str::to_owned)).collect();
        assert_eq!(shown, methods(&schema["$defs"][kind]), "{kind}");
    }
}

/// Moves the fields beside a flattened enum into each of its variants, so each can refuse unknown fields.
fn unflatten(schema: &mut schemars::Schema) {
    if schema.get("oneOf").is_none() || schema.get("properties").is_none() {
        return;
    }
    let (fields, required) = (schema.remove("properties"), schema.remove("required"));
    let (Some(Value::Object(fields)), Some(Value::Array(required))) = (fields, required) else { return };
    schema.remove("type");
    for variant in schema.get_mut("oneOf").and_then(Value::as_array_mut).into_iter().flatten() {
        variant["properties"].as_object_mut().unwrap().extend(fields.clone());
        variant["required"].as_array_mut().unwrap().extend(required.clone());
    }
}

/// The schema the Swift tests read, written from the types. Unknown fields are refused, so a field one side adds
/// without the types fails that side's test.
fn schema() -> Value {
    let closed = RecursiveTransform(|schema: &mut schemars::Schema| {
        unflatten(schema);
        if schema.get("properties").is_some() {
            schema.insert("additionalProperties".into(), false.into());
        }
    });
    let mut schemas: SchemaGenerator = SchemaSettings::draft2020_12().with_transform(closed).into_generator();
    schemas.subschema_for::<Request>();
    schemas.subschema_for::<Notification>();
    let replies: serde_json::Map<String, Value> =
        replies(&mut schemas).into_iter().map(|(method, schema)| (method.into(), schema.into())).collect();
    let defs = schemas.take_definitions(true);
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "description": "screen.sock's messages, written by codync-screen-protocol's tests: don't edit it.",
        "replies": replies,
        "$defs": defs,
    })
}

/// Compared as values: in a whole workspace build another crate turns on `serde_json`'s `preserve_order`.
#[test]
fn the_schema_is_the_types() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/schema.json");
    let current = schema();
    if std::env::var_os("UPDATE_SCHEMA").is_some() {
        std::fs::write(path, format!("{}\n", serde_json::to_string_pretty(&current).unwrap())).unwrap();
    }
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_default()).unwrap_or_default();
    assert!(stored == current, "schema.json is old: run UPDATE_SCHEMA=1 cargo test -p codync-screen-protocol");
}

#[test]
fn a_helper_that_names_no_protocol_speaks_the_first() {
    let status: Status = serde_json::from_value(json!({"capture": true, "version": "2.1.0"})).unwrap();
    assert_eq!((status.protocol, status.capture), (1, true), "and a field this host doesn't know is no error");
}

#[test]
fn a_streams_unknown_failure_is_its_pipelines() {
    let n: Notification = serde_json::from_value(
        json!({"method": "session", "params": {"session": "s", "state": "failed", "error": "?"}}),
    )
    .unwrap();
    assert!(matches!(
        n,
        Notification::Session { state: crate::SessionState::Failed { error: crate::StreamFailure::Pipeline }, .. }
    ));
}
