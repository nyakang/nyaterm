use nyaterm_core::cloud_sync::control::CloudSyncOperationControl;
use nyaterm_core::{CloudSyncError, CloudSyncSettings, LocalCloudSyncOptions};
use nyaterm_store::StoreBlockingClient;

use super::{cloud_sync_selected, cloud_sync_v4};
pub(super) use cloud_sync_v4::SyncReport;
pub(super) use cloud_sync_v4::rotate_master_password;

pub(super) enum Preview {
    Fixed(Box<cloud_sync_v4::Preview>),
    Selected(Box<cloud_sync_selected::Preview>),
}

impl From<cloud_sync_v4::Preview> for Preview {
    fn from(preview: cloud_sync_v4::Preview) -> Self {
        Self::Fixed(Box::new(preview))
    }
}

impl Preview {
    pub(super) fn up_to_date(&self) -> bool {
        match self {
            Self::Fixed(preview) => preview.up_to_date(),
            Self::Selected(preview) => preview.up_to_date(),
        }
    }

    pub fn summary(&self) -> &cloud_sync_v4::PreviewSummary {
        match self {
            Self::Fixed(preview) => preview.presentation(),
            Self::Selected(preview) => preview.presentation(),
        }
    }
    pub fn resolve_batch(
        &mut self,
        store: &StoreBlockingClient,
        password: &str,
        decisions: &[(usize, usize)],
    ) -> Result<usize, CloudSyncError> {
        match self {
            Self::Fixed(preview) => preview.resolve_batch(store, password, decisions),
            Self::Selected(preview) => preview.resolve_batch(store, password, decisions),
        }
    }
}

pub(super) fn preview_manual(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    control: &CloudSyncOperationControl,
) -> Result<Preview, CloudSyncError> {
    if super::uses_selected_sync(settings) {
        cloud_sync_selected::preview(store, settings, options, control)
            .map(|preview| Preview::Selected(Box::new(preview)))
    } else {
        cloud_sync_v4::preview_manual(store, settings, options, control)
            .map(|preview| Preview::Fixed(Box::new(preview)))
    }
}

pub(super) fn apply_reviewed(
    store: &StoreBlockingClient,
    settings: &CloudSyncSettings,
    options: &LocalCloudSyncOptions,
    preview: Preview,
    control: &CloudSyncOperationControl,
    restore: bool,
) -> Result<SyncReport, CloudSyncError> {
    match preview {
        Preview::Selected(preview) if super::uses_selected_sync(settings) => {
            cloud_sync_selected::apply_reviewed(
                store, settings, options, *preview, control, restore,
            )
        }
        Preview::Fixed(preview) if !super::uses_selected_sync(settings) => {
            cloud_sync_v4::apply_reviewed(store, settings, options, *preview, control, restore)
        }
        _ => Err(CloudSyncError::LocalChangedDuringSync),
    }
}
