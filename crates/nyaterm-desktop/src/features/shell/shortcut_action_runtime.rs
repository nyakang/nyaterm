use gpui::{Context, Div, InteractiveElement, Stateful, Window};

use crate::features::NyaTermApp;
use crate::models::{StartupCommandAction, WorkspaceTabId};
use crate::shortcuts::{
    BrowserFillCredentials, CloseTab, CommandShortcutTarget, CopySelectedConnections,
    DownloadFiles, DuplicateSession, DuplicateSessionWithCommand, FocusTerminalCommandNotes,
    LockScreen, ManageSyncGroups, MultiplexSsh, MultiplexSshWithCommand, NewLocalTerminal,
    NewSession, NextTab, NextTerminalGroup, OpenAssets, OpenChat, OpenLayoutMenu, OpenMonitoring,
    OpenNewSessionMenu, OpenSettings, PreviousTab, PreviousTerminalGroup, QuickSwitch, RenameFile,
    ResetZoom, SetCompactLayout, SetModernLayout, SetStandardLayout, ShortcutId,
    ShortcutInvocation, ShowAllCommands, ShowCommandSuggestions, SwitchToTab, TemporarySshLink,
    TerminalClear, TerminalClearAll, TerminalCommandNext, TerminalCommandPrevious,
    TerminalCommandSelect, TerminalCopy, TerminalCopyOrInterrupt, TerminalFind, TerminalLocalMode,
    TerminalPaste, TerminalPasteSelected, TerminalSelectAll, ToggleLeftSidebar,
    ToggleNativeFullscreen, TogglePaneFocus, ToggleRdpFullscreen, ToggleRecording,
    ToggleRightSidebar, ToggleWorkspaceFocus, UploadFile, ZoomIn, ZoomOut,
};
use nyaterm_core::models::workspace_layout::BaseLayoutMode;

fn shortcut_interceptor_dispatches(id: ShortcutId) -> bool {
    // In the pinned GPUI fork, stopping an interceptor skips the keymap but
    // still enters low-level key dispatch. Consuming these actions in the
    // keymap returns before that path, avoiding duplicate terminal input.
    !matches!(
        id,
        ShortcutId::TerminalCopy
            | ShortcutId::TerminalPaste
            | ShortcutId::TerminalClear
            | ShortcutId::TerminalClearAll
            | ShortcutId::TerminalCommandPrevious
            | ShortcutId::TerminalCommandNext
            | ShortcutId::TerminalCommandSelect
            | ShortcutId::FocusTerminalCommandNotes
            | ShortcutId::ToggleWorkspaceFocus
    )
}

