use super::panel::TransferPanel;
use crate::features::transfers::drag_export::DraggedSelection;
use crate::models::{TransferBrowserColumnWidths, TransferRenameState};
use gpui::{AnyElement, Context, IntoElement};
use nyaterm_file_browser_gpui::transfer_view::{
    entry::{self, EntryPresentation},
    models::{InlineRename, RowDragDecorator},
};
use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};
use nyaterm_ui::ThemePalette;
use nyaterm_ui::visual::{RowStyle, RowVisualState};

pub(in crate::features) use nyaterm_file_browser_gpui::formatting::format_browser_file_size;

pub(super) fn transfer_browser_parent_entry_row(
    palette: ThemePalette,
    widths: TransferBrowserColumnWidths,
    metrics: nyaterm_ui::sizing::UiMetrics,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    entry::transfer_browser_parent_entry_row(palette, widths, metrics, cx)
}
pub(super) fn transfer_browser_entry_row(
    presentation: TransferBrowserEntryRowPresentation<'_>,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    let TransferBrowserEntryRowPresentation {
        cut,
        palette,
        metrics,
        entry,
        row_state,
        row_style,
        viewport,
        panel_width,
        column_widths,
        rename_state,
        rename_input,
        local_backend,
        virtual_drag_supported,
        app_handle,
    } = presentation;
    let rename = rename_state
        .filter(|state| {
            state.old_path == entry.path && state.raw_path_token == entry.raw_path_token
        })
        .map(|state| {
            let value = state.value.trim();
            InlineRename {
                input: rename_input,
                invalid: value.is_empty() || value.contains('/') || value == "." || value == "..",
            }
        });
    let drag = if rename.is_none()
        && (local_backend
            || ((virtual_drag_supported || cfg!(target_os = "linux"))
                && matches!(
                    entry.file_type,
                    SftpFileType::File | SftpFileType::Directory
                )))
    {
        let payload = DraggedSelection::new(entry.identity_key());
        let name = entry.name.clone();
        Some(Box::new(move |element| {
            super::drag_preview::with_transfer_drag(element, payload, app_handle, name, palette)
        }) as RowDragDecorator)
    } else {
        None
    };
    entry::transfer_browser_entry_row(
        EntryPresentation {
            cut,
            palette,
            metrics,
            entry,
            row_state,
            row_style,
            viewport,
            panel_width,
            column_widths,
            rename,
            drag,
        },
        cx,
    )
}

pub(super) struct TransferBrowserEntryRowPresentation<'a> {
    pub cut: bool,
    pub palette: ThemePalette,
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub entry: SftpFileEntry,
    pub row_state: RowVisualState,
    pub row_style: RowStyle,
    pub viewport: &'a gpui::ScrollHandle,
    pub panel_width: f32,
    pub column_widths: TransferBrowserColumnWidths,
    pub rename_state: Option<TransferRenameState>,
    pub rename_input: Option<AnyElement>,
    pub local_backend: bool,
    pub virtual_drag_supported: bool,
    pub app_handle: gpui::WeakEntity<crate::features::NyaTermApp>,
}
