use nyaterm_core::WindtermImportReport;
use nyaterm_core::session_import::mobaxterm::MobaXtermImportReport;
use nyaterm_ui::{ChildWindowSlot, NyaWindowHandle};

use super::ConnectionFeatureState;
use super::import_wizard::ImportWizard;

/// Source-specific diagnostics carried alongside a prepared import.
pub(in crate::features) enum ConnectionImportSourceReport {
    Windterm(WindtermImportReport),
    Mobaxterm(MobaXtermImportReport),
}

pub(in crate::features) use nyaterm_core::connection_list::ConnectionImportReportView;

#[derive(Default)]
pub(super) struct ConnectionImportState {
    /// The single-window wizard. It carries the source draft from the first
    /// click, so closing the dialog discards everything with it.
    wizard: Option<ImportWizard>,
    import_report: Option<ConnectionImportReportView>,
    /// The wizard runs in its own resizable window, like the connection editor.
    window: ChildWindowSlot,
}

impl ConnectionImportState {
    /// The import entry is busy whenever the wizard exists, from source choice
    /// to the finished result tables.
    pub fn path_prompt_active(&self) -> bool {
        self.wizard.is_some()
    }

    /// Open the wizard on step 1. Succeeds only when no wizard is open.
    pub fn begin_wizard(&mut self) -> bool {
        if self.wizard.is_some() {
            return false;
        }
        self.wizard = Some(ImportWizard::draft());
        self.import_report = None;
        true
    }

    pub fn finish_path_prompt(&mut self) {
        self.wizard = None;
    }

    pub(super) fn wizard(&self) -> Option<&ImportWizard> {
        self.wizard.as_ref()
    }

    pub(super) fn wizard_mut(&mut self) -> Option<&mut ImportWizard> {
        self.wizard.as_mut()
    }

    pub(super) fn window_handle(&self) -> Option<NyaWindowHandle> {
        self.window.handle()
    }

    pub(super) fn window_is_open(&self) -> bool {
        self.window.is_open()
    }

    pub(super) fn begin_window_open(&mut self) -> bool {
        self.window.begin_open()
    }

    pub(super) fn finish_window_open(&mut self, handle: NyaWindowHandle) {
        self.window.finish_open(handle);
    }

    pub(super) fn fail_window_open(&mut self) {
        self.window.fail_open();
    }

    pub(super) fn clear_window(&mut self) {
        self.window.clear();
    }

    pub(super) fn window_slot(&mut self) -> &mut ChildWindowSlot {
        &mut self.window
    }

    fn set_import_report(&mut self, report: ConnectionImportReportView) {
        self.import_report = Some(report);
    }
}

impl ConnectionFeatureState {
    pub(in crate::features) fn begin_import_wizard(&mut self) -> bool {
        self.import.begin_wizard()
    }

    pub(in crate::features) fn finish_import_path_prompt(&mut self) {
        self.import.finish_path_prompt();
    }

    pub(in crate::features) fn import_path_prompt_active(&self) -> bool {
        self.import.path_prompt_active()
    }

    pub(in crate::features) fn import_wizard(&self) -> Option<&ImportWizard> {
        self.import.wizard()
    }

    pub(in crate::features) fn import_wizard_mut(&mut self) -> Option<&mut ImportWizard> {
        self.import.wizard_mut()
    }

    pub(in crate::features) fn import_wizard_window_handle(&self) -> Option<NyaWindowHandle> {
        self.import.window_handle()
    }

    pub(in crate::features) fn import_wizard_window_is_open(&self) -> bool {
        self.import.window_is_open()
    }

    pub(in crate::features) fn begin_import_wizard_window_open(&mut self) -> bool {
        self.import.begin_window_open()
    }

    pub(in crate::features) fn finish_import_wizard_window_open(
        &mut self,
        handle: NyaWindowHandle,
    ) {
        self.import.finish_window_open(handle);
    }

    pub(in crate::features) fn fail_import_wizard_window_open(&mut self) {
        self.import.fail_window_open();
    }

    pub(in crate::features) fn clear_import_wizard_window(&mut self) {
        self.import.clear_window();
    }

    pub(in crate::features) fn import_wizard_window_slot(
        &mut self,
    ) -> Option<&mut ChildWindowSlot> {
        Some(self.import.window_slot())
    }

    pub(in crate::features) fn set_import_report(&mut self, report: ConnectionImportReportView) {
        self.import.set_import_report(report);
    }

    pub(in crate::features) fn import_report(&self) -> Option<&ConnectionImportReportView> {
        self.import.import_report.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::ConnectionImportState;

    #[test]
    fn opening_the_wizard_blocks_a_second_import_until_it_is_discarded() {
        let mut state = ConnectionImportState::default();
        assert!(!state.path_prompt_active());
        assert!(state.begin_wizard());
        assert!(state.path_prompt_active());
        assert!(!state.begin_wizard(), "已经打开的向导不得被第二个入口覆盖");
        state.finish_path_prompt();
        assert!(!state.path_prompt_active());
        assert!(state.begin_wizard(), "关闭后必须允许再次打开导入入口");
    }

    #[test]
    fn discarding_the_wizard_drops_the_draft_entirely() {
        let mut state = ConnectionImportState::default();
        state.begin_wizard();
        assert!(state.wizard_mut().is_some());
        state.finish_path_prompt();
        assert!(state.wizard().is_none());
    }
}