impl NyaTermApp {
    pub(in crate::features) fn ensure_shortcut_interceptor(&mut self, cx: &mut Context<Self>) {
        if self.shell.runtime.shortcut_interceptor.is_some() || self.shell.main_window().is_none() {
            return;
        }
        let app = cx.weak_entity();
        let subscription = cx.intercept_keystrokes(move |event, window, cx| {
            let handled = app
                .update(cx, |this, cx| {
                    if this.security.screen_locked() {
                        return false;
                    }
                    // Interceptors run before GPUI's keymap, so this is the only place
                    // that can keep a key being recorded (Ctrl+W, Ctrl+Shift+W, ...)
                    // from also firing the action already bound to it.
                    if let Some(panel) = this.commands.quick_editor()
                        && panel
                            .read(cx)
                            .state
                            .quick_shortcut_recorder()
                            .is_focused(window)
                    {
                        panel.update(cx, |panel, cx| {
                            panel.record_quick_command_shortcut(&event.keystroke, window, cx)
                        });
                        return true;
                    }
                    if this.settings.has_settings_draft()
                        && this.shell.settings_active_tab() == crate::models::SettingsTab::General
                        && this.settings_panel.read(cx).quake_focus.is_focused(window)
                    {
                        this.record_quake_hotkey(&event.keystroke, window, cx);
                        return true;
                    }
                    if this.settings.keybinding_recording().is_some() {
                        if !this.settings.keybinding_focus().is_focused(window) {
                            return false;
                        }
                        this.record_keybinding_keystroke(&event.keystroke, cx);
                        return true;
                    }
                    if this.terminal.command_note_navigation_active()
                        && this.handle_terminal_command_note_keystroke(&event.keystroke, cx)
                    {
                        return true;
                    }
                    // Interceptors run before the keymap's text-input preference.
                    // Honor it here too so AltGr cannot trigger a matching shortcut.
                    if matches!(
                        event.input_preference,
                        gpui::InputPreference::CharacterInput
                    ) {
                        return false;
                    }
                    let window_id = window.window_handle().window_id();
                    let editor_window = this
                        .transfer
                        .editor_window()
                        .is_some_and(|editor| editor.window_id() == window_id);
                    let main_window = this
                        .shell
                        .main_window()
                        .is_some_and(|main| main.window_id() == window_id);
                    if !main_window && !editor_window {
                        return false;
                    }
                    if main_window && this.try_focus_security_search(&event.keystroke, window, cx) {
                        return true;
                    }
                    if main_window
                        && let Some(target) = this
                            .commands
                            .shortcut_registry
                            .resolve(&event.keystroke, &event.context_stack)
                    {
                        match target {
                            CommandShortcutTarget::QuickCommand(id) => {
                                this.apply_quick_command_by_id(&id, false, cx)
                            }
                            CommandShortcutTarget::TerminalMacro(id) => {
                                if let Some(document) = this
                                    .commands
                                    .macros
                                    .catalog
                                    .macros
                                    .iter()
                                    .find(|d| d.id == id)
                                    .cloned()
                                {
                                    this.request_macro_run(document, cx);
                                }
                            }
                        }
                        return true;
                    }
                    let Some(invocation) = crate::shortcuts::resolve_shortcut_invocation(
                        &event.keystroke,
                        &event.context_stack,
                        cx,
                    ) else {
                        return false;
                    };
                    // The child editor has no workspace keymap. Resolve only its
                    // font commands here, without consulting the main window tab.
                    if editor_window {
                        return this.execute_editor_font_shortcut(invocation.id, cx);
                    }
                    if !shortcut_interceptor_dispatches(invocation.id) {
                        return false;
                    }
                    this.execute_shortcut_invocation(invocation, window, cx)
                })
                .unwrap_or(false);
            if handled {
                cx.stop_propagation();
            }
        });
        self.shell.runtime.shortcut_interceptor = Some(subscription);
    }

    fn execute_editor_font_shortcut(&mut self, id: ShortcutId, cx: &mut Context<Self>) -> bool {
        if self.security.screen_locked() {
            return false;
        }
        match id {
            ShortcutId::ZoomIn => self.adjust_transfer_internal_editor_font_size(1, cx),
            ShortcutId::ZoomOut => self.adjust_transfer_internal_editor_font_size(-1, cx),
            ShortcutId::ResetZoom => self.reset_transfer_internal_editor_font_size(cx),
            _ => return false,
        }
        true
    }

