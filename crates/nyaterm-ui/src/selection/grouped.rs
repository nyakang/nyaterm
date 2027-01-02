use crate::visual::radius;
use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, App, Context, Entity, HighlightStyle, ListOffset, ListState, SharedString,
    StyledText, Subscription, Window, div, list, prelude::*, px, svg,
};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, ThemeStyled as _, select::Caret};

use super::{NyaSelectEvent, NyaSelectOption, NyaSelectState};
use crate::{
    NyaInputEvent, NyaInputState, NyaPopover, NyaPopoverAlign, NyaPopoverPlacement,
    NyaScrollable as _, NyaSearchInput, NyaTooltip,
    sizing::{UiMetrics, form_control_size},
    theme_bridge::input_surface_color,
    typography::{UI_BODY_REMS, UI_COMPACT_REMS},
};

/// A folder in display order. Depth zero starts a new top-level branch.
#[derive(PartialEq, Eq)]
pub struct NyaSelectGroup {
    id: String,
    label: SharedString,
    depth: usize,
}

impl NyaSelectGroup {
    pub fn new(id: String, label: impl Into<SharedString>, depth: usize) -> Self {
        Self {
            id,
            label: label.into(),
            depth,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Folder(usize),
    Item(usize),
}

struct Menu {
    input: Entity<NyaInputState>,
    _subscription: Subscription,
    scroll: ListState,
    metrics: UiMetrics,
    query: String,
    counts: Vec<usize>,
    rows: Vec<Row>,
    cursor: usize,
    searching: bool,
}

pub(super) struct GroupedSelect {
    tree: GroupTree,
    menu: Option<Menu>,
    inline: bool,
    narrow: bool,
    empty: SharedString,
    no_matches: SharedString,
}

impl GroupedSelect {
    pub(super) fn inline_focus(&self, cx: &App) -> Option<gpui::FocusHandle> {
        self.menu
            .as_ref()
            .filter(|_| self.inline)
            .map(|menu| menu.input.read(cx).component_focus_handle(cx))
    }

    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.menu.as_ref().is_some_and(|menu| {
            menu.input
                .read(cx)
                .component_focus_handle(cx)
                .is_focused(window)
        })
    }
}

struct GroupTree {
    groups: Vec<NyaSelectGroup>,
    paths: Vec<String>,
    normalized_paths: Vec<String>,
    parents: Vec<Option<usize>>,
    by_id: HashMap<String, usize>,
    collapsed: HashSet<String>,
}

impl GroupTree {
    fn new(groups: Vec<NyaSelectGroup>) -> Self {
        let mut ancestors = Vec::new();
        let mut paths: Vec<String> = Vec::with_capacity(groups.len());
        let mut parents = Vec::with_capacity(groups.len());
        let mut by_id = HashMap::new();
        for (index, group) in groups.iter().enumerate() {
            by_id.insert(group.id.clone(), index);
            ancestors.truncate(group.depth);
            let parent = ancestors.last().copied();
            let path = match parent {
                Some(i) => format!("{} / {}", paths[i], group.label),
                None => group.label.to_string(),
            };
            paths.push(path);
            parents.push(parent);
            ancestors.push(index);
        }
        Self {
            normalized_paths: paths.iter().map(|path| path.to_lowercase()).collect(),
            groups,
            paths,
            parents,
            by_id,
            collapsed: HashSet::new(),
        }
    }

    fn group(&self, option: &NyaSelectOption) -> Option<usize> {
        self.by_id.get(option.group_id.as_ref()?).copied()
    }

    fn reveal(&mut self, item: &NyaSelectOption) {
        let mut parent = self.group(item);
        while let Some(index) = parent {
            self.collapsed.remove(&self.groups[index].id);
            parent = self.parents[index];
        }
    }

    fn counts(&self, options: &[NyaSelectOption]) -> Vec<usize> {
        let mut counts = vec![0; self.groups.len()];
        for index in options.iter().filter_map(|item| self.group(item)) {
            counts[index] += 1;
        }
        for (index, parent) in self.parents.iter().enumerate().rev() {
            if let Some(parent) = parent {
                counts[*parent] += counts[index];
            }
        }
        counts
    }

