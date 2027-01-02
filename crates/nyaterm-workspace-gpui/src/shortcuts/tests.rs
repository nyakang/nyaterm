use gpui::{KeyBinding, KeyContext, Keymap};
use nyaterm_ui::NyaPaste;

use super::actions::{
    OpenSettings, RenameFile, SwitchToTab, TerminalCopy, TerminalPaste, ToggleRdpFullscreen,
};
use super::binding::ShortcutBinding;
use super::gpui_keymap::gpui_bindings;
use super::registry::{
    FILE_EXPLORER_KEY_CONTEXT, MODAL_KEY_CONTEXT, RDP_FULLSCREEN_KEY_CONTEXT,
    SCREEN_LOCKED_KEY_CONTEXT, SHORTCUT_REGISTRY, ShortcutId, ShortcutPlatform, ShortcutScope,
    WORKSPACE_KEY_CONTEXT,
};
use super::resolution::{
    ResolvedKeymap, ShortcutDiagnosticKind, ShortcutInvocation, append_shortcut_binding,
    conflicting_shortcut, reset_known_overrides, resolve_invocation, shortcut_keys_for,
};
use std::collections::{HashMap, HashSet};

#[test]
fn registry_is_complete_unique_and_has_valid_platform_defaults() {
    assert_eq!(SHORTCUT_REGISTRY.len(), 55);
    let mut ids = HashSet::new();
    for definition in SHORTCUT_REGISTRY {
        assert!(ids.insert(definition.id));
        assert_eq!(definition.action, definition.id);
        assert_eq!(
            definition.default_binding().chords().is_empty(),
            matches!(
                definition.id,
                ShortcutId::NextTerminalGroup
                    | ShortcutId::PreviousTerminalGroup
                    | ShortcutId::SetStandardLayout
                    | ShortcutId::SetCompactLayout
                    | ShortcutId::SetModernLayout
                    | ShortcutId::OpenAssets
                    | ShortcutId::OpenMonitoring
                    | ShortcutId::OpenLayoutMenu
            )
        );
        assert_eq!(
            ShortcutId::parse(definition.id.as_str()),
            Some(definition.id)
        );
    }
}

#[test]
fn rdp_fullscreen_shortcut_is_ctrl_shift_alt_f11() {
    let definition = SHORTCUT_REGISTRY
        .iter()
        .find(|definition| definition.id == ShortcutId::ToggleRdpFullscreen)
        .expect("RDP fullscreen shortcut is registered");
    assert_eq!(definition.id.as_str(), "view.toggleRdpFullscreen");
    let binding = definition.default_binding();
    let keystroke = binding.chords()[0].keystroke();
    assert_eq!(keystroke.key, "f11");
    assert!(keystroke.modifiers.control);
    assert!(keystroke.modifiers.shift);
    assert!(keystroke.modifiers.alt);
}

#[gpui::test]
fn detached_fullscreen_keymap_honors_overrides_and_keeps_workspace_shortcuts_out(
    cx: &mut gpui::TestAppContext,
) {
    let contexts = [
        KeyContext::parse(RDP_FULLSCREEN_KEY_CONTEXT).unwrap(),
        KeyContext::parse("RemoteDesktop").unwrap(),
    ];
    for (value, active_key) in [
        (None, Some("ctrl-shift-alt-f11")),
        (Some("ctrl+alt+f10"), Some("ctrl-alt-f10")),
        (Some(""), None),
        // TerminalPaste already owns Shift+Insert on every platform. A conflicting
        // import must not become an exit shortcut in the detached host either.
        (Some("shift+insert"), None),
    ] {
        let overrides = value.map_or_else(HashMap::new, |value| {
            HashMap::from([(
                ShortcutId::ToggleRdpFullscreen.as_str().into(),
                value.into(),
            )])
        });
        let resolved = ResolvedKeymap::resolve(&overrides);
        let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
        for key in [
            "ctrl-shift-alt-f11",
            "ctrl-alt-f10",
            "shift-insert",
            "ctrl-shift-t",
        ] {
            let key_stroke = [gpui::Keystroke::parse(key).unwrap()];
            let (bindings, pending) = keymap.bindings_for_input(&key_stroke, &contexts);
            assert!(!pending);
            if Some(key) == active_key {
                assert_eq!(bindings.len(), 1);
                assert!(bindings[0].action().partial_eq(&ToggleRdpFullscreen));
                for blocked in ["Dialog", MODAL_KEY_CONTEXT, SCREEN_LOCKED_KEY_CONTEXT] {
                    let mut blocked_contexts = contexts.to_vec();
                    blocked_contexts.push(KeyContext::parse(blocked).unwrap());
                    assert!(
                        keymap
                            .bindings_for_input(&key_stroke, &blocked_contexts)
                            .0
                            .is_empty()
                    );
                }
                assert!(
                    keymap
                        .bindings_for_input(
                            &key_stroke,
                            &[KeyContext::parse("ChildWindow").unwrap()],
                        )
                        .0
                        .is_empty()
                );
            } else {
                assert!(bindings.is_empty(), "unexpected binding for {key}");
            }
        }
    }
}

