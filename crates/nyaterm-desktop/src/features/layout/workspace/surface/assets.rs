use std::{
    collections::{BTreeSet, HashSet},
    ops::Range,
    sync::Arc,
};

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, ClipboardKind, Context, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, Rgba, ScrollHandle,
    SharedString, StatefulInteractiveElement, UniformListDecoration, WeakEntity, Window, canvas,
    div, prelude::*, px, rgb, svg, uniform_list,
};
use nyaterm_core::{
    AssetDisplayLabels, AssetFilterKey, AssetRecord, AssetSortDirection, AssetViewMode,
    ConnectionType, SavedConnection, StartWorkspaceMode, build_group_path, format_accelerators,
    format_asset_address, format_asset_card_address, format_asset_port, format_bytes,
    format_cpu_summary, format_disk_summary, has_gpu, has_npu, is_linux_asset, is_windows_asset,
    relative_group_path_label,
};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaContextMenu, NyaHorizontalScrollbar,
    NyaIconButton, NyaScrollable, NyaSearchInput, NyaSelect, NyaTooltip, NyaUniformListScrollbar,
    ThemePalette,
};

use crate::features::NyaTermApp;
use crate::features::assets::{
    ASSET_CARD_ROW_HEIGHT, ASSET_SELECT_COLUMN_WIDTH, ASSET_TABLE_ACTIONS_WIDTH,
    ASSET_TABLE_ROW_HEIGHT, AssetColumn,
};
use crate::features::formatting::{format_exact_timestamp_ms, format_last_used_ms};
use crate::features::shell::WorkspaceTabDragPayload;
use crate::features::view_widgets::connection_type_icon;
use nyaterm_ui::icons::resolve_connection_icon;

mod detail;

const ASSET_CARD_MIN_WIDTH: f32 = 300.;
const ASSET_CARD_GAP: f32 = 8.;
const ASSET_CARD_HORIZONTAL_PADDING: f32 = 24.;
const ASSET_SCROLLBAR_TRACK_WIDTH: f32 = 12.;

fn is_numeric_column(column: AssetColumn) -> bool {
    matches!(
        column,
        AssetColumn::Port | AssetColumn::Cpu | AssetColumn::Memory | AssetColumn::Storage
    )
}

fn is_copyable_asset_address(
    connection: &SavedConnection,
    address: &str,
    labels: &AssetDisplayLabels,
) -> bool {
    !matches!(connection.config, ConnectionType::LocalTerminal { .. })
        && !address.is_empty()
        && address != labels.not_applicable
}

fn asset_has_hardware_summary(connection: &SavedConnection, labels: &AssetDisplayLabels) -> bool {
    let Some(asset) = connection.asset.as_ref() else {
        return false;
    };
    format_cpu_summary(Some(asset), labels) != labels.not_applicable
        || asset.memory_bytes.is_some()
        || format_disk_summary(asset.disks.as_deref(), labels) != labels.not_applicable
        || asset
            .accelerators
            .as_deref()
            .is_some_and(|list| !list.is_empty())
}

struct AssetRowActionsDecoration {
    records: Arc<[AssetRecord]>,
    app: WeakEntity<NyaTermApp>,
    horizontal_scroll: ScrollHandle,
    /// The row fill for each parity. The pinned action column must repeat the
    /// trim of the row it covers or a color seam shows at the column boundary.
    row_backgrounds: [Rgba; 2],
    border: u32,
    primary: u32,
}

impl AssetRowActionsDecoration {
    fn new(
        records: Arc<[AssetRecord]>,
        app: WeakEntity<NyaTermApp>,
        horizontal_scroll: ScrollHandle,
        row_backgrounds: [Rgba; 2],
        border: u32,
        primary: u32,
    ) -> Self {
        Self {
            records,
            app,
            horizontal_scroll,
            row_backgrounds,
            border,
            primary,
        }
    }
}

