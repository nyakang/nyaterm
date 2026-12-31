pub(in crate::features) use nyaterm_networktools_gpui::common::form::BindOption;
use nyaterm_networktools_gpui::common::form::InterfaceAddressView;
use nyaterm_remote_ops::local_network::LocalInterfaceAddress;
pub(in crate::features) fn bind_options(
    interfaces: &[LocalInterfaceAddress],
    saved: &str,
) -> Vec<BindOption> {
    let views: Vec<InterfaceAddressView> = interfaces
        .iter()
        .map(|iface| InterfaceAddressView {
            interface: iface.interface.clone(),
            address: iface.address,
            up: iface.up,
        })
        .collect();
    nyaterm_networktools_gpui::common::form::bind_options(&views, saved)
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::test_support::TestTempDir;
    use nyaterm_transport::networktools::NetworkToolKind;
    use nyaterm_ui::NyaSelectEvent;

    use crate::features::networktools::common::ids;
    use crate::features::test_support::app_with_visible_local_session;

    #[gpui::test]
    fn bind_selects_stay_with_their_service_across_lock_and_redraw(cx: &mut TestAppContext) {
        let dir = TestTempDir::new("nyaterm-networktools-bind");
        let app = app_with_visible_local_session(cx, dir.path(), "bind-select");
        let fields = cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            NetworkToolKind::ALL.map(|kind| {
                let panel = app.start_networktool_editor(kind, cx).unwrap();
                let field = panel.update(cx, |panel, cx| {
                    let _ = panel.content(cx);
                    panel
                        .controls
                        .selects
                        .field(&ids::config_input(kind, "bind").into())
                        .unwrap()
                });
                (kind, field)
            })
        });
        let observation =
            cx.update(|cx| cx.observe(&app, |_, _| panic!("local dropdown notified workspace")));
        for (index, (_, field)) in fields.iter().enumerate() {
            cx.update_entity(field, |_, cx| {
                cx.emit(NyaSelectEvent::Changed(Some(format!(
                    "127.0.0.{}",
                    index + 1
                ))))
            });
        }
        cx.update_entity(&app, |app, cx| {
            drop(observation);
            app.networktools_suspend_for_lock(cx);
            for (index, (kind, field)) in fields.into_iter().enumerate() {
                let panel = app.networktools.editor(kind).unwrap().clone();
                panel.update(cx, |panel, cx| {
                    assert_eq!(panel.draft.bind_address(), format!("127.0.0.{}", index + 1));
                    let _ = panel.content(cx);
                    assert_eq!(
                        panel
                            .controls
                            .selects
                            .field(&ids::config_input(kind, "bind").into()),
                        Some(field)
                    );
                });
                app.end_networktools_config_session(kind, cx);
            }
            app.shutdown_blocking_jobs(cx).detach();
        });
        cx.run_until_parked();
    }
}
