use nyaterm_ui::visual::radius;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Entity, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px,
    rgb, rgba,
};
use nyaterm_core::themes::management::ThemeApplyTarget;
use nyaterm_core::themes::{ThemeCatalog, ThemeColorField, ThemeConfig, builtins, parse_color};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaColorPicker, NyaColorPickerState, NyaDropdownMenu,
    NyaMenuAnchor, NyaMenuItem, NyaScrollable as _, NyaTabItem, NyaTabs, NyaTabsVariant,
    ThemePalette,
};

use crate::models::SettingsChrome;
use crate::theme_designer::preview::theme_preview;
use crate::theme_designer::state::{MIN_TEXT_CONTRAST, ThemeDesignerState, ThemeIntent};

use ThemeColorField as F;

/// Every entry of `COLOR_FIELDS` appears in exactly one UI group, one terminal
/// group, or one ANSI pair.
const UI_GROUPS: &[(&str, &[ThemeColorField])] = &[
    (
        "themeDesigner.groups.surfaces",
        &[
            F::Bg,
            F::BgPanel,
            F::BgSectionHeader,
            F::BgTerminal,
            F::BgHover,
            F::BgInput,
            F::Border,
        ],
    ),
    (
        "themeDesigner.groups.text",
        &[F::Text, F::TextMuted, F::TextDimmed, F::Link],
    ),
    (
        "themeDesigner.groups.accent",
        &[
            F::Primary,
            F::PrimaryHover,
            F::OnPrimary,
            F::Accent,
            F::FocusRing,
        ],
    ),
    (
        "themeDesigner.groups.status",
        &[F::Success, F::Warning, F::Danger, F::DangerHover],
    ),
    ("themeDesigner.groups.effects", &[F::Shadow, F::ScrollThumb]),
];

const TERMINAL_GROUPS: &[(&str, &[ThemeColorField])] = &[
    (
        "themeDesigner.groups.terminalBase",
        &[
            F::TerminalBackground,
            F::TerminalForeground,
            F::TerminalForegroundIntense,
            F::TerminalCursor,
        ],
    ),
    (
        "themeDesigner.groups.terminalHighlight",
        &[
            F::TerminalSelectionBackground,
            F::TerminalLineHighlight,
            F::TerminalFindMatchBackground,
            F::TerminalFindMatchBorder,
        ],
    ),
];

/// Normal and bright variants share a row so each hue reads as one pair.
const ANSI_PAIRS: &[(ThemeColorField, ThemeColorField)] = &[
    (F::TerminalBlack, F::TerminalBrightBlack),
    (F::TerminalRed, F::TerminalBrightRed),
    (F::TerminalGreen, F::TerminalBrightGreen),
    (F::TerminalYellow, F::TerminalBrightYellow),
    (F::TerminalBlue, F::TerminalBrightBlue),
    (F::TerminalMagenta, F::TerminalBrightMagenta),
    (F::TerminalCyan, F::TerminalBrightCyan),
    (F::TerminalWhite, F::TerminalBrightWhite),
];

const NARROW_WIDTH: f32 = 850.;
const COMPACT_LIST_WIDTH: f32 = 192.;
const LIST_WIDTH: f32 = 248.;
const FIELD_INPUT_WIDTH: f32 = 148.;

pub enum ThemeDesignerAction {
    Intent(ThemeIntent),
    CopyAndFocusName(String),
    Save(Option<ThemeApplyTarget>),
    Export,
    Discard,
    SetTerminalTab(bool),
    ResolvePending(Option<bool>),
    CancelDeleteConfirmation,
    ConfirmDelete,
    CancelCloseConfirmation,
    DiscardSettingsAndClose,
}

pub type ThemeDesignerHandler = Rc<dyn Fn(ThemeDesignerAction, &mut Window, &mut App)>;