    fn rows(&self, options: &[NyaSelectOption], query: &str) -> Vec<Row> {
        if !query.is_empty() {
            let words: Vec<_> = query.split_whitespace().collect();
            return options
                .iter()
                .enumerate()
                .filter(|(_, item)| {
                    let path = self
                        .group(item)
                        .map(|i| self.normalized_paths[i].as_str())
                        .unwrap_or_default();
                    words
                        .iter()
                        .all(|word| path.contains(word) || item.matches_query(word))
                })
                .map(|(i, _)| Row::Item(i))
                .collect();
        }
        let mut rows = Vec::new();
        let mut root = Vec::new();
        let mut children = vec![Vec::new(); self.groups.len()];
        for (index, option) in options.iter().enumerate() {
            let group = self.group(option);
            match group {
                Some(i) => children[i].push(Row::Item(index)),
                None if option.pinned => rows.push(Row::Item(index)),
                None => root.push(Row::Item(index)),
            }
        }
        // Mark ancestors before applying folds so empty branches disappear even
        // when the first matching item is several levels below a closed folder.
        let mut visible: Vec<_> = children.iter().map(|items| !items.is_empty()).collect();
        for (index, parent) in self.parents.iter().enumerate().rev() {
            if visible[index]
                && let Some(parent) = parent
            {
                visible[*parent] = true;
            }
        }
        let mut folded = None;
        for (index, group) in self.groups.iter().enumerate() {
            if !visible[index] || folded.is_some_and(|depth| group.depth > depth) {
                continue;
            }
            rows.push(Row::Folder(index));
            folded =
                (query.is_empty() && self.collapsed.contains(&group.id)).then_some(group.depth);
            if folded.is_none() {
                rows.append(&mut children[index]);
            }
        }
        rows.extend(root);
        rows
    }
}

impl NyaSelectState {
    /// Enable searchable grouped choices, including catalogs with only root items.
    pub fn set_groups(&mut self, groups: Vec<NyaSelectGroup>, cx: &mut Context<Self>) {
        if self
            .grouped
            .as_ref()
            .is_some_and(|picker| picker.tree.groups == groups)
        {
            return;
        }
        if self.state.is_some() {
            self.dismiss_menu(cx);
        }
        let mut tree = GroupTree::new(groups);
        if let Some(previous) = self.grouped.as_mut() {
            tree.collapsed = std::mem::take(&mut previous.tree.collapsed);
            tree.collapsed.retain(|id| tree.by_id.contains_key(id));
            previous.tree = tree;
        } else {
            self.grouped = Some(Box::new(GroupedSelect {
                tree,
                menu: None,
                inline: false,
                narrow: false,
                empty: SharedString::default(),
                no_matches: SharedString::default(),
            }));
        }
        self.refresh_groups(cx);
        cx.notify();
    }

    /// Inline catalogs use the parent's width and stay open after selection.
    pub fn set_group_presentation(
        &mut self,
        inline: bool,
        narrow: bool,
        empty: impl Into<SharedString>,
        no_matches: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.grouped.as_mut() else {
            return;
        };
        let (empty, no_matches) = (empty.into(), no_matches.into());
        if picker.inline == inline
            && picker.narrow == narrow
            && picker.empty == empty
            && picker.no_matches == no_matches
        {
            return;
        }
        if picker.inline != inline {
            picker.menu = None;
        } else if picker.narrow != narrow
            && let Some(menu) = &picker.menu
        {
            menu.scroll.remeasure();
        }
        picker.inline = inline;
        picker.narrow = narrow;
        picker.empty = empty;
        picker.no_matches = no_matches;
        cx.notify();
    }

    pub(super) fn prepare_inline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .grouped
            .as_ref()
            .is_some_and(|picker| picker.inline && picker.menu.is_none())
        {
            self.open_groups(window, cx);
        }
    }

    pub(super) fn close_groups(&mut self) {
        if let Some(picker) = self.grouped.as_mut() {
            picker.menu = None;
        }
    }

    pub(super) fn refresh_groups(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.grouped.as_mut() else {
            return;
        };
        let Some(menu) = picker.menu.as_mut() else {
            return;
        };
        let query = menu.input.read(cx).value(cx).trim().to_lowercase();
        let selected = self.selected_value.as_deref();
        let rows = picker.tree.rows(&self.options, &query);
        menu.searching = !query.is_empty();
        menu.query = query;
        let chosen = rows.iter().position(|row| {
            matches!(row, Row::Item(i) if !menu.searching && selected == Some(&self.options[*i].value))
        });
        menu.cursor = chosen
            .or_else(|| {
                rows.iter()
                    .position(|row| matches!(row, Row::Item(i) if !self.options[*i].disabled))
            })
            .unwrap_or(0);
        if !menu.searching {
            menu.counts = picker.tree.counts(&self.options);
        }
        menu.scroll.reset_with_uniform_height(
            rows.len(),
            item_height(menu.metrics, picker.narrow || menu.searching),
        );
        menu.rows = rows;
        if chosen.is_some() {
            menu.scroll.scroll_to(ListOffset {
                item_ix: menu.cursor.saturating_sub(1),
                ..Default::default()
            });
        }
        cx.notify();
    }

