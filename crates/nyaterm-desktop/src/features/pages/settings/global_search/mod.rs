mod catalog;
#[cfg(test)]
mod tests;
mod view;

use super::panel::SettingsPanel;
use crate::models::SettingsTab;
use catalog::{SearchEntry, SettingsItemId};
use gpui::{
    AppContext as _, Bounds, Context, Entity, FocusHandle, Pixels, ScrollHandle, Subscription,
};
use nyaterm_ui::{NyaInputEvent, NyaInputState};
use std::collections::HashMap;
pub(super) use view::{item, item_with_panel};

pub(super) struct PendingJump {
    generation: u64,
    candidates: Vec<SettingsItemId>,
    measured: HashMap<SettingsItemId, (Bounds<Pixels>, gpui::Point<Pixels>)>,
    scheduled: bool,
    label: String,
}

pub(super) struct SettingsSearchState {
    pub input: Entity<NyaInputState>,
    _subscription: Subscription,
    // Query and bindings are cache keys; the input and settings remain authoritative.
    query: String,
    locale: String,
    bindings: Vec<(String, String)>,
    entries: Vec<SearchEntry>,
    results: Vec<usize>,
    selected: usize,
    anchors: Vec<gpui::ScrollAnchor>,
    pub results_scroll: ScrollHandle,
    pub page_scroll: ScrollHandle,
    pub page: SettingsTab,
    generation: u64,
    pending: Option<PendingJump>,
    highlighted: Option<SettingsItemId>,
    notice: Option<(SettingsItemId, String)>,
    focus: HashMap<SettingsItemId, FocusHandle>,
}

impl SettingsSearchState {
    pub fn new(cx: &mut Context<SettingsPanel>) -> Self {
        let input = cx.new(|cx| {
            NyaInputState::new(cx, "")
                .placeholder(nyaterm_i18n::t!("settings.globalSearch.placeholder"))
        });
        let subscription = cx.subscribe(&input, |panel, _, event, cx| {
            if let NyaInputEvent::Changed(query) = event {
                panel.search.set_query(query.clone());
                cx.notify();
            }
        });
        Self {
            input,
            _subscription: subscription,
            query: String::new(),
            locale: String::new(),
            bindings: Vec::new(),
            entries: Vec::new(),
            results: Vec::new(),
            selected: 0,
            anchors: Vec::new(),
            results_scroll: ScrollHandle::new(),
            page_scroll: ScrollHandle::new(),
            page: SettingsTab::General,
            generation: 0,
            pending: None,
            highlighted: None,
            notice: None,
            focus: HashMap::new(),
        }
    }

    pub fn result_count(&self) -> usize {
        self.results.len()
    }

    pub fn expects_tab(&self, tab: SettingsTab) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|jump| jump.candidates[0].tab == tab)
    }

    pub fn active(&self) -> bool {
        !self.query.trim().is_empty()
    }

    fn cancel_jump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
        self.highlighted = None;
        self.notice = None;
    }

    fn set_query(&mut self, query: String) {
        self.cancel_jump();
        self.query = query;
        self.results = catalog::find(&self.entries, &self.query);
        self.results_scroll = ScrollHandle::new();
        self.anchors = self
            .results
            .iter()
            .map(|_| gpui::ScrollAnchor::for_handle(self.results_scroll.clone()))
            .collect();
        self.selected = 0;
        self.results_scroll
            .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
    }

    pub fn refresh(
        &mut self,
        settings: &nyaterm_core::AppSettingsSummary,
        cx: &mut Context<SettingsPanel>,
    ) {
        let locale = rust_i18n::locale().to_string();
        let mut bindings = settings
            .keybindings
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<Vec<_>>();
        bindings.sort();
        if self.locale == locale && self.bindings == bindings {
            return;
        }
        self.locale = locale;
        self.bindings = bindings;
        self.entries = catalog::build_index(&self.locale, settings);
        self.results = catalog::find(&self.entries, &self.query);
        self.results_scroll = ScrollHandle::new();
        self.anchors = self
            .results
            .iter()
            .map(|_| gpui::ScrollAnchor::for_handle(self.results_scroll.clone()))
            .collect();
        self.selected = 0;
        cx.notify();
        self.input.update(cx, |input, cx| {
            input.set_placeholder(nyaterm_i18n::t!("settings.globalSearch.placeholder"), cx)
        });
    }
}