pub struct ThemeDesignerProps<'a> {
    pub state: &'a ThemeDesignerState,
    pub chrome: SettingsChrome,
    pub pane_width: f32,
    pub effective_theme: &'a str,
    pub terminal_theme: Option<&'a str>,
    pub custom_themes: &'a ThemeCatalog,
    pub diagnostics: &'a [String],
    pub code_font_family: SharedString,
    pub color_picker: &'a dyn Fn(&str) -> Option<Entity<NyaColorPickerState>>,
    pub text_input: &'a dyn Fn(&str) -> AnyElement,
    pub on_action: ThemeDesignerHandler,
}

#[derive(Clone, Copy)]
struct ThemeUsage {
    ui: bool,
    terminal: bool,
    terminal_follows_ui: bool,
}

#[derive(Clone, Copy)]
struct ThemeRowState {
    selected: bool,
    dirty: bool,
    disabled: bool,
}

/// The Appearance page's entry point into the theme manager.
pub fn theme_designer_entry_button(
    restore_focus: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    NyaButton::new("theme-designer-toggle", t!("themeDesigner.manage"))
        .icon("icons/menu/palette.svg")
        .form_control()
        .when(restore_focus, |button| button.autofocus())
        .on_click(move |_, window, cx| on_toggle(window, cx))
        .into_any_element()
}

pub fn render_theme_designer(props: ThemeDesignerProps<'_>) -> AnyElement {
    let palette = props.chrome.palette;
    let list_width = if props.pane_width < NARROW_WIDTH {
        COMPACT_LIST_WIDTH
    } else {
        LIST_WIDTH
    };
    let editor_width = (props.pane_width - list_width - 32.).max(0.);

    let list = theme_list(&props, palette);
    let editor = theme_editor(&props, palette, editor_width);
    let body = div()
        .flex()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex_row()
        .child(
            div()
                .debug_selector(|| "theme-designer-list".to_string())
                .flex_none()
                .min_h_0()
                .bg(props.chrome.transparent_surface)
                .border_color(rgb(palette.border))
                .w(px(list_width))
                .h_full()
                .border_r_1()
                .child(list.size_full().overflow_y_scrollbar()),
        )
        .child(editor);

    let mut root = div()
        .relative()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .bg(props.chrome.surface)
        .text_color(rgb(palette.text))
        .child(theme_designer_header(&props, palette))
        .child(body);
    if let Some(overlay) = theme_designer_confirmation(props.state, palette, &props.on_action) {
        root = root.child(overlay);
    }
    root.into_any_element()
}

fn theme_usage(props: &ThemeDesignerProps<'_>, id: &str) -> ThemeUsage {
    let ui = props.effective_theme == id;
    let terminal_follows_ui = props
        .terminal_theme
        .is_none_or(|theme| theme.trim().is_empty());
    ThemeUsage {
        ui,
        terminal: if terminal_follows_ui {
            ui
        } else {
            props.terminal_theme == Some(id)
        },
        terminal_follows_ui,
    }
}

