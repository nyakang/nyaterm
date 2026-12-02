//! One projection for the picker, send summary, terminal markers and delivery.
use std::collections::HashSet;

use gpui::Context;
use nyaterm_core::workspace_layout::location::{LayoutSide, pane_paths, tab_group_paths};
use nyaterm_transport::SessionKind;
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::models::BottomPanelMode;
use crate::send_command::SendCommandTarget;

#[derive(Clone, Copy)]
enum UnavailableTarget {
    Closed,
    Unavailable,
    Interrupted,
    Paused,
}
impl UnavailableTarget {
    fn label(self) -> String {
        match self {
            Self::Closed => t!("serialSend.targets.closed"),
            Self::Unavailable => t!("serialSend.targetUnavailable"),
            Self::Interrupted => t!("serialSend.targets.interrupted"),
            Self::Paused => t!("serialSend.targets.paused"),
        }
        .to_string()
    }
}

#[derive(Clone)]
pub(in crate::features) struct SendTargetRow {
    pub id: String,
    pub kind: SessionKind,
    pub name: String,
    pub group: String,
    pub location: String,
    pub visible: bool,
    pub active: bool,
    pub available: bool,
    pub closed: bool,
    pub selected: bool,
    pub reason: Option<String>,
}

impl SendTargetRow {
    pub fn label(&self) -> String {
        format!("{} · {}", self.location, self.name)
    }

    pub fn detail(&self) -> String {
        let visibility = if self.visible {
            t!("serialSend.targets.visible")
        } else {
            t!("serialSend.targets.background")
        };
        let mut detail = format!("{} · {visibility}", protocol_label(self.kind));
        if self.active {
            detail.push_str(&format!(" · {}", t!("serialSend.targets.active")));
        }
        if let Some(reason) = &self.reason {
            detail.push_str(&format!(" · {reason}"));
        }
        detail
    }
}

pub(in crate::features) struct SendTargetResolution {
    mode_label: String,
    pub rows: Vec<SendTargetRow>,
}

