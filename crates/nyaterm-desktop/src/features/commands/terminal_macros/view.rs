use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::widgets::small_button;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px, rgb, rgba};
use nyaterm_core::terminal_macro::{DEFAULT_TIMEOUT_MS, MacroKey, MacroStep};
use nyaterm_ui::NyaScrollable;
use rust_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn terminal_macro_controls(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let mut bar = div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .bg(rgb(palette.surface))
            .rounded_md()
            .px_2();
        if let Some(recording) = &self.commands.macros.recording {
            let paused = recording.recorder.paused;
            bar = bar
                .child(format!("REC · {}", recording.recorder.steps.len()))
                .child(small_button(
                    palette,
                    "macro-record-pause",
                    if paused {
                        t!("macro.resume")
                    } else {
                        t!("macro.pause")
                    },
                    cx.listener(|this, _, _, cx| this.toggle_macro_pause(cx)),
                ))
                .child(small_button(
                    palette,
                    "macro-record-sensitive",
                    t!("macro.sensitiveNext"),
                    cx.listener(|this, _, _, cx| {
                        if let Some(recording) = &mut this.commands.macros.recording {
                            recording.recorder.sensitive_next = true;
                        }
                        cx.notify();
                    }),
                ))
                .child(small_button(
                    palette,
                    "macro-record-stop",
                    t!("macro.stop"),
                    cx.listener(|this, _, _, cx| this.stop_macro_recording(cx)),
                ));
        } else if let Some(run) = &self.commands.macros.running {
            let paused = run.runner.pause_reason.is_some();
            bar = bar
                .child(format!(
                    "{} · {}/{}",
                    run.name,
                    run.runner.cursor() + 1,
                    run.runner.len()
                ))
                .when(paused, |bar| {
                    bar.child(match run.runner.pause_reason {
                        Some(nyaterm_core::terminal_macro::runner::PauseReason::Timeout) => {
                            t!("macro.timeout").into_owned()
                        }
                        Some(nyaterm_core::terminal_macro::runner::PauseReason::ExitStatus(
                            code,
                        )) => format!("{}: {code}", t!("macro.exitStatus")),
                        _ => t!("macro.paused").into_owned(),
                    })
                })
                .child(small_button(
                    palette,
                    "macro-run-pause",
                    if paused {
                        t!("macro.resume")
                    } else {
                        t!("macro.pause")
                    },
                    cx.listener(|this, _, _, cx| this.toggle_macro_pause(cx)),
                ))
                .child(small_button(
                    palette,
                    "macro-run-skip",
                    t!("macro.skipWait"),
                    cx.listener(|this, _, _, cx| this.skip_macro_wait(cx)),
                ))
                .child(small_button(
                    palette,
                    "macro-run-stop",
                    t!("macro.stop"),
                    cx.listener(|this, _, _, cx| this.stop_macro_run(cx)),
                ));
        }
        bar.into_any_element()
    }

    pub(in crate::features) fn terminal_macro_overlay(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let prompt = self
            .commands
            .macros
            .running
            .as_ref()
            .and_then(|run| run.prompt.clone());
        let body = if let Some((prompt, sensitive, _)) = prompt {
            let value = self.commands.macros.input.to_string();
            let field = self.text_input_box(
                "macro.input",
                &value,
                if sensitive {
                    TextInputSetup::secret()
                } else {
                    TextInputSetup::default()
                },
                cx,
            );
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(prompt)
                .child(field)
                .child(small_button(
                    palette,
                    "macro-input-submit",
                    t!("macro.send"),
                    cx.listener(|this, _, window, cx| {
                        this.commands.macros.input_ready = true;
                        this.focus_terminal_input(window, cx);
                        cx.notify();
                    }),
                ))
                .child(small_button(
                    palette,
                    "macro-input-cancel",
                    t!("macro.stop"),
                    cx.listener(|this, _, window, cx| {
                        this.stop_macro_run(cx);
                        this.focus_terminal_input(window, cx);
                    }),
                ))
                .into_any_element()
        } else if self.commands.macros.pending_run.is_some() {
            let variables: Vec<_> = self
                .commands
                .macros
                .variables
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            let mut fields = div().flex().flex_col().gap_3();
            for (index, (name, value)) in variables.iter().enumerate() {
                fields = fields.child(name.clone()).child(self.text_input_box(
                    format!("macro.variable.{index}"),
                    value,
                    TextInputSetup::default(),
                    cx,
                ));
            }
            fields
                .child(small_button(
                    palette,
                    "macro-variable-run",
                    t!("macro.run"),
                    cx.listener(|this, _, window, cx| {
                        this.start_macro_run(cx);
                        this.focus_terminal_input(window, cx);
                    }),
                ))
                .child(small_button(
                    palette,
                    "macro-variable-cancel",
                    t!("macro.cancel"),
                    cx.listener(|this, _, _, cx| {
                        this.commands.macros.pending_run = None;
                        this.commands.macros.pending_target = None;
                        this.commands.macros.variables.clear();
                        this.forget_text_inputs("macro.variable.");
                        cx.notify();
                    }),
                ))
                .into_any_element()
        } else if self.commands.macros.editor.is_some() {
            self.macro_editor_view(cx)
        } else {
            self.macro_library_view(cx)
        };
        div()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_center()
            .justify_center()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if this
                        .commands
                        .macros
                        .running
                        .as_ref()
                        .is_some_and(|run| run.prompt.is_some())
                    {
                        this.stop_macro_run(cx);
                    }
                    this.commands.macros.pending_run = None;
                    this.close_macro_panel(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .id("macro-dialog")
                    .occlude()
                    .w(px((self.shell.viewport_size().0 - 32.).clamp(280., 900.)))
                    .max_h(px((self.shell.viewport_size().1 - 64.).max(180.)))
                    .flex()
                    .flex_col()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.bg))
                    .text_color(rgb(palette.text))
                    .text_sm()
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .px_4()
                            .py_2()
                            .child(t!("macro.title"))
                            .child(div().flex_1())
                            .child(small_button(
                                palette,
                                "macro-close",
                                t!("macro.close"),
                                cx.listener(|this, _, window, cx| {
                                    this.close_macro_panel(window, cx)
                                }),
                            )),
                    )
                    .child(
                        div()
                            .id("macro-content")
                            .min_h_0()
                            .p_4()
                            .overflow_y_scrollbar()
                            .child(body),
                    )
                    .child(
                        div()
                            .px_4()
                            .py_2()
                            .text_xs()
                            .child(self.commands.macros.status.clone()),
                    ),
            )
            .into_any_element()
    }

    fn macro_library_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let mut rows = div().flex().flex_col().gap_2();
        let query = self.commands.quick_search_draft().to_lowercase();
        let selected = self.commands.quick_selected_category().to_string();
        let search_text = self.commands.quick_search_draft().to_owned();
        let search = self.text_input_box(
            "macro.search",
            &search_text,
            TextInputSetup::placeholder(t!("quickCommands.search")),
            cx,
        );
        let category_label = match selected.as_str() {
            "all" => t!("quickCommands.allCategories").into_owned(),
            "uncategorized" => t!("quickCommands.uncategorized").into_owned(),
            id => self
                .commands
                .quick_command_categories()
                .iter()
                .find(|category| category.id == id)
                .map(|category| category.name.clone())
                .unwrap_or_default(),
        };
        let documents = self.commands.macros.catalog.macros.clone();
        let categories: Vec<_> = self
            .commands
            .quick_command_categories()
            .iter()
            .map(|category| category.id.clone())
            .collect();
        for document in documents.into_iter().filter(|item| {
            item.name.to_lowercase().contains(&query)
                && (selected == "all"
                    || item
                        .category_id
                        .as_deref()
                        .filter(|id| categories.iter().any(|category| category == id))
                        .unwrap_or("uncategorized")
                        == selected)
        }) {
            let run = document.clone();
            let edit = document.clone();
            let duplicate = document.clone();
            let delete = document.clone();
            let export = document.id.clone();
            let script = document.script_source().is_ok();
            let supported = script || document.program().is_ok();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("macro-row-{}", document.id)))
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .child(div().flex_1().min_w_0().truncate().child(format!(
                        "{} · {}",
                        document.name,
                        if script {
                            "NyaScript".into()
                        } else {
                            document.steps.len().to_string()
                        }
                    )))
                    .when(!supported, |row| row.child(t!("macro.unsupported")))
                    .when(supported, |row| {
                        row.child(small_button(
                            palette,
                            format!("macro-run-{}", document.id),
                            t!("macro.run"),
                            cx.listener(move |this, _, _, cx| {
                                if script {
                                    this.request_script_run(run.clone(), cx);
                                } else {
                                    this.request_macro_run(run.clone(), cx);
                                }
                            }),
                        ))
                        .child(small_button(
                            palette,
                            format!("macro-edit-{}", document.id),
                            t!("macro.edit"),
                            cx.listener(move |this, _, _, cx| {
                                if script {
                                    this.edit_terminal_script(edit.clone(), Some(edit.clone()), cx);
                                } else {
                                    this.edit_terminal_macro(edit.clone(), Some(edit.clone()), cx);
                                }
                            }),
                        ))
                    })
                    .when(supported, |row| {
                        row.child(small_button(
                            palette,
                            format!("macro-copy-{}", document.id),
                            t!("macro.copy"),
                            cx.listener(move |this, _, _, cx| {
                                let mut document = duplicate.clone();
                                document.id = nyaterm_core::uuid();
                                if script {
                                    this.edit_terminal_script(document, None, cx);
                                } else {
                                    this.edit_terminal_macro(document, None, cx);
                                }
                            }),
                        ))
                    })
                    .child(small_button(
                        palette,
                        format!("macro-export-{}", document.id),
                        t!("macro.export"),
                        cx.listener(move |this, _, _, cx| {
                            this.export_macro_file(Some(export.clone()), cx)
                        }),
                    ))
                    .child(small_button(
                        palette,
                        format!("macro-delete-{}", document.id),
                        t!("macro.delete"),
                        cx.listener(move |this, _, _, cx| {
                            this.delete_terminal_macro(delete.clone(), cx)
                        }),
                    )),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(small_button(
                        palette,
                        "macro-new",
                        t!("macro.new"),
                        cx.listener(|this, _, _, cx| this.new_terminal_macro(cx)),
                    ))
                    .child(small_button(
                        palette,
                        "script-new",
                        t!("script.new"),
                        cx.listener(|this, _, _, cx| this.new_terminal_script(cx)),
                    ))
                    .child(small_button(
                        palette,
                        "script-runs",
                        t!("script.runs"),
                        cx.listener(|this, _, _, cx| this.open_terminal_scripts(cx)),
                    ))
                    .child(small_button(
                        palette,
                        "macro-record",
                        t!("macro.record"),
                        cx.listener(|this, _, window, cx| {
                            if let Some(id) = this.session.active_id_owned() {
                                this.start_macro_recording(id, cx);
                                this.focus_terminal_input(window, cx);
                            }
                        }),
                    ))
                    .child(small_button(
                        palette,
                        "macro-import",
                        t!("macro.import"),
                        cx.listener(|this, _, _, cx| this.import_macro_file(cx)),
                    ))
                    .child(small_button(
                        palette,
                        "macro-export",
                        t!("macro.exportAll"),
                        cx.listener(|this, _, _, cx| this.export_macro_file(None, cx)),
                    )),
            )
            .child(search)
            .child(small_button(
                palette,
                "macro-library-category",
                category_label,
                cx.listener(|this, _, _, cx| {
                    let ids: Vec<_> = ["all".to_string(), "uncategorized".to_string()]
                        .into_iter()
                        .chain(
                            this.commands
                                .quick_command_categories()
                                .iter()
                                .map(|category| category.id.clone()),
                        )
                        .collect();
                    let current = ids
                        .iter()
                        .position(|id| id == this.commands.quick_selected_category())
                        .unwrap_or(0);
                    this.select_quick_command_category(ids[(current + 1) % ids.len()].clone(), cx);
                }),
            ))
            .child(rows)
            .into_any_element()
    }

    fn macro_editor_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let editor = self.commands.macros.editor.as_ref().unwrap();
        let document = editor.document.clone();
        let draft = editor.step_draft.clone();
        let number = editor.number.clone();
        let name = self.text_input_box("macro.name", &document.name, TextInputSetup::default(), cx);
        let description = self.text_input_box(
            "macro.description",
            &document.description,
            TextInputSetup::default(),
            cx,
        );
        let category = document
            .category_id
            .as_ref()
            .and_then(|id| {
                self.commands
                    .quick_command_categories()
                    .iter()
                    .find(|category| &category.id == id)
            })
            .map(|category| category.name.clone())
            .unwrap_or_else(|| t!("quickCommands.uncategorized").into_owned());
        let mut rows = div().flex().flex_col().gap_2();
        for (index, step) in document.steps.iter().enumerate() {
            let label = serde_json::from_value::<MacroStep>(step.clone())
                .map(|step| step_label(&step))
                .unwrap_or_else(|_| t!("macro.unsupported").into_owned());
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("macro-step-{index}")))
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("{}. {label}", index + 1)),
                    )
                    .child(small_button(
                        palette,
                        format!("macro-step-edit-{index}"),
                        t!("macro.edit"),
                        cx.listener(move |this, _, _, cx| this.select_macro_step(index, cx)),
                    ))
                    .child(small_button(
                        palette,
                        format!("macro-step-up-{index}"),
                        "↑",
                        cx.listener(move |this, _, _, cx| this.move_macro_step(index, true, cx)),
                    ))
                    .child(small_button(
                        palette,
                        format!("macro-step-down-{index}"),
                        "↓",
                        cx.listener(move |this, _, _, cx| this.move_macro_step(index, false, cx)),
                    ))
                    .child(small_button(
                        palette,
                        format!("macro-step-delete-{index}"),
                        t!("macro.delete"),
                        cx.listener(move |this, _, _, cx| {
                            if let Some(editor) = &mut this.commands.macros.editor
                                && index < editor.document.steps.len()
                            {
                                editor.document.steps.remove(index);
                                editor.step_draft = None;
                            }
                            cx.notify();
                        }),
                    )),
            );
        }
        let mut add = div().flex().flex_wrap().gap_2();
        for (kind, key) in [
            (0, "macro.sendText"),
            (1, "macro.sendKey"),
            (2, "macro.waitCommand"),
            (3, "macro.waitText"),
            (4, "macro.delay"),
            (5, "macro.requestInput"),
            (6, "macro.pasteText"),
        ] {
            add = add.child(small_button(
                palette,
                format!("macro-step-add-{kind}"),
                t!(key),
                cx.listener(move |this, _, _, cx| this.add_macro_step(kind, cx)),
            ));
        }
        let mut view = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(t!("macro.name"))
            .child(name)
            .child(t!("macro.description"))
            .child(description)
            .child(small_button(
                palette,
                "macro-category",
                category,
                cx.listener(|this, _, _, cx| {
                    let ids: Vec<_> = std::iter::once(None)
                        .chain(
                            this.commands
                                .quick_command_categories()
                                .iter()
                                .map(|category| Some(category.id.clone())),
                        )
                        .collect();
                    if let Some(editor) = &mut this.commands.macros.editor {
                        let index = ids
                            .iter()
                            .position(|id| id == &editor.document.category_id)
                            .unwrap_or(0);
                        editor.document.category_id = ids[(index + 1) % ids.len()].clone();
                    }
                    cx.notify();
                }),
            ))
            .child(rows)
            .child(add);
        if let Some(step) = draft {
            let text = match &step {
                MacroStep::SendText { text, .. }
                | MacroStep::PasteText { text }
                | MacroStep::WaitText { text, .. } => Some(text.clone()),
                MacroStep::RequestInput { prompt, .. } => Some(prompt.clone()),
                _ => None,
            };
            if let Some(text) = text {
                view = view.child(self.text_input_box(
                    "macro.step.text",
                    &text,
                    TextInputSetup {
                        multi_line: matches!(
                            step,
                            MacroStep::SendText { .. } | MacroStep::PasteText { .. }
                        ),
                        ..Default::default()
                    },
                    cx,
                ));
            }
            if matches!(
                step,
                MacroStep::WaitCommand { .. }
                    | MacroStep::WaitText { .. }
                    | MacroStep::Delay { .. }
            ) {
                view = view
                    .child(t!("macro.milliseconds"))
                    .child(self.text_input_box(
                        "macro.step.number",
                        &number,
                        TextInputSetup::default(),
                        cx,
                    ));
            }
            if let MacroStep::SendKey { key } = step {
                view = view.child(small_button(
                    palette,
                    "macro-step-key",
                    key.key_name(),
                    cx.listener(|this, _, _, cx| {
                        const KEYS: &[MacroKey] = &[
                            MacroKey::Enter,
                            MacroKey::Tab,
                            MacroKey::Escape,
                            MacroKey::Backspace,
                            MacroKey::Delete,
                            MacroKey::Up,
                            MacroKey::Down,
                            MacroKey::Left,
                            MacroKey::Right,
                            MacroKey::Home,
                            MacroKey::End,
                            MacroKey::ControlC,
                            MacroKey::ControlD,
                        ];
                        if let Some(MacroStep::SendKey { key }) = this
                            .commands
                            .macros
                            .editor
                            .as_mut()
                            .and_then(|editor| editor.step_draft.as_mut())
                        {
                            *key = KEYS[(KEYS.iter().position(|item| item == key).unwrap_or(0)
                                + 1)
                                % KEYS.len()];
                        }
                        cx.notify();
                    }),
                ));
            }
            if matches!(
                step,
                MacroStep::SendText { .. } | MacroStep::RequestInput { .. }
            ) {
                let enter = match step {
                    MacroStep::SendText { enter, .. } | MacroStep::RequestInput { enter, .. } => {
                        enter
                    }
                    _ => false,
                };
                view = view.child(small_button(
                    palette,
                    "macro-step-enter",
                    format!("{}: {}", t!("macro.enter"), if enter { "✓" } else { "—" }),
                    cx.listener(|this, _, _, cx| {
                        if let Some(
                            MacroStep::SendText { enter, .. }
                            | MacroStep::RequestInput { enter, .. },
                        ) = this
                            .commands
                            .macros
                            .editor
                            .as_mut()
                            .and_then(|editor| editor.step_draft.as_mut())
                        {
                            *enter = !*enter;
                        }
                        cx.notify();
                    }),
                ));
            }
            if let MacroStep::RequestInput { sensitive, .. } = step {
                view = view.child(small_button(
                    palette,
                    "macro-step-sensitive",
                    format!(
                        "{}: {}",
                        t!("macro.sensitive"),
                        if sensitive { "✓" } else { "—" }
                    ),
                    cx.listener(|this, _, _, cx| {
                        if let Some(MacroStep::RequestInput { sensitive, .. }) = this
                            .commands
                            .macros
                            .editor
                            .as_mut()
                            .and_then(|editor| editor.step_draft.as_mut())
                        {
                            *sensitive = !*sensitive;
                        }
                        cx.notify();
                    }),
                ));
            }
            if matches!(
                step,
                MacroStep::SendText { .. }
                    | MacroStep::PasteText { .. }
                    | MacroStep::WaitText { .. }
            ) {
                view = view.child(t!("macro.variableHint")).child(small_button(
                    palette,
                    "macro-extract-variable",
                    t!("macro.extractVariable"),
                    cx.listener(|this, _, _, cx| {
                        if let Some(editor) = &mut this.commands.macros.editor
                            && let Some(
                                MacroStep::SendText { text, .. }
                                | MacroStep::PasteText { text }
                                | MacroStep::WaitText { text, .. },
                            ) = &mut editor.step_draft
                        {
                            *text = format!("{{{{value{}}}}}", editor.selected + 1);
                        }
                        this.forget_text_inputs("macro.step.text");
                        cx.notify();
                    }),
                ));
            }
            view = view.child(small_button(
                palette,
                "macro-step-apply",
                t!("macro.applyStep"),
                cx.listener(|this, _, _, cx| this.commit_macro_step(cx)),
            ));
        }
        view.child(
            div()
                .flex()
                .gap_2()
                .child(small_button(
                    palette,
                    "macro-save",
                    t!("macro.save"),
                    cx.listener(|this, _, _, cx| {
                        this.commit_macro_step(cx);
                        if this
                            .commands
                            .macros
                            .editor
                            .as_ref()
                            .is_some_and(|editor| editor.step_draft.is_none())
                        {
                            this.save_terminal_macro(cx);
                        }
                    }),
                ))
                .child(small_button(
                    palette,
                    "macro-editor-back",
                    t!("macro.back"),
                    cx.listener(|this, _, _, cx| {
                        this.commands.macros.editor = None;
                        this.forget_text_inputs("macro.");
                        cx.notify();
                    }),
                )),
        )
        .into_any_element()
    }

    fn select_macro_step(&mut self, index: usize, cx: &mut Context<Self>) {
        self.forget_text_inputs("macro.step.");
        if let Some(editor) = &mut self.commands.macros.editor {
            editor.selected = index;
            editor.step_draft = editor
                .document
                .steps
                .get(index)
                .and_then(|step| serde_json::from_value(step.clone()).ok());
            editor.number = match editor.step_draft {
                Some(
                    MacroStep::WaitCommand { timeout_ms } | MacroStep::WaitText { timeout_ms, .. },
                ) => timeout_ms.to_string(),
                Some(MacroStep::Delay { milliseconds }) => milliseconds.to_string(),
                _ => String::new(),
            };
        }
        cx.notify();
    }
    fn add_macro_step(&mut self, kind: u8, cx: &mut Context<Self>) {
        let step = match kind {
            0 => MacroStep::SendText {
                text: String::new(),
                enter: true,
            },
            1 => MacroStep::SendKey {
                key: MacroKey::Enter,
            },
            2 => MacroStep::WaitCommand {
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
            3 => MacroStep::WaitText {
                text: String::new(),
                timeout_ms: DEFAULT_TIMEOUT_MS,
            },
            4 => MacroStep::Delay { milliseconds: 1000 },
            6 => MacroStep::PasteText {
                text: String::new(),
            },
            _ => MacroStep::RequestInput {
                prompt: t!("macro.input").into_owned(),
                sensitive: true,
                enter: true,
            },
        };
        if let Some(editor) = &mut self.commands.macros.editor {
            if editor.document.steps.len() >= nyaterm_core::terminal_macro::MAX_STEPS {
                return;
            }
            editor.document.steps.push(step.value());
            let index = editor.document.steps.len() - 1;
            self.select_macro_step(index, cx);
        }
    }
    fn move_macro_step(&mut self, index: usize, up: bool, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.commands.macros.editor {
            let target = if up {
                index.checked_sub(1)
            } else {
                index.checked_add(1)
            };
            if let Some(target) = target.filter(|target| {
                *target < editor.document.steps.len() && index < editor.document.steps.len()
            }) {
                editor.document.steps.swap(index, target);
                editor.step_draft = None;
            }
        }
        cx.notify();
    }
    fn commit_macro_step(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.commands.macros.editor
            && let Some(mut step) = editor.step_draft.clone()
        {
            if matches!(
                step,
                MacroStep::WaitCommand { .. }
                    | MacroStep::WaitText { .. }
                    | MacroStep::Delay { .. }
            ) {
                let Ok(number) = editor.number.parse::<u64>() else {
                    self.commands.macros.status = t!("macro.invalid").into_owned();
                    cx.notify();
                    return;
                };
                match &mut step {
                    MacroStep::WaitCommand { timeout_ms }
                    | MacroStep::WaitText { timeout_ms, .. } => *timeout_ms = number,
                    MacroStep::Delay { milliseconds } => *milliseconds = number,
                    _ => {}
                }
            }
            if step.validate().is_err() {
                self.commands.macros.status = t!("macro.invalid").into_owned();
                cx.notify();
                return;
            }
            if let Some(target) = editor.document.steps.get_mut(editor.selected) {
                *target = step.value();
            }
            editor.step_draft = None;
        }
        self.forget_text_inputs("macro.step.");
        cx.notify();
    }
    pub(in crate::features) fn apply_macro_input(
        &mut self,
        field: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if field == "search" {
            self.apply_quick_command_search(text, cx);
            self.forget_text_inputs("quick-command.search");
        } else if field == "input" {
            *self.commands.macros.input = text;
        } else if let Some(index) = field
            .strip_prefix("variable.")
            .and_then(|index| index.parse::<usize>().ok())
        {
            if let Some((_, value)) = self.commands.macros.variables.iter_mut().nth(index) {
                *value = text;
            }
        } else if let Some(editor) = &mut self.commands.macros.editor {
            match field {
                "name" => editor.document.name = text,
                "description" => editor.document.description = text,
                "step.number" => editor.number = text,
                "step.text" => match editor.step_draft.as_mut() {
                    Some(
                        MacroStep::SendText { text: value, .. }
                        | MacroStep::PasteText { text: value }
                        | MacroStep::WaitText { text: value, .. },
                    ) => *value = text,
                    Some(MacroStep::RequestInput { prompt, .. }) => *prompt = text,
                    _ => {}
                },
                _ => {}
            }
        }
        cx.notify();
    }
}

fn step_label(step: &MacroStep) -> String {
    match step {
        MacroStep::SendText { text, enter } => format!(
            "{}: {}{}",
            t!("macro.sendText"),
            nyaterm_core::truncate_preview(text, 80),
            if *enter { " ↵" } else { "" }
        ),
        MacroStep::PasteText { text } => format!(
            "{}: {}",
            t!("macro.pasteText"),
            nyaterm_core::truncate_preview(text, 80)
        ),
        MacroStep::SendKey { key } => format!("{}: {}", t!("macro.sendKey"), key.key_name()),
        MacroStep::WaitCommand { timeout_ms } => {
            format!("{} · {timeout_ms} ms", t!("macro.waitCommand"))
        }
        MacroStep::WaitText { text, timeout_ms } => format!(
            "{}: {} · {timeout_ms} ms",
            t!("macro.waitText"),
            nyaterm_core::truncate_preview(text, 60)
        ),
        MacroStep::Delay { milliseconds } => format!("{} · {milliseconds} ms", t!("macro.delay")),
        MacroStep::RequestInput { prompt, .. } => {
            format!("{}: {}", t!("macro.requestInput"), prompt)
        }
    }
}