    fn open_groups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let selected = self.selected_index().map(|index| index.row);
        let Some(picker) = self.grouped.as_mut() else {
            return;
        };
        if let Some(index) = selected {
            picker.tree.reveal(&self.options[index]);
        }
        let input = cx.new(|cx| {
            NyaInputState::single_line(cx, "")
                .placeholder(self.search_placeholder.clone().unwrap_or_default())
        });
        let inline = picker.inline;
        let subscription = cx.subscribe(&input, move |this, _, event, cx| match event {
            NyaInputEvent::Changed(_) => this.refresh_groups(cx),
            NyaInputEvent::Blurred(_) if !inline => {
                this.close_groups();
                cx.notify();
            }
            _ => {}
        });
        if !inline {
            input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
        }
        let rows = picker.tree.rows(&self.options, "");
        let cursor = selected
            .and_then(|i| rows.iter().position(|row| *row == Row::Item(i)))
            .unwrap_or(0);
        let metrics = crate::sizing::window_ui_metrics(window, cx);
        let row_height = item_height(metrics, picker.narrow);
        let scroll = ListState::new(rows.len(), gpui::ListAlignment::Top, px(100.))
            .with_uniform_item_height(row_height);
        if cursor > 0 {
            scroll.scroll_to(ListOffset {
                item_ix: cursor - 1,
                ..Default::default()
            });
        }
        picker.menu = Some(Menu {
            input,
            _subscription: subscription,
            metrics,
            query: String::new(),
            counts: picker.tree.counts(&self.options),
            scroll,
            rows,
            cursor,
            searching: false,
        });
        cx.notify();
    }

    fn activate(
        &mut self,
        index: usize,
        target: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.grouped.as_mut() else {
            return;
        };
        let Some(menu) = picker.menu.as_mut() else {
            return;
        };
        let Some(&row) = menu.rows.get(index) else {
            return;
        };
        if self.disabled {
            return;
        }
        // A catalog update between pointer down and click can reuse the row index.
        if target.is_some_and(|id| id != picker.tree.row_target(row, &self.options).as_ref()) {
            return;
        }
        match row {
            Row::Folder(i) if !menu.searching => {
                let id = &picker.tree.groups[i].id;
                if !picker.tree.collapsed.remove(id) {
                    picker.tree.collapsed.insert(id.clone());
                }
                let rows = picker.tree.rows(&self.options, "");
                let offset = menu.scroll.logical_scroll_top();
                menu.scroll.reset_with_uniform_height(
                    rows.len(),
                    item_height(menu.metrics, picker.narrow),
                );
                menu.scroll.scroll_to(offset);
                menu.rows = rows;
                menu.cursor = index;
            }
            Row::Item(i) if !self.options[i].disabled => {
                self.selected_value = Some(self.options[i].value.clone());
                cx.emit(NyaSelectEvent::Changed(self.selected_value.clone()));
                if picker.inline {
                    picker.tree.reveal(&self.options[i]);
                    menu.cursor = index;
                    menu.input
                        .update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
                } else {
                    picker.menu = None;
                    window.focus(&self.focus, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn navigate(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(menu) = self
            .grouped
            .as_mut()
            .and_then(|picker| picker.menu.as_mut())
        else {
            return;
        };
        let mut index = menu.cursor;
        loop {
            index = if down {
                index + 1
            } else if index > 0 {
                index - 1
            } else {
                return;
            };
            let Some(row) = menu.rows.get(index) else {
                return;
            };
            let skip = match row {
                Row::Folder(_) => menu.searching,
                Row::Item(i) => self.options[*i].disabled,
            };
            if !skip {
                break;
            }
        }
        menu.cursor = index;
        menu.scroll.scroll_to_reveal_item(index);
        cx.notify();
    }

    fn set_folder_expanded(
        &mut self,
        index: usize,
        target: &str,
        expanded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.grouped.as_ref() else {
            return;
        };
        let Some(menu) = picker.menu.as_ref() else {
            return;
        };
        let Some(Row::Folder(folder)) = menu.rows.get(index) else {
            return;
        };
        // Expand/Collapse requests are idempotent; Click and Enter toggle.
        if !menu.searching
            && picker
                .tree
                .collapsed
                .contains(&picker.tree.groups[*folder].id)
                == expanded
        {
            self.activate(index, Some(target), window, cx);
        }
    }

    pub(super) fn render_grouped(
        &self,
        picker: &GroupedSelect,
        metrics: UiMetrics,
        appearance: bool,
        custom_placeholder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if picker.inline {
            return picker
                .menu
                .as_ref()
                .map(|menu| menu.render(metrics, picker, window, cx))
                .unwrap_or_else(|| div().into_any_element());
        }
        let open = picker.menu.is_some();
        let selected = self.selected_index().map(|index| &self.options[index.row]);
        let label = selected
            .map(|item| item.label.clone())
            .unwrap_or_else(|| self.placeholder.clone());
        let focused = open || self.focus.is_focused(window);
        let theme = cx.theme();
        let trigger = div()
            .id("grouped-trigger")
            .w_full()
            .min_w_0()
            .h(px(metrics.form_control_height()))
            .flex()
            .items_center()
            .gap_2()
            .px(px(10.))
            .when(appearance, |el| {
                el.rounded(theme.radius)
                    .border_1()
                    .bg(input_surface_color(cx))
                    .border_color(if focused { theme.ring } else { theme.input })
                    .when(focused, |el| el.focus_ring_style(window, cx))
            })
            .when(self.disabled, |el| el.opacity(0.5))
            .when(selected.is_none(), |el| {
                el.text_color(theme.muted_foreground)
            })
            .text_size(UI_BODY_REMS)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(selected.is_some() || !custom_placeholder, |el| {
                        el.child(label.clone())
                    }),
            )
            .child(Caret::new(form_control_size()))
            .when_some(selected.filter(|_| !open), |el, item| {
                let detail = picker.tree.tooltip(item);
                el.tooltip(move |window, cx| NyaTooltip::new(detail.clone()).build(window, cx))
            })
            .when(!self.disabled && !open, |el| {
                el.on_click(cx.listener(|this, _, window, cx| this.open_groups(window, cx)))
            });
        let content = picker
            .menu
            .as_ref()
            .map(|menu| menu.render(metrics, picker, window, cx));
        let popover = NyaPopover::new("grouped-popup", trigger, div().children(content))
            .placement(NyaPopoverPlacement::Bottom)
            .align(NyaPopoverAlign::Start)
            .offset(px(4.))
            .appearance(false)
            .trigger_click(false)
            .open(open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.close_groups();
                    cx.notify();
                }
            }));
        let owner = cx.entity();
        gpui_base::Select::new(("grouped-select", owner.entity_id().as_u64()))
            .w_full()
            .min_w_0()
            .open(open)
            .disabled(self.disabled)
            .focus_handle(&self.focus)
            .accessibility_value(label)
            .on_open_change(move |open, window, cx| {
                owner.update(cx, |this, cx| {
                    if open {
                        this.open_groups(window, cx);
                    } else {
                        this.close_groups();
                        cx.notify();
                    }
                })
            })
            .child(popover)
            .into_any_element()
    }
}

