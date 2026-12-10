//! User marks keep their layer priority through matching, wrapping and painting.
use std::collections::HashMap;
use std::hint::black_box;
use std::time::Instant;

use nyaterm_core::keyword_highlight_presets::{
    get_builtin_keyword_rules, merge_keyword_highlight_rules_for_paint,
    overlay_resolved_keyword_highlight_rules,
};
use nyaterm_core::models::KeywordHighlightRule;
use nyaterm_terminal::TerminalScreen;

use crate::keywords::{
    TerminalKeywordHighlightConfig, TerminalKeywordHighlighter,
    compile_terminal_keyword_highlighter, keyword_matches_with_context,
    precompute_terminal_keyword_highlights,
};
use crate::paint::terminal_highlight_spans_with_keyword_ranges_and_options;
use crate::semantic::SemanticContext;

fn rule(id: &str, pattern: &str, color: &str) -> KeywordHighlightRule {
    KeywordHighlightRule {
        id: id.into(),
        patterns: vec![pattern.into()],
        color_dark: color.into(),
        color_light: color.into(),
        bg_color_dark: "#6a2ebf".into(),
        bg_color_light: "#6a2ebf".into(),
        ..Default::default()
    }
}

fn highlighter(
    global: &[KeywordHighlightRule],
    session: &[KeywordHighlightRule],
    builtins: bool,
) -> TerminalKeywordHighlighter {
    let disabled = get_builtin_keyword_rules(true)
        .into_iter()
        .map(|rule| (rule.id, false))
        .collect();
    let enabled = HashMap::new();
    let global = merge_keyword_highlight_rules_for_paint(
        global,
        if builtins { &enabled } else { &disabled },
        true,
    );
    let resolved = overlay_resolved_keyword_highlight_rules(&global, session, true);
    compile_terminal_keyword_highlighter(&resolved, TerminalKeywordHighlightConfig::default())
}

fn colors(line: &str, highlighter: &TerminalKeywordHighlighter) -> Vec<Option<u32>> {
    let mut colors = vec![None; line.len()];
    for found in keyword_matches_with_context(line, highlighter, &SemanticContext::default()) {
        assert!(
            line.is_char_boundary(found.start) && line.is_char_boundary(found.end),
            "match must land on character boundaries"
        );
        for cell in &mut colors[found.start..found.end] {
            assert!(cell.is_none(), "overlapping final ranges");
            *cell = Some(found.color);
        }
    }
    colors
}

#[test]
fn version_suffix_does_not_swallow_session_mark() {
    let line = "coding-copilot-vscode-4.12.39997873-patched.vsix";
    let compiled = highlighter(&[], &[rule("patched", "patched", "#f0e2ff")], true);
    let actual = colors(line, &compiled);
    let start = line.find("patched").unwrap();
    assert!(
        actual[start..start + 7]
            .iter()
            .all(|color| *color == Some(0xf0e2ff))
    );
    let original = colors(line, &highlighter(&[], &[], true));
    assert_eq!(&actual[..start], &original[..start]);
    assert_eq!(&actual[start + 7..], &original[start + 7..]);
}

#[test]
fn a_user_rule_repaints_text_the_program_coloured_itself() {
    // `ls --color` colours a directory blue. A user rule is explicit about the
    // text it wants, so it has to win over that colour, foreground and
    // background alike.
    let compiled = highlighter(&[], &[rule("speed", "speed", "#f0e2ff")], true);
    let palette = nyaterm_ui::theme_palette("github-dark");
    for prefix in ["", "\x1b[32m", "\x1b[1;34m", "\x1b[38;2;12;34;56m"] {
        let mut screen = TerminalScreen::new(80, 1);
        screen.advance(format!("{prefix}io_speed.sh\x1b[0m").as_bytes());
        let snapshot = screen.snapshot();
        let computed = precompute_terminal_keyword_highlights(&snapshot, &compiled, palette, None);
        let row = snapshot.row(0).unwrap();
        let lookup = computed.lookup(0, &snapshot).unwrap();
        let spans = terminal_highlight_spans_with_keyword_ranges_and_options(
            &row.text,
            Some(&row.styled_spans),
            lookup.ranges(),
            &[],
            palette,
            false,
        );
        assert!(
            spans
                .iter()
                .any(|span| span.keyword && span.text.contains("speed")),
            "user rule must repaint {prefix:?}"
        );
        assert!(
            spans.iter().any(|span| span.bg == Some(0x6a2ebf)),
            "user background must survive {prefix:?}"
        );
    }
}

