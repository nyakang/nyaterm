use std::collections::HashMap;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use gpui::{
    AppContext as _, Context, ElementInputHandler, Entity, EntityInputHandler, IntoElement,
    KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput, Render, TestAppContext, VisualTestContext,
    Window, canvas, div, prelude::*,
};
use nyaterm_transport::TelnetSessionConfig;

use crate::features::NyaTermApp;
use crate::features::settings::KeybindingRecordingMode;
use crate::features::terminal::TERMINAL_KEY_CONTEXT;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::shortcuts::{ShortcutId, WORKSPACE_KEY_CONTEXT, rebuild_keymap};
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct CharacterInputHost(Entity<NyaTermApp>);

impl Render for CharacterInputHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input_entity = self.0.clone();
        self.0.update(cx, |app, cx| {
            let focus = if app.settings.keybinding_recording().is_some() {
                app.settings.keybinding_focus().clone()
            } else {
                app.terminal.input.focus.clone()
            };
            let terminal = div()
                .size_full()
                .key_context(TERMINAL_KEY_CONTEXT)
                .track_focus(&focus)
                .on_key_down(cx.listener(|app, event, window, cx| {
                    app.handle_terminal_surface_key_down(event, window, cx);
                }))
                .on_key_up(cx.listener(|app, event: &KeyUpEvent, window, cx| {
                    app.send_terminal_key_release_event(
                        event,
                        super::terminal_capslock(window),
                        cx,
                    );
                }))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, input_entity),
                                cx,
                            );
                        },
                    )
                    .size_full(),
                );
            app.with_shortcut_action_handlers(
                div()
                    .id("character-input-root")
                    .size_full()
                    .key_context(WORKSPACE_KEY_CONTEXT)
                    .child(terminal),
                cx,
            )
        })
    }
}

fn with_character_input_host(
    run: impl FnOnce(&mut VisualTestContext, &Entity<NyaTermApp>, &[String], &mut [TcpStream]),
) {
    let dir = TestConfigDir::new("nyaterm-altgr-dispatch");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(nyaterm_ui::init_components);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "fixture");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (manager, ids) = cx.update_entity(&app, |app, _| {
        let manager = app.session.manager_handle();
        let metadata = app.session.metadata("fixture").unwrap().clone();
        app.sync_input.create_group();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let config = TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                raw_tcp: true,
                ..Default::default()
            };
            let info = manager.create_telnet_session(config.clone()).unwrap();
            let mut metadata = metadata.clone();
            metadata.launch_config = SessionLaunchConfig::Telnet(config);
            app.session.register_session_metadata(&info.id, metadata);
            app.terminal
                .seed_session_view(info.id.clone(), "".into(), "UTF-8");
            app.sync_input.toggle_selected_session(info.id.clone());
            ids.push(info.id);
        }
        app.session.select_active_session(&ids[0]);
        (manager, ids)
    });
    let mut peers: Vec<_> = (0..2)
        .map(|_| {
            let (peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            peer
        })
        .collect();
    cx.update(|cx| rebuild_keymap(&HashMap::new(), cx));
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|_| CharacterInputHost(app.clone()));
        nyaterm_ui::nya_root(host, window, cx)
    });
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.shell
                .remember_main_window(window.window_handle().downcast().unwrap());
            app.ensure_shortcut_interceptor(cx);
            window.focus(&app.terminal.input.focus, cx);
        });
        let _ = window.draw(cx);
    });
    run(vcx, &app, &ids, &mut peers);
    for id in ids {
        manager.close(&id).unwrap();
    }
}

fn character_event(chord: &'static str, text: Option<&str>) -> KeyDownEvent {
    let mut keystroke = Keystroke::parse(chord).unwrap();
    keystroke.key_char = text.map(str::to_owned);
    KeyDownEvent {
        keystroke,
        is_held: false,
        prefer_character_input: true,
    }
}

fn press(cx: &mut VisualTestContext, event: KeyDownEvent) -> bool {
    cx.update(|window, cx| {
        window
            .dispatch_event(PlatformInput::KeyDown(event), cx)
            .propagate
    })
}

fn commit(cx: &mut VisualTestContext, app: &Entity<NyaTermApp>, text: &str) {
    // Model the platform's native text/IME callback, independently of KeyDown.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.replace_text_in_range(None, text, window, cx)
        });
    });
}

