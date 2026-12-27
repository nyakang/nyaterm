//! Persisted configuration for the multi-connection monitoring workspace.
//!
//! Runtime leases, samples and credentials deliberately stay in desktop. This
//! module only contains the schema-neutral definition that can be stored,
//! backed up and synchronized.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MONITORING_DASHBOARD_SCHEMA_VERSION: u32 = 1;
pub const MONITORING_DASHBOARD_NAME_MAX_CHARS: usize = 120;
pub const MONITORING_DASHBOARD_MIN_INTERVAL_SECS: u32 = 1;
pub const MONITORING_DASHBOARD_MAX_INTERVAL_SECS: u32 = 60;
pub const MONITORING_DASHBOARD_DEFAULT_INTERVAL_SECS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MonitoringDashboardLayout {
    #[default]
    List,
    Cards,
}

impl MonitoringDashboardLayout {
    pub fn parse(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("cards") {
            Self::Cards
        } else {
            Self::List
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Cards => "cards",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitoringDashboardTarget {
    pub connection_id: String,
    /// Used when the saved connection was removed. A live connection's current
    /// name always wins over this hint.
    pub name_hint: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl MonitoringDashboardTarget {
    pub fn new(connection_id: impl Into<String>, name_hint: impl Into<String>) -> Self {
        Self {
            connection_id: connection_id.into(),
            name_hint: name_hint.into(),
            extra: Map::new(),
        }
    }
}

impl Default for MonitoringDashboardTarget {
    fn default() -> Self {
        Self::new(String::new(), String::new())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitoringDashboardMetrics {
    /// CPU, memory and network are always rendered in the dashboard.
    pub gpu: bool,
    pub npu: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for MonitoringDashboardMetrics {
    fn default() -> Self {
        Self {
            gpu: false,
            npu: false,
            extra: Map::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitoringDashboard {
    pub id: String,
    pub name: String,
    pub targets: Vec<MonitoringDashboardTarget>,
    pub layout: MonitoringDashboardLayout,
    pub metrics: MonitoringDashboardMetrics,
    pub interval_secs: u32,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for MonitoringDashboard {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            targets: Vec::new(),
            layout: MonitoringDashboardLayout::List,
            metrics: MonitoringDashboardMetrics::default(),
            interval_secs: MONITORING_DASHBOARD_DEFAULT_INTERVAL_SECS,
            extra: Map::new(),
        }
    }
}

impl MonitoringDashboard {
    pub fn normalize_interval(&mut self) {
        self.interval_secs = self.interval_secs.clamp(
            MONITORING_DASHBOARD_MIN_INTERVAL_SECS,
            MONITORING_DASHBOARD_MAX_INTERVAL_SECS,
        );
    }

    pub fn normalized_name(&self) -> String {
        self.name
            .trim()
            .chars()
            .take(MONITORING_DASHBOARD_NAME_MAX_CHARS)
            .collect()
    }

    pub fn deduplicate_targets(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.targets.retain(|target| {
            let id = target.connection_id.trim();
            !id.is_empty() && seen.insert(id.to_string())
        });
        for target in &mut self.targets {
            target.connection_id = target.connection_id.trim().to_string();
            target.name_hint = target.name_hint.trim().to_string();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitoringDashboardsDocument {
    pub version: u32,
    pub dashboards: Vec<MonitoringDashboard>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for MonitoringDashboardsDocument {
    fn default() -> Self {
        Self {
            version: MONITORING_DASHBOARD_SCHEMA_VERSION,
            dashboards: Vec::new(),
            extra: Map::new(),
        }
    }
}

impl MonitoringDashboardsDocument {
    pub fn normalize(&mut self) {
        for dashboard in &mut self.dashboards {
            dashboard.name = dashboard.normalized_name();
            dashboard.normalize_interval();
            dashboard.deduplicate_targets();
        }
        self.version = MONITORING_DASHBOARD_SCHEMA_VERSION.max(self.version);
    }

    pub fn validate(&self) -> Result<(), MonitoringDashboardValidationError> {
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for dashboard in &self.dashboards {
            if dashboard.id.trim().is_empty() || !ids.insert(dashboard.id.trim()) {
                return Err(MonitoringDashboardValidationError::DuplicateOrEmptyId);
            }
            let name = dashboard.name.trim();
            if name.is_empty() {
                return Err(MonitoringDashboardValidationError::EmptyName);
            }
            if name.chars().count() > MONITORING_DASHBOARD_NAME_MAX_CHARS {
                return Err(MonitoringDashboardValidationError::NameTooLong);
            }
            if !names.insert(name.to_lowercase()) {
                return Err(MonitoringDashboardValidationError::DuplicateName);
            }
            if !(MONITORING_DASHBOARD_MIN_INTERVAL_SECS..=MONITORING_DASHBOARD_MAX_INTERVAL_SECS)
                .contains(&dashboard.interval_secs)
            {
                return Err(MonitoringDashboardValidationError::IntervalOutOfRange);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitoringDashboardValidationError {
    DuplicateOrEmptyId,
    EmptyName,
    NameTooLong,
    DuplicateName,
    IntervalOutOfRange,
}

impl std::fmt::Display for MonitoringDashboardValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::DuplicateOrEmptyId => "monitor dashboard id is empty or duplicated",
            Self::EmptyName => "monitor dashboard name is empty",
            Self::NameTooLong => "monitor dashboard name is too long",
            Self::DuplicateName => "monitor dashboard name is duplicated",
            Self::IntervalOutOfRange => "monitor dashboard interval is out of range",
        })
    }
}

impl std::error::Error for MonitoringDashboardValidationError {}

#[cfg(test)]
mod tests {
    use super::{
        MonitoringDashboard, MonitoringDashboardTarget, MonitoringDashboardValidationError,
        MonitoringDashboardsDocument,
    };

    fn dashboard(id: &str, name: &str) -> MonitoringDashboard {
        MonitoringDashboard {
            id: id.into(),
            name: name.into(),
            ..Default::default()
        }
    }

    #[test]
    fn normalization_clamps_interval_and_deduplicates_targets() {
        let mut dashboard = dashboard("one", "  host  ");
        dashboard.interval_secs = 999;
        dashboard.targets = vec![
            MonitoringDashboardTarget::new("a", "A"),
            MonitoringDashboardTarget::new("a", "duplicate"),
            MonitoringDashboardTarget::new(" ", "empty"),
        ];
        dashboard.normalize_interval();
        dashboard.deduplicate_targets();
        assert_eq!(dashboard.interval_secs, 60);
        assert_eq!(dashboard.targets.len(), 1);
        assert_eq!(dashboard.targets[0].connection_id, "a");
    }

    #[test]
    fn document_preserves_unknown_fields() {
        let raw = serde_json::json!({
            "version": 1,
            "future_document": {"keep": true},
            "dashboards": [{
                "id": "one",
                "name": "Host",
                "future_dashboard": 7,
                "targets": [{"connection_id": "c", "name_hint": "C", "future_target": 9}]
            }]
        });
        let document: MonitoringDashboardsDocument = serde_json::from_value(raw.clone()).unwrap();
        let encoded = serde_json::to_value(document).unwrap();
        assert_eq!(encoded["future_document"]["keep"], true);
        assert_eq!(encoded["dashboards"][0]["future_dashboard"], 7);
        assert_eq!(encoded["dashboards"][0]["targets"][0]["future_target"], 9);
    }

    #[test]
    fn validation_rejects_duplicate_names_case_insensitively() {
        let document = MonitoringDashboardsDocument {
            dashboards: vec![dashboard("one", "Host"), dashboard("two", "host")],
            ..Default::default()
        };
        assert_eq!(
            document.validate(),
            Err(MonitoringDashboardValidationError::DuplicateName)
        );
    }
}