fn theme_designer_header(
    props: &ThemeDesignerProps<'_>,
    palette: ThemePalette,
) -> impl IntoElement {
    let state = props.state;
    let blocked = state.blocked();
    let source = state
        .draft
        .as_ref()
        .map(|theme| theme.id.clone())
        .unwrap_or_default();
    let on_back = props.on_action.clone();
    let on_import = props.on_action.clone();
    let on_create = props.on_action.clone();
    div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(palette.border))
        .bg(props.chrome.transparent_section_header)
        .child(
            NyaButton::new("theme-manager-back", t!("themeDesigner.returnAppearance"))
                .icon("icons/menu/chevron-left.svg")
                .variant(NyaButtonVariant::Ghost)
                .autofocus()
                .disabled(blocked)
                .on_click(move |_, window, cx| {
                    on_back(ThemeDesignerAction::Intent(ThemeIntent::Toggle), window, cx)
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                .font_weight(FontWeight(600.))
                .child(t!("themeDesigner.manage")),
        )
        .child(
            NyaButton::new("theme-manager-import", t!("themeDesigner.import"))
                .variant(NyaButtonVariant::Ghost)
                .disabled(blocked)
                .on_click(move |_, window, cx| {
                    on_import(ThemeDesignerAction::Intent(ThemeIntent::Import), window, cx)
                }),
        )
        .child(
            NyaButton::new("theme-manager-create", t!("themeDesigner.create"))
                .icon("icons/conn/add.svg")
                .variant(NyaButtonVariant::Primary)
                .tooltip(t!("themeDesigner.createTooltip"))
                .disabled(blocked || source.is_empty() || state.unsaved_new())
                .on_click(move |_, window, cx| {
                    on_create(
                        ThemeDesignerAction::CopyAndFocusName(source.clone()),
                        window,
                        cx,
                    )
                }),
        )
}

fn theme_list(props: &ThemeDesignerProps<'_>, palette: ThemePalette) -> gpui::Div {
    let state = props.state;
    let blocked = state.blocked();
    let current = state
        .draft
        .as_ref()
        .map(|theme| theme.id.clone())
        .unwrap_or_default();
    let mine = props.custom_themes.available();
    let mut list = div().flex().flex_col().gap_0p5().p_2().w_full().min_w_0();

    list = list.child(list_heading(palette, t!("themeDesigner.mine")));
    if let Some(draft) = state.draft.as_ref().filter(|_| state.unsaved_new()) {
        list = list.child(theme_list_row(
            props,
            draft,
            palette,
            ThemeRowState {
                selected: true,
                dirty: true,
                disabled: blocked,
            },
        ));
    }
    if mine.is_empty() && !state.unsaved_new() {
        list = list.child(
            div()
                .px_2()
                .py_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(t!("themeDesigner.mineEmpty")),
        );
    }
    for theme in &mine {
        let selected = current == theme.id;
        list = list.child(theme_list_row(
            props,
            theme,
            palette,
            ThemeRowState {
                selected,
                dirty: selected && state.dirty(),
                disabled: blocked,
            },
        ));
    }

    list = list
        .child(div().h(px(8.)))
        .child(list_heading(palette, t!("themeDesigner.builtins")));
    for theme in builtins() {
        list = list.child(theme_list_row(
            props,
            theme,
            palette,
            ThemeRowState {
                selected: current == theme.id,
                dirty: false,
                disabled: blocked,
            },
        ));
    }
    for diagnostic in props.diagnostics {
        list = list.child(
            div()
                .px_2()
                .pt_2()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.warning))
                .child(diagnostic.clone()),
        );
    }
    list
}

