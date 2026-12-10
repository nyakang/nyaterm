//! Local paths are resolved on the NyaTerm Host, never on a remote MCP client.
use crate::ExecutionTarget;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const FEATURE: &str = "file_upload";
pub const DOWNLOAD_FEATURE: &str = "file_download";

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
pub struct SftpDownloadArgs {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ExecutionTarget>,
    /// Absolute destination filename on the NyaTerm Host. Its parent must exist.
    pub local_path: String,
    /// Absolute remote source filename. Only regular-file contents can be downloaded.
    pub remote_path: String,
    /// Explicitly allow replacing an existing regular file. Defaults to false.
    #[serde(default)]
    pub overwrite: bool,
    /// Reuse for retries to retrieve the original job without downloading again.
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
            | crate::tool::SFTP_DOWNLOAD
            | crate::tool::SFTP_TRANSFER_STATUS
            | crate::tool::SFTP_TRANSFER_CANCEL
    )
}

/// Shared control tools work when either transfer direction is supported.
pub fn transfer_tool_supported(name: &str, upload: bool, download: bool) -> bool {
    match name {
        crate::tool::SFTP_UPLOAD => upload,
        crate::tool::SFTP_DOWNLOAD => download,
        crate::tool::SFTP_TRANSFER_STATUS | crate::tool::SFTP_TRANSFER_CANCEL => upload || download,
        _ => true,
    }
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
    fn download_contract_preserves_target_rules_and_rejects_inline_data() {
        for target in [
            json!({"sessionId":"s"}),
            json!({"target":{"type":"session","sessionId":"s"}}),
            json!({"target":{"type":"connection","connectionId":"c"}}),
        ] {
            for local in [
                "/tmp/file",
                "C:\\Downloads\\file",
                "\\\\server\\share\\file",
            ] {
                let mut args = target.clone();
                args["remotePath"] = json!("/srv/file");
                args["localPath"] = json!(local);
                assert!(validate_tool_arguments(tool::SFTP_DOWNLOAD, &args).is_ok());
                normalize_session_target(&mut args);
                assert!(validate_tool_arguments(tool::SFTP_DOWNLOAD, &args).is_ok());
                args["content"] = json!("base64");
                assert!(validate_tool_arguments(tool::SFTP_DOWNLOAD, &args).is_err());
            }
        }
        let valid = json!({"sessionId":"s","remotePath":"/srv/file","localPath":"/tmp/file"});
        for (key, value) in [
            ("localPath", "relative"),
            ("localPath", "/tmp/file/."),
            ("localPath", "/tmp/../file"),
            ("localPath", "/tmp/"),
            ("localPath", "C:file"),
            ("remotePath", "file"),
            ("remotePath", "/srv/../file"),
            ("remotePath", "/srv/"),
            ("remotePath", "/a\0"),
        ] {
            let mut args = valid.clone();
            args[key] = json!(value);
            assert!(
                validate_tool_arguments(tool::SFTP_DOWNLOAD, &args).is_err(),
                "{key} {value:?}"
            );
        }
        let mut args = valid;
        args["target"] = json!({"type":"connection","connectionId":"c"});
        assert!(validate_tool_arguments(tool::SFTP_DOWNLOAD, &args).is_err());
    }

    #[test]
    fn transfer_controls_are_available_for_either_direction() {
        for upload in [false, true] {
            for download in [false, true] {
                assert_eq!(
                    super::transfer_tool_supported(tool::SFTP_UPLOAD, upload, download),
                    upload
                );
                assert_eq!(
                    super::transfer_tool_supported(tool::SFTP_DOWNLOAD, upload, download),
                    download
                );
                for name in [tool::SFTP_TRANSFER_STATUS, tool::SFTP_TRANSFER_CANCEL] {
                    assert_eq!(
                        super::transfer_tool_supported(name, upload, download),
                        upload || download
                    );
                }
            }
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