const MACOS: gpui::PlatformInfo = gpui::PlatformInfo {
    os: gpui::OperatingSystem::Mac,
    target: gpui::PlatformTarget::Native,
};

#[test]
fn option_meta_reaches_plain_and_kitty_sessions_before_native_text_input() {
    use gpui::InputHandler as _;

    with_character_input_host(|cx, app, ids, peers| {
        cx.platform().set_platform_info(MACOS);
        let mut handler = ElementInputHandler::new(gpui::Bounds::default(), app.clone());
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                let protocol = &mut app
                    .terminal
                    .view
                    .views
                    .get_mut(&ids[0])
                    .unwrap()
                    .protocol_state;
                protocol.kitty_keyboard_report_all_keys_as_esc = true;
                protocol.kitty_keyboard_report_event_types = true;
                protocol.kitty_keyboard_report_alternate_keys = true;
                protocol.kitty_keyboard_report_associated_text = true;
            });
        });
        for (chord, text, plain, kitty) in [
            ("alt-c", "ç", "\x1bc", "\x1b[99;3:1;99u\x1b[99;3:3u"),
            (
                "alt-shift-c",
                "Ç",
                "\x1bC",
                "\x1b[99:67:99;4:1;67u\x1b[99:67:99;4:3u",
            ),
        ] {
            let mut event = character_event(chord, Some(text));
            event.prefer_character_input = false;
            cx.simulate_modifiers_change(event.keystroke.modifiers);
            cx.update(|window, cx| {
                // GPUI queries the handler before dispatching KeyDown on macOS.
                assert!(handler.prefers_ime_for_printable_keys(window, cx));
                app.update(cx, |app, _| app.settings.toggle_alt_as_meta());
                assert!(!handler.prefers_ime_for_printable_keys(window, cx));
            });
            assert!(!press(cx, event.clone()));
            cx.update(|window, cx| {
                window.dispatch_event(
                    PlatformInput::KeyUp(KeyUpEvent {
                        keystroke: event.keystroke,
                    }),
                    cx,
                );
            });
            cx.simulate_modifiers_change(gpui::Modifiers::default());
            cx.update(|window, cx| {
                assert!(handler.prefers_ime_for_printable_keys(window, cx));
                app.update(cx, |app, _| app.settings.toggle_alt_as_meta());
            });
            assert_wire(cx, app, &ids[..1], &mut peers[..1], kitty.as_bytes());
            assert_wire(cx, app, &ids[1..], &mut peers[1..], plain.as_bytes());
        }
    });
}

#[test]
fn option_layout_text_commits_once_without_kitty_releases_to_sync_peers() {
    with_character_input_host(|cx, app, ids, peers| {
        cx.platform().set_platform_info(MACOS);
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                let protocol = &mut app
                    .terminal
                    .view
                    .views
                    .get_mut(&ids[0])
                    .unwrap()
                    .protocol_state;
                protocol.kitty_keyboard_disambiguate = true;
                protocol.kitty_keyboard_report_event_types = true;
                protocol.kitty_keyboard_report_all_keys_as_esc = true;
                protocol.kitty_keyboard_report_associated_text = true;
            })
        });
        for (chord, text) in [
            ("alt-ò", "@"),
            ("alt-à", "#"),
            ("alt-è", "["),
            ("alt-+", "]"),
            ("alt-shift-è", "{"),
            ("alt-shift-+", "}"),
            ("alt-b", "∫"),
            ("alt-f", "ƒ"),
            ("alt-d", "∂"),
            ("alt--", "–"),
            ("alt-;", "…"),
        ] {
            let mut event = character_event(chord, Some(text));
            // AppKit does not set the Windows AltGr preference flag.
            event.prefer_character_input = false;
            cx.update(|_, cx| {
                app.update(cx, |app, _| {
                    for id in ids {
                        app.terminal
                            .view
                            .views
                            .get_mut(id)
                            .unwrap()
                            .pressed_keys
                            .insert(event.keystroke.key.clone());
                    }
                })
            });
            for held in [false, true] {
                event.is_held = held;
                assert!(press(cx, event.clone()), "{chord}");
                assert_wire(cx, app, ids, peers, b"");
                commit(cx, app, text);
                assert_wire(cx, app, ids, peers, text.as_bytes());
            }
            cx.update(|window, cx| {
                window.dispatch_event(
                    PlatformInput::KeyUp(KeyUpEvent {
                        keystroke: event.keystroke,
                    }),
                    cx,
                );
            });
            assert_wire(cx, app, ids, peers, b"");
        }
    });
}

