//! Derive the process-wide wheel setting from its committed owner or active draft.

use gpui::{App, Context, PageScrollSettings};
use nyaterm_core::models::settings::{
    DEFAULT_PAGE_SCROLL_OVERLAP_LINES, normalize_page_scroll_overlap_lines,
};

use crate::app_shell::DesktopController;

impl DesktopController {
    fn effective_page_scroll_overlap_lines(&self, cx: &App) -> u32 {
        let preview = self
            .settings_owner
            .and_then(|id| self.windows.get(&id))
            .and_then(|entry| entry.shell.upgrade())
            .and_then(|shell| shell.read(cx).app.clone())
            .and_then(|app| app.read(cx).page_scroll_overlap_preview());
        normalize_page_scroll_overlap_lines(preview.unwrap_or_else(|| {
            self.process_state
                .as_ref()
                .map_or(DEFAULT_PAGE_SCROLL_OVERLAP_LINES, |state| {
                    state
                        .read(cx)
                        .snapshot()
                        .settings
                        .interaction_page_scroll_overlap_lines
                })
        }))
    }

    pub(crate) fn request_page_scroll_refresh(&self, cx: &mut Context<Self>) {
        let controller = cx.weak_entity();
        cx.defer(move |cx| {
            if let Some(controller) = controller.upgrade() {
                let page_scroll_overlap_lines =
                    controller.read(cx).effective_page_scroll_overlap_lines(cx);
                cx.set_global(PageScrollSettings {
                    page_scroll_overlap_lines,
                });
            }
        });
    }
}
