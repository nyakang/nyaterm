//! Parser-neutral language services; all framework adapters stay behind nyaterm-ui.
use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc, time::Duration};

use gpui::{App, Context, HighlightStyle, SharedString, Task, Window};
use gpui_kit::component::input::{
    CompletionProvider, EditorState, FoldRange, HighlightStyleResolver, HoverProvider, InputEdit,
    InputHighlighter, RopeExt,
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    DiagnosticSeverity, Documentation, Hover, HoverContents, MarkupContent, MarkupKind, TextEdit,
};
use ropey::Rope;

const MAX_SOURCE_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceStyle {
    Keyword,
    Function,
    String,
    Comment,
    Number,
}

impl SourceStyle {
    fn name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Function => "function",
            Self::String => "string",
            Self::Comment => "comment",
            Self::Number => "number",
        }
    }
}

#[derive(Clone, Debug)]
pub struct SourceSpan {
    pub range: Range<usize>,
    pub style: SourceStyle,
}

#[derive(Default)]
pub struct SourceAnalysis {
    pub spans: Vec<SourceSpan>,
    /// Zero-based inclusive line ranges.
    pub folds: Vec<Range<usize>>,
}

pub struct SourceCompletion {
    pub label: String,
    pub signature: String,
    pub description: String,
    pub replacement: String,
    pub range: Range<usize>,
    pub function: bool,
}

pub struct SourceHover {
    pub range: Range<usize>,
    pub description: String,
}

pub struct SourceDiagnostic {
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub warning: bool,
}

/// Implementations receive immutable text off the UI thread and own no editor state.
pub trait DocumentLanguageSupport: Send + Sync + 'static {
    fn analyze(&self, source: &str) -> SourceAnalysis;
    fn completions(&self, source: &str, offset: usize) -> Vec<SourceCompletion>;
    fn hover(&self, source: &str, offset: usize) -> Option<SourceHover>;
}

pub(super) fn install(
    editor: &mut EditorState,
    language: &str,
    support: Arc<dyn DocumentLanguageSupport>,
    cx: &mut Context<EditorState>,
) {
    let name: SharedString = language.to_owned().into();
    let factory_name = name.clone();
    let factory_support = support.clone();
    editor.set_highlighter(name, cx);
    editor.set_highlighter_factory(
        Rc::new(move |language| {
            (language == factory_name.as_ref()).then(|| {
                Box::new(SourceHighlighter {
                    language: factory_name.clone(),
                    support: factory_support.clone(),
                    analysis: Rc::default(),
                    task: None,
                }) as Box<dyn InputHighlighter>
            })
        }),
        cx,
    );
    let provider = Rc::new(LanguageProvider(support));
    editor.lsp_mut().completion_provider = Some(provider.clone());
    editor.lsp_mut().hover_provider = Some(provider);
}

struct SourceHighlighter {
    language: SharedString,
    support: Arc<dyn DocumentLanguageSupport>,
    analysis: Rc<RefCell<SourceAnalysis>>,
    task: Option<Task<()>>,
}

impl InputHighlighter for SourceHighlighter {
    fn language(&self) -> SharedString {
        self.language.clone()
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        self.task.take();
        // Old byte ranges must never paint a new document revision.
        *self.analysis.borrow_mut() = SourceAnalysis::default();
        if text.len() > MAX_SOURCE_BYTES {
            return;
        }
        let support = self.support.clone();
        let text = text.clone();
        let analysis = self.analysis.clone();
        self.task = Some(cx.spawn_in(window, async move |editor, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let expected = text.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let source = text.to_string();
                    let mut result = support.analyze(&source);
                    result
                        .spans
                        .retain(|span| valid_range(&source, &span.range));
                    result.spans.sort_by_key(|span| span.range.start);
                    let mut end = 0;
                    result.spans.retain(|span| {
                        if span.range.start < end {
                            return false;
                        }
                        end = span.range.end;
                        true
                    });
                    let line_count = source.lines().count();
                    result
                        .folds
                        .retain(|range| range.start < range.end && range.end < line_count);
                    result
                })
                .await;
            let _ = editor.update(cx, |editor, cx| {
                if editor.text() != &expected {
                    return;
                }
                let folds = result
                    .folds
                    .iter()
                    .map(|range| FoldRange::new(range.start, range.end))
                    .collect();
                *analysis.borrow_mut() = result;
                editor.apply_highlighter_fold_candidates(folds, cx);
            });
        }));
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut result = Vec::new();
        let mut cursor = range.start;
        for span in &self.analysis.borrow().spans {
            let start = span.range.start.max(range.start);
            let end = span.range.end.min(range.end);
            if start >= end {
                continue;
            }
            if cursor < start {
                result.push((cursor..start, HighlightStyle::default()));
            }
            result.push((
                start..end,
                resolver.style(span.style.name()).unwrap_or_default(),
            ));
            cursor = end;
        }
        if cursor < range.end {
            result.push((cursor..range.end, HighlightStyle::default()));
        }
        result
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        self.analysis
            .borrow()
            .folds
            .iter()
            .map(|range| FoldRange::new(range.start, range.end))
            .collect()
    }
}

