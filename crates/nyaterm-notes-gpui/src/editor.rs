use gpui::{App, Entity, IntoElement, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_ui::icons::mono_icon;
use nyaterm_ui::markdown::{NyaMarkdown, NyaMarkdownImagePolicy};
use nyaterm_ui::sizing::UiMetrics;
use nyaterm_ui::text::{NyaTextState, NyaTextStyle};
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDocumentEditor, NyaDocumentEditorState, NyaDropdownMenu,
    NyaIconButton, NyaMenuItem, NyaScrollable as _, NyaTooltip, ThemePalette,
};
use rust_i18n::t;
use std::rc::Rc;

pub use crate::formatting::{
    FormatState, FormattingState, MarkdownCommand, MarkdownEditError, markdown_edit,
};
pub use nyaterm_core::models::notes::editor_preferences::NoteViewMode;

#[derive(Clone, Copy)]
pub enum EditorAction {
    Undo,
    Redo,
    Format(MarkdownCommand),
    Link,
    Mode(NoteViewMode),
    ToggleOutline,
    ToggleSyncScroll,
    ResetSplit,
    Reload,
    SaveCopy,
    Save(bool),
    CancelClose,
    DiscardAndClose,
}
pub type EditorActionHandler = Rc<dyn Fn(EditorAction, &mut Window, &mut App)>;
fn on_action(
    handler: &EditorActionHandler,
    action: EditorAction,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
    let handler = handler.clone();
    move |_, window, cx| handler(action, window, cx)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveStatus {
    Saved,
    Saving,
    Unsaved,
    Failed,
    Conflict,
    Deleted,
    ExternalUpdate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolbarLayout {
    Wide,
    #[default]
    Compact,
    Narrow,
}
impl ToolbarLayout {
    pub fn for_width(width: f32) -> Self {
        if width >= 1250. {
            Self::Wide
        } else if width >= 840. {
            Self::Compact
        } else {
            Self::Narrow
        }
    }
}

#[derive(Clone)]
pub struct NoteToolbarView {
    pub mode: NoteViewMode,
    pub layout: ToolbarLayout,
    pub can_undo: bool,
    pub can_redo: bool,
    pub formatting: FormattingState,
    pub outline_visible: bool,
    pub sync_scroll: bool,
}

fn command_metadata(command: MarkdownCommand) -> (&'static str, &'static str, &'static str) {
    match command {
        MarkdownCommand::Paragraph => (
            "paragraph",
            "notes.formatParagraph",
            "icons/notes/paragraph.svg",
        ),
        MarkdownCommand::Heading(_) => {
            ("heading", "notes.formatHeading", "icons/notes/heading.svg")
        }
        MarkdownCommand::Bold => ("bold", "notes.formatBold", "icons/notes/bold.svg"),
        MarkdownCommand::Italic => ("italic", "notes.formatItalic", "icons/notes/italic.svg"),
        MarkdownCommand::Underline => (
            "underline",
            "notes.formatUnderline",
            "icons/notes/underline.svg",
        ),
        MarkdownCommand::Strikethrough => (
            "strike",
            "notes.formatStrikethrough",
            "icons/notes/strikethrough.svg",
        ),
        MarkdownCommand::InlineCode => (
            "inline-code",
            "notes.formatInlineCode",
            "icons/file/code.svg",
        ),
        MarkdownCommand::Quote => ("quote", "notes.formatQuote", "icons/quote.svg"),
        MarkdownCommand::Bullet => ("bullet", "notes.formatBullet", "icons/notes/bullet.svg"),
        MarkdownCommand::Numbered => (
            "numbered",
            "notes.formatNumbered",
            "icons/notes/numbered.svg",
        ),
        MarkdownCommand::Task => ("task", "notes.formatTask", "icons/notes/task.svg"),
        MarkdownCommand::Table => ("table", "notes.formatTable", "icons/file/table.svg"),
        MarkdownCommand::Rule => ("rule", "notes.formatRule", "icons/notes/rule.svg"),
        MarkdownCommand::CodeBlock(_) => (
            "code-block",
            "notes.codeBlockLanguage",
            "icons/notes/code-block.svg",
        ),
    }
}

fn format_item(
    command: MarkdownCommand,
    view: &NoteToolbarView,
    handler: &EditorActionHandler,
) -> NyaMenuItem {
    let (_, label, icon) = command_metadata(command);
    let state = view.formatting.state(command);
    let handler = handler.clone();
    NyaMenuItem::action(if state == FormatState::Mixed {
        format!("{} · {}", t!(label), t!("notes.formatMixed"))
    } else {
        t!(label).to_string()
    })
    .icon(icon)
    .checked(state == FormatState::On)
    .disabled(state == FormatState::Unavailable)
    .on_click(move |_, w, cx| handler(EditorAction::Format(command), w, cx))
}

fn format_tooltip(label: &str, state: FormatState) -> String {
    match state {
        FormatState::Unavailable => format!("{}\n{}", t!(label), t!("notes.formatUnavailable")),
        FormatState::Mixed => format!("{} · {}", t!(label), t!("notes.formatMixed")),
        _ => t!(label).to_string(),
    }
}

fn heading_items(view: &NoteToolbarView, handler: &EditorActionHandler) -> Vec<NyaMenuItem> {
    let mut items = vec![format_item(MarkdownCommand::Paragraph, view, handler)];
    for level in 1..=6 {
        let command = MarkdownCommand::Heading(level);
        let state = view.formatting.state(command);
        let handler = handler.clone();
        items.push(
            NyaMenuItem::action(t!("notes.headingLevel", level = level))
                .checked(state == FormatState::On)
                .disabled(state == FormatState::Unavailable)
                .on_click(move |_, w, cx| handler(EditorAction::Format(command), w, cx)),
        );
    }
    items
}

fn language_items(view: &NoteToolbarView, handler: &EditorActionHandler) -> Vec<NyaMenuItem> {
    [
        ("Plain text", "text"),
        ("Shell (sh)", "shell"),
        ("Bash", "bash"),
        ("Zsh", "zsh"),
        ("Fish", "fish"),
        ("PowerShell", "powershell"),
        ("PowerShell Core (pwsh)", "pwsh"),
        ("Python", "python"),
        ("Rust", "rust"),
        ("JavaScript", "javascript"),
        ("TypeScript", "typescript"),
        ("JSON", "json"),
        ("YAML", "yaml"),
    ]
    .into_iter()
    .map(|(label, language)| {
        let command = MarkdownCommand::CodeBlock(language);
        let state = view.formatting.state(command);
        let handler = handler.clone();
        NyaMenuItem::action(if language == "text" {
            t!("notes.plainText").to_string()
        } else {
            label.to_string()
        })
        .disabled(state == FormatState::Unavailable)
        .on_click(move |_, w, cx| handler(EditorAction::Format(command), w, cx))
    })
    .collect()
}

fn layout_items(view: &NoteToolbarView, handler: &EditorActionHandler) -> Vec<NyaMenuItem> {
    [
        (
            "notes.outline",
            EditorAction::ToggleOutline,
            view.outline_visible,
            false,
        ),
        (
            "notes.syncScroll",
            EditorAction::ToggleSyncScroll,
            view.sync_scroll,
            view.mode != NoteViewMode::Split,
        ),
        (
            "notes.resetSplit",
            EditorAction::ResetSplit,
            false,
            view.mode != NoteViewMode::Split,
        ),
    ]
    .into_iter()
    .map(|(label, action, checked, disabled)| {
        let handler = handler.clone();
        NyaMenuItem::action(t!(label))
            .checked(checked)
            .disabled(disabled)
            .on_click(move |_, w, cx| handler(action, w, cx))
    })
    .collect()
}

pub fn toolbar(
    view: &NoteToolbarView,
    palette: ThemePalette,
    handler: EditorActionHandler,
) -> gpui::AnyElement {
    toolbar_with_metrics(view, palette, UiMetrics::default(), handler)
}

pub fn toolbar_with_metrics(
    view: &NoteToolbarView,
    palette: ThemePalette,
    metrics: UiMetrics,
    handler: EditorActionHandler,
) -> gpui::AnyElement {
    let mut bar = div().flex().items_center().gap_1();
    if view.mode != NoteViewMode::Preview {
        let mut overflow = Vec::new();
        for (id, label, icon, enabled, action) in [
            (
                "note-undo",
                "menu.undo",
                "icons/notes/undo.svg",
                view.can_undo,
                EditorAction::Undo,
            ),
            (
                "note-redo",
                "menu.redo",
                "icons/notes/redo.svg",
                view.can_redo,
                EditorAction::Redo,
            ),
        ] {
            if view.layout == ToolbarLayout::Narrow {
                let handler = handler.clone();
                overflow.push(
                    NyaMenuItem::action(t!(label))
                        .icon(icon)
                        .disabled(!enabled)
                        .on_click(move |_, w, cx| handler(action, w, cx)),
                );
            } else {
                bar = bar.child(
                    NyaIconButton::new(id, icon)
                        .metrics(metrics)
                        .size(px(metrics.panel_action_size()))
                        .icon_size(px(16.))
                        .disabled(!enabled)
                        .tooltip(t!(label))
                        .on_click(on_action(&handler, action)),
                );
            }
        }
        if view.layout != ToolbarLayout::Narrow {
            bar = bar.child(toolbar_separator(palette));
        }
        if view.layout == ToolbarLayout::Narrow {
            overflow.push(NyaMenuItem::separator());
            overflow.push(NyaMenuItem::submenu(
                t!("notes.formatHeading"),
                heading_items(view, &handler),
            ));
        } else {
            bar = bar.child(
                div().w(px(40.)).flex_shrink_0().child(
                    NyaDropdownMenu::new("note-format-heading")
                        .label(
                            view.formatting
                                .heading()
                                .map_or_else(|| "H".to_string(), |level| format!("H{level}")),
                        )
                        .tooltip(t!("notes.formatHeading"))
                        .items(heading_items(view, &handler)),
                ),
            );
        }
        for command in [
            MarkdownCommand::Bold,
            MarkdownCommand::Italic,
            MarkdownCommand::Underline,
            MarkdownCommand::Strikethrough,
            MarkdownCommand::InlineCode,
            MarkdownCommand::Quote,
            MarkdownCommand::Bullet,
            MarkdownCommand::Numbered,
            MarkdownCommand::Task,
            MarkdownCommand::Table,
            MarkdownCommand::Rule,
        ] {
            let visible = match view.layout {
                ToolbarLayout::Wide => matches!(
                    command,
                    MarkdownCommand::Bold
                        | MarkdownCommand::Italic
                        | MarkdownCommand::InlineCode
                        | MarkdownCommand::Quote
                        | MarkdownCommand::Bullet
                        | MarkdownCommand::Numbered
                ),
                ToolbarLayout::Compact => {
                    matches!(command, MarkdownCommand::Bold | MarkdownCommand::Italic)
                }
                ToolbarLayout::Narrow => false,
            };
            if visible {
                let (id, label, icon) = command_metadata(command);
                let state = view.formatting.state(command);
                bar = bar.child(
                    NyaButton::new(format!("note-format-{id}"), "")
                        .icon(icon)
                        .variant(NyaButtonVariant::Ghost)
                        .compact()
                        .metrics(metrics)
                        .width(px(metrics.panel_action_size()))
                        .height(px(metrics.panel_action_size()))
                        .selected(state == FormatState::On)
                        .disabled(state == FormatState::Unavailable)
                        .tooltip(format_tooltip(label, state))
                        .on_click(on_action(&handler, EditorAction::Format(command))),
                );
            } else {
                overflow.push(format_item(command, view, &handler));
            }
        }
        if view.layout == ToolbarLayout::Wide {
            bar = bar
                .child(
                    NyaIconButton::new("note-format-link", "icons/settings/link.svg")
                        .metrics(metrics)
                        .size(px(metrics.panel_action_size()))
                        .icon_size(px(16.))
                        .tooltip(t!("notes.linkDialogTitle"))
                        .disabled(
                            view.formatting.state(MarkdownCommand::Bold)
                                == FormatState::Unavailable,
                        )
                        .on_click(on_action(&handler, EditorAction::Link)),
                )
                .child(
                    div().w(px(28.)).flex_shrink_0().child(
                        NyaDropdownMenu::new("note-format-code-block")
                            .icon("icons/notes/code-block.svg")
                            .icon_size(px(16.))
                            .tooltip(t!("notes.codeBlockLanguage"))
                            .scrollable(true)
                            .items(language_items(view, &handler)),
                    ),
                );
        } else {
            let link = handler.clone();
            overflow.push(
                NyaMenuItem::action(t!("notes.linkDialogTitle"))
                    .icon("icons/settings/link.svg")
                    .disabled(
                        view.formatting.state(MarkdownCommand::Bold) == FormatState::Unavailable,
                    )
                    .on_click(move |_, w, cx| link(EditorAction::Link, w, cx)),
            );
            overflow.push(NyaMenuItem::submenu(
                t!("notes.codeBlockLanguage"),
                language_items(view, &handler),
            ));
        }
        bar = bar.child(
            div().w(px(28.)).flex_shrink_0().child(
                NyaDropdownMenu::new("note-format-more")
                    .icon("icons/conn/more.svg")
                    .icon_size(px(16.))
                    .tooltip(t!("notes.formatting"))
                    .scrollable(true)
                    .items(overflow),
            ),
        );
        if view.layout != ToolbarLayout::Narrow {
            bar = bar.child(toolbar_separator(palette));
        }
    }
    let modes = [
        (
            "notes.source",
            "icons/notes/source.svg",
            NoteViewMode::Source,
        ),
        ("notes.split", "icons/notes/split.svg", NoteViewMode::Split),
        ("notes.preview", "icons/eye.svg", NoteViewMode::Preview),
    ];
    if view.layout == ToolbarLayout::Wide {
        for (label, icon, mode) in modes {
            bar = bar.child(
                NyaButton::new(format!("note-view-{mode:?}"), "")
                    .icon(icon)
                    .variant(NyaButtonVariant::Ghost)
                    .compact()
                    .metrics(metrics)
                    .width(px(metrics.panel_action_size()))
                    .height(px(metrics.panel_action_size()))
                    .selected(view.mode == mode)
                    .tooltip(t!(label))
                    .on_click(on_action(&handler, EditorAction::Mode(mode))),
            );
        }
    } else {
        let current_icon = modes
            .iter()
            .find(|(_, _, mode)| *mode == view.mode)
            .unwrap()
            .1;
        let items = modes.into_iter().map(|(label, icon, mode)| {
            let handler = handler.clone();
            NyaMenuItem::action(t!(label))
                .icon(icon)
                .checked(view.mode == mode)
                .on_click(move |_, w, cx| handler(EditorAction::Mode(mode), w, cx))
        });
        bar = bar.child(
            div().w(px(28.)).flex_shrink_0().child(
                NyaDropdownMenu::new("note-view-mode")
                    .icon(current_icon)
                    .icon_size(px(16.))
                    .tooltip(t!("notes.viewMode"))
                    .items(items),
            ),
        );
    }
    if view.layout != ToolbarLayout::Narrow {
        for (id, label, icon, selected, disabled, action) in [
            (
                "note-outline",
                "notes.outline",
                "icons/view-list.svg",
                view.outline_visible,
                false,
                EditorAction::ToggleOutline,
            ),
            (
                "note-sync-scroll",
                "notes.syncScroll",
                "icons/sync.svg",
                view.sync_scroll,
                view.mode != NoteViewMode::Split,
                EditorAction::ToggleSyncScroll,
            ),
        ] {
            bar = bar.child(
                NyaIconButton::new(id, icon)
                    .metrics(metrics)
                    .size(px(metrics.panel_action_size()))
                    .icon_size(px(16.))
                    .toggled(selected)
                    .color(rgb(if selected {
                        palette.accent
                    } else {
                        palette.text_muted
                    }))
                    .disabled(disabled)
                    .tooltip(t!(label))
                    .on_click(on_action(&handler, action)),
            );
        }
    }
    bar.child(
        div().w(px(28.)).flex_shrink_0().child(
            NyaDropdownMenu::new("note-layout")
                .icon("icons/notes/layout.svg")
                .icon_size(px(16.))
                .tooltip(t!("notes.layout"))
                .items(layout_items(view, &handler)),
        ),
    )
    .into_any_element()
}

fn toolbar_separator(palette: ThemePalette) -> gpui::Div {
    div()
        .w(px(1.))
        .h(px(16.))
        .mx_1()
        .flex_shrink_0()
        .bg(rgb(palette.border))
}

pub fn save_status(status: SaveStatus, palette: ThemePalette, compact: bool) -> gpui::AnyElement {
    let (label, icon, color) = match status {
        SaveStatus::Saved => ("notes.saved", "icons/check.svg", palette.text_muted),
        SaveStatus::Saving => ("notes.saving", "icons/sync.svg", palette.text_muted),
        SaveStatus::Unsaved => ("notes.unsaved", "icons/notes/unsaved.svg", palette.warning),
        SaveStatus::Failed => ("notes.saveFailed", "icons/warning.svg", palette.danger),
        SaveStatus::Conflict => (
            "notes.revisionConflict",
            "icons/warning.svg",
            palette.warning,
        ),
        SaveStatus::Deleted => ("notes.deletedStatus", "icons/warning.svg", palette.warning),
        SaveStatus::ExternalUpdate => {
            ("notes.externalUpdate", "icons/sync.svg", palette.text_muted)
        }
    };
    let text = t!(label).to_string();
    let tooltip = text.clone();
    div()
        .id("note-save-status")
        .debug_selector(|| "note-save-status".into())
        .w(px(if compact { 20. } else { 88. }))
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(11.))
        .text_color(rgb(color))
        .child(mono_icon(icon, rgb(color).into(), 14.))
        .when(!compact, |row| {
            row.child(div().min_w_0().truncate().child(text))
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .into_any_element()
}

pub fn conflict_bar(
    status: SaveStatus,
    close_requested: bool,
    palette: ThemePalette,
    handler: EditorActionHandler,
) -> gpui::AnyElement {
    let mut bar = div()
        .px_3()
        .py_2()
        .flex()
        .items_center()
        .gap_2()
        .bg(rgb(palette.surface_elevated));
    if status == SaveStatus::Conflict {
        bar = bar
            .child(t!("notes.revisionConflictDescription").to_string())
            .child(action_button(
                "note-reload",
                t!("notes.reload"),
                palette,
                on_action(&handler, EditorAction::Reload),
            ))
            .child(action_button(
                "note-save-copy",
                t!("notes.saveCopy"),
                palette,
                on_action(&handler, EditorAction::SaveCopy),
            ))
            .child(action_button(
                "note-overwrite",
                t!("notes.overwrite"),
                palette,
                on_action(&handler, EditorAction::Save(true)),
            ));
    } else if status == SaveStatus::Failed {
        bar = bar
            .child(t!("notes.closeBlockedDescription").to_string())
            .child(action_button(
                "note-retry",
                t!("notes.retry"),
                palette,
                on_action(&handler, EditorAction::Save(false)),
            ));
        if close_requested {
            bar = bar.child(action_button(
                "note-cancel-close",
                t!("notes.cancelClose"),
                palette,
                on_action(&handler, EditorAction::CancelClose),
            ));
        }
    } else {
        bar = bar
            .child(t!("notes.deletedDescription").to_string())
            .child(action_button(
                "note-save-deleted-copy",
                t!("notes.saveCopy"),
                palette,
                on_action(&handler, EditorAction::SaveCopy),
            ));
    }
    bar.child(action_button(
        "note-discard",
        t!("notes.discardAndClose"),
        palette,
        on_action(&handler, EditorAction::DiscardAndClose),
    ))
    .into_any_element()
}

fn action_button(
    id: &'static str,
    label: impl Into<SharedString>,
    palette: ThemePalette,
    handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let _ = palette;
    NyaButton::new(id, label)
        .small()
        .on_click(handler)
        .into_any_element()
}

pub fn body(
    editor: &Entity<NyaDocumentEditorState>,
    markdown: &NyaTextState,
    mode: NoteViewMode,
    palette: ThemePalette,
) -> gpui::AnyElement {
    body_with_actions(editor, markdown, mode, palette, None)
}

pub fn body_with_actions(
    editor: &Entity<NyaDocumentEditorState>,
    markdown: &NyaTextState,
    mode: NoteViewMode,
    palette: ThemePalette,
    actions: Option<nyaterm_ui::text::NyaCodeBlockPresenter>,
) -> gpui::AnyElement {
    body_with_layout(
        editor,
        markdown,
        mode,
        palette,
        actions,
        NoteBodyLayout::default(),
    )
}

pub struct NoteBodyLayout {
    pub source_fraction: f32,
    pub divider: Option<gpui::AnyElement>,
    pub outline: Option<gpui::AnyElement>,
    pub preview_scroll: Option<gpui::ScrollHandle>,
    pub source_layout: Option<(
        u64,
        nyaterm_ui::markdown::navigation::NyaMarkdownLayoutHandler,
    )>,
    pub surface_input: Option<NoteSurfaceInputHandler>,
    pub fragment_handler: Option<nyaterm_ui::markdown::navigation::NyaMarkdownFragmentHandler>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorPane {
    Source,
    Preview,
}

pub type NoteSurfaceInputHandler = Rc<dyn Fn(EditorPane, &mut Window, &mut App)>;

impl Default for NoteBodyLayout {
    fn default() -> Self {
        Self {
            source_fraction: 0.5,
            divider: None,
            outline: None,
            preview_scroll: None,
            source_layout: None,
            surface_input: None,
            fragment_handler: None,
        }
    }
}

pub fn body_with_layout(
    editor: &Entity<NyaDocumentEditorState>,
    markdown: &NyaTextState,
    mode: NoteViewMode,
    palette: ThemePalette,
    actions: Option<nyaterm_ui::text::NyaCodeBlockPresenter>,
    layout: NoteBodyLayout,
) -> gpui::AnyElement {
    let fraction = if layout.source_fraction.is_finite() {
        layout.source_fraction.clamp(0.1, 0.9)
    } else {
        0.5
    };
    let mut panes = div().flex_1().min_h_0().min_w_0().flex();
    if matches!(mode, NoteViewMode::Source | NoteViewMode::Split) {
        panes = panes.child(
            div()
                .id("note-source-pane")
                .debug_selector(|| "note-source-pane".into())
                .flex_basis(px(0.))
                .flex_grow(if mode == NoteViewMode::Split {
                    fraction
                } else {
                    1.
                })
                .min_w_0()
                .min_h_0()
                .when_some(layout.surface_input.clone(), |element, handler| {
                    surface_input_handlers(element, EditorPane::Source, handler)
                })
                .child(NyaDocumentEditor::new(editor)),
        );
    }
    if mode == NoteViewMode::Split {
        panes = panes.child(layout.divider.unwrap_or_else(|| {
            div()
                .w(px(1.))
                .h_full()
                .flex_shrink_0()
                .bg(rgb(palette.border))
                .into_any_element()
        }));
    }
    if matches!(mode, NoteViewMode::Preview | NoteViewMode::Split) {
        let content = NyaMarkdown::from_state(markdown)
            .style(if actions.is_some() {
                NyaTextStyle::note_runbook(palette)
            } else {
                NyaTextStyle::note_preview(palette)
            })
            .image_policy(NyaMarkdownImagePolicy::HttpsOnly)
            .when_some(actions, |view, actions| view.code_block_presenter(actions))
            .when_some(layout.source_layout, |view, (id, handler)| {
                view.source_layout_handler(id, handler)
            })
            .when_some(layout.fragment_handler, |view, handler| {
                view.fragment_handler(handler)
            });
        let viewport = div()
            .id("note-preview-viewport")
            .size_full()
            .min_w_0()
            .min_h_0()
            .text_size(px(14.))
            .line_height(px(22.));
        let preview = if let Some(scroll) = &layout.preview_scroll {
            viewport
                .child(
                    div()
                        .id("note-preview-scroll")
                        .size_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .p_4()
                        .child(content),
                )
                .vertical_scrollbar(scroll)
                .into_any_element()
        } else {
            viewport
                .p_4()
                .overflow_y_scrollbar()
                .child(content)
                .into_any_element()
        };
        panes = panes.child(
            div()
                .id("note-preview-pane")
                .debug_selector(|| "note-preview-pane".into())
                .flex_basis(px(0.))
                .flex_grow(if mode == NoteViewMode::Split {
                    1. - fraction
                } else {
                    1.
                })
                .min_w_0()
                .min_h_0()
                .when_some(layout.surface_input, |element, handler| {
                    surface_input_handlers(element, EditorPane::Preview, handler)
                })
                .child(preview),
        );
    }
    div()
        .id("note-body")
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .children(layout.outline)
        .child(panes)
        .into_any_element()
}

fn surface_input_handlers(
    element: gpui::Stateful<gpui::Div>,
    pane: EditorPane,
    handler: NoteSurfaceInputHandler,
) -> gpui::Stateful<gpui::Div> {
    let pointer = handler.clone();
    let keyboard = handler.clone();
    element
        .relative()
        .capture_any_mouse_down(move |_, window, cx| pointer(pane, window, cx))
        .capture_key_down(move |_, window, cx| keyboard(pane, window, cx))
        // The editor consumes scroll events in bubble dispatch. Observe the
        // user's intent first, without changing the actual scroll handling.
        .child(
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                        if phase.capture() && bounds.contains(&event.position) {
                            handler(pane, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
}

pub fn floor_char_boundary(text: &str, offset: usize) -> usize {
    text.floor_char_boundary(offset.min(text.len()))
}
pub fn ceil_char_boundary(text: &str, offset: usize) -> usize {
    text.ceil_char_boundary(offset.min(text.len()))
}