struct RowLayout {
    height: gpui::Pixels,
    narrow: bool,
    focused: bool,
}

fn highlight(text: SharedString, query: &str, color: gpui::Hsla) -> StyledText {
    if query.is_empty() {
        return StyledText::new(text);
    }
    // Lowercasing may change UTF-8 lengths. Offset only at original character boundaries.
    let mut normalized = String::new();
    let mut offsets = Vec::new();
    for (i, ch) in text.char_indices() {
        normalized.extend(ch.to_lowercase());
        offsets.resize(normalized.len(), i);
    }
    offsets.push(text.len());
    let mut ranges = query
        .split_whitespace()
        .flat_map(|word| {
            normalized
                .match_indices(word)
                .map(|(start, found)| offsets[start]..offsets[start + found.len()])
        })
        .collect::<Vec<_>>();
    ranges.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && last.end >= range.start
        {
            last.end = last.end.max(range.end);
        } else if !range.is_empty() {
            merged.push(range);
        }
    }
    StyledText::new(text).with_highlights(merged.into_iter().map(|range| {
        (
            range,
            HighlightStyle {
                color: Some(color),
                font_weight: Some(gpui::FontWeight::BOLD),
                ..Default::default()
            },
        )
    }))
}

fn item_height(metrics: UiMetrics, two_lines: bool) -> gpui::Pixels {
    px(if two_lines {
        metrics.text_height(48., 2)
    } else {
        metrics.text_height(40., 1)
    })
}

