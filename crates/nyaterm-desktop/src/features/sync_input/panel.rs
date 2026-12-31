use super::{SyncGroupSessionFilter, snapshot::SyncGroupsSnapshot};
use crate::features::local_form::{AppearanceChanged, FormAppearance, FormPanel, LocalForm};
use gpui::{App, ClickEvent, Context, EventEmitter, FocusHandle, Window};

pub(super) struct SyncGroupsPanel {
    pub form: LocalForm,
    pub appearance: FormAppearance,
    pub focus: FocusHandle,
    pub snapshot: SyncGroupsSnapshot,
    pub search: String,
    pub filter: SyncGroupSessionFilter,
    #[cfg(test)]
    pub renders: usize,
}

#[derive(Clone)]
pub(super) enum GroupAction {
    Close,
    Create,
    Select(String),
    Rename(String),
    Color,
    Enable,
    Delete,
    ToggleMember(String),
    TogglePause(String),
    SelectAll,
    SameHost,
    AddMatches,
    RemoveMatches,
    Clear,
}

#[derive(Clone)]
pub(super) struct SyncGroupsRequest {
    pub selected: Option<String>,
    pub action: GroupAction,
}

impl EventEmitter<SyncGroupsRequest> for SyncGroupsPanel {}
impl EventEmitter<AppearanceChanged> for SyncGroupsPanel {}

impl FormPanel for SyncGroupsPanel {
    fn title(&self) -> String {
        nyaterm_i18n::t!("syncGroup.title").to_string()
    }
    fn appearance(&self) -> &FormAppearance {
        &self.appearance
    }
    fn initial_focus(&self) -> Option<FocusHandle> {
        Some(self.focus.clone())
    }
}

impl SyncGroupsPanel {
    pub fn new(
        snapshot: SyncGroupsSnapshot,
        appearance: FormAppearance,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            form: LocalForm::default(),
            appearance,
            focus: cx.focus_handle(),
            snapshot,
            search: String::new(),
            filter: SyncGroupSessionFilter::All,
            #[cfg(test)]
            renders: 0,
        }
    }

    pub fn apply(&mut self, snapshot: SyncGroupsSnapshot, cx: &mut Context<Self>) {
        if self.snapshot == snapshot {
            return;
        }
        if let Some(old) = self.snapshot.selected_group() {
            let id = format!("sync.group-name.{}", old.id);
            if self.snapshot.selected != snapshot.selected {
                self.form.remove_input(&id, cx);
            } else if let Some(new) = snapshot.selected_group()
                && old.name != new.name
                && let Some(input) = self.form.field(&id)
                && input.read(cx).value(cx) != new.name
            {
                input.update(cx, |field, cx| field.set_content_silent(&new.name, cx));
            }
        }
        self.snapshot = snapshot;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.emit(GroupAction::Close, cx);
    }

    pub fn emit(&self, action: GroupAction, cx: &mut Context<Self>) {
        cx.emit(SyncGroupsRequest {
            selected: self.snapshot.selected.clone(),
            action,
        });
    }

    // Capture the group shown by this particular row, even if a later snapshot
    // changes selection before the input event is dispatched.
    pub fn action(
        &self,
        action: GroupAction,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let request = SyncGroupsRequest {
            selected: self.snapshot.selected.clone(),
            action,
        };
        let panel = cx.weak_entity();
        move |_, _, cx| {
            cx.stop_propagation();
            let _ = panel.update(cx, |_, cx| cx.emit(request.clone()));
        }
    }

    pub fn set_sync_groups_session_filter(
        &mut self,
        filter: SyncGroupSessionFilter,
        cx: &mut Context<Self>,
    ) {
        if self.filter != filter {
            self.filter = filter;
            cx.notify();
        }
    }

    // Batch operations follow the search, independent of the visible membership filter.
    pub fn matching_ids(&self) -> Vec<String> {
        let query = self.search.trim().to_ascii_lowercase();
        self.snapshot
            .sessions
            .iter()
            .filter(|s| s.search.contains(&query))
            .map(|s| s.id.clone())
            .collect()
    }
}
