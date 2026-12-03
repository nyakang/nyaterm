//! Local HTTP MCP configuration. Internal bridge credentials remain runtime-only.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum McpTransport {
    #[default]
    Stdio,
    StreamableHttp,
    Unknown(String),
}
impl McpTransport {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Stdio => "stdio",
            Self::StreamableHttp => "streamable_http",
            Self::Unknown(value) => value,
        }
    }
}
impl From<String> for McpTransport {
    fn from(value: String) -> Self {
        match value.as_str() {
            "stdio" => Self::Stdio,
            "streamable_http" => Self::StreamableHttp,
            _ => Self::Unknown(value),
        }
    }
}
impl From<McpTransport> for String {
    fn from(value: McpTransport) -> Self {
        value.as_str().to_owned()
    }
}
pub const fn default_http_port() -> u16 {
    8002
}

pub fn validate_http_token(token: &str) -> Result<(), &'static str> {
    if token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err("HTTP MCP token must contain exactly 64 hexadecimal characters")
    }
}

pub fn normalize_origin(value: &str) -> Result<String, &'static str> {
    let url = url::Url::parse(value).map_err(|_| "Invalid browser origin")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || value.contains('*')
    {
        return Err("Use an exact HTTP or HTTPS origin without a path, credentials or wildcard");
    }
    Ok(url.origin().ascii_serialization())
}

pub fn validate_http_settings(port: u16, origins: &[String]) -> Result<Vec<String>, &'static str> {
    if port == 0 {
        return Err("HTTP port must be between 1 and 65535");
    }
    if origins.len() > 64 {
        return Err("Too many browser origins");
    }
    let mut normalized = origins
        .iter()
        .map(|origin| normalize_origin(origin))
        .collect::<Result<Vec<_>, _>>()?;
    normalized.sort();
    normalized.dedup();
    Ok(normalized)
}

/// This result contains a secret and is only for explicit copy/export actions.
pub fn client_config(client: &str, port: u16, token: &str) -> Result<String, &'static str> {
    super::mcp_client::client_config(
        &super::mcp_client::McpClient::from(client.to_owned()),
        super::mcp_client::ConfigTransport::Http { port, token },
    )
}

#[cfg(test)]
mod tests {
    use super::{McpTransport, normalize_origin, validate_http_settings, validate_http_token};
    use crate::ai::{
        AiSettings, ExternalMcpSettings, ai_settings_has_secret, mask_ai_settings,
        merge_masked_ai_settings,
    };
    use crate::cloud_sync::MASKED_SECRET_VALUE;
    #[test]
    fn legacy_settings_and_future_fields_survive_round_trips() {
        let mut value: serde_json::Value =
            serde_json::from_str(r#"{"enabled":true,"future":{"a":1}}"#).unwrap();
        let settings: ExternalMcpSettings = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(settings.transport, McpTransport::Stdio);
        assert_eq!(settings.http_port, 8002);
        assert!(settings.http_fixed_token.is_none());
        assert_eq!(
            serde_json::to_value(settings).unwrap()["future"],
            value["future"]
        );
        value["transport"] = "future_transport".into();
        let settings: ExternalMcpSettings = serde_json::from_value(value).unwrap();
        assert!(matches!(settings.transport, McpTransport::Unknown(_)));
        assert_eq!(
            serde_json::to_value(settings).unwrap()["transport"],
            "future_transport"
        );
    }
    #[test]
    fn origin_validation_rejects_ambiguous_or_unsafe_entries() {
        for value in [
            "null",
            "*",
            "https://*.example.com",
            "https://a.example/path",
            "https://u:p@a.example",
            "file:///tmp/x",
            "https://a.example?x",
        ] {
            assert!(normalize_origin(value).is_err(), "{value}");
        }
        assert_eq!(
            normalize_origin("https://EXAMPLE.com:443/").unwrap(),
            "https://example.com"
        );
        assert!(validate_http_settings(0, &[]).is_err());
    }
    #[test]
    fn supported_settings_fixtures_keep_stdio_and_http_settings_round_trip() {
        for fixture in [
            include_str!("../../tests/fixtures/ai/settings_v3_tauri.json"),
            include_str!("../../tests/fixtures/ai/settings_v4_tauri.json"),
            include_str!("../../tests/fixtures/ai/settings_v5_tauri.json"),
            include_str!("../../tests/fixtures/ai/settings_v6_tauri.json"),
        ] {
            let mut settings: crate::ai::AiSettings = serde_json::from_str(fixture).unwrap();
            assert_eq!(settings.external_mcp.transport, McpTransport::Stdio);
            assert_eq!(settings.external_mcp.http_port, 8002);
            assert!(settings.external_mcp.http_fixed_token.is_none());
            settings.external_mcp.transport = McpTransport::StreamableHttp;
            settings.external_mcp.http_port = 9002;
            settings.external_mcp.http_allowed_origins = vec!["https://client.example".into()];
            settings.external_mcp.http_fixed_token = Some("a".repeat(64).into());
            let encoded = serde_json::to_value(&settings).unwrap();
            assert!(encoded["external_mcp"].get("token").is_none());
            let decoded: crate::ai::AiSettings = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded.external_mcp, settings.external_mcp);
        }
    }
    #[test]
    fn fixed_http_tokens_reject_invalid_or_header_unsafe_values() {
        assert!(validate_http_token(&"aF01".repeat(16)).is_ok());
        for token in [
            String::new(),
            "a".repeat(63),
            "a".repeat(65),
            "g".repeat(64),
            format!("{}\r\n", "a".repeat(62)),
            "é".repeat(32),
            MASKED_SECRET_VALUE.into(),
        ] {
            assert!(validate_http_token(&token).is_err());
        }
    }

