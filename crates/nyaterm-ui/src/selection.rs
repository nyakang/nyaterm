mod grouped;
pub use grouped::NyaSelectGroup;

use std::collections::HashMap;
use std::sync::Arc;

use crate::sizing::{UiMetrics, form_control_size};
use crate::theme_bridge::input_surface_color;
use crate::tooltip::NyaTooltip;
use gpui::{
    AnyElement, App, AppContext, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Render, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_kit::component::{
    Disableable, IndexPath, Sizable,
    radio::RadioGroup,
    select::{SearchableVec, Select, SelectEvent, SelectState},
    switch::Switch,
};

type NyaToggleHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;
type NyaIndexSelectHandler = Box<dyn Fn(&usize, &mut Window, &mut App)>;
type NyaSelectOpenHandler = Box<dyn Fn(&mut Window, &mut App)>;

#[derive(Default)]
struct SelectPopupRegistry(HashMap<gpui::WindowId, Vec<gpui::WeakEntity<NyaSelectState>>>);

impl gpui::Global for SelectPopupRegistry {}

pub(crate) fn select_popup_is_active(window: &Window, cx: &mut App) -> bool {
    let registry = cx.default_global::<SelectPopupRegistry>();
    registry.0.retain(|_, entries| {
        entries.retain(|select| select.upgrade().is_some());
        !entries.is_empty()
    });
    let selects = registry
        .0
        .get(&window.window_handle().window_id())
        .cloned()
        .unwrap_or_default();
    selects
        .iter()
        .filter_map(|select| select.upgrade())
        .any(|select| select.read(cx).is_menu_focused(window, cx))
}

#[derive(IntoElement)]
pub struct NyaSwitch {
    id: SharedString,
    checked: bool,
    disabled: bool,
    tooltip: Option<SharedString>,
    on_click: Option<NyaToggleHandler>,
}

impl NyaSwitch {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            checked: false,
            disabled: false,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NyaSwitch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut switch = Switch::new(self.id).checked(self.checked).small();
        if let Some(tooltip) = self.tooltip {
            switch = switch.tooltip(tooltip);
        }
        if let Some(on_click) = self.on_click {
            switch = switch.on_click(on_click);
        }
        switch.disabled(self.disabled)
    }
}

struct CheckboxFocusObserver {
    handler: std::rc::Rc<std::cell::RefCell<Option<NyaToggleHandler>>>,
    _subscriptions: Vec<Subscription>,
}

#[derive(IntoElement)]
pub struct NyaCheckbox {
    id: SharedString,
    label: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    detail: Option<SharedString>,
    checked: bool,
    truncate_label: bool,
    menu_row: bool,
    indeterminate: bool,
    disabled: bool,
    on_click: Option<NyaToggleHandler>,
    on_focus_change: Option<NyaToggleHandler>,
}

impl NyaCheckbox {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: None,
            accessibility_label: None,
            detail: None,
            checked: false,
            truncate_label: false,
            menu_row: false,
            indeterminate: false,
            disabled: false,
            on_click: None,
            on_focus_change: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Secondary metadata rendered at the trailing edge of a menu-row checkbox.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Fit a single-line label to the available width, keeping its full accessible name.
    pub fn truncate_label(mut self) -> Self {
        self.truncate_label = true;
        self
    }

