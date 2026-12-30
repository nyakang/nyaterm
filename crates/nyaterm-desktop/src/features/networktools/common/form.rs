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