#[gpui::test]
fn file_transfer_shortcuts_are_scoped_and_can_be_rebound(cx: &mut gpui::TestAppContext) {
    let file_contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse(FILE_EXPLORER_KEY_CONTEXT).unwrap(),
    ];
    let terminal_contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];
    for (id, default_key, custom_key) in [
        (ShortcutId::UploadFile, "f3", "ctrl-alt-f3"),
        (ShortcutId::DownloadFiles, "f4", "ctrl-alt-f4"),
    ] {
        for overridden in [false, true] {
            let overrides = if overridden {
                HashMap::from([(id.as_str().to_string(), custom_key.replace('-', "+"))])
            } else {
                HashMap::new()
            };
            let resolved = ResolvedKeymap::resolve(&overrides);
            let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
            let key =
                gpui::Keystroke::parse(if overridden { custom_key } else { default_key }).unwrap();
            assert_eq!(
                resolve_invocation(&resolved, &key, &file_contexts),
                Some(ShortcutInvocation {
                    id,
                    tab_index: None
                })
            );
            let (actions, pending) =
                keymap.bindings_for_input(std::slice::from_ref(&key), &file_contexts);
            assert!(!pending);
            assert_eq!(actions.len(), 1);
            let expected: &dyn gpui::Action = match id {
                ShortcutId::UploadFile => &super::UploadFile,
                ShortcutId::DownloadFiles => &super::DownloadFiles,
                _ => unreachable!(),
            };
            assert!(actions[0].action().partial_eq(expected));
            assert_eq!(
                resolve_invocation(&resolved, &key, &terminal_contexts),
                None
            );
            assert!(
                keymap
                    .bindings_for_input(std::slice::from_ref(&key), &terminal_contexts)
                    .0
                    .is_empty()
            );
            if overridden {
                let old_key = gpui::Keystroke::parse(default_key).unwrap();
                assert_eq!(
                    resolve_invocation(&resolved, &old_key, &file_contexts),
                    None
                );
                assert!(
                    keymap
                        .bindings_for_input(&[old_key], &file_contexts)
                        .0
                        .is_empty()
                );
            }
        }
    }
}

#[test]
fn aliases_and_punctuation_round_trip_to_canonical_format() {
    let cases = [
        ("Control+Shift+C", "ctrl+shift+c"),
        ("Cmd+Shift+C", "meta+shift+c"),
        ("Win+R", "meta+r"),
        ("Super+R", "meta+r"),
        ("Shift+Insert", "shift+insert"),
        ("Ctrl+comma", "ctrl+comma"),
        ("Ctrl+backquote", "ctrl+backquote"),
        ("Ctrl+=", "ctrl+equal"),
        ("F2", "f2"),
        ("Option+R", "alt+r"),
        ("Ctrl+Return", "ctrl+enter"),
    ];
    for (source, canonical) in cases {
        let parsed = ShortcutBinding::parse(source).unwrap();
        assert_eq!(parsed.canonical(), canonical, "{source}");
        assert_eq!(
            ShortcutBinding::parse(canonical).unwrap().canonical(),
            canonical
        );
    }
}

#[test]
fn platform_defaults_do_not_mix_ctrl_and_meta() {
    for definition in SHORTCUT_REGISTRY {
        for platform in [ShortcutPlatform::Windows, ShortcutPlatform::Linux] {
            let binding = definition.default_binding_for(platform);
            assert!(
                binding
                    .chords()
                    .iter()
                    .all(|chord| !chord.keystroke().modifiers.platform),
                "{}",
                definition.id.as_str()
            );
        }
        let mac = definition.default_binding_for(ShortcutPlatform::MacOs);
        assert!(
            matches!(
                definition.id,
                ShortcutId::ToggleNativeFullscreen | ShortcutId::ToggleRdpFullscreen
            ) || mac
                .chords()
                .iter()
                .all(|chord| !chord.keystroke().modifiers.control),
            "{}",
            definition.id.as_str()
        );
    }
}

#[test]
fn tauri_aligned_defaults_are_platform_specific() {
    let recording = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::ToggleRecording)
        .unwrap();
    assert_eq!(
        recording
            .default_binding_for(ShortcutPlatform::Windows)
            .canonical(),
        "ctrl+alt+r"
    );
    let close = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::CloseTab)
        .unwrap();
    assert_eq!(
        close
            .default_binding_for(ShortcutPlatform::MacOs)
            .canonical(),
        "meta+w,meta+shift+w"
    );
}

#[test]
fn invalid_override_disables_and_conflicts_keep_registry_first() {
    let new_session_binding = SHORTCUT_REGISTRY
        .iter()
        .find(|definition| definition.id == ShortcutId::NewSession)
        .expect("new session shortcut must be registered")
        .default_keys();
    let mut overrides = HashMap::new();
    overrides.insert("terminal.find".to_string(), "ctrl".to_string());
    overrides.insert("tab.close".to_string(), new_session_binding);
    let resolved = ResolvedKeymap::resolve(&overrides);
    assert!(matches!(
        resolved.diagnostic(ShortcutId::TerminalFind),
        Some(ShortcutDiagnosticKind::Invalid(_))
    ));
    assert!(matches!(
        resolved.diagnostic(ShortcutId::CloseTab),
        Some(ShortcutDiagnosticKind::Conflict(ShortcutId::NewSession))
    ));
    assert!(!resolved.shortcuts.iter().any(|item| {
        matches!(
            item.definition.id,
            ShortcutId::TerminalFind | ShortcutId::CloseTab
        )
    }));
}