fn theme_list_row(
    props: &ThemeDesignerProps<'_>,
    theme: &ThemeConfig,
    palette: ThemePalette,
    row: ThemeRowState,
) -> AnyElement {
    let usage = theme_usage(props, &theme.id);
    let id = theme.id.clone();
    let on_action = props.on_action.clone();
    let mut badges = div().flex().flex_wrap().gap_1().w_full().min_w_0();
    let content = div()
        .flex()
        .items_center()
        .gap_2()
        .w_full()
        .min_w_0()
        .child(swatch(palette, &theme.swatch, 14.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_left()
                .child(theme.name.clone()),
        );
    if row.dirty {
        badges = badges.child(tag(
            palette,
            t!("themeDesigner.unsavedTag"),
            palette.warning,
        ));
    }
    if usage.ui {
        badges = badges.child(tag(
            palette,
            t!("themeDesigner.currentUi"),
            palette.text_muted,
        ));
    }
    if usage.terminal {
        badges = badges.child(tag(
            palette,
            t!("themeDesigner.currentTerminal"),
            palette.text_muted,
        ));
    }
    NyaButton::new(format!("theme-browse-{id}"), "")
        .content(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .min_w_0()
                .child(content)
                .when(row.dirty || usage.ui || usage.terminal, |this| {
                    this.child(badges)
                }),
        )
        .tooltip(theme.name.clone())
        .height(px(if row.dirty && usage.ui && usage.terminal {
            72.
        } else if row.dirty || usage.ui || usage.terminal {
            56.
        } else {
            32.
        }))
        .variant(NyaButtonVariant::Ghost)
        .full_width()
        .selected(row.selected)
        .disabled(row.disabled)
        .on_click(move |_, window, cx| {
            on_action(
                ThemeDesignerAction::Intent(ThemeIntent::Select(id.clone())),
                window,
                cx,
            )
        })
        .into_any_element()
}

fn theme_editor(
    props: &ThemeDesignerProps<'_>,
    palette: ThemePalette,
    editor_width: f32,
) -> AnyElement {
    let narrow = editor_width < 600.;
    let mut column = div()
        .debug_selector(|| "theme-designer-editor".to_string())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0();
    let Some(theme) = props.state.draft.as_ref() else {
        return column.into_any_element();
    };
    column = column.child(theme_toolbar(props, theme, palette));

    let preview = theme_preview_block(theme, props.state, palette, props.code_font_family.clone());
    let mut scroll = div().flex().flex_col().gap_5().p_4().w_full().min_w_0();
    if narrow {
        scroll = scroll.child(preview);
    } else {
        column = column.child(
            div()
                .flex_none()
                .px_4()
                .pt_4()
                .pb_3()
                .border_b_1()
                .border_color(rgb(palette.border))
                .child(preview),
        );
    }
    if props.state.editable() {
        scroll = scroll.child(theme_fields(props, palette, editor_width));
    } else {
        scroll = scroll.child(builtin_notice(
            theme,
            props.state,
            palette,
            &props.on_action,
        ));
    }
    column = column.child(
        div()
            .flex_1()
            .min_h_0()
            .child(scroll.size_full().overflow_y_scrollbar()),
    );
    if let Some(footer) = theme_footer(props, theme, palette) {
        column = column.child(footer);
    }
    column.into_any_element()
}

fn theme_toolbar(
    props: &ThemeDesignerProps<'_>,
    theme: &ThemeConfig,
    palette: ThemePalette,
) -> impl IntoElement {
    let state = props.state;
    let blocked = state.blocked();
    let editable = state.editable();
    let usage = theme_usage(props, &theme.id);

    let mut title = div()
        .flex()
        .items_center()
        .gap_2()
        .flex_1()
        .min_w_0()
        .child(swatch(palette, &theme.swatch, 18.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_SUBTITLE_REMS)
                .font_weight(FontWeight(600.))
                .child(theme.name.clone()),
        )
        .child(tag(
            palette,
            if editable {
                t!("themeDesigner.customTag")
            } else {
                t!("themeDesigner.builtinTag")
            },
            palette.text_muted,
        ));
    if usage.ui || usage.terminal {
        title = title.child(tag(palette, t!("themeDesigner.inUse"), palette.success));
    }

    let dirty = state.dirty();
    let can_apply = !blocked && state.errors.is_empty();
    let on_apply = props.on_action.clone();
    let apply = NyaDropdownMenu::new("theme-apply")
        .label(if dirty {
            t!("themeDesigner.saveAndApply")
        } else {
            t!("themeDesigner.applyTo")
        })
        .icon("icons/menu/palette.svg")
        .anchor(NyaMenuAnchor::TopRight)
        .min_width(px(240.))
        .disabled(!can_apply)
        .items_dynamic(move |_, _| {
            let on_apply = on_apply.clone();
            [
                (
                    ThemeApplyTarget::BothFollowUi,
                    "themeDesigner.applyBoth",
                    usage.ui && usage.terminal_follows_ui,
                ),
                (ThemeApplyTarget::Ui, "themeDesigner.applyUi", usage.ui),
                (
                    ThemeApplyTarget::Terminal,
                    "themeDesigner.applyTerminal",
                    usage.terminal && !usage.terminal_follows_ui,
                ),
            ]
            .into_iter()
            .map(|(target, label, checked)| {
                let on_apply = on_apply.clone();
                NyaMenuItem::action(t!(label))
                    .checked(checked)
                    .on_click(move |_, window, cx| {
                        on_apply(ThemeDesignerAction::Save(Some(target)), window, cx)
                    })
            })
            .collect()
        });

    let builtin = !editable;
    let deletable = editable && props.custom_themes.contains_id(&theme.id);
    let exportable = state.errors.is_empty();
    let copyable = !state.unsaved_new();
    let copy_id = theme.id.clone();
    let on_more = props.on_action.clone();
    let more = NyaDropdownMenu::new("theme-operations")
        .icon("icons/conn/more.svg")
        .tooltip(t!("themeDesigner.operations"))
        .anchor(NyaMenuAnchor::TopRight)
        .disabled(blocked)
        .items_dynamic(move |_, _| {
            let copy_id = copy_id.clone();
            let on_copy = on_more.clone();
            let on_export = on_more.clone();
            let on_reload = on_more.clone();
            let on_delete = on_more.clone();
            vec![
                NyaMenuItem::action(t!("themeDesigner.createCopy"))
                    .disabled(!copyable)
                    .on_click(move |_, window, cx| {
                        on_copy(
                            ThemeDesignerAction::Intent(ThemeIntent::Copy(copy_id.clone())),
                            window,
                            cx,
                        )
                    }),
                NyaMenuItem::action(t!("themeDesigner.export"))
                    .icon("icons/menu/export.svg")
                    .disabled(!exportable)
                    .on_click(move |_, window, cx| {
                        on_export(ThemeDesignerAction::Export, window, cx)
                    }),
                NyaMenuItem::separator(),
                NyaMenuItem::action(t!("themeDesigner.reload"))
                    .icon("icons/fe/refresh.svg")
                    .on_click(move |_, window, cx| {
                        on_reload(ThemeDesignerAction::Intent(ThemeIntent::Reload), window, cx)
                    }),
                NyaMenuItem::separator(),
                NyaMenuItem::action(t!("themeDesigner.delete"))
                    .icon("icons/fe/delete.svg")
                    .danger()
                    .disabled(builtin || !deletable)
                    .on_click(move |_, window, cx| {
                        on_delete(ThemeDesignerAction::Intent(ThemeIntent::Delete), window, cx)
                    }),
            ]
        });

    div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_4()
        .py_2()
        .min_h(px(48.))
        .border_b_1()
        .border_color(rgb(palette.border))
        .child(title)
        .child(apply)
        .child(more)
}

fn theme_preview_block(
    theme: &ThemeConfig,
    state: &ThemeDesignerState,
    palette: ThemePalette,
    code_font_family: SharedString,
) -> AnyElement {
    let mut block = div().flex().flex_col().gap_2().w_full().min_w_0();
    if let Some(preview) = state.preview {
        block = block.child(theme_preview(preview, &theme.name, code_font_family));
    }
    let mut warnings: Vec<String> = Vec::new();
    if !state.errors.is_empty() {
        warnings.push(t!("themeDesigner.previewUnchanged").to_string());
    }
    if let Some(ratio) = state.ui_contrast {
        warnings.push(contrast_warning("themeDesigner.contrastUi", ratio));
    }
    if let Some(ratio) = state.terminal_contrast {
        warnings.push(contrast_warning("themeDesigner.contrastTerminal", ratio));
    }
    for warning in warnings {
        block = block.child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.warning))
                .child(warning),
        );
    }
    block.into_any_element()
}