impl SendTargetResolution {
    pub fn ids(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| row.selected && row.available)
            .map(|row| row.id.clone())
            .collect()
    }
    pub fn unavailable(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.selected && !row.available)
            .count()
    }
    pub fn summary(&self, mode: &SendCommandTarget, sending: bool) -> String {
        let selected = self
            .rows
            .iter()
            .filter(|row| row.selected)
            .collect::<Vec<_>>();
        let count = selected.iter().filter(|row| row.available).count();
        let mut label = if selected.len() == 1
            && matches!(
                mode,
                SendCommandTarget::Current | SendCommandTarget::Sessions(_)
            ) {
            selected[0].label()
        } else {
            t!("serialSend.targets.count", count = count).to_string()
        };
        if matches!(mode, SendCommandTarget::Current) && !sending {
            label = t!("serialSend.targets.current", target = label).to_string();
        }
        if matches!(
            mode,
            SendCommandTarget::AllSessions | SendCommandTarget::Group(_)
        ) {
            label = format!("{} · {label}", self.mode_label);
            label.push_str(&format!(
                " · {}",
                t!("serialSend.targets.includesBackground")
            ));
        }
        if self.unavailable() > 0 {
            // Keep unavailable counts visible even when the location/title is truncated.
            label = format!(
                "{} · {label}",
                t!("serialSend.targets.unavailable", count = self.unavailable())
            );
        }
        if sending {
            label = t!("serialSend.targets.running", target = label).to_string();
        }
        label
    }
    pub fn tooltip(&self) -> String {
        self.rows
            .iter()
            .filter(|row| row.selected)
            .map(|row| format!("{} · {}", row.label(), row.detail()))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn path_label(path: &[LayoutSide]) -> String {
    path.iter()
        .map(|side| {
            match side {
                LayoutSide::Left => t!("serialSend.targets.left"),
                LayoutSide::Right => t!("serialSend.targets.right"),
                LayoutSide::Top => t!("serialSend.targets.top"),
                LayoutSide::Bottom => t!("serialSend.targets.bottom"),
            }
            .to_string()
        })
        .collect::<Vec<_>>()
        .join(" › ")
}

impl NyaTermApp {
    pub(in crate::features) fn resolve_send_command_targets(&self) -> SendTargetResolution {
        let groups = self
            .shell
            .terminal_window_tree_ref()
            .map(tab_group_paths)
            .map(|groups| {
                groups
                    .into_iter()
                    .map(|(id, path)| (Some(id), path))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| vec![(None, Vec::new())]);
        let visible = self.visible_terminal_session_ids();
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        for (group_id, path) in groups {
            let group = if path.is_empty() {
                t!("serialSend.targets.workspace").to_string()
            } else {
                path_label(&path)
            };
            let tabs = self.session_strip_tabs(&group_id);
            let shown_tab = self.selected_session_strip_tab(&group_id);
            for (index, tab) in tabs.iter().enumerate() {
                let root = tab.id.layout_key();
                let panes = self
                    .shell
                    .workspace_pane_root(&root)
                    .map(pane_paths)
                    .unwrap_or_else(|| vec![(root, Vec::new())]);
                for (id, path) in panes {
                    if !self.send_command_session_supported(&id) || !seen.insert(id.clone()) {
                        continue;
                    }
                    let Some(session) = self.session.session_info(&id) else {
                        continue;
                    };
                    let mut location = group.clone();
                    if tabs.len() > 1 {
                        location.push_str(&format!(
                            " › {}",
                            t!("serialSend.targets.tab", number = index + 1)
                        ));
                    }
                    if !path.is_empty() {
                        location.push_str(&format!(" › {}", path_label(&path)));
                    }
                    rows.push(SendTargetRow {
                        name: self.session.display_name_by_info(&session),
                        kind: session.kind,
                        visible: visible.contains(&id.as_str())
                            && shown_tab.as_ref() == Some(&tab.id),
                        active: self.session.active_id() == Some(id.as_str()),
                        available: self.send_command_session_available(&id),
                        closed: false,
                        selected: false,
                        reason: None,
                        id,
                        group: group.clone(),
                        location,
                    });
                }
            }
        }
        // Sessions not yet placed (including hidden protocol panes) remain explicit.
        for session in self.session.ordered_sessions() {
            if !self.send_command_session_supported(&session.id) || !seen.insert(session.id.clone())
            {
                continue;
            }
            rows.push(SendTargetRow {
                name: self.session.display_name_by_info(&session),
                kind: session.kind,
                group: t!("serialSend.targets.unplaced").to_string(),
                location: t!("serialSend.targets.unplaced").to_string(),
                visible: visible.contains(&session.id.as_str()),
                active: self.session.active_id() == Some(session.id.as_str()),
                available: self.send_command_session_available(&session.id),
                closed: false,
                selected: false,
                reason: None,
                id: session.id,
            });
        }
        let mode = self.send_command.target();
        let frozen = self.send_command.frozen_targets();
        let requested = if let Some(targets) = frozen {
            targets.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>()
        } else {
            match mode {
                SendCommandTarget::Current => self
                    .session
                    .active_id()
                    .filter(|id| self.send_command_session_supported(id))
                    .map(ToOwned::to_owned)
                    .into_iter()
                    .collect(),
                SendCommandTarget::Sessions(selection) => selection.ids().to_vec(),
                SendCommandTarget::AllSessions => rows.iter().map(|row| row.id.clone()).collect(),
                SendCommandTarget::Group(id) => self
                    .sync_input
                    .groups()
                    .iter()
                    .find(|group| &group.id == id)
                    .map(|group| group.session_ids.clone())
                    .unwrap_or_default(),
            }
        };
        for id in &requested {
            if seen.insert(id.clone()) {
                let mut row = self
                    .send_command
                    .remembered_target(id)
                    .cloned()
                    .unwrap_or_else(|| SendTargetRow {
                        id: id.clone(),
                        kind: SessionKind::Ssh,
                        name: t!("serialSend.targetUnavailable").to_string(),
                        group: String::new(),
                        location: String::new(),
                        visible: false,
                        active: false,
                        available: false,
                        closed: true,
                        selected: true,
                        reason: None,
                    });
                row.group = t!("serialSend.targets.closed").to_string();
                row.location =
                    t!("serialSend.targets.lastLocation", location = row.location).to_string();
                row.closed = true;
                row.available = false;
                row.visible = false;
                row.active = false;
                rows.push(row);
            }
        }
        for row in &mut rows {
            let (selected, unavailable) = self.send_command_target_status(&row.id);
            row.selected = selected;
            row.available = unavailable.is_none();
            row.reason = unavailable.map(UnavailableTarget::label);
        }
        let mode_label = match mode {
            SendCommandTarget::AllSessions => t!("serialSend.allSessions").to_string(),
            SendCommandTarget::Group(id) => self
                .sync_input
                .groups()
                .iter()
                .find(|group| &group.id == id)
                .map(|group| group.name.clone())
                .unwrap_or_else(|| t!("network.group").to_string()),
            _ => String::new(),
        };
        SendTargetResolution { rows, mode_label }
    }

    // Eligibility is also used by lightweight terminal/tab markers; they must
    // not rebuild and format the entire workspace projection for every pane.
    fn send_command_target_status(&self, id: &str) -> (bool, Option<UnavailableTarget>) {
        let frozen = self.send_command.frozen_targets();
        let mode = self.send_command.target();
        let group = match mode {
            SendCommandTarget::Group(group_id) => self
                .sync_input
                .groups()
                .iter()
                .find(|group| &group.id == group_id),
            _ => None,
        };
        let selected = match frozen {
            Some(targets) => targets.iter().any(|(target, _)| target == id),
            None => match mode {
                SendCommandTarget::Current => self.session.active_id() == Some(id),
                SendCommandTarget::Sessions(selection) => selection.contains(id),
                SendCommandTarget::AllSessions => self.send_command_session_supported(id),
                SendCommandTarget::Group(_) => {
                    group.is_some_and(|group| group.session_ids.iter().any(|member| member == id))
                }
            },
        };
        let unavailable = if !self.session.has_session(id) {
            Some(UnavailableTarget::Closed)
        } else if !self.send_command_session_available(id) {
            Some(UnavailableTarget::Unavailable)
        } else if let Some((_, instance)) =
            frozen.and_then(|targets| targets.iter().find(|(target, _)| target == id))
        {
            if instance.is_none() {
                Some(UnavailableTarget::Unavailable)
            } else if self.session.input_instance(id) != *instance
                || self
                    .send_command
                    .run_id()
                    .is_none_or(|run| !self.commands.staged.owns(id, run))
            {
                Some(UnavailableTarget::Interrupted)
            } else if matches!(
                mode,
                SendCommandTarget::AllSessions | SendCommandTarget::Group(_)
            ) && !self.sync_target_allowed(id)
            {
                Some(UnavailableTarget::Paused)
            } else {
                None
            }
        } else if selected
            && matches!(
                mode,
                SendCommandTarget::AllSessions | SendCommandTarget::Group(_)
            )
            && (!self.sync_target_allowed(id)
                || group.is_some_and(|group| {
                    !group.enabled || group.paused_session_ids.iter().any(|member| member == id)
                }))
        {
            Some(UnavailableTarget::Paused)
        } else {
            None
        };
        (selected, unavailable)
    }

    pub(in crate::features) fn remember_send_command_targets(&mut self) {
        let rows = self.resolve_send_command_targets().rows;
        self.send_command.remember_targets(rows);
    }

    pub(in crate::features) fn preview_send_command_target(
        &mut self,
        id: &str,
        highlighted: bool,
        keyboard: bool,
        cx: &mut Context<Self>,
    ) {
        if self.send_command.preview_target(id, highlighted, keyboard) {
            cx.notify();
        }
    }

    pub(in crate::features) fn send_command_target_marker(&self, id: &str) -> (bool, bool) {
        if self.shell.bottom_panel_mode() != BottomPanelMode::CommandSend {
            return (false, false);
        }
        let preview = self.send_command.previewed_target() == Some(id);
        let (selected, unavailable) = self.send_command_target_status(id);
        (selected && unavailable.is_none(), preview)
    }
}

fn protocol_label(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Ssh => "SSH",
        SessionKind::Et => "ET",
        SessionKind::Mosh => "Mosh",
        SessionKind::LocalPty => "Local",
        SessionKind::Telnet => "Telnet",
        SessionKind::RawTcp => "TCP",
        SessionKind::Serial => "Serial",
        SessionKind::AdbShell => "ADB",
        _ => "",
    }
}

#[cfg(test)]
mod tests;
