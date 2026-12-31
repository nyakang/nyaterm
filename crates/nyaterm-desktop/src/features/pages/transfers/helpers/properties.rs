use super::format_permissions_octal;
use crate::models::TransferPropertiesState;
use nyaterm_files::sftp::SftpFileEntry;

pub(in crate::features::pages::transfers) use nyaterm_file_browser_gpui::transfer_view::properties::{symlink_input_row,format_permissions_symbolic};
pub(in crate::features::pages::transfers) fn transfer_properties_state_from_entry(
    entry: SftpFileEntry,
    session_id: Option<String>,
) -> TransferPropertiesState {
    let mode_value = entry
        .permissions
        .map(format_permissions_octal)
        .unwrap_or_else(|| "0644".to_string());
    TransferPropertiesState {
        symlink_target_value: String::new(),
        session_id,
        owner_value: String::new(),
        group_value: String::new(),
        selected_uid: None,
        selected_gid: None,
        owner_candidates: Vec::new(),
        group_candidates: Vec::new(),
        owner_picker_open: false,
        group_picker_open: false,
        owner_picker_filtering: false,
        group_picker_filtering: false,
        owner_catalog_loaded: false,
        group_catalog_loaded: false,
        owner_catalog_loading: false,
        group_catalog_loading: false,
        owner_catalog_generation: 0,
        group_catalog_generation: 0,
        entry,
        properties: None,
        mode_value,
        recursive: false,
        saving: false,
        error: None,
    }
}

pub(in crate::features::pages::transfers) fn parse_transfer_mode(value: &str) -> Option<u32> {
    let value = value.trim();
    if !(3..=4).contains(&value.len()) || !value.chars().all(|ch| ('0'..='7').contains(&ch)) {
        return None;
    }
    u32::from_str_radix(value, 8).ok()
}
