//! One configuration session survives native window suspension during lock.
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, IntoElement,
    PathPromptOptions, Render, SharedString, Window, div, prelude::*, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_transport::networktools::NetworkToolKind;
use nyaterm_ui::{NyaInputShell, NyaSelect, NyaSelectOption};
use zeroize::Zeroizing;

use super::{
    common::{
        form::{BindOption, bind_options},
        ids,
    },
    state::NetworkToolDraft,
};
use crate::features::{
    NyaTermApp,
    local_form::{FormAppearance, LocalForm},
    text_inputs::TextInputSetup,
};

#[derive(PartialEq)]
pub(super) struct ServiceStatus {
    pub(super) running: bool,
    pub(super) busy: bool,
    pub(super) message: Option<String>,
    pub(super) fingerprint: Option<String>,
}

impl ServiceStatus {
    fn read(app: &NyaTermApp, kind: NetworkToolKind) -> Self {
        let tools = &app.networktools;
        Self {
            running: tools.is_running(kind),
            busy: tools.is_busy(kind),
            message: tools.status_message(kind).map(str::to_owned),
            fingerprint: tools.host_key_fingerprint(kind).map(str::to_owned),
        }
    }
}

enum NetworkToolConfigEvent {
    Browse(u64),
    Save(Box<NetworkToolDraft>, Option<Zeroizing<String>>),
    Close,
}

pub(super) struct NetworkToolConfigPanel {
    pub(super) draft: NetworkToolDraft,
    pub(super) controls: LocalForm,
    pub(super) appearance: FormAppearance,
    pub(super) status: ServiceStatus,
    pub(super) validation_message: Option<String>,
    pub(super) closed: bool,
    bind_options: Vec<BindOption>,
    probe: Option<(String, bool)>,
    directory_generation: u64,
    pub(super) window_generation: u64,
}

impl EventEmitter<crate::features::local_form::AppearanceChanged> for NetworkToolConfigPanel {}
impl EventEmitter<NetworkToolConfigEvent> for NetworkToolConfigPanel {}

impl NetworkToolConfigPanel {
    fn directory_field(&self) -> String {
        ids::config_input(
            self.draft.kind(),
            if self.draft.kind() == NetworkToolKind::Telnet {
                "working-dir"
            } else {
                "root"
            },
        )
    }

    pub(super) fn message(&self) -> Option<String> {
        self.validation_message
            .clone()
            .or_else(|| self.status.message.clone())
    }

    pub(super) fn suspend_window(&mut self, cx: &mut App) {
        // A picker opened by the previous window must not overwrite the
        // preserved draft after the workspace is unlocked.
        self.window_generation += 1;
        self.directory_generation += 1;
        self.controls.hide_secrets(cx);
    }

    pub(super) fn reset_draft(&mut self, draft: NetworkToolDraft) {
        self.directory_generation += 1;
        self.probe = None;
        self.validation_message = None;
        self.draft = draft;
    }

    pub(super) fn root_dir_probe(&self, path: &str) -> Option<bool> {
        self.probe
            .as_ref()
            .filter(|(probed, _)| probed == path)
            .map(|(_, ok)| *ok)
    }

    pub(super) fn config_input_value(&self, field: &str, cx: &App) -> Option<String> {
        self.controls
            .field(&ids::config_input(self.draft.kind(), field))
            .map(|input| input.read(cx).value(cx))
    }

    pub(super) fn reset_text_input(&self, id: &str, value: &str, cx: &mut App) {
        if let Some(field) = self.controls.field(id) {
            field.update(cx, |state, cx| state.set_content_silent(value, cx));
        }
    }

    pub(super) fn text_input_box(
        &mut self,
        id: String,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) -> NyaInputShell {
        let directory = id == self.directory_field();
        let input = self.controls.input(
            id.clone().into(),
            seed,
            setup,
            move |panel, _, cx| {
                if directory {
                    panel.directory_generation += 1;
                }
                cx.notify();
            },
            cx,
        );
        input.update(cx, |state, cx| state.set_disabled(self.status.busy, cx));
        NyaInputShell::new(id, &input).metrics(self.appearance.metrics)
    }

