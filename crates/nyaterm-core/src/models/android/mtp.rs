//! Ephemeral MTP locations. Never serialize object handles into saved connections.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MtpObjectRef {
    pub generation: u64,
    pub storage: String,
    pub object: String,
    /// A destination to create beneath this object, rather than an existing object.
    pub child: Option<String>,
}
impl std::fmt::Debug for MtpObjectRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MtpObjectRef")
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use crate::models::android::AndroidDeviceSelector;
    #[test]
    fn existing_adb_selectors_keep_their_serialized_shape() {
        for json in [
            r#"{"kind":"usb","serial":"fixture"}"#,
            r#"{"kind":"tcp","host":"localhost","port":5555}"#,
            r#"{"kind":"mtp","id":"fixture"}"#,
        ] {
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            let selector: AndroidDeviceSelector = serde_json::from_value(value.clone()).unwrap();
            assert!(selector.validate().is_ok());
            assert_eq!(serde_json::to_value(selector).unwrap(), value);
        }
    }
    #[test]
    fn unsupported_modes_and_fields_round_trip_without_falling_back_to_adb() {
        for value in [
            serde_json::json!({"kind":"future", "extra":true}),
            serde_json::json!({"kind":"usb", "serial":"fixture", "extra":true}),
        ] {
            let selector: AndroidDeviceSelector = serde_json::from_value(value.clone()).unwrap();
            assert!(selector.validate().is_err());
            assert_eq!(serde_json::to_value(selector).unwrap(), value);
        }
    }
}

#[cfg(test)]
mod saved_tests {
    use crate::SavedConnection;
    #[test]
    fn saved_android_connections_keep_legacy_type_and_unknown_selector_data() {
        for device in [
            serde_json::json!({"kind":"usb","serial":"fixture"}),
            serde_json::json!({"kind":"tcp","host":"localhost","port":5555}),
            serde_json::json!({"kind":"mtp","id":"fixture"}),
            serde_json::json!({"kind":"future","opaque":{"preserve":true}}),
        ] {
            let raw = serde_json::json!({"id":"android-fixture","name":"Android","type":"adb","device":device});
            let saved: SavedConnection = serde_json::from_value(raw).unwrap();
            let encoded = serde_json::to_value(&saved).unwrap();
            assert_eq!(encoded["type"], "adb");
            assert_eq!(encoded["device"], device);
            let restored: SavedConnection = serde_json::from_value(encoded).unwrap();
            assert_eq!(restored.config, saved.config);
        }
    }
}