    pub(in crate::features) fn execute_shortcut_invocation(
        &mut self,
        invocation: ShortcutInvocation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.commands.automation.window.is_open_or_pending()
            && invocation.id != ShortcutId::LockScreen
        {
            return true;
        }
        // Native menu accelerators use the same semantic actions as the keymap.
        // Recheck lifecycle and lock state before either dispatch path executes.
        if cfg!(target_os = "macos")
            && self
                .desktop_controller
                .as_ref()
                .and_then(|controller| controller.upgrade())
                .is_some_and(|controller| {
                    !controller
                        .read(cx)
                        .workspace_menu_commands_ready(self.workspace_id, cx)
                })
        {
            return false;
        }
        use crate::features::layout::title_bar::definition::TitleMenuCommand;
        match invocation.id {
            ShortcutId::TerminalCopy => {
                self.execute_title_menu_command(&TitleMenuCommand::TerminalCopy, window, cx)
            }
            ShortcutId::TerminalPaste => {
                self.execute_title_menu_command(&TitleMenuCommand::TerminalPaste, window, cx)
            }
            ShortcutId::TerminalPasteSelected => {
                if let Some(text) = self.selected_terminal_text() {
                    self.paste_terminal_text(text, window, cx);
                }
            }
            ShortcutId::TerminalFind => {
                self.execute_title_menu_command(&TitleMenuCommand::TerminalFind, window, cx)
            }
            ShortcutId::TerminalClear => {
                self.execute_title_menu_command(&TitleMenuCommand::TerminalClear, window, cx)
            }
            ShortcutId::TerminalClearAll => self.clear_terminal(cx),
            ShortcutId::TerminalCommandPrevious => self.navigate_terminal_command(
                nyaterm_terminal::command_navigation::CommandNavigationAction::Previous,
                cx,
            ),
            ShortcutId::TerminalCommandNext => self.navigate_terminal_command(
                nyaterm_terminal::command_navigation::CommandNavigationAction::Next,
                cx,
            ),
            ShortcutId::TerminalCommandSelect => self.navigate_terminal_command(
                nyaterm_terminal::command_navigation::CommandNavigationAction::Select,
                cx,
            ),
            ShortcutId::FocusTerminalCommandNotes => {
                self.focus_terminal_command_notes(window, cx);
            }
            ShortcutId::ToggleTerminalCommandNotesPanel => {
                self.toggle_terminal_command_notes_panel(window, cx);
            }
            ShortcutId::TerminalSelectAll => {
                self.execute_title_menu_command(&TitleMenuCommand::TerminalSelectAll, window, cx)
            }
            ShortcutId::TerminalLocalMode => self.toggle_terminal_local_mode(cx),
            ShortcutId::ManageSyncGroups => {
                self.execute_title_menu_command(&TitleMenuCommand::ManageSyncGroups, window, cx)
            }
            ShortcutId::ShowCommandSuggestions => self.show_manual_command_suggestions(cx),
            ShortcutId::ToggleRecording => self.toggle_active_session_recording(cx),
            ShortcutId::NewSession => {
                self.execute_title_menu_command(&TitleMenuCommand::NewSession, window, cx)
            }
            ShortcutId::OpenNewSessionMenu => {
                if self.session.active_id().is_some() {
                    let anchor = self
                        .current_terminal_group()
                        .as_deref()
                        .map(|id| {
                            crate::features::shell::NewSessionMenuAnchor::TerminalLeaf(
                                id.to_string(),
                            )
                        })
                        .unwrap_or(crate::features::shell::NewSessionMenuAnchor::MainTabStrip);
                    self.open_new_session_menu(anchor, cx);
                }
            }
            ShortcutId::TemporarySshLink => self.open_temporary_ssh_link_dialog(window, cx),
            ShortcutId::QuickSwitch => {
                self.execute_title_menu_command(&TitleMenuCommand::QuickSwitch, window, cx)
            }
            ShortcutId::NewLocalTerminal => self.start_local_session(window, cx),
            ShortcutId::CloseTab => self.close_active_session(window, cx),
            ShortcutId::NextTab | ShortcutId::PreviousTab => {
                self.select_relative_session(
                    if invocation.id == ShortcutId::NextTab {
                        1
                    } else {
                        -1
                    },
                    cx,
                );
                self.focus_active_workspace_surface(window, cx);
            }
            ShortcutId::NextTerminalGroup => self.select_relative_terminal_group(1, window, cx),
            ShortcutId::PreviousTerminalGroup => {
                self.select_relative_terminal_group(-1, window, cx)
            }
            ShortcutId::SwitchToTab => {
                let index = invocation.tab_index.unwrap_or(1);
                let index = if index == 9 {
                    self.terminal_group_tab_count().saturating_sub(1)
                } else {
                    index.saturating_sub(1)
                };
                self.select_session_index(index, cx);
                self.focus_active_workspace_surface(window, cx);
            }
            ShortcutId::DuplicateSession => self.duplicate_active_session(window, cx),
            ShortcutId::MultiplexSsh => self.multiplex_active_ssh_session(window, cx),
            ShortcutId::DuplicateSessionWithCommand => self.open_startup_command_dialog(window, cx),
            ShortcutId::MultiplexSshWithCommand => {
                self.open_startup_command_dialog_for(StartupCommandAction::Multiplex, window, cx)
            }
            ShortcutId::ToggleLeftSidebar => {
                self.execute_title_menu_command(&TitleMenuCommand::ToggleLeftSidebar, window, cx)
            }
            ShortcutId::ToggleRightSidebar => {
                self.execute_title_menu_command(&TitleMenuCommand::ToggleRightSidebar, window, cx)
            }
            ShortcutId::TogglePaneFocus => {
                if self.session.active_id().is_some()
                    && !self.active_workspace_tab().is_some_and(|key| {
                        !crate::models::WorkspaceTabId::from_layout_key(&key).is_session()
                    })
                {
                    self.shell
                        .set_pane_focus_mode(!self.shell.pane_focus_mode());
                    self.sync_terminal_frame_snapshot_priority();
                    cx.notify();
                }
            }
            ShortcutId::OpenLayoutMenu => {
                self.shell.close_root_menus();
                self.shell.set_workspace_layout_menu_open(true);
                cx.notify();
            }
            ShortcutId::ToggleWorkspaceFocus => {
                self.toggle_workspace_focus(cx);
                self.focus_active_workspace_surface(window, cx);
            }
            ShortcutId::SetStandardLayout => {
                self.set_workspace_layout_mode(BaseLayoutMode::Standard, cx);
                self.focus_active_workspace_surface(window, cx);
            }
            ShortcutId::SetCompactLayout => {
                self.set_workspace_layout_mode(BaseLayoutMode::Compact, cx);
                self.focus_active_workspace_surface(window, cx);
            }
            ShortcutId::SetModernLayout => {
                self.set_workspace_layout_mode(BaseLayoutMode::Modern, cx);
                self.focus_active_workspace_surface(window, cx);
            }
            ShortcutId::ToggleNativeFullscreen => {
                // RDP fullscreen is owned solely by Ctrl+Shift+Alt+F11. F11 keeps
                // its ordinary native fullscreen behaviour for the workspace and
                // never unwinding an RDP fullscreen session.
                if !self.has_remote_desktop_fullscreen() {
                    window.toggle_fullscreen();
                    cx.notify();
                }
            }
            ShortcutId::ToggleRdpFullscreen => {
                // Exit takes precedence even if the active tab changed while
                // the remote session owns fullscreen.
                if self.has_remote_desktop_fullscreen() {
                    self.exit_remote_desktop_fullscreen(cx);
                } else if let Some(session_id) = self.session.active_id().map(str::to_string)
                    && self.remote_desktop_fullscreen_supported(&session_id)
                {
                    self.toggle_remote_desktop_fullscreen(&session_id, window, cx);
                }
            }
            ShortcutId::ZoomIn => {
                self.execute_title_menu_command(&TitleMenuCommand::ZoomIn, window, cx)
            }
            ShortcutId::ZoomOut => {
                self.execute_title_menu_command(&TitleMenuCommand::ZoomOut, window, cx)
            }
            ShortcutId::ResetZoom => {
                self.execute_title_menu_command(&TitleMenuCommand::ResetZoom, window, cx)
            }
            ShortcutId::OpenAssets => {
                self.execute_title_menu_command(&TitleMenuCommand::OpenAssets, window, cx)
            }
            ShortcutId::OpenMonitoring => {
                self.execute_title_menu_command(&TitleMenuCommand::OpenMonitoring, window, cx)
            }
            ShortcutId::OpenSettings => {
                self.execute_title_menu_command(&TitleMenuCommand::OpenSettings, window, cx)
            }
            ShortcutId::OpenChat => {
                self.toggle_ai_panel(window, cx);
            }
            ShortcutId::ShowAllCommands => {
                self.toggle_quick_commands_panel(window, cx);
            }
            ShortcutId::RenameFile => {
                if self.selected_transfer_entries().len() == 1
                    && self.session.active_file_browser_backend().is_some()
                    && !self.transfer.rename_dialog_is_open()
                {
                    self.open_transfer_rename_dialog(window, cx);
                }
            }
            ShortcutId::UploadFile => self.upload_transfer_browser_files_shortcut(cx),
            ShortcutId::DownloadFiles => self.download_transfer_browser_files_shortcut(window, cx),
            ShortcutId::CopySelectedConnections => self.copy_selected_connections(cx),
            ShortcutId::BrowserFillCredentials => {
                // The chord exists for the page, so it does nothing anywhere
                // else instead of falling through to another action.
                if let Some(id) = self
                    .active_workspace_tab()
                    .as_deref()
                    .and_then(WorkspaceTabId::browser_id)
                    .map(str::to_string)
                {
                    self.fill_browser_credentials(&id, cx);
                }
            }
            ShortcutId::LockScreen => self.lock_app(window, cx),
        }
        true
    }

