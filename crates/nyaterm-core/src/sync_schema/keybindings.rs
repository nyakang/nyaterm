//! Extension-channel keybindings have a platform-qualified identity. The
//! released generic projection remains unchanged for compatibility readers.
use serde::{Deserialize, Serialize};

use super::{SyncFieldId, SyncProjection, SyncResourceId, SyncValues};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeybindingPlatform {
    Windows,
    Linux,
    Macos,
}

impl KeybindingPlatform {
    pub const fn current() -> Option<Self> {
        if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "macos") {
            Some(Self::Macos)
        } else {
            None
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Macos => "macos",
        }
    }

    pub fn recognizes(id: &str) -> bool {
        [Self::Windows, Self::Linux, Self::Macos]
            .into_iter()
            .any(|platform| platform.action(id).is_some())
    }

    pub fn qualify(self, action: &str) -> String {
        format!("{}/{action}", self.key())
    }

    pub fn action(self, id: &str) -> Option<&str> {
        let (platform, action) = id.split_once('/')?;
        (platform == self.key() && !action.is_empty()).then_some(action)
    }

    /// Applied once to an ordinary local projection, before capture. Physical
    /// key names are kept exactly as configured; Ctrl/Cmd are never translated.
    pub fn qualify_projection(self, projection: &mut SyncProjection) {
        projection.values = std::mem::take(&mut projection.values)
            .into_iter()
            .map(|(key, value)| {
                let Some(mut field) = SyncFieldId::from_key(&key) else {
                    return (key, value);
                };
                if field.resource.kind == "keybinding" {
                    field.resource =
                        SyncResourceId::new("keybinding", self.qualify(&field.resource.id));
                }
                (field.key(), value)
            })
            .collect();
        projection.edited = std::mem::take(&mut projection.edited)
            .into_iter()
            .map(|mut field| {
                if field.resource.kind == "keybinding" {
                    field.resource.id = self.qualify(&field.resource.id);
                }
                field
            })
            .collect();
    }

    pub fn retain_platform(self, values: &mut SyncValues) {
        values.retain(|key, _| {
            SyncFieldId::from_key(key).is_some_and(|field| {
                field.resource.kind != "keybinding" || self.action(&field.resource.id).is_some()
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::KeybindingPlatform;
    use crate::sync_schema::{SyncFieldId, SyncProjection};
    use serde_json::json;

    #[test]
    fn bindings_stay_on_their_original_platform_without_modifier_conversion() {
        for platform in [
            KeybindingPlatform::Linux,
            KeybindingPlatform::Windows,
            KeybindingPlatform::Macos,
        ] {
            let mut projection = SyncProjection::default();
            projection
                .record(
                    "keybinding",
                    "terminal/copy",
                    &json!({"value":"ctrl-shift-c"}),
                )
                .unwrap();
            platform.qualify_projection(&mut projection);
            for key in projection.values.keys() {
                let field = SyncFieldId::from_key(key).unwrap();
                assert_eq!(platform.action(&field.resource.id), Some("terminal/copy"));
            }
            assert!(
                projection
                    .values
                    .values()
                    .any(|value| value.decode().unwrap() == json!("ctrl-shift-c"))
            );
            let other = if platform == KeybindingPlatform::Linux {
                KeybindingPlatform::Macos
            } else {
                KeybindingPlatform::Linux
            };
            other.retain_platform(&mut projection.values);
            assert!(projection.values.is_empty());
        }
    }
}
