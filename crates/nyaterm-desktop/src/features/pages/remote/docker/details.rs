use crate::features::NyaTermApp;
use gpui::{AppContext as _, Context, Entity, Window};
use nyaterm_remote_monitor_gpui::docker::{
    details::{DockerDetailsAction, DockerDetailsDialog},
    docker_labels,
};
use nyaterm_ui::NyaDialogWindowExt;

#[derive(Clone)]
struct DetailsTarget {
    container_id: String,
    session_id: Option<String>,
    generation: u64,
}

impl DetailsTarget {
    fn current(&self, app: &NyaTermApp) -> bool {
        app.remote_ops.container_generation() == self.generation
            && app.session.active_id() == self.session_id.as_deref()
            && app.remote_ops.docker_details_id() == Some(self.container_id.as_str())
    }
}

impl NyaTermApp {
    pub(in crate::features) fn open_docker_details(
        &mut self,
        container_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_docker_details(container_id.clone(), cx);
        if self.remote_ops.docker_details_id() == Some(container_id.as_str()) {
            self.show_docker_details(container_id, window, cx);
        }
    }

    fn show_docker_details(
        &mut self,
        container_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<DockerDetailsDialog> {
        let target = DetailsTarget {
            container_id,
            session_id: self.session.active_id().map(str::to_owned),
            generation: self.remote_ops.container_generation(),
        };
        let app = cx.entity();
        let mut revision = self.remote_ops.docker_revision();
        let mut palette = self.theme_palette();
        let mut locale = nyaterm_i18n::current_locale();
        let view = cx
            .new(|_| DockerDetailsDialog::new(self.remote_ops.docker_details_snapshot(), palette));
        // A session reset can invalidate a dialog even without a visible
        // Docker sidebar. Do not read the workspace from the render callback.
        let observed = target.clone();
        let changes = view.update(cx, |_, cx| {
            cx.observe(&app, move |view, app, cx| {
                let app = app.read(cx);
                if !observed.current(app) {
                    view.sync(None, palette, cx);
                    return;
                }
                let active = nyaterm_i18n::active_locale();
                if revision == app.remote_ops.docker_revision()
                    && palette == app.theme_palette()
                    && *active == locale
                {
                    return;
                }
                revision = app.remote_ops.docker_revision();
                palette = app.theme_palette();
                locale = active.to_string();
                view.sync(Some(app.remote_ops.docker_details_snapshot()), palette, cx);
            })
        });
        let selected = target.clone();
        let identity = self.host_interaction_identity(cx);
        let actions = cx.subscribe(&view, move |app, _, action: &DockerDetailsAction, cx| {
            if !selected.current(app) || app.host_interaction_identity(cx) != identity {
                return;
            }
            match action {
                DockerDetailsAction::Refresh => {
                    app.load_docker_details(selected.container_id.clone(), cx)
                }
                DockerDetailsAction::Copy { value, label } => {
                    app.copy_docker_text(value.to_string(), label, cx)
                }
            }
        });
        let content = view.clone();
        let app = app.downgrade();
        let handle = window.open_tracked_nya_dialog(cx, move |dialog, window, _| {
            let _subscriptions = (&changes, &actions);
            let app = app.clone();
            let target = target.clone();
            dialog
                .title(docker_labels().container_details.to_string())
                .width(DockerDetailsDialog::width(f32::from(
                    window.viewport_size().width,
                )))
                .overlay_closable(false)
                .content(content.clone())
                .on_close(move |_, _, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if target.current(app) {
                            app.close_docker_details(cx);
                            app.defer_remote_panel_snapshot_flush(cx);
                        }
                    });
                })
        });
        view.update(cx, |view, _| view.track(handle));
        view
    }
}

#[cfg(test)]
mod tests {
    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::test_support::{TestAppCleanup, TestConfigDir};
    use gpui::{
        AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
        Window, div,
    };
    use nyaterm_core::{AppRuntime, RuntimeMode};
    use nyaterm_remote_ops::docker::DockerContainerDetails;
    use nyaterm_ui::NyaDialogWindowExt;

    struct Host;
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn app(cx: &mut TestAppContext, dir: &TestConfigDir) -> Entity<NyaTermApp> {
        let root = dir.path();
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.to_path_buf(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
        app.update(cx, |app, cx| app.sync_component_theme(cx));
        app
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.run_until_parked();
    }

    #[test]
    fn docker_dialog_escape_restores_focus_and_invalidated_details_close() {
        let dir = TestConfigDir::new("nyaterm-docker-dialog");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app(&mut cx, &dir);
        let (_, ref mut vcx) = cx.add_window_view(move |window, cx| {
            let host = cx.new(|_| Host);
            nyaterm_ui::nya_root(host, window, cx)
        });
        draw(vcx);
        let focus = vcx.update(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            focus
        });
        for reason in ["escape", "session", "removed"] {
            let dialog = vcx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.remote_ops
                        .start_docker_details("fixture".into(), "loading".into());
                    app.remote_ops
                        .apply_docker_details("fixture".into(), DockerContainerDetails::default());
                    app.show_docker_details("fixture".into(), window, cx)
                })
            });
            draw(vcx);
            assert!(vcx.update(|window, cx| window.has_active_nya_dialog(cx)));
            let guard = vcx.update(|_, cx| {
                cx.observe(&dialog, |_, _| {
                    panic!("unrelated workspace notification refreshed Docker details")
                })
            });
            app.update(vcx, |_, cx| cx.notify());
            draw(vcx);
            drop(guard);
            if reason == "escape" {
                vcx.simulate_keystrokes("escape");
            } else {
                vcx.update(|_, cx| {
                    app.update(cx, |app, cx| {
                        if reason == "session" {
                            app.remote_ops.reset_for_session_switch();
                        } else {
                            app.remote_ops.apply_docker_overview(Default::default());
                        }
                        cx.notify();
                    })
                });
            }
            draw(vcx);
            assert!(
                !vcx.update(|window, cx| window.has_active_nya_dialog(cx)),
                "{reason}"
            );
            assert!(
                vcx.update(|window, _| focus.is_focused(window)),
                "focus after {reason}"
            );
            assert!(vcx.update(|_, cx| { app.read(cx).remote_ops.docker_details_id().is_none() }));
        }
    }
}