    #[test]
    fn fixed_http_tokens_are_masked_preserved_and_explicitly_cleared() {
        let mut settings = AiSettings::default();
        assert!(!ai_settings_has_secret(&settings));
        settings.external_mcp.http_fixed_token = Some("a".repeat(64).into());
        assert!(ai_settings_has_secret(&settings));
        assert!(!format!("{settings:?}").contains(&"a".repeat(64)));
        let mut masked = mask_ai_settings(settings.clone());
        assert_eq!(
            masked.external_mcp.http_fixed_token.as_deref(),
            Some(MASKED_SECRET_VALUE)
        );
        assert_eq!(
            merge_masked_ai_settings(&settings, masked.clone()).external_mcp,
            settings.external_mcp
        );
        masked.external_mcp.http_fixed_token = None;
        let cleared = merge_masked_ai_settings(&settings, masked);
        assert!(cleared.external_mcp.http_fixed_token.is_none());
        assert!(!ai_settings_has_secret(&cleared));
        assert!(
            serde_json::to_value(cleared).unwrap()["external_mcp"]["http_fixed_token"].is_null()
        );
    }

    #[test]
    fn rotating_fixed_tokens_changes_runtime_configuration() {
        let mut current = ExternalMcpSettings::default();
        let mut next = current.clone();
        next.http_fixed_token = Some("a".repeat(64).into());
        assert!(!next.runtime_eq(&current));
        current = next.clone();
        assert!(next.runtime_eq(&current));
        next.http_fixed_token = Some("b".repeat(64).into());
        assert!(!next.runtime_eq(&current));
        next.http_fixed_token = None;
        assert!(!next.runtime_eq(&current));
    }
    #[test]
    fn client_configuration_uses_each_clients_native_format() {
        let config = super::client_config("codex", 8002, "fixture").unwrap();
        let value: toml::Value = toml::from_str(&config).unwrap();
        assert_eq!(
            value["mcp_servers"]["nyaterm"]["http_headers"]["Authorization"].as_str(),
            Some("Bearer fixture")
        );
        for client in ["claude", "cursor", "generic"] {
            let value: serde_json::Value =
                serde_json::from_str(&super::client_config(client, 8002, "fixture").unwrap())
                    .unwrap();
            let server = if client == "generic" {
                &value
            } else {
                &value["mcpServers"]["nyaterm"]
            };
            assert_eq!(server["url"], "http://127.0.0.1:8002/mcp");
            assert_eq!(server["headers"]["Authorization"], "Bearer fixture");
        }
    }
}