    /// Present the checkbox as a compact 28px menu row with full-row hover and hit target.
    pub fn menu_row(mut self) -> Self {
        self.menu_row = true;
        self.truncate_label = true;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Expose a mixed selection using the base checkbox's keyboard and accessibility semantics.
    pub fn indeterminate(mut self, indeterminate: bool) -> Self {
        self.indeterminate = indeterminate;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Observe keyboard focus without changing the selection or stealing focus.
    pub fn on_focus_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_focus_change = Some(Box::new(handler));
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NyaCheckbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::component::{ActiveTheme as _, Icon, IconName, ThemeStyled as _};
        let state = if self.indeterminate {
            gpui_base::CheckboxState::Indeterminate
        } else if self.checked {
            gpui_base::CheckboxState::Checked
        } else {
            gpui_base::CheckboxState::Unchecked
        };
        let marked = state != gpui_base::CheckboxState::Unchecked;
        let primary = cx.theme().primary;
        let foreground = cx.theme().primary_foreground;
        let border = cx.theme().input;
        let disabled_indicator = if marked {
            primary.opacity(0.5)
        } else {
            border.opacity(0.5)
        };
        let text = if self.disabled {
            cx.theme().muted_foreground
        } else {
            cx.theme().foreground
        };
        // All controlled states share this handle and component tree, so changing
        // from mixed to checked preserves keyboard focus.
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        if let Some(handler) = self.on_focus_change {
            // GPUI dispatches focus after painting. Replacing subscriptions on
            // every render would drop the active listeners before that phase.
            let observer = window.use_keyed_state(
                (gpui::ElementId::from(self.id.clone()), "focus-observation"),
                cx,
                |window, cx| {
                    let handler =
                        std::rc::Rc::new(std::cell::RefCell::new(None::<NyaToggleHandler>));
                    let on_focus = handler.clone();
                    let on_blur = handler.clone();
                    let subscriptions = vec![
                        window.on_focus_in(&focus, cx, move |window, cx| {
                            if let Some(handler) = on_focus.borrow().as_ref() {
                                handler(&true, window, cx);
                            }
                        }),
                        window.on_focus_out(&focus, cx, move |_, window, cx| {
                            if let Some(handler) = on_blur.borrow().as_ref() {
                                handler(&false, window, cx);
                            }
                        }),
                    ];
                    CheckboxFocusObserver {
                        handler,
                        _subscriptions: subscriptions,
                    }
                },
            );
            observer.read(cx).handler.replace(Some(handler));
        }
        let focused = focus.is_focused(window);
        let indicator =
            gpui_base::CheckboxIndicator::new()
                .state(state)
                .disabled(self.disabled)
                .size(px(14.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .rounded(cx.theme().radius.min(px(4.)))
                .border_color(if self.disabled {
                    disabled_indicator
                } else if marked {
                    primary
                } else {
                    border
                })
                .bg(if marked {
                    if self.disabled {
                        disabled_indicator
                    } else {
                        primary
                    }
                } else {
                    input_surface_color(cx)
                })
                .when(self.indeterminate, |this| {
                    this.child(div().w(px(8.)).h(px(2.)).bg(foreground))
                })
                .when(self.checked && !self.indeterminate, |this| {
                    this.child(Icon::new(IconName::Check).size(px(10.)).text_color(
                        if self.disabled {
                            foreground.opacity(0.5)
                        } else {
                            foreground
                        },
                    ))
                });
        let mut checkbox = gpui_base::Checkbox::new(self.id)
            .state(state)
            .disabled(self.disabled)
            .track_focus(&focus)
            .when(focused, |this| this.focus_ring_style(window, cx))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .flex()
            .when(self.truncate_label, |this| this.w_full().min_w_0())
            .when(!self.menu_row, |this| {
                this.items_start()
                    .rounded(cx.theme().radius * 0.5)
                    .text_sm()
            })
            .when(self.menu_row, |this| {
                this.h(px(
                    crate::sizing::window_ui_metrics(window, cx).menu_row_height()
                ))
                .px_2()
                .items_center()
                .rounded(px(5.))
                .text_size(crate::typography::UI_COMPACT_REMS)
                .when(!self.disabled, |this| {
                    this.cursor_pointer()
                        .hover(|style| style.bg(cx.theme().list_hover))
                })
            })
            .gap_2()
            .line_height(gpui::relative(1.))
            .text_color(text)
            .child(indicator);
        if let Some(label) = self.label {
            let accessible = match &self.detail {
                Some(detail) if !detail.is_empty() => {
                    SharedString::from(format!("{label} · {detail}"))
                }
                _ => label.clone(),
            };
            checkbox = checkbox.accessibility_label(self.accessibility_label.unwrap_or(accessible));
            checkbox = if self.truncate_label {
                checkbox.child(
                    gpui::div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(label),
                )
            } else {
                checkbox.child(label)
            };
        }
        if let Some(detail) = self.detail.filter(|detail| !detail.is_empty()) {
            checkbox = checkbox.child(
                gpui::div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_size(crate::typography::UI_MICRO_REMS)
                    .text_color(cx.theme().muted_foreground)
                    .child(detail),
            );
        }
        if let Some(on_click) = self.on_click {
            checkbox = checkbox.on_change(move |state, _, window, cx| {
                window.prevent_default();
                on_click(&(state == gpui_base::CheckboxState::Checked), window, cx);
            });
        }
        checkbox
    }
}

#[derive(IntoElement)]
pub struct NyaRadioGroup {
    id: SharedString,
    items: Vec<SharedString>,
    selected_index: Option<usize>,
    horizontal: bool,
    disabled: bool,
    on_select: Option<NyaIndexSelectHandler>,
}

impl NyaRadioGroup {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected_index: None,
            horizontal: false,
            disabled: false,
            on_select: None,
        }
    }

    pub fn items(mut self, items: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.items = items.into_iter().map(Into::into).collect();
        self
    }

    pub fn selected_index(mut self, selected_index: Option<usize>) -> Self {
        self.selected_index = selected_index;
        self
    }

    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NyaRadioGroup {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut group = if self.horizontal {
            RadioGroup::horizontal(self.id)
        } else {
            RadioGroup::vertical(self.id)
        }
        .selected_index(self.selected_index)
        .disabled(self.disabled)
        .children(self.items);
        if let Some(on_select) = self.on_select {
            group = group.on_click(on_select);
        }
        group
    }
}

// MARK: Option tooltips

/// Roughly how many `UI_BODY` characters a dropdown can show before clipping.
/// The menu follows the labelled column, and the narrowest form columns are
/// about 180px wide, which fits around 24 half-width characters once padding is
/// taken out. Wide rows keep their tooltip as a harmless repeat of visible text,
/// so the threshold is tuned for the narrow case that actually clips.
const OPTION_TOOLTIP_WIDTH: usize = 24;

/// Display width of one character in half-width units: CJK and other wide
/// scripts take two cells, everything else one.
fn char_width_units(character: char) -> usize {
    if character.is_ascii() { 1 } else { 2 }
}

/// [`OPTION_TOOLTIP_WIDTH`] of a single run of text.
fn text_width_units(text: &str) -> usize {
    text.chars().map(char_width_units).sum()
}

/// Hover text for an option, derived from what the row shows left to right:
/// the label, then the subtitle the row appends after a separator. `None` when
/// the whole thing still fits, so short options stay tooltip-free.
fn auto_option_tooltip(label: &str, subtitle: Option<&str>) -> Option<SharedString> {
    let mut full = label.to_string();
    let mut width = text_width_units(label);
    if let Some(subtitle) = subtitle.filter(|subtitle| !subtitle.is_empty()) {
        full.push_str(" · ");
        width += 3 + text_width_units(subtitle);
        full.push_str(subtitle);
    }
    (width > OPTION_TOOLTIP_WIDTH).then(|| SharedString::from(full))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NyaSelectOption {
    group_id: Option<String>,
    pinned: bool,
    value: String,
    label: SharedString,
    search_text: Option<SharedString>,
    normalized_search: String,
    subtitle: Option<SharedString>,
    font_family: Option<SharedString>,
    tooltip: Option<SharedString>,
    disabled: bool,
}

impl NyaSelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            group_id: None,
            pinned: false,
            value: value.into(),
            normalized_search: label.to_lowercase(),
            label,
            search_text: None,
            subtitle: None,
            font_family: None,
            tooltip: None,
            disabled: false,
        }
    }

    pub fn group_id(mut self, group_id: Option<String>) -> Self {
        self.group_id = group_id;
        self
    }

    /// Place an action such as clearing the selection above all folders.
    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// Disable new selection while retaining an existing saved value for display.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn search_text(mut self, search_text: impl Into<SharedString>) -> Self {
        self.search_text = Some(search_text.into());
        self.rebuild_normalized_search();
        self
    }

    /// Matches an already lowercased query against the cached label and search text.
    pub fn matches_query(&self, query: &str) -> bool {
        self.normalized_search.contains(query)
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self.rebuild_normalized_search();
        self
    }

    fn rebuild_normalized_search(&mut self) {
        self.normalized_search.clear();
        self.normalized_search.push_str(&self.label.to_lowercase());
        if let Some(subtitle) = &self.subtitle {
            self.normalized_search.push('\u{1f}');
            self.normalized_search.push_str(&subtitle.to_lowercase());
        }
        if let Some(search_text) = &self.search_text {
            self.normalized_search.push('\u{1f}');
            self.normalized_search.push_str(&search_text.to_lowercase());
        }
    }

    /// Font used to preview the option name in the dropdown.
    pub fn font_family(mut self, font_family: impl Into<SharedString>) -> Self {
        self.font_family = Some(font_family.into());
        self
    }

    /// Hover text that replaces the automatic one derived from the option's own
    /// text. Only options whose name cannot be read in full need this; options
    /// that already fit stay silent.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn label(&self) -> &SharedString {
        &self.label
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NyaSelectItem {
    value: String,
    label: SharedString,
    search_text: Option<SharedString>,
    subtitle: Option<SharedString>,
    font_family: Option<SharedString>,
    tooltip: Option<SharedString>,
    disabled: bool,
}

