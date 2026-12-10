//! Base application binaries shared by the macOS packager and updater.

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Deserialize)]
pub struct MacosBundleLayout {
    executable: String,
    helper_binaries: Vec<String>,
}

impl MacosBundleLayout {
    /// Independently installed native components are not part of the app bundle.
    pub fn binaries(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.executable.as_str())
            .chain(self.helper_binaries.iter().map(String::as_str))
    }
}

pub fn macos_bundle_layout() -> &'static MacosBundleLayout {
    static LAYOUT: OnceLock<MacosBundleLayout> = OnceLock::new();
    LAYOUT.get_or_init(|| {
        serde_json::from_str(include_str!("macos-bundle.json"))
            .expect("bundled macOS package contract must be valid")
    })
}
