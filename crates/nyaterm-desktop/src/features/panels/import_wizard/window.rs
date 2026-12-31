//! The import wizard's own native window.
//!
//! The wizard needs either table height for a thousand rows, so it runs in the
//! same kind of child window as the connection editor instead of a fixed-size
//! dialog: the user can resize or maximise it, and the tables keep their
//! virtualised height because the body is a `flex_1` region of a real window.

use super::ImportWizardPanel;
use crate::features::{
    NyaTermApp,
    local_form::{FormAppearance, FormPanel, FormWindow},
    view_widgets::ChildWindowSpec,
};
use gpui::{App, Entity};
use nyaterm_i18n::t;

impl FormPanel for ImportWizardPanel {
    fn appearance(&self) -> &FormAppearance {
        &self.appearance
    }

    fn title(&self) -> String {
        t!("savedConnections.importWizardTitle").to_string()
    }
}

/// Open the wizard window for a wizard that has already claimed the slot.
pub(super) fn open_import_wizard_window_now(
    app: Entity<NyaTermApp>,
    panel: Entity<ImportWizardPanel>,
    cx: &mut App,
) {
    if app.read(cx).connection_state.import_wizard() != Some(&panel) {
        return;
    }
    let title = panel.read(cx).title();
    let spec = ChildWindowSpec::modal_editor(title, 1120., 760.).min_size(720., 480.);
    let result = FormWindow::open(&app, panel, spec, ImportWizardPanel::close, cx);

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.connection_state
                .finish_import_wizard_window_open(handle);
            cx.notify();
        }
        Err(error) => {
            app.connection_state.release_import_wizard();
            app.shell.set_status(format!(
                "{}: {error}",
                t!("savedConnections.importCancelled")
            ));
            cx.notify();
        }
    });
}
