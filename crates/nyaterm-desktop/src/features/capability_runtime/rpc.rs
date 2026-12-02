use crate::features::mcp::server::rpc_failure;
use nyaterm_mcp_protocol::RpcError;
use serde_json::Value;

pub(super) fn respond(
    reply: tokio::sync::oneshot::Sender<Result<Value, RpcError>>,
    result: Result<Value, RpcError>,
) {
    let _ = reply.send(result);
}

pub(in crate::features) fn to_value<T: serde::Serialize>(value: T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(|error| rpc_failure("internal_error", &error.to_string()))
}

pub(super) fn to_value_string<T: serde::Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}