impl NyaSelectItem {
    /// Stable id for the hitbox that carries the item's tooltip: the value
    /// distinguishes rows, and the text keeps a row whose tooltip changed from
    /// reusing stale hover state.
    fn tooltip_id(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};

        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.value.hash(&mut hasher);
        self.tooltip.hash(&mut hasher);
        hasher.finish()
    }

    /// Wraps already laid-out content in a hover target that reports the full
    /// text whenever the row or the closed trigger had to clip it.
    fn tooltip_hitbox(&self, content: AnyElement) -> AnyElement {
        match self.tooltip.clone() {
            Some(tooltip) => div()
                .id(ElementId::NamedInteger(
                    SharedString::from("nya-select-item-tooltip"),
                    self.tooltip_id(),
                ))
                .w_full()
                .min_w_0()
                .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
                .child(content)
                .into_any_element(),
            None => content,
        }
    }

    fn subtitle_title(&self) -> Option<AnyElement> {
        let subtitle = self.subtitle.clone()?;
        Some(
            self.tooltip_hitbox(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .debug_selector(|| "nya-select-current-label".into())
                            .child(self.label.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .opacity(0.65)
                            .child(subtitle),
                    )
                    .into_any_element(),
            ),
        )
    }

    /// Closed-selector content for an option that has no subtitle to show. Only
    /// rendered when there is a tooltip to add, so plain short options keep the
    /// default title untouched.
    fn plain_title(&self) -> Option<AnyElement> {
        self.tooltip.as_ref()?;
        Some(
            self.tooltip_hitbox(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .debug_selector(|| "nya-select-current-label".into())
                    .child(self.label.clone())
                    .into_any_element(),
            ),
        )
    }
}

