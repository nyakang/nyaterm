use serde_json::Value;

use crate::{
    MCP_TOOL_REGISTRY, supports_connection_target, tool_input_schema,
    tool_input_schema_for_features,
};

fn assert_inline(value: &Value, path: &str) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                assert!(
                    !matches!(key.as_str(), "$ref" | "$defs" | "definitions"),
                    "tool parameters must be inline: {path}/{key}"
                );
                assert_inline(value, &format!("{path}/{key}"));
            }
        }
        Value::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                assert_inline(value, &format!("{path}/{index}"));
            }
        }
        _ => {}
    }
}

#[test]
fn all_tool_inputs_are_inline_for_native_providers_and_both_host_versions() {
    for definition in MCP_TOOL_REGISTRY {
        let name = definition.tool;
        assert_inline(&tool_input_schema(name).unwrap(), name);
        for targets in [false, true] {
            assert_inline(
                &tool_input_schema_for_features(name, targets).unwrap(),
                &format!("{name}/connection_targets={targets}"),
            );
        }
    }
}

#[test]
fn tool_parameter_roots_are_plain_objects_for_strict_providers() {
    for definition in MCP_TOOL_REGISTRY {
        let name = definition.tool;
        for targets in [false, true] {
            let schema = tool_input_schema_for_features(name, targets).unwrap();
            assert_eq!(schema["type"], "object", "{name}/targets={targets}");
            for key in ["allOf", "anyOf", "oneOf", "not"] {
                assert!(
                    schema.get(key).is_none(),
                    "{name}/targets={targets} must not advertise root {key}"
                );
            }
            if targets && supports_connection_target(name) {
                assert!(
                    schema["properties"]["target"]["description"].is_string(),
                    "{name} target guidance"
                );
                assert!(
                    schema["properties"]["sessionId"]["description"].is_string(),
                    "{name} sessionId guidance"
                );
            }
        }
    }
}
