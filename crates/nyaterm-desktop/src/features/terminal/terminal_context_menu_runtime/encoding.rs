use crate::features::NyaTermApp;
use crate::models::SessionLaunchConfig;
use gpui::Context;
use nyaterm_core::character_encoding::CharacterEncoding;
use nyaterm_i18n::t;
use nyaterm_ui::NyaMenuItem;

impl NyaTermApp {
    pub(super) fn terminal_encoding_menu(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let Some(metadata) = self.session.metadata(id) else {
            return Vec::new();
        };
        let fixed_utf8 = matches!(
            metadata.launch_config,
            SessionLaunchConfig::Mosh(_) | SessionLaunchConfig::AdbShell(_)
        );
        if fixed_utf8 {
            return vec![
                NyaMenuItem::submenu(
                    t!("terminalCtx.encoding"),
                    vec![NyaMenuItem::action("UTF-8").checked(true).disabled(true)],
                )
                .icon("icons/settings/translate.svg")
                .disabled(true),
            ];
        }
        if !self.terminal_supports_encoding_change(id) {
            return Vec::new();
        }
        let available = self.terminal_encoding_change_available(id);
        let instance = self.session.input_instance(id);
        let current = CharacterEncoding::parse(&self.effective_session_encoding(id)).ok();
        let mut items = CharacterEncoding::ALL
            .into_iter()
            .map(|encoding| {
                let id = id.to_owned();
                NyaMenuItem::action(encoding.label())
                    .checked(current == Some(encoding))
                    .disabled(!available)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.request_terminal_encoding_change(&id, instance, Some(encoding), cx);
                    }))
            })
            .collect::<Vec<_>>();
        items.push(NyaMenuItem::separator());
        let restore_id = id.to_owned();
        items.push(
            NyaMenuItem::action(t!("terminalCtx.encodingRestore"))
                .disabled(!available || metadata.temporary_encoding.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request_terminal_encoding_change(&restore_id, instance, None, cx);
                })),
        );
        vec![
            NyaMenuItem::submenu(t!("terminalCtx.encoding"), items)
                .icon("icons/settings/translate.svg")
                .disabled(!available),
        ]
    }
}

#[cfg(test)]
mod tests {
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::SessionLaunchConfig;
    use crate::test_support::TestConfigDir;
    use gpui::TestAppContext;
    use nyaterm_core::character_encoding::CharacterEncoding;
    use nyaterm_core::models::settings::action_layout::{ActionSurface, LayoutEdit};

    #[test]
    fn encoding_menu_shows_current_charset_and_obeys_optional_group_layout() {
        let root = TestConfigDir::new("nyaterm-encoding-menu");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "clicked");
        app.update(&mut cx, |app, cx| {
            app.session
                .metadata_mut("clicked")
                .unwrap()
                .temporary_encoding = Some(CharacterEncoding::Gbk);
            let menu = app.terminal_encoding_menu("clicked", cx);
            let entries = menu[0].children().unwrap();
            assert_eq!(entries.len(), 9);
            assert!(
                entries
                    .iter()
                    .find(|item| item.test_label() == "GBK")
                    .unwrap()
                    .test_checked()
            );
            assert!(!entries.last().unwrap().test_presentation().3);
            assert!(!menu[0].test_presentation().3);
            app.settings.edit_action_layout(
                ActionSurface::TerminalMenu,
                LayoutEdit::Visibility {
                    id: "encoding".into(),
                    visible: false,
                },
            );
            let menu = app.terminal_context_menu_items("clicked".into(), String::new(), cx);
            assert!(
                !menu
                    .iter()
                    .any(|item| item.test_label() == "Character Encoding")
            );
            app.settings.edit_action_layout(
                ActionSurface::TerminalMenu,
                LayoutEdit::Visibility {
                    id: "encoding".into(),
                    visible: true,
                },
            );
            let menu = app.terminal_context_menu_items("clicked".into(), String::new(), cx);
            assert!(
                menu.iter()
                    .any(|item| item.test_label() == "Character Encoding")
            );
            app.session.mark_session_disconnected("clicked");
            assert!(
                app.terminal_encoding_menu("clicked", cx)[0]
                    .test_presentation()
                    .3
            );
        });
    }

    #[test]
    fn fixed_utf8_and_file_sessions_do_not_offer_encoding_changes() {
        let root = TestConfigDir::new("nyaterm-encoding-fixed");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "fixed");
        app.update(&mut cx, |app, cx| {
            app.session.metadata_mut("fixed").unwrap().launch_config =
                SessionLaunchConfig::Mosh(Box::new(nyaterm_transport::mosh::MoshSessionConfig {
                    ssh: nyaterm_transport::SshSessionConfig::default(),
                    settings: Default::default(),
                }));
            assert!(!app.terminal_supports_encoding_change("fixed"));
            let menu = app.terminal_encoding_menu("fixed", cx);
            assert!(menu[0].test_presentation().3);
            let entries = menu[0].children().unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].test_label(), "UTF-8");
            assert!(entries[0].test_checked());
            let metadata = app.session.metadata_mut("fixed").unwrap();
            let config = nyaterm_transport::SshSessionConfig {
                runtime_mode: nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp,
                ..Default::default()
            };
            metadata.ssh_config = Some(config.clone());
            metadata.launch_config = SessionLaunchConfig::Ssh(Box::new(config));
            assert!(app.terminal_encoding_menu("fixed", cx).is_empty());
        });
    }
}