impl gpui_kit::component::select::SelectItem for NyaSelectItem {
    fn disabled(&self) -> bool {
        self.disabled
    }

    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn display_title(&self) -> Option<AnyElement> {
        // Font options keep the closed selector on the ordinary UI font.
        self.subtitle_title().or_else(|| self.plain_title())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let row = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when_some(self.font_family.clone(), |this, font_family| {
                        this.font_family(font_family)
                    })
                    .child(self.label.clone()),
            )
            .when_some(self.subtitle.clone(), |this, subtitle| {
                this.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .opacity(0.65)
                        .child(subtitle),
                )
            })
            .into_any_element();
        // The menu follows the labelled column, so a long name or subtitle clips
        // at the row's ellipsis; the row's own hitbox reports the full text.
        self.tooltip_hitbox(row)
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        self.label.as_ref().to_lowercase().contains(&query)
            || self
                .search_text
                .as_ref()
                .is_some_and(|search_text| search_text.as_ref().to_lowercase().contains(&query))
            || self
                .subtitle
                .as_ref()
                .is_some_and(|subtitle| subtitle.as_ref().to_lowercase().contains(&query))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NyaSelectEvent {
    Changed(Option<String>),
}

pub struct NyaSelectState {
    grouped: Option<Box<grouped::GroupedSelect>>,
    state: Option<Entity<SelectState<SearchableVec<NyaSelectItem>>>>,
    options: Arc<[NyaSelectOption]>,
    selected_value: Option<String>,
    placeholder: SharedString,
    search_placeholder: Option<SharedString>,
    disabled: bool,
    searchable: bool,
    options_dirty: bool,
    selected_dirty: bool,
    focus: FocusHandle,
    trigger_focus: Option<FocusHandle>,
    subscription: Option<Subscription>,
}

impl NyaSelectState {
    pub fn new(
        cx: &mut Context<Self>,
        options: impl Into<Vec<NyaSelectOption>>,
        selected_value: Option<String>,
    ) -> Self {
        Self::new_shared(cx, options.into().into(), selected_value)
    }

    /// Creates a select state from an immutable catalog shared by sibling controls.
    pub fn new_shared(
        cx: &mut Context<Self>,
        options: Arc<[NyaSelectOption]>,
        selected_value: Option<String>,
    ) -> Self {
        Self {
            grouped: None,
            state: None,
            options,
            selected_value,
            placeholder: SharedString::default(),
            search_placeholder: None,
            disabled: false,
            searchable: false,
            options_dirty: false,
            selected_dirty: false,
            focus: cx.focus_handle(),
            trigger_focus: None,
            subscription: None,
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    pub fn search_placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.search_placeholder = Some(placeholder.into());
        self
    }

    pub fn selected_value(&self) -> Option<&str> {
        self.selected_value.as_deref()
    }

    pub fn set_options(
        &mut self,
        options: impl Into<Vec<NyaSelectOption>>,
        cx: &mut Context<Self>,
    ) {
        let options = options.into();
        if self.options.as_ref() != options.as_slice() {
            self.options = options.into();
            self.refresh_groups(cx);
            self.options_dirty = self.state.is_some();
            self.selected_dirty = self.state.is_some();
            cx.notify();
        }
    }

    /// Reuses an immutable option catalog when several controls share the same choices.
    ///
    /// Pointer equality makes the steady-state render path constant-time. A content comparison
    /// remains for callers that rebuild an equivalent `Arc` instead of retaining the shared one.
    pub fn set_options_shared(&mut self, options: Arc<[NyaSelectOption]>, cx: &mut Context<Self>) {
        if !Arc::ptr_eq(&self.options, &options) && self.options.as_ref() != options.as_ref() {
            self.options = options;
            self.refresh_groups(cx);
            self.options_dirty = self.state.is_some();
            self.selected_dirty = self.state.is_some();
            cx.notify();
        }
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let placeholder = placeholder.into();
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            cx.notify();
        }
    }