#[test]
fn option_dead_key_waits_for_native_composition_and_meta_toggle_restores_shortcuts() {
    with_character_input_host(|cx, app, ids, peers| {
        cx.platform().set_platform_info(MACOS);
        for text in [None, Some(""), Some("´")] {
            let mut event = character_event("alt-e", text);
            event.prefer_character_input = false;
            assert!(press(cx, event));
            assert_wire(cx, app, ids, peers, b"");
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.replace_and_mark_text_in_range(None, "´", Some(1..1), window, cx);
                });
            });
            let mut next = character_event("e", Some("e"));
            next.prefer_character_input = false;
            assert!(press(cx, next));
            assert_wire(cx, app, ids, peers, b"");
            commit(cx, app, "é");
            assert_wire(cx, app, ids, peers, "é".as_bytes());
        }
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                let mut settings = app.settings.summary().clone();
                settings.interaction_alt_as_meta = true;
                app.settings.replace_summary(settings);
            });
        });
        for (chord, text, expected) in [
            ("alt-ò", Some("@"), "\x1bò"),
            ("alt-b", Some("∫"), "\x1bb"),
            ("alt-f", Some("ƒ"), "\x1bf"),
            ("alt-d", Some("∂"), "\x1bd"),
            ("alt-e", None, "\x1be"),
        ] {
            let mut event = character_event(chord, text);
            event.prefer_character_input = false;
            assert!(!press(cx, event));
            assert_wire(cx, app, ids, peers, expected.as_bytes());
        }
    });
}

fn assert_wire(
    cx: &mut VisualTestContext,
    app: &Entity<NyaTermApp>,
    ids: &[String],
    peers: &mut [TcpStream],
    expected: &[u8],
) {
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            for id in ids {
                app.write_session_protocol_response(id, b"END").unwrap();
            }
        });
    });
    let expected = [expected, b"END"].concat();
    for peer in peers {
        let mut actual = vec![0; expected.len()];
        peer.read_exact(&mut actual).unwrap();
        assert_eq!(actual, expected);
    }
}

#[test]
fn caps_lock_from_window_only_corrects_macos_text_and_kitty_events() {
    with_character_input_host(|cx, app, ids, peers| {
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                let protocol = &mut app
                    .terminal
                    .view
                    .views
                    .get_mut(&ids[0])
                    .unwrap()
                    .protocol_state;
                protocol.kitty_keyboard_report_all_keys_as_esc = true;
                protocol.kitty_keyboard_report_event_types = true;
                protocol.kitty_keyboard_report_associated_text = true;
            });
        });
        for on in [true, false] {
            cx.update(|window, cx| {
                window.dispatch_event(
                    PlatformInput::ModifiersChanged(gpui::ModifiersChangedEvent {
                        modifiers: gpui::Modifiers::default(),
                        capslock: gpui::Capslock { on },
                    }),
                    cx,
                );
                assert_eq!(window.capslock().on, on);
            });
            let mut event = character_event("a", Some("a"));
            event.prefer_character_input = false;
            assert!(!press(cx, event.clone()));
            cx.update(|window, cx| {
                window.dispatch_event(
                    PlatformInput::KeyUp(KeyUpEvent {
                        keystroke: event.keystroke,
                    }),
                    cx,
                );
            });
            let (kitty, plain): (&[u8], &[u8]) = if on && cfg!(target_os = "macos") {
                (b"\x1b[97;65:1;65u\x1b[97;65:3u", b"A")
            } else {
                (b"\x1b[97;1:1;97u\x1b[97;1:3u", b"a")
            };
            assert_wire(cx, app, &ids[..1], &mut peers[..1], kitty);
            assert_wire(cx, app, &ids[1..], &mut peers[1..], plain);
        }
    });
}