fn builtin_notice(
    theme: &ThemeConfig,
    state: &ThemeDesignerState,
    palette: ThemePalette,
    on_action: &ThemeDesignerHandler,
) -> AnyElement {
    let id = theme.id.clone();
    let on_action = on_action.clone();
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_3()
        .p_4()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(FontWeight(600.))
                .child(t!("themeDesigner.readOnlyTitle")),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("themeDesigner.readOnly")),
        )
        .child(
            NyaButton::new("theme-edit", t!("themeDesigner.createCopy"))
                .icon("icons/conn/add.svg")
                .variant(NyaButtonVariant::Primary)
                .disabled(state.blocked())
                .on_click(move |_, window, cx| {
                    on_action(
                        ThemeDesignerAction::CopyAndFocusName(id.clone()),
                        window,
                        cx,
                    )
                }),
        )
        .into_any_element()
}

fn theme_fields(
    props: &ThemeDesignerProps<'_>,
    palette: ThemePalette,
    editor_width: f32,
) -> impl IntoElement {
    let state = props.state;
    let columns = if editor_width >= 600. { 2 } else { 1 };

    let basics = div()
        .flex()
        .flex_wrap()
        .gap_3()
        .w_full()
        .child(div().flex_1().min_w(px(200.)).child(theme_text_field(
            props,
            "name",
            t!("themeDesigner.name"),
            palette,
        )))
        .child(div().w(px(180.)).flex_none().child(theme_text_field(
            props,
            "label",
            t!("themeDesigner.label"),
            palette,
        )))
        .child(div().w(px(200.)).flex_none().child(theme_text_field(
            props,
            "swatch",
            t!("themeDesigner.swatch"),
            palette,
        )));

    let terminal = state.terminal_tab;
    let on_tab = props.on_action.clone();
    let tabs = div().w(px(320.)).max_w_full().child(
        NyaTabs::new("theme-color-tabs")
            .variant(NyaTabsVariant::Segmented)
            .items([
                NyaTabItem::new(t!("themeDesigner.uiColors")),
                NyaTabItem::new(t!("themeDesigner.terminalColors")),
            ])
            .selected_index(usize::from(terminal))
            .on_select(move |index: &usize, window, cx| {
                on_tab(ThemeDesignerAction::SetTerminalTab(*index == 1), window, cx)
            }),
    );

    let mut colors = div().flex().flex_col().gap_5().w_full();
    let groups = if terminal { TERMINAL_GROUPS } else { UI_GROUPS };
    for (title, fields) in groups {
        let cells: Vec<AnyElement> = fields
            .iter()
            .map(|field| theme_color_row(props, *field, palette))
            .collect();
        colors = colors.child(field_group(palette, t!(*title), cells, columns));
    }
    if terminal {
        let cells: Vec<AnyElement> = ANSI_PAIRS
            .iter()
            .flat_map(|(normal, bright)| [*normal, *bright])
            .map(|field| theme_color_row(props, field, palette))
            .collect();
        colors = colors.child(field_group(
            palette,
            t!("themeDesigner.groups.ansi"),
            cells,
            columns,
        ));
    }

    div()
        .flex()
        .flex_col()
        .gap_5()
        .w_full()
        .min_w_0()
        .child(field_group(
            palette,
            t!("themeDesigner.groups.basics"),
            vec![basics.into_any_element()],
            1,
        ))
        .child(tabs)
        .child(colors)
}