#[gpui::test]
fn empty_overrides_release_copy_alternatives_and_indexed_tab_bindings(
    cx: &mut gpui::TestAppContext,
) {
    let defaults = ResolvedKeymap::resolve(&HashMap::new());
    let default_copy = defaults
        .shortcuts
        .iter()
        .find(|item| item.definition.id == ShortcutId::TerminalCopy)
        .unwrap();
    let overrides = HashMap::from([
        (ShortcutId::TerminalCopy.as_str().into(), String::new()),
        (ShortcutId::SwitchToTab.as_str().into(), String::new()),
    ]);
    let resolved = ResolvedKeymap::resolve(&overrides);
    for id in [ShortcutId::TerminalCopy, ShortcutId::SwitchToTab] {
        assert_eq!(resolved.diagnostic(id), None);
        assert!(
            !resolved
                .shortcuts
                .iter()
                .any(|item| item.definition.id == id)
        );
        assert_eq!(
            shortcut_keys_for(id.as_str(), &overrides).as_deref(),
            Some("")
        );
    }

    let bindings = cx.update(|cx| gpui_bindings(&resolved, cx));
    assert!(bindings.iter().all(|binding| {
        !binding.action().partial_eq(&TerminalCopy)
            && !binding.action().as_any().is::<SwitchToTab>()
    }));
    let contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];
    for chord in default_copy.binding.chords() {
        assert_eq!(
            resolve_invocation(&resolved, chord.keystroke(), &contexts),
            None
        );
    }
    assert_eq!(
        conflicting_shortcut(&default_copy.binding, ShortcutId::TerminalPaste, &overrides),
        None
    );
}

#[test]
fn scope_overlap_keeps_mutually_exclusive_contexts_separate() {
    assert!(ShortcutScope::Global.overlaps(ShortcutScope::Modal));
    assert!(ShortcutScope::Workspace.overlaps(ShortcutScope::Terminal));
    assert!(ShortcutScope::Workspace.overlaps(ShortcutScope::TextInput));
    assert!(!ShortcutScope::Terminal.overlaps(ShortcutScope::FileExplorer));
    assert!(!ShortcutScope::Modal.overlaps(ShortcutScope::Workspace));
}

#[gpui::test]
fn indexed_tab_binding_expands_one_template_to_nine_actions(cx: &mut gpui::TestAppContext) {
    let resolved = ResolvedKeymap::resolve(&HashMap::new());
    let bindings = cx.update(|cx| gpui_bindings(&resolved, cx));
    let indexed = bindings
        .iter()
        .filter(|binding| binding.action().as_any().is::<SwitchToTab>())
        .collect::<Vec<_>>();
    assert_eq!(indexed.len(), 9);
    assert_eq!(
        indexed[8]
            .action()
            .as_any()
            .downcast_ref::<SwitchToTab>()
            .unwrap()
            .index,
        9
    );
}

#[test]
fn platform_defaults_resolve_without_overlapping_shortcuts() {
    for platform in [
        ShortcutPlatform::Windows,
        ShortcutPlatform::Linux,
        ShortcutPlatform::MacOs,
    ] {
        let defaults = SHORTCUT_REGISTRY
            .iter()
            .map(|item| {
                (
                    item.id.as_str().to_owned(),
                    item.default_binding_for(platform).canonical(),
                )
            })
            .collect();
        let resolved = ResolvedKeymap::resolve(&defaults);
        assert!(
            resolved.diagnostics.is_empty(),
            "{platform:?}: {:?}",
            resolved.diagnostics
        );
    }
}

#[test]
fn new_clear_all_default_yields_to_saved_workspace_shortcuts() {
    let clear = ShortcutId::TerminalClearAll;
    let custom = ShortcutId::OpenSettings;
    let binding = clear.definition().default_binding();
    let overrides = HashMap::from([(custom.as_str().to_owned(), binding.canonical())]);
    let resolved = ResolvedKeymap::resolve(&overrides);
    let contexts = [KeyContext::parse("Terminal").unwrap()];
    assert_eq!(
        resolved.diagnostic(clear),
        Some(&ShortcutDiagnosticKind::Conflict(custom))
    );
    assert_eq!(
        resolve_invocation(&resolved, binding.chords()[0].keystroke(), &contexts)
            .unwrap()
            .id,
        custom
    );
}

#[test]
fn clear_all_and_lock_screen_accept_alternatives_and_keep_their_defaults() {
    let mut overrides = HashMap::new();
    let cases = [
        (ShortcutId::TerminalClearAll, "ctrl+alt+f8"),
        (ShortcutId::LockScreen, "ctrl+alt+f9"),
    ];
    for (id, keys) in cases {
        let extra = ShortcutBinding::parse(keys).unwrap();
        let binding = append_shortcut_binding(id, &extra, &overrides)
            .unwrap()
            .unwrap();
        assert_eq!(conflicting_shortcut(&binding, id, &overrides), None);
        overrides.insert(id.as_str().to_owned(), binding.canonical());
    }
    let resolved = ResolvedKeymap::resolve(&overrides);
    let contexts = [KeyContext::parse("Terminal").unwrap()];
    for (id, keys) in cases {
        let default = id.definition().default_binding();
        let extra = ShortcutBinding::parse(keys).unwrap();
        for chord in default.chords().iter().chain(extra.chords()) {
            assert_eq!(
                resolve_invocation(&resolved, chord.keystroke(), &contexts)
                    .unwrap()
                    .id,
                id
            );
        }
    }
}

