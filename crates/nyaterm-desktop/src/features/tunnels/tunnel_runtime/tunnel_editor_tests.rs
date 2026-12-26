use std::time::{Duration, Instant};

use gpui::{
    AppContext as _, Context, Modifiers, Render, TestAppContext, VisualTestContext, Window, div,
};
use nyaterm_core::models::network::TunnelConfig;
use nyaterm_store::{
    StoreBlockingClient, StoreConfig, StoreDomain, StoreRuntime, store_mutation, store_request,
};
use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

use crate::features::test_support::app_with_visible_local_session;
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

fn saved_tunnels(store: &StoreBlockingClient) -> Vec<TunnelConfig> {
    store
        .request(
            0,
            store_request(StoreDomain::Tunnels, |store| store.list_tunnels()),
        )
        .unwrap()
        .outcome
        .unwrap()
}

#[test]
fn tunnel_copy_dialog_cancels_reseeds_and_saves_independent_closed_profiles() {
    let root = TestConfigDir::new("nyaterm-tunnel-copy-dialog");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "tunnel-copy");
    let source = TunnelConfig {
        id: "source".into(),
        name: "Development".into(),
        connection_id: Some("gateway".into()),
        listen_port: 8080,
        target_host: "10.0.0.5".into(),
        target_port: 80,
        is_open: true,
        auto_open: true,
        ..TunnelConfig::default()
    };
    let store = app.read_with(&cx, |app, _| app.store_blocking_client());
    let persisted = source.clone();
    store
        .request(
            0,
            store_mutation(StoreDomain::Tunnels, move |store| {
                store.replace_tunnels(&[persisted])
            }),
        )
        .unwrap()
        .outcome
        .unwrap();
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.tunnel_state.commit_tunnels(vec![source.clone()]);
        // A pending open on the source must not prevent copying its saved profile.
        assert!(app.tunnel_state.begin_job(source.id.clone()));
        app.connection_state.replace_loaded(vec![serde_json::from_value(serde_json::json!({
            "id": "gateway", "name": "Gateway", "type": "ssh", "host": "example.invalid", "username": "dev"
        })).unwrap()], Vec::new());
    });
    let host = cx.new(|_| Host);
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
    let mut copy_ids = Vec::new();
    for (iteration, save) in [false, true, true].into_iter().enumerate() {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.copy_network_tunnel("source".into(), window, cx);
            })
        });
        draw(cx);
        draw(cx);
        app.read_with(cx, |app, cx| {
            let draft = app.connection_state.active_network_tunnel_editor().unwrap();
            assert_eq!(draft.id, None);
            assert!(draft.is_copy && !draft.is_open && !draft.auto_open);
            assert_eq!(draft.name, "Development (copy)");
            let input = app
                .existing_text_input("network.tunnel-editor.name")
                .unwrap();
            assert_eq!(input.read(cx).value(cx), "Development (copy)");
        });
        let name = format!("Copy {iteration}");
        app.update(cx, |app, cx| {
            app.reset_text_input("network.tunnel-editor.name", &name, cx);
            app.apply_network_tunnel_editor_input("name", name.clone(), cx);
            app.apply_network_tunnel_editor_input(
                "listen-port",
                (8081 + iteration).to_string(),
                cx,
            );
        });
        draw(cx);
        let button = cx
            .debug_bounds(if save {
                "nya-dialog-action-button"
            } else {
                "nya-dialog-cancel-button"
            })
            .unwrap();
        cx.simulate_click(button.center(), Modifiers::default());
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            draw(cx);
            if cx.update(|window, cx| !window.has_active_nya_dialog(cx)) {
                break;
            }
            assert!(Instant::now() < deadline, "tunnel dialog did not close");
            std::thread::sleep(Duration::from_millis(5));
        }
        let saved = saved_tunnels(&store);
        assert_eq!(
            saved.iter().find(|tunnel| tunnel.id == source.id),
            Some(&source)
        );
        if save {
            let copy = saved.iter().find(|tunnel| tunnel.name == name).unwrap();
            assert_ne!(copy.id, source.id);
            assert!(!copy_ids.contains(&copy.id));
            assert!(!copy.is_open && !copy.auto_open);
            assert_eq!(copy.listen_port, (8081 + iteration) as u16);
            copy_ids.push(copy.id.clone());
        }
        assert_eq!(saved.len(), 1 + copy_ids.len());
        app.read_with(cx, |app, _| {
            assert!(
                app.connection_state
                    .active_network_tunnel_editor()
                    .is_none()
            );
            assert!(
                app.existing_text_input("network.tunnel-editor.name")
                    .is_none()
            );
            assert!(app.tunnel_state.is_pending(&source.id));
            assert!(app.tunnel_state.tunnel_snapshots().is_empty());
        });
    }
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.copy_network_tunnel("missing".into(), window, cx);
            assert!(
                app.connection_state
                    .active_network_tunnel_editor()
                    .is_none()
            );
        })
    });
    assert!(!cx.update(|window, cx| window.has_active_nya_dialog(cx)));
}

#[test]
fn tunnel_copy_save_rejection_keeps_draft_and_existing_catalog() {
    let root = TestConfigDir::new("nyaterm-tunnel-copy-rejected");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "tunnel-copy");
    let rejected_store = StoreRuntime::spawn(StoreConfig {
        config_dir: root.path().join("rejected"),
        portable_key_path: None,
    })
    .unwrap();
    rejected_store.close_blocking().unwrap();
    let source = TunnelConfig {
        id: "source".into(),
        name: "Development".into(),
        connection_id: Some("gateway".into()),
        listen_port: 8080,
        target_port: 80,
        ..TunnelConfig::default()
    };
    app.update(&mut cx, |app, _| {
        app.store_ui = rejected_store.ui_client();
        app.tunnel_state.commit_tunnels(vec![source.clone()]);
        app.connection_state.replace_loaded(vec![serde_json::from_value(serde_json::json!({
            "id": "gateway", "name": "Gateway", "type": "ssh", "host": "example.invalid", "username": "dev"
        })).unwrap()], Vec::new());
        app.connection_state.begin_network_tunnel_edit(crate::models::NetworkTunnelEditorState::for_copy(source.clone()));
    });
    app.update(&mut cx, |app, cx| {
        assert!(!app.save_network_tunnel_editor(
            Box::new(|_, _| panic!("rejected request must not complete")),
            cx
        ));
        let draft = app.connection_state.active_network_tunnel_editor().unwrap();
        assert_eq!(draft.name, "Development (copy)");
        assert!(draft.is_copy && draft.error.is_some());
        assert_eq!(app.tunnel_state.tunnels(), &[source]);
    });
}
