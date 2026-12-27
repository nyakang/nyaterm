use nyaterm_core::{MonitoringDashboard, MonitoringDashboardsDocument};

use super::{ConnectionStore, SETTINGS_MONITORING_DASHBOARDS, StorageError};

impl ConnectionStore {
    pub fn load_monitoring_dashboards(&self) -> Result<MonitoringDashboardsDocument, StorageError> {
        let value = self.load_settings_doc_value(
            SETTINGS_MONITORING_DASHBOARDS,
            serde_json::json!({"version": 1, "dashboards": []}),
        )?;
        let mut document: MonitoringDashboardsDocument = serde_json::from_value(value)?;
        document.normalize();
        Ok(document)
    }

    pub fn save_monitoring_dashboards(
        &self,
        document: &MonitoringDashboardsDocument,
    ) -> Result<(), StorageError> {
        let mut next = document.clone();
        next.normalize();
        next.validate()
            .map_err(|error| StorageError::InvalidData(error.to_string()))?;
        let value = serde_json::to_value(next)?;
        self.save_settings_doc_value(SETTINGS_MONITORING_DASHBOARDS, &value)
    }

    pub fn upsert_monitoring_dashboard(
        &self,
        dashboard: MonitoringDashboard,
    ) -> Result<MonitoringDashboardsDocument, StorageError> {
        let mut document = self.load_monitoring_dashboards()?;
        if let Some(existing) = document
            .dashboards
            .iter_mut()
            .find(|item| item.id == dashboard.id)
        {
            *existing = dashboard;
        } else {
            document.dashboards.push(dashboard);
        }
        self.save_monitoring_dashboards(&document)?;
        Ok(document)
    }

    pub fn delete_monitoring_dashboard(
        &self,
        id: &str,
    ) -> Result<MonitoringDashboardsDocument, StorageError> {
        let mut document = self.load_monitoring_dashboards()?;
        document.dashboards.retain(|dashboard| dashboard.id != id);
        self.save_monitoring_dashboards(&document)?;
        Ok(document)
    }
}

#[cfg(test)]
mod tests {
    use super::ConnectionStore;
    use nyaterm_core::{
        MonitoringDashboard, MonitoringDashboardLayout, MonitoringDashboardMetrics,
        MonitoringDashboardsDocument,
    };
    use serde_json::json;

    #[test]
    fn dashboard_document_round_trips_unknown_fields() {
        let directory =
            std::env::temp_dir().join(format!("nyaterm-monitoring-{}", nyaterm_core::uuid()));
        std::fs::create_dir_all(&directory).expect("temporary store directory");
        let store = ConnectionStore::open_in_memory(&directory).expect("open store");
        let mut dashboard = MonitoringDashboard {
            id: "dashboard-1".into(),
            name: "Servers".into(),
            layout: MonitoringDashboardLayout::Cards,
            metrics: MonitoringDashboardMetrics {
                gpu: true,
                ..Default::default()
            },
            ..Default::default()
        };
        dashboard
            .extra
            .insert("future".into(), json!({"enabled": true}));
        let mut document = MonitoringDashboardsDocument::default();
        document.extra.insert("vendor".into(), json!("preserve"));
        document.dashboards.push(dashboard);
        store
            .save_monitoring_dashboards(&document)
            .expect("save dashboards");
        let loaded = store.load_monitoring_dashboards().expect("load dashboards");
        assert_eq!(loaded.extra.get("vendor"), Some(&json!("preserve")));
        assert_eq!(
            loaded.dashboards[0].extra.get("future"),
            Some(&json!({"enabled": true}))
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
