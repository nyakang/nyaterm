use crate::syntax::editor::{BUILTINS, SemanticKind, analyze};
use crate::syntax::{DiagnosticSeverity, ExprKind, StatementKind, compile};

fn errors(source: &str) -> Vec<crate::syntax::Diagnostic> {
    match compile(source) {
        Ok(_) => panic!("expected a compile error"),
        Err(errors) => errors,
    }
}

#[test]
fn invalid_literal_parameters_fail_before_a_program_can_be_started() {
    for call in [
        "wait_regex(s, \"[\");",
        "wait_regex(s, \"a*\");",
        "wait(s, \"\");",
        "send_key(s, \"ctrl+x\");",
        "sleep(-1);",
        "wait(s, \"ok\", 86400001);",
        "wait_any(s, []);",
    ] {
        let source = format!("let s=attach(\"target\");\nsendln(s,\"already sent\");\n{call}");
        let diagnostics = errors(&source);
        assert!(diagnostics.iter().all(|diagnostic| {
            diagnostic.severity == DiagnosticSeverity::Error && diagnostic.line == 3
        }));
        assert!(
            !diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("already sent"))
        );
    }
}

#[test]
fn static_wait_patterns_are_compiled_into_the_program() {
    let program = compile(
        r#"let s=attach("target");wait_regex(s,r"ready(\d+)");wait_any(s,[text("ok"),regex(r"done")]);"#,
    )
    .unwrap();
    assert!(matches!(
        &program.statements[1].kind,
        StatementKind::Expression(crate::syntax::Expr {
            kind: ExprKind::Call(_, _, Some(_)),
            ..
        })
    ));
    assert!(matches!(
        &program.statements[2].kind,
        StatementKind::Expression(crate::syntax::Expr {
            kind: ExprKind::Call(_, _, Some(_)),
            ..
        })
    ));
}

#[test]
fn literal_limits_use_bytes_and_preserve_inclusive_runtime_boundaries() {
    for text in ["x".repeat(4096), "中".repeat(1365) + "x"] {
        assert!(compile(&format!("text(\"{text}\");")).is_ok());
    }
    for text in ["x".repeat(4097), "中".repeat(1366)] {
        assert!(compile(&format!("text(\"{text}\");")).is_err());
    }
    for milliseconds in ["0", "-0", "86400000", "(86400000)"] {
        assert!(compile(&format!("sleep({milliseconds});")).is_ok());
    }
    for key in crate::builtins::TERMINAL_KEYS {
        assert!(compile(&format!("let s=attach(\"target\");send_key(s,\"{key}\");")).is_ok());
    }
    for (count, valid) in [(0, false), (32, true), (33, false)] {
        let patterns = vec!["text(\"x\")"; count].join(",");
        assert_eq!(
            compile(&format!(
                "let s=attach(\"target\");wait_any(s,[{patterns}]);"
            ))
            .is_ok(),
            valid
        );
    }
}

#[test]
fn caught_parameter_errors_warn_without_downgrading_fatal_or_existing_errors() {
    let program =
        compile(r#"try { regex("["); sleep(-1); } catch error { log(error.kind); }"#).unwrap();
    assert_eq!(program.warnings().len(), 2);
    assert!(
        program
            .warnings()
            .iter()
            .all(|warning| warning.severity == DiagnosticSeverity::Warning)
    );
    for source in [
        r#"try { let s=attach("target");wait_any(s,[]); } catch error {}"#,
        r#"try { sleep("wrong type"); } catch error {}"#,
        r#"try { log(secret("password")); } catch error {}"#,
        r#"try {} catch error { regex("["); }"#,
        r#"try { let task=spawn { regex("["); }; } catch error {}"#,
    ] {
        assert!(compile(source).is_err());
    }
    for source in [
        r#"try { try {} catch inner {regex("[");} } catch outer {}"#,
        r#"let task=spawn {try {regex("[");} catch error {}};"#,
    ] {
        assert_eq!(compile(source).unwrap().warnings().len(), 1);
    }
}

#[test]
fn dynamic_parameters_are_not_evaluated_by_static_checks() {
    for source in [
        r#"let pattern="[";regex(pattern);"#,
        "let timeout=-1;sleep(timeout);",
        "sleep(0-1);",
        r#"let s=attach("target");let key="unknown";send_key(s,key);"#,
        r#"let s=attach("target");let patterns=[];wait_any(s,patterns);"#,
    ] {
        assert!(compile(source).unwrap().warnings().is_empty());
    }
}

#[test]
fn comparison_diagnostics_preserve_catches_and_list_short_circuiting() {
    assert!(compile(r#"let pattern=regex("ok");let equal=pattern==pattern;"#).is_err());
    assert_eq!(
        compile(r#"let pattern=regex("ok");try {let equal=pattern==pattern;} catch error {}"#)
            .unwrap()
            .warnings()
            .len(),
        1
    );
    assert_eq!(
        compile(r#"let equal=[secret("password")]==[];"#)
            .unwrap()
            .warnings()
            .len(),
        1
    );
    assert!(
        compile(r#"let task=spawn {return "ok";};let result=join(task);let equal=result=="ok";"#)
            .unwrap()
            .warnings()
            .is_empty()
    );
}

#[test]
fn warning_capacity_cannot_hide_a_later_blocking_error() {
    let source = "try {sleep(-1);} catch error {}".repeat(120) + "sleep(-1);";
    assert_eq!(errors(&source).len(), 1);
}

#[test]
fn editor_ranges_tolerate_unfinished_unicode_strings_and_comments() {
    let source = "// 中文 {\nlet value = r\"未完成";
    let analysis = analyze(source);
    assert_eq!(analysis.spans.len(), 3);
    assert_eq!(analysis.spans[0].kind, SemanticKind::Comment);
    assert_eq!(analysis.spans[1].kind, SemanticKind::Keyword);
    assert_eq!(analysis.spans[2].kind, SemanticKind::String);
    assert_eq!(&source[analysis.spans[2].range.clone()], "r\"未完成");
    assert!(analysis.fold_ranges.is_empty());
    for span in &analysis.spans {
        assert!(source.is_char_boundary(span.range.start));
        assert!(source.is_char_boundary(span.range.end));
    }
    assert!(
        analyze("\"尾部\\")
            .spans
            .last()
            .is_some_and(|span| span.range.end == "\"尾部\\".len())
    );
}

#[test]
fn editor_recognizes_calls_and_only_complete_multiline_brace_pairs() {
    let source = "let log = 12;\nif true {\n log(\"escaped \\\" }\"); // }\n if false {\n }\n}\n{";
    let analysis = analyze(source);
    assert_eq!(
        analysis
            .spans
            .iter()
            .filter(|span| span.kind == SemanticKind::Builtin)
            .count(),
        1
    );
    assert_eq!(analysis.fold_ranges.len(), 2);
    for range in analysis.fold_ranges {
        assert!(source[range.clone()].starts_with('{'));
        assert!(source[range].ends_with('}'));
    }
    for builtin in BUILTINS {
        let source = format!("{}(", builtin.name);
        assert_eq!(analyze(&source).spans[0].kind, SemanticKind::Builtin);
        assert!(builtin.signature.starts_with(builtin.name));
        assert!(!builtin.summary.is_empty());
    }
}