impl Menu {
    fn render(
        &self,
        metrics: UiMetrics,
        picker: &GroupedSelect,
        window: &mut Window,
        cx: &mut Context<NyaSelectState>,
    ) -> AnyElement {
        let size = window.viewport_size();
        let width = px(metrics.scale_px(500.)).min(size.width - px(20.));
        let inline = picker.inline;
        let narrow = if inline {
            picker.narrow
        } else {
            width < px(metrics.scale_px(460.))
        };
        let item_height = item_height(metrics, narrow || self.searching);
        let folder_height = px(metrics.text_height(32., 1));
        let height = self
            .rows
            .iter()
            .take(7)
            .map(|row| {
                if matches!(row, Row::Folder(_)) {
                    folder_height
                } else {
                    item_height
                }
            })
            .fold(px(0.), |a, b| a + b)
            .min(size.height * 0.5 - px(76.))
            .max(item_height);
        let state = cx.entity();
        let enter = state.clone();
        let escape = state.clone();
        let search = NyaSearchInput::new("grouped-search", &self.input)
            .metrics(metrics)
            .bare()
            .on_vertical_navigation(cx.listener(|this, down, _, cx| this.navigate(*down, cx)))
            .on_plain_enter(move |window, cx| {
                enter.update(cx, |this, cx| {
                    if let Some(menu) = this
                        .grouped
                        .as_ref()
                        .and_then(|picker| picker.menu.as_ref())
                    {
                        this.activate(menu.cursor, None, window, cx);
                    }
                })
            })
            .on_escape(move |window, cx| {
                escape.update(cx, |this, cx| {
                    if inline {
                        if let Some(menu) = this.grouped.as_ref().and_then(|g| g.menu.as_ref()) {
                            menu.input.update(cx, |input, cx| input.clear(cx));
                        }
                        this.refresh_groups(cx);
                    } else {
                        this.close_groups();
                        window.focus(&this.focus, cx);
                    }
                    cx.notify();
                })
            });
        let focused = picker.has_focus(window, cx);
        let list = list(self.scroll.clone(), move |index, _, cx| {
            let select = state.read(cx);
            if let Some(picker) = select.grouped.as_ref()
                && let Some(menu) = picker.menu.as_ref()
                && let Some(row) = menu.rows.get(index)
            {
                let height = if matches!(row, Row::Folder(_)) {
                    folder_height
                } else {
                    item_height
                };
                menu.row(
                    index,
                    &picker.tree,
                    &state,
                    RowLayout {
                        height,
                        narrow,
                        focused,
                    },
                    cx,
                )
            } else {
                div().into_any_element()
            }
        })
        .size_full();
        let theme = cx.theme();
        div()
            .when(inline, |el| el.size_full())
            .when(!inline, |el| el.w(width).shadow_md())
            .flex()
            .flex_col()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .child(
                div()
                    .w_full()
                    .px_1()
                    .py_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(search),
            )
            .child(
                div()
                    .relative()
                    .m_1()
                    .when(inline, |el| el.flex_1().min_h_0())
                    .when(!inline, |el| el.h(height))
                    .when(self.rows.is_empty(), |el| {
                        el.flex()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .text_color(theme.muted_foreground)
                            .text_size(UI_COMPACT_REMS)
                            .child(
                                Icon::new(IconName::Inbox)
                                    .size(px(22.))
                                    .text_color(theme.muted_foreground),
                            )
                            .child(if self.searching {
                                picker.no_matches.clone()
                            } else {
                                picker.empty.clone()
                            })
                    })
                    .when(!self.rows.is_empty(), |el| {
                        el.child(
                            div()
                                .id("grouped-tree")
                                .role(gpui::Role::Tree)
                                .size_full()
                                .child(list),
                        )
                        .vertical_scrollbar(&self.scroll)
                    }),
            )
            .into_any_element()
    }