struct LanguageProvider(Arc<dyn DocumentLanguageSupport>);

impl CompletionProvider for LanguageProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _trigger: CompletionContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let text = text.clone();
        let support = self.0.clone();
        cx.background_executor().spawn(async move {
            if text.len() > MAX_SOURCE_BYTES {
                return Ok(CompletionResponse::Array(Vec::new()));
            }
            let source = text.to_string();
            let items = support
                .completions(&source, offset.min(source.len()))
                .into_iter()
                .filter(|item| valid_range(&source, &item.range))
                .take(100)
                .map(|item| CompletionItem {
                    label: item.label,
                    detail: Some(item.signature),
                    documentation: Some(Documentation::String(item.description)),
                    kind: Some(if item.function {
                        CompletionItemKind::FUNCTION
                    } else {
                        CompletionItemKind::KEYWORD
                    }),
                    text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                        range: lsp_types::Range::new(
                            text.offset_to_position(item.range.start),
                            text.offset_to_position(item.range.end),
                        ),
                        new_text: item.replacement,
                    })),
                    ..Default::default()
                })
                .collect();
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        new_text.len() == 1
            && new_text
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
    }
}

impl HoverProvider for LanguageProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Option<Hover>>> {
        let text = text.clone();
        let support = self.0.clone();
        cx.background_executor().spawn(async move {
            if text.len() > MAX_SOURCE_BYTES {
                return Ok(None);
            }
            let source = text.to_string();
            Ok(support
                .hover(&source, offset.min(source.len()))
                .filter(|hover| valid_range(&source, &hover.range))
                .map(|hover| Hover {
                    contents: HoverContents::Markup(MarkupContent {
                        kind: MarkupKind::PlainText,
                        value: hover.description,
                    }),
                    range: Some(lsp_types::Range::new(
                        text.offset_to_position(hover.range.start),
                        text.offset_to_position(hover.range.end),
                    )),
                }))
        })
    }
}

fn valid_range(source: &str, range: &Range<usize>) -> bool {
    range.start <= range.end
        && range.end <= source.len()
        && source.is_char_boundary(range.start)
        && source.is_char_boundary(range.end)
}

pub(super) fn location_offset(text: &Rope, line: usize, column: usize) -> usize {
    let mut row = 1;
    let mut offset = 0;
    for ch in text.chars() {
        if row >= line.max(1) {
            break;
        }
        offset += ch.len_utf8();
        if ch == '\n' {
            row += 1;
        }
    }
    for ch in text.slice(offset..).chars().take(column.saturating_sub(1)) {
        if ch == '\n' || ch == '\r' {
            break;
        }
        offset += ch.len_utf8();
    }
    offset
}

pub(super) fn set_diagnostics(
    editor: &mut EditorState,
    diagnostics: &[SourceDiagnostic],
    cx: &mut Context<EditorState>,
) {
    let text = editor.text().clone();
    if let Some(set) = editor.diagnostics_mut() {
        set.reset(&text);
        for diagnostic in diagnostics {
            let start = location_offset(&text, diagnostic.line, diagnostic.column);
            let end = text
                .slice(start..)
                .chars()
                .next()
                .map_or(start, |ch| start + ch.len_utf8());
            set.push(
                gpui_base::input::Diagnostic::new(
                    text.offset_to_position(start)..text.offset_to_position(end),
                    diagnostic.message.clone(),
                )
                .with_severity(if diagnostic.warning {
                    DiagnosticSeverity::WARNING
                } else {
                    DiagnosticSeverity::ERROR
                }),
            );
        }
    }
    cx.notify();
}

#[cfg(test)]
mod tests;