#[test]
fn altgr_commits_once_and_never_sends_physical_kitty_releases_to_sync_peers() {
    with_character_input_host(|cx, app, ids, peers| {
        // Exercise normal and Kitty sessions in the same synchronized group.
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                let protocol = &mut app
                    .terminal
                    .view
                    .views
                    .get_mut(&ids[0])
                    .unwrap()
                    .protocol_state;
                protocol.kitty_keyboard_disambiguate = true;
                protocol.kitty_keyboard_report_event_types = true;
                protocol.kitty_keyboard_report_all_keys_as_esc = true;
                protocol.kitty_keyboard_report_associated_text = true;
            })
        });
        for ch in "~#{[|\\^@]}€¤".chars() {
            let text = ch.to_string();
            for chord in ["ctrl-alt-e", "ctrl-alt-shift-e"] {
                let mut event = character_event(chord, Some(&text));
                // A prior physical press must not leak a release after text takeover.
                cx.update(|_, cx| {
                    app.update(cx, |app, _| {
                        for id in ids {
                            app.terminal
                                .view
                                .views
                                .get_mut(id)
                                .unwrap()
                                .pressed_keys
                                .insert(event.keystroke.key.clone());
                        }
                    })
                });
                for held in [false, true] {
                    event.is_held = held;
                    assert!(press(cx, event.clone()));
                    assert_wire(cx, app, ids, peers, b"");
                    commit(cx, app, &text);
                    assert_wire(cx, app, ids, peers, text.as_bytes());
                }
                cx.update(|window, cx| {
                    window.dispatch_event(
                        PlatformInput::KeyUp(KeyUpEvent {
                            keystroke: event.keystroke,
                        }),
                        cx,
                    );
                });
                assert_wire(cx, app, ids, peers, b"");
            }
        }
    });
}

#[test]
fn dead_keys_wait_for_composition_and_empty_character_events_do_not_bypass_encoding() {
    with_character_input_host(|cx, app, ids, peers| {
        assert!(press(cx, character_event("ctrl-alt-2", Some("~"))));
        assert_wire(cx, app, ids, peers, b"");
        assert!(press(cx, character_event("n", Some("ñ"))));
        commit(cx, app, "ñ");
        assert_wire(cx, app, ids, peers, "ñ".as_bytes());
        for text in [None, Some("")] {
            assert!(!press(cx, character_event("ctrl-c", text)));
            assert_wire(cx, app, ids, peers, &[3]);
        }
    });
}

#[test]
fn altgr_text_wins_over_shortcuts_but_real_ctrl_alt_shortcuts_and_recording_still_work() {
    with_character_input_host(|cx, app, ids, peers| {
        cx.update(|_, cx| {
            rebuild_keymap(
                &HashMap::from([("terminal.find".into(), "ctrl+alt+e".into())]),
                cx,
            )
        });
        let event = character_event("ctrl-alt-e", Some("€"));
        assert!(press(cx, event.clone()));
        assert!(!cx.update(|_, cx| app.read(cx).terminal.search.open));
        commit(cx, app, "€");
        assert_wire(cx, app, ids, peers, "€".as_bytes());
        let mut shortcut = event.clone();
        shortcut.prefer_character_input = false;
        assert!(!press(cx, shortcut));
        assert!(cx.update(|_, cx| app.read(cx).terminal.search.open));
        assert_wire(cx, app, ids, peers, b"");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.begin_keybinding_recording(
                    ShortcutId::TerminalFind,
                    KeybindingRecordingMode::Replace,
                );
                window.focus(app.settings.keybinding_focus(), cx);
                cx.notify();
            });
            let _ = window.draw(cx);
        });
        assert!(!press(cx, event));
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                assert_eq!(
                    app.settings.pending_keybinding().unwrap().canonical(),
                    "ctrl+alt+e"
                );
            })
        });
        assert_wire(cx, app, ids, peers, b"");
    });
}