    fn row(
        &self,
        index: usize,
        picker: &GroupTree,
        state: &Entity<NyaSelectState>,
        layout: RowLayout,
        cx: &App,
    ) -> AnyElement {
        let select = state.read(cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let RowLayout {
            height,
            narrow,
            focused,
        } = layout;
        let (depth, label, subtitle, detail, selected, disabled) = match self.rows[index] {
            Row::Folder(i) => {
                let group = &picker.groups[i];
                (
                    group.depth,
                    group.label.clone(),
                    None,
                    picker.paths[i].clone(),
                    false,
                    self.searching,
                )
            }
            Row::Item(i) => {
                let option = &select.options[i];
                let depth = picker
                    .group(option)
                    .map_or(0, |g| picker.groups[g].depth + 1);
                (
                    if self.searching { 0 } else { depth },
                    option.label.clone(),
                    option.subtitle.clone(),
                    picker.detail(option),
                    select.selected_value() == Some(&option.value),
                    option.disabled,
                )
            }
        };
        let detail: SharedString = detail.into();
        let tooltip = match self.rows[index] {
            Row::Folder(_) => detail.clone(),
            Row::Item(i) => select.options[i]
                .tooltip
                .clone()
                .unwrap_or_else(|| detail.clone()),
        };
        let target = picker.row_target(self.rows[index], &select.options);
        let state = state.clone();
        div()
            .id(target.clone())
            .debug_selector(move || format!("grouped-row-{index}"))
            .role(gpui::Role::TreeItem)
            // The row text is rendered by descendants that are intentionally
            // not separate accessibility nodes. Keep the complete path and
            // endpoint in one announcement for both folders and candidates.
            .aria_label(detail.clone())
            // `aria-selected` describes the value currently chosen in the
            // control. Keyboard focus is represented by the highlighted row
            // and must not be announced as a selection change.
            .aria_selected(selected)
            .aria_disabled(disabled)
            .aria_level(depth + 1)
            .w_full()
            .h(height)
            .flex()
            .items_center()
            .gap_2()
            .pl(px(10. + 16. * depth.min(if narrow { 4 } else { 10 }) as f32))
            .pr_2()
            .rounded(radius::SMALL)
            .text_size(UI_BODY_REMS)
            .when(selected, |el| {
                el.bg(theme.list_active).text_color(theme.primary)
            })
            .when(index == self.cursor && focused, |el| {
                el.border_1().border_color(theme.ring)
            })
            .when(!disabled, |el| {
                let mut el = el;
                if matches!(self.rows[index], Row::Folder(_)) {
                    for (action, expanded) in [
                        (gpui::AccessibleAction::Expand, true),
                        (gpui::AccessibleAction::Collapse, false),
                    ] {
                        let owner = state.clone();
                        let action_target = target.clone();
                        el = el.on_a11y_action(action, move |_, window, cx| {
                            owner.update(cx, |this, cx| {
                                this.set_folder_expanded(
                                    index,
                                    &action_target,
                                    expanded,
                                    window,
                                    cx,
                                )
                            })
                        });
                    }
                }
                let owner = state.clone();
                let action_target = target.clone();
                el.cursor_pointer()
                    .hover(|el| el.bg(theme.list_hover))
                    .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                        owner.update(cx, |this, cx| {
                            this.activate(index, Some(&action_target), window, cx)
                        })
                    })
                    .on_mouse_down(gpui::MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, window, cx| {
                        state.update(cx, |this, cx| {
                            this.activate(index, Some(&target), window, cx)
                        })
                    })
            })
            .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
            .map(|el| match self.rows[index] {
                Row::Folder(i) => {
                    let closed = !self.searching && picker.collapsed.contains(&picker.groups[i].id);
                    el.aria_expanded(!closed)
                        .child(
                            svg()
                                .path(if closed {
                                    "icons/menu/chevron-right.svg"
                                } else {
                                    "icons/chevron-down.svg"
                                })
                                .size(px(13.))
                                .text_color(muted),
                        )
                        .child(
                            svg()
                                .path("icons/conn/folder.svg")
                                .size(px(16.))
                                .text_color(muted),
                        )
                        .text_color(muted)
                        .text_size(UI_COMPACT_REMS)
                        .font_weight(gpui::FontWeight::MEDIUM)
                }
                Row::Item(_) => el.when(disabled, |el| el.opacity(0.5)),
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .when(narrow || self.searching, |el| el.flex_col())
                    .when(!narrow && !self.searching, |el| {
                        el.items_center().justify_between().gap_2()
                    })
                    .child(div().min_w_0().truncate().child(highlight(
                        label,
                        &self.query,
                        theme.primary,
                    )))
                    .when_some(subtitle, |el, text| {
                        let text = if self.searching
                            && let Row::Item(i) = self.rows[index]
                            && let Some(group) = picker.group(&select.options[i])
                        {
                            format!("{}  ·  {}", picker.paths[group], text).into()
                        } else {
                            text
                        };
                        el.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(muted)
                                .text_size(UI_COMPACT_REMS)
                                .child(highlight(text, &self.query, theme.primary)),
                        )
                    }),
            )
            .map(|el| match self.rows[index] {
                Row::Folder(i) => el.child(
                    div()
                        .text_size(UI_COMPACT_REMS)
                        .text_color(muted)
                        .child(self.counts[i].to_string()),
                ),
                _ => el,
            })
            .when(selected, |el| {
                el.child(
                    Icon::new(IconName::Check)
                        .size(px(16.))
                        .text_color(theme.primary),
                )
            })
            .into_any_element()
    }
}

impl GroupTree {
    fn row_target(&self, row: Row, options: &[NyaSelectOption]) -> SharedString {
        match row {
            Row::Folder(i) => format!("folder-{}", self.groups[i].id).into(),
            Row::Item(i) => format!("item-{}", options[i].value).into(),
        }
    }

    fn tooltip(&self, item: &NyaSelectOption) -> SharedString {
        item.tooltip
            .clone()
            .unwrap_or_else(|| self.detail(item).into())
    }