fn theme_text_field(
    props: &ThemeDesignerProps<'_>,
    field: &str,
    label: impl Into<SharedString>,
    palette: ThemePalette,
) -> AnyElement {
    let invalid = props.state.errors.iter().any(|error| error == field);
    let mut row = div().flex().items_center().gap_2().w_full();
    if let Some(picker) = (props.color_picker)(field) {
        row = row.child(NyaColorPicker::new(&picker));
    }
    row = row.child(
        div()
            .flex_1()
            .min_w_0()
            .h(px(props.chrome.metrics.form_control_height()))
            .child((props.text_input)(field)),
    );
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w_0()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if invalid {
                    palette.danger
                } else {
                    palette.text_muted
                }))
                .child(label.into()),
        )
        .child(row)
        .when(invalid, |this| this.child(invalid_hint(palette)))
        .into_any_element()
}

fn theme_color_row(
    props: &ThemeDesignerProps<'_>,
    field: ThemeColorField,
    palette: ThemePalette,
) -> AnyElement {
    let path = field.path();
    let label = t!(format!("themeDesigner.colors.{path}")).to_string();
    let invalid = props.state.errors.iter().any(|error| error == path);
    let mut row = div().flex().items_center().gap_2().w_full().min_w_0();
    if let Some(picker) = (props.color_picker)(path) {
        row = row.child(NyaColorPicker::new(&picker).accessibility_label(label.clone()));
    }
    row = row
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if invalid {
                    palette.danger
                } else {
                    palette.text
                }))
                .child(label),
        )
        .child(
            div()
                .w(px(FIELD_INPUT_WIDTH))
                .flex_none()
                .h(px(props.chrome.metrics.form_control_height()))
                .child((props.text_input)(path)),
        );
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w_0()
        .child(row)
        .when(invalid, |this| this.child(invalid_hint(palette)))
        .into_any_element()
}

