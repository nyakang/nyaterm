use gpui::{Entity, Subscription};
use nyaterm_core::WindtermImportReport;
use nyaterm_core::session_import::mobaxterm::MobaXtermImportReport;
use nyaterm_ui::{ChildWindowSlot, NyaWindowHandle};

use super::ConnectionFeatureState;
use crate::features::panels::import_wizard::ImportWizardPanel;

/// Source-specific diagnostics carried alongside a prepared import.
pub(in crate::features) enum ConnectionImportSourceReport {
    Windterm(WindtermImportReport),
    Mobaxterm(MobaXtermImportReport),
}

pub(in crate::features) use nyaterm_core::connection_list::ConnectionImportReportView;

#[derive(Default)]
pub(super) struct ConnectionImportState {
    // A submitted import outlives its window until the store has replied.
    active: Option<ActiveImport>,
    import_report: Option<ConnectionImportReportView>,
    window: ChildWindowSlot,
}

struct ActiveImport {
    panel: Entity<ImportWizardPanel>,
    _events: Subscription,
}

impl ConnectionFeatureState {
    pub(in crate::features) fn begin_import_wizard(
        &mut self,
        panel: Entity<ImportWizardPanel>,
        events: Subscription,
    ) -> bool {
        if self.import.active.is_some() || !self.import.window.begin_open() {
            return false;
        }
        self.import.active = Some(ActiveImport {
            panel,
            _events: events,
        });
        self.import.import_report = None;
        true
    }

    pub(in crate::features) fn release_import_wizard(&mut self) {
        self.import.window.clear();
        self.import.active = None;
    }

    pub(in crate::features) fn import_wizard(&self) -> Option<&Entity<ImportWizardPanel>> {
        self.import.active.as_ref().map(|active| &active.panel)
    }

    pub(in crate::features) fn import_wizard_window_handle(&self) -> Option<NyaWindowHandle> {
        self.import.window.handle()
    }

    pub(in crate::features) fn finish_import_wizard_window_open(
        &mut self,
        handle: NyaWindowHandle,
    ) {
        self.import.window.finish_open(handle);
    }

    pub(in crate::features) fn clear_import_wizard_window(&mut self) {
        self.import.window.clear();
    }

    pub(in crate::features) fn import_wizard_window_slot(
        &mut self,
    ) -> Option<&mut ChildWindowSlot> {
        Some(&mut self.import.window)
    }

    pub(in crate::features) fn set_import_report(&mut self, report: ConnectionImportReportView) {
        self.import.import_report = Some(report);
    }

    pub(in crate::features) fn import_report(&self) -> Option<&ConnectionImportReportView> {
        self.import.import_report.as_ref()
    }
}