#[test]
fn appending_shortcut_preserves_custom_and_disabled_overrides() {
    let id = ShortcutId::TerminalPaste;
    let addition = ShortcutBinding::parse("shift+insert").unwrap();
    for (previous, expected) in [
        ("ctrl+v", Some("ctrl+v,shift+insert")),
        ("", Some("shift+insert")),
        ("shift+insert", None),
    ] {
        let overrides = HashMap::from([(id.as_str().into(), previous.into())]);
        let appended = append_shortcut_binding(id, &addition, &overrides).unwrap();
        assert_eq!(
            appended.as_ref().map(ShortcutBinding::canonical).as_deref(),
            expected
        );
    }
    let invalid = HashMap::from([(id.as_str().into(), "ctrl".into())]);
    assert!(append_shortcut_binding(id, &addition, &invalid).is_err());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn appending_terminal_copy_does_not_persist_the_runtime_fallback() {
    let id = ShortcutId::TerminalCopy;
    let overrides = HashMap::from([(id.as_str().into(), "ctrl+alt+c".into())]);
    let fallback = ShortcutBinding::parse("ctrl+insert").unwrap();
    assert_eq!(
        append_shortcut_binding(id, &fallback, &overrides).unwrap(),
        None
    );

    let new_keys = ShortcutBinding::parse("ctrl+alt+f8").unwrap();
    let appended = append_shortcut_binding(id, &new_keys, &overrides)
        .unwrap()
        .unwrap();
    assert_eq!(appended.canonical(), "ctrl+alt+c,ctrl+alt+f8");
}

#[test]
fn unknown_overrides_survive_resolution_and_reset_all() {
    let mut overrides = HashMap::from([
        ("terminal.copy".to_string(), "ctrl".to_string()),
        ("plugin.futureAction".to_string(), " win+Q ".to_string()),
    ]);
    let resolved = ResolvedKeymap::resolve(&overrides);
    assert!(matches!(
        resolved.diagnostic(ShortcutId::TerminalCopy),
        Some(ShortcutDiagnosticKind::Invalid(_))
    ));
    assert_eq!(overrides["terminal.copy"], "ctrl");
    reset_known_overrides(&mut overrides);
    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides["plugin.futureAction"], " win+Q ");
}

#[gpui::test]
fn gpui_contexts_dispatch_local_actions_and_allow_workspace_in_inputs(
    cx: &mut gpui::TestAppContext,
) {
    let resolved = ResolvedKeymap::resolve(&HashMap::new());
    let mut keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));

    let terminal_copy = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::TerminalCopy)
        .unwrap()
        .default_binding()
        .chords()[0]
        .keystroke()
        .clone();
    let terminal_contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];
    let (actions, pending) = keymap.bindings_for_input(&[terminal_copy], &terminal_contexts);
    assert!(!pending);
    assert!(actions[0].action().partial_eq(&TerminalCopy));

    let open_settings = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::OpenSettings)
        .unwrap()
        .default_binding()
        .chords()[0]
        .keystroke()
        .clone();
    let workspace = [KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap()];
    assert!(
        keymap
            .bindings_for_input(std::slice::from_ref(&open_settings), &workspace)
            .0[0]
            .action()
            .partial_eq(&OpenSettings)
    );
    let input = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Input").unwrap(),
    ];
    assert!(
        keymap.bindings_for_input(&[open_settings], &input).0[0]
            .action()
            .partial_eq(&OpenSettings)
    );

    let rename = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::RenameFile)
        .unwrap()
        .default_binding()
        .chords()[0]
        .keystroke()
        .clone();
    let file_contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse(FILE_EXPLORER_KEY_CONTEXT).unwrap(),
    ];
    assert!(
        keymap.bindings_for_input(&[rename], &file_contexts).0[0]
            .action()
            .partial_eq(&RenameFile)
    );

    // Keep the mutable binding in this test intentional: this also proves a
    // complete replacement remains possible without appending stale entries.
    keymap.clear();
    assert_eq!(keymap.bindings().len(), 0);
}