impl UniformListDecoration for AssetRowActionsDecoration {
    fn compute(
        &self,
        visible_range: Range<usize>,
        _bounds: Bounds<Pixels>,
        _scroll_offset: Point<Pixels>,
        item_height: Pixels,
        _item_count: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let viewport_width = self.horizontal_scroll.bounds().size.width;
        let horizontal_offset = self.horizontal_scroll.offset().x;
        let scrolled_horizontally = horizontal_offset < px(-1.);
        let action_left = asset_action_left_in_decoration(viewport_width, horizontal_offset);
        let mut layer = div().relative().size_full();

        for index in visible_range {
            let Some(record) = self.records.get(index) else {
                continue;
            };
            let connection = record.connection.clone();
            let edit = connection.clone();
            let inspect_id = connection.id.clone();
            let inspect_app = self.app.clone();
            let connect_app = self.app.clone();
            let edit_app = self.app.clone();
            let menu_app = self.app.clone();
            let menu_id = connection.id.clone();
            let selector = format!("asset-actions-{}", connection.id);

            let (background, inspected) = self
                .app
                .upgrade()
                .map(|app| {
                    let app = app.read(cx);
                    let palette = app.theme_palette();
                    let bg = if app.start_workspace.is_asset_selected(&record.connection.id) {
                        app.shell_surface_color(asset_selected_fill(palette))
                    } else if app.start_workspace.is_asset_hovered(&record.connection.id) {
                        app.shell_surface_color(asset_row_fills(palette).hover)
                    } else {
                        self.row_backgrounds[index % 2]
                    };
                    let inspected = app.start_workspace.inspected_asset_id()
                        == Some(record.connection.id.as_str());
                    (bg, inspected)
                })
                .unwrap_or((self.row_backgrounds[index % 2], false));
            let hover_app = self.app.clone();
            let hover_id = record.connection.id.clone();
            layer = layer.child(
                div()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .capture_any_mouse_down(move |event: &MouseDownEvent, _, cx| {
                        if event.button == MouseButton::Right
                            && let Some(app) = menu_app.upgrade()
                        {
                            app.update(cx, |this, _| {
                                this.start_workspace
                                    .set_context_connection_id(Some(menu_id.clone()));
                            });
                        }
                    })
                    .absolute()
                    .left(action_left)
                    .top(item_height * index)
                    .h(item_height)
                    .w(px(ASSET_TABLE_ACTIONS_WIDTH))
                    .pl(px(4.))
                    .pr(px(14.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(3.))
                    .border_b_1()
                    .when(scrolled_horizontally, |this| this.border_l_1())
                    .border_color(rgb(self.border))
                    .bg(background)
                    .on_hover(move |hovered, _, cx| {
                        if let Some(app) = hover_app.upgrade() {
                            app.update(cx, |app, cx| {
                                if app.start_workspace.set_asset_hovered(&hover_id, *hovered) {
                                    cx.notify();
                                }
                            });
                        }
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(asset_action_button(
                        format!("asset-inspect-{}", connection.id),
                        "icons/info.svg",
                        t!("assets.details"),
                        if inspected { self.primary } else { self.border },
                        move |_, _, cx| {
                            cx.stop_propagation();
                            let Some(app) = inspect_app.upgrade() else {
                                return;
                            };
                            app.update(cx, |this, cx| {
                                if this.start_workspace.toggle_inspected_asset(&inspect_id) {
                                    cx.notify();
                                }
                            });
                        },
                    ))
                    .child(asset_action_button(
                        format!("asset-connect-{}", connection.id),
                        "icons/conn/connect.svg",
                        t!("savedConnections.connect"),
                        self.border,
                        move |_, window, cx| {
                            cx.stop_propagation();
                            let Some(app) = connect_app.upgrade() else {
                                return;
                            };
                            app.update(cx, |this, cx| {
                                this.start_saved_connections_by_ids(
                                    std::slice::from_ref(&connection.id),
                                    window,
                                    cx,
                                );
                            });
                        },
                    ))
                    .child(asset_action_button(
                        format!("asset-edit-{}", edit.id),
                        "icons/edit.svg",
                        t!("savedConnections.edit"),
                        self.border,
                        move |_, window, cx| {
                            cx.stop_propagation();
                            let Some(app) = edit_app.upgrade() else {
                                return;
                            };
                            app.update(cx, |this, cx| {
                                this.edit_saved_connection_by_id(&edit.id, window, cx);
                            });
                        },
                    )),
            );
        }

        layer.into_any_element()
    }
}

fn asset_selected_fill(palette: ThemePalette) -> u32 {
    let mix = if palette.is_dark() { 0.28 } else { 0.16 };
    let channel = |shift: u32| {
        let base = ((palette.bg >> shift) & 255u32) as f32;
        let accent = ((palette.primary >> shift) & 255u32) as f32;
        (base * (1. - mix) + accent * mix).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

fn asset_action_left_in_decoration(viewport_width: Pixels, horizontal_scroll: Pixels) -> Pixels {
    viewport_width - horizontal_scroll - px(ASSET_TABLE_ACTIONS_WIDTH)
}

/// The alternating-row fill pair used by the asset list.
///
/// A zebra stripe needs a measurable step above the base row with a clearly
/// higher hover fill. The palette's `surface` fails the first step on several
/// dark themes (tokyo-night differs by 2-3 levels, one-dark-pro by 6,
/// github-dark by 9), so dark themes derive the stripe from
/// `surface_elevated` instead. Light themes keep the established `surface`
/// tint so the stripe stays subtle.
///
/// This lives beside the list instead of in `ThemePalette` because the shared
/// theme layer is owned by the input/theme work; move it there once the palette
/// exposes a first-class alternating-row token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AssetRowFills {
    stripe: u32,
    hover: u32,
}

/// Contrast each zebra step must clear. Dark themes split the base-to-raised
/// range evenly when that range is wide enough; narrower ranges get an explicit
/// stripe step and a hover fill lifted above the raised surface.
const ASSET_ROW_TARGET_CONTRAST: f32 = 1.13;

fn asset_row_fills(palette: ThemePalette) -> AssetRowFills {
    if !palette.is_dark() {
        return AssetRowFills {
            stripe: palette.surface,
            hover: palette.surface_elevated,
        };
    }
    let base = palette.bg;
    let mut ceiling = palette.surface_elevated;
    if relative_luminance(ceiling) <= relative_luminance(base) {
        // Custom themes may point the raised surface at or below the base; lift
        // the ceiling toward the theme text colour instead of inventing a colour.
        ceiling = mix_rgb(base, palette.text, 0.12);
    }
    let balanced = contrast_ratio(base, ceiling).sqrt();
    let stripe = if balanced >= ASSET_ROW_TARGET_CONTRAST {
        // Equal perceptual steps: the stripe sits at the geometric mean of the
        // two luminances, so hover stays the raised surface colour.
        let target = (((relative_luminance(base) + 0.05) * (relative_luminance(ceiling) + 0.05))
            .sqrt())
            - 0.05;
        mix_at_luminance(base, ceiling, target)
    } else {
        mix_at_luminance(
            base,
            ceiling,
            ASSET_ROW_TARGET_CONTRAST * (relative_luminance(base) + 0.05) - 0.05,
        )
    };
    let hover = if contrast_ratio(stripe, ceiling) >= ASSET_ROW_TARGET_CONTRAST {
        ceiling
    } else {
        let target = ASSET_ROW_TARGET_CONTRAST * (relative_luminance(stripe) + 0.05) - 0.05;
        mix_at_luminance(ceiling, palette.text, target)
    };
    AssetRowFills { stripe, hover }
}

/// Mixes `from` toward `to` until the blend reaches `target` relative luminance.
/// Falls back to `to` when the range cannot reach it.
fn mix_at_luminance(from: u32, to: u32, target: f32) -> u32 {
    if relative_luminance(to) <= target {
        return to;
    }
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..12 {
        let mid = (low + high) / 2.;
        if relative_luminance(mix_rgb(from, to, mid)) < target {
            low = mid;
        } else {
            high = mid;
        }
    }
    mix_rgb(from, to, high)
}

fn relative_luminance(color: u32) -> f32 {
    let channel = |shift: u32| {
        let value = ((color >> shift) & 0xff) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.045) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let mix = |shift: u32| {
        let from = ((a >> shift) & 0xff) as f32;
        let to = ((b >> shift) & 0xff) as f32;
        (from + (to - from) * t).round().clamp(0., 255.) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn asset_action_button(
    id: impl Into<SharedString>,
    icon_path: &'static str,
    tooltip: impl Into<SharedString>,
    border: u32,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = id.into();
    let selector = id.to_string();
    div()
        .id(SharedString::from(format!("{id}-shell")))
        .debug_selector(move || selector.clone())
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(rgb(border))
        .child(
            NyaIconButton::new(id, icon_path)
                .icon_size(px(14.))
                .tooltip(tooltip)
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_click(event, window, cx);
                }),
        )
        .into_any_element()
}

fn responsive_asset_card_columns(viewport_width: f32) -> usize {
    if !viewport_width.is_finite() || viewport_width <= 0. {
        return 1;
    }
    let available = (viewport_width - ASSET_CARD_HORIZONTAL_PADDING).max(0.);
    (((available + ASSET_CARD_GAP) / (ASSET_CARD_MIN_WIDTH + ASSET_CARD_GAP)).floor() as usize)
        .clamp(1, 5)
}

impl NyaTermApp {
    fn active_asset_connection_ids(&self) -> HashSet<String> {
        self.session
            .metadata_entries()
            .filter(|(_, metadata)| !metadata.disconnected)
            .filter_map(|(_, metadata)| metadata.source_connection_id.clone())
            .collect()
    }

    fn active_group_path_label(&self) -> String {
        let path = build_group_path(
            self.connection_state.groups(),
            self.start_workspace.selected_group_id(),
        );
        path.into_iter()
            .map(|part| {
                if part.id.is_none() {
                    t!("assets.title").to_string()
                } else {
                    part.name
                }
            })
            .collect::<Vec<_>>()
            .join(" / ")
    }

    fn asset_name(
        &self,
        connection: &SavedConnection,
        label: gpui::Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(edit) = self.connection_state.asset_rename(&connection.id) else {
            return label.child(connection.name.clone()).into_any_element();
        };
        let field = edit.field.entity_id();
        nyaterm_connections_gpui::rows::inline_name_input(
            edit.field.clone(),
            self.theme_palette(),
            self.effective_ui_metrics(),
            edit.invalid,
            cx,
        )
        .flex_none()
        .w_full()
        .on_key_down(cx.listener(move |app, event: &KeyDownEvent, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                app.cancel_connection_rename(field, cx);
            }
        }))
        .into_any_element()
    }

    fn asset_item(
        &self,
        connection_id: &str,
        view: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let menu_id = connection_id.to_string();
        let click_id = connection_id.to_string();
        let hover_id = connection_id.to_string();
        let selector = format!("asset-{view}-{connection_id}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, _| {
                if event.button == MouseButton::Right {
                    this.start_workspace
                        .set_context_connection_id(Some(menu_id.clone()));
                }
            }))
            .on_hover(cx.listener(move |this, hovered, _, cx| {
                if this.start_workspace.set_asset_hovered(&hover_id, *hovered) {
                    cx.notify();
                }
            }))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    let clicks = match event {
                        gpui::ClickEvent::Mouse(mouse) if mouse.up.button == MouseButton::Left => {
                            event.click_count()
                        }
                        _ => return,
                    };
                    cx.stop_propagation();
                    let modifiers = window.modifiers();
                    if clicks == 1 {
                        let mut changed = this
                            .start_workspace
                            .set_focused_asset_id(Some(click_id.clone()));
                        if modifiers.shift {
                            let additive = modifiers.control || modifiers.platform;
                            let records = this.start_workspace.visible_records().to_vec();
                            changed |= this
                                .start_workspace
                                .select_asset_range(&records, &click_id, additive);
                        } else if modifiers.control || modifiers.platform {
                            changed |= this.start_workspace.toggle_asset_selection(&click_id);
                        } else if this.start_workspace.inspected_asset_id().is_some() {
                            changed |= this
                                .start_workspace
                                .set_inspected_asset(Some(click_id.clone()));
                        }
                        if changed {
                            cx.notify();
                        }
                    } else if clicks == 2
                        && !modifiers.shift
                        && !modifiers.control
                        && !modifiers.platform
                    {
                        this.start_saved_connections_by_ids(
                            std::slice::from_ref(&click_id),
                            window,
                            cx,
                        );
                    }
                }),
            )
    }

    /// Keep checkbox clicks isolated from the item's double-click action.
    fn asset_select_checkbox(
        &self,
        connection_id: &str,
        view: &str,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("asset-select-{view}-{connection_id}");
        let selector = id.clone();
        let target = connection_id.to_string();
        let checked = self.start_workspace.is_asset_selected(connection_id);
        div()
            .id(SharedString::from(format!("{id}-shell")))
            .debug_selector(move || selector.clone())
            .w(px(if compact {
                20.
            } else {
                ASSET_SELECT_COLUMN_WIDTH
            }))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(NyaCheckbox::new(id).checked(checked).on_click(cx.listener(
                move |this, _: &bool, window, cx| {
                    cx.stop_propagation();
                    let modifiers = window.modifiers();
                    if modifiers.shift {
                        let additive = modifiers.control || modifiers.platform;
                        let records = this.start_workspace.visible_records().to_vec();
                        if this
                            .start_workspace
                            .select_asset_range(&records, &target, additive)
                        {
                            cx.notify();
                        }
                    } else {
                        this.toggle_asset_selection(&target, cx);
                    }
                },
            )))
            .into_any_element()
    }

    /// Header checkbox that selects or clears everything currently visible.
    fn asset_select_all_checkbox(
        &self,
        checked: bool,
        header: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self
            .start_workspace
            .visible_selected_count(self.start_workspace.visible_records());
        div()
            .id(if header {
                "asset-select-all-header-shell"
            } else {
                "asset-select-all-shell"
            })
            .debug_selector(|| "asset-select-all-shell".to_string())
            .flex_none()
            .min_h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .when(header, |this| this.w(px(ASSET_SELECT_COLUMN_WIDTH)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                NyaCheckbox::new(if header {
                    "asset-select-all-header"
                } else {
                    "asset-select-all"
                })
                .checked(checked)
                .indeterminate(selected > 0 && !checked)
                .map(|checkbox| {
                    if header {
                        checkbox
                    } else {
                        checkbox.label(t!("assets.selectAll"))
                    }
                })
                .on_click(cx.listener(move |this, _: &bool, _, cx| {
                    cx.stop_propagation();
                    this.toggle_asset_select_all(cx);
                })),
            )
            .into_any_element()
    }

    pub(in crate::features) fn toggle_asset_selection(
        &mut self,
        connection_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.start_workspace.toggle_asset_selection(connection_id) {
            cx.notify();
        }
    }

    pub(in crate::features) fn toggle_asset_select_all(&mut self, cx: &mut Context<Self>) {
        let records = self.start_workspace.visible_records().to_vec();
        let changed = if self.start_workspace.all_assets_selected(&records) {
            self.start_workspace.deselect_visible_assets(&records)
        } else {
            self.start_workspace.select_all_assets(&records)
        };
        if changed {
            cx.notify();
        }
    }

    pub(in crate::features) fn clear_asset_selection(&mut self, cx: &mut Context<Self>) {
        if self.start_workspace.clear_asset_selection() {
            cx.notify();
        }
    }

    fn copy_asset_address(&mut self, address: String, cx: &mut Context<Self>) {
        cx.write_clipboard(
            ClipboardKind::Standard,
            ClipboardItem::new_string(address.clone()),
        );
        self.shell
            .set_status(t!("assets.addressCopied", address = address.as_str()).to_string());
        cx.notify();
    }

    fn asset_inline_copy_button(
        &self,
        id: String,
        address: String,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let tooltip = t!("assets.copyAddress");
        div()
            .id(SharedString::from(id))
            .size(px(20.))
            .flex_none()
            .rounded_sm()
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .opacity(if visible { 0.85 } else { 0.0 })
            .hover(|style| style.opacity(1.0).bg(rgb(palette.hover)))
            .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.copy_asset_address(address.clone(), cx);
            }))
            .child(
                svg()
                    .path("icons/copy.svg")
                    .size(px(12.))
                    .text_color(rgb(palette.text_muted)),
            )
            .into_any_element()
    }

    fn asset_tag_pills(&self, tags: &[String], max_visible: usize) -> Option<AnyElement> {
        if tags.is_empty() {
            return None;
        }
        let palette = self.theme_palette();
        let mut strip = div().flex().items_center().gap_1().overflow_hidden();
        for tag in tags.iter().take(max_visible) {
            strip = strip.child(
                div()
                    .max_w(px(84.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .px(px(5.))
                    .py(px(1.))
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(self.shell_surface_color(palette.surface))
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(tag.clone()),
            );
        }
        let overflow = tags.len().saturating_sub(max_visible);
        if overflow > 0 {
            let extra_tooltip = tags[max_visible..].join(", ");
            strip = strip.child(
                div()
                    .id(SharedString::from(format!(
                        "asset-tag-more-{extra_tooltip}"
                    )))
                    .flex_none()
                    .px(px(4.))
                    .py(px(1.))
                    .rounded_sm()
                    .bg(rgb(palette.hover))
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .tooltip(move |window, cx| {
                        NyaTooltip::new(extra_tooltip.clone()).build(window, cx)
                    })
                    .child(format!("+{overflow}")),
            );
        }
        Some(strip.into_any_element())
    }

    fn asset_context_menu(
        &self,
        container: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        NyaContextMenu::new_dynamic(
            container.capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                if event.button == MouseButton::Right {
                    this.start_workspace.set_context_connection_id(None);
                }
            })),
            move |_, cx| {
                let Some(app) = app.upgrade() else {
                    return Vec::new();
                };
                app.update(cx, |this, cx| {
                    let Some(id) = this
                        .start_workspace
                        .context_connection_id()
                        .map(str::to_string)
                    else {
                        return Vec::new();
                    };
                    let target_ids = this.start_workspace.asset_menu_target_ids(&id);
                    this.connection_target_menu_items(id, target_ids, cx)
                })
            },
        )
        .into_any_element()
    }

    pub(in crate::features) fn empty_workspace_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mode = self.start_workspace.mode();
        let content = match mode {
            StartWorkspaceMode::Workbench => self.workbench_workspace_state(cx).into_any_element(),
            StartWorkspaceMode::Assets => self.asset_workspace_state(cx),
            StartWorkspaceMode::Monitoring => self.monitoring_empty_workspace_state(cx),
        };
        let palette = self.theme_palette();
        // Asset controls and text use the application palette, including their background.
        let background = match mode {
            StartWorkspaceMode::Workbench => self.terminal_theme_palette().terminal_bg,
            StartWorkspaceMode::Assets | StartWorkspaceMode::Monitoring => palette.bg,
        };
        div()
            .id("empty-workspace-tab-drop")
            .track_focus(self.terminal.input_focus())
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(match mode {
                StartWorkspaceMode::Workbench => self.shell_terminal_surface_color(background),
                StartWorkspaceMode::Assets | StartWorkspaceMode::Monitoring => {
                    self.shell_surface_color(background)
                }
            })
            // Empty workspaces hide the tab strip, so the surface must receive
            // tab drops before the outside-release fallback creates a window.
            .drag_over::<WorkspaceTabDragPayload>(move |this, _, _, _| {
                this.border_2().border_color(rgb(palette.focus_ring))
            })
            .on_drop(
                cx.listener(|this, payload: &WorkspaceTabDragPayload, _, cx| {
                    this.accept_session_tab_drop(payload, cx);
                    if payload.source_workspace_id != this.workspace_id {
                        this.request_tab_tree_move(
                            payload,
                            nyaterm_core::MoveTabPlacement::Append,
                            cx,
                        );
                    }
                }),
            )
            .child(content)
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .h(px(32.))
                            .flex()
                            .items_center()
                            .gap_1()
                            .p(px(2.))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(self.shell_surface_color(palette.surface))
                            .child(self.start_workspace_mode_button(
                                StartWorkspaceMode::Workbench,
                                t!("assets.workbench"),
                                cx,
                            ))
                            .child(self.start_workspace_mode_button(
                                StartWorkspaceMode::Assets,
                                t!("assets.assets"),
                                cx,
                            ))
                            .child(self.start_workspace_mode_button(
                                StartWorkspaceMode::Monitoring,
                                t!("monitoring.title"),
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }

    fn start_workspace_mode_button(
        &self,
        mode: StartWorkspaceMode,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let active = self.start_workspace.mode() == mode;
        div()
            .id(SharedString::from(format!(
                "start-workspace-mode-{}",
                mode.as_str()
            )))
            .h(px(26.))
            .px_3()
            .rounded_sm()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .font_weight(FontWeight(if active { 600. } else { 500. }))
            .text_color(rgb(if active {
                palette.primary
            } else {
                palette.text_muted
            }))
            .bg(if active {
                rgb(palette.hover)
            } else {
                rgb(palette.surface)
            })
            .hover(|this| this.bg(rgb(palette.hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.start_workspace.set_mode(mode) {
                    this.persist_ui_layout();
                    cx.notify();
                }
            }))
            .child(label.into())
            .into_any_element()
    }

    fn asset_workspace_state(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.asset_workspace_content(true, cx)
    }

    pub(in crate::features) fn asset_workspace_content(
        &mut self,
        include_start_padding: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        self.start_workspace.sync_group_options_for_catalog(
            self.connection_state.catalog_revisions().1,
            self.connection_state.groups(),
            cx,
        );
        self.start_workspace.sync_sort_select(cx);
        let labels = AssetDisplayLabels {
            none: t!("assets.none").to_string(),
            not_applicable: t!("assets.notApplicable").to_string(),
            local_machine: t!("assets.localMachine").to_string(),
        };
        let records: Arc<[AssetRecord]> = self.start_workspace.records(
            self.connection_state.catalog_revisions(),
            self.connection_state.connections(),
            self.connection_state.groups(),
            &labels,
            &t!("assets.title"),
        );
        let active_connections = Arc::new(self.active_asset_connection_ids());
        let active_group_path = Arc::new(self.active_group_path_label());
        let search = self.start_workspace.search_field();
        let group_select = self.start_workspace.group_select();
        let sort_select = self.start_workspace.sort_select();
        let list_mode = self.start_workspace.view_mode() == AssetViewMode::List;
        let count = records.len();
        let total_count = self.start_workspace.total_source_count();
        let selected_count = self.start_workspace.selected_asset_count();
        let hidden_selected = self.start_workspace.hidden_selected_count(&records);
        let all_selected = self.start_workspace.all_assets_selected(&records);
        let has_filters = self.start_workspace.has_active_filters();
        let selected_group_id = self.start_workspace.selected_group_id().map(str::to_string);
        let inspected_record = self.start_workspace.inspected_asset_id().and_then(|id| {
            records
                .iter()
                .find(|record| record.connection.id == id)
                .cloned()
                .or_else(|| {
                    self.connection_state
                        .connection_by_id(id)
                        .cloned()
                        .map(|connection| {
                            let group_path = nyaterm_core::group_path_label(
                                self.connection_state.groups(),
                                connection.group_id.as_deref(),
                                &t!("assets.title"),
                            );
                            AssetRecord {
                                connection_time_ms: connection.last_used_at_ms,
                                connection,
                                group_path,
                                group_sort_order: 0,
                                search_text: String::new(),
                            }
                        })
                })
        });

        let body = if records.is_empty() {
            self.asset_empty_state(total_count, has_filters, selected_group_id.clone(), cx)
        } else if list_mode {
            self.asset_table(
                records,
                labels.clone(),
                active_connections.clone(),
                active_group_path.clone(),
                cx,
            )
        } else {
            self.asset_cards(
                records,
                labels.clone(),
                active_connections.clone(),
                active_group_path.clone(),
                cx,
            )
        };

        let count_label = if has_filters && count != total_count {
            t!("assets.filteredItems", shown = count, total = total_count)
        } else {
            t!("assets.items", count = count)
        };

        let sort_state = self.start_workspace.sort();
        let new_group_id = selected_group_id.clone();

        div()
            .id("asset-workspace-root")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when(include_start_padding, |this| this.pt(px(52.)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(rgb(palette.text))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let search_focused = this
                    .start_workspace
                    .search_field()
                    .read(cx)
                    .component_focus_handle(cx)
                    .is_focused(window);
                if search_focused || this.connection_state.asset_rename_active() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "down" => {
                        if this.start_workspace.move_focused_asset(1).is_some() {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    "up" => {
                        if this.start_workspace.move_focused_asset(-1).is_some() {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    "space" => {
                        if let Some(id) =
                            this.start_workspace.focused_asset_id().map(str::to_string)
                        {
                            cx.stop_propagation();
                            this.toggle_asset_selection(&id, cx);
                        }
                    }
                    "enter" => {
                        if let Some(id) =
                            this.start_workspace.focused_asset_id().map(str::to_string)
                        {
                            cx.stop_propagation();
                            this.start_saved_connections_by_ids(
                                std::slice::from_ref(&id),
                                window,
                                cx,
                            );
                        }
                    }
                    "escape"
                        if this.start_workspace.set_inspected_asset(None)
                            || this.start_workspace.clear_asset_selection() =>
                    {
                        cx.stop_propagation();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            // Row 1: Primary toolbar (Group selector + Search + Breadcrumb + Sort/View/New)
            .child(
                div()
                    .flex_none()
                    .px_5()
                    .pb_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(210.))
                            .flex_none()
                            .child(NyaSelect::new(&group_select)),
                    )
                    .child(
                        div()
                            .h(px(32.))
                            .flex_1()
                            .min_w(px(220.))
                            .max_w(px(540.))
                            .child(NyaSearchInput::new("asset-workspace-search", &search)),
                    )
                    .when(selected_group_id.is_some(), |this| {
                        this.child(self.asset_breadcrumb(cx))
                    })
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(!list_mode, |this| {
                                this.child(
                                    div()
                                        .w(px(144.))
                                        .flex_none()
                                        .child(NyaSelect::new(&sort_select)),
                                )
                                .when_some(
                                    sort_state,
                                    |this, sort| {
                                        let ascending = sort.direction == AssetSortDirection::Asc;
                                        let icon = if ascending {
                                            "icons/fe/sort-ascending.svg"
                                        } else {
                                            "icons/fe/sort-descending.svg"
                                        };
                                        let tooltip = if ascending {
                                            t!("assets.sortAscending")
                                        } else {
                                            t!("assets.sortDescending")
                                        };
                                        this.child(
                                            div()
                                                .size(px(30.))
                                                .flex_none()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(rgb(palette.border))
                                                .bg(self.shell_surface_color(palette.surface))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    NyaIconButton::new(
                                                        "asset-sort-direction",
                                                        icon,
                                                    )
                                                    .icon_size(px(14.))
                                                    .tooltip(tooltip)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if this
                                                            .start_workspace
                                                            .toggle_sort_direction()
                                                        {
                                                            this.persist_ui_layout();
                                                            cx.notify();
                                                        }
                                                    })),
                                                ),
                                        )
                                    },
                                )
                            })
                            .child(
                                div()
                                    .h(px(30.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.))
                                    .p(px(2.))
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(self.shell_surface_color(palette.surface))
                                    .child(self.asset_view_button(
                                        AssetViewMode::List,
                                        "icons/view-list.svg",
                                        t!("assets.list"),
                                        cx,
                                    ))
                                    .child(self.asset_view_button(
                                        AssetViewMode::Cards,
                                        "icons/view-grid.svg",
                                        t!("assets.cards"),
                                        cx,
                                    )),
                            )
                            .child(
                                NyaButton::new("asset-new-connection", t!("assets.newConnection"))
                                    .small()
                                    .icon("icons/plus.svg")
                                    .variant(NyaButtonVariant::Primary)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_connection_editor(
                                            None,
                                            new_group_id.clone(),
                                            false,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            // Row 2: Contextual batch action bar OR filter & summary strip
            .child(if selected_count > 0 {
                let selected_label = if hidden_selected > 0 {
                    t!(
                        "assets.selectedCount",
                        count = selected_count,
                        hidden = hidden_selected
                    )
                } else {
                    t!("assets.selectedCountOnly", count = selected_count)
                };
                div()
                    .min_h(px(38.))
                    .py_1()
                    .px_5()
                    .flex_none()
                    .border_t_1()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .bg(self.shell_surface_color(asset_selected_fill(palette)))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(!list_mode, |this| {
                        this.child(self.asset_select_all_checkbox(all_selected, false, cx))
                    })
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.text))
                            .child(selected_label),
                    )
                    .child(
                        NyaButton::new("asset-batch-connect", t!("assets.batchConnect"))
                            .small()
                            .icon("icons/conn/connect.svg")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let ids = this.start_workspace.selected_asset_ids();
                                if !ids.is_empty() {
                                    this.start_saved_connections_by_ids(&ids, window, cx);
                                }
                            })),
                    )
                    .child(
                        NyaButton::new("asset-batch-edit", t!("assets.batchEdit"))
                            .small()
                            .variant(NyaButtonVariant::Primary)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_asset_batch_edit(window, cx);
                            })),
                    )
                    .child(
                        NyaButton::new("asset-select-clear", t!("assets.clearSelection"))
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_asset_selection(cx);
                            })),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(count_label),
                    )
            } else {
                div()
                    .min_h(px(36.))
                    .py_1()
                    .px_5()
                    .flex_none()
                    .border_t_1()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .bg(self.shell_surface_color(palette.section_header))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.asset_filter_buttons(cx))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(!list_mode, |this| {
                                this.child(self.asset_select_all_checkbox(all_selected, false, cx))
                            })
                            .when(has_filters, |this| {
                                this.child(
                                    NyaButton::new(
                                        "asset-clear-filters",
                                        t!("assets.clearFilters"),
                                    )
                                    .small()
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.start_workspace.clear_search_and_filters(cx);
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .child(count_label),
                            ),
                    )
            })
            // Body + Optional Quick Detail Drawer
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(body),
                    )
                    .when_some(inspected_record, |this, record| {
                        let connected = active_connections.contains(&record.connection.id);
                        this.child(self.asset_detail_drawer(
                            &record.connection,
                            &record.group_path,
                            connected,
                            &labels,
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }

    fn asset_empty_state(
        &self,
        total_count: usize,
        has_filters: bool,
        selected_group_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let message = if total_count == 0 {
            t!("assets.emptyHint")
        } else {
            t!("assets.noResults")
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                svg()
                    .path("icons/assets.svg")
                    .size(px(28.))
                    .text_color(rgb(palette.text_dimmed)),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(message),
            )
            .when(has_filters, |this| {
                this.child(
                    NyaButton::new("asset-empty-clear-filters", t!("assets.clearFilters"))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_workspace.clear_search_and_filters(cx);
                            cx.notify();
                        })),
                )
            })
            .when(total_count == 0, |this| {
                this.child(
                    NyaButton::new("asset-empty-new-connection", t!("assets.newConnection"))
                        .small()
                        .icon("icons/plus.svg")
                        .variant(NyaButtonVariant::Primary)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_connection_editor(
                                None,
                                selected_group_id.clone(),
                                false,
                                window,
                                cx,
                            );
                        })),
                )
            })
            .into_any_element()
    }

    fn asset_filter_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let connections = self.connection_state.connections();
        let active_filters = self.start_workspace.filters();

        let mut gpu_count = 0usize;
        let mut npu_count = 0usize;
        let mut linux_count = 0usize;
        let mut windows_count = 0usize;
        let mut tags = BTreeSet::new();

        for connection in connections {
            let asset = connection.asset.as_ref();
            if has_gpu(asset) {
                gpu_count += 1;
            }
            if has_npu(asset) {
                npu_count += 1;
            }
            if is_linux_asset(asset) {
                linux_count += 1;
            }
            if is_windows_asset(asset) {
                windows_count += 1;
            }
            for tag in &connection.tags {
                tags.insert(tag.clone());
            }
        }
        tags.extend(active_filters.iter().filter_map(|filter| match filter {
            AssetFilterKey::Tag(tag) => Some(tag.clone()),
            _ => None,
        }));

        let mut row = div()
            .id("asset-tag-filters")
            .min_w_0()
            .flex_1()
            .max_h(px(64.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1();
        let all_active = active_filters.is_empty();
        row = row.child(self.asset_filter_button(None, t!("assets.all"), all_active, cx));

        let fact_chips = [
            (AssetFilterKey::Gpu, t!("assets.gpu"), gpu_count),
            (AssetFilterKey::Npu, t!("assets.npu"), npu_count),
            (AssetFilterKey::Linux, t!("assets.linux"), linux_count),
            (AssetFilterKey::Windows, t!("assets.windows"), windows_count),
        ];
        let mut rendered_fact_chip = false;
        for (key, base_label, chip_count) in fact_chips {
            let active = active_filters.contains(&key);
            if chip_count == 0 && !active {
                continue;
            }
            rendered_fact_chip = true;
            let label = if chip_count > 0 {
                format!("{base_label} · {chip_count}")
            } else {
                base_label.to_string()
            };
            row = row.child(self.asset_filter_button(Some(key), label, active, cx));
        }

        if rendered_fact_chip && !tags.is_empty() {
            row = row.child(
                div()
                    .mx(px(2.))
                    .w(px(1.))
                    .h(px(14.))
                    .bg(rgb(palette.border)),
            );
        }

        for label in tags {
            let filter = AssetFilterKey::Tag(label.clone());
            row = row.child(self.asset_filter_button(
                Some(filter.clone()),
                label,
                active_filters.contains(&filter),
                cx,
            ));
        }
        row.overflow_y_scrollbar().into_any_element()
    }

    fn asset_filter_button(
        &self,
        filter: Option<AssetFilterKey>,
        label: impl Into<SharedString>,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = match filter.as_ref() {
            Some(AssetFilterKey::Linux) => "linux".to_string(),
            Some(AssetFilterKey::Windows) => "windows".to_string(),
            Some(AssetFilterKey::Gpu) => "gpu".to_string(),
            Some(AssetFilterKey::Npu) => "npu".to_string(),
            Some(AssetFilterKey::Tag(tag)) => format!("tag-{tag}"),
            None => "all".to_string(),
        };
        NyaButton::new(format!("asset-filter-{id}"), label)
            .small()
            .selected(active)
            .on_click(cx.listener(move |this, _, _, cx| {
                match filter.clone() {
                    Some(filter) => this.start_workspace.toggle_filter(filter),
                    None => this.start_workspace.clear_filters(),
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn asset_view_button(
        &self,
        mode: AssetViewMode,
        icon_path: &'static str,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let active = self.start_workspace.view_mode() == mode;
        let id = if mode == AssetViewMode::List {
            "list"
        } else {
            "cards"
        };
        let selector = format!("asset-view-{id}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .h(px(24.))
            .px_2()
            .rounded_sm()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .font_weight(FontWeight(if active { 600. } else { 500. }))
            .text_color(rgb(if active {
                palette.primary
            } else {
                palette.text_muted
            }))
            .bg(if active {
                rgb(palette.hover)
            } else {
                rgb(palette.surface)
            })
            .hover(|this| this.bg(rgb(palette.hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.start_workspace.view_mode() != mode {
                    this.start_workspace.set_view_mode(mode);
                    this.persist_ui_layout();
                    cx.notify();
                }
            }))
            .child(
                svg()
                    .path(icon_path)
                    .size(px(13.))
                    .text_color(rgb(if active {
                        palette.primary
                    } else {
                        palette.text_muted
                    })),
            )
            .child(label.into())
            .into_any_element()
    }

    fn asset_breadcrumb(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let path = build_group_path(
            self.connection_state.groups(),
            self.start_workspace.selected_group_id(),
        );
        let last_index = path.len().saturating_sub(1);
        let mut crumbs = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .overflow_hidden();

        for (index, part) in path.into_iter().enumerate() {
            let is_last = index == last_index;
            let label = if part.id.is_none() {
                t!("assets.title").to_string()
            } else {
                part.name
            };
            if index > 0 {
                crumbs = crumbs.child(
                    div()
                        .flex_none()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .child("/"),
                );
            }
            if is_last {
                crumbs = crumbs.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.text))
                        .child(label),
                );
            } else {
                let target_group = part.id.clone();
                crumbs = crumbs.child(
                    div()
                        .id(SharedString::from(format!("asset-crumb-{index}")))
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .hover(|style| style.text_color(rgb(palette.text)).bg(rgb(palette.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.start_workspace
                                .set_selected_group_id(target_group.clone(), cx);
                            cx.notify();
                        }))
                        .child(label),
                );
            }
        }
        crumbs.into_any_element()
    }

    fn asset_table(
        &mut self,
        records: Arc<[AssetRecord]>,
        labels: AssetDisplayLabels,
        active_connections: Arc<HashSet<String>>,
        active_group_path: Arc<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.start_workspace.reveal_selected_asset();
        let palette = self.theme_palette();
        let widths = self.start_workspace.effective_column_widths();
        let min_table_width = self.start_workspace.effective_table_width();
        let horizontal_scroll = self.start_workspace.table_horizontal_scroll().clone();
        let scrolled_horizontally = horizontal_scroll.offset().x < px(-1.);
        let scroll = self.start_workspace.list_scroll().clone();
        // Zebra rows alternate the theme's own background (white in light themes,
        // the dark theme's base surface otherwise) with the derived stripe. The
        // pinned action column takes the same pair so the two stay continuous.
        let fills = asset_row_fills(palette);
        let row_backgrounds = [
            self.shell_surface_color(palette.bg),
            self.shell_surface_color(fills.stripe),
        ];

        let tracked_app = cx.weak_entity();
        let width_tracker = canvas(
            move |bounds, _window, cx| {
                let next_width = f32::from(bounds.size.width);
                let Some(app) = tracked_app.upgrade() else {
                    return;
                };
                if !next_width.is_finite() || next_width <= 0. {
                    return;
                }
                cx.defer(move |cx| {
                    app.update(cx, |this, cx| {
                        if this.start_workspace.set_table_viewport_width(next_width) {
                            cx.notify();
                        }
                    });
                });
            },
            |_bounds, _state, _window, _cx| {},
        )
        .absolute()
        .inset_0()
        .size_full();

        let mut header = div()
            .h(px(34.))
            .w_full()
            .min_w(px(min_table_width))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(palette.section_header))
            .child(self.asset_select_all_checkbox(
                self.start_workspace.all_assets_selected(&records),
                true,
                cx,
            ));
        for (column, label) in [
            (AssetColumn::Name, t!("assets.name")),
            (AssetColumn::Address, t!("assets.address")),
            (AssetColumn::Port, t!("assets.port")),
            (AssetColumn::ConnectionTime, t!("assets.connectionTime")),
            (AssetColumn::Cpu, t!("assets.cpu")),
            (AssetColumn::Memory, t!("assets.memory")),
            (AssetColumn::Storage, t!("assets.storage")),
            (AssetColumn::Accelerators, t!("assets.accelerators")),
        ] {
            header =
                header.child(self.asset_header_cell(column, widths[column.index()], label, cx));
        }
        header = header.child(
            div()
                .ml_auto()
                .w(px(ASSET_TABLE_ACTIONS_WIDTH))
                .h_full()
                .flex_none(),
        );

        let row_records = records.clone();
        let row_actions = AssetRowActionsDecoration::new(
            records,
            cx.weak_entity(),
            horizontal_scroll.clone(),
            row_backgrounds,
            palette.border,
            palette.primary,
        );
        let list = uniform_list(
            "asset-table-rows",
            row_records.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|index| {
                        row_records
                            .get(index)
                            .cloned()
                            .map(|record| (index, record))
                    })
                    .map(|(index, record)| {
                        this.asset_table_row(
                            index,
                            record,
                            &labels,
                            &widths,
                            min_table_width,
                            &active_connections,
                            &active_group_path,
                            cx,
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_decoration(row_actions)
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&scroll);

        let scrolling_table = div()
            .w_full()
            .min_w(px(min_table_width))
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list),
            );

        self.asset_context_menu(
            div()
                .id("asset-table")
                .debug_selector(|| "asset-table".to_string())
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(width_tracker)
                .child(
                    div()
                        .id("asset-table-horizontal-viewport")
                        .size_full()
                        .min_h_0()
                        .min_w_0()
                        .overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&horizontal_scroll)
                        .child(scrolling_table),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h(px(34.))
                        .w(px(ASSET_TABLE_ACTIONS_WIDTH))
                        .pl_2()
                        .pr(px(14.))
                        .flex()
                        .items_center()
                        .justify_end()
                        .border_b_1()
                        .when(scrolled_horizontally, |this| this.border_l_1())
                        .border_color(rgb(palette.border))
                        .bg(self.shell_surface_color(palette.section_header))
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("assets.actions")),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right(px(ASSET_SCROLLBAR_TRACK_WIDTH))
                        .bottom_0()
                        .child(NyaHorizontalScrollbar::new(
                            "asset-table-horizontal-scrollbar",
                            &horizontal_scroll,
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(34.))
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .child(NyaUniformListScrollbar::new(
                            "asset-table-vertical-scrollbar",
                            &scroll,
                        )),
                ),
            cx,
        )
    }

    fn asset_header_cell(
        &self,
        column: AssetColumn,
        width: f32,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let active_sort = self
            .start_workspace
            .sort()
            .filter(|sort| sort.key == column.sort_key());
        let active = active_sort.is_some();
        let right_aligned = is_numeric_column(column);
        let sort_selector = format!("asset-sort-{}", column.sort_key().as_str());
        let header_group = SharedString::from(format!("asset-header-group-{sort_selector}"));
        let indicator = active_sort.map(|sort| {
            if sort.direction == AssetSortDirection::Asc {
                "↑"
            } else {
                "↓"
            }
        });

        div()
            .id(SharedString::from(sort_selector.clone()))
            .debug_selector(move || sort_selector.clone())
            .group(header_group.clone())
            .relative()
            .w(px(width))
            .h_full()
            .flex_none()
            .px_3()
            .flex()
            .items_center()
            .when(right_aligned, |this| this.justify_end())
            .gap_1()
            .cursor_pointer()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .font_weight(FontWeight(if active { 600. } else { 500. }))
            .text_color(rgb(if active {
                palette.primary
            } else {
                palette.text_muted
            }))
            .hover(|style| {
                style.text_color(rgb(if active {
                    palette.primary
                } else {
                    palette.text
                }))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.start_workspace.cycle_sort(column.sort_key());
                this.persist_ui_layout();
                cx.notify();
            }))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label.into()),
            )
            .child(if let Some(arrow) = indicator {
                div()
                    .flex_none()
                    .text_color(rgb(palette.primary))
                    .child(arrow)
                    .into_any_element()
            } else {
                div()
                    .flex_none()
                    .opacity(0.0)
                    .group_hover(header_group, |style| style.opacity(0.6))
                    .text_color(rgb(palette.text_dimmed))
                    .child("↕")
                    .into_any_element()
            })
            .child(
                div()
                    .absolute()
                    .right(px(-3.))
                    .top(px(4.))
                    .bottom(px(4.))
                    .w(px(7.))
                    .cursor_col_resize()
                    .hover(|this| this.bg(rgb(palette.primary)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.start_workspace
                                .begin_column_resize(column, f32::from(event.position.x));
                        }),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn asset_table_row(
        &mut self,
        index: usize,
        record: AssetRecord,
        labels: &AssetDisplayLabels,
        widths: &[f32; AssetColumn::ALL.len()],
        min_table_width: f32,
        active_connections: &HashSet<String>,
        active_group_path: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let fills = asset_row_fills(palette);
        let connection = record.connection.clone();
        let asset = connection.asset.as_ref();
        let connected = active_connections.contains(&connection.id);
        let hovered = self.start_workspace.is_asset_hovered(&connection.id);
        let selected = self.start_workspace.is_asset_selected(&connection.id);
        let focused = self.start_workspace.focused_asset_id() == Some(connection.id.as_str());
        let icon_def = resolve_connection_icon(connection.icon.as_deref(), connection.kind_label());
        let custom_icon = connection
            .icon
            .as_ref()
            .and_then(|id| self.connection_state.custom_icons.images.get(id))
            .cloned();

        let address = format_asset_address(&connection, labels);
        let address_copyable = is_copyable_asset_address(&connection, &address, labels);
        let port = format_asset_port(&connection, labels);
        let last_used = format_last_used_ms(connection.last_used_at_ms);
        let last_used_exact = format_exact_timestamp_ms(connection.last_used_at_ms);
        let cpu = format_cpu_summary(asset, labels);
        let memory = format_bytes(asset.and_then(|value| value.memory_bytes), labels);
        let storage = format_disk_summary(asset.and_then(|value| value.disks.as_deref()), labels);
        let accel_display = format_accelerators(
            asset.and_then(|value| value.accelerators.as_deref()),
            labels,
            Some(2),
        );
        let accel_full = format_accelerators(
            asset.and_then(|value| value.accelerators.as_deref()),
            labels,
            None,
        );
        let relative_group = relative_group_path_label(&record.group_path, active_group_path);
        let tags_element = self.asset_tag_pills(&connection.tags, 2);

        let is_dim_value = |value: &str| value == labels.not_applicable || value == labels.none;

        let mut subtitle_row = div()
            .mt(px(3.))
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden();
        if !relative_group.is_empty() {
            subtitle_row = subtitle_row.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(relative_group),
            );
        }
        if let Some(tags) = tags_element {
            subtitle_row = subtitle_row.child(tags);
        }
        let has_subtitle = !relative_group_path_label(&record.group_path, active_group_path)
            .is_empty()
            || !connection.tags.is_empty();

        let address_cell = div()
            .w(px(widths[AssetColumn::Address.index()]))
            .flex_none()
            .px_3()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(if is_dim_value(&address) {
                        palette.text_dimmed
                    } else {
                        palette.text
                    }))
                    .child(address.clone()),
            )
            .when(address_copyable, |this| {
                this.child(self.asset_inline_copy_button(
                    format!("asset-copy-row-{}", connection.id),
                    address.clone(),
                    hovered,
                    cx,
                ))
            });

        let port_cell = div()
            .w(px(widths[AssetColumn::Port.index()]))
            .flex_none()
            .px_3()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_right()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(if is_dim_value(&port) {
                palette.text_dimmed
            } else {
                palette.text_muted
            }))
            .child(port);

        let time_never = connection.last_used_at_ms.filter(|v| *v > 0).is_none();
        let time_cell = div()
            .id(SharedString::from(format!(
                "asset-time-row-{}",
                connection.id
            )))
            .w(px(widths[AssetColumn::ConnectionTime.index()]))
            .flex_none()
            .px_3()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(if time_never {
                palette.text_dimmed
            } else {
                palette.text_muted
            }))
            .when_some(last_used_exact, |this, exact| {
                this.tooltip(move |window, cx| NyaTooltip::new(exact.clone()).build(window, cx))
            })
            .child(last_used);

        let metric_cell = |col: AssetColumn, value: String| {
            let dim = is_dim_value(&value);
            div()
                .w(px(widths[col.index()]))
                .flex_none()
                .px_3()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_right()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if dim {
                    palette.text_dimmed
                } else {
                    palette.text
                }))
                .child(value)
        };

        let accel_dim = is_dim_value(&accel_display);
        let accel_tooltip = (!accel_dim).then_some(accel_full);
        let accel_cell = div()
            .id(SharedString::from(format!(
                "asset-accel-row-{}",
                connection.id
            )))
            .w(px(widths[AssetColumn::Accelerators.index()]))
            .flex_none()
            .px_3()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(if accel_dim {
                palette.text_dimmed
            } else {
                palette.text
            }))
            .when_some(accel_tooltip, |this, tip| {
                this.tooltip(move |window, cx| NyaTooltip::new(tip.clone()).build(window, cx))
            })
            .child(accel_display);

        self.asset_item(&connection.id, "row", cx)
            .relative()
            .h(px(ASSET_TABLE_ROW_HEIGHT))
            .w_full()
            .min_w(px(min_table_width))
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(if selected {
                asset_selected_fill(palette)
            } else if hovered {
                fills.hover
            } else if index % 2 == 1 {
                fills.stripe
            } else {
                palette.bg
            }))
            .when(focused, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(2.))
                        .bg(rgb(palette.primary)),
                )
            })
            .child(self.asset_select_checkbox(&connection.id, "row", false, cx))
            .child(
                div()
                    .w(px(widths[AssetColumn::Name.index()]))
                    .flex_none()
                    .min_w_0()
                    .overflow_hidden()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "asset-icon-row-{}",
                                connection.id
                            )))
                            .relative()
                            .size(px(20.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(connected, |this| {
                                let tip = t!("assets.connected");
                                this.tooltip(move |window, cx| {
                                    NyaTooltip::new(tip.clone()).build(window, cx)
                                })
                            })
                            .child(if let Some(image) = custom_icon {
                                gpui::img(image).size(px(18.)).into_any_element()
                            } else {
                                connection_type_icon(palette, icon_def, false, 18.)
                                    .into_any_element()
                            })
                            .when(connected, |this| {
                                this.child(
                                    div()
                                        .absolute()
                                        .bottom(px(-1.))
                                        .right(px(-1.))
                                        .size(px(7.))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(palette.bg))
                                        .bg(rgb(palette.success)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                self.asset_name(
                                    &connection,
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .font_weight(FontWeight(500.))
                                        .text_color(rgb(palette.text)),
                                    cx,
                                ),
                            )
                            .when(has_subtitle, |this| this.child(subtitle_row)),
                    ),
            )
            .child(address_cell)
            .child(port_cell)
            .child(time_cell)
            .child(metric_cell(AssetColumn::Cpu, cpu))
            .child(metric_cell(AssetColumn::Memory, memory))
            .child(metric_cell(AssetColumn::Storage, storage))
            .child(accel_cell)
            .into_any_element()
    }

    fn asset_row_actions(&self, connection: SavedConnection, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let edit = connection.clone();
        let inspect_id = connection.id.clone();
        let inspected = self.start_workspace.inspected_asset_id() == Some(connection.id.as_str());
        let selector = format!("asset-card-actions-{}", connection.id);
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(ASSET_TABLE_ACTIONS_WIDTH))
            .flex_none()
            .pl(px(4.))
            .pr_2()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(3.))
            .child(asset_action_button(
                format!("asset-inspect-{}", connection.id),
                "icons/info.svg",
                t!("assets.details"),
                if inspected {
                    palette.primary
                } else {
                    palette.border
                },
                cx.listener(move |this, _, _, cx| {
                    if this.start_workspace.toggle_inspected_asset(&inspect_id) {
                        cx.notify();
                    }
                }),
            ))
            .child(asset_action_button(
                format!("asset-connect-{}", connection.id),
                "icons/conn/connect.svg",
                t!("savedConnections.connect"),
                palette.border,
                cx.listener(move |this, _, window, cx| {
                    this.start_saved_connections_by_ids(
                        std::slice::from_ref(&connection.id),
                        window,
                        cx,
                    );
                }),
            ))
            .child(asset_action_button(
                format!("asset-edit-{}", edit.id),
                "icons/edit.svg",
                t!("savedConnections.edit"),
                palette.border,
                cx.listener(move |this, _, window, cx| {
                    this.edit_saved_connection_by_id(&edit.id, window, cx);
                }),
            ))
            .into_any_element()
    }

    fn asset_cards(
        &mut self,
        records: Arc<[AssetRecord]>,
        labels: AssetDisplayLabels,
        active_connections: Arc<HashSet<String>>,
        active_group_path: Arc<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let columns = self.start_workspace.card_columns().max(1);
        let row_count = records.len().div_ceil(columns);
        let scroll = self.start_workspace.card_scroll().clone();
        let tracked_app = cx.weak_entity();
        let width_tracker = canvas(
            move |bounds, _window, cx| {
                let next_columns = responsive_asset_card_columns(f32::from(bounds.size.width));
                let Some(app) = tracked_app.upgrade() else {
                    return;
                };
                if app.read(cx).start_workspace.card_columns() == next_columns
                    && !app.read(cx).start_workspace.asset_reveal_pending()
                {
                    return;
                }
                cx.defer(move |cx| {
                    app.update(cx, |this, cx| {
                        let resized = this.start_workspace.set_card_columns(next_columns);
                        let revealed = this.start_workspace.reveal_selected_asset();
                        if resized || revealed {
                            cx.notify();
                        }
                    });
                });
            },
            |_bounds, _state, _window, _cx| {},
        )
        .absolute()
        .inset_0()
        .size_full();
        let row_records = records.clone();
        let list = uniform_list(
            "asset-card-rows",
            row_count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let start = row * columns;
                        let end = (start + columns).min(row_records.len());
                        this.asset_card_row(
                            &row_records[start..end],
                            &labels,
                            columns,
                            &active_connections,
                            &active_group_path,
                            cx,
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&scroll);
        self.asset_context_menu(
            div()
                .id("asset-cards")
                .debug_selector(|| "asset-cards".to_string())
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .p_3()
                .child(width_tracker)
                .child(list)
                .vertical_scrollbar(&scroll),
            cx,
        )
    }

    fn asset_card_row(
        &mut self,
        records: &[AssetRecord],
        labels: &AssetDisplayLabels,
        columns: usize,
        active_connections: &HashSet<String>,
        active_group_path: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div()
            .h(px(ASSET_CARD_ROW_HEIGHT))
            .w_full()
            .flex_none()
            .grid()
            .grid_cols(columns as u16)
            .gap_2()
            .pb_2();
        for record in records {
            row = row.child(self.asset_card(
                record.clone(),
                labels,
                active_connections,
                active_group_path,
                cx,
            ));
        }
        for _ in records.len()..columns {
            row = row.child(div().w_full().min_w_0());
        }
        row.into_any_element()
    }

    fn asset_card(
        &mut self,
        record: AssetRecord,
        labels: &AssetDisplayLabels,
        active_connections: &HashSet<String>,
        active_group_path: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let connection = record.connection.clone();
        let footer_selector = format!("asset-card-footer-{}", connection.id);
        let asset = connection.asset.as_ref();
        let connected = active_connections.contains(&connection.id);
        let hovered = self.start_workspace.is_asset_hovered(&connection.id);
        let selected = self.start_workspace.is_asset_selected(&connection.id);
        let focused = self.start_workspace.focused_asset_id() == Some(connection.id.as_str());
        let icon_def = resolve_connection_icon(connection.icon.as_deref(), connection.kind_label());
        let custom_icon = connection
            .icon
            .as_ref()
            .and_then(|id| self.connection_state.custom_icons.images.get(id))
            .cloned();

        let plain_address = format_asset_address(&connection, labels);
        let card_address = format_asset_card_address(&connection, labels);
        let copyable = is_copyable_asset_address(&connection, &plain_address, labels);
        let relative_group = relative_group_path_label(&record.group_path, active_group_path);
        let has_hardware = asset_has_hardware_summary(&connection, labels);
        let last_used = format_last_used_ms(connection.last_used_at_ms);
        let last_used_exact = format_exact_timestamp_ms(connection.last_used_at_ms);
        let time_never = connection.last_used_at_ms.filter(|v| *v > 0).is_none();
        let tags_element = self.asset_tag_pills(&connection.tags, 2);

        let is_dim = |value: &str| value == labels.not_applicable || value == labels.none;

        let card_body: AnyElement = if has_hardware {
            let cpu = format_cpu_summary(asset, labels);
            let memory = format_bytes(asset.and_then(|value| value.memory_bytes), labels);
            let storage =
                format_disk_summary(asset.and_then(|value| value.disks.as_deref()), labels);
            let accel_display = format_accelerators(
                asset.and_then(|value| value.accelerators.as_deref()),
                labels,
                Some(1),
            );
            let accel_full = format_accelerators(
                asset.and_then(|value| value.accelerators.as_deref()),
                labels,
                None,
            );
            let accel_tooltip = (!is_dim(&accel_display)).then_some(accel_full);

            let stat_pair =
                |label: SharedString, value: String, tooltip: Option<String>, id: String| {
                    let dim = is_dim(&value);
                    div()
                        .id(SharedString::from(id))
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .overflow_hidden()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .when_some(tooltip, |this, tip| {
                            this.tooltip(move |window, cx| {
                                NyaTooltip::new(tip.clone()).build(window, cx)
                            })
                        })
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgb(palette.text_dimmed))
                                .child(label),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(rgb(if dim {
                                    palette.text_dimmed
                                } else {
                                    palette.text
                                }))
                                .child(value),
                        )
                };

            div()
                .flex_1()
                .min_h_0()
                .px_3()
                .py_1()
                .grid()
                .grid_cols(2)
                .gap_x_3()
                .gap_y_1()
                .child(stat_pair(
                    t!("assets.cpu").into(),
                    cpu,
                    None,
                    format!("asset-card-cpu-{}", connection.id),
                ))
                .child(stat_pair(
                    t!("assets.memory").into(),
                    memory,
                    None,
                    format!("asset-card-mem-{}", connection.id),
                ))
                .child(stat_pair(
                    t!("assets.storage").into(),
                    storage,
                    None,
                    format!("asset-card-disk-{}", connection.id),
                ))
                .child(stat_pair(
                    t!("assets.accelerators").into(),
                    accel_display,
                    accel_tooltip,
                    format!("asset-card-accel-{}", connection.id),
                ))
                .into_any_element()
        } else {
            let hint = if matches!(connection.config, ConnectionType::LocalTerminal { .. }) {
                t!("assets.noHardwareLocal")
            } else {
                t!("assets.noHardwareHint")
            };
            div()
                .flex_1()
                .min_h_0()
                .px_3()
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(self.shell_surface_color(palette.bg))
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(connection.kind_label()),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .child(hint),
                )
                .into_any_element()
        };

        self.asset_item(&connection.id, "card", cx)
            .w_full()
            .min_w_0()
            .h(px(176.))
            .rounded_md()
            .border_1()
            .border_color(rgb(if focused || selected {
                palette.primary
            } else {
                palette.border
            }))
            .bg(self.shell_surface_color(if selected {
                asset_selected_fill(palette)
            } else if hovered {
                asset_row_fills(palette).hover
            } else {
                palette.surface
            }))
            .flex()
            .flex_col()
            .child(
                div().px_3().pt(px(10.)).pb_2().min_w_0().child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(div().pt(px(4.)).child(self.asset_select_checkbox(
                            &connection.id,
                            "card",
                            true,
                            cx,
                        )))
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "asset-icon-card-{}",
                                    connection.id
                                )))
                                .relative()
                                .size(px(30.))
                                .flex_none()
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(self.shell_surface_color(palette.hover))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(connected, |this| {
                                    let tip = t!("assets.connected");
                                    this.tooltip(move |window, cx| {
                                        NyaTooltip::new(tip.clone()).build(window, cx)
                                    })
                                })
                                .child(if let Some(image) = custom_icon {
                                    gpui::img(image).size(px(18.)).into_any_element()
                                } else {
                                    connection_type_icon(palette, icon_def, false, 18.)
                                        .into_any_element()
                                })
                                .when(connected, |this| {
                                    this.child(
                                        div()
                                            .absolute()
                                            .bottom(px(-2.))
                                            .right(px(-2.))
                                            .size(px(8.))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgb(palette.surface))
                                            .bg(rgb(palette.success)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .overflow_hidden()
                                .child(
                                    self.asset_name(
                                        &connection,
                                        div()
                                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                            .font_weight(FontWeight(600.))
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis(),
                                        cx,
                                    ),
                                )
                                .child(
                                    div()
                                        .mt(px(2.))
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                .text_color(rgb(palette.text_muted))
                                                .child(card_address),
                                        )
                                        .when(copyable, |this| {
                                            this.child(self.asset_inline_copy_button(
                                                format!("asset-copy-card-{}", connection.id),
                                                plain_address.clone(),
                                                hovered,
                                                cx,
                                            ))
                                        }),
                                )
                                .when(!relative_group.is_empty(), |this| {
                                    this.child(
                                        div()
                                            .mt(px(2.))
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                            .text_color(rgb(palette.text_dimmed))
                                            .child(relative_group),
                                    )
                                }),
                        ),
                ),
            )
            .child(card_body)
            .child(
                div()
                    .id(SharedString::from(footer_selector.clone()))
                    .debug_selector(move || footer_selector.clone())
                    .h(px(36.))
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .pl_3()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "asset-card-time-{}",
                                        connection.id
                                    )))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(if time_never {
                                        palette.text_dimmed
                                    } else {
                                        palette.text_muted
                                    }))
                                    .when_some(last_used_exact, |this, exact| {
                                        this.tooltip(move |window, cx| {
                                            NyaTooltip::new(exact.clone()).build(window, cx)
                                        })
                                    })
                                    .child(
                                        svg()
                                            .path("icons/clock.svg")
                                            .size(px(11.))
                                            .text_color(rgb(palette.text_dimmed)),
                                    )
                                    .child(last_used),
                            )
                            .when_some(tags_element, |this, tags| this.child(tags)),
                    )
                    .child(self.asset_row_actions(connection, cx)),
            )
            .into_any_element()
    }

    pub(in crate::features) fn update_asset_column_resize(
        &mut self,
        pointer_x: f32,
        cx: &mut Context<Self>,
    ) {
        if self.start_workspace.update_column_resize(pointer_x) {
            cx.notify();
        }
    }

    pub(in crate::features) fn finish_asset_column_resize(&mut self, cx: &mut Context<Self>) {
        if self.start_workspace.finish_column_resize() {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests;
