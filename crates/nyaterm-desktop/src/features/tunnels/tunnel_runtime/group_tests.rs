use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Context, Modifiers, Render, TestAppContext, VisualTestContext, Window, div,
};
use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

use crate::features::test_support::app_with_visible_local_session;
use crate::models::NetworkTab;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct Host;

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        div()
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

#[test]
fn network_group_dialog_focuses_name_and_closes_after_one_save() {
    for tab in [NetworkTab::Tunnels, NetworkTab::Proxies] {
        let root = TestConfigDir::new("nyaterm-network-group-dialog");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "network-group");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host = cx.new(|_| Host);
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));

        // Reopening for rename must seed and focus a fresh input too.
        let mut group_id = None;
        for name in ["Created group", "Renamed group"] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.open_network_group_editor(tab, group_id.clone(), window, cx);
                });
            });
            draw(cx);
            draw(cx);
            let panel = app.read_with(cx, |app, _| {
                assert!(
                    app.existing_text_input("network.group-editor.name")
                        .is_none()
                );
                app.tunnel_state
                    .group_panel
                    .as_ref()
                    .unwrap()
                    .upgrade()
                    .unwrap()
            });
            let field = panel.read_with(cx, |panel, _| panel.field().unwrap());
            cx.update(|window, cx| {
                assert!(field.read(cx).component_focus_handle(cx).is_focused(window));
            });
            let observation = cx.update(|_, cx| {
                cx.observe(&app, |_, _| panic!("local group edit notified workspace"))
            });

            if group_id.is_none() {
                let save = cx.debug_bounds("nya-dialog-action-button").unwrap();
                cx.simulate_click(save.center(), Modifiers::default());
                draw(cx);
                cx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
                panel.read_with(cx, |panel, _| {
                    assert!(panel.draft().unwrap().error.is_some());
                });
            }

            field.update(cx, |field, cx| {
                field.set_content_silent(name, cx);
                cx.emit(nyaterm_ui::NyaInputEvent::Changed(name.into()));
            });
            draw(cx);
            panel.read_with(cx, |panel, _| {
                assert_eq!(panel.draft().unwrap().name, name);
                assert!(panel.draft().unwrap().error.is_none());
                assert_eq!(panel.field().unwrap(), field);
            });
            drop(observation);
            let save = cx.debug_bounds("nya-dialog-action-button").unwrap();
            cx.simulate_click(save.center(), Modifiers::default());
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                draw(cx);
                if cx.update(|window, cx| !window.has_active_nya_dialog(cx)) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "successful save left the dialog open"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            group_id = app.read_with(cx, |app, _| {
                assert!(app.tunnel_state.group_panel.is_none());
                assert!(
                    app.existing_text_input("network.group-editor.name")
                        .is_none()
                );
                let (id, saved_name, count) = match tab {
                    NetworkTab::Tunnels => {
                        let groups = app.tunnel_state.tunnel_groups();
                        (&groups[0].id, &groups[0].name, groups.len())
                    }
                    NetworkTab::Proxies => {
                        let groups = app.tunnel_state.proxy_groups();
                        (&groups[0].id, &groups[0].name, groups.len())
                    }
                };
                assert_eq!(count, 1);
                assert_eq!(saved_name, name);
                Some(id.clone())
            });
        }
    }
}

#[test]
fn expanding_a_tunnel_group_does_not_build_rows_for_the_same_proxy_group_id() {
    use nyaterm_core::{ProxyConfig, ProxyGroup, TunnelConfig, TunnelGroup};
    use nyaterm_tunnels_gpui::sections::{proxy_sections, tunnel_sections};

    let root = TestConfigDir::new("nyaterm-network-sections");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "network-sections");
    app.update(&mut cx, |app, cx| {
        let group_id = "shared";
        let groups = [TunnelGroup {
            id: group_id.into(),
            name: "Tunnels".into(),
            sort_order: 0,
        }];
        let proxies = [ProxyGroup {
            id: group_id.into(),
            name: "Proxies".into(),
            sort_order: 0,
        }];
        let tunnel = [TunnelConfig {
            group_id: Some(group_id.into()),
            ..Default::default()
        }];
        let proxy = [ProxyConfig {
            group_id: Some(group_id.into()),
            ..Default::default()
        }];
        for expected in [1, 0] {
            app.toggle_network_section(NetworkTab::Tunnels, group_id.into(), cx);
            let expanded = |key: &str| app.connection_state.network_section_is_expanded(key);
            let sections = tunnel_sections(&tunnel, &groups, "Other", expanded);
            assert_eq!(sections[0].visible.len(), expected);
            assert_eq!(sections[0].item_count, 1);
            let sections = proxy_sections(&proxy, &proxies, "Other", expanded);
            assert!(sections[0].visible.is_empty());
            assert_eq!(sections[0].item_count, 1);
        }
    });
}
