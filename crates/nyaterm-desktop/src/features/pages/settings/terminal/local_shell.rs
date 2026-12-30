use gpui::{Context, IntoElement, SharedString, prelude::*};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSelectOption};

use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::{
    settings_input_action_control, settings_input_control, settings_preference_row,
    settings_preference_rows, settings_preference_section,
};

// Infer the sibling executable from Git for Windows' PATH entry without
// probing the filesystem on the UI thread. The path remains editable.
#[cfg(windows)]
fn git_bash_path(path: &std::ffi::OsStr) -> String {
    for dir in std::env::split_paths(path).filter(|path| path.is_absolute()) {
        if dir.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case("cmd") || name.eq_ignore_ascii_case("bin")
        }) && let Some(root) = dir.parent()
            && root
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("Git"))
            && let Some(program) = root.join(r"bin\bash.exe").to_str()
        {
            return program.to_owned();
        }
    }
    r"C:\Program Files\Git\bin\bash.exe".to_owned()
}

fn shell_presets(selected: &str) -> Vec<NyaSelectOption> {
    let mut options = vec![NyaSelectOption::new("", t!("settings.localShellSystem"))];
    #[cfg(windows)]
    options.extend([
        NyaSelectOption::new("cmd.exe", t!("dialog.shellCmd")),
        NyaSelectOption::new("powershell.exe", "Windows PowerShell"),
        NyaSelectOption::new("pwsh.exe", "PowerShell 7"),
        NyaSelectOption::new(
            {
                static BASH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
                    git_bash_path(&std::env::var_os("PATH").unwrap_or_default())
                });
                BASH.as_str()
            },
            "Git Bash",
        ),
        NyaSelectOption::new("wsl.exe", t!("dialog.shellWsl")),
        NyaSelectOption::new("wt.exe", t!("dialog.shellWindowsTerminal")),
    ]);
    #[cfg(not(windows))]
    options.extend([
        NyaSelectOption::new("bash", "Bash"),
        NyaSelectOption::new("zsh", "Zsh"),
        NyaSelectOption::new("fish", "Fish"),
    ]);
    if !options.iter().any(|option| option.value() == selected) {
        options.push(NyaSelectOption::new(
            selected,
            t!("settings.localShellCustom"),
        ));
    }
    options
}

impl SettingsPanel {
    pub(super) fn local_shell_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let palette = self.theme_palette();
        let program = self.settings.summary().default_local_shell.clone();
        let path = self
            .existing_text_input_box("settings.terminal.local-shell", false)
            .into_any_element();
        let args = self
            .existing_text_input_box("settings.terminal.local-shell-args", false)
            .into_any_element();
        settings_search_item(
            "settings.localTerminal",
            settings_preference_section(
                palette,
                Some(t!("settings.localTerminal")),
                None,
                settings_preference_rows(palette)
                    .child(settings_search_item(
                        "settings.defaultLocalShell",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.defaultLocalShell"),
                            Some(SharedString::from(t!("settings.defaultLocalShellDesc"))),
                            self.settings_select_control(
                                "settings.terminal.local-shell-preset",
                                shell_presets(&program),
                                program,
                                false,
                                cx,
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.localShellPath",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.localShellPath"),
                            Some(SharedString::from(t!("settings.localShellPathDesc"))),
                            settings_input_action_control(
                                320.,
                                path,
                                NyaButton::new(
                                    "settings-local-shell-browse",
                                    t!("settings.browse"),
                                )
                                .form_control()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.with_app(cx, |app, cx| {
                                            app.prompt_default_local_shell(cx)
                                        });
                                    },
                                )),
                            ),
                        )
                        .into_any_element(),
                        cx,
                    ))
                    .child(settings_search_item(
                        "settings.localShellArgs",
                        settings_preference_row(
                            palette,
                            self.content_width,
                            t!("settings.localShellArgs"),
                            Some(SharedString::from(t!("settings.localShellArgsDesc"))),
                            settings_input_control(args),
                        )
                        .into_any_element(),
                        cx,
                    )),
            )
            .into_any_element(),
            cx,
        )
    }
}

#[cfg(all(test, windows))]
#[test]
fn local_shell_preset_finds_git_bash_on_a_non_system_drive() {
    let path = std::ffi::OsStr::new(r"relative\Git\cmd;D:\Programs\Git\cmd;C:\Windows");
    assert_eq!(git_bash_path(path), r"D:\Programs\Git\bin\bash.exe");
}
