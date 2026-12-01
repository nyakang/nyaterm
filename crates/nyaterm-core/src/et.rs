//! Persistent ET settings. Session credentials never belong in saved connections.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EtSettings {
    pub server_path: String,
    pub tcp_host: String,
    pub tcp_port: u16,
}
impl Default for EtSettings {
    fn default() -> Self {
        Self {
            server_path: "etterminal".into(),
            tcp_host: String::new(),
            tcp_port: 2022,
        }
    }
}
impl EtSettings {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.server_path.trim().is_empty()
            || self.server_path.len() > 4096
            || self.server_path.chars().any(char::is_control)
        {
            return Err("Invalid etterminal executable path");
        }
        if self.tcp_host.len() > 1024
            || self
                .tcp_host
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("Invalid ET host");
        }
        if self.tcp_port == 0 {
            return Err("Invalid ET TCP port");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        et::EtSettings,
        models::connection_batch::{
            BatchField, ConnectionBatchEdit, apply_connection_batch_edit,
            validate_connection_batch_edit,
        },
        models::{ConnectionType, SavedConnection},
    };
    #[test]
    fn defaults_unknown_fields_and_sync_preserve_et_identity() {
        let input = serde_json::json!({"id":"et", "name":"fixture", "type":"et", "host":"example.test", "et":{"future":42}, "unknown":true});
        let connection: SavedConnection = serde_json::from_value(input).unwrap();
        assert!(
            matches!(&connection.config, ConnectionType::Et { port:22, et, .. } if et == &EtSettings::default())
        );
        assert!(connection.config.is_ssh_backed());
        assert!(matches!(
            connection.config.ssh_bootstrap_config(),
            ConnectionType::Ssh { port: 22, .. }
        ));
        let value = serde_json::to_value(&connection).unwrap();
        assert_eq!(value["et"]["future"], 42);
        assert_eq!(value["unknown"], true);
        let portable = crate::sync_schema::project_record("connection", &value).unwrap();
        assert_eq!(portable["et"]["tcp_port"], 2022);
        let restored = crate::sync_schema::apply_record("connection", &value, &portable).unwrap();
        assert_eq!(restored["et"]["future"], 42);
        assert_eq!(
            serde_json::from_value::<SavedConnection>(restored).unwrap(),
            connection
        );
        assert_eq!(
            serde_json::from_value::<SavedConnection>(value).unwrap(),
            connection
        );
    }
    #[test]
    fn batch_edits_validate_et_ports_and_preserve_other_protocols() {
        let mut et: SavedConnection =
            serde_json::from_value(serde_json::json!({"name":"ET", "type":"et", "host":"h"}))
                .unwrap();
        let mut ssh: SavedConnection =
            serde_json::from_value(serde_json::json!({"name":"SSH", "type":"ssh", "host":"h"}))
                .unwrap();
        let original = ssh.clone();
        let mut edit = ConnectionBatchEdit::default();
        edit.et.tcp_port = BatchField::Set(0);
        assert!(validate_connection_batch_edit(&edit).is_err());
        edit.et.tcp_port = BatchField::Set(2222);
        edit.encoding = BatchField::Set("GBK".into());
        validate_connection_batch_edit(&edit).unwrap();
        apply_connection_batch_edit(&mut et, &edit);
        assert!(
            matches!(et.config, ConnectionType::Et { et, encoding, .. } if et.tcp_port == 2222 && encoding == "GBK")
        );
        edit.encoding = BatchField::Unchanged;
        apply_connection_batch_edit(&mut ssh, &edit);
        assert_eq!(ssh, original);
    }
    #[test]
    fn links_distinguish_ssh_port_and_reject_inline_passwords() {
        let parsed =
            crate::temporary_connection::parse_temporary_et_link("et://alice@[::1]:2222").unwrap();
        assert_eq!(parsed.port, 2222);
        assert_eq!(parsed.username, "alice");
        assert!(
            crate::temporary_connection::parse_temporary_et_link("et://alice:private@host")
                .is_err()
        );
    }
}