    pub(in crate::features) fn with_shortcut_action_handlers(
        &mut self,
        root: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        macro_rules! direct_handler {
            ($action:ty, $id:ident) => {
                cx.listener(|this, _: &$action, window, cx| {
                    this.execute_shortcut_invocation(
                        ShortcutInvocation {
                            id: ShortcutId::$id,
                            tab_index: None,
                        },
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                })
            };
        }

        let root = root.on_action(
            cx.listener(|this, _: &TerminalCopyOrInterrupt, window, cx| {
                if this.terminal.input_focus().is_focused(window)
                    && this
                        .session
                        .active_id()
                        .is_some_and(|id| this.terminal_has_selection_for_session(id))
                {
                    this.execute_shortcut_invocation(
                        ShortcutInvocation {
                            id: ShortcutId::TerminalCopy,
                            tab_index: None,
                        },
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                } else {
                    // The keymap's NoAction guard has removed inherited UI Copy.
                    // Propagating reaches the original KeyDown, never a synthetic SIGINT.
                    cx.propagate();
                }
            }),
        );
        root.on_action(direct_handler!(TerminalCopy, TerminalCopy))
            .on_action(direct_handler!(TerminalPaste, TerminalPaste))
            .on_action(direct_handler!(
                TerminalPasteSelected,
                TerminalPasteSelected
            ))
            .on_action(direct_handler!(TerminalFind, TerminalFind))
            .on_action(direct_handler!(TerminalClear, TerminalClear))
            .on_action(direct_handler!(TerminalClearAll, TerminalClearAll))
            .on_action(direct_handler!(
                TerminalCommandPrevious,
                TerminalCommandPrevious
            ))
            .on_action(direct_handler!(TerminalCommandNext, TerminalCommandNext))
            .on_action(direct_handler!(
                TerminalCommandSelect,
                TerminalCommandSelect
            ))
            .on_action(direct_handler!(
                FocusTerminalCommandNotes,
                FocusTerminalCommandNotes
            ))
            .on_action(direct_handler!(TerminalSelectAll, TerminalSelectAll))
            .on_action(direct_handler!(TerminalLocalMode, TerminalLocalMode))
            .on_action(direct_handler!(ManageSyncGroups, ManageSyncGroups))
            .on_action(direct_handler!(
                ShowCommandSuggestions,
                ShowCommandSuggestions
            ))
            .on_action(direct_handler!(ToggleRecording, ToggleRecording))
            .on_action(direct_handler!(NewSession, NewSession))
            .on_action(direct_handler!(OpenNewSessionMenu, OpenNewSessionMenu))
            .on_action(direct_handler!(TemporarySshLink, TemporarySshLink))
            .on_action(direct_handler!(QuickSwitch, QuickSwitch))
            .on_action(direct_handler!(NewLocalTerminal, NewLocalTerminal))
            .on_action(direct_handler!(CloseTab, CloseTab))
            .on_action(direct_handler!(NextTab, NextTab))
            .on_action(direct_handler!(PreviousTab, PreviousTab))
            .on_action(direct_handler!(NextTerminalGroup, NextTerminalGroup))
            .on_action(direct_handler!(
                PreviousTerminalGroup,
                PreviousTerminalGroup
            ))
            .on_action(cx.listener(|this, action: &SwitchToTab, window, cx| {
                this.execute_shortcut_invocation(
                    ShortcutInvocation {
                        id: ShortcutId::SwitchToTab,
                        tab_index: Some(action.index),
                    },
                    window,
                    cx,
                );
                cx.stop_propagation();
            }))
            .on_action(direct_handler!(DuplicateSession, DuplicateSession))
            .on_action(direct_handler!(MultiplexSsh, MultiplexSsh))
            .on_action(direct_handler!(
                DuplicateSessionWithCommand,
                DuplicateSessionWithCommand
            ))
            .on_action(direct_handler!(
                MultiplexSshWithCommand,
                MultiplexSshWithCommand
            ))
            .on_action(direct_handler!(ToggleLeftSidebar, ToggleLeftSidebar))
            .on_action(direct_handler!(ToggleRightSidebar, ToggleRightSidebar))
            .on_action(direct_handler!(TogglePaneFocus, TogglePaneFocus))
            .on_action(direct_handler!(OpenLayoutMenu, OpenLayoutMenu))
            .on_action(direct_handler!(ToggleWorkspaceFocus, ToggleWorkspaceFocus))
            .on_action(direct_handler!(SetStandardLayout, SetStandardLayout))
            .on_action(direct_handler!(SetCompactLayout, SetCompactLayout))
            .on_action(direct_handler!(SetModernLayout, SetModernLayout))
            .on_action(direct_handler!(
                ToggleNativeFullscreen,
                ToggleNativeFullscreen
            ))
            .on_action(direct_handler!(ToggleRdpFullscreen, ToggleRdpFullscreen))
            .on_action(direct_handler!(ZoomIn, ZoomIn))
            .on_action(direct_handler!(ZoomOut, ZoomOut))
            .on_action(direct_handler!(ResetZoom, ResetZoom))
            .on_action(direct_handler!(OpenAssets, OpenAssets))
            .on_action(direct_handler!(OpenMonitoring, OpenMonitoring))
            .on_action(direct_handler!(OpenSettings, OpenSettings))
            .on_action(direct_handler!(OpenChat, OpenChat))
            .on_action(direct_handler!(ShowAllCommands, ShowAllCommands))
            .on_action(direct_handler!(RenameFile, RenameFile))
            .on_action(direct_handler!(UploadFile, UploadFile))
            .on_action(direct_handler!(DownloadFiles, DownloadFiles))
            .on_action(direct_handler!(
                CopySelectedConnections,
                CopySelectedConnections
            ))
            .on_action(direct_handler!(
                BrowserFillCredentials,
                BrowserFillCredentials
            ))
            .on_action(direct_handler!(LockScreen, LockScreen))
    }
}

#[cfg(test)]
mod tests {
    use crate::shortcuts::ShortcutId;

    use super::shortcut_interceptor_dispatches;

    #[test]
    fn terminal_clear_is_dispatched_only_by_the_keymap() {
        assert!(!shortcut_interceptor_dispatches(ShortcutId::TerminalClear));
        assert!(shortcut_interceptor_dispatches(ShortcutId::TerminalFind));
    }

    #[test]
    fn local_copy_and_paste_are_dispatched_only_by_the_keymap() {
        // Keymap consumption returns before low-level key dispatch. Keep copy
        // and paste on that path so the canvas cannot encode their local chords
        // as `CSI 2;5~` / `CSI 2;2~`.
        assert!(!shortcut_interceptor_dispatches(ShortcutId::TerminalCopy));
        assert!(!shortcut_interceptor_dispatches(ShortcutId::TerminalPaste));
    }
}