    pub(super) fn text_input_field(
        &mut self,
        id: String,
        caption: impl Into<SharedString>,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let caption = caption.into();
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .when(!caption.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(rgb(self.appearance.palette.text_muted))
                        .child(caption),
                )
            })
            .child(self.text_input_box(id, seed, setup, cx))
            .into_any_element()
    }

    pub(super) fn local_form_select(
        &mut self,
        id: String,
        options: Vec<NyaSelectOption>,
        selected: String,
        changed: impl Fn(&mut Self, &str, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = self.controls.select(
            id.clone().into(),
            options,
            Some(selected),
            self.status.busy,
            move |panel, value, cx| {
                if !panel.closed && !panel.status.busy {
                    changed(panel, value, cx);
                }
            },
            cx,
        );
        div()
            .id(id)
            .w_full()
            .h(px(self.appearance.metrics.form_control_height()))
            .child(NyaSelect::new(&field))
            .into_any_element()
    }

    pub(super) fn bind_address_select(
        &mut self,
        selected: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let options = self
            .bind_options
            .iter()
            .map(|option| {
                NyaSelectOption::new(option.value.clone(), option.value.clone())
                    .subtitle(option.subtitle.clone())
            })
            .collect();
        self.local_form_select(
            ids::config_input(self.draft.kind(), "bind"),
            options,
            selected,
            |panel, value, cx| {
                panel.draft.set_bind_address(value.to_owned());
                cx.notify();
            },
            cx,
        )
    }

    pub(super) fn browse(&mut self, cx: &mut Context<Self>) {
        self.directory_generation += 1;
        cx.emit(NetworkToolConfigEvent::Browse(self.directory_generation));
    }

    fn apply_directory(&mut self, generation: u64, path: String, cx: &mut Context<Self>) {
        if generation != self.directory_generation || self.closed || self.status.busy {
            return;
        }
        self.directory_generation += 1;
        self.probe = None;
        self.draft.set_root_dir(path.clone());
        self.reset_text_input(&self.directory_field(), &path, cx);
        cx.notify();
    }

    pub(super) fn submit(
        &mut self,
        draft: NetworkToolDraft,
        password: Option<Zeroizing<String>>,
        cx: &mut Context<Self>,
    ) {
        self.directory_generation += 1;
        self.validation_message = None;
        cx.emit(NetworkToolConfigEvent::Save(Box::new(draft), password));
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        if !self.closed {
            self.closed = true;
            cx.emit(NetworkToolConfigEvent::Close);
        }
    }

    pub(super) fn content(&mut self, cx: &mut Context<Self>) -> AnyElement {
        match self.draft.kind() {
            NetworkToolKind::Tftp => self.tftp_config_window_view(cx),
            NetworkToolKind::Ftp => self.ftp_config_window_view(cx),
            NetworkToolKind::Http => self.http_config_window_view(cx),
            NetworkToolKind::Ssh => self.ssh_config_window_view(cx),
            NetworkToolKind::Telnet => self.telnet_config_window_view(cx),
            NetworkToolKind::Ntp => self.ntp_config_window_view(cx),
        }
    }
}

impl Render for NetworkToolConfigPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.content(cx)
    }
}

impl NyaTermApp {
    pub(super) fn start_networktool_editor(
        &mut self,
        kind: NetworkToolKind,
        cx: &mut Context<Self>,
    ) -> Option<Entity<NetworkToolConfigPanel>> {
        if self.networktools.is_busy(kind)
            || self.networktools.is_config_open(kind)
            || !self.networktools.begin_window_open(kind)
        {
            return None;
        }
        let draft = self.networktools.initial_draft(kind);
        let appearance = FormAppearance::from_app(self);
        let status = ServiceStatus::read(self, kind);
        let panel = cx.new(|_| NetworkToolConfigPanel {
            bind_options: bind_options(&[], draft.bind_address()),
            draft,
            appearance,
            status,
            controls: LocalForm::default(),
            validation_message: None,
            closed: false,
            probe: None,
            directory_generation: 0,
            window_generation: 0,
        });
        let events = cx.subscribe(&panel, Self::on_networktool_config);
        self.networktools.attach_editor(kind, panel.clone(), events);
        Some(panel)
    }

