use crate::models::TransferBrowserNavigationSnapshot;
use nyaterm_files::file_browser::external_edit::ExternalEditTarget;
use nyaterm_files::local_revision::LocalFileVersion;
use nyaterm_files::sftp::SftpFileEntry;
use std::path::PathBuf;
use std::sync::Arc;

/// Immutable identity captured before a result temporarily selects an inactive browser cache.
pub(super) struct TransferEventContext<'a> {
    pub event_id: &'a String,
    pub job_session_id: &'a Option<String>,
    pub inactive_browser: bool,
}

pub(super) struct ExternalUploadStart {
    pub session_id: Option<String>,
    pub job_id: String,
    pub remote_path: String,
    pub raw_path_token: Option<String>,
    pub local_path: PathBuf,
}
pub(super) struct ExternalWatchStart {
    pub session_id: Option<String>,
    pub job_id: String,
    pub remote_path: String,
    pub raw_path_token: Option<String>,
    pub local_path: PathBuf,
    pub baseline: LocalFileVersion,
}
pub(super) struct ZmodemUploadStart {
    pub session_id: String,
    pub files: Vec<PathBuf>,
    pub overwrite: bool,
}

/// Deferred work for one event application. The dispatcher applies these in the original order,
/// after returning the job and before restoring/releasing the relevant session resources.
#[derive(Default)]
pub(super) struct TransferEventEffects {
    pub dirty: bool,
    pub notify_app: bool,
    pub notify_preview: bool,
    pub external_sync_to_start: Option<ExternalUploadStart>,
    pub external_target_to_store: Option<(String, Arc<ExternalEditTarget>)>,
    pub external_watch_to_start: Option<ExternalWatchStart>,
    pub external_sync_prompt_to_open: Option<String>,
    pub zmodem_upload_after_probe: Option<ZmodemUploadStart>,
    pub open_after_create: Option<SftpFileEntry>,
    pub browser_navigation_rollback: Option<(TransferBrowserNavigationSnapshot, String)>,
    pub browser_listing_completed: bool,
    pub remote_path_to_set: Option<String>,
    pub sync_properties_inputs: bool,
}

impl TransferEventEffects {
    pub(super) fn preview_updated(
        &mut self,
        transfer: &super::super::state::TransferFeatureState,
        id: &str,
    ) {
        self.notify_app = true;
        self.notify_preview = transfer
            .active_preview_tab()
            .is_some_and(|tab| tab.id == id);
    }
}
