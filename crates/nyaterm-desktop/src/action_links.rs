//! Compatibility facade for UI-independent command/connection policy.
pub(crate) use nyaterm_core::action_links::{
    ActionLinkAction, ActionLinkKind, ActionLinkMatch, ActionLinkNetworkTool, ActionLinkPlatform,
    ActionLinkTarget, match_at_offset,
};

use nyaterm_core::models::connection_batch::ConnectionBatchKind;

/// Icon a connection action shows for the protocol it opens.
pub(crate) fn connection_action_icon(kind: ConnectionBatchKind) -> &'static str {
    match kind {
        ConnectionBatchKind::Ssh => "icons/conn/terminal.svg",
        ConnectionBatchKind::Telnet => "icons/conn/telnet.svg",
        ConnectionBatchKind::Ftp | ConnectionBatchKind::Sftp => "icons/conn/ftp.svg",
        ConnectionBatchKind::Browser => "icons/conn/browser.svg",
        ConnectionBatchKind::Rdp => "icons/conn/rdp.svg",
        ConnectionBatchKind::Vnc => "icons/conn/vnc.svg",
        ConnectionBatchKind::Spice => "icons/conn/spice.svg",
        _ => "icons/conn/connect.svg",
    }
}

/// Plan actions for a known execution platform and localize their labels.
pub(crate) fn actions_for_match_on(
    item: &ActionLinkMatch,
    platform: ActionLinkPlatform,
) -> Vec<ActionLinkAction> {
    let mut actions = nyaterm_core::action_links::actions_for_match_on(item, platform);
    if item.kind == ActionLinkKind::Mac {
        for action in &mut actions {
            action.label = match action.target {
                ActionLinkTarget::CopyText(_) => nyaterm_i18n::t!("terminal.macCopy").to_string(),
                ActionLinkTarget::PasteText(_) => {
                    nyaterm_i18n::t!("terminal.macInsert").to_string()
                }
                _ => action.label.clone(),
            };
        }
    }
    if item.kind == ActionLinkKind::Ip {
        for action in &mut actions {
            let ActionLinkTarget::OpenNetworkTool { target, .. } = &action.target else {
                continue;
            };
            let label = match action.id.as_str() {
                "net-ping" => nyaterm_i18n::t!("terminal.actionLinkPing", target = target.as_str()),
                "net-host-scan" => {
                    nyaterm_i18n::t!("terminal.actionLinkHostScan", target = target.as_str())
                }
                "net-port-scan" => {
                    nyaterm_i18n::t!("terminal.actionLinkPortScan", target = target.as_str())
                }
                _ => continue,
            };
            action.label = label.to_string();
        }
    }
    actions
}