fn theme_footer(
    props: &ThemeDesignerProps<'_>,
    theme: &ThemeConfig,
    palette: ThemePalette,
) -> Option<AnyElement> {
    let state = props.state;
    let editable = state.editable();
    if !editable && state.message.is_empty() {
        return None;
    }
    let dirty = state.dirty();
    let usage = theme_usage(props, &theme.id);
    let (status, status_color) = if !state.message.is_empty() {
        (state.message.clone(), palette.text_muted)
    } else if !state.errors.is_empty() {
        (t!("themeDesigner.fixInvalid").to_string(), palette.danger)
    } else if dirty {
        (t!("themeDesigner.dirty").to_string(), palette.warning)
    } else if usage.ui || usage.terminal {
        (t!("themeDesigner.liveHint").to_string(), palette.text_muted)
    } else {
        (String::new(), palette.text_muted)
    };
    let mut footer = div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_4()
        .py_2()
        .min_h(px(48.))
        .border_t_1()
        .border_color(rgb(palette.border))
        .bg(props.chrome.transparent_section_header)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(status_color))
                .child(status),
        );
    if editable {
        let blocked = state.blocked();
        let on_discard = props.on_action.clone();
        let on_save = props.on_action.clone();
        footer = footer
            .child(
                NyaButton::new("theme-discard", t!("themeDesigner.discardChanges"))
                    .variant(NyaButtonVariant::Ghost)
                    .disabled(blocked || !dirty)
                    .on_click(move |_, window, cx| {
                        on_discard(ThemeDesignerAction::Discard, window, cx)
                    }),
            )
            .child(
                NyaButton::new("theme-save", t!("themeDesigner.save"))
                    .variant(NyaButtonVariant::Primary)
                    .loading(state.submitting)
                    .disabled(blocked || !dirty || !state.errors.is_empty())
                    .on_click(move |_, window, cx| {
                        on_save(ThemeDesignerAction::Save(None), window, cx)
                    }),
            );
    }
    Some(footer.into_any_element())
}

