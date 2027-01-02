mod controlled;

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, Focusable as _, Global,
    InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, WindowId, div,
    prelude::FluentBuilder as _, px, rgb,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{Cancel, Confirm};
pub use gpui_kit::component::menu::SubmenuAim as NyaSubmenuAim;
use gpui_kit::component::menu::{
    ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuAppearance, PopupMenuItem,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
};

use crate::button::NyaButtonVariant;
use crate::tooltip::NyaTooltip;
use crate::typography::UI_MICRO_REMS;

type MenuClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type MenuOpenChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
type ContextMenuItemsBuilder = Rc<dyn Fn(&mut Window, &mut App) -> Vec<NyaMenuItem>>;

const NYA_MENU_WIDTH: f32 = 220.;
const NYA_MENU_ICON_SLOT_WIDTH: f32 = 24.;
const NYA_MENU_ITEM_GAP: f32 = 8.;
const NYA_SUBMENU_OVERLAP: f32 = 8.;

#[derive(Default)]
struct PopupFocusRegistry(HashMap<WindowId, Vec<PopupEntry>>);

/// One NyaTerm popup: where its focus lives and where it is painted.
struct PopupEntry {
    menu: WeakEntity<PopupMenu>,
    focus: FocusHandle,
}

impl Global for PopupFocusRegistry {}

/// Whether a NyaTerm popup currently owns focus in this window. Entries only
/// retain weak entities; dismissing/rebuilding controls needs no paired flags.
pub fn nya_popup_is_active(window: &Window, cx: &mut App) -> bool {
    nya_popup_menu_is_active(window, cx) || crate::selection::select_popup_is_active(window, cx)
}

/// Whether a popup is painted in the window scene, where a native child surface
/// would cover it.
///
/// A popup presented on the native overlay surface is composed above the child
/// instead, so it does not force the child to hide: that is the difference
/// between a webview blanking out whenever a menu opens and the page staying
/// visible underneath one.
pub fn nya_popup_obscures_native_surface(window: &Window, cx: &mut App) -> bool {
    active_popup_menus(window, cx).any(|above_native| !above_native)
        || crate::selection::select_popup_is_active(window, cx)
}

fn active_popup_menus(window: &Window, cx: &mut App) -> impl Iterator<Item = bool> {
    let registry = cx.default_global::<PopupFocusRegistry>();
    registry.0.retain(|_, entries| {
        entries.retain(|entry| entry.menu.upgrade().is_some());
        !entries.is_empty()
    });
    let active: Vec<(FocusHandle, WeakEntity<PopupMenu>)> = registry
        .0
        .get(&window.window_handle().window_id())
        .into_iter()
        .flatten()
        .map(|entry| (entry.focus.clone(), entry.menu.clone()))
        .collect();
    // Read where the menu paints right now: a cached bar menu keeps its entity
    // across opens, so a value captured when it was first built never follows
    // the surface the workspace moved to.
    active
        .into_iter()
        .filter(|(focus, _)| focus.contains_focused(window, cx))
        .map(|(_, menu)| {
            menu.upgrade()
                .is_some_and(|menu| menu.read(cx).presents_above_native())
        })
}

/// Native child surfaces must yield to menus painted by GPUI. Read the menu's
/// actual focus ownership instead of mirroring open/closed state in desktop.
pub fn nya_popup_menu_is_active(window: &Window, cx: &mut App) -> bool {
    active_popup_menus(window, cx).next().is_some()
}

/// `PopupMenu` chooses a submenu's side from the parent menu's `max_width` and
/// origin. Its probe does not include the parent menu's own width, so an exact
/// 220px parent opened near the right edge can still choose the right side and
/// leave its child outside the window. Widen only that probe when the pointer
/// is in the collision zone; the parent's 220px minimum keeps its normal visual
/// width, while the component sees enough reserved space to flip the child.
fn submenu_direction_probe_width(
    items: &[NyaMenuItem],
    parent_min_width: Option<Pixels>,
    metrics: crate::sizing::UiMetrics,
    pointer_x: Pixels,
    window_width: Pixels,
) -> Option<Pixels> {
    let scaled_width = |width: Option<Pixels>| {
        px(metrics.menu_default_width(width.map(f32::from).unwrap_or(NYA_MENU_WIDTH)))
    };
    let child_width = items
        .iter()
        .filter_map(|item| item.children().map(|_| item.submenu_min_width))
        .map(scaled_width)
        .max_by(|left, right| f32::from(*left).total_cmp(&f32::from(*right)))?;
    let parent_width = scaled_width(parent_min_width);
    let parent_and_child = parent_width + child_width - px(NYA_SUBMENU_OVERLAP);
    (pointer_x + parent_and_child > window_width).then_some(parent_and_child)
}

fn nya_popup_menu_appearance(metrics: crate::sizing::UiMetrics) -> PopupMenuAppearance {
    PopupMenuAppearance::new()
        .row_height(px(metrics.menu_row_height()))
        .font_size(px(metrics.menu_font_size()))
        .icon_size(px(metrics.menu_icon_size()))
        .icon_slot_width(px(NYA_MENU_ICON_SLOT_WIDTH))
        .horizontal_padding(px(metrics.padding()))
        .item_gap(px(metrics.choose(NYA_MENU_ITEM_GAP, 4.)))
        .content_padding(px(5.))
        .row_gap(px(1.))
        .separator_thickness(px(1.))
        .separator_vertical_margin(px(4.))
        .separator_horizontal_margin(px(4.))
        .disabled_opacity(0.5)
        .item_radius(crate::visual::radius::CONTROL)
}

#[cfg(test)]
fn resolved_menu_widths(
    min_width: Option<Pixels>,
    max_width: Option<Pixels>,
) -> (Option<Pixels>, Option<Pixels>) {
    resolved_menu_widths_for_metrics(min_width, max_width, crate::sizing::UiMetrics::default())
}

fn resolved_menu_widths_for_metrics(
    min_width: Option<Pixels>,
    max_width: Option<Pixels>,
    metrics: crate::sizing::UiMetrics,
) -> (Option<Pixels>, Option<Pixels>) {
    if min_width.is_none() && max_width.is_none() {
        let width = px(metrics.menu_default_width(NYA_MENU_WIDTH));
        (Some(width), Some(width))
    } else {
        let scaled_min = min_width.map(|w| px(metrics.menu_default_width(f32::from(w))));
        let scaled_max = max_width.map(|w| px(metrics.menu_default_width(f32::from(w))));
        (scaled_min, scaled_max)
    }
}

