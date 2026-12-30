use std::collections::HashMap;

use gpui::{Context, KeyDownEvent, Window};

use crate::features::NyaTermApp;
use crate::features::settings::KeybindingRecordingMode;
use crate::shortcuts::{
    ShortcutBinding, ShortcutId, conflicting_shortcut, keystroke_to_hotkey_string,
};
use nyaterm_i18n::t;

impl NyaTermApp {
    /// First display chord for empty-workspace / UI labels (Tauri-style chips).
    pub(in crate::features) fn display_shortcut_for(&self, id: &str, fallback: &str) -> String {
        use crate::shortcuts::{format_hotkey_for_display, shortcut_keys_for};
        let raw = shortcut_keys_for(id, &self.settings.summary().keybindings)
            .unwrap_or_else(|| fallback.to_string());
        if raw.is_empty() {
            return raw;
        }
        let display = format_hotkey_for_display(&raw);
        display
            .split(" / ")
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
            .to_string()
    }
    pub(in crate::features) fn start_keybinding_recording(
        &mut self,
        shortcut_id: ShortcutId,
        mode: KeybindingRecordingMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.begin_keybinding_recording(shortcut_id, mode);
        self.shell.set_status("recording shortcut".to_string());
        window.focus(self.settings.keybinding_focus(), cx);
        cx.notify();
    }

    pub(in crate::features) fn cancel_keybinding_recording(&mut self, cx: &mut Context<Self>) {
        self.settings.cancel_keybinding_recording();
        self.shell
            .set_status("shortcut recording cancelled".to_string());
        cx.notify();
    }

    pub(in crate::features) fn confirm_keybinding_recording(&mut self, cx: &mut Context<Self>) {
        let Some(recording) = self.settings.keybinding_recording() else {
            self.shell
                .set_status("no shortcut recording is active".to_string());
            cx.notify();
            return;
        };
        let shortcut_id = recording.shortcut_id;
        let override_keys = if let Some(pending) = self.settings.pending_keybinding() {
            if shortcut_id == ShortcutId::SwitchToTab && !pending.is_indexed_template() {
                return;
            }
            let binding = match recording.candidate(pending, &self.settings.summary().keybindings) {
                Ok(Some(binding)) => binding,
                Ok(None) => {
                    self.settings.finish_keybinding_recording();
                    self.shell
                        .set_status(t!("settings.keybindingsDuplicate").into_owned());
                    cx.notify();
                    return;
                }
                Err(_) => {
                    self.shell
                        .set_status(t!("settings.keybindingsInvalid").into_owned());
                    cx.notify();
                    return;
                }
            };
            if self.report_keybinding_conflict(shortcut_id, &binding, cx) {
                return;
            }
            // Removing an override restores every default, including alternatives
            // the user may have already assigned to another action.
            let restore_defaults = recording.mode == KeybindingRecordingMode::Replace
                && binding == shortcut_id.definition().default_binding();
            (!restore_defaults).then(|| binding.canonical())
        } else if recording.mode == KeybindingRecordingMode::Replace {
            Some(String::new())
        } else {
            return;
        };
        let mut keybindings = self.settings.summary().keybindings.clone();
        if let Some(keys) = override_keys {
            keybindings.insert(shortcut_id.as_str().to_string(), keys);
        } else {
            keybindings.remove(shortcut_id.as_str());
        }
        self.save_keybindings(
            keybindings,
            format!("shortcut {} saved", shortcut_id.as_str()),
            cx,
        );
    }

    pub(in crate::features) fn reset_keybinding(
        &mut self,
        shortcut_id: ShortcutId,
        cx: &mut Context<Self>,
    ) {
        if self.report_keybinding_conflict(
            shortcut_id,
            &shortcut_id.definition().default_binding(),
            cx,
        ) {
            return;
        }
        let shortcut_id = shortcut_id.as_str();
        let mut keybindings = self.settings.summary().keybindings.clone();
        keybindings.remove(shortcut_id);
        self.save_keybindings(keybindings, format!("shortcut {shortcut_id} reset"), cx);
    }

    pub(in crate::features) fn reset_all_keybindings(&mut self, cx: &mut Context<Self>) {
        let mut keybindings = self.settings.summary().keybindings.clone();
        crate::shortcuts::reset_known_overrides(&mut keybindings);
        self.save_keybindings(keybindings, "all shortcuts reset".to_string(), cx);
    }

