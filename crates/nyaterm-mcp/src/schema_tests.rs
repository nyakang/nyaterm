use nyaterm_mcp_protocol::{MCP_TOOL_REGISTRY, tool, validate_tool_arguments};
use serde_json::{Value, json};

use crate::terminal_start::input_schema;

#[test]
fn all_advertised_tool_inputs_are_valid_json_schemas() {
    for definition in MCP_TOOL_REGISTRY {
        for targets in [false, true] {
            let schema = input_schema(definition.tool, targets).unwrap();
            jsonschema::validator_for(&schema).unwrap();
            assert_eq!(schema["type"], "object", "{}", definition.tool);
            for key in ["allOf", "anyOf", "oneOf", "not"] {
                assert!(
                    schema.get(key).is_none(),
                    "{} must advertise a plain object root without {key}",
                    definition.tool
                );
            }
        }
    }
}

#[test]
fn upload_schema_requires_source_and_destination_without_inline_payloads() {
    let schema = input_schema(tool::SFTP_UPLOAD, true).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let mut args = json!({"target":{"type":"connection","connectionId":"c"},"localPath":"C:\\build\\app.jar","remotePath":"/srv/app.jar"});
    assert!(validator.is_valid(&args));
    args["content"] = json!("not allowed");
    assert!(!validator.is_valid(&args));
    args.as_object_mut().unwrap().remove("content");
    args.as_object_mut().unwrap().remove("localPath");
    assert!(!validator.is_valid(&args));
}

#[test]
fn download_schema_requires_source_and_destination_without_inline_payloads() {
    let schema = input_schema(tool::SFTP_DOWNLOAD, true).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let mut args = json!({"target":{"type":"connection","connectionId":"c"},"localPath":"C:\\build\\app.jar","remotePath":"/srv/app.jar"});
    assert!(validator.is_valid(&args));
    args["content"] = json!("not allowed");
    assert!(!validator.is_valid(&args));
    args.as_object_mut().unwrap().remove("content");
    args.as_object_mut().unwrap().remove("localPath");
    assert!(!validator.is_valid(&args));
}

#[test]
fn inline_targets_preserve_field_contracts_and_runtime_enforces_exclusivity() {
    for targets in [false, true] {
        let schema = input_schema(tool::SFTP_LIST, targets).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let legacy = json!({"sessionId":"s", "path":"/tmp"});
        assert!(validator.is_valid(&legacy));
        assert!(validate_tool_arguments(tool::SFTP_LIST, &legacy).is_ok());
        assert_eq!(validator.is_valid(&json!({"path":"/tmp"})), targets);
        assert!(!validator.is_valid(&json!({"sessionId":"s"})));
        assert!(validate_tool_arguments(tool::SFTP_LIST, &json!({"path":"/tmp"})).is_err());
        for target in [
            json!({"type":"connection", "connectionId":"c"}),
            json!({"type":"session", "sessionId":"s"}),
        ] {
            let targeted = json!({"target":target, "path":"/tmp"});
            assert_eq!(validator.is_valid(&targeted), targets);
            assert!(validate_tool_arguments(tool::SFTP_LIST, &targeted).is_ok());
            let ambiguous = json!({
                "target":target, "sessionId":"s", "path":"/tmp"
            });
            assert!(validate_tool_arguments(tool::SFTP_LIST, &ambiguous).is_err());
            assert_eq!(validator.is_valid(&ambiguous), targets);
        }
        for target in [
            json!({"type":"connection"}),
            json!({"type":"session"}),
            json!({"type":"connection", "sessionId":"s"}),
            json!({"type":"session", "connectionId":"c"}),
            json!({"type":"unknown", "connectionId":"c"}),
            json!({"type":"connection", "connectionId":"c", "extra":true}),
        ] {
            assert!(!validator.is_valid(&json!({"target":target, "path":"/tmp"})));
        }
    }
}

#[test]
fn inline_enums_preserve_defaults_nullability_and_allowed_values() {
    for targets in [false, true] {
        let schema = input_schema(tool::SESSION_OPEN, targets).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert_eq!(schema["properties"]["mode"]["default"], "create");
        assert!(validator.is_valid(&json!({"connectionId":"c"})));
        for mode in ["create", "reuse_or_create"] {
            assert!(validator.is_valid(&json!({"connectionId":"c", "mode":mode})));
        }
        for mode in [Value::Null, json!("invalid"), json!(1)] {
            assert!(!validator.is_valid(&json!({"connectionId":"c", "mode":mode})));
        }

        let schema = input_schema(tool::TERMINAL_START, targets).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert_eq!(
            schema["properties"]["backend"]["default"],
            if targets {
                Value::Null
            } else {
                json!("inline_pty")
            }
        );
        assert!(validator.is_valid(&json!({"command":"pwd"})));
        assert!(!validator.is_valid(&json!({})));
        for backend in ["inline_pty", "ssh_exec"] {
            assert!(validator.is_valid(&json!({"command":"pwd", "backend":backend})));
        }
        assert_eq!(
            validator.is_valid(&json!({"command":"pwd", "backend":null})),
            targets
        );
        for backend in [json!("invalid"), json!(1)] {
            assert!(!validator.is_valid(&json!({"command":"pwd", "backend":backend})));
        }
    }
}