/// Paint a one-row `ls --color` listing and flatten its spans.
fn ls_listing_spans(
    compiled: &TerminalKeywordHighlighter,
    line: &str,
) -> Vec<(String, Option<u32>, Option<u32>, bool)> {
    let palette = nyaterm_ui::theme_palette("github-dark");
    let mut screen = TerminalScreen::new(80, 1);
    screen.advance(line.as_bytes());
    let snapshot = screen.snapshot();
    let computed = precompute_terminal_keyword_highlights(&snapshot, compiled, palette, None);
    let row = snapshot.row(0).unwrap();
    let lookup = computed.lookup(0, &snapshot).unwrap();
    terminal_highlight_spans_with_keyword_ranges_and_options(
        &row.text,
        Some(&row.styled_spans),
        lookup.ranges(),
        &[],
        palette,
        false,
    )
    .into_iter()
    .map(|span| (span.text, span.color, span.bg, span.keyword))
    .collect()
}

const DIRECTORY_LISTING: &str =
    "drwxr-xr-x 2 user user 4096 Nov 30 12:00 \x1b[01;34mDocuments\x1b[0m";

#[test]
fn a_session_rule_colours_a_directory_that_ls_painted_blue() {
    // `ls --color=always` marks the directory name with an explicit ANSI
    // foreground. The role parser only colours the mode and size columns, so
    // the name is left to the user rule.
    let compiled = highlighter(&[], &[rule("docs", "Documents", "#ff2244")], true);
    let spans = ls_listing_spans(&compiled, DIRECTORY_LISTING);
    let name = spans
        .iter()
        .find(|span| span.0 == "Documents")
        .expect("directory name span");
    assert_eq!(name.1, Some(0xff2244));
    assert!(name.3);
}

#[test]
fn a_global_rule_colours_a_directory_that_ls_painted_blue() {
    let compiled = highlighter(&[rule("docs", "Documents", "#ff2244")], &[], true);
    let spans = ls_listing_spans(&compiled, DIRECTORY_LISTING);
    let name = spans
        .iter()
        .find(|span| span.0 == "Documents")
        .expect("directory name span");
    assert_eq!(name.1, Some(0xff2244));
    assert!(name.3);
}

#[test]
fn a_global_rule_repaints_a_special_file_the_program_coloured_itself() {
    // A pipe carries both an explicit foreground and an explicit background.
    // A global rule owns the text it matches, so it replaces both.
    let compiled = highlighter(&[rule("pipe", "fifo", "#ff2244")], &[], true);
    let spans = ls_listing_spans(
        &compiled,
        "prw-r--r-- 1 user user 0 Nov 30 12:00 \x1b[33;40mfifo\x1b[0m",
    );
    let name = spans
        .iter()
        .find(|span| span.0 == "fifo")
        .expect("special file name span");
    assert_eq!(name.1, Some(0xff2244));
    assert_eq!(name.2, Some(0x6a2ebf));
    assert!(name.3);
}

#[test]
fn a_user_rule_may_reuse_a_built_in_id() {
    // Imported and migrated rule sets keep the built-in ids. Such a rule used
    // to be dropped from the user layers, and the built-in entry with the same
    // id then replaced its colour, so the rule painted nothing at all.
    let compiled = highlighter(&[rule("builtin-path", "Documents", "#ff2244")], &[], true);
    let spans = ls_listing_spans(&compiled, DIRECTORY_LISTING);
    let name = spans
        .iter()
        .find(|span| span.0 == "Documents")
        .expect("directory name span");
    assert_eq!(name.1, Some(0xff2244));
    assert!(name.3);
}

#[test]
fn a_user_rule_owns_the_built_in_role_it_shadows() {
    // The path role is the only thing that colours this path. A user rule that
    // took over `builtin-path` owns the token, so it repaints the program's
    // own red even though its patterns do not match the text.
    let compiled = highlighter(
        &[rule("builtin-path", "zzz-never-matches", "#ff2244")],
        &[],
        true,
    );
    let spans = ls_listing_spans(&compiled, "\tmodified:   \x1b[31msrc/main.rs\x1b[0m");
    let path = spans
        .iter()
        .find(|span| span.0 == "src/main.rs")
        .expect("path span");
    assert_eq!(path.1, Some(0xff2244));
    assert!(path.3);
}

