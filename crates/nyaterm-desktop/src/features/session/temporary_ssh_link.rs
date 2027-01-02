//! Temporary connection lifetime, discovery and dispatch to the normal start paths.
mod panel;

use gpui::{App, AppContext as _, Context, Entity, EntityId, Subscription, Window};
use nyaterm_android::adb::client::DeviceStatus;
use nyaterm_core::AiExecutionProfile;
use nyaterm_core::models::android::{AndroidViewKind, default_android_directory};
use nyaterm_core::temporary_connection::{
    TemporaryLinkProtocol as Protocol, TemporarySshLinkConfig, TemporaryTelnetLinkConfig,
    draft::Target,
};
use nyaterm_i18n::t;
use nyaterm_transport::{
    SerialSessionConfig, SshSessionConfig, SshSessionProfile, TelnetSessionConfig,
};
use nyaterm_ui::{NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaSelectOption};
use std::sync::Arc;

use super::NativeHostKeyVerifier;
use super::session_runtime::SessionStartFocusTarget;
use crate::features::{
    NyaTermApp, android::labels::device_status_label, local_form::FormAppearance,
    session::SavedConnectionStartOptions,
};
use crate::models::SessionLaunchConfig;
use crate::models::session::{AndroidSessionAccess, AndroidSessionConfig};
use panel::{ProtocolChanged, TemporaryLinkPanel};

pub(super) struct Mount {
    panel: Entity<TemporaryLinkPanel>,
    _events: Subscription,
}

impl NyaTermApp {
    fn mount_temporary_link(&mut self, cx: &mut Context<Self>) -> Entity<TemporaryLinkPanel> {
        let panel = cx.new(|_| TemporaryLinkPanel {
            appearance: FormAppearance::from_app(self),
            draft: Default::default(),
            devices: Arc::default(),
            device_status: None,
            controls: Default::default(),
            error: None,
        });
        let events = cx.subscribe(&panel, |app, panel, &ProtocolChanged(protocol), cx| {
            if !app.owns_temporary_link(panel.entity_id())
                || panel.read(cx).draft.protocol != protocol
            {
                return;
            }
            if protocol == Protocol::Adb {
                app.prepare_adb_tracker(cx);
            } else {
                app.sync_android_discovery(cx);
                if protocol == Protocol::Serial {
                    app.request_connection_serial_ports_refresh(cx);
                }
            }
            app.sync_temporary_link(cx);
        });
        self.session.dialogs.temporary_link = Some(Mount {
            panel: panel.clone(),
            _events: events,
        });
        panel
    }

    fn owns_temporary_link(&self, origin: EntityId) -> bool {
        self.session
            .dialogs
            .temporary_link
            .as_ref()
            .is_some_and(|m| m.panel.entity_id() == origin)
    }