fn theme_designer_confirmation(
    state: &ThemeDesignerState,
    palette: ThemePalette,
    on_action: &ThemeDesignerHandler,
) -> Option<AnyElement> {
    let name = state
        .draft
        .as_ref()
        .map(|theme| theme.name.clone())
        .unwrap_or_default();
    let (title, body, buttons): (SharedString, SharedString, Vec<AnyElement>) = if state
        .pending
        .is_some()
    {
        let mut body = t!("themeDesigner.unsaved", name = name).to_string();
        if !state.errors.is_empty() {
            body = format!("{body}\n{}", t!("themeDesigner.fixInvalid"));
        }
        let button = |id: &'static str, label: SharedString, choice: Option<bool>| {
            let on_action = on_action.clone();
            NyaButton::new(id, label)
                .disabled(state.submitting || (choice == Some(true) && !state.errors.is_empty()))
                .on_click(move |_, window, cx| {
                    on_action(ThemeDesignerAction::ResolvePending(choice), window, cx)
                })
        };
        (
            t!("themeDesigner.unsavedTitle").into(),
            body.into(),
            vec![
                button("theme-pending-back", t!("themeDesigner.back").into(), None)
                    .variant(NyaButtonVariant::Ghost)
                    .autofocus()
                    .into_any_element(),
                button(
                    "theme-pending-discard",
                    t!("themeDesigner.discard").into(),
                    Some(false),
                )
                .variant(NyaButtonVariant::Danger)
                .into_any_element(),
                button(
                    "theme-pending-save",
                    t!("themeDesigner.save").into(),
                    Some(true),
                )
                .variant(NyaButtonVariant::Primary)
                .into_any_element(),
            ],
        )
    } else if state.delete_confirmation {
        let on_cancel = on_action.clone();
        let on_confirm = on_action.clone();
        (
            t!("themeDesigner.delete").into(),
            t!("themeDesigner.deleteConfirmation", name = name).into(),
            vec![
                NyaButton::new("theme-delete-cancel", t!("common.cancel"))
                    .variant(NyaButtonVariant::Ghost)
                    .autofocus()
                    .disabled(state.submitting)
                    .on_click(move |_, window, cx| {
                        on_cancel(ThemeDesignerAction::CancelDeleteConfirmation, window, cx)
                    })
                    .into_any_element(),
                NyaButton::new("theme-delete-confirm", t!("themeDesigner.delete"))
                    .variant(NyaButtonVariant::Danger)
                    .loading(state.submitting)
                    .disabled(state.submitting)
                    .on_click(move |_, window, cx| {
                        on_confirm(ThemeDesignerAction::ConfirmDelete, window, cx)
                    })
                    .into_any_element(),
            ],
        )
    } else if state.close_confirmation {
        let on_cancel = on_action.clone();
        let on_discard = on_action.clone();
        (
            t!("settings.discardChanges").into(),
            t!("settings.discardChangesDesc").into(),
            vec![
                NyaButton::new("theme-close-keep-settings", t!("themeDesigner.back"))
                    .variant(NyaButtonVariant::Ghost)
                    .autofocus()
                    .on_click(move |_, window, cx| {
                        on_cancel(ThemeDesignerAction::CancelCloseConfirmation, window, cx)
                    })
                    .into_any_element(),
                NyaButton::new(
                    "theme-close-discard-settings",
                    t!("settings.discardChanges"),
                )
                .variant(NyaButtonVariant::Danger)
                .on_click(move |_, window, cx| {
                    on_discard(ThemeDesignerAction::DiscardSettingsAndClose, window, cx)
                })
                .into_any_element(),
            ],
        )
    } else {
        return None;
    };
    Some(
        div()
            .id("theme-designer-confirmation")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(rgba(0x0000_0066))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w(px(420.))
                    .max_w_full()
                    .p_5()
                    .rounded(radius::CARD)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface_elevated))
                    .shadow_lg()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                            .font_weight(FontWeight(600.))
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(body),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap_2()
                            .pt_2()
                            .children(buttons),
                    ),
            )
            .into_any_element(),
    )
}

fn contrast_warning(key: &str, ratio: f32) -> String {
    t!(
        key,
        ratio = format!("{ratio:.1}"),
        minimum = format!("{MIN_TEXT_CONTRAST:.1}")
    )
    .to_string()
}

fn list_heading(palette: ThemePalette, label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .px_2()
        .pt_1()
        .pb_1()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .font_weight(FontWeight(600.))
        .text_color(rgb(palette.text_dimmed))
        .child(label.into())
}

fn swatch(palette: ThemePalette, value: &str, size: f32) -> impl IntoElement {
    let color = parse_color(value)
        .map(|color| rgba(u32::from_be_bytes(color)))
        .unwrap_or(rgb(palette.primary));
    div()
        .size(px(size))
        .flex_none()
        .rounded(radius::SMALL)
        .border_1()
        .border_color(rgba((palette.border << 8) | 0xcc))
        .bg(color)
}

fn tag(palette: ThemePalette, label: impl Into<SharedString>, color: u32) -> impl IntoElement {
    div()
        .flex_none()
        .px_1p5()
        .rounded(radius::SMALL)
        .border_1()
        .border_color(rgba((palette.border << 8) | 0xcc))
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(color))
        .child(label.into())
}

fn invalid_hint(palette: ThemePalette) -> impl IntoElement {
    div()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.danger))
        .child(t!("themeDesigner.invalidColor"))
}

fn field_group(
    palette: ThemePalette,
    title: impl Into<SharedString>,
    cells: Vec<AnyElement>,
    columns: usize,
) -> impl IntoElement {
    let mut rows = div().flex().flex_col().gap_2().w_full();
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        let mut row = div().flex().gap_4().w_full();
        for _ in 0..columns {
            row = row.child(div().flex_1().min_w_0().children(cells.next()));
        }
        rows = rows.child(row);
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text_muted))
                .child(title.into()),
        )
        .child(rows)
}
