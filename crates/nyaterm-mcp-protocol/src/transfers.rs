//! Local paths are resolved on the NyaTerm Host, never on a remote MCP client.
use crate::ExecutionTarget;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const FEATURE: &str = "file_upload";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SftpUploadArgs {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ExecutionTarget>,
    /// Absolute path to a regular file on the machine running NyaTerm.
    pub local_path: String,
    /// Absolute remote filename, including its basename. Parent directories must exist.
    pub remote_path: String,
    /// Explicitly allow replacing an existing regular file. Defaults to false.
    #[serde(default)]
    pub overwrite: bool,
    /// Reuse for retries to retrieve the original job without uploading again.
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferJobArgs {
    pub job_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TransferStatus {
    Queued,
    Running,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
}

impl TransferStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TransferJobResult {
    pub job_id: String,
    pub target: ExecutionTarget,
    pub status: TransferStatus,
    pub bytes_transferred: u64,
    pub total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

pub fn is_transfer_tool(name: &str) -> bool {
    matches!(
        name,
        crate::tool::SFTP_UPLOAD
            | crate::tool::SFTP_TRANSFER_STATUS
            | crate::tool::SFTP_TRANSFER_CANCEL
    )
}

#[cfg(test)]
mod tests {
    use crate::{normalize_session_target, tool, validate_tool_arguments, validate_tool_result};
    use serde_json::json;

    #[test]
    fn upload_accepts_paths_and_targets_but_never_inline_file_contents() {
        let mut args = json!({"target":{"type":"session","sessionId":"s"},"localPath":"C:\\build\\app.jar","remotePath":"/tmp/app.jar","idempotencyKey":"release"});
        assert!(validate_tool_arguments(tool::SFTP_UPLOAD, &args).is_ok());
        normalize_session_target(&mut args);
        assert_eq!(args["sessionId"], "s");
        assert!(validate_tool_arguments(tool::SFTP_UPLOAD, &args).is_ok());
        args["content"] = json!("base64");
        assert!(validate_tool_arguments(tool::SFTP_UPLOAD, &args).is_err());
        args.as_object_mut().unwrap().remove("content");
        for path in [
            "relative.jar",
            "/tmp/",
            "/tmp/../app.jar",
            "/tmp/./app.jar",
            "/tmp/a\0",
        ] {
            args["remotePath"] = json!(path);
            assert!(
                validate_tool_arguments(tool::SFTP_UPLOAD, &args).is_err(),
                "{path:?}"
            );
        }
    }

    #[test]
    fn upload_completion_requires_confirmed_final_byte_counts() {
        let mut result = json!({"jobId":"j","target":{"type":"connection","connectionId":"c"},"status":"running","bytesTransferred":104857600u64,"totalBytes":104857600u64});
        assert!(validate_tool_result(tool::SFTP_TRANSFER_STATUS, &result).is_ok());
        result["status"] = json!("completed");
        assert!(validate_tool_result(tool::SFTP_TRANSFER_STATUS, &result).is_ok());
        result["bytesTransferred"] = json!(12);
        assert!(validate_tool_result(tool::SFTP_TRANSFER_STATUS, &result).is_err());
        result["status"] = json!("arbitrary");
        assert!(validate_tool_result(tool::SFTP_TRANSFER_STATUS, &result).is_err());
    }
}