    pub fn set_selected_value(&mut self, selected_value: Option<String>, cx: &mut Context<Self>) {
        if self.selected_value != selected_value {
            self.selected_value = selected_value;
            self.selected_dirty = self.state.is_some();
            cx.notify();
        }
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            if disabled {
                self.close_groups();
            }
            cx.notify();
        }
    }

    pub fn set_searchable(&mut self, searchable: bool, cx: &mut Context<Self>) {
        if self.searchable != searchable {
            self.searchable = searchable;
            self.state = None;
            self.trigger_focus = None;
            self.subscription = None;
            self.options_dirty = false;
            self.selected_dirty = false;
            cx.notify();
        }
    }

    pub fn set_search_placeholder(
        &mut self,
        placeholder: Option<impl Into<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        let placeholder = placeholder.map(Into::into);
        if self.search_placeholder != placeholder {
            self.search_placeholder = placeholder;
            cx.notify();
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        if let Some(focus) = self
            .grouped
            .as_ref()
            .and_then(|picker| picker.inline_focus(cx))
        {
            return focus;
        }
        self.state
            .as_ref()
            .map(|state| state.read(cx).focus_handle(cx))
            .unwrap_or_else(|| self.focus.clone())
    }

    /// Discards a hidden popup while retaining the select entity and selected value.
    pub fn dismiss_menu(&mut self, cx: &mut Context<Self>) {
        self.close_groups();
        self.state = None;
        self.trigger_focus = None;
        self.subscription = None;
        cx.notify();
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle(cx).is_focused(window)
            || self
                .grouped
                .as_ref()
                .is_some_and(|picker| picker.has_focus(window, cx))
    }

    pub fn is_menu_focused(&self, window: &Window, cx: &App) -> bool {
        if let Some(menu) = self.grouped.as_deref() {
            return menu.inline_focus(cx).is_none() && menu.has_focus(window, cx);
        }
        let Some(trigger_focus) = self.trigger_focus.as_ref() else {
            return false;
        };
        let focus = self.focus_handle(cx);
        focus != *trigger_focus && focus.is_focused(window)
    }

    fn items(&self) -> Vec<NyaSelectItem> {
        self.options
            .iter()
            .map(|option| NyaSelectItem {
                value: option.value.clone(),
                label: option.label.clone(),
                search_text: option.search_text.clone(),
                subtitle: option.subtitle.clone(),
                font_family: option.font_family.clone(),
                // An explicit tooltip wins; otherwise the option's own text is
                // reported whenever the menu would clip it.
                tooltip: option
                    .tooltip
                    .clone()
                    .or_else(|| auto_option_tooltip(&option.label, option.subtitle.as_deref())),
                disabled: option.disabled,
            })
            .collect()
    }

    fn selected_index(&self) -> Option<IndexPath> {
        let selected = self.selected_value.as_ref()?;
        self.options
            .iter()
            .position(|option| &option.value == selected)
            .map(|row| IndexPath::default().row(row))
    }

    fn sync_selected_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_dirty {
            return;
        }
        if let Some(state) = self.state.clone() {
            if let Some(value) = self.selected_value.clone() {
                state.update(cx, |state, cx| state.set_selected_value(&value, window, cx));
            } else {
                state.update(cx, |state, cx| state.set_selected_index(None, window, cx));
            }
        }
        self.selected_dirty = false;
    }

    fn sync_component(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.options_dirty {
            if let Some(state) = self.state.clone() {
                let items = SearchableVec::new(self.items());
                state.update(cx, |state, cx| state.set_items(items, window, cx));
            }
            self.options_dirty = false;
        }
        self.sync_selected_value(window, cx);
    }

    fn register(&self, window: &Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let entries = cx
            .default_global::<SelectPopupRegistry>()
            .0
            .entry(window.window_handle().window_id())
            .or_default();
        entries.retain(|select| select.upgrade().is_some());
        if !entries.contains(&weak) {
            entries.push(weak);
        }
    }

    fn ensure_component(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SelectState<SearchableVec<NyaSelectItem>>> {
        if let Some(state) = self.state.clone() {
            return state;
        }

        let items = SearchableVec::new(self.items());
        let selected_index = self.selected_index();
        let searchable = self.searchable;
        let state =
            cx.new(|cx| SelectState::new(items, selected_index, window, cx).searchable(searchable));
        self.trigger_focus = Some(state.read(cx).focus_handle(cx));
        let subscription = cx.subscribe(
            &state,
            |this: &mut Self, _, event: &SelectEvent<SearchableVec<NyaSelectItem>>, cx| match event
            {
                SelectEvent::Confirm(value) => {
                    this.selected_value = value.clone();
                    this.selected_dirty = false;
                    cx.emit(NyaSelectEvent::Changed(value.clone()));
                }
            },
        );
        self.subscription = Some(subscription);
        self.state = Some(state.clone());
        self.options_dirty = false;
        state
    }
}

impl EventEmitter<NyaSelectEvent> for NyaSelectState {}