    pub(super) fn probe_networktools_config(
        &self,
        panel: &Entity<NetworkToolConfigPanel>,
        cx: &mut Context<Self>,
    ) {
        let root = panel.read(cx).draft.root_dir().to_owned();
        let generation = panel.read(cx).directory_generation;
        let weak = panel.downgrade();
        let probe = cx.background_executor().spawn(async move {
            let usable = !root.is_empty() && std::fs::read_dir(&root).is_ok();
            (
                root,
                usable,
                nyaterm_remote_ops::local_network::local_interface_addresses(),
            )
        });
        cx.spawn(async move |_, cx| {
            let (root, usable, interfaces) = probe.await;
            let _ = weak.update(cx, |panel, cx| {
                if panel.closed {
                    return;
                }
                panel.bind_options = bind_options(&interfaces, panel.draft.bind_address());
                if generation == panel.directory_generation && !root.is_empty() {
                    panel.probe = Some((root, usable));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_networktool_config(
        &mut self,
        panel: Entity<NetworkToolConfigPanel>,
        event: &NetworkToolConfigEvent,
        cx: &mut Context<Self>,
    ) {
        let kind = panel.read(cx).draft.kind();
        if self.networktools.editor(kind) != Some(&panel) {
            return;
        }
        match event {
            NetworkToolConfigEvent::Close => self.end_networktools_config_session(kind, cx),
            _ if panel.read(cx).closed || self.networktools.is_busy(kind) => {}
            NetworkToolConfigEvent::Browse(generation) => {
                let generation = *generation;
                let receiver = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(t!("networktools.common.field.rootDir").to_string().into()),
                });
                let weak = panel.downgrade();
                cx.spawn(async move |_, cx| {
                    if let Ok(Ok(Some(paths))) = receiver.await
                        && let Some(path) = paths.first()
                    {
                        let _ = weak.update(cx, |panel, cx| {
                            panel.apply_directory(generation, path.display().to_string(), cx)
                        });
                    }
                })
                .detach();
            }
            NetworkToolConfigEvent::Save(draft, password) => {
                if kind != draft.kind() || !self.networktools.begin_operation(kind) {
                    return;
                }
                self.ensure_networktools_pump(cx);
                let revision = self.networktools.config_revision(kind);
                let running = self.networktools.is_running(kind);
                self.sync_networktool_status(cx);
                cx.notify();
                let mut draft = (**draft).clone();
                if kind == NetworkToolKind::Ntp {
                    self.persist_networktools_config(draft, revision, running, cx);
                    return;
                }
                let password = password.clone();
                let probe = cx.background_executor().spawn(async move {
                    let usable = (matches!(kind, NetworkToolKind::Ssh | NetworkToolKind::Telnet)
                        && draft.root_dir().is_empty())
                        || std::fs::read_dir(draft.root_dir()).is_ok();
                    if usable {
                        match &mut draft {
                            NetworkToolDraft::Ftp(s) => {
                                update_password(s.username.is_empty(), password.as_deref(), |p| {
                                    s.set_password(p)
                                })
                            }
                            NetworkToolDraft::Ssh(s) => {
                                update_password(s.username.is_empty(), password.as_deref(), |p| {
                                    s.set_password(p)
                                })
                            }
                            NetworkToolDraft::Telnet(s) => {
                                update_password(s.username.is_empty(), password.as_deref(), |p| {
                                    s.set_password(p)
                                })
                            }
                            _ => {}
                        }
                    }
                    (draft, usable)
                });
                cx.spawn(async move |this, cx| {
                    let (draft, usable) = probe.await;
                    let _ = this.update(cx, |app, cx| {
                        if !app.networktools.config_matches(kind, revision) || !usable {
                            app.networktools.finish_operation(kind);
                            if app.networktools.config_matches(kind, revision)
                                && let Some(panel) = app.networktools.editor(kind)
                            {
                                panel.update(cx, |panel, cx| {
                                    panel.probe = Some((draft.root_dir().to_owned(), false));
                                    cx.notify();
                                });
                            }
                            app.sync_networktool_status(cx);
                            cx.notify();
                            return;
                        }
                        app.persist_networktools_config(draft, revision, running, cx);
                    });
                })
                .detach();
            }
        }
    }

    pub(super) fn sync_networktool_status(&self, cx: &mut App) {
        for kind in NetworkToolKind::ALL {
            if let Some(panel) = self.networktools.editor(kind) {
                let status = ServiceStatus::read(self, kind);
                if panel.read(cx).status != status {
                    panel.update(cx, |panel, cx| {
                        panel.status = status;
                        cx.notify();
                    });
                }
            }
        }
    }

    pub(in crate::features) fn sync_networktool_appearance(&self, cx: &mut App) {
        for updates in [
            &self.networktools.ping.updates,
            &self.networktools.host_scan.updates,
            &self.networktools.port_scan.updates,
        ] {
            updates.send(super::state::DiagnosticChange::Appearance, cx);
        }
        for kind in NetworkToolKind::ALL {
            if let Some(panel) = self.networktools.editor(kind) {
                let appearance = FormAppearance::from_app(self);
                if panel.read(cx).appearance != appearance {
                    panel.update(cx, |panel, cx| {
                        panel.appearance = appearance;
                        cx.emit(crate::features::local_form::AppearanceChanged);
                        cx.notify();
                    });
                }
            }
        }
    }

    pub(in crate::features) fn mask_networktool_inputs(&self, cx: &mut App) {
        for kind in NetworkToolKind::ALL {
            if let Some(panel) = self.networktools.editor(kind) {
                panel.update(cx, |panel, cx| panel.controls.hide_secrets(cx));
            }
        }
    }
}

fn update_password(empty: bool, password: Option<&String>, set: impl FnOnce(&str)) {
    if empty {
        set("");
    } else if let Some(value) = password.filter(|p| !p.trim().is_empty()) {
        set(value);
    }
}

#[cfg(test)]
mod tests {
    use super::ids;
    use crate::features::test_support::app_with_visible_local_session;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_transport::networktools::NetworkToolKind;
    use nyaterm_ui::NyaInputEvent;

    #[gpui::test]
    fn local_edits_and_service_status_do_not_invalidate_other_windows(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-config-isolation");
        let app = app_with_visible_local_session(cx, dir.path(), "config");
        let kind = NetworkToolKind::Ftp;
        let (panel, other) = cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            (
                app.start_networktool_editor(kind, cx).unwrap(),
                app.start_networktool_editor(NetworkToolKind::Http, cx)
                    .unwrap(),
            )
        });
        let field = cx.update_entity(&panel, |panel, cx| {
            let _ = panel.content(cx);
            panel
                .controls
                .field(&ids::config_input(kind, "root"))
                .unwrap()
        });
        let _other =
            cx.update(|cx| cx.observe(&other, |_, _| panic!("unrelated service notified")));
        let observation =
            cx.update(|cx| cx.observe(&app, |_, _| panic!("local edit notified workspace")));
        cx.update_entity(&field, |field, cx| {
            field.set_content_silent("current", cx);
            cx.emit(NyaInputEvent::Changed("current".into()));
        });
        cx.update_entity(&panel, |panel, cx| {
            panel.apply_directory(0, "stale".into(), cx);
            assert_eq!(
                panel.config_input_value("root", cx).as_deref(),
                Some("current")
            );
        });
        drop(observation);
        cx.update_entity(&app, |app, cx| {
            app.networktools
                .set_status_message(kind, Some("updated".into()));
            app.sync_networktool_status(cx);
            assert_eq!(panel.read(cx).message().as_deref(), Some("updated"));
            app.end_networktools_config_session(kind, cx);
            let replacement = app.start_networktool_editor(kind, cx).unwrap();
            assert_ne!(replacement, panel);
            assert!(panel.read(cx).closed);
            assert!(field.read(cx).value(cx).is_empty());
            app.shutdown_blocking_jobs(cx).detach();
        });
        cx.run_until_parked();
    }
}