    pub(in crate::features) fn open_temporary_ssh_link_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.dialogs.temporary_link.is_some() || self.security.screen_locked() {
            return;
        }
        let panel = self.mount_temporary_link(cx);
        self.shell.set_status("temporary link opened".to_string());
        let owner = cx.weak_entity();
        let origin = panel.entity_id();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let submit = owner.clone();
            let cancel = owner.clone();
            NyaConfirmDialog::new(
                dialog
                    .title(t!("temporarySsh.title").to_string())
                    .width(480.),
                NyaDialogFooter::new(
                    t!("common.cancel").to_string(),
                    t!("temporarySsh.connect").to_string(),
                ),
            )
            .content(panel.clone())
            .on_confirm(move |_, window, cx| {
                submit
                    .update(cx, |app, cx| {
                        !app.owns_temporary_link(origin)
                            || app.submit_temporary_ssh_link_dialog(window, cx)
                    })
                    .unwrap_or(true)
            })
            .on_cancel(move |_, _, cx| {
                let _ = cancel.update(cx, |app, cx| {
                    if app.owns_temporary_link(origin) {
                        app.dismiss_temporary_link(cx);
                        app.sync_android_discovery(cx);
                        app.shell.set_status("temporary link cancelled".to_string());
                        cx.notify();
                    }
                });
                true
            })
            .into_dialog()
        });
        cx.notify();
    }

    fn dismiss_temporary_link(&mut self, cx: &mut App) {
        if let Some(mount) = self.session.dialogs.temporary_link.take() {
            mount.panel.update(cx, |panel, cx| {
                panel.controls.discard(cx);
                panel.draft = Default::default();
            });
        }
    }

    pub(in crate::features) fn temporary_adb_open(&self, cx: &App) -> bool {
        self.session
            .dialogs
            .temporary_link
            .as_ref()
            .is_some_and(|m| m.panel.read(cx).draft.protocol == Protocol::Adb)
    }

    pub(in crate::features) fn sync_temporary_adb(&self, cx: &mut App) {
        if self.temporary_adb_open(cx) {
            self.sync_temporary_link(cx);
        }
    }

    pub(in crate::features) fn sync_serial_dialogs(&self, cx: &mut App) {
        self.sync_serial_connect_prompt(cx);
        if self
            .session
            .dialogs
            .temporary_link
            .as_ref()
            .is_some_and(|m| m.panel.read(cx).draft.protocol == Protocol::Serial)
        {
            self.sync_temporary_link(cx);
        }
    }

    pub(in crate::features) fn sync_temporary_link(&self, cx: &mut App) {
        let Some(mount) = &self.session.dialogs.temporary_link else {
            return;
        };
        mount.panel.update(cx, |panel, cx| {
            panel.appearance = FormAppearance::from_app(self);
            match panel.draft.protocol {
                Protocol::Serial => {
                    let busy = self.serial_ports_in_use();
                    panel.devices = self
                        .connection_state
                        .serial_ports()
                        .iter()
                        .map(|port| {
                            let label = match port.detail() {
                                Some(detail) => format!("{} · {detail}", port.port_name),
                                None => port.port_name.clone(),
                            };
                            NyaSelectOption::new(port.port_name.clone(), label)
                                .disabled(busy.contains(port.port_name.trim()))
                        })
                        .collect();
                }
                Protocol::Adb => {
                    let snapshot = self.android.device_snapshot();
                    panel.device_status = Some(snapshot.error.unwrap_or_else(|| {
                        if self.android.devices_are_starting() {
                            t!("android.discoveringDevices").into_owned()
                        } else {
                            t!("android.authorizationHint").into_owned()
                        }
                    }));
                    panel.devices = snapshot
                        .devices
                        .into_iter()
                        .map(|device| {
                            let status = device_status_label(device.status);
                            let label = match device.model {
                                Some(model) => format!("{model} · {} · {status}", device.serial),
                                None => format!("{} · {status}", device.serial),
                            };
                            NyaSelectOption::new(device.serial, label)
                                .disabled(device.status != DeviceStatus::Online)
                        })
                        .collect();
                }
                _ => {}
            }
            cx.notify();
        });
    }

    pub(in crate::features) fn submit_temporary_ssh_link_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mount) = &self.session.dialogs.temporary_link else {
            return true;
        };
        if self.security.screen_locked() {
            return false;
        }
        let target = match mount.panel.update(cx, TemporaryLinkPanel::validate) {
            Ok(target) => target,
            Err(protocol) => {
                let message = match protocol {
                    Protocol::Ssh => "temporary SSH link is invalid",
                    Protocol::Telnet => "temporary Telnet link is invalid",
                    Protocol::Serial => "temporary serial link is invalid",
                    _ => return false,
                };
                self.shell.set_status(message.to_string());
                cx.notify();
                return false;
            }
        };
        self.dismiss_temporary_link(cx);
        match target {
            Target::Ssh(parsed) => {
                self.start_external_ssh_link(parsed, None, Default::default(), cx)
            }
            Target::Mosh(parsed) => self.start_external_mosh_link(parsed, cx),
            Target::Et(parsed) => self.start_external_et_link(parsed, cx),
            Target::Telnet(parsed) => self.start_external_telnet_link(parsed, cx),
            Target::Serial(parsed) => {
                let config = SerialSessionConfig {
                    name: parsed.name.clone(),
                    port_name: parsed.port_name,
                    baud_rate: parsed.baud_rate,
                    ..Default::default()
                };
                self.begin_background_session_start(
                    parsed.name,
                    SessionLaunchConfig::Serial(config),
                    None,
                    AiExecutionProfile::SendOnly,
                    SavedConnectionStartOptions::default(),
                    cx,
                );
            }
            Target::Adb(device) => {
                let config = AndroidSessionConfig {
                    name: format!("ADB · {}", device.serial()),
                    temporary: true,
                    device_key: nyaterm_core::uuid(),
                    device,
                    directory: default_android_directory(),
                    screen: Default::default(),
                    access: AndroidSessionAccess::UnboundAdb,
                    cols: 80,
                    rows: 24,
                };
                self.start_adb_target(config, Default::default(), AndroidViewKind::Shell, cx);
            }
        }
        if self.session.start_has_active_pending() {
            self.focus_user_started_session_surface(SessionStartFocusTarget::Terminal, window, cx);
        }
        true
    }

    #[cfg(test)]
    pub(in crate::features) fn prepare_temporary_adb_test(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let panel = self.mount_temporary_link(cx);
        panel.update(cx, |panel, cx| {
            panel.switch(Protocol::Adb, cx);
            panel.edit_link(text, cx);
        });
    }
    pub(in crate::features) fn start_external_ssh_link(
        &mut self,
        parsed: TemporarySshLinkConfig,
        password: Option<nyaterm_core::secret::SecretString>,
        runtime_mode: nyaterm_core::models::ssh_runtime::SshRuntimeMode,
        cx: &mut Context<Self>,
    ) {
        let name = parsed.name.clone();
        let mut config = self.temporary_ssh_session_config(parsed);
        config.password = password;
        config.runtime_mode = runtime_mode;
        self.begin_background_ssh_start(
            name,
            config,
            None,
            AiExecutionProfile::Auto,
            SavedConnectionStartOptions::default(),
            cx,
        );
    }

    pub(in crate::features) fn start_external_telnet_link(
        &mut self,
        parsed: TemporaryTelnetLinkConfig,
        cx: &mut Context<Self>,
    ) {
        let name = parsed.name.clone();
        let config = self.temporary_telnet_session_config(parsed);
        self.begin_background_session_start(
            name,
            SessionLaunchConfig::Telnet(config),
            None,
            AiExecutionProfile::SendOnly,
            SavedConnectionStartOptions::default(),
            cx,
        );
    }

    pub(in crate::features) fn start_external_et_link(
        &mut self,
        parsed: TemporarySshLinkConfig,
        cx: &mut Context<Self>,
    ) {
        let name = parsed.name.clone();
        let mut ssh = self.temporary_ssh_session_config(parsed);
        ssh.encoding = "UTF-8".into();
        ssh.terminal_shell_integration = false;
        ssh.deferred_pty = false;
        ssh.sftp.cwd_follow_mode = nyaterm_transport::SftpCwdFollowMode::Off;
        self.begin_background_session_start(
            name,
            SessionLaunchConfig::Et(Box::new(nyaterm_transport::et::EtSessionConfig {
                ssh,
                settings: Default::default(),
            })),
            None,
            AiExecutionProfile::Auto,
            SavedConnectionStartOptions::default(),
            cx,
        );
    }

    pub(in crate::features) fn start_external_mosh_link(
        &mut self,
        parsed: TemporarySshLinkConfig,
        cx: &mut Context<Self>,
    ) {
        let name = parsed.name.clone();
        let mut ssh = self.temporary_ssh_session_config(parsed);
        ssh.encoding = "UTF-8".into();
        ssh.terminal_shell_integration = false;
        self.begin_background_session_start(
            name,
            SessionLaunchConfig::Mosh(Box::new(nyaterm_transport::mosh::MoshSessionConfig {
                ssh,
                settings: Default::default(),
            })),
            None,
            AiExecutionProfile::Auto,
            SavedConnectionStartOptions::default(),
            cx,
        );
    }

    fn temporary_ssh_session_config(&self, parsed: TemporarySshLinkConfig) -> SshSessionConfig {
        let keep_alive_interval_secs =
            if self.settings.summary().terminal_keep_alive_mode == "disabled" {
                0
            } else {
                self.settings.summary().terminal_keep_alive_interval
            };
        SshSessionConfig {
            runtime_mode: Default::default(),
            attempt: Default::default(),
            post_login: None,
            name: parsed.name,
            host: parsed.host,
            port: parsed.port,
            host_key_alias: None,
            username: parsed.username,
            password: None,
            key_auth: None,
            security_keys: Some(self.session.security_keys.clone()),
            agent_auth: false,
            agent_auth_policy: Default::default(),
            agent_endpoint: Default::default(),
            agent_forwarding: false,
            agent_forwarding_config: None,
            agent_stored_key_provider: None,
            otp_id: None,
            auto_fill_otp: false,
            proxy_jump: None,
            proxy: None,
            allow_none_auth: false,
            backspace_mode: "del".to_string(),
            profile: SshSessionProfile::Standard,
            allow_short_rsa_host_keys: false,
            ssh_compatibility_mode: false,
            term: "xterm-256color".to_string(),
            x11_forwarding: false,
            x11_display: String::new(),
            x11_provider: None,
            docker_relay: None,
            x11_connection: None,
            encoding: self.settings.summary().interaction_default_encoding.clone(),
            ssh_algorithms: None,
            sftp: nyaterm_transport::SftpSettings::default(),
            terminal_shell_integration: true,
            deferred_pty: true,
            keep_alive_interval_secs,
            keep_alive_mode: nyaterm_core::terminal::connection_input::KeepaliveMode::parse(
                &self.settings.summary().terminal_keep_alive_mode,
            ),
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
            host_key_verifier: Some(Arc::new(NativeHostKeyVerifier {
                store: self.store_blocking_client(),
                policy: self.settings.summary().host_key_policy.clone(),
                prompt_broker: self.session.prompts.host_key_broker(),
                persist_known_hosts: true,
            })),
            credential_provider: Some(self.session.prompts.credential_broker()),
            agent_prompt_provider: Some(self.session.prompts.agent_broker()),
            otp_provider: Some(self.session.prompts.otp_provider()),
        }
    }

    fn temporary_telnet_session_config(
        &self,
        parsed: TemporaryTelnetLinkConfig,
    ) -> TelnetSessionConfig {
        TelnetSessionConfig {
            name: parsed.name,
            host: parsed.host,
            port: parsed.port,
            ..TelnetSessionConfig::default()
        }
    }
}
#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use crate::features::test_support::{
        app_with_visible_local_session, session_focus_test_window,
    };
    use crate::test_support::TestConfigDir;
    use nyaterm_core::temporary_connection::TemporaryLinkProtocol;

    #[test]
    fn temporary_connection_focus_handoff_survives_dialog_dismissal() {
        for protocol in [
            TemporaryLinkProtocol::Ssh,
            TemporaryLinkProtocol::Telnet,
            TemporaryLinkProtocol::Serial,
        ] {
            let root = TestConfigDir::new("nyaterm-temporary-link-focus");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "source");
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let panel = app.mount_temporary_link(cx);
                    panel.update(cx, |panel, cx| panel.switch(protocol, cx));
                    panel.update(cx, |panel, cx| {
                        let text = match protocol {
                            TemporaryLinkProtocol::Adb => "emulator-5554",
                            TemporaryLinkProtocol::Et => "et://root@127.0.0.1:1",
                            TemporaryLinkProtocol::Mosh => "mosh://root@127.0.0.1:1",
                            TemporaryLinkProtocol::Ssh => "ssh://root@127.0.0.1:1",
                            TemporaryLinkProtocol::Telnet => "telnet://127.0.0.1:1",
                            TemporaryLinkProtocol::Serial => {
                                panel.draft.port = "missing-test-port".into();
                                return;
                            }
                        };
                        panel.edit_link(text, cx);
                    });
                    window.focus(app.session.dialog_tab_actions_focus(), cx);
                    assert!(app.submit_temporary_ssh_link_dialog(window, cx));
                    assert!(app.session.start_has_active_pending());
                    assert!(app.terminal.input_focus().is_focused(window));
                    window.focus(app.session.dialog_tab_actions_focus(), cx);
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(app.read(cx).terminal.input_focus().is_focused(window));
            });
        }
    }

    #[test]
    fn invalid_temporary_connection_preserves_dialog_focus() {
        for protocol in [
            TemporaryLinkProtocol::Adb,
            TemporaryLinkProtocol::Ssh,
            TemporaryLinkProtocol::Telnet,
            TemporaryLinkProtocol::Serial,
        ] {
            let root = TestConfigDir::new("nyaterm-temporary-link-invalid-focus");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app_with_visible_local_session(&mut cx, root.path(), "source");
            let cx = &mut session_focus_test_window(&mut cx, &app);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let panel = app.mount_temporary_link(cx);
                    panel.update(cx, |panel, cx| panel.switch(protocol, cx));
                    window.focus(app.session.dialog_tab_actions_focus(), cx);
                    assert!(!app.submit_temporary_ssh_link_dialog(window, cx));
                    assert!(!app.session.start_has_active_pending());
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(
                    app.read(cx)
                        .session
                        .dialog_tab_actions_focus()
                        .is_focused(window)
                );
            });
        }
    }

    #[gpui::test]
    fn editing_is_local_and_replaced_panels_cannot_change_protocol(cx: &mut TestAppContext) {
        use gpui::{TestBackgroundExecutorExt as _, VisualTestContext};
        use nyaterm_core::temporary_connection::TemporaryLinkError;
        cx.executor().allow_parking();
        let _cleanup = crate::test_support::TestAppCleanup::new(cx);
        let root = TestConfigDir::new("nyaterm-local-temporary-link");
        let app = app_with_visible_local_session(cx, root.path(), "source");
        let panel = app.update(cx, |app, cx| {
            app.sync_component_theme(cx);
            app.mount_temporary_link(cx)
        });
        let handle = cx.add_window({
            let panel = panel.clone();
            move |window, cx| nyaterm_ui::nya_root(panel, window, cx)
        });
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.run_until_parked();
        let observation = visual.update(|window, cx| {
            let _ = window.draw(cx);
            let input = panel.read(cx).controls.field("temporary-ssh.link").unwrap();
            window.focus(&input.read(cx).focus_handle(), cx);
            cx.observe(&app, |_, _| {
                panic!("temporary link edit notified workspace")
            })
        });
        visual.simulate_input("ssh://");
        visual.run_until_parked();
        drop(observation);
        panel.update(cx, |panel, cx| {
            assert_eq!(panel.draft.link, "ssh://");
            assert_eq!(panel.error, Some(TemporaryLinkError::MissingHost));
            assert_eq!(
                panel.error.map(TemporaryLinkError::locale_key),
                Some("temporarySsh.missingHost")
            );
            panel.switch(TemporaryLinkProtocol::Serial, cx);
            assert_eq!(panel.error, None);
            panel.switch(TemporaryLinkProtocol::Telnet, cx);
            panel.edit_link("example.test", cx);
            assert_eq!(panel.error, None);
        });
        let replacement = app.update(cx, |app, cx| {
            assert!(app.existing_text_input("temporary-ssh.link").is_none());
            app.dismiss_temporary_link(cx);
            app.mount_temporary_link(cx)
        });
        panel.update(cx, |panel, cx| panel.switch(TemporaryLinkProtocol::Adb, cx));
        cx.run_until_parked();
        app.read_with(cx, |app, cx| {
            assert!(!app.owns_temporary_link(panel.entity_id()));
            assert!(app.owns_temporary_link(replacement.entity_id()));
            assert!(!app.android_discovery_needed(cx));
            assert!(!app.android.holds_discovery());
            assert!(replacement.read(cx).draft.link.is_empty());
        });
    }

    #[test]
    fn pending_serial_start_disables_the_device_until_cancelled() {
        use crate::models::SessionLaunchConfig;
        use nyaterm_transport::{SerialPortInfo, SerialSessionConfig};
        use nyaterm_ui::NyaSelectOption;

        let root = TestConfigDir::new("nyaterm-temporary-serial-busy");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "source");
        app.update(&mut cx, |app, cx| {
            let panel = app.mount_temporary_link(cx);
            panel.update(cx, |panel, cx| {
                panel.switch(TemporaryLinkProtocol::Serial, cx)
            });
            let port = "missing-test-device";
            app.connection_state
                .replace_serial_ports(vec![SerialPortInfo {
                    port_name: port.into(),
                    ..Default::default()
                }]);
            app.sync_serial_dialogs(cx);
            let option = NyaSelectOption::new(port, port);
            assert_eq!(panel.read(cx).devices[0], option);
            app.begin_background_session_start(
                "First".into(),
                SessionLaunchConfig::Serial(SerialSessionConfig {
                    port_name: port.into(),
                    ..Default::default()
                }),
                None,
                Default::default(),
                Default::default(),
                cx,
            );
            assert_eq!(panel.read(cx).devices[0], option.clone().disabled(true));
            let request = app
                .session
                .start_pending_entries()
                .next()
                .unwrap()
                .0
                .clone();
            app.close_pending_session_start(request, cx);
            assert_eq!(panel.read(cx).devices[0], option);
            app.dismiss_temporary_link(cx);
        });
    }
}