impl Focusable for NyaSelectState {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        NyaSelectState::focus_handle(self, cx)
    }
}

impl NyaSelectState {
    fn render_control(
        &mut self,
        metrics: UiMetrics,
        appearance: bool,
        custom_placeholder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.register(window, cx);
        self.prepare_inline(window, cx);
        if let Some(picker) = self.grouped.as_deref() {
            return self.render_grouped(
                picker,
                metrics,
                appearance,
                custom_placeholder,
                window,
                cx,
            );
        }
        let component = self.ensure_component(window, cx);
        self.sync_component(window, cx);
        let input_surface = input_surface_color(cx);
        Select::new(&component)
            .with_size(form_control_size())
            .text_size(crate::typography::UI_BODY_REMS)
            .line_height(gpui::relative(1.5))
            .h(px(metrics.form_control_height()))
            .appearance(appearance)
            .when(appearance, |this| this.bg(input_surface))
            .placeholder(if custom_placeholder {
                SharedString::default()
            } else {
                self.placeholder.clone()
            })
            .when_some(self.search_placeholder.clone(), |this, placeholder| {
                this.search_placeholder(placeholder)
            })
            .disabled(self.disabled)
            .into_any_element()
    }
}

impl Render for NyaSelectState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = crate::sizing::window_ui_metrics(window, cx);
        self.render_control(metrics, true, false, window, cx)
    }
}

#[derive(IntoElement)]
pub struct NyaSelect {
    metrics: Option<UiMetrics>,
    state: Entity<NyaSelectState>,
    appearance: bool,
    placeholder_content: Option<AnyElement>,
    on_open: Option<NyaSelectOpenHandler>,
}