    fn save_keybindings(
        &mut self,
        keybindings: HashMap<String, String>,
        success_message: String,
        cx: &mut Context<Self>,
    ) {
        crate::shortcuts::rebuild_keymap(&keybindings, cx);
        self.settings.set_keybindings(keybindings.clone());
        if self.defer_settings_domain_persistence(
            crate::features::settings::SettingsPersistenceDomain::Keybindings,
            cx,
        ) {
            self.settings.finish_keybinding_recording();
            self.shell
                .set_status(success_message.replace("saved", "staged"));
            return;
        }
        self.settings.finish_keybinding_recording();
        self.shell.set_status(success_message);
        self.queue_settings_save(crate::features::settings::SettingsSaveKind::Keybindings, cx);
        cx.notify();
    }

    pub(in crate::features) fn handle_keybinding_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        // This listener sits on the panel that also hosts the shortcut search
        // box. Swallowing keydown events while no recording is active breaks
        // ordinary typing: GPUI forwards a keystroke's `key_char` to the focused
        // input only when the event still propagates, so the search field could
        // not accept Latin letters or symbols. IME composition bypasses that
        // path, which is why Chinese input kept working and masked the bug.
        // Key capture during an active recording is already handled by the
        // global keystroke interceptor, so only stop propagation in that case.
        if self.settings.keybinding_recording().is_none() {
            return;
        }
        cx.stop_propagation();
        self.record_keybinding_keystroke(&event.keystroke, cx);
    }

    /// Feed one keystroke to the active shortcut recording. Repeating the same
    /// keystroke is harmless, so the keystroke interceptor and the panel's own
    /// key listener may both deliver it.
    pub(in crate::features) fn record_keybinding_keystroke(
        &mut self,
        keystroke: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) {
        let Some(recording) = self.settings.keybinding_recording() else {
            return;
        };
        match keystroke.key.as_str() {
            "escape" => {
                self.cancel_keybinding_recording(cx);
                return;
            }
            "enter" if self.settings.pending_keybinding().is_some() => {
                self.confirm_keybinding_recording(cx);
                return;
            }
            _ => {}
        }

        let Some(keys) = keystroke_to_hotkey_string(keystroke) else {
            return;
        };
        let Ok(binding) = crate::shortcuts::ShortcutBinding::parse(&keys) else {
            return;
        };
        let status =
            if recording.shortcut_id == ShortcutId::SwitchToTab && !binding.is_indexed_template() {
                "tab switch shortcut must end with number 1"
            } else {
                "Shortcut captured. Press Enter or click OK"
            };
        self.settings.set_pending_keybinding(binding);
        self.shell.set_status(status.to_string());
        cx.notify();
    }

    fn report_keybinding_conflict(
        &mut self,
        id: ShortcutId,
        binding: &ShortcutBinding,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(conflict) =
            conflicting_shortcut(binding, id, &self.settings.summary().keybindings)
        else {
            return false;
        };
        let message = t!(
            "settings.shortcutConflictMessage",
            shortcut = t!(conflict.definition().label_key)
        )
        .into_owned();
        self.shell.set_status(message.clone());
        self.notify_operation(
            "shortcut-conflict",
            nyaterm_ui::notification::NyaNotificationKind::Warning,
            message,
            cx,
        );
        cx.notify();
        true
    }

    pub(in crate::features) fn apply_keybinding_search(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.settings.set_keybinding_search(text);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{
        Context, Entity, IntoElement, KeyBinding, Render, TestAppContext, Window, actions, div,
        prelude::*,
    };
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_store::StoreDomain;

    use crate::features::NyaTermApp;
    use crate::features::settings::KeybindingRecordingMode;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::models::NavItem;
    use crate::shortcuts::{SHORTCUT_REGISTRY, ShortcutId};

    actions!(keybinding_recording_tests, [BoundToCtrlW]);

    struct RecorderHost {
        app: Entity<NyaTermApp>,
        fired: Rc<Cell<usize>>,
    }

    impl Render for RecorderHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let fired = self.fired.clone();
            let app = self.app.clone();
            div()
                .size_full()
                .track_focus(self.app.read(cx).settings.keybinding_focus())
                .on_action(move |_: &BoundToCtrlW, _, _| fired.set(fired.get() + 1))
                .on_key_down(move |event, _, cx| {
                    app.update(cx, |app, cx| app.handle_keybinding_key_down(event, cx));
                })
        }
    }

    /// GPUI runs keymap actions before key listeners, so recording a shortcut that
    /// is already bound (e.g. Ctrl+W closing the settings window) used to fire the
    /// bound action instead of being captured.
    #[test]
    fn recording_captures_a_shortcut_that_is_already_bound() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-keybinding-recording");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        cx.update(|cx| cx.bind_keys([KeyBinding::new("ctrl-w", BoundToCtrlW, None)]));
        let fired = Rc::new(Cell::new(0usize));
        let host_fired = fired.clone();
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
            let host = cx.new(|_| RecorderHost {
                app: host_app,
                fired: host_fired,
            });
            nyaterm_ui::nya_root(host, window, cx)
        });
        let handle = cx.update(|window, _| window.window_handle().downcast().unwrap());
        app.update(cx, |app, cx| {
            app.shell.remember_main_window(handle);
            app.ensure_shortcut_interceptor(cx);
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            app.update(cx, |app, cx| {
                app.start_keybinding_recording(
                    ShortcutId::CloseTab,
                    KeybindingRecordingMode::Replace,
                    window,
                    cx,
                );
            });
        });
        cx.run_until_parked();

        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();

        assert_eq!(
            fired.get(),
            0,
            "the bound action must not run while recording"
        );
        app.read_with(cx, |app, _| {
            assert!(app.settings.keybinding_recording().is_some());
            assert_eq!(
                app.settings
                    .pending_keybinding()
                    .map(|binding| binding.canonical()),
                Some("ctrl+w".to_string())
            );
        });
    }

    #[test]
    fn confirming_empty_recording_disables_shortcut_and_persists_on_apply() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-disable-shortcut");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let shortcut = ShortcutId::SwitchToTab;
        let default_display = app.read_with(&cx, |app, _| {
            app.display_shortcut_for(shortcut.as_str(), "Ctrl+1")
        });
        assert!(!default_display.is_empty());
        app.update(&mut cx, |app, cx| {
            app.open_page(NavItem::Settings, cx);

            app.settings
                .begin_keybinding_recording(shortcut, KeybindingRecordingMode::Replace);
            app.record_keybinding_keystroke(&gpui::Keystroke::parse("ctrl-2").unwrap(), cx);
            app.confirm_keybinding_recording(cx);
            assert_eq!(
                app.settings.keybinding_recording().unwrap().shortcut_id,
                shortcut
            );
            assert!(
                !app.settings
                    .summary()
                    .keybindings
                    .contains_key(shortcut.as_str())
            );
            app.cancel_keybinding_recording(cx);

            app.settings
                .begin_keybinding_recording(shortcut, KeybindingRecordingMode::Replace);
            app.confirm_keybinding_recording(cx);
            assert!(app.settings.keybinding_recording().is_none());
            assert_eq!(app.settings.summary().keybindings[shortcut.as_str()], "");
            assert!(
                app.display_shortcut_for(shortcut.as_str(), "Ctrl+1")
                    .is_empty()
            );
            assert!(app.settings_draft_dirty());
            app.apply_settings_draft(false, cx);
        });
        cx.run_until_parked();
        app.update(&mut cx, |app, cx| {
            let stored = app
                .store_blocking_client()
                .request_fn(StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap();
            assert_eq!(stored.keybindings[shortcut.as_str()], "");

            app.reset_keybinding(shortcut, cx);
            assert!(
                !app.settings
                    .summary()
                    .keybindings
                    .contains_key(shortcut.as_str())
            );
            assert_eq!(
                app.display_shortcut_for(shortcut.as_str(), "Ctrl+1"),
                default_display
            );
        });
    }

    #[test]
    fn editing_one_default_paste_shortcut_does_not_reclaim_another_actions_key() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-edit-paste-shortcut");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let paste = ShortcutId::TerminalPaste;
        let find = ShortcutId::TerminalFind;
        let defaults = paste.definition().default_binding();
        let primary = defaults.chords()[0].keystroke();
        app.update(&mut cx, |app, cx| {
            app.open_page(NavItem::Settings, cx);
            app.settings
                .begin_keybinding_recording(paste, KeybindingRecordingMode::Replace);
            app.confirm_keybinding_recording(cx);
            app.settings
                .begin_keybinding_recording(find, KeybindingRecordingMode::Append);
            app.record_keybinding_keystroke(&gpui::Keystroke::parse("shift-insert").unwrap(), cx);
            app.confirm_keybinding_recording(cx);
            app.settings
                .begin_keybinding_recording(paste, KeybindingRecordingMode::Replace);
            app.record_keybinding_keystroke(primary, cx);
            app.confirm_keybinding_recording(cx);
            let bindings = app.settings.summary().keybindings.clone();
            assert_eq!(
                bindings[paste.as_str()],
                crate::shortcuts::keystroke_to_hotkey_string(primary).unwrap()
            );
            assert_eq!(
                bindings[find.as_str()],
                format!("{},shift+insert", find.definition().default_keys())
            );
            let resolved = crate::shortcuts::ResolvedKeymap::resolve(&bindings);
            assert!(resolved.diagnostics.is_empty());

            app.reset_keybinding(paste, cx);
            assert_eq!(app.settings.summary().keybindings, bindings);
            app.reset_keybinding(find, cx);
            app.reset_keybinding(paste, cx);
            assert!(
                !app.settings
                    .summary()
                    .keybindings
                    .contains_key(paste.as_str())
            );
        });
    }

    #[test]
    fn appending_ctrl_v_keeps_paste_defaults_and_persists_on_apply() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-append-paste-shortcut");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let shortcut = ShortcutId::TerminalPaste;
        let paste_defaults = SHORTCUT_REGISTRY
            .iter()
            .find(|item| item.id == shortcut)
            .unwrap()
            .default_keys();
        let find_binding = SHORTCUT_REGISTRY
            .iter()
            .find(|item| item.id == ShortcutId::TerminalFind)
            .unwrap()
            .default_binding();
        let ctrl_v = gpui::Keystroke::parse("ctrl-v").unwrap();
        let expected = format!("{paste_defaults},ctrl+v");

        app.update(&mut cx, |app, cx| {
            app.open_page(NavItem::Settings, cx);
            app.settings
                .begin_keybinding_recording(shortcut, KeybindingRecordingMode::Append);
            app.confirm_keybinding_recording(cx);
            assert!(!app.settings_draft_dirty());
            assert_eq!(
                app.settings.keybinding_recording().unwrap().mode,
                KeybindingRecordingMode::Append
            );

            app.record_keybinding_keystroke(&ctrl_v, cx);
            app.confirm_keybinding_recording(cx);
            assert_eq!(
                app.settings.summary().keybindings[shortcut.as_str()],
                expected
            );
            assert!(app.settings.keybinding_recording().is_none());

            app.settings
                .begin_keybinding_recording(shortcut, KeybindingRecordingMode::Append);
            app.record_keybinding_keystroke(&ctrl_v, cx);
            app.confirm_keybinding_recording(cx);
            assert_eq!(
                app.settings.summary().keybindings[shortcut.as_str()],
                expected
            );
            assert!(app.settings.keybinding_recording().is_none());

            app.settings
                .begin_keybinding_recording(shortcut, KeybindingRecordingMode::Append);
            app.record_keybinding_keystroke(find_binding.chords()[0].keystroke(), cx);
            app.confirm_keybinding_recording(cx);
            assert_eq!(
                app.settings.summary().keybindings[shortcut.as_str()],
                expected
            );
            assert!(app.settings.keybinding_recording().is_some());
            app.cancel_keybinding_recording(cx);
            app.apply_settings_draft(false, cx);
        });
        cx.run_until_parked();
        let stored = app.read_with(&cx, |app, _| {
            app.store_blocking_client()
                .request_fn(StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
        });
        assert_eq!(stored.keybindings[shortcut.as_str()], expected);
    }

    /// Mirrors the shortcuts panel: a container that forwards key down to
    /// `handle_keybinding_key_down`, followed by a listener standing in for the
    /// focused search input. While idle, a plain key must keep propagating so
    /// characters reach the input; only an active recording may consume it.
    struct PassthroughHost {
        app: Entity<NyaTermApp>,
        reached_input: Rc<Cell<usize>>,
    }

    impl Render for PassthroughHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let app = self.app.clone();
            let reached_input = self.reached_input.clone();
            div()
                .size_full()
                .id("passthrough-host")
                .track_focus(self.app.read(cx).settings.keybinding_focus())
                .on_key_down(move |event, _, cx| {
                    app.update(cx, |app, cx| app.handle_keybinding_key_down(event, cx));
                })
                .on_key_down(move |_, _, _| {
                    reached_input.set(reached_input.get() + 1);
                })
        }
    }

    #[test]
    fn plain_keys_keep_propagating_when_not_recording() {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = TestTempDir::new("nyaterm-keybinding-passthrough");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let reached_input = Rc::new(Cell::new(0usize));
        let host_reached = reached_input.clone();
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
            let host = cx.new(|_| PassthroughHost {
                app: host_app,
                reached_input: host_reached,
            });
            nyaterm_ui::nya_root(host, window, cx)
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            let focus = app.read(cx).settings.keybinding_focus().clone();
            window.focus(&focus, cx);
        });
        cx.run_until_parked();

        cx.simulate_keystrokes("a");
        cx.run_until_parked();

        assert_eq!(
            reached_input.get(),
            1,
            "ordinary keys must reach the focused input while no shortcut is recording"
        );
        app.read_with(cx, |app, _| {
            assert!(app.settings.keybinding_recording().is_none());
        });
    }
}