#[test]
fn version_suffix_mark_survives_soft_wrap_and_paint() {
    let compiled = highlighter(&[], &[rule("patched", "patched", "#f0e2ff")], true);
    let palette = nyaterm_ui::theme_palette("github-dark");
    let mut screen = TerminalScreen::new(36, 3);
    screen.advance(b"coding-copilot-vscode-4.12.39997873-patched.vsix");
    let snapshot = screen.snapshot();
    let computed = precompute_terminal_keyword_highlights(&snapshot, &compiled, palette, None);
    let mut marked = String::new();
    for index in 0..snapshot.row_count() {
        let row = snapshot.row(index).unwrap();
        let lookup = computed.lookup(index, &snapshot).unwrap();
        let spans = terminal_highlight_spans_with_keyword_ranges_and_options(
            &row.text,
            Some(&row.styled_spans),
            lookup.ranges(),
            &[],
            palette,
            false,
        );
        for span in spans {
            if span.bg == Some(0x6a2ebf) {
                marked.push_str(&span.text);
            }
        }
    }
    assert_eq!(marked, "patched");
}

#[test]
fn session_cuts_earlier_and_longer_global_literal_and_regex() {
    for (global, session) in [("foobar", "foo"), ("foobar", "bar"), ("foo.*", "b.r")] {
        let compiled = highlighter(
            &[rule("global", global, "#00ff00")],
            &[rule("session", session, "#ff0000")],
            false,
        );
        let actual = colors("foobar", &compiled);
        let expected = if session == "foo" {
            vec![
                Some(0xff0000),
                Some(0xff0000),
                Some(0xff0000),
                Some(0x00ff00),
                Some(0x00ff00),
                Some(0x00ff00),
            ]
        } else {
            vec![
                Some(0x00ff00),
                Some(0x00ff00),
                Some(0x00ff00),
                Some(0xff0000),
                Some(0xff0000),
                Some(0xff0000),
            ]
        };
        assert_eq!(actual, expected, "global={global}, session={session}");
    }
}

#[test]
fn same_scope_still_prefers_longest_over_list_order() {
    let compiled = highlighter(
        &[
            rule("first", "foo", "#ff0000"),
            rule("second", "foobar", "#00ff00"),
        ],
        &[],
        false,
    );
    assert_eq!(colors("foobar", &compiled), vec![Some(0x00ff00); 6]);
}

#[test]
fn unicode_user_mark_splits_builtin_string_on_char_boundaries() {
    let line = "value=\"错误中文\"";
    let compiled = highlighter(&[rule("unicode", "中文", "#ff0000")], &[], true);
    let actual = colors(line, &compiled);
    let start = line.find("中文").unwrap();
    assert_eq!(&actual[start..start + "中文".len()], &[Some(0xff0000); 6]);
}

#[test]
fn permission_remainder_keeps_its_original_colors() {
    let line = "-rwxr-xr-x 1 root root 123 Oct 7 21:37 file";
    let original = colors(line, &highlighter(&[], &[], true));
    let compiled = highlighter(&[], &[rule("permission", "rwx", "#123456")], true);
    let actual = colors(line, &compiled);
    assert_eq!(&actual[1..4], &[Some(0x123456); 3]);
    assert_eq!(&actual[4..10], &original[4..10]);
}

#[test]
#[ignore = "timing probe; run separately with --ignored --nocapture"]
fn dense_overlay_timing() {
    let compiled = highlighter(&[], &[rule("dense", "a", "#ff0000")], true);
    for count in [256, 512, 1024, 2048, 4096, 8192] {
        // Bare single digits are deliberately ignored by the built-in number rule.
        let line = "a 12 ".repeat(count);
        let ranges = keyword_matches_with_context(&line, &compiled, &SemanticContext::default());
        assert_eq!(ranges.len(), count * 2, "both layers must actually match");
        let mut samples = Vec::new();
        for _ in 0..7 {
            let started = Instant::now();
            black_box(keyword_matches_with_context(
                black_box(&line),
                &compiled,
                &SemanticContext::default(),
            ));
            samples.push(started.elapsed().as_micros());
        }
        samples.sort_unstable();
        println!(
            "dense,bytes={},matches={},median_us={}",
            line.len(),
            count * 2,
            samples[3]
        );
    }
}