    fn detail(&self, item: &NyaSelectOption) -> String {
        [
            Some(item.label.as_ref()),
            self.group(item).map(|i| self.paths[i].as_str()),
            item.subtitle.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::{GroupTree, NyaSelectGroup, NyaSelectOption, NyaSelectState, Row};
    use gpui::accesskit::{ActionRequest, NodeId, TreeId};
    use gpui::{AccessibleAction, Role, TestAppContext, VisualTestContext, point, px};

    fn accessible_row(visual: &mut VisualTestContext, label: &str) -> NodeId {
        visual.update(|window, _| {
            window
                .last_a11y_tree_update()
                .expect("accessibility tree")
                .nodes
                .iter()
                .find(|(_, node)| node.role() == Role::TreeItem && node.label() == Some(label))
                .map(|(id, _)| *id)
                .expect("accessible row")
        })
    }

    fn accessible_action(visual: &mut VisualTestContext, target: NodeId, action: AccessibleAction) {
        visual.simulate_accessibility_action(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: None,
        });
    }

    fn groups() -> Vec<NyaSelectGroup> {
        vec![
            NyaSelectGroup::new("a".into(), "Production", 0),
            NyaSelectGroup::new("b".into(), "Tokyo", 1),
            NyaSelectGroup::new("empty".into(), "Empty", 1),
            NyaSelectGroup::new("c".into(), "Tokyo", 0),
        ]
    }

    #[test]
    fn explicit_tooltip_overrides_grouped_hover_without_changing_accessible_detail() {
        let tree = GroupTree::new(groups());
        let item = NyaSelectOption::new("custom", "Gateway")
            .group_id(Some("b".into()))
            .subtitle("admin@one:2222")
            .tooltip("Custom explanation");
        assert_eq!(tree.tooltip(&item).as_ref(), "Custom explanation");
        assert_eq!(
            tree.detail(&item),
            "Gateway\nProduction / Tokyo\nadmin@one:2222"
        );
        assert_eq!(
            tree.tooltip(&options()[1]).as_ref(),
            tree.detail(&options()[1])
        );
    }

    fn options() -> Vec<NyaSelectOption> {
        vec![
            NyaSelectOption::new("none", "None").pinned(true),
            NyaSelectOption::new("first", "Gateway")
                .group_id(Some("b".into()))
                .subtitle("admin@one:2222"),
            NyaSelectOption::new("second", "Gateway")
                .group_id(Some("c".into()))
                .subtitle("root@two:22"),
            NyaSelectOption::new("other", "Local")
                .group_id(Some("missing".into()))
                .subtitle("HTTP"),
        ]
    }

    #[test]
    fn flat_search_matches_across_fields_without_losing_folds_or_orphans() {
        let mut picker = GroupTree::new(groups());
        let options = options();
        assert_eq!(picker.counts(&options), [1, 1, 0, 1]);
        picker.collapsed.insert("a".into());
        let folded = [
            Row::Item(0),
            Row::Folder(0),
            Row::Folder(3),
            Row::Item(2),
            Row::Item(3),
        ];
        assert_eq!(picker.rows(&options, ""), folded);
        for query in [
            "production",
            "production / tokyo",
            "admin",
            "2222",
            "tokyo admin 2222",
        ] {
            assert_eq!(picker.rows(&options, query), [Row::Item(1)]);
        }
        assert_eq!(picker.rows(&options, ""), folded);
        assert!(picker.rows(&options, "missing").is_empty());
        assert_eq!(
            picker.detail(&options[1]),
            "Gateway\nProduction / Tokyo\nadmin@one:2222"
        );
    }

    #[gpui::test]
    fn catalog_refresh_cannot_redirect_a_pending_click(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (select, ref mut visual) = cx.add_window_view(|_, cx| {
            let mut select = NyaSelectState::new(cx, options(), Some("none".into()));
            select.set_groups(Vec::new(), cx);
            select
        });
        visual.update(|window, cx| {
            select.update(cx, |select, cx| {
                select.open_groups(window, cx);
                let picker = select.grouped.as_ref().unwrap();
                let target = picker.tree.row_target(Row::Item(1), &select.options);
                let mut updated = options();
                updated.swap(1, 2);
                select.set_options(updated, cx);
                select.activate(1, Some(&target), window, cx);
                assert_eq!(select.selected_value(), Some("none"));
                select.activate(2, Some(&target), window, cx);
                assert_eq!(select.selected_value(), Some("first"));
            });
        });
    }

    #[gpui::test]
    fn grouped_select_filters_and_confirms_by_id_then_restores_focus(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (select, ref mut visual) = cx.add_window_view(|_, cx| {
            let mut select = NyaSelectState::new(cx, options(), Some("none".into()));
            select.set_groups(groups(), cx);
            select
        });
        visual.run_until_parked_with_frame();
        visual.simulate_click(point(px(12.), px(12.)), Default::default());
        visual.run_until_parked_with_frame();
        visual.update(|window, cx| assert!(select.read(cx).is_menu_focused(window, cx)));
        let folder = visual.debug_bounds("grouped-row-1").unwrap();
        visual.simulate_click(folder.center(), Default::default());
        visual.run_until_parked_with_frame();
        visual.update(|window, cx| {
            assert!(select.read(cx).is_menu_focused(window, cx));
            assert!(
                select
                    .read(cx)
                    .grouped
                    .as_ref()
                    .unwrap()
                    .tree
                    .collapsed
                    .contains("a")
            );
        });
        visual.simulate_keystrokes("g a t e down enter");
        visual.run_until_parked_with_frame();
        visual.update(|window, cx| {
            assert_eq!(select.read(cx).selected_value(), Some("second"));
            assert!(select.read(cx).is_focused(window, cx));
        });
        visual.simulate_keystrokes("enter");
        visual.run_until_parked_with_frame();
        visual.update(|window, cx| assert!(select.read(cx).is_menu_focused(window, cx)));
        visual.simulate_keystrokes("escape");
        visual.run_until_parked_with_frame();
        visual.update(|window, cx| {
            assert!(select.read(cx).is_focused(window, cx));
            assert!(select.read(cx).grouped.as_ref().unwrap().menu.is_none());
        });
    }

    #[gpui::test]
    fn grouped_select_exposes_candidates_to_accessibility(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (select, ref mut visual) = cx.add_window_view(|_, cx| {
            let mut select = NyaSelectState::new(cx, options(), Some("none".into()));
            select.set_groups(groups(), cx);
            select
        });
        assert!(visual.activate_accessibility());
        visual.run_until_parked_with_frame();
        visual.simulate_click(point(px(12.), px(12.)), Default::default());
        visual.run_until_parked_with_frame();
        visual.update(|window, cx| {
            let tree = window.last_a11y_tree_update().expect("accessibility tree");
            let options = tree
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == gpui::Role::TreeItem)
                .map(|(_, node)| (node.label(), node.is_selected()))
                .collect::<Vec<_>>();
            assert!(options.iter().any(|(label, _)| {
                *label == Some("Gateway\nProduction / Tokyo\nadmin@one:2222")
            }));
            assert!(
                options
                    .iter()
                    .any(|(label, selected)| *label == Some("None") && *selected == Some(true))
            );
            assert!(select.read(cx).is_menu_focused(window, cx));
        });
        let production = accessible_row(visual, "Production");
        for _ in 0..2 {
            accessible_action(visual, production, AccessibleAction::Collapse);
            visual.update(|window, cx| {
                let tree = window.last_a11y_tree_update().unwrap();
                let folder = tree.nodes.iter().find(|(id, _)| *id == production).unwrap();
                assert_eq!(folder.1.is_expanded(), Some(false));
                assert!(!tree.nodes.iter().any(|(_, node)| {
                    node.label() == Some("Gateway\nProduction / Tokyo\nadmin@one:2222")
                }));
                assert!(select.read(cx).is_menu_focused(window, cx));
            });
        }
        accessible_action(visual, production, AccessibleAction::Expand);
        accessible_action(visual, production, AccessibleAction::Expand);
        accessible_row(visual, "Gateway\nProduction / Tokyo\nadmin@one:2222");

        visual.simulate_keystrokes("g a t e down");
        visual.run_until_parked_with_frame();
        let second = accessible_row(visual, "Gateway\nTokyo\nroot@two:22");
        visual.update(|window, cx| {
            let tree = window.last_a11y_tree_update().unwrap();
            let row = tree.nodes.iter().find(|(id, _)| *id == second).unwrap();
            // Keyboard navigation highlights the row but does not change the
            // selected value exposed to assistive technology.
            assert_eq!(row.1.is_selected(), Some(false));
            assert_eq!(select.read(cx).selected_value(), Some("none"));
            assert!(
                tree.nodes
                    .iter()
                    .filter(|(_, node)| {
                        node.role() == Role::TreeItem && node.is_expanded().is_some()
                    })
                    .all(|(_, node)| {
                        node.is_disabled() && !node.supports_action(AccessibleAction::Click)
                    })
            );
        });
        accessible_action(visual, second, AccessibleAction::Click);
        visual.update(|window, cx| {
            assert_eq!(select.read(cx).selected_value(), Some("second"));
            assert!(select.read(cx).is_focused(window, cx));
            assert!(!select.read(cx).is_menu_focused(window, cx));
        });
    }
}