#[test]
fn focus_alt_enter_restores_layout_without_sending_keys_to_terminal_or_sync_peers() {
    use nyaterm_core::models::workspace_layout::BaseLayoutMode;

    with_character_input_host(|cx, app, ids, peers| {
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                for id in ids {
                    let protocol = &mut app.terminal.view.views.get_mut(id).unwrap().protocol_state;
                    protocol.kitty_keyboard_disambiguate = true;
                    protocol.kitty_keyboard_report_event_types = true;
                }
            });
        });
        for mode in [BaseLayoutMode::Standard, BaseLayoutMode::Compact] {
            let before = cx.update(|window, cx| {
                let before = app.update(cx, |app, cx| {
                    app.set_workspace_layout_mode(mode.clone(), cx);
                    app.capture_workspace_ui_state()
                });
                let _ = window.draw(cx);
                before
            });
            for focused in [true, false] {
                let mut event = character_event("alt-enter", None);
                event.prefer_character_input = false;
                assert!(!press(cx, event.clone()));
                cx.update(|window, cx| {
                    window.dispatch_event(
                        PlatformInput::KeyUp(KeyUpEvent {
                            keystroke: event.keystroke,
                        }),
                        cx,
                    );
                    let _ = window.draw(cx);
                    let app = app.read(cx);
                    assert_eq!(app.workspace_focus_active(), focused);
                    assert_eq!(app.session.active_id(), Some(ids[0].as_str()));
                    assert!(app.terminal.input.focus.is_focused(window));
                    assert_eq!(app.capture_workspace_ui_state(), before);
                });
                assert_wire(cx, app, ids, peers, b"");
            }
        }
    });
}

#[test]
fn altgr_cannot_write_in_reading_mode_or_after_disconnect() {
    with_character_input_host(|cx, app, ids, peers| {
        cx.update(|_, cx| app.update(cx, |app, cx| app.toggle_terminal_local_mode(cx)));
        assert!(!press(cx, character_event("ctrl-alt-e", Some("€"))));
        commit(cx, app, "€");
        assert_wire(cx, app, ids, peers, b"");
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.exit_terminal_local_mode(cx);
                app.session.mark_session_disconnected(&ids[0]).unwrap();
            })
        });
        assert!(press(cx, character_event("ctrl-alt-e", Some("€"))));
        commit(cx, app, "€");
        assert_wire(cx, app, ids, peers, b"");
    });
}

#[test]
fn altgr_text_replaces_the_smart_selection_through_the_existing_editor() {
    use crate::models::{TerminalBufferCellPos, TerminalSelection};

    with_character_input_host(|cx, app, ids, peers| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                // Smart cursor editing is intentionally unavailable during fanout.
                app.sync_input.toggle_selected_enabled();
                // The TCP peer observes bytes for a shell session; Telnet itself
                // is not eligible for inferred shell-editing capabilities.
                let metadata = app.session.metadata("fixture").unwrap().clone();
                app.session.register_session_metadata(&ids[0], metadata);
                app.note_shell_editing_input(b"abcdef", cx);
                app.terminal
                    .seed_session_view(ids[0].clone(), "$ abcdef".into(), "UTF-8");
                app.reconcile_shell_editing(&ids[0], cx);
                app.terminal.selection.session_id = Some(ids[0].clone());
                app.terminal.selection.selection = Some(TerminalSelection::from_range(
                    TerminalBufferCellPos::new(0, 3),
                    TerminalBufferCellPos::new(0, 5),
                ));
                app.begin_smart_input_selection();
                app.commit_smart_input_selection(cx);
                let range = app.smart_cursor_selected_input_range().unwrap();
                assert_eq!((range.start, range.end), (1, 4));
            })
        });
        assert!(press(cx, character_event("ctrl-alt-e", Some("€"))));
        assert_wire(cx, app, ids, peers, b"");
        commit(cx, app, "€");
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                assert_eq!(app.terminal.editing.predicted_input().value, "a€ef");
                assert!(app.terminal.selection.selection.is_none());
            })
        });
        assert_wire(
            cx,
            app,
            &ids[..1],
            &mut peers[..1],
            "\x1b[D\x1b[D\x7f\x7f\x7f€".as_bytes(),
        );
        // Smart editing deliberately applies only to the selected session.
        assert_wire(cx, app, &ids[1..], &mut peers[1..], b"");
    });
}

#[test]
fn altgr_commits_use_each_sync_targets_encoding() {
    with_character_input_host(|cx, app, ids, peers| {
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                let mut metadata = app.session.metadata(&ids[0]).unwrap().clone();
                let SessionLaunchConfig::Telnet(config) = &mut metadata.launch_config else {
                    panic!("expected telnet fixture");
                };
                config.encoding = "windows-1252".into();
                app.session.register_session_metadata(&ids[0], metadata);
            })
        });
        assert!(press(cx, character_event("ctrl-alt-e", Some("€"))));
        commit(cx, app, "€");
        assert_wire(cx, app, &ids[..1], &mut peers[..1], &[0x80]);
        assert_wire(cx, app, &ids[1..], &mut peers[1..], "€".as_bytes());
    });
}