pub(crate) fn style_nya_popup_menu(
    menu: PopupMenu,
    min_width: Option<Pixels>,
    max_width: Option<Pixels>,
    window: &Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu_id = cx.entity().entity_id();
    let entry = PopupEntry {
        menu: cx.entity().downgrade(),
        focus: menu.focus_handle(cx),
    };
    cx.default_global::<PopupFocusRegistry>()
        .0
        .retain(|_, entries| {
            entries.retain(|entry| entry.menu.upgrade().is_some());
            !entries.is_empty()
        });
    let entries = cx
        .default_global::<PopupFocusRegistry>()
        .0
        .entry(window.window_handle().window_id())
        .or_default();
    if !entries
        .iter()
        .any(|existing| existing.menu.entity_id() == menu_id)
    {
        entries.push(entry);
    }
    let metrics = crate::sizing::window_ui_metrics(window, cx);
    let (min_width, max_width) = resolved_menu_widths_for_metrics(min_width, max_width, metrics);
    menu.appearance(nya_popup_menu_appearance(metrics))
        .when_some(min_width, |menu, width| menu.min_w(width))
        .when_some(max_width, |menu, width| menu.max_w(width))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NyaMenuAnchor {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

impl NyaMenuAnchor {
    fn component_anchor(self) -> Anchor {
        match self {
            Self::TopLeft => Anchor::TopLeft,
            Self::TopRight => Anchor::TopRight,
            Self::BottomLeft => Anchor::BottomLeft,
            Self::BottomRight => Anchor::BottomRight,
        }
    }
}

#[derive(Clone)]
enum NyaMenuItemKind {
    Action,
    ActionBar(Vec<NyaMenuItem>),
    ColorSwatchBar(Vec<NyaMenuItem>),
    Label,
    Separator,
    Submenu(Vec<NyaMenuItem>),
}

#[derive(Clone)]
pub struct NyaMenuItem {
    kind: NyaMenuItemKind,
    label: SharedString,
    icon_path: Option<SharedString>,
    icon_color: Option<u32>,
    /// Foreground color shown when hovering a color-swatch dot (the "+").
    swatch_text_color: Option<u32>,
    shortcut: Option<SharedString>,
    status: Option<(SharedString, u32)>,
    /// Hover hint for rows whose label has to stay short.
    tooltip: Option<SharedString>,
    disabled: bool,
    checked: bool,
    danger: bool,
    label_indent: Option<Pixels>,
    submenu_min_width: Option<Pixels>,
    submenu_max_height: Option<Pixels>,
    submenu_scrollable: Option<bool>,
    on_click: Option<MenuClickHandler>,
}

impl NyaMenuItem {
    /// Clean group boundaries after capability and preference filtering.
    pub fn normalize(items: Vec<Self>) -> Vec<Self> {
        let mut result: Vec<Self> = Vec::new();
        for mut item in items {
            if let NyaMenuItemKind::Submenu(children) = &mut item.kind {
                *children = Self::normalize(std::mem::take(children));
                if children.is_empty() {
                    continue;
                }
            }
            if matches!(item.kind, NyaMenuItemKind::Separator)
                && (result.is_empty()
                    || result
                        .last()
                        .is_some_and(|last| matches!(last.kind, NyaMenuItemKind::Separator)))
            {
                continue;
            }
            result.push(item);
        }
        if result
            .last()
            .is_some_and(|last| matches!(last.kind, NyaMenuItemKind::Separator))
        {
            result.pop();
        }
        result
    }

    pub fn action(label: impl Into<SharedString>) -> Self {
        Self {
            kind: NyaMenuItemKind::Action,
            label: label.into(),
            icon_path: None,
            icon_color: None,
            swatch_text_color: None,
            shortcut: None,
            status: None,
            tooltip: None,
            disabled: false,
            checked: false,
            danger: false,
            label_indent: None,
            submenu_min_width: None,
            submenu_max_height: None,
            submenu_scrollable: None,
            on_click: None,
        }
    }

    pub fn label(label: impl Into<SharedString>) -> Self {
        Self {
            kind: NyaMenuItemKind::Label,
            ..Self::action(label)
        }
    }

    /// A compact row of commands inside a context menu. Each command keeps its
    /// own disabled state and click handler.
    pub fn action_bar(items: [Self; 5]) -> Self {
        Self {
            kind: NyaMenuItemKind::ActionBar(items.into()),
            ..Self::action("")
        }
    }

    /// A horizontal row of color swatches inside a context menu. Each swatch
    /// carries its own fill color (`icon_color`), checked mark, tooltip and
    /// click handler. Used for quick color pickers such as terminal selection
    /// highlighting.
    pub fn color_swatch_bar(items: Vec<Self>) -> Self {
        Self {
            kind: NyaMenuItemKind::ColorSwatchBar(items),
            ..Self::action("")
        }
    }

    pub fn separator() -> Self {
        Self {
            kind: NyaMenuItemKind::Separator,
            ..Self::action("")
        }
    }

    pub fn submenu(label: impl Into<SharedString>, items: Vec<Self>) -> Self {
        Self {
            kind: NyaMenuItemKind::Submenu(items),
            ..Self::action(label)
        }
    }

    pub fn icon(mut self, icon_path: impl Into<SharedString>) -> Self {
        self.icon_path = Some(icon_path.into());
        self
    }

    pub fn icon_color(mut self, color: u32) -> Self {
        self.icon_color = Some(color);
        self
    }

    /// Foreground color for the "+" glyph revealed when a swatch dot is
    /// hovered. Only meaningful on items inside a color swatch bar.
    pub fn swatch_text_color(mut self, color: u32) -> Self {
        self.swatch_text_color = Some(color);
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let shortcut = shortcut.into();
        self.shortcut = (!shortcut.is_empty()).then_some(shortcut);
        self
    }

    pub fn status(mut self, label: impl Into<SharedString>, color: u32) -> Self {
        self.status = Some((label.into(), color));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn label_indent(mut self, indent: Pixels) -> Self {
        self.label_indent = Some(indent);
        self
    }

    /// Hover hint for this row, for labels that cannot spell everything out at
    /// the menu's width.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn submenu_min_width(mut self, width: Pixels) -> Self {
        self.submenu_min_width = Some(width);
        self
    }

    pub fn submenu_max_height(mut self, height: Pixels) -> Self {
        self.submenu_max_height = Some(height);
        self
    }

    pub fn submenu_scrollable(mut self, scrollable: bool) -> Self {
        self.submenu_scrollable = Some(scrollable);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Stable id for rows that render their own tooltip hitbox, derived from the
    /// row's own content so sibling rows do not share state.
    fn tooltip_id(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.label.hash(&mut hasher);
        self.tooltip.hash(&mut hasher);
        hasher.finish()
    }

    #[doc(hidden)]
    pub fn test_label(&self) -> &str {
        self.label.as_ref()
    }

    #[doc(hidden)]
    pub fn test_presentation(&self) -> (String, Option<String>, Option<String>, bool, bool, bool) {
        (
            self.label.to_string(),
            self.icon_path.as_ref().map(ToString::to_string),
            self.shortcut.as_ref().map(ToString::to_string),
            self.disabled,
            self.checked,
            self.danger,
        )
    }

    #[doc(hidden)]
    pub fn children(&self) -> Option<&[NyaMenuItem]> {
        match &self.kind {
            NyaMenuItemKind::Submenu(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    fn is_action_bar(&self) -> bool {
        matches!(
            self.kind,
            NyaMenuItemKind::ActionBar(_) | NyaMenuItemKind::ColorSwatchBar(_)
        )
    }

    #[doc(hidden)]
    pub fn test_action_bar_items(&self) -> Option<&[NyaMenuItem]> {
        match &self.kind {
            NyaMenuItemKind::ActionBar(items) => Some(items),
            _ => None,
        }
    }

    #[doc(hidden)]
    pub fn test_color_swatch_items(&self) -> Option<&[NyaMenuItem]> {
        match &self.kind {
            NyaMenuItemKind::ColorSwatchBar(items) => Some(items),
            _ => None,
        }
    }

    fn action_bar_tooltip(&self) -> SharedString {
        match &self.shortcut {
            Some(shortcut) => format!("{} {shortcut}", self.label).into(),
            None => self.label.clone(),
        }
    }

    #[doc(hidden)]
    pub fn test_icon_color(&self) -> Option<u32> {
        self.icon_color
    }

    #[doc(hidden)]
    pub fn test_swatch_text_color(&self) -> Option<u32> {
        self.swatch_text_color
    }

    #[doc(hidden)]
    pub fn test_checked(&self) -> bool {
        self.checked
    }

    #[doc(hidden)]
    pub fn test_on_click(&self) -> Option<&MenuClickHandler> {
        self.on_click.as_ref()
    }

    #[doc(hidden)]
    pub fn test_status(&self) -> Option<(&str, u32)> {
        self.status
            .as_ref()
            .map(|(label, color)| (label.as_ref(), *color))
    }

    #[doc(hidden)]
    pub fn test_submenu_layout(
        &self,
    ) -> (Option<Pixels>, Option<Pixels>, Option<bool>, Option<Pixels>) {
        (
            self.submenu_min_width,
            self.submenu_max_height,
            self.submenu_scrollable,
            self.label_indent,
        )
    }

    pub(crate) fn append_to(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut gpui::Context<PopupMenu>,
    ) -> PopupMenu {
        match &self.kind {
            NyaMenuItemKind::Separator => menu.separator(),
            NyaMenuItemKind::Label => menu.label(self.label.clone()),
            NyaMenuItemKind::Action => menu.item(self.popup_item(cx)),
            NyaMenuItemKind::ActionBar(items) => {
                let items = items.clone();
                let menu_id = cx.entity().entity_id();
                menu.item(PopupMenuItem::element(move |_, cx| {
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .relative()
                        // PopupMenu reserves an icon slot for the other rows.
                        .ml(px(-(NYA_MENU_ICON_SLOT_WIDTH + NYA_MENU_ITEM_GAP)))
                        .h(px(48.))
                        // Cover the parent menu item's row hover so only each button highlights.
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(-8.))
                                .right(px(-8.))
                                .bg(cx.theme().popover),
                        )
                        .children(items.iter().enumerate().map(|(index, item)| {
                            let label = item.label.clone();
                            let on_click = item.on_click.clone();
                            let on_confirm = on_click.clone();
                            let mut button = Button::new(format!("menu-{menu_id}-action-{index}"))
                                .ghost()
                                .compact()
                                .accessibility_label(label.clone())
                                .tooltip(item.action_bar_tooltip())
                                .disabled(item.disabled)
                                .flex_1()
                                .min_w_0()
                                .h(px(48.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_1()
                                        .children(
                                            item.component_icon(cx)
                                                .map(|icon| icon.with_size(px(16.))),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .text_center()
                                                .text_size(UI_MICRO_REMS)
                                                .child(label),
                                        ),
                                );
                            if item.danger {
                                button = button.text_color(cx.theme().danger);
                            }
                            if let Some(on_click) = on_click {
                                button = button.on_click(move |event, window, cx| {
                                    cx.stop_propagation();
                                    window.dispatch_action(Box::new(Cancel), cx);
                                    on_click(event, window, cx);
                                });
                            }
                            div()
                                .flex()
                                .items_center()
                                .flex_1()
                                .min_w_0()
                                .when(index > 0, |this| {
                                    this.child(
                                        div()
                                            .flex_none()
                                            .w(px(1.))
                                            .h(px(24.))
                                            .bg(cx.theme().border),
                                    )
                                })
                                .when_some(
                                    on_confirm.filter(|_| !item.disabled),
                                    |this, handler| {
                                        this.on_action(move |_: &Confirm, window, cx| {
                                            cx.stop_propagation();
                                            window.dispatch_action(Box::new(Cancel), cx);
                                            handler(&ClickEvent::default(), window, cx);
                                        })
                                    },
                                )
                                .child(button)
                        }))
                }))
            }
            NyaMenuItemKind::ColorSwatchBar(items) => {
                let items = items.clone();
                let menu_id = cx.entity().entity_id();
                menu.item(PopupMenuItem::element(move |_, cx| {
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .relative()
                        .ml(px(-(NYA_MENU_ICON_SLOT_WIDTH + NYA_MENU_ITEM_GAP)))
                        .h(px(32.))
                        .items_center()
                        // Cover the parent menu item's row hover so only each swatch highlights.
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(-8.))
                                .right(px(-8.))
                                .bg(cx.theme().popover),
                        )
                        .children(items.iter().enumerate().map(|(index, item)| {
                            let on_click = item.on_click.clone();
                            let on_confirm = on_click.clone();
                            let color = item.icon_color.unwrap_or(0xffffff);
                            let text_color = item.swatch_text_color;
                            let checked = item.checked;
                            let label = item.label.clone();
                            // One hover group per dot so revealing one "+" never
                            // affects its neighbors.
                            let swatch_group: SharedString =
                                format!("menu-{menu_id}-swatch-{index}").into();
                            let mut button = Button::new(format!("menu-{menu_id}-swatch-{index}"))
                                .text()
                                .group(swatch_group.clone())
                                .accessibility_label(label.clone())
                                .tooltip(label)
                                .disabled(item.disabled)
                                .child(
                                    div()
                                        .relative()
                                        .size(px(16.))
                                        .rounded_full()
                                        .bg(rgb(color))
                                        // Flex the dot itself so the symbol centers on
                                        // the true middle. An extra absolute/inset_0
                                        // flex layer centered its child unreliably.
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        // Applied color: show a check by default;
                                        // hovering swaps it for the Minus icon to
                                        // signal that clicking removes the rule.
                                        .when(checked, |dot| {
                                            dot.when_some(text_color, |dot, text_color| {
                                                dot.child(
                                                    div()
                                                        .absolute()
                                                        .inset_0()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .group_hover(&swatch_group, |style| {
                                                            style.opacity(0.)
                                                        })
                                                        .child(
                                                            Icon::new(IconName::Check)
                                                                .with_size(px(14.))
                                                                .text_color(rgb(text_color)),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .absolute()
                                                        .inset_0()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .opacity(0.)
                                                        .group_hover(&swatch_group, |style| {
                                                            style.opacity(1.)
                                                        })
                                                        .child(
                                                            Icon::new(IconName::Minus)
                                                                .with_size(px(14.))
                                                                .text_color(rgb(text_color)),
                                                        ),
                                                )
                                            })
                                        })
                                        // Unapplied color: hovering reveals the
                                        // Plus icon that signals clicking applies it.
                                        .when(!checked, |dot| {
                                            dot.when_some(text_color, |dot, text_color| {
                                                dot.child(
                                                    div()
                                                        .opacity(0.)
                                                        .group_hover(swatch_group, |style| {
                                                            style.opacity(1.)
                                                        })
                                                        .child(
                                                            Icon::new(IconName::Plus)
                                                                .with_size(px(14.))
                                                                .text_color(rgb(text_color)),
                                                        ),
                                                )
                                            })
                                        }),
                                );
                            if let Some(on_click) = on_click {
                                button = button.on_click(move |event, window, cx| {
                                    cx.stop_propagation();
                                    window.dispatch_action(Box::new(Cancel), cx);
                                    on_click(event, window, cx);
                                });
                            }
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .justify_center()
                                .when_some(
                                    on_confirm.filter(|_| !item.disabled),
                                    |this, handler| {
                                        this.on_action(move |_: &Confirm, window, cx| {
                                            cx.stop_propagation();
                                            window.dispatch_action(Box::new(Cancel), cx);
                                            handler(&ClickEvent::default(), window, cx);
                                        })
                                    },
                                )
                                .child(button)
                        }))
                }))
            }
            NyaMenuItemKind::Submenu(items) => {
                let items = items.clone();
                let min_width = self.submenu_min_width;
                let max_height = self.submenu_max_height;
                let scrollable = self.submenu_scrollable;
                menu.submenu_with_icon(
                    self.component_icon(cx),
                    self.label.clone(),
                    window,
                    cx,
                    move |menu, window, cx| {
                        let menu = style_nya_popup_menu(menu, min_width, None, window, cx)
                            .when_some(max_height, |menu, height| menu.max_h(height))
                            .scrollable(popup_menu_should_scroll(&items, scrollable));
                        items
                            .iter()
                            .fold(menu, |menu, item| item.append_to(menu, window, cx))
                    },
                )
            }
        }
    }

    fn popup_item(&self, cx: &App) -> PopupMenuItem {
        let mut item = if self.danger
            || self.shortcut.is_some()
            || self.status.is_some()
            || self.label_indent.is_some()
            || self.tooltip.is_some()
        {
            let label = self.label.clone();
            let shortcut = self.shortcut.clone();
            let status = self.status.clone();
            let tooltip = self.tooltip.clone();
            let tooltip_id = self.tooltip_id();
            let truncate_label = tooltip.is_some();
            let danger = self.danger;
            let label_indent = self.label_indent;
            PopupMenuItem::element(move |_, cx| {
                let row = div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .text_color(if danger {
                        cx.theme().danger
                    } else {
                        cx.theme().foreground
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .when(truncate_label, |this| this.truncate())
                            .when_some(label_indent, |this, indent| this.pl(indent))
                            .debug_selector(|| "nya-menu-action-label".into())
                            .line_height(gpui::relative(1.5))
                            .child(label.clone()),
                    )
                    .when_some(shortcut.clone(), |this, shortcut| {
                        this.child(
                            div()
                                .flex_none()
                                .text_size(crate::typography::UI_CAPTION_REMS)
                                .text_color(cx.theme().muted_foreground)
                                .child(shortcut),
                        )
                    })
                    .when_some(status.clone(), |this, (label, color)| {
                        this.child(
                            div()
                                .flex_none()
                                .text_size(UI_MICRO_REMS)
                                .text_color(rgb(color))
                                .child(label),
                        )
                    });
                match tooltip.clone() {
                    // Row tooltips need their own hitbox, so the row carries an
                    // id derived from its content instead of a shared one.
                    Some(tooltip) => row
                        .id(ElementId::NamedInteger(
                            SharedString::from("nya-menu-item-tooltip"),
                            tooltip_id,
                        ))
                        .tooltip(move |window, cx| {
                            NyaTooltip::new(tooltip.clone()).build(window, cx)
                        })
                        .into_any_element(),
                    None => row.into_any_element(),
                }
            })
        } else {
            PopupMenuItem::new(self.label.clone())
        };

        item = item
            .when_some(self.component_icon(cx), |item, icon| item.icon(icon))
            .disabled(self.disabled)
            .checked(self.checked);
        if let Some(on_click) = self.on_click.clone() {
            item = item.on_click(move |event, window, cx| on_click(event, window, cx));
        }
        item
    }

    fn component_icon(&self, cx: &App) -> Option<Icon> {
        // Checked state must remain visible even when the action has an icon.
        let icon = if self.checked {
            Icon::new(IconName::Check)
        } else {
            Icon::default().path(self.icon_path.clone()?)
        };

        let icon = if self.danger {
            icon.text_color(cx.theme().danger)
        } else if let Some(color) = self.icon_color {
            icon.text_color(rgb(color))
        } else {
            icon.text_color(cx.theme().muted_foreground)
        };

        Some(icon)
    }
}

#[derive(IntoElement)]
pub struct NyaDropdownMenu {
    id: SharedString,
    label: Option<SharedString>,
    content: Option<AnyElement>,
    select_trigger: bool,
    fit_content: bool,
    variant: NyaButtonVariant,
    regular_size: bool,
    compact: bool,
    height: Option<Pixels>,
    width: Option<Pixels>,
    radius: Option<Pixels>,
    icon_path: Option<SharedString>,
    icon_size: Option<Pixels>,
    tooltip: Option<SharedString>,
    selected: bool,
    disabled: bool,
    anchor: NyaMenuAnchor,
    min_width: Option<Pixels>,
    max_width: Option<Pixels>,
    max_height: Option<Pixels>,
    scrollable: Option<bool>,
    items: DropdownItemsBuilder,
    on_trigger: Option<MenuClickHandler>,
    open: Option<bool>,
    on_open_change: Option<MenuOpenChangeHandler>,
}

/// Built when the menu opens, not when the trigger renders.
///
/// A menu whose items are values has to rebuild every item -- and every click
/// handler hanging off one -- on every frame that draws the trigger, however
/// rarely anyone opens it.
type DropdownItemsBuilder = Rc<dyn Fn(&mut Window, &mut App) -> Vec<NyaMenuItem>>;

impl NyaDropdownMenu {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: None,
            content: None,
            select_trigger: false,
            fit_content: false,
            variant: NyaButtonVariant::Ghost,
            regular_size: false,
            compact: false,
            height: None,
            width: None,
            radius: None,
            icon_path: None,
            icon_size: None,
            tooltip: None,
            selected: false,
            disabled: false,
            anchor: NyaMenuAnchor::default(),
            min_width: None,
            max_width: None,
            max_height: None,
            scrollable: None,
            items: Rc::new(|_, _| Vec::new()),
            on_trigger: None,
            open: None,
            on_open_change: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// A full-width trigger with caller-owned, truncatable content.
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    /// A bordered, full-width choice button with a trailing dropdown indicator.
    pub fn select_trigger(mut self) -> Self {
        self.select_trigger = true;
        self
    }

    /// Shared button styling for a trigger that sits next to ordinary
    /// `NyaButton`s. Ignored by `select_trigger`, which keeps its own treatment.
    pub fn variant(mut self, variant: NyaButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Match the default `NyaButton` height instead of the compact menu size.
    pub fn regular_size(mut self) -> Self {
        self.regular_size = true;
        self
    }

    /// Tighten horizontal padding on compact toolbar pill triggers.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Let custom `content` hug its natural width instead of stretching to `w_full`.
    pub fn fit_content(mut self) -> Self {
        self.fit_content = true;
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn icon(mut self, icon_path: impl Into<SharedString>) -> Self {
        self.icon_path = Some(icon_path.into());
        self
    }

    pub fn icon_size(mut self, size: Pixels) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn anchor(mut self, anchor: NyaMenuAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn min_width(mut self, width: Pixels) -> Self {
        self.min_width = Some(width);
        self
    }

    pub fn max_width(mut self, width: Pixels) -> Self {
        self.max_width = Some(width);
        self
    }

    pub fn max_height(mut self, height: Pixels) -> Self {
        self.max_height = Some(height);
        self
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = Some(scrollable);
        self
    }

    /// Build the items when the menu opens.
    ///
    /// Prefer this wherever the items are derived from application state: the
    /// trigger renders on every frame, and this keeps that frame free of the
    /// items and their handlers.
    pub fn items_dynamic(
        mut self,
        builder: impl Fn(&mut Window, &mut App) -> Vec<NyaMenuItem> + 'static,
    ) -> Self {
        self.items = Rc::new(builder);
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = NyaMenuItem>) -> Self {
        let items: Vec<_> = items.into_iter().collect();
        self.items = Rc::new(move |_, _| items.clone());
        self
    }

    pub fn on_trigger(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_trigger = Some(Rc::new(handler));
        self
    }

    /// Controls the menu state. Pair with `on_open_change` so dismissal updates the owner.
    pub fn open(mut self, open: bool) -> Self {
        self.open = Some(open);
        self
    }

    /// Called when the menu opens or closes, with the new open state.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NyaDropdownMenu {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut trigger = Button::new(self.id.clone());
        if !self.regular_size {
            trigger = trigger.small();
        }
        if self.compact {
            trigger = trigger.compact();
        }
        // Icon-only and composed triggers still need a name in the focus tree.
        if self.label.is_none()
            && let Some(tooltip) = &self.tooltip
        {
            trigger = trigger.accessibility_label(tooltip.clone());
        }
        if self.select_trigger {
            let mut content = div().min_w_0().flex_1().text_left().truncate();
            if let Some(label) = self.label {
                trigger = trigger.accessibility_label(label.clone());
                content = content.child(label);
            }
            if let Some(custom_content) = self.content {
                content = content.child(custom_content);
            }
            trigger = trigger
                .w_full()
                .min_w_0()
                .cursor_pointer()
                .dropdown_caret(true)
                .child(content);
        } else {
            trigger = match self.variant {
                NyaButtonVariant::Primary => trigger.primary(),
                NyaButtonVariant::Secondary => trigger,
                NyaButtonVariant::Ghost => trigger.ghost(),
                NyaButtonVariant::Danger => trigger.danger(),
            };
            if let Some(label) = self.label {
                trigger = trigger.label(label);
            }
            if let Some(content) = self.content {
                trigger = if self.fit_content {
                    trigger.min_w_0().child(content)
                } else {
                    trigger.w_full().child(content)
                };
            }
        }
        if let Some(icon_path) = self.icon_path {
            let icon = Icon::default()
                .path(icon_path)
                .when_some(self.icon_size, |icon, size| icon.with_size(size));
            trigger = trigger.icon(icon);
        }
        if let Some(tooltip) = self.tooltip {
            trigger = trigger.tooltip(tooltip);
        }
        if let Some(on_trigger) = self.on_trigger {
            trigger = trigger.on_click(move |event, window, cx| on_trigger(event, window, cx));
        }
        trigger = trigger
            .selected(self.selected)
            .when_some(self.height, |trigger, height| trigger.h(height))
            .when_some(self.width, |trigger, width| trigger.w(width))
            .when_some(self.radius, |trigger, radius| trigger.rounded(radius));

        let items_builder = self.items;
        let min_width = self.min_width;
        let max_width = self.max_width;
        let max_height = self.max_height;
        let scrollable = self.scrollable;
        let on_open_change = self.on_open_change;
        let build_menu =
            move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                let items = items_builder(window, cx);
                let menu = style_nya_popup_menu(menu, min_width, max_width, window, cx)
                    .when_some(max_height, |menu, height| menu.max_h(height))
                    .scrollable(popup_menu_should_scroll(&items, scrollable));
                items
                    .iter()
                    .fold(menu, |menu, item| item.append_to(menu, window, cx))
            };
        if let Some(open) = self.open {
            return controlled::ControlledDropdown {
                id: self.id,
                trigger: trigger.disabled(self.disabled),
                anchor: self.anchor.component_anchor(),
                open,
                on_open_change,
                build: Rc::new(build_menu),
            }
            .render(_window, _cx);
        }
        let popover = trigger
            .disabled(self.disabled)
            .dropdown_menu_with_anchor(self.anchor.component_anchor(), build_menu);
        match on_open_change {
            Some(handler) => {
                popover.on_open_change(move |open, window, cx| handler(open, window, cx))
            }
            None => popover,
        }
        .into_any_element()
    }
}

/// A right-click menu attached to an element.
///
/// Exactly one of these may cover any given point. Nesting a second one inside
/// the first opens both on a single right-click: list-owned menus capture the
/// event outermost first, so stopping its bubble on an inner row cannot prevent
/// the outer menu from opening. Multiple menus then compete for keyboard focus
/// and dismissal. Input-owned menus instead open during bubble dispatch so the
/// field can establish its focus before the menu records its restoration target.
///
/// For a list, put the single menu on the list and aim it with
/// [`NyaContextMenu::new_dynamic`]: reset the target from a capture-phase
/// handler on the list, and re-aim it from a capture-phase handler on each row.
/// Capture runs outermost first, so the row's handler wins, and it runs before
/// the menu is built regardless of who stops the bubble.
#[derive(IntoElement)]
pub struct NyaContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    element: E,
    items_builder: ContextMenuItemsBuilder,
    enabled: bool,
    min_width: Option<Pixels>,
    capture_right_click: bool,
}

impl<E> NyaContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    pub fn new(element: E, items: impl IntoIterator<Item = NyaMenuItem>) -> Self {
        let items: Vec<_> = items.into_iter().collect();
        Self {
            element,
            items_builder: Rc::new(move |_, _| items.clone()),
            enabled: true,
            min_width: None,
            capture_right_click: true,
        }
    }

    pub fn new_dynamic(
        element: E,
        items_builder: impl Fn(&mut Window, &mut App) -> Vec<NyaMenuItem> + 'static,
    ) -> Self {
        Self {
            element,
            items_builder: Rc::new(items_builder),
            enabled: true,
            min_width: None,
            capture_right_click: true,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn min_width(mut self, width: Pixels) -> Self {
        self.min_width = Some(width);
        self
    }

    /// Let an input take focus before the menu records its dismissal target.
    pub(crate) fn bubble_right_click(mut self) -> Self {
        self.capture_right_click = false;
        self
    }

    #[doc(hidden)]
    pub fn test_min_width(&self) -> Option<Pixels> {
        self.min_width
    }
}

const AUTO_SCROLL_ITEM_THRESHOLD: usize = 20;

fn popup_menu_should_scroll(items: &[NyaMenuItem], override_value: Option<bool>) -> bool {
    override_value.unwrap_or_else(|| {
        items.len() > AUTO_SCROLL_ITEM_THRESHOLD
            && items.iter().all(|item| item.children().is_none())
    })
}

impl<E> RenderOnce for NyaContextMenu<E>
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if !self.enabled {
            return self.element.into_any_element();
        }
        let items_builder = self.items_builder;
        let min_width = self.min_width;
        self.element
            .context_menu(move |menu, window, cx| {
                let items = items_builder(window, cx);
                let min_width = if items.iter().any(NyaMenuItem::is_action_bar) {
                    Some(px(256.))
                } else {
                    min_width
                };
                let direction_probe_width = submenu_direction_probe_width(
                    &items,
                    min_width,
                    crate::sizing::window_ui_metrics(window, cx),
                    window.mouse_position().x,
                    window.bounds().size.width,
                );
                let menu = style_nya_popup_menu(menu, min_width, None, window, cx)
                    .when_some(direction_probe_width, |menu, width| menu.max_w(width));
                // PopupMenu paints a vertical scrollbar whenever `scrollable` is
                // true, even when every item fits. Keep short context menus clean;
                // only long flat menus need the bounded scrolling behavior.
                let menu = menu.scrollable(popup_menu_should_scroll(&items, None));
                items
                    .iter()
                    .fold(menu, |menu, item| item.append_to(menu, window, cx))
            })
            .capture_right_click(self.capture_right_click)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{
        Context, IntoElement, MouseButton, MouseDownEvent, Render, SharedString, TestAppContext,
        Window, div, point, prelude::*, px, uniform_list,
    };

    use super::{
        NyaContextMenu, NyaDropdownMenu, NyaMenuItem, NyaMenuItemKind, popup_menu_should_scroll,
        resolved_menu_widths, submenu_direction_probe_width,
    };

    struct SourceChoiceFixture(Rc<Cell<bool>>);

    impl Render for SourceChoiceFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selected = self.0.clone();
            div()
                .id("source-choice-container")
                .tab_group()
                .w(px(120.))
                .child(
                    NyaDropdownMenu::new("source-choice")
                        .select_trigger()
                        .label("A remote connection name longer than the available width")
                        .items([NyaMenuItem::action("Local").on_click(move |_, _, _| {
                            selected.set(true);
                        })]),
                )
        }
    }

    #[gpui::test]
    fn select_trigger_supports_trailing_edge_clicks_and_keyboard_navigation(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let selected = Rc::new(Cell::new(false));
        let (_, ref mut cx) = cx.add_window_view({
            let selected = selected.clone();
            move |_, _| SourceChoiceFixture(selected.clone())
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.simulate_click(point(px(114.), px(12.)), Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
            assert!(super::nya_popup_is_active(window, cx));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
            assert!(!super::nya_popup_is_active(window, cx));
            window.focus_next(cx);
        });
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
            assert!(super::nya_popup_is_active(window, cx));
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        assert!(selected.get());
        cx.update(|window, cx| assert!(!super::nya_popup_is_active(window, cx)));
    }

    #[gpui::test]
    fn popup_query_releases_dismissed_and_destroyed_menus(cx: &mut TestAppContext) {
        use super::{PopupFocusRegistry, nya_popup_is_active, style_nya_popup_menu};
        use gpui::Focusable as _;
        use gpui_kit::component::menu::PopupMenu;
        cx.update(gpui_kit::init);
        let cx = &mut cx.add_empty_window();
        let weak = cx.update(|window, cx| {
            let menu = PopupMenu::build(window, cx, |menu, window, cx| {
                let menu = style_nya_popup_menu(menu, None, None, window, cx);
                let menu = style_nya_popup_menu(menu, None, None, window, cx);
                assert_eq!(
                    cx.default_global::<PopupFocusRegistry>()
                        .0
                        .get(&window.window_handle().window_id())
                        .map_or(0, Vec::len),
                    1,
                    "re-rendering a popup must not duplicate focus registry entries"
                );
                menu
            });
            let focus = menu.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            assert!(nya_popup_is_active(window, cx));
            window.blur(cx);
            assert!(!nya_popup_is_active(window, cx));
            window.focus(&focus, cx);
            assert!(nya_popup_is_active(window, cx));
            let weak = menu.downgrade();
            drop(menu);
            weak
        });
        // GPUI releases entities at the end of the update, after callbacks and
        // subscriptions finish. Query again after that actual destruction.
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(weak.upgrade().is_none());
            assert!(
                !nya_popup_is_active(window, cx),
                "dead menu must not retain occlusion"
            );
        });
    }

    struct DynamicContextMenuFixture {
        target: Rc<Cell<u8>>,
        current_triggered: Rc<Cell<bool>>,
        parent_triggered: Rc<Cell<bool>>,
        entry_triggered: Rc<Cell<bool>>,
    }

    impl Render for DynamicContextMenuFixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let target_for_capture = self.target.clone();
            let target_for_row = self.target.clone();
            let target_for_menu = self.target.clone();
            let current_triggered = self.current_triggered.clone();
            let parent_triggered = self.parent_triggered.clone();
            let entry_triggered = self.entry_triggered.clone();
            NyaContextMenu::new_dynamic(
                div()
                    .id("dynamic-context-menu")
                    .size(px(100.))
                    .capture_any_mouse_down(move |event, _, _| {
                        if event.button == MouseButton::Right {
                            target_for_capture.set(0);
                        }
                    })
                    .child(
                        uniform_list(
                            "dynamic-context-menu-rows",
                            2,
                            cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
                                range
                                    .map(|index| {
                                        let target_for_row = target_for_row.clone();
                                        div()
                                            .id(SharedString::from(format!(
                                                "dynamic-context-menu-row-{index}"
                                            )))
                                            .w_full()
                                            .h(px(30.))
                                            .on_mouse_down(MouseButton::Right, move |_, _, _| {
                                                target_for_row.set(index as u8 + 1)
                                            })
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .h(px(60.)),
                    ),
                move |_, _| match target_for_menu.get() {
                    1 => {
                        let parent_triggered = parent_triggered.clone();
                        vec![NyaMenuItem::action("Parent").on_click(move |_, _, _| {
                            parent_triggered.set(true);
                        })]
                    }
                    2 => {
                        let entry_triggered = entry_triggered.clone();
                        vec![NyaMenuItem::action("Entry").on_click(move |_, _, _| {
                            entry_triggered.set(true);
                        })]
                    }
                    _ => {
                        let current_triggered = current_triggered.clone();
                        vec![NyaMenuItem::action("Current").on_click(move |_, _, _| {
                            current_triggered.set(true);
                        })]
                    }
                },
            )
        }
    }

    #[test]
    fn normalized_menu_removes_empty_groups_without_losing_actions() {
        let items = NyaMenuItem::normalize(vec![
            NyaMenuItem::separator(),
            NyaMenuItem::submenu("empty", vec![NyaMenuItem::separator()]),
            NyaMenuItem::action("first"),
            NyaMenuItem::separator(),
            NyaMenuItem::separator(),
            NyaMenuItem::submenu(
                "group",
                vec![
                    NyaMenuItem::separator(),
                    NyaMenuItem::action("child"),
                    NyaMenuItem::separator(),
                ],
            ),
            NyaMenuItem::separator(),
        ]);
        assert_eq!(
            items
                .iter()
                .map(NyaMenuItem::test_label)
                .collect::<Vec<_>>(),
            ["first", "", "group"]
        );
        assert_eq!(items[2].children().unwrap().len(), 1);
    }

    #[test]
    fn menu_item_builders_preserve_behavior_flags() {
        let item = NyaMenuItem::action("Delete")
            .icon("icons/net/delete.svg")
            .icon_color(0x336699)
            .disabled(true)
            .checked(true)
            .danger();

        assert!(matches!(item.kind, NyaMenuItemKind::Action));
        assert_eq!(item.label.as_ref(), "Delete");
        assert_eq!(
            item.icon_path.as_ref().map(|path| path.as_ref()),
            Some("icons/net/delete.svg")
        );
        assert_eq!(item.shortcut, None);
        assert_eq!(item.test_icon_color(), Some(0x336699));
        assert!(item.disabled);
        assert!(item.checked);
        assert!(item.danger);
    }

    struct ActionBarFixture {
        invoked: Rc<Cell<u8>>,
    }

    impl Render for ActionBarFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let invoked = self.invoked.clone();
            NyaContextMenu::new_dynamic(
                div().id("action-bar-context-menu").size(px(100.)),
                move |_, _| {
                    let invoked = invoked.clone();
                    vec![
                        NyaMenuItem::action_bar([
                            NyaMenuItem::action("Cut").disabled(true),
                            NyaMenuItem::action("Copy").on_click(move |_, _, _| {
                                invoked.set(1);
                            }),
                            NyaMenuItem::action("Paste").disabled(true),
                            NyaMenuItem::action("Rename").disabled(true),
                            NyaMenuItem::action("Delete").disabled(true),
                        ]),
                        NyaMenuItem::separator(),
                        NyaMenuItem::action("Open"),
                    ]
                },
            )
        }
    }

    #[test]
    fn action_bar_preserves_each_command_state() {
        let bar = NyaMenuItem::action_bar([
            NyaMenuItem::action("Cut").disabled(true),
            NyaMenuItem::action("Copy"),
            NyaMenuItem::action("Paste").disabled(true),
            NyaMenuItem::action("Rename"),
            NyaMenuItem::action("Delete").danger(),
        ]);
        let NyaMenuItemKind::ActionBar(items) = &bar.kind else {
            panic!("expected action bar");
        };
        assert_eq!(items.len(), 5);
        assert_eq!(
            items
                .iter()
                .map(|item| item.label.as_ref())
                .collect::<Vec<_>>(),
            ["Cut", "Copy", "Paste", "Rename", "Delete"]
        );
        assert!(items[0].disabled);
        assert!(items[2].disabled);
        assert!(items[4].danger);
        assert!(bar.is_action_bar());
    }

    #[test]
    fn color_swatch_bar_preserves_each_swatch_state() {
        let bar = NyaMenuItem::color_swatch_bar(vec![
            NyaMenuItem::action("#f44747")
                .icon_color(0xf4_47_47)
                .swatch_text_color(0xff_f0_ee),
            NyaMenuItem::action("#32cd32")
                .icon_color(0x32cd32)
                .swatch_text_color(0xdf_fe_e4)
                .checked(true),
            NyaMenuItem::action("#6796e6")
                .icon_color(0x67_96_e6)
                .disabled(true),
        ]);
        let items = bar.test_color_swatch_items().expect("color swatch bar");
        assert_eq!(items.len(), 3);
        assert_eq!(
            items
                .iter()
                .map(|item| item.label.as_ref())
                .collect::<Vec<_>>(),
            ["#f44747", "#32cd32", "#6796e6"]
        );
        assert_eq!(items[0].test_icon_color(), Some(0xf4_47_47));
        assert_eq!(items[0].test_swatch_text_color(), Some(0xff_f0_ee));
        assert_eq!(items[1].test_swatch_text_color(), Some(0xdf_fe_e4));
        assert_eq!(items[2].test_swatch_text_color(), None);
        assert!(!items[0].checked);
        assert!(items[1].checked);
        assert!(items[2].disabled);
        assert!(bar.is_action_bar());
        assert!(bar.test_action_bar_items().is_none());
    }

    #[test]
    fn action_bar_shortcuts_only_extend_the_tooltip() {
        let copy = NyaMenuItem::action("Copy").shortcut("Ctrl+C");
        assert_eq!(copy.label.as_ref(), "Copy");
        assert_eq!(copy.action_bar_tooltip().as_ref(), "Copy Ctrl+C");
        assert_eq!(
            NyaMenuItem::action("Copy").action_bar_tooltip().as_ref(),
            "Copy"
        );
    }

    #[test]
    fn popup_menus_scroll_only_for_long_flat_item_lists() {
        let short = vec![NyaMenuItem::action("Open"), NyaMenuItem::action("Delete")];
        assert!(!popup_menu_should_scroll(&short, None));

        let long = (0..21)
            .map(|index| NyaMenuItem::action(format!("Item {index}")))
            .collect::<Vec<_>>();
        assert!(popup_menu_should_scroll(&long, None));

        let mut long_with_submenu = long.clone();
        long_with_submenu.push(NyaMenuItem::submenu(
            "Move",
            vec![NyaMenuItem::action("Group")],
        ));
        assert!(!popup_menu_should_scroll(&long_with_submenu, None));

        assert!(popup_menu_should_scroll(&short, Some(true)));
        assert!(!popup_menu_should_scroll(&long, Some(false)));
    }

    #[test]
    fn context_menu_retains_optional_minimum_width() {
        let menu = NyaContextMenu::new(div(), [NyaMenuItem::action("Open")]).min_width(px(200.));

        assert_eq!(menu.test_min_width(), Some(px(200.)));
    }

    #[test]
    fn standard_menu_width_is_220_unless_a_caller_sets_a_constraint() {
        assert_eq!(
            resolved_menu_widths(None, None),
            (Some(px(220.)), Some(px(220.)))
        );
        assert_eq!(
            resolved_menu_widths(Some(px(208.)), None),
            (Some(px(208.)), None)
        );
        assert_eq!(
            resolved_menu_widths(None, Some(px(180.))),
            (None, Some(px(180.)))
        );
    }

    /// The SFTP browser context menu pins itself to 208px (the Tauri `w-52` /
    /// `min-w-[200px]` equivalent) so item labels and shortcut hints do not
    /// reflow between rows when the menu opens. Lock that exact value.
    #[test]
    fn context_menu_supports_the_sftp_browser_minimum_width() {
        let menu = NyaContextMenu::new(div(), [NyaMenuItem::action("Preview")]).min_width(px(208.));

        assert_eq!(menu.test_min_width(), Some(px(208.)));
    }

    #[test]
    fn context_submenu_reserves_parent_and_child_width_near_right_edge() {
        let items = vec![NyaMenuItem::submenu(
            "Move to category",
            vec![NyaMenuItem::action("Category")],
        )];

        // A 500px viewport fits both menus at the baseline, but not at 125%.
        let large = crate::sizing::UiMetrics::default().with_ui_font_size(20);
        assert_eq!(
            submenu_direction_probe_width(&items, None, large, px(48.), px(500.)),
            Some(px(542.))
        );
        assert_eq!(
            submenu_direction_probe_width(&items, None, Default::default(), px(48.), px(500.)),
            None
        );

        // Matches the reported narrow-window geometry: the menu opens around
        // x=48 in a 381px content area, where two 220px menus cannot fit right.
        assert_eq!(
            submenu_direction_probe_width(&items, None, Default::default(), px(48.), px(381.)),
            Some(px(432.))
        );
        assert_eq!(
            submenu_direction_probe_width(&items, None, Default::default(), px(48.), px(900.)),
            None
        );
        assert_eq!(
            submenu_direction_probe_width(
                &[NyaMenuItem::action("Open")],
                None,
                Default::default(),
                px(360.),
                px(381.)
            ),
            None
        );
    }

    #[test]
    fn context_submenu_uses_widest_child_independently_of_item_order() {
        for widths in [[160., 240., 240., 176.], [240., 176., 160., 240.]] {
            let items: Vec<_> = widths
                .into_iter()
                .map(|width| {
                    NyaMenuItem::submenu("Move", vec![NyaMenuItem::action("Folder")])
                        .submenu_min_width(px(width))
                })
                .collect();
            assert_eq!(
                submenu_direction_probe_width(&items, None, Default::default(), px(48.), px(381.)),
                Some(px(452.))
            );
            assert_eq!(
                submenu_direction_probe_width(&items, None, Default::default(), px(48.), px(900.)),
                None
            );
        }
    }

    #[test]
    fn context_submenu_uses_configured_parent_and_child_widths() {
        let items = vec![
            NyaMenuItem::submenu(
                "Move",
                vec![NyaMenuItem::action("Folder").label_indent(px(10.))],
            )
            .submenu_min_width(px(176.))
            .submenu_max_height(px(288.))
            .submenu_scrollable(true),
        ];

        assert_eq!(
            submenu_direction_probe_width(
                &items,
                Some(px(160.)),
                Default::default(),
                px(48.),
                px(381.)
            ),
            None
        );
        assert_eq!(
            submenu_direction_probe_width(
                &items,
                Some(px(160.)),
                Default::default(),
                px(48.),
                px(370.)
            ),
            Some(px(328.))
        );
        assert_eq!(
            items[0].test_submenu_layout(),
            (Some(px(176.)), Some(px(288.)), Some(true), None)
        );
        assert_eq!(
            items[0].children().expect("submenu")[0].test_submenu_layout(),
            (None, None, None, Some(px(10.)))
        );
    }

    #[test]
    fn submenu_retains_nested_items() {
        let item = NyaMenuItem::submenu(
            "Move",
            vec![NyaMenuItem::action("Group A"), NyaMenuItem::separator()],
        );

        let NyaMenuItemKind::Submenu(items) = item.kind else {
            panic!("expected submenu");
        };
        assert_eq!(items.len(), 2);
    }

    #[gpui::test]
    fn action_bar_enabled_button_can_be_used_with_keyboard(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let invoked = Rc::new(Cell::new(0));
        let (_, ref mut cx) = cx.add_window_view({
            let invoked = invoked.clone();
            move |_, _| ActionBarFixture {
                invoked: invoked.clone(),
            }
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position: point(px(10.), px(10.)),
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.update(|window, cx| window.focus_next(cx));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(invoked.get(), 1);
    }

    #[gpui::test]
    fn dynamic_context_menu_uses_the_latest_uniform_list_target(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let target = Rc::new(Cell::new(0));
        let current_triggered = Rc::new(Cell::new(false));
        let parent_triggered = Rc::new(Cell::new(false));
        let entry_triggered = Rc::new(Cell::new(false));
        let (_, ref mut cx) = cx.add_window_view({
            let target = target.clone();
            let current_triggered = current_triggered.clone();
            let parent_triggered = parent_triggered.clone();
            let entry_triggered = entry_triggered.clone();
            move |_, _| DynamicContextMenuFixture {
                target: target.clone(),
                current_triggered: current_triggered.clone(),
                parent_triggered: parent_triggered.clone(),
                entry_triggered: entry_triggered.clone(),
            }
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });

        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position: point(px(10.), px(10.)),
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();

        assert!(parent_triggered.get());
        assert!(!entry_triggered.get());
        assert!(!current_triggered.get());

        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position: point(px(10.), px(40.)),
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();

        assert!(entry_triggered.get());
        assert!(!current_triggered.get());

        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Right,
            position: point(px(10.), px(80.)),
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();

        assert!(current_triggered.get());
    }

    #[gpui::test]
    fn menu_item_icon_has_no_vertical_offset(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let mut icon = NyaMenuItem::action("粘贴")
                .icon("icons/paste.svg")
                .shortcut("Ctrl+Shift+V")
                .component_icon(cx)
                .expect("menu icon");
            assert_eq!(icon.style().position, None);
            assert_eq!(icon.style().inset.top, None);
        });
    }
}
