use crate::features::NyaTermApp;
use nyaterm_transport::SessionKind;
use std::collections::{HashMap, HashSet};

#[derive(PartialEq, Eq)]
pub(super) struct SyncGroupsSnapshot {
    pub groups: Vec<GroupRow>,
    pub selected: Option<String>,
    pub sessions: Vec<SessionRow>,
    pub has_selected_ssh_host: bool,
}

#[derive(PartialEq, Eq)]
pub(super) struct GroupRow {
    pub id: String,
    pub name: String,
    pub color: u32,
    pub enabled: bool,
    pub members: usize,
    pub paused: usize,
}

#[derive(PartialEq, Eq)]
pub(super) struct SessionRow {
    pub id: String,
    pub title: String,
    pub kind: SessionKind,
    pub search: String,
    pub active: bool,
    pub selected: bool,
    pub paused: bool,
    pub other_groups: Vec<String>,
}

impl SyncGroupsSnapshot {
    pub fn project(app: &NyaTermApp) -> Self {
        let selected = app.sync_input.selected_group();
        let mut others: HashMap<&str, Vec<String>> = HashMap::new();
        let mut members = HashSet::new();
        let mut paused = HashSet::new();
        let groups = app
            .sync_input
            .groups()
            .iter()
            .map(|group| {
                if Some(&group.id) == selected.map(|g| &g.id) {
                    members.extend(group.session_ids.iter().map(String::as_str));
                    paused.extend(group.paused_session_ids.iter().map(String::as_str));
                } else {
                    for id in &group.session_ids {
                        others.entry(id).or_default().push(group.name.clone());
                    }
                }
                GroupRow {
                    id: group.id.clone(),
                    name: group.name.clone(),
                    color: group.color,
                    enabled: group.enabled,
                    members: group.session_ids.len(),
                    paused: group.paused_session_ids.len(),
                }
            })
            .collect();
        let mut has_selected_ssh_host = false;
        let sessions = app
            .session
            .ordered_sessions()
            .into_iter()
            .map(|session| {
                let title = app.session.display_name_by_info(&session);
                let id = session.id;
                let endpoint = app.session.endpoint(&id).unwrap_or_default();
                let host = app.session.ssh_host(&id);
                let selected = members.contains(id.as_str());
                has_selected_ssh_host |= selected && host.is_some();
                let kind = session.kind;
                let search = format!(
                    "{title} {kind:?} {endpoint} {} {id}",
                    host.unwrap_or_default()
                )
                .to_ascii_lowercase();
                SessionRow {
                    active: app.session.active_id() == Some(id.as_str()),
                    paused: paused.contains(id.as_str()),
                    other_groups: others.remove(id.as_str()).unwrap_or_default(),
                    selected,
                    id,
                    title,
                    kind,
                    search,
                }
            })
            .collect();
        Self {
            groups,
            selected: selected.map(|group| group.id.clone()),
            sessions,
            has_selected_ssh_host,
        }
    }

    pub fn selected_group(&self) -> Option<&GroupRow> {
        let id = self.selected.as_ref()?;
        self.groups.iter().find(|group| &group.id == id)
    }
}
