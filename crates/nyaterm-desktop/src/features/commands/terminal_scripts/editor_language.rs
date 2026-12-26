//! NyaScript language data adapted to the shared document editor boundary.
use std::{
    ops::Range,
    sync::{Arc, Mutex},
};

use nyaterm_automation_runtime::syntax::{
    Diagnostic, DiagnosticSeverity,
    editor::{BUILTINS, EditorAnalysis, KEYWORDS, SemanticKind, analyze as analyze_source},
};
use nyaterm_ui::document_editor::language::{
    DocumentLanguageSupport, SourceAnalysis, SourceCompletion, SourceDiagnostic, SourceHover,
    SourceSpan, SourceStyle,
};

pub(super) fn script_language_support() -> Arc<dyn DocumentLanguageSupport> {
    Arc::new(ScriptLanguage::default())
}

pub(super) fn source_diagnostics(diagnostics: &[Diagnostic]) -> Vec<SourceDiagnostic> {
    diagnostics
        .iter()
        .map(|diagnostic| SourceDiagnostic {
            line: diagnostic.line,
            column: diagnostic.column,
            message: diagnostic.message.clone(),
            warning: diagnostic.severity == DiagnosticSeverity::Warning,
        })
        .collect()
}

#[derive(Default)]
struct ScriptLanguage {
    analysis_cache: Mutex<Option<AnalysisCache>>,
}

struct AnalysisCache {
    source: String,
    analysis: Arc<EditorAnalysis>,
}

impl ScriptLanguage {
    fn analysis_for(&self, source: &str) -> Arc<EditorAnalysis> {
        let mut cache = self
            .analysis_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = cache.as_ref()
            && entry.source == source
        {
            return entry.analysis.clone();
        }
        let analysis = Arc::new(analyze_source(source));
        *cache = Some(AnalysisCache {
            source: source.to_owned(),
            analysis: analysis.clone(),
        });
        analysis
    }
}

impl DocumentLanguageSupport for ScriptLanguage {
    fn analyze(&self, source: &str) -> SourceAnalysis {
        let analysis = self.analysis_for(source);
        let starts: Vec<_> = std::iter::once(0)
            .chain(
                source
                    .bytes()
                    .enumerate()
                    .filter_map(|(i, byte)| (byte == b'\n').then_some(i + 1)),
            )
            .collect();
        SourceAnalysis {
            spans: analysis
                .spans
                .iter()
                .cloned()
                .map(|span| SourceSpan {
                    range: span.range,
                    style: match span.kind {
                        SemanticKind::Keyword => SourceStyle::Keyword,
                        SemanticKind::Builtin => SourceStyle::Function,
                        SemanticKind::String => SourceStyle::String,
                        SemanticKind::Comment => SourceStyle::Comment,
                        SemanticKind::Number => SourceStyle::Number,
                    },
                })
                .collect(),
            folds: analysis
                .fold_ranges
                .iter()
                .cloned()
                .map(|range| {
                    starts
                        .partition_point(|start| *start <= range.start)
                        .saturating_sub(1)
                        ..starts
                            .partition_point(|start| *start < range.end)
                            .saturating_sub(1)
                })
                .collect(),
        }
    }

    fn completions(&self, source: &str, offset: usize) -> Vec<SourceCompletion> {
        let Some(range) = identifier_range(source, offset) else {
            return Vec::new();
        };
        let analysis = self.analysis_for(source);
        if in_text(&analysis, offset.saturating_sub(1))
            || source[..range.start].trim_end().ends_with('.')
        {
            return Vec::new();
        }
        let prefix = &source[range.start..offset];
        BUILTINS
            .iter()
            .filter(|builtin| builtin.name.starts_with(prefix))
            .map(|builtin| SourceCompletion {
                label: builtin.name.into(),
                signature: builtin.signature.into(),
                description: builtin.summary.into(),
                replacement: builtin.name.into(),
                range: range.clone(),
                function: true,
            })
            .chain(
                KEYWORDS
                    .iter()
                    .filter(|keyword| keyword.starts_with(prefix))
                    .map(|keyword| SourceCompletion {
                        label: (*keyword).into(),
                        signature: (*keyword).into(),
                        description: String::new(),
                        replacement: (*keyword).into(),
                        range: range.clone(),
                        function: false,
                    }),
            )
            .collect()
    }

    fn hover(&self, source: &str, offset: usize) -> Option<SourceHover> {
        let range = identifier_range(source, offset)?;
        let analysis = self.analysis_for(source);
        if in_text(&analysis, range.start) || source[..range.start].trim_end().ends_with('.') {
            return None;
        }
        let builtin = BUILTINS
            .iter()
            .find(|builtin| builtin.name == &source[range.clone()])?;
        Some(SourceHover {
            range,
            description: format!("{}\n\n{}", builtin.signature, builtin.summary),
        })
    }
}

fn in_text(analysis: &EditorAnalysis, offset: usize) -> bool {
    analysis.spans.iter().any(|span| {
        matches!(span.kind, SemanticKind::String | SemanticKind::Comment)
            && span.range.contains(&offset)
    })
}

fn identifier_range(source: &str, offset: usize) -> Option<Range<usize>> {
    if offset > source.len() || !source.is_char_boundary(offset) {
        return None;
    }
    let identifier = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let bytes = source.as_bytes();
    let mut start = offset;
    let mut end = offset;
    while start > 0 && identifier(bytes[start - 1]) {
        start -= 1;
    }
    while end < bytes.len() && identifier(bytes[end]) {
        end += 1;
    }
    Some(start..end)
}

#[cfg(test)]
mod tests {
    use super::ScriptLanguage;
    use nyaterm_ui::document_editor::language::DocumentLanguageSupport;

    #[test]
    fn completion_replaces_the_identifier_and_ignores_comments_and_strings() {
        let language = ScriptLanguage::default();
        let items = language.completions("wait_regex", 4);
        let item = items.iter().find(|item| item.label == "wait_any").unwrap();
        assert_eq!(item.range, 0..10);
        for source in ["// wait", "log(\"wait", "log(r\"wait"] {
            assert!(language.completions(source, source.len()).is_empty());
        }
        assert!(language.completions("result.", 7).is_empty());
        assert!(language.completions("result. wait", 12).is_empty());
        assert!(language.hover("// wait", 5).is_none());
        assert!(language.hover("result. wait", 10).is_none());
        assert!(
            language
                .hover("wait(s, \"ready\");", 2)
                .unwrap()
                .description
                .contains("30000")
        );
    }

    #[test]
    fn highlight_folds_are_projected_to_lines_with_unicode_and_crlf() {
        let analysis =
            ScriptLanguage::default().analyze("// 猫\r\nif true {\r\n log(\"🙂\");\r\n}\r\n");
        assert_eq!(analysis.folds, vec![1..3]);
    }
}