impl NyaSelect {
    pub fn new(state: &Entity<NyaSelectState>) -> Self {
        Self {
            state: state.clone(),
            metrics: None,
            appearance: true,
            placeholder_content: None,
            on_open: None,
        }
    }

    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }

    pub fn metrics(mut self, metrics: UiMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }

    pub fn placeholder_content(mut self, content: impl IntoElement) -> Self {
        self.placeholder_content = Some(content.into_any_element());
        self
    }

    /// Runs immediately before pointer activation opens the menu.
    pub fn on_open(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_open = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NyaSelect {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            metrics,
            state,
            appearance,
            placeholder_content,
            on_open,
        } = self;
        let metrics = metrics.unwrap_or_else(|| crate::sizing::window_ui_metrics(window, cx));
        let select = state.update(cx, |state, cx| {
            state.render_control(
                metrics,
                appearance,
                placeholder_content.is_some(),
                window,
                cx,
            )
        });
        // GPUI's select fixes placeholder text to the muted theme color. Overlay only the
        // opt-in placeholder content so saved values can use distinct status styling without
        // changing menu data.
        let content = if let Some(content) = placeholder_content {
            div()
                .relative()
                .size_full()
                .child(select)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(12.))
                        .right(px(32.))
                        .text_size(crate::typography::UI_BODY_REMS)
                        .flex()
                        .items_center()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(content),
                )
                .into_any_element()
        } else {
            select
        };
        div()
            .relative()
            .size_full()
            .when_some(on_open, |this, handler| {
                this.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    handler(window, cx);
                })
            })
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{AppContext as _, TestAppContext};

    use super::{NyaSelectOption, NyaSelectState, auto_option_tooltip, text_width_units};
    use crate::sizing::{NYA_FORM_CONTROL_HEIGHT_PX, form_control_size};
    use gpui_kit::component::select::SelectItem as _;

    struct MixedCheckboxFixture {
        focus_events: Vec<bool>,
        checked: bool,
        mixed: bool,
    }
    impl gpui::Render for MixedCheckboxFixture {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, div, px};
            div()
                .id("mixed-checkbox-parent")
                .tab_group()
                .w(px(200.))
                .h(px(32.))
                .child(
                    super::NyaCheckbox::new("mixed-checkbox")
                        .label("All")
                        .checked(self.checked)
                        .indeterminate(self.mixed)
                        .on_focus_change(cx.listener(|this, focused, _, cx| {
                            this.focus_events.push(*focused);
                            cx.notify();
                        }))
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.checked = *checked;
                            this.mixed = false;
                            cx.notify();
                        })),
                )
        }
    }
    #[gpui::test]
    fn indeterminate_checkbox_activates_to_checked_and_keeps_keyboard_control(
        cx: &mut TestAppContext,
    ) {
        use gpui::{point, px};
        cx.update(gpui_kit::init);
        let (checkbox, ref mut visual) = cx.add_window_view(|_, _| MixedCheckboxFixture {
            focus_events: Vec::new(),
            checked: false,
            mixed: true,
        });
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.activate_window();
            _ = window.draw(cx);
        });
        visual.update(|window, cx| {
            window.focus_next(cx);
            assert!(window.focused(cx).is_some());
        });
        visual.simulate_click(point(px(7.), px(7.)), Default::default());
        visual.run_until_parked();
        checkbox.read_with(visual, |checkbox, _| {
            assert!(checkbox.checked);
            assert!(!checkbox.mixed);
        });
        visual.update(|window, cx| {
            _ = window.draw(cx);
        });
        let key = gpui::Keystroke::parse("space").unwrap();
        visual.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        visual.simulate_event(gpui::KeyUpEvent { keystroke: key });
        visual.run_until_parked();
        checkbox.read_with(visual, |checkbox, _| assert!(!checkbox.checked));
        checkbox.read_with(visual, |checkbox, _| {
            assert_eq!(checkbox.focus_events, [true])
        });
        visual.update(|window, cx| {
            window.blur(cx);
            _ = window.draw(cx);
        });
        visual.run_until_parked();
        checkbox.read_with(visual, |checkbox, _| {
            assert_eq!(checkbox.focus_events, [true, false])
        });
    }

    #[gpui::test]
    fn popup_query_tracks_select_close_rebuild_and_window_isolation(cx: &mut TestAppContext) {
        use crate::menu::nya_popup_is_active;
        use gpui::{point, px};
        cx.update(gpui_kit::init);
        let (select, ref mut first) = cx.add_window_view(|_, cx| {
            NyaSelectState::new(cx, vec![NyaSelectOption::new("one", "One")], None)
        });
        first.run_until_parked();
        first.update(|window, cx| {
            _ = window.draw(cx);
            assert!(!nya_popup_is_active(window, cx));
        });
        first.simulate_click(point(px(10.), px(10.)), Default::default());
        first.run_until_parked();
        first.update(|window, cx| {
            _ = window.draw(cx);
            assert!(nya_popup_is_active(window, cx));
        });
        // The same global registry is queried from another window.
        let handle = first.add_window(|_, _| gpui::EmptyView);
        let mut second = gpui::VisualTestContext::from_window(handle.into(), first);
        second.update(|window, cx| assert!(!nya_popup_is_active(window, cx)));
        first.simulate_keystrokes("escape");
        first.run_until_parked();
        first.update(|window, cx| {
            _ = window.draw(cx);
            assert!(!nya_popup_is_active(window, cx));
        });
        first.simulate_click(point(px(10.), px(10.)), Default::default());
        first.run_until_parked();
        first.update(|window, cx| {
            assert!(nya_popup_is_active(window, cx));
            select.update(cx, |select, cx| select.dismiss_menu(cx));
            assert!(!nya_popup_is_active(window, cx));
            _ = window.draw(cx);
            assert!(
                !nya_popup_is_active(window, cx),
                "rebuilt component is closed"
            );
        });
        first.simulate_click(point(px(10.), px(10.)), Default::default());
        first.run_until_parked();
        first.update(|window, cx| assert!(nya_popup_is_active(window, cx)));
        let weak = select.downgrade();
        drop(select);
        first.update(|window, _| window.remove_window());
        first.run_until_parked();
        second.update(|window, cx| {
            assert!(weak.upgrade().is_none());
            assert!(!nya_popup_is_active(window, cx));
        });
    }

    #[test]
    fn selected_value_tracks_pre_render_updates() {
        let mut cx = TestAppContext::single();
        let select = cx.new(|cx| {
            NyaSelectState::new(
                cx,
                vec![
                    NyaSelectOption::new("light", "Light"),
                    NyaSelectOption::new("dark", "Dark"),
                ],
                Some("light".to_string()),
            )
        });

        assert_eq!(
            cx.read_entity(&select, |select, _| select
                .selected_value()
                .map(str::to_string)),
            Some("light".to_string())
        );

        select.update(&mut cx, |select, cx| {
            select.set_selected_value(Some("dark".to_string()), cx);
        });
        assert_eq!(
            cx.read_entity(&select, |select, _| select
                .selected_value()
                .map(str::to_string)),
            Some("dark".to_string())
        );
    }

    #[test]
    fn shared_options_keep_the_same_catalog_arc() {
        let mut cx = TestAppContext::single();
        let options: Arc<[NyaSelectOption]> = vec![
            NyaSelectOption::new("light", "Light"),
            NyaSelectOption::new("dark", "Dark"),
        ]
        .into();
        let select = cx.new(|cx| {
            NyaSelectState::new_shared(cx, Arc::clone(&options), Some("light".to_string()))
        });

        select.update(&mut cx, |select, cx| {
            select.set_options_shared(Arc::clone(&options), cx);
            assert!(Arc::ptr_eq(&select.options, &options));
            assert!(!select.options_dirty);
        });
    }

    #[gpui::test]
    fn selected_value_sync_only_runs_when_dirty(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let cx = &mut cx.add_empty_window();
        cx.update(|window, cx| {
            let select = cx.new(|cx| {
                NyaSelectState::new(
                    cx,
                    vec![
                        NyaSelectOption::new("light", "Light"),
                        NyaSelectOption::new("dark", "Dark"),
                    ],
                    Some("light".to_string()),
                )
            });

            select.update(cx, |select, cx| {
                select.ensure_component(window, cx);
                assert!(!select.selected_dirty);

                select.set_selected_value(Some("light".to_string()), cx);
                assert!(!select.selected_dirty);

                select.set_selected_value(Some("dark".to_string()), cx);
                assert!(select.selected_dirty);

                select.sync_selected_value(window, cx);
                assert!(!select.selected_dirty);
            });
        });
    }

    #[test]
    fn select_uses_standard_form_control_size() {
        assert_eq!(NYA_FORM_CONTROL_HEIGHT_PX, 32.);
        assert_eq!(form_control_size(), gpui_kit::component::Size::Medium);
    }

    #[test]
    fn font_names_use_ui_titles_regardless_of_their_script() {
        let mut cx = TestAppContext::single();
        let options = ["Inter", "宋体", "微软雅黑"]
            .map(|family| NyaSelectOption::new(family, family).font_family(family));
        let select = cx.new(|cx| NyaSelectState::new(cx, options.to_vec(), None));
        let items = cx.read_entity(&select, |select, _| select.items());
        for item in items {
            assert_eq!(item.title().as_ref(), item.value());
            assert!(
                item.display_title().is_none(),
                "font names inherit the UI font"
            );
            assert_eq!(item.font_family.as_deref(), Some(item.value().as_str()));
        }
    }

    #[test]
    fn only_options_wider_than_the_menu_gain_a_tooltip() {
        assert_eq!(auto_option_tooltip("Light", None), None);
        assert_eq!(auto_option_tooltip("COM3", None), None);
        assert_eq!(
            auto_option_tooltip("abcdefghijklmnopqrstuvwx", None),
            None,
            "exactly at the threshold still fits"
        );
        assert_eq!(
            auto_option_tooltip("abcdefghijklmnopqrstuvwxy", None).as_deref(),
            Some("abcdefghijklmnopqrstuvwxy")
        );
        assert_eq!(
            auto_option_tooltip("COM12", Some("USB-SERIAL CH340 · USB 1a86:7523")).as_deref(),
            Some("COM12 · USB-SERIAL CH340 · USB 1a86:7523")
        );
    }

    #[test]
    fn wide_script_labels_count_two_cells() {
        // Six CJK characters are as wide as twelve half-width ones.
        assert_eq!(text_width_units("生产环境分组"), 12);
        assert_eq!(
            auto_option_tooltip("生产环境分组", None),
            None,
            "half-width capacity still fits the wide label"
        );
        assert_eq!(
            auto_option_tooltip("生产环境分组", Some("东京机房 生产环境")).as_deref(),
            Some("生产环境分组 · 东京机房 生产环境")
        );
        assert_eq!(
            auto_option_tooltip("Production / Tokyo / Datacenter A", None).as_deref(),
            Some("Production / Tokyo / Datacenter A")
        );
    }

    #[test]
    fn option_text_reaches_the_menu_row_and_the_closed_selector() {
        use gpui_kit::component::select::SelectItem as _;

        let mut cx = TestAppContext::single();
        let select = cx.new(|cx| {
            NyaSelectState::new(
                cx,
                vec![
                    NyaSelectOption::new("light", "Light"),
                    NyaSelectOption::new("dark", "Dark")
                        .subtitle("C:\\Users\\dyq\\.config\\nyaterm\\themes"),
                    NyaSelectOption::new("font", "JetBrainsMono Nerd Font Mono")
                        .font_family("JetBrainsMono Nerd Font Mono"),
                    NyaSelectOption::new("custom", "Production / Tokyo")
                        .tooltip("Hand written hint"),
                ],
                None,
            )
        });
        let items = cx.read_entity(&select, |select, _| select.items());

        assert_eq!(items[0].tooltip, None, "short labels stay silent");
        assert!(items[0].display_title().is_none());
        assert_eq!(
            items[1].tooltip.as_deref(),
            Some("Dark · C:\\Users\\dyq\\.config\\nyaterm\\themes")
        );
        assert!(items[1].display_title().is_some(), "clipped subtitle row");
        assert_eq!(
            items[2].tooltip.as_deref(),
            Some("JetBrainsMono Nerd Font Mono"),
            "a long plain label reports itself in the closed selector too"
        );
        assert!(items[2].display_title().is_some());
        assert_eq!(
            items[3].tooltip.as_deref(),
            Some("Hand written hint"),
            "an explicit tooltip wins over the derived one"
        );
        assert_eq!(items[3].title().as_ref(), "Production / Tokyo");
    }
}
