//! The network tools configuration windows.
//!
//! Each service owns one child window, opened from the panel row for that
//! service. The lifecycle mirrors the asset batch editor's contract: a per
//! service slot, a deferred open, and a single teardown entry point per service
//! that restores or discards its draft. Locking closes every open window and
//! remembers the set to reopen after unlocking.

use super::config::NetworkToolConfigPanel;
use crate::features::networktools::common::ids;
use crate::features::{
    NyaTermApp,
    local_form::{FormAppearance, FormPanel, FormWindow},
    view_widgets::ChildWindowSpec,
};
use gpui::{App, Context, Entity, Window};
use nyaterm_i18n::t;
use nyaterm_transport::networktools::NetworkToolKind;
use nyaterm_ui::activate_child_window;
use nyaterm_ui::notification::NyaNotificationKind;

impl FormPanel for NetworkToolConfigPanel {
    fn appearance(&self) -> &FormAppearance {
        &self.appearance
    }

    fn title(&self) -> String {
        t!(self.draft.kind().name_key()).to_string()
    }
}

impl NyaTermApp {
    pub(in crate::features) fn activate_networktools_config_window(
        &mut self,
        kind: NetworkToolKind,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(handle) = self.networktools.config_window_handle(kind) else {
            return false;
        };
        activate_child_window(
            &cx.entity(),
            handle,
            move |app: &mut NyaTermApp| app.networktools.config_window_slot(kind),
            cx,
        );
        true
    }

    /// Open the service's configuration window, or raise it when already
    /// present. Other services' windows are independent and may stay open.
    pub(in crate::features) fn open_networktools_config(
        &mut self,
        kind: NetworkToolKind,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.networktools.is_busy(kind) {
            return;
        }
        if self.activate_networktools_config_window(kind, cx) {
            return;
        }
        let Some(panel) = self.start_networktool_editor(kind, cx) else {
            return;
        };
        self.probe_networktools_config(&panel, cx);
        self.schedule_networktool_window(kind, cx);
        cx.notify();
    }

    fn schedule_networktool_window(&self, kind: NetworkToolKind, cx: &mut Context<Self>) {
        let Some(panel) = self.networktools.editor(kind) else {
            return;
        };
        let generation = panel.read(cx).window_generation;
        let weak = panel.downgrade();
        let app = cx.entity();
        cx.defer(move |cx| {
            if let Some(panel) = weak.upgrade()
                && panel.read(cx).window_generation == generation
                && app.read(cx).networktools.editor(kind) == Some(&panel)
            {
                open_networktools_config_now(app, kind, panel, cx);
            }
        });
    }

    pub(super) fn end_networktools_config_session(
        &mut self,
        kind: NetworkToolKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.networktools.editor(kind) {
            panel.update(cx, |panel, cx| {
                panel.closed = true;
                panel.controls.discard(cx);
            });
        }
        if let Some(handle) = self.networktools.end_config_session(kind) {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
        cx.notify();
    }

    /// Close every configuration window for the lock screen but keep the
    /// drafts, the input registries and the intent to reopen them.
    pub(in crate::features) fn networktools_suspend_for_lock(&mut self, cx: &mut Context<Self>) {
        for kind in NetworkToolKind::ALL {
            if let Some(panel) = self.networktools.editor(kind) {
                panel.update(cx, |panel, cx| panel.suspend_window(cx));
            }
        }
        let handles = self.networktools.suspend_config_windows();
        if handles.is_empty() {
            return;
        }
        cx.defer(move |cx| {
            for handle in handles {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        });
        cx.notify();
    }

    pub(in crate::features) fn networktools_resume_after_unlock(&mut self, cx: &mut Context<Self>) {
        let mut reopened = false;
        for kind in self.networktools.take_reopen_kinds() {
            if !self.networktools.is_config_open(kind) {
                continue;
            }
            if !self.networktools.begin_window_open(kind) {
                continue;
            }
            reopened = true;
            self.schedule_networktool_window(kind, cx);
        }
        if reopened {
            cx.notify();
        }
    }
}

fn open_networktools_config_now(
    app: Entity<NyaTermApp>,
    kind: NetworkToolKind,
    panel: Entity<NetworkToolConfigPanel>,
    cx: &mut App,
) {
    let (pending, open) = {
        let state = &app.read(cx).networktools;
        (
            state.config_window_is_pending(kind),
            state.is_config_open(kind),
        )
    };
    if !pending || !open {
        return;
    }

    let title = panel.read(cx).title();
    let spec = ChildWindowSpec::modal_editor(title, 900., 540.).min_size(760., 440.);
    let generation = panel.read(cx).window_generation;
    let result = FormWindow::open(
        &app,
        panel,
        spec,
        move |panel, cx| {
            if panel.window_generation == generation {
                panel.close(cx);
            }
        },
        cx,
    );

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.networktools.attach_config_window(kind, handle);
            cx.notify();
        }
        Err(error) => {
            app.end_networktools_config_session(kind, cx);
            let message = format!("{}: {error}", t!("networktools.common.status.saveFailed"));
            app.networktools
                .set_status_message(kind, Some(message.clone()));
            app.notify_background_operation(
                ids::status_notification(kind),
                NyaNotificationKind::Error,
                message,
                cx,
            );
            cx.notify();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{NetworkToolKind, ids, open_networktools_config_now};
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;

    #[gpui::test]
    fn lock_replaces_the_window_but_native_close_discards_the_session(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-service-lock");
        let app = app_with_visible_local_session(cx, dir.path(), "lock");
        let kind = NetworkToolKind::Ftp;
        let panel = cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            app.start_networktool_editor(kind, cx).unwrap()
        });
        cx.update(|cx| open_networktools_config_now(app.clone(), kind, panel.clone(), cx));
        let input = cx.update_entity(&panel, |panel, cx| {
            let _ = panel.content(cx);
            panel
                .controls
                .field(&ids::config_input(kind, "port"))
                .unwrap()
        });
        cx.update_entity(&input, |input, cx| input.set_content_silent("2121", cx));
        cx.update_entity(&app, |app, cx| {
            assert!(app.networktools.config_window_handle(kind).is_some());
            app.networktools_suspend_for_lock(cx);
            app.networktools_resume_after_unlock(cx);
        });
        cx.run_until_parked();
        let handle = cx.update_entity(&app, |app, cx| {
            assert_eq!(app.networktools.editor(kind), Some(&panel));
            assert!(!panel.read(cx).closed);
            assert_eq!(
                panel.read(cx).config_input_value("port", cx).as_deref(),
                Some("2121")
            );
            app.networktools.config_window_handle(kind).unwrap()
        });
        handle
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        cx.update_entity(&app, |app, cx| {
            assert!(!app.networktools.is_config_open(kind));
            assert!(input.read(cx).value(cx).is_empty());
            app.shutdown_blocking_jobs(cx).detach();
        });
        cx.run_until_parked();
    }
}