/// Windows terminals treat Ctrl+Insert as local copy. The terminal surface
/// forwards any key the keymap does not consume, so an unbound Ctrl+Insert
/// reaches the PTY as `CSI 2;5~`.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn ctrl_insert_copies_locally_without_displacing_existing_copy_chords(
    cx: &mut gpui::TestAppContext,
) {
    let resolved = ResolvedKeymap::resolve(&HashMap::new());
    let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
    let terminal_contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];

    let ctrl_insert = gpui::Keystroke::parse("ctrl-insert").unwrap();
    let (actions, pending) =
        keymap.bindings_for_input(std::slice::from_ref(&ctrl_insert), &terminal_contexts);
    assert!(!pending);
    assert!(actions[0].action().partial_eq(&TerminalCopy));
    assert_eq!(
        resolve_invocation(&resolved, &ctrl_insert, &terminal_contexts),
        Some(ShortcutInvocation {
            id: ShortcutId::TerminalCopy,
            tab_index: None,
        })
    );

    // Adding the Windows alternative must keep the existing chords bound.
    let ctrl_shift_c = gpui::Keystroke::parse("ctrl-shift-c").unwrap();
    let (actions, pending) =
        keymap.bindings_for_input(std::slice::from_ref(&ctrl_shift_c), &terminal_contexts);
    assert!(!pending);
    assert!(actions[0].action().partial_eq(&TerminalCopy));

    // Nested search inputs keep Ctrl+Insert for their own editing.
    let input_contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
        KeyContext::parse("Input").unwrap(),
    ];
    assert_eq!(
        resolve_invocation(&resolved, &ctrl_insert, &input_contexts),
        None
    );

    // A persisted override of terminal.copy replaces the default chords but
    // must not restore the PTY leak: Ctrl+Insert has to stay bound to copy.
    let overridden = ResolvedKeymap::resolve(&HashMap::from([(
        "terminal.copy".to_string(),
        "ctrl-shift-c".to_string(),
    )]));
    let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&overridden, cx)));
    let (actions, pending) =
        keymap.bindings_for_input(std::slice::from_ref(&ctrl_insert), &terminal_contexts);
    assert!(!pending);
    assert_eq!(actions.len(), 1);
    assert!(actions[0].action().partial_eq(&TerminalCopy));
    assert_eq!(
        resolve_invocation(&overridden, &ctrl_insert, &terminal_contexts),
        Some(ShortcutInvocation {
            id: ShortcutId::TerminalCopy,
            tab_index: None,
        })
    );
    assert_eq!(
        shortcut_keys_for(
            "terminal.copy",
            &HashMap::from([("terminal.copy".into(), "ctrl+shift+c".into())])
        )
        .as_deref(),
        Some("ctrl+shift+c,ctrl+insert")
    );
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn ctrl_insert_fallback_respects_resolved_scopes_and_conflicts(cx: &mut gpui::TestAppContext) {
    let chord = ShortcutBinding::parse("ctrl+insert").unwrap();
    let terminal_contexts = [
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];
    for (id, expected) in [
        (ShortcutId::RenameFile, ShortcutId::TerminalCopy),
        (ShortcutId::TerminalPaste, ShortcutId::TerminalPaste),
        (ShortcutId::OpenSettings, ShortcutId::OpenSettings),
    ] {
        let overrides = HashMap::from([
            ("terminal.copy".into(), "ctrl+shift+c".into()),
            (id.as_str().into(), "ctrl+insert".into()),
        ]);
        // The fallback must not make the settings editor reject an
        // otherwise valid assignment to another terminal/workspace action.
        assert_eq!(conflicting_shortcut(&chord, id, &overrides), None);
        let resolved = ResolvedKeymap::resolve(&overrides);
        assert_eq!(resolved.diagnostic(id), None);
        assert_eq!(resolved.diagnostic(ShortcutId::TerminalCopy), None);
        let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
        let (actions, pending) = keymap.bindings_for_input(
            std::slice::from_ref(chord.chords()[0].keystroke()),
            &terminal_contexts,
        );
        assert!(!pending);
        assert_eq!(actions.len(), 1, "{id:?}");
        let expected_action: &dyn gpui::Action = match expected {
            ShortcutId::TerminalCopy => &TerminalCopy,
            ShortcutId::TerminalPaste => &TerminalPaste,
            ShortcutId::OpenSettings => &OpenSettings,
            _ => unreachable!(),
        };
        assert!(actions[0].action().partial_eq(expected_action));
        assert_eq!(
            resolve_invocation(&resolved, chord.chords()[0].keystroke(), &terminal_contexts),
            Some(ShortcutInvocation {
                id: expected,
                tab_index: None,
            })
        );
        let displayed = shortcut_keys_for("terminal.copy", &overrides).unwrap();
        assert_eq!(
            ShortcutBinding::parse(&displayed)
                .unwrap()
                .contains(&chord.chords()[0]),
            expected == ShortcutId::TerminalCopy
        );
        if id == ShortcutId::RenameFile {
            let file_contexts = [
                KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
                KeyContext::parse(FILE_EXPLORER_KEY_CONTEXT).unwrap(),
            ];
            let (actions, _) = keymap.bindings_for_input(
                std::slice::from_ref(chord.chords()[0].keystroke()),
                &file_contexts,
            );
            assert_eq!(actions.len(), 1);
            assert!(actions[0].action().partial_eq(&RenameFile));
        }
    }

    // Rejected bindings must neither claim the fallback nor be revived.
    let overrides = HashMap::from([
        ("terminal.copy".into(), "ctrl+shift+c".into()),
        ("terminal.paste".into(), "ctrl+insert,ctrl+shift+c".into()),
    ]);
    let resolved = ResolvedKeymap::resolve(&overrides);
    assert_eq!(
        resolved.diagnostic(ShortcutId::TerminalPaste),
        Some(&ShortcutDiagnosticKind::Conflict(ShortcutId::TerminalCopy))
    );
    assert_eq!(
        resolve_invocation(&resolved, chord.chords()[0].keystroke(), &terminal_contexts)
            .unwrap()
            .id,
        ShortcutId::TerminalCopy
    );
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn ctrl_insert_fallback_preserves_input_and_modal_shortcuts(cx: &mut gpui::TestAppContext) {
    let overrides = HashMap::from([("terminal.copy".into(), "ctrl+alt+c".into())]);
    let resolved = ResolvedKeymap::resolve(&overrides);
    let mut bindings = vec![KeyBinding::new(
        "ctrl-insert",
        nyaterm_ui::NyaCopy,
        Some("Input"),
    )];
    bindings.extend(cx.update(|cx| gpui_bindings(&resolved, cx)));
    let keymap = Keymap::new(bindings);
    let chord = gpui::Keystroke::parse("ctrl-insert").unwrap();
    for nested in [
        "Input",
        "Dialog",
        MODAL_KEY_CONTEXT,
        SCREEN_LOCKED_KEY_CONTEXT,
    ] {
        let contexts = [
            KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
            KeyContext::parse("Terminal").unwrap(),
            KeyContext::parse(nested).unwrap(),
        ];
        assert_eq!(resolve_invocation(&resolved, &chord, &contexts), None);
        let (actions, pending) = keymap.bindings_for_input(std::slice::from_ref(&chord), &contexts);
        assert!(!pending);
        if nested == "Input" {
            assert_eq!(actions.len(), 1);
            assert!(actions[0].action().partial_eq(&nyaterm_ui::NyaCopy));
        } else {
            assert!(actions.is_empty(), "{nested} must suppress terminal copy");
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn ctrl_insert_fallback_keeps_invalid_override_diagnostics_and_matches_all_modifiers(
    cx: &mut gpui::TestAppContext,
) {
    for copy in ["ctrl", "ctrl+shift+c"] {
        let overrides = HashMap::from([
            ("terminal.copy".into(), copy.into()),
            ("terminal.paste".into(), "fn+ctrl+insert".into()),
        ]);
        let resolved = ResolvedKeymap::resolve(&overrides);
        let contexts = [
            KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
            KeyContext::parse("Terminal").unwrap(),
        ];
        let chord = gpui::Keystroke::parse("ctrl-insert").unwrap();
        let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
        let (actions, _) = keymap.bindings_for_input(std::slice::from_ref(&chord), &contexts);
        assert_eq!(actions.len(), 1);
        assert!(actions[0].action().partial_eq(&TerminalCopy));
        assert_eq!(
            resolve_invocation(&resolved, &chord, &contexts).unwrap().id,
            ShortcutId::TerminalCopy
        );
        if copy == "ctrl" {
            assert!(matches!(
                resolved.diagnostic(ShortcutId::TerminalCopy),
                Some(ShortcutDiagnosticKind::Invalid(_))
            ));
            assert_eq!(
                shortcut_keys_for("terminal.copy", &overrides).as_deref(),
                Some("ctrl")
            );
        }
    }
}

#[test]
fn copy_and_paste_defaults_match_each_platform() {
    for (platform, copy, paste) in [
        (
            ShortcutPlatform::Windows,
            "ctrl+insert,ctrl+shift+c",
            "ctrl+shift+v,shift+insert",
        ),
        (
            ShortcutPlatform::Linux,
            "ctrl+insert,ctrl+shift+c",
            "ctrl+shift+v,shift+insert",
        ),
        (
            ShortcutPlatform::MacOs,
            "meta+shift+c",
            "meta+shift+v,shift+insert",
        ),
    ] {
        for (id, expected) in [
            (ShortcutId::TerminalCopy, copy),
            (ShortcutId::TerminalPaste, paste),
        ] {
            assert_eq!(
                SHORTCUT_REGISTRY
                    .iter()
                    .find(|item| item.id == id)
                    .unwrap()
                    .default_binding_for(platform)
                    .canonical(),
                expected
            );
        }
    }
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn ctrl_insert_has_no_implicit_macos_copy_binding(cx: &mut gpui::TestAppContext) {
    for overrides in [
        HashMap::new(),
        HashMap::from([("terminal.copy".into(), "meta+alt+c".into())]),
    ] {
        let resolved = ResolvedKeymap::resolve(&overrides);
        let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
        let contexts = [
            KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
            KeyContext::parse("Terminal").unwrap(),
        ];
        let chord = gpui::Keystroke::parse("ctrl-insert").unwrap();
        assert!(
            keymap
                .bindings_for_input(std::slice::from_ref(&chord), &contexts)
                .0
                .is_empty()
        );
        assert_eq!(resolve_invocation(&resolved, &chord, &contexts), None);
    }
}

#[gpui::test]
fn ctrl_c_copy_fallback_is_exact_and_preserves_nested_input_bindings(
    cx: &mut gpui::TestAppContext,
) {
    use super::TerminalCopyOrInterrupt;
    let terminal_contexts = [
        KeyContext::parse("Root").unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];
    for source in [
        "ctrl+c",
        "ctrl+shift+c",
        "ctrl+alt+c",
        "meta+c",
        "fn+ctrl+c",
    ] {
        let resolved =
            ResolvedKeymap::resolve(&HashMap::from([("terminal.copy".into(), source.into())]));
        let chord = ShortcutBinding::parse(source).unwrap().chords()[0]
            .keystroke()
            .clone();
        let mut bindings = vec![
            KeyBinding::new("ctrl-c", nyaterm_ui::NyaCopy, Some("Root")),
            KeyBinding::new("ctrl-c", nyaterm_ui::NyaCopy, Some("Input")),
        ];
        bindings.extend(cx.update(|cx| gpui_bindings(&resolved, cx)));
        let keymap = Keymap::new(bindings);
        let (actions, pending) =
            keymap.bindings_for_input(std::slice::from_ref(&chord), &terminal_contexts);
        assert!(!pending);
        assert_eq!(actions.len(), 1);
        if source == "ctrl+c" {
            assert!(actions[0].action().partial_eq(&TerminalCopyOrInterrupt));
        } else {
            assert!(actions[0].action().partial_eq(&TerminalCopy));
            assert!(
                keymap
                    .bindings_for_input(
                        &[gpui::Keystroke::parse("ctrl-c").unwrap()],
                        &terminal_contexts
                    )
                    .0
                    .is_empty()
            );
        }
        let mut contexts = terminal_contexts.to_vec();
        contexts.push(KeyContext::parse("Input").unwrap());
        let (actions, _) =
            keymap.bindings_for_input(&[gpui::Keystroke::parse("ctrl-c").unwrap()], &contexts);
        assert!(actions[0].action().partial_eq(&nyaterm_ui::NyaCopy));
        assert!(
            actions
                .iter()
                .all(|binding| !binding.action().partial_eq(&TerminalCopyOrInterrupt))
        );
    }
}

#[test]
fn terminal_paste_override_yields_to_nested_search_input_in_interceptor() {
    let resolved = ResolvedKeymap::resolve(&HashMap::from([(
        "terminal.paste".to_string(),
        "ctrl+v".to_string(),
    )]));
    let paste = ShortcutBinding::parse("ctrl+v").unwrap().chords()[0]
        .keystroke()
        .clone();
    let mut contexts = vec![
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];
    assert_eq!(
        resolve_invocation(&resolved, &paste, &contexts),
        Some(ShortcutInvocation {
            id: ShortcutId::TerminalPaste,
            tab_index: None,
        })
    );

    contexts.push(KeyContext::parse("Input").unwrap());
    assert_eq!(resolve_invocation(&resolved, &paste, &contexts), None);
}

#[gpui::test]
fn terminal_paste_override_preserves_nested_input_paste_in_keymap(cx: &mut gpui::TestAppContext) {
    let resolved = ResolvedKeymap::resolve(&HashMap::from([(
        "terminal.paste".to_string(),
        "ctrl+v".to_string(),
    )]));
    let mut bindings = vec![KeyBinding::new("ctrl-v", NyaPaste, Some("Input"))];
    bindings.extend(cx.update(|cx| gpui_bindings(&resolved, cx)));
    let keymap = Keymap::new(bindings);
    let paste = ShortcutBinding::parse("ctrl+v").unwrap().chords()[0]
        .keystroke()
        .clone();
    let mut contexts = vec![
        KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap(),
        KeyContext::parse("Terminal").unwrap(),
    ];
    let (actions, pending) = keymap.bindings_for_input(std::slice::from_ref(&paste), &contexts);
    assert!(!pending);
    assert_eq!(actions.len(), 1);
    assert!(actions[0].action().partial_eq(&TerminalPaste));

    contexts.push(KeyContext::parse("Input").unwrap());
    let (actions, pending) = keymap.bindings_for_input(&[paste], &contexts);
    assert!(!pending);
    assert_eq!(actions.len(), 1);
    assert!(actions[0].action().partial_eq(&NyaPaste));
}

#[test]
fn invocation_resolution_uses_resolved_overrides_and_runtime_scope() {
    let mut overrides = HashMap::new();
    overrides.insert("tab.quickSwitch".to_string(), "ctrl+alt+k".to_string());
    let resolved = ResolvedKeymap::resolve(&overrides);
    let quick_switch = ShortcutBinding::parse("ctrl+alt+k").unwrap().chords()[0]
        .keystroke()
        .clone();
    let input = [KeyContext::parse("Input").unwrap()];
    assert_eq!(
        resolve_invocation(&resolved, &quick_switch, &input),
        Some(ShortcutInvocation {
            id: ShortcutId::QuickSwitch,
            tab_index: None,
        })
    );

    for blocked in ["Dialog", MODAL_KEY_CONTEXT, SCREEN_LOCKED_KEY_CONTEXT] {
        let contexts = [KeyContext::parse(blocked).unwrap()];
        assert_eq!(
            resolve_invocation(&resolved, &quick_switch, &contexts),
            None
        );
    }

    let old_default = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::QuickSwitch)
        .unwrap()
        .default_binding()
        .chords()[0]
        .keystroke()
        .clone();
    assert_eq!(resolve_invocation(&resolved, &old_default, &input), None);
}

#[test]
fn invocation_resolution_expands_tab_indices_and_keeps_local_scopes_local() {
    let resolved = ResolvedKeymap::resolve(&HashMap::new());
    let switch_template = resolved
        .shortcuts
        .iter()
        .find(|item| item.definition.id == ShortcutId::SwitchToTab)
        .unwrap()
        .binding
        .chords()[0]
        .with_key("9")
        .keystroke()
        .clone();
    assert_eq!(
        resolve_invocation(&resolved, &switch_template, &[]),
        Some(ShortcutInvocation {
            id: ShortcutId::SwitchToTab,
            tab_index: Some(9),
        })
    );

    let terminal_copy = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::TerminalCopy)
        .unwrap()
        .default_binding()
        .chords()[0]
        .keystroke()
        .clone();
    assert_eq!(resolve_invocation(&resolved, &terminal_copy, &[]), None);
    assert_eq!(
        resolve_invocation(
            &resolved,
            &terminal_copy,
            &[KeyContext::parse("Terminal").unwrap()],
        ),
        Some(ShortcutInvocation {
            id: ShortcutId::TerminalCopy,
            tab_index: None,
        })
    );

    let rename = SHORTCUT_REGISTRY
        .iter()
        .find(|item| item.id == ShortcutId::RenameFile)
        .unwrap()
        .default_binding()
        .chords()[0]
        .keystroke()
        .clone();
    assert_eq!(resolve_invocation(&resolved, &rename, &[]), None);
    assert_eq!(
        resolve_invocation(
            &resolved,
            &rename,
            &[KeyContext::parse(FILE_EXPLORER_KEY_CONTEXT).unwrap()],
        ),
        Some(ShortcutInvocation {
            id: ShortcutId::RenameFile,
            tab_index: None,
        })
    );
}

#[gpui::test]
fn workspace_focus_binding_is_configurable_and_does_not_run_in_modal_or_locked_contexts(
    cx: &mut gpui::TestAppContext,
) {
    let definition = SHORTCUT_REGISTRY
        .iter()
        .find(|definition| definition.id == ShortcutId::ToggleWorkspaceFocus)
        .unwrap();
    for platform in [
        ShortcutPlatform::Windows,
        ShortcutPlatform::Linux,
        ShortcutPlatform::MacOs,
    ] {
        let binding = definition.default_binding_for(platform);
        let key = binding.chords()[0].keystroke();
        assert_eq!(key.key, "enter");
        assert_eq!(
            key.modifiers,
            gpui::Modifiers {
                alt: true,
                ..Default::default()
            }
        );
    }
    let overrides = HashMap::from([
        (
            "view.toggleWorkspaceFocus".to_string(),
            "ctrl+alt+f9".to_string(),
        ),
        ("view.layoutCompact".to_string(), "ctrl+alt+f8".to_string()),
        ("view.layoutModern".to_string(), "ctrl+alt+f10".to_string()),
        ("view.openAssets".to_string(), "ctrl+alt+f5".to_string()),
        ("view.openMonitoring".to_string(), "ctrl+alt+f6".to_string()),
        ("view.openLayoutMenu".to_string(), "ctrl+alt+f7".to_string()),
    ]);
    let resolved = ResolvedKeymap::resolve(&overrides);
    let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
    let workspace = KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap();
    for (key, id) in [
        ("ctrl-alt-f9", ShortcutId::ToggleWorkspaceFocus),
        ("ctrl-alt-f8", ShortcutId::SetCompactLayout),
        ("ctrl-alt-f10", ShortcutId::SetModernLayout),
        ("ctrl-alt-f5", ShortcutId::OpenAssets),
        ("ctrl-alt-f6", ShortcutId::OpenMonitoring),
        ("ctrl-alt-f7", ShortcutId::OpenLayoutMenu),
    ] {
        let key = gpui::Keystroke::parse(key).unwrap();
        assert_eq!(
            resolve_invocation(&resolved, &key, std::slice::from_ref(&workspace)),
            Some(ShortcutInvocation {
                id,
                tab_index: None
            })
        );
        assert_eq!(
            keymap
                .bindings_for_input(std::slice::from_ref(&key), std::slice::from_ref(&workspace))
                .0
                .len(),
            1
        );
        for blocked in [MODAL_KEY_CONTEXT, SCREEN_LOCKED_KEY_CONTEXT] {
            let contexts = [workspace.clone(), KeyContext::parse(blocked).unwrap()];
            assert_eq!(resolve_invocation(&resolved, &key, &contexts), None);
            assert!(
                keymap
                    .bindings_for_input(std::slice::from_ref(&key), &contexts)
                    .0
                    .is_empty()
            );
        }
    }
}

#[test]
fn workspace_layout_bindings_report_conflicts_with_existing_workspace_actions() {
    let new_session_keys = SHORTCUT_REGISTRY
        .iter()
        .find(|definition| definition.id == ShortcutId::NewSession)
        .unwrap()
        .default_keys();
    for id in [
        ShortcutId::ToggleWorkspaceFocus,
        ShortcutId::SetStandardLayout,
        ShortcutId::SetCompactLayout,
        ShortcutId::SetModernLayout,
        ShortcutId::OpenAssets,
        ShortcutId::OpenMonitoring,
        ShortcutId::OpenLayoutMenu,
    ] {
        let resolved = ResolvedKeymap::resolve(&HashMap::from([(
            id.as_str().to_string(),
            new_session_keys.clone(),
        )]));
        assert!(matches!(
            resolved.diagnostic(id),
            Some(ShortcutDiagnosticKind::Conflict(ShortcutId::NewSession))
        ));
        assert!(
            !resolved
                .shortcuts
                .iter()
                .any(|shortcut| shortcut.definition.id == id)
        );
    }
}

#[gpui::test]
fn focus_alt_enter_yields_to_remote_input_and_preserves_custom_bindings(
    cx: &mut gpui::TestAppContext,
) {
    let workspace = KeyContext::parse(WORKSPACE_KEY_CONTEXT).unwrap();
    for custom in [false, true] {
        let overrides = if custom {
            HashMap::from([(
                ShortcutId::ToggleWorkspaceFocus.as_str().into(),
                "ctrl+alt+shift+f".into(),
            )])
        } else {
            HashMap::new()
        };
        let resolved = ResolvedKeymap::resolve(&overrides);
        assert!(
            resolved
                .diagnostic(ShortcutId::ToggleWorkspaceFocus)
                .is_none()
        );
        let keymap = Keymap::new(cx.update(|cx| gpui_bindings(&resolved, cx)));
        let key = gpui::Keystroke::parse(if custom {
            "ctrl-alt-shift-f"
        } else {
            "alt-enter"
        })
        .unwrap();
        for context in [
            "Terminal",
            "Input",
            "RemoteDesktop",
            "Dialog",
            MODAL_KEY_CONTEXT,
            SCREEN_LOCKED_KEY_CONTEXT,
        ] {
            let contexts = [workspace.clone(), KeyContext::parse(context).unwrap()];
            let allowed =
                matches!(context, "Terminal" | "Input") || (custom && context == "RemoteDesktop");
            assert_eq!(
                resolve_invocation(&resolved, &key, &contexts),
                allowed.then_some(ShortcutInvocation {
                    id: ShortcutId::ToggleWorkspaceFocus,
                    tab_index: None,
                }),
                "{custom}/{context}"
            );
            let (bindings, pending) =
                keymap.bindings_for_input(std::slice::from_ref(&key), &contexts);
            assert!(!pending);
            assert_eq!(bindings.len(), usize::from(allowed), "{custom}/{context}");
        }
        if custom {
            let alt_enter = gpui::Keystroke::parse("alt-enter").unwrap();
            assert_eq!(
                resolve_invocation(&resolved, &alt_enter, std::slice::from_ref(&workspace)),
                None
            );
            assert!(
                keymap
                    .bindings_for_input(&[alt_enter], std::slice::from_ref(&workspace))
                    .0
                    .is_empty()
            );
        }
    }
}

#[test]
fn indexed_invocations_match_only_exact_digits_and_keep_their_scope() {
    let map = ResolvedKeymap::resolve(&HashMap::new());
    let tabs = map
        .workspace_chords()
        .filter(|(_, action)| action.id == ShortcutId::SwitchToTab)
        .collect::<Vec<_>>();
    assert_eq!(tabs.len(), 9);
    for (key, action) in &tabs {
        assert_eq!(resolve_invocation(&map, key, &[]), Some(*action));
        assert_eq!(
            resolve_invocation(&map, key, &[KeyContext::parse("ScreenLocked").unwrap()]),
            None
        );
    }
    let mut event = tabs[0].0.clone();
    for key in ["01", "10", "0", "+1", "９"] {
        event.key = key.to_string();
        assert!(!matches!(
            resolve_invocation(&map, &event, &[]),
            Some(ShortcutInvocation {
                id: ShortcutId::SwitchToTab,
                ..
            })
        ));
    }
}

#[test]
fn canonical_event_keys_do_not_need_an_owned_copy() {
    use super::binding::normalize_key_name;
    use std::borrow::Cow;
    for key in ["a", "f12", "comma", "spacebar", "enter", "7"] {
        assert!(matches!(normalize_key_name(key), Cow::Borrowed(_)));
    }
    assert_eq!(normalize_key_name("  ReTuRn "), "enter");
}
