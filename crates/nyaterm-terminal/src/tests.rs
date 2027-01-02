use crate::colors::TerminalColorPalette;
use std::sync::{Arc, Weak};

use super::{
    CursorShape, GraphicsProtocol, ScreenLineState, ShellCommandMark, ShellInputLineKind,
    TERMINAL_SNAPSHOT_ROW_CACHE_LIMIT, TerminalOutputDecoder, TerminalScreen,
    TerminalSearchDirection, TerminalSearchQuery, TerminalSearchRangeMode, TerminalSnapshot,
    TerminalSnapshotRowCache, TerminalSnapshotRowCacheEntry, TerminalSnapshotRowCacheKey,
    alternate_scroll_key_bytes, encode_mouse_report, encode_mouse_report_with_modifiers,
    render_row_signature,
};

fn snapshot_text(snapshot: &TerminalSnapshot) -> String {
    snapshot
        .rows()
        .iter()
        .map(|row| row.text.as_str())
        .collect()
}

#[test]
fn flood_metadata_merge_keeps_newer_lane_entry() {
    let mut state = ScreenLineState::default();
    state.metadata.insert(
        7,
        super::LineMetadata {
            timestamp_ms: Some(10),
            revision: Some(1),
            ..Default::default()
        },
    );
    state.flood_metadata.push_back((
        7,
        super::LineMetadata {
            timestamp_ms: Some(20),
            revision: Some(2),
            ..Default::default()
        },
    ));

    state.drain_flood_metadata();

    assert_eq!(state.flood_metadata_len(), 0);
    assert_eq!(state.metadata[&7].timestamp_ms, Some(20));
    assert_eq!(state.metadata[&7].revision, Some(2));
}

#[test]
fn clearing_screen_metadata_drops_both_storage_lanes() {
    let mut state = ScreenLineState::default();
    state.metadata.insert(1, Default::default());
    state.flood_metadata.push_back((2, Default::default()));

    state.clear_metadata();

    assert!(state.metadata.is_empty());
    assert!(state.flood_metadata.is_empty());
}

#[test]
fn scrollback_budget_is_applied_without_a_minimum_that_exceeds_the_cap() {
    let rows = TerminalScreen::scrollback_rows_for_budget_for_columns(1_000_000, 5_000);
    let expected = TerminalScreen::SCROLLBACK_MEMORY_BUDGET
        / (1_000_000 * std::mem::size_of::<alacritty_terminal::term::cell::Cell>());
    assert_eq!(rows, expected.min(5_000));
}

#[test]
fn scrollback_requested_limit_returns_after_wide_terminal_is_narrowed() {
    let mut screen = TerminalScreen::new(10_000, 24);
    assert!(screen.scrollback_limit < 5_000);

    screen.resize(80, 24);

    assert_eq!(screen.scrollback_limit, 5_000);
}

#[test]
fn unwrapped_line_indices_survive_soft_wraps_scroll_and_history_eviction() {
    let mut screen = TerminalScreen::new(4, 3);
    screen.set_scrollback_limit(4);
    screen.advance(b"aaaaBBBB\r\nccccDDDD\r\neeeeFFFF\r\nkeep");
    let before = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    assert!(before.rows().windows(2).any(|pair| {
        pair[1].wrapped && pair[0].unwrapped_line_index == pair[1].unwrapped_line_index
    }));
    screen.advance(b"\r\nnext\r\nlast");
    let after = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    let mut shared = 0;
    for row in after.rows() {
        if let Some(old) = before.rows().iter().find(|old| old.line_id == row.line_id) {
            assert_eq!(row.unwrapped_line_index, old.unwrapped_line_index);
            shared += 1;
        }
    }
    assert!(shared > 0);
    assert!(!after.rows().iter().any(|row| row.text == "aaaa"));
    for pair in after.rows().windows(2) {
        let expected_delta = i64::from(!pair[1].wrapped);
        assert_eq!(
            pair[1].unwrapped_line_index.unwrap() - pair[0].unwrapped_line_index.unwrap(),
            expected_delta,
        );
    }
    let scrolled = screen.viewport_snapshot(2);
    for row in scrolled.rows() {
        let retained = after
            .rows()
            .iter()
            .find(|old| old.line_id == row.line_id)
            .unwrap();
        assert_eq!(row.unwrapped_line_index, retained.unwrapped_line_index);
    }
}

#[test]
fn snapshot_distinguishes_delayed_soft_wraps_from_hard_breaks() {
    let mut screen = TerminalScreen::new(4, 3);
    screen.advance(b"ab  ");
    let pending = screen.snapshot();
    assert!(!pending.row(0).unwrap().wraps_to_next);

    screen.advance(b"X");
    let wrapped = screen.snapshot();
    assert!(wrapped.row(0).unwrap().wraps_to_next);
    assert!(!wrapped.row(0).unwrap().wrapped);
    assert!(wrapped.row(1).unwrap().wrapped);
    assert!(!wrapped.row(1).unwrap().wraps_to_next);
    assert_eq!(pending.row(0).unwrap().cells, wrapped.row(0).unwrap().cells);
    assert_eq!(
        pending.row(0).unwrap().revision,
        wrapped.row(0).unwrap().revision
    );
    assert!(!Arc::ptr_eq(&pending.rows()[0], &wrapped.rows()[0]));

    // Clearing only WRAPLINE must invalidate the row even though rendered cells
    // and their signature stay unchanged.
    screen.advance(b"\x1b[1;4H\x1b[K");
    let hard = screen.snapshot();
    assert!(!hard.row(0).unwrap().wraps_to_next);
    assert_eq!(hard.row(0).unwrap().cells, wrapped.row(0).unwrap().cells);
    assert_eq!(
        hard.row(0).unwrap().signature,
        wrapped.row(0).unwrap().signature
    );
    assert_eq!(
        hard.row(0).unwrap().revision,
        wrapped.row(0).unwrap().revision
    );
    assert!(!Arc::ptr_eq(&hard.rows()[0], &wrapped.rows()[0]));

    let mut screen = TerminalScreen::new(4, 3);
    screen.advance(b"ab  \r\nX");
    let hard = screen.snapshot();
    assert!(!hard.row(0).unwrap().wraps_to_next);
    assert!(!hard.row(1).unwrap().wrapped);
}

#[test]
fn snapshot_keeps_outgoing_wrap_at_scrolled_window_boundary() {
    let mut screen = TerminalScreen::new(4, 2);
    screen.advance(b"zero\r\nab  X\r\nlast");
    let window = screen.viewport_snapshot(2);
    assert_eq!(window.row(1).unwrap().text, "ab");
    assert!(window.row(1).unwrap().wraps_to_next);
    let full = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    assert!(full.row(1).unwrap().wraps_to_next);
    assert!(full.row(2).unwrap().wrapped);
    assert!(Arc::ptr_eq(&window.rows()[1], &full.rows()[1]));
}

#[test]
fn snapshot_recomputes_outgoing_wrap_after_reflow() {
    let mut screen = TerminalScreen::new(4, 3);
    screen.advance(b"abcdef");
    let narrow = screen.snapshot();
    assert!(narrow.row(0).unwrap().wraps_to_next);
    screen.resize(8, 3);
    let wide = screen.snapshot();
    assert_eq!(wide.row(0).unwrap().text, "abcdef");
    assert!(!wide.row(0).unwrap().wraps_to_next);
    screen.resize(4, 3);
    // Shrinking can move the first segment into history to retain the cursor.
    let narrow = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    let first = narrow
        .rows()
        .iter()
        .position(|row| row.text == "abcd")
        .unwrap();
    assert!(narrow.row(first).unwrap().wraps_to_next);
    assert!(narrow.row(first + 1).unwrap().wrapped);
}

#[test]
fn reverse_snapshot_preserves_source_colors_and_sgr_reset_semantics() {
    let mut screen = TerminalScreen::new(16, 2);
    screen.advance(b"\x1b[1;4;31;44mA\x1b[7mB\x1b[27mC\x1b[7mD\x1b[0mE");
    let snapshot = screen.snapshot();
    let row = snapshot.row(0).unwrap();
    for (col, reverse) in [false, true, false, true].into_iter().enumerate() {
        let style = row.cells[col].style;
        assert_eq!(style.fg, Some(1));
        assert_eq!(style.bg, Some(4));
        assert_eq!(style.reverse, reverse);
        assert!(style.bold && style.underline);
        assert_eq!(row.styled_spans[col].style, style);
    }
    assert_eq!(row.cells[4].style, super::CellStyle::default());
}

#[test]
fn snapshot_preserves_styled_trailing_blanks_while_trimming_plain_text() {
    for alternate in [false, true] {
        let mut screen = TerminalScreen::new(24, 3);
        if alternate {
            screen.advance(b"\x1b[?1049h");
        }
        screen.advance(b"\x1b[41mTEXT\x1b[44m                \x1b[0m\r\n");
        let snapshot = screen.snapshot();
        let row = snapshot.row(0).unwrap();
        assert_eq!(row.text, "TEXT");
        assert_eq!(row.styled_spans.len(), 2);
        assert_eq!(row.styled_spans[1].text, "                ");
        assert_eq!(row.styled_spans[1].style.bg, Some(4));
        assert!(row.cells[4..20].iter().all(|cell| cell.style.bg == Some(4)));
        // Erasing the row must invalidate both the cell and compressed paint data.
        screen.advance(b"\x1b[1;1H\x1b[2K");
        let cleared = screen.snapshot();
        assert!(
            cleared
                .row(0)
                .unwrap()
                .cells
                .iter()
                .all(|cell| cell.style.bg.is_none())
        );
    }
}

#[test]
fn snapshot_retains_reverse_and_underlined_blank_spans() {
    let mut screen = TerminalScreen::new(16, 2);
    screen.advance(b"X\x1b[7m    \x1b[0;4m    \x1b[0m");
    let snapshot = screen.snapshot();
    let row = snapshot.row(0).unwrap();
    assert_eq!(row.text, "X");
    assert_eq!(row.styled_spans.len(), 3);
    assert!(row.styled_spans[1].style.reverse);
    assert!(row.styled_spans[2].style.underline);
}

#[test]
fn osc133_input_columns_rebuild_snapshot_without_changing_text_revision() {
    let mut screen = TerminalScreen::new(40, 2);
    screen.advance(b"prompt> input");
    let before = screen.snapshot();
    screen.advance(b"\r\x1b[8C\x1b]133;B\x07");
    let active = screen.snapshot();
    let row = active.row(0).unwrap();
    assert_eq!(row.shell_input_columns, Some((8, 40)));
    assert_eq!(row.revision, before.row(0).unwrap().revision);
    assert_eq!(row.signature, before.row(0).unwrap().signature);
    assert!(!Arc::ptr_eq(&before.rows()[0], &active.rows()[0]));
    screen.advance(b"\x1b[5C\x1b]133;C\x07");
    let submitted = screen.snapshot();
    let row = submitted.row(0).unwrap();
    assert_eq!(row.shell_input_columns, Some((8, 13)));
    assert_eq!(row.shell_input, Some(ShellInputLineKind::Submitted));
    assert!(submitted.shell_input_anchor.is_none());
    assert_eq!(row.revision, before.row(0).unwrap().revision);
    assert!(submitted.rows().iter().all(|row| row.shell_integration));
    screen.advance(b"\r\n\x1b]133;A\x07new> \x1b]133;B\x07next");
    let next = screen.snapshot();
    assert_eq!(next.row(0).unwrap().shell_input_columns, Some((8, 13)));
    assert_eq!(next.row(1).unwrap().shell_input_columns, Some((5, 40)));
}

#[test]
fn active_input_highlight_columns_exclude_hard_line_completion_output() {
    let mut screen = TerminalScreen::new(12, 3);
    screen.advance(b"$ \x1b]133;B\x07abcdefghijklmn");
    let wrapped = screen.snapshot();
    assert_eq!(wrapped.row(0).unwrap().shell_input_columns, Some((2, 12)));
    assert_eq!(wrapped.row(1).unwrap().shell_input_columns, Some((0, 12)));
    assert!(wrapped.row(1).unwrap().wrapped);
    screen.advance(b"\r\nAGENTS.md\r\n.bashrc\r\n--More--");
    let page = screen.snapshot();
    for row in page.rows() {
        // The legacy editing-phase marker stays separate from the proven
        // region used for semantic highlighting.
        assert_eq!(row.shell_input, Some(ShellInputLineKind::Active));
        assert!(row.shell_input_columns.is_none());
    }
    screen.advance(b"\r\x1b[2K$ \x1b]133;B\x07ls ");
    let restored = screen.snapshot();
    assert_eq!(restored.row(2).unwrap().shell_input_columns, Some((2, 12)));
    assert!(
        restored.rows()[..2]
            .iter()
            .all(|row| row.shell_input_columns.is_none())
    );
}

fn search_query(pattern: &str) -> TerminalSearchQuery {
    TerminalSearchQuery {
        pattern: pattern.to_string(),
        regex: false,
        case_sensitive: true,
        whole_word: false,
        direction: TerminalSearchDirection::Forward,
        limit: 100,
    }
}

#[test]
fn synthesized_default_padding_preserves_styles_and_untrimmed_length() {
    for input in [
        "",
        "abc",
        "中A🙂",
        "e\u{301}",
        "abcde1234567",
        "\x1b[31mabc\x1b[0m",
        "abc\x1b[41m  \x1b[0m",
        "\x1b[31mabc\x1b[0m   d",
        "\x1b[4m   \x1b[0m",
        "\x1b]8;;https://example.org\x07link  \x1b]8;;\x07",
    ] {
        let mut screen = TerminalScreen::new(12, 2);
        screen.advance(input.as_bytes());
        let snapshot = screen.snapshot();
        let row = &snapshot.rows()[0];
        let (text, spans, bytes) = super::compress_render_row(&row.cells, row.cells.len());
        assert_eq!(row.text, text);
        assert_eq!(row.styled_spans.as_ref(), spans.as_slice());
        assert_eq!(row.untrimmed_bytes, bytes);
        assert_eq!(row.signature, render_row_signature(&row.cells));
    }
}

#[test]
fn snapshot_byte_metadata_counts_untrimmed_text_and_skips_wide_spacers() {
    use alacritty_terminal::index::{Column, Line};

    let mut screen = TerminalScreen::new(12, 6);
    screen.advance("abc  \r\nA中🙂\r\ne\u{301}\r\n\x1b[41m  \x1b[0m\r\n12345678901中".as_bytes());
    let snapshot = screen.snapshot();
    for (index, row) in snapshot.rows().iter().enumerate() {
        let source = &screen.term.grid()[Line(index as i32)];
        for (col, rendered) in row.cells.iter().enumerate() {
            let cell = &source[Column(col)];
            assert_eq!(rendered.text, super::cell_text(cell));
            assert_eq!(rendered.width, super::render_cell_width(cell));
            assert_eq!(rendered.style, super::cell_style(cell));
        }
        let expected: usize = row
            .cells
            .iter()
            .filter(|c| c.width != 0)
            .map(|c| c.text.len().max(1))
            .sum();
        assert_eq!(row.untrimmed_bytes, expected);
    }
    assert_eq!(snapshot.rows()[0].untrimmed_bytes, 12);
    assert!(snapshot.rows()[1].untrimmed_bytes > 12);
    assert!(snapshot.rows()[2].untrimmed_bytes > 12);
}

#[test]
fn token_regex_grid_coordinates_match_the_original_grid_walker() {
    let mut screen = TerminalScreen::new(20, 6);
    screen.advance(
        concat!(
            "a12 STATUS=200 ٣٤\r\n",
            "x中 status=403 x🙂99\r\n",
            "12345678901234567890123 a1a2\r\n",
            "a 23 Kk ſS abc123\r\n",
            "中文123\r\n",
            "x=22a status=0"
        )
        .as_bytes(),
    );
    for pattern in [
        r"\d+",
        "status=[0-9]+",
        "[a-z]+",
        "a[0-9]{1,2}",
        "中.+",
        "x.+",
        "a+",
        " +",
    ] {
        // A capture around the whole pattern forces the original matcher.
        for (case_sensitive, whole_word) in [(true, false), (false, false), (false, true)] {
            for (direction, limit) in [
                (TerminalSearchDirection::Forward, 100),
                (TerminalSearchDirection::Backward, 3),
            ] {
                let query = TerminalSearchQuery {
                    regex: true,
                    case_sensitive,
                    whole_word,
                    direction,
                    limit,
                    ..search_query(pattern)
                };
                let reference = TerminalSearchQuery {
                    pattern: format!("({pattern})"),
                    ..query.clone()
                };
                for rows in [
                    0..screen.total_rows(),
                    0..2,
                    1..3,
                    3..5,
                    5..screen.total_rows(),
                ] {
                    assert_eq!(
                        screen.search_grid_in_absolute_range(&query, rows.clone()),
                        screen.search_grid_in_absolute_range(&reference, rows.clone()),
                        "{query:?} {rows:?}"
                    );
                    for mode in [
                        TerminalSearchRangeMode::StartsWithin,
                        TerminalSearchRangeMode::Intersects,
                    ] {
                        assert_eq!(
                            screen.search_grid_occurrences_in_absolute_range(
                                &query,
                                rows.clone(),
                                mode
                            ),
                            screen.search_grid_occurrences_in_absolute_range(
                                &reference,
                                rows.clone(),
                                mode
                            ),
                            "{query:?} {rows:?} {mode:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn projected_regex_respects_hard_breaks_next_to_full_width_cells() {
    let mut screen = TerminalScreen::new(6, 5);
    screen.advance("1234中\r\nxabcde\r\n0123文\r\n中7890".as_bytes());
    for pattern in [".+", "中.+", r"\w+", "[a-z]+", "文.+"] {
        let query = TerminalSearchQuery {
            regex: true,
            ..search_query(pattern)
        };
        let grid = TerminalSearchQuery {
            pattern: format!("({pattern})"),
            ..query.clone()
        };
        for rows in [0..2, 0..3, 0..4, 1..4] {
            assert_eq!(
                screen.search_grid_in_absolute_range(&query, rows.clone()),
                screen.search_grid_in_absolute_range(&grid, rows.clone()),
                "{rows:?} {pattern}"
            );
        }
    }
}

#[test]
fn literal_grid_search_matches_escaped_grid_regex_across_fallback_boundaries() {
    let mut screen = TerminalScreen::new(12, 4);
    screen.advance(
        concat!(
            "aAaAa a+a  k\r\nK aa aa  a+a\r\n12345678901a+a\r\n",
            "中aAa 文🙂A\r\na\u{301}a a+a\r\n",
            "a中a aÉa  a+a xx\r\n",
            "aAa \u{017f} Kk\r\n",
            "12345678901中aa\r\n",
        )
        .as_bytes(),
    );
    for pattern in [
        "aa", "a", "a+a", "  ", "k", "s", "a ", " a", "a  k", "no-hit", "中", "中a", "a中a",
        "文🙂", "🙂A", "Éa", "é", "中aa",
    ] {
        for (case_sensitive, whole_word) in [(true, false), (false, false), (false, true)] {
            for (direction, limit) in [
                (TerminalSearchDirection::Forward, 100),
                (TerminalSearchDirection::Backward, 3),
            ] {
                let query = TerminalSearchQuery {
                    case_sensitive,
                    whole_word,
                    direction,
                    limit,
                    ..search_query(pattern)
                };
                let reference = TerminalSearchQuery {
                    pattern: regex::escape(pattern),
                    regex: true,
                    ..query.clone()
                };
                for rows in [
                    0..screen.total_rows(),
                    0..2,
                    1..3,
                    3..screen.total_rows(),
                    4..7,
                    7..9,
                ] {
                    assert_eq!(
                        screen.search_grid_in_absolute_range(&query, rows.clone()),
                        screen.search_grid_in_absolute_range(&reference, rows.clone()),
                        "{query:?} {rows:?}"
                    );
                    for mode in [
                        TerminalSearchRangeMode::StartsWithin,
                        TerminalSearchRangeMode::Intersects,
                    ] {
                        assert_eq!(
                            screen.search_grid_occurrences_in_absolute_range(
                                &query,
                                rows.clone(),
                                mode
                            ),
                            screen.search_grid_occurrences_in_absolute_range(
                                &reference,
                                rows.clone(),
                                mode
                            ),
                            "{query:?} {rows:?} {mode:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn unicode_grid_literals_map_both_columns_across_soft_wraps() {
    let mut screen = TerminalScreen::new(8, 5);
    screen.advance("a文b🙂服务a\r\nx中文\r\ny服务A".as_bytes());
    for text in [
        "文b🙂", "服务", "务A", "x中", "中文", "文 ", " 服务", "🙂服",
    ] {
        let query = search_query(text);
        let regex = TerminalSearchQuery {
            regex: true,
            ..query.clone()
        };
        for range in [0..5, 0..1, 1..3] {
            for mode in [
                TerminalSearchRangeMode::Intersects,
                TerminalSearchRangeMode::StartsWithin,
            ] {
                assert_eq!(
                    screen.search_grid_occurrences_in_absolute_range(&query, range.clone(), mode),
                    screen.search_grid_occurrences_in_absolute_range(&regex, range.clone(), mode),
                    "{text} {range:?} {mode:?}",
                );
            }
        }
    }
}

#[test]
fn mixed_literal_search_preserves_wide_and_wrapped_cell_coordinates() {
    // Vary the position of hard boundaries relative to a wide glyph. In
    // particular, a wide glyph can fill the margin or wrap with a spacer.
    for cols in 5..=13 {
        let mut screen = TerminalScreen::new(cols, 5);
        screen.set_scrollback_limit(500);
        for prefix in 0..cols {
            screen.advance(
                format!(
                    "{}服务A中🦀a\r\n中文aA服务\r\n",
                    "a".repeat(prefix as usize)
                )
                .as_bytes(),
            );
        }
        for text in [
            "服务", "务A", "中文", "a中", "a服", "中🦀", "🦀a", "A", "aA", " a", "  ", "a ", "务中",
        ] {
            for case_sensitive in [false, true] {
                let literal = TerminalSearchQuery {
                    case_sensitive,
                    limit: 500,
                    ..search_query(text)
                };
                let regex = TerminalSearchQuery {
                    regex: true,
                    ..literal.clone()
                };
                for rows in [0..screen.total_rows(), 1..4, 2..7] {
                    assert_eq!(
                        screen.search_grid_in_absolute_range(&literal, rows.clone()),
                        screen.search_grid_in_absolute_range(&regex, rows.clone()),
                        "{cols} {rows:?} {literal:?}",
                    );
                }
            }
        }
    }
}

#[test]
fn long_wrap_restarts_at_logical_line_without_losing_or_duplicating_hits() {
    let mut screen = TerminalScreen::new(80, 4);
    screen.set_scrollback_limit(500);
    screen.advance(format!("hit\r\nhit{}hit", "x".repeat(20_000)).as_bytes());
    let query = search_query("hit");
    let reference = TerminalSearchQuery {
        regex: true,
        ..query.clone()
    };
    let hits = screen.search_grid(&query).unwrap();
    assert_eq!(hits.len(), 3);
    assert_eq!(hits, screen.search_grid(&reference).unwrap());
}

#[test]
fn find_preserves_padding_and_whitespace_only_queries() {
    let mut screen = TerminalScreen::new(25, 2);
    screen.advance(b"x needle x  z");
    for (text, start, end) in [(" needle ", 1, 9), ("  ", 10, 12)] {
        let hits = screen
            .search_grid_occurrences_in_absolute_range(
                &search_query(text),
                0..1,
                TerminalSearchRangeMode::StartsWithin,
            )
            .unwrap();
        assert!(
            hits.iter()
                .any(|hit| hit.segments[0].start_col == start && hit.segments[0].end_col == end)
        );
    }
}

#[test]
fn grid_search_returns_absolute_buffer_rows_without_flattening() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"alpha\r\nbeta\r\nneedle-one\r\nneedle-two");

    let matches = screen.search_grid(&search_query("needle")).unwrap();

    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0].line_index, 2);
    assert_eq!(matches[0].start_col, 0);
    assert_eq!(matches[0].end_col, 6);
    assert_eq!(matches[1].line_index, 3);
}

#[test]
fn grid_search_can_limit_work_and_results_to_visible_absolute_rows() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"needle-zero\r\nplain\r\nneedle-two\r\nneedle-three");

    let matches = screen
        .search_grid_in_absolute_range(&search_query("needle"), 2..4)
        .unwrap();

    assert_eq!(
        matches
            .iter()
            .map(|m| (m.line_index, m.start_col, m.end_col))
            .collect::<Vec<_>>(),
        vec![(2, 0, 6), (3, 0, 6)]
    );
}

#[test]
fn grid_search_honors_case_and_whole_word_flags() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"cat scatter CAT cat_ cat");

    let mut query = search_query("cat");
    query.case_sensitive = false;
    query.whole_word = true;
    let matches = screen.search_grid(&query).unwrap();

    assert_eq!(
        matches
            .iter()
            .map(|m| (m.line_index, m.start_col, m.end_col))
            .collect::<Vec<_>>(),
        vec![(0, 0, 3), (0, 12, 15), (0, 21, 24)]
    );
}

#[test]
fn grid_search_splits_soft_wrapped_match_into_row_segments() {
    let mut screen = TerminalScreen::new(5, 3);
    screen.advance(b"abcde12345");

    let matches = screen.search_grid(&search_query("de12")).unwrap();

    assert_eq!(
        matches
            .iter()
            .map(|m| (m.line_index, m.start_col, m.end_col))
            .collect::<Vec<_>>(),
        vec![(0, 3, 5), (1, 0, 2)]
    );
}

#[test]
fn occurrence_search_groups_soft_wrapped_segments_and_respects_range_mode() {
    let mut screen = TerminalScreen::new(5, 3);
    screen.advance(b"abcde12345");
    let query = search_query("de12");

    let starts = screen
        .search_grid_occurrences_in_absolute_range(
            &query,
            1..2,
            TerminalSearchRangeMode::StartsWithin,
        )
        .unwrap();
    assert!(starts.is_empty());
    let intersects = screen
        .search_grid_occurrences_in_absolute_range(
            &query,
            1..2,
            TerminalSearchRangeMode::Intersects,
        )
        .unwrap();
    assert_eq!(intersects.len(), 1);
    assert_eq!(
        intersects[0]
            .segments
            .iter()
            .map(|segment| (segment.line_index, segment.start_col, segment.end_col,))
            .collect::<Vec<_>>(),
        vec![(0, 3, 5), (1, 0, 2)]
    );
}

#[test]
fn occurrence_search_preserves_regex_and_wide_cell_positions_across_wrap() {
    let mut screen = TerminalScreen::new(5, 3);
    screen.advance("猫abcz".as_bytes());
    let mut query = search_query("猫.*z");
    query.regex = true;

    let matches = screen
        .search_grid_occurrences_in_absolute_range(
            &query,
            0..1,
            TerminalSearchRangeMode::StartsWithin,
        )
        .unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(
        matches[0]
            .segments
            .iter()
            .map(|segment| (segment.line_index, segment.start_col, segment.end_col,))
            .collect::<Vec<_>>(),
        vec![(0, 0, 5), (1, 0, 1)]
    );
}

#[test]
fn occurrence_search_limit_counts_logical_matches() {
    let mut screen = TerminalScreen::new(5, 3);
    screen.advance(b"abcde12345\r\nabcde12345");
    let mut query = search_query("de12");
    query.limit = 1;

    let matches = screen
        .search_grid_occurrences_in_absolute_range(
            &query,
            0..screen.total_rows(),
            TerminalSearchRangeMode::StartsWithin,
        )
        .unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].segments.len(), 2);
}

#[test]
fn occurrence_search_honors_case_whole_word_and_invalid_regex() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"cat scatter CAT cat_");
    let mut query = search_query("cat");
    query.case_sensitive = false;
    query.whole_word = true;
    let matches = screen
        .search_grid_occurrences_in_absolute_range(
            &query,
            0..screen.total_rows(),
            TerminalSearchRangeMode::StartsWithin,
        )
        .unwrap();
    assert_eq!(matches.len(), 2);
    query.regex = true;
    query.pattern = "[".to_string();
    assert!(
        screen
            .search_grid_occurrences_in_absolute_range(
                &query,
                0..screen.total_rows(),
                TerminalSearchRangeMode::StartsWithin,
            )
            .is_err()
    );
}

#[test]
fn occurrence_search_follows_reflow_and_scrollback_eviction() {
    let mut screen = TerminalScreen::new(5, 3);
    screen.set_scrollback_limit(3);
    let output = format!("de123\r\n{}needle", "plain\r\n".repeat(10));
    screen.advance(output.as_bytes());
    let query = search_query("de123");
    assert!(
        screen
            .search_grid_occurrences_in_absolute_range(
                &query,
                0..screen.total_rows(),
                TerminalSearchRangeMode::StartsWithin,
            )
            .unwrap()
            .is_empty()
    );

    let query = search_query("needle");
    screen.resize(10, 3);
    let matches = screen
        .search_grid_occurrences_in_absolute_range(
            &query,
            0..screen.total_rows(),
            TerminalSearchRangeMode::StartsWithin,
        )
        .unwrap();
    assert_eq!(matches.len(), 1);
    assert!(matches[0].segments[0].line_index < screen.total_rows());
}

#[test]
fn occurrence_search_uses_current_alternate_screen() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"primary");
    let query = search_query("primary");
    screen.advance(b"\x1b[?1049halt-only");
    assert!(
        screen
            .search_grid_occurrences_in_absolute_range(
                &query,
                0..screen.total_rows(),
                TerminalSearchRangeMode::StartsWithin,
            )
            .unwrap()
            .is_empty()
    );
    screen.advance(b"\x1b[?1049l");
    assert_eq!(
        screen
            .search_grid_occurrences_in_absolute_range(
                &query,
                0..screen.total_rows(),
                TerminalSearchRangeMode::StartsWithin,
            )
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn osc7_sets_cwd() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"\x1b]7;file://host/home/user/proj\x07");
    assert_eq!(screen.take_cwd().as_deref(), Some("/home/user/proj"));
    assert_eq!(screen.cwd(), Some("/home/user/proj"));
    assert!(screen.take_cwd().is_none());
}

#[test]
fn windows_directory_reports_are_literal_fragmented_cwd_effects_only() {
    let mut screen = TerminalScreen::new(40, 3);
    let input = "\x1b]9;9;\"D:\\中文 空格;100% ! \\\"\x1b\\";
    for byte in input.as_bytes() {
        screen.advance(&[*byte]);
    }
    assert_eq!(
        screen.take_effects().cwd.as_deref(),
        Some("D:\\中文 空格;100% ! \\")
    );
    assert!(screen.take_effects().cwd.is_none());
    screen.advance(b"\x1b]9;9;relative\x07\x1b]9;notification\x07\x1b]9;9;C:\\x\ny\x07");
    assert!(screen.take_effects().cwd.is_none());
    assert_eq!(screen.cwd(), Some("D:\\中文 空格;100% ! \\"));
}

#[test]
fn take_effects_consumes_cwd_edge() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"\x1b]7;file://host/home/user/proj\x07");

    let effects = screen.take_effects();
    assert_eq!(effects.cwd.as_deref(), Some("/home/user/proj"));
    assert!(screen.take_effects().cwd.is_none());
    assert!(screen.take_cwd().is_none());
    assert_eq!(screen.cwd(), Some("/home/user/proj"));
}

#[test]
fn osc133_shell_integration_marks() {
    let mut screen = TerminalScreen::new(40, 3);
    assert!(!screen.shell_integration_enabled());
    screen.advance(b"\x1b]133;A\x07");
    assert!(screen.shell_integration_enabled());
    screen.advance(b"\x1b]133;C\x07");
    assert!(screen.command_running());
    let (started, finished) = screen.take_shell_command_edges();
    assert!(started);
    assert!(!finished);
    screen.advance(b"\x1b]133;D;0\x07");
    assert!(!screen.command_running());
    let (started, finished) = screen.take_shell_command_edges();
    assert!(!started);
    assert!(finished);
}

#[test]
fn take_effects_consumes_shell_command_edges() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"\x1b]133;C\x07");

    let effects = screen.take_effects();
    assert!(effects.shell_command_started);
    assert!(!effects.shell_command_finished);
    assert_eq!(screen.take_shell_command_edges(), (false, false));

    let effects = screen.take_effects();
    assert!(!effects.shell_command_started);
    assert!(!effects.shell_command_finished);

    screen.advance(b"\x1b]133;D;0\x07");
    let effects = screen.take_effects();
    assert!(!effects.shell_command_started);
    assert!(effects.shell_command_finished);
    assert_eq!(screen.take_shell_command_edges(), (false, false));
}

#[test]
fn command_marks_appear_in_snapshot() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"prompt\x1b]133;A\x07");
    screen.advance(b"\x1b]133;C\x07out\n");
    screen.advance(b"\x1b]133;D;0\x07");
    let snap = screen.snapshot();
    let mut marks = snap.rows().iter().map(|row| row.command_mark);
    assert!(
        marks.clone().any(|m| {
            matches!(
                m,
                Some(
                    ShellCommandMark::Prompt
                        | ShellCommandMark::Output
                        | ShellCommandMark::Finished { .. }
                )
            )
        }),
        "marks={:?}",
        snap.rows()
            .iter()
            .map(|row| row.command_mark)
            .collect::<Vec<_>>()
    );
    assert!(
        marks.any(|m| { matches!(m, Some(ShellCommandMark::Finished { exit_code: Some(0) })) }),
        "expected Finished with exit 0, marks={:?}",
        snap.rows()
            .iter()
            .map(|row| row.command_mark)
            .collect::<Vec<_>>()
    );
}

#[test]
fn command_mark_finished_carries_exit_code() {
    let mut screen = TerminalScreen::new(40, 6);
    screen.advance(b"\x1b]133;D;1\x07");
    let snap = screen.snapshot();
    assert!(
        snap.rows()
            .iter()
            .map(|row| row.command_mark)
            .any(|m| { matches!(m, Some(ShellCommandMark::Finished { exit_code: Some(1) })) }),
        "marks={:?}",
        snap.rows()
            .iter()
            .map(|row| row.command_mark)
            .collect::<Vec<_>>()
    );
    screen.advance(b"\x1b]133;D;0\x07");
    let snap = screen.snapshot();
    assert!(
        snap.rows()
            .iter()
            .map(|row| row.command_mark)
            .any(|m| { matches!(m, Some(ShellCommandMark::Finished { exit_code: Some(0) })) }),
        "marks={:?}",
        snap.rows()
            .iter()
            .map(|row| row.command_mark)
            .collect::<Vec<_>>()
    );
}

#[test]
fn shell_input_stripes_split_at_osc_boundaries_before_following_output() {
    let mut screen = TerminalScreen::new(40, 5);
    screen.advance(b"$ \x1b]133;B\x07echo hi\r\n\x1b]133;C\x07output line 1\r\noutput line 2");
    let snapshot = screen.snapshot();
    let input_rows = snapshot
        .rows()
        .iter()
        .filter(|row| row.shell_input == Some(ShellInputLineKind::Submitted))
        .collect::<Vec<_>>();
    assert_eq!(input_rows.len(), 1, "rows={:?}", snapshot.rows());
    assert!(input_rows[0].text.contains("echo hi"));
    assert!(
        snapshot
            .rows()
            .iter()
            .filter(|row| row.text.contains("output"))
            .all(|row| row.shell_input.is_none())
    );
}

#[test]
fn shell_input_stripes_support_cross_chunk_osc_and_active_multiline_input() {
    let mut screen = TerminalScreen::new(12, 5);
    screen.advance(b"prompt ]133;B");
    screen.advance(b"\x07one two three\r\nfour");
    let active = screen
        .snapshot()
        .rows()
        .iter()
        .filter(|row| row.shell_input == Some(ShellInputLineKind::Active))
        .count();
    assert!(active >= 2, "expected multiline active input");
    screen.advance(b"\x1b]133;C\x07result");
    let snapshot = screen.snapshot();
    assert!(
        snapshot
            .rows()
            .iter()
            .any(|row| row.shell_input == Some(ShellInputLineKind::Submitted))
    );
    assert!(
        snapshot
            .rows()
            .iter()
            .filter(|row| row.text.contains("result"))
            .all(|row| row.shell_input != Some(ShellInputLineKind::Active))
    );
}

#[test]
fn shell_input_c_at_next_row_zero_excludes_output_row_and_633_is_compatible() {
    let mut screen = TerminalScreen::new(30, 4);
    screen.advance(b"prompt ]633;B\x07command\r\n\x1b]633;C\x07output");
    let snapshot = screen.snapshot();
    assert!(
        snapshot
            .rows()
            .iter()
            .any(|row| row.text.contains("command")
                && row.shell_input == Some(ShellInputLineKind::Submitted))
    );
    assert!(
        snapshot
            .rows()
            .iter()
            .filter(|row| row.text.contains("output"))
            .all(|row| row.shell_input.is_none())
    );
}

#[test]
fn shell_input_ids_change_after_reset_and_alternate_screen_does_not_mark_rows() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"p ]133;B\x07input");
    let before = screen
        .snapshot()
        .rows()
        .iter()
        .find(|row| row.text.contains("input"))
        .and_then(|row| row.line_id);
    assert!(before.is_some());
    screen.advance(b"\x1b[?1049h\x1b]133;B\x07alternate\x1b[?1049l\x1b[2J");
    assert!(
        screen
            .snapshot()
            .rows()
            .iter()
            .filter(|row| row.text.contains("alternate"))
            .all(|row| row.shell_input.is_none())
    );
    screen.clear();
    let after = screen.snapshot().rows().iter().find_map(|row| row.line_id);
    assert!(after.is_none() || after != before);
}

#[test]
fn shell_input_commit_is_bounded_to_retained_scrollback() {
    let mut screen = TerminalScreen::new(12, 3);
    screen.set_scrollback_limit(5);
    screen.advance(b"prompt \x1b]133;B\x07input");
    for line in 0..100 {
        screen.advance(format!("\r\nline-{line}").as_bytes());
    }
    screen.advance(b"\x1b]133;C\x07");

    assert!(screen.last_shell_input_commit_count <= screen.total_rows());
    assert!(screen.primary_lines.metadata.len() <= screen.total_rows());
}

fn submitted_shell_commands() -> TerminalScreen {
    let mut screen = TerminalScreen::new(24, 8);
    for command in ["echo 1", "echo 2", "echo 3", "echo 4"] {
        screen.advance(
            format!("\x1b]133;A\x07$ \x1b]133;B\x07{command}\r\n\x1b]133;C\x07\x1b]133;D;0\x07")
                .as_bytes(),
        );
    }
    screen
}

#[test]
fn ansi_erase_removes_submitted_shell_input_from_erased_rows() {
    for (erase, erased, retained) in [
        ("\x1b[H\x1b[J", vec![0, 1, 2, 3], vec![]),
        ("\x1b[2;1H\x1b[0J", vec![1, 2, 3], vec![0]),
        ("\x1b[3;24H\x1b[1J", vec![0, 1, 2], vec![3]),
        ("\x1b[2;4H\x1b[2K", vec![1], vec![0, 2, 3]),
        ("\x1b[2;1H\x1b[0K", vec![1], vec![0, 2, 3]),
        ("\x1b[2;24H\x1b[1K", vec![1], vec![0, 2, 3]),
    ] {
        let mut screen = submitted_shell_commands();
        // Keep the old snapshot alive to exercise row-cache invalidation.
        let before = screen.snapshot();
        for row in &before.rows()[..4] {
            assert_eq!(row.shell_input, Some(ShellInputLineKind::Submitted));
        }
        screen.advance(erase.as_bytes());
        let after = screen.snapshot();
        for index in erased {
            let row = after.row(index).unwrap();
            assert!(row.text.is_empty(), "{erase:?}, row {index}");
            assert_eq!(row.shell_input, None, "{erase:?}, row {index}");
            assert_eq!(row.shell_input_columns, None);
            assert_eq!(row.line_id, before.row(index).unwrap().line_id);
            assert!(!Arc::ptr_eq(&after.rows()[index], &before.rows()[index]));
        }
        for index in retained {
            assert_eq!(after.row(index), before.row(index), "{erase:?}");
        }
    }
}

#[test]
fn ansi_partial_erase_checks_input_columns_instead_of_prompt_or_output() {
    for osc in [133, 633] {
        for (erase, input_remains) in [
            ("\x1b[1;6H\x1b[0K", true),
            ("\x1b[1;5H\x1b[1K", true),
            ("\x1b[1;3H\x1b[0K", false), // Only the prompt remains.
            ("\x1b[1;8H\x1b[1K", false), // Only command output remains.
            ("\x1b[1;6H\x1b[0J", true),
            ("\x1b[1;5H\x1b[1J", true),
            ("\x1b[1;3H\x1b[0J", false),
            ("\x1b[1;8H\x1b[1J", false),
        ] {
            let mut screen = TerminalScreen::new(24, 3);
            screen.advance(format!("$ \x1b]{osc};B\x07abcdef\x1b]{osc};C\x07OUTPUT").as_bytes());
            let before = screen.snapshot();
            assert_eq!(before.row(0).unwrap().shell_input_columns, Some((2, 8)));
            screen.advance(erase.as_bytes());
            let after = screen.snapshot();
            let row = after.row(0).unwrap();
            assert!(!row.text.is_empty());
            assert_eq!(
                row.shell_input,
                input_remains.then_some(ShellInputLineKind::Submitted),
                "OSC {osc}, {erase:?}"
            );
            assert_eq!(row.line_id, before.row(0).unwrap().line_id);
        }
    }
}

#[test]
fn ansi_erase_keeps_current_active_input_even_when_empty() {
    for osc in [133, 633] {
        for erase in ["\x1b[0K", "\x1b[1K", "\x1b[2K", "\x1b[0J", "\x1b[1J"] {
            let mut screen = submitted_shell_commands();
            screen.advance(format!("$ \x1b]{osc};B\x07draft").as_bytes());
            let before = screen.snapshot();
            screen.advance(format!("\r{erase}").as_bytes());
            let after = screen.snapshot();
            assert_eq!(
                after.row(4).unwrap().shell_input,
                Some(ShellInputLineKind::Active)
            );
            assert_eq!(after.shell_input_anchor, before.shell_input_anchor);
        }
    }
}

#[test]
fn ansi_full_screen_erase_does_not_restore_submitted_input() {
    for erase in ["\x1b[2J", "\x1b[2J\x1b[3J"] {
        let mut screen = submitted_shell_commands();
        screen.advance(erase.as_bytes());
        let snapshot = screen.snapshot();
        assert!(snapshot.rows().iter().all(|row| row.shell_input.is_none()));
        screen.advance(b"\x1b[?1049hfull screen\x1b[?1049l");
        assert!(
            screen
                .snapshot()
                .rows()
                .iter()
                .all(|row| row.shell_input.is_none())
        );
    }
}

#[test]
fn ansi_erase_handles_styled_blanks_wide_input_and_split_sequences() {
    for input in ["abcdef", "中文e\u{301}", " \u{301}"] {
        for chunk_size in [1, 2, 64] {
            let mut screen = TerminalScreen::new(24, 3);
            screen.advance(format!("$ \x1b]133;B\x07{input}\x1b]133;C\x07").as_bytes());
            assert_eq!(
                screen.snapshot().row(0).unwrap().shell_input,
                Some(ShellInputLineKind::Submitted)
            );
            for chunk in b"\x1b[1;3H\x1b[44m\x1b[0K".chunks(chunk_size) {
                screen.advance(chunk);
            }
            let snapshot = screen.snapshot();
            let row = snapshot.row(0).unwrap();
            assert_eq!(row.text, "$");
            assert_eq!(row.shell_input, None);
            assert!(row.cells[2..].iter().all(|cell| cell.style.bg == Some(4)));
        }
    }
}

#[test]
fn ansi_erase_without_shell_integration_does_not_classify_rows() {
    let mut screen = TerminalScreen::new(24, 3);
    screen.advance(b"plain\r\nterminal\x1b[H\x1b[J");
    assert!(
        screen
            .snapshot()
            .rows()
            .iter()
            .all(|row| row.shell_input.is_none() && !row.shell_integration)
    );
}

#[test]
fn alternate_screen_restores_active_primary_input_without_inheriting_it() {
    let mut screen = submitted_shell_commands();
    screen.advance(b"$ \x1b]133;B\x07draft");
    let before = screen.snapshot();
    screen.advance(b"\x1b[?1049h\x1b[H\x1b[2Jalternate");
    assert!(screen.alternate_screen());
    assert!(
        screen
            .snapshot()
            .rows()
            .iter()
            .all(|row| row.shell_input.is_none())
    );
    screen.advance(b"\x1b[?1049l");
    let after = screen.snapshot();
    for index in 0..5 {
        assert_eq!(
            after.row(index).unwrap().shell_input,
            before.row(index).unwrap().shell_input
        );
        assert_eq!(
            after.row(index).unwrap().text,
            before.row(index).unwrap().text
        );
        assert_eq!(
            after.row(index).unwrap().line_id,
            before.row(index).unwrap().line_id
        );
    }
    assert_eq!(
        after.row(4).unwrap().shell_input,
        Some(ShellInputLineKind::Active)
    );
}

#[test]
fn ansi_erase_and_alternate_screen_preserve_only_valid_primary_input() {
    for erase in ["", "\x1b[2;1H\x1b[2K"] {
        for single_chunk in [false, true] {
            let mut screen = submitted_shell_commands();
            let before = screen.snapshot();
            let enter = "\x1b[?1049h\x1b[H\x1b[2J\x1b]133;B\x07alternate";
            let leave = "\x1b[?1049l";
            // Clear a primary command before the switch, including in a single read.
            if single_chunk {
                screen.advance(format!("{erase}{enter}{leave}").as_bytes());
            } else {
                screen.advance(erase.as_bytes());
                screen.advance(enter.as_bytes());
                let alternate = screen.snapshot();
                assert!(alternate.rows().iter().all(|row| row.shell_input.is_none()));
                screen.advance(leave.as_bytes());
            }
            let after = screen.snapshot();
            assert_eq!(
                after.row(1).unwrap().shell_input,
                erase.is_empty().then_some(ShellInputLineKind::Submitted)
            );
            for index in [0, 2, 3] {
                assert_eq!(after.row(index), before.row(index));
            }
        }
    }
}

#[test]
fn ansi_erase_preserves_wrapped_multiline_history_through_scroll_and_resize() {
    let mut screen = TerminalScreen::new(12, 6);
    screen.advance(b"$ \x1b]133;B\x07abcdefghijklmn\r\nsecond\r\n\x1b]133;C\x07");
    let before = screen.snapshot();
    for row in &before.rows()[..3] {
        assert_eq!(row.shell_input, Some(ShellInputLineKind::Submitted));
    }
    screen.advance(b"\x1b[2;1H\x1b[2K\x1b[6;1H\r\noutput\r\nmore");
    let history = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    assert_eq!(
        history.row(0).unwrap().shell_input,
        Some(ShellInputLineKind::Submitted)
    );
    assert_eq!(history.row(1).unwrap().shell_input, None);
    assert_eq!(
        history.row(2).unwrap().shell_input,
        Some(ShellInputLineKind::Submitted)
    );
    for index in 0..3 {
        assert_eq!(
            history.row(index).unwrap().line_id,
            before.row(index).unwrap().line_id
        );
    }
    // Width reflow deliberately invalidates uncertain semantic coordinates.
    screen.resize(8, 8);
    let reflowed = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    assert!(reflowed.rows().iter().all(|row| row.shell_input.is_none()));
}

#[test]
fn active_shell_input_range_is_clamped_or_closed_with_retained_rows() {
    let mut partially_retained = ScreenLineState {
        logical_origin: 10,
        active_input_start: Some(5),
        active_input_end: Some(12),
        ..ScreenLineState::default()
    };
    partially_retained.retain_physical_range(
        alacritty_terminal::index::Line(-2),
        alacritty_terminal::index::Line(2),
    );
    assert_eq!(partially_retained.active_input_start, Some(8));
    assert_eq!(partially_retained.active_input_end, Some(12));

    let mut evicted = ScreenLineState {
        logical_origin: 10,
        active_input_start: Some(1),
        active_input_end: Some(7),
        ..ScreenLineState::default()
    };
    evicted.retain_physical_range(
        alacritty_terminal::index::Line(-2),
        alacritty_terminal::index::Line(2),
    );
    assert_eq!(evicted.active_input_start, None);
    assert_eq!(evicted.active_input_end, None);

    let mut malformed = ScreenLineState {
        logical_origin: 10,
        active_input_start: Some(12),
        active_input_end: Some(8),
        ..ScreenLineState::default()
    };
    malformed.retain_physical_range(
        alacritty_terminal::index::Line(-2),
        alacritty_terminal::index::Line(2),
    );
    assert_eq!(malformed.active_input_start, None);
    assert_eq!(malformed.active_input_end, None);
}

#[test]
fn width_reflow_closes_active_shell_input_and_invalidates_line_ids() {
    let mut screen = TerminalScreen::new(12, 3);
    screen.advance(b"prompt \x1b]133;B\x07one two three");
    let before_ids = screen
        .snapshot()
        .rows()
        .iter()
        .filter_map(|row| row.line_id)
        .collect::<Vec<_>>();

    screen.resize(6, 4);
    let reflowed = screen.snapshot();

    assert!(reflowed.rows().iter().all(|row| row.shell_input.is_none()));
    assert!(
        reflowed
            .rows()
            .iter()
            .filter_map(|row| row.line_id)
            .all(|line_id| !before_ids.contains(&line_id))
    );
}

#[test]
fn osc8_hyperlink_spans() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"\x1b]8;;https://example.com\x07click\x1b]8;;\x07 plain");
    let snap = screen.viewport_snapshot(0);
    let spans = &snap.row(0).expect("first row").hyperlinks;
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].uri, "https://example.com");
    assert_eq!(spans[0].start_col, 0);
    assert_eq!(spans[0].end_col, 4);
    let first_link = snap
        .cell(0, 0)
        .and_then(|cell| cell.hyperlink.as_ref())
        .expect("first link cell");
    let second_link = snap
        .cell(0, 1)
        .and_then(|cell| cell.hyperlink.as_ref())
        .expect("second link cell");
    assert!(Arc::ptr_eq(first_link, second_link));
}

#[test]
fn ubuntu_motd_links_survive_resize_without_row_overwrite() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.advance(
        concat!(
            "Welcome to Ubuntu 24.04.4 LTS (GNU/Linux 6.8.0-107-generic x86_64)\r\n",
            "\r\n",
            " * Documentation:  \x1b]8;;https://help.ubuntu.com\x07https://help.ubuntu.com\x1b]8;;\x07\r\n",
            " * Management:     \x1b]8;;https://landscape.canonical.com\x07https://landscape.canonical.com\x1b]8;;\x07\r\n",
            " * Support:        \x1b]8;;https://ubuntu.com/pro\x07https://ubuntu.com/pro\x1b]8;;\x07\r\n",
            "\r\n",
            "System information as of Sat Jul 25 12:54:01 PM CST 2026\r\n",
            "\r\n",
            "  System load:           4.86\r\n",
            "  Usage of /:            18.3% of 106.92GB\r\n",
            "  Memory usage:          65%\r\n",
            "  Swap usage:            100%\r\n",
            "  Temperature:           45.0 C\r\n",
            "  Processes:             500\r\n",
            "  Users logged in:       0\r\n",
        )
        .as_bytes(),
    );
    screen.resize(120, 40);

    let lines = screen.all_lines();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Management:     https://landscape.canonical.com")),
        "lines={lines:#?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("Users logged in:"))
            .count(),
        1,
        "lines={lines:#?}"
    );
}

#[test]
fn osc_sets_window_title() {
    let mut screen = TerminalScreen::new(20, 5);
    screen.advance(b"\x1b]2;hello-host\x07");
    assert_eq!(screen.take_window_title().as_deref(), Some("hello-host"));
    assert_eq!(screen.window_title(), Some("hello-host"));
    assert!(screen.take_window_title().is_none());
}

#[test]
fn visual_bell_on_bel() {
    let mut screen = TerminalScreen::new(20, 5);
    assert!(!screen.take_visual_bell());
    screen.advance(b"hi\x07");
    assert!(screen.take_visual_bell());
    assert!(!screen.take_visual_bell());
}

#[test]
fn bell_effect_coalesces_bursts_and_does_not_ring_for_osc_terminators() {
    let mut screen = TerminalScreen::new(20, 5);
    screen.advance(b"plain output");
    assert!(!screen.take_effects().bell);
    screen.advance(b"\x07\x07\x07");
    assert!(screen.take_effects().bell);
    assert!(!screen.take_effects().bell);
    screen.advance(b"\x1b]2;title\x07\x1b]8;;https://example.com\x07");
    let effects = screen.take_effects();
    assert_eq!(effects.title.as_deref(), Some("title"));
    assert!(!effects.bell);
}

#[test]
fn device_status_query_emits_pty_write_response() {
    let mut screen = TerminalScreen::new(20, 5);
    screen.advance(b"\x1b[5n");
    let effects = screen.take_effects();
    assert_eq!(effects.pty_write, vec![b"\x1b[0n".to_vec()]);
}

#[test]
fn prints_and_wraps_lines() {
    let mut screen = TerminalScreen::new(5, 3);
    screen.advance(b"hello\nworld");
    assert_eq!(screen.lines()[0], "hello");
    assert!(screen.lines().iter().any(|line| line.contains("world")));
}

#[test]
fn snapshots_mark_wrapped_continuation_rows() {
    let mut screen = TerminalScreen::new(5, 3);
    screen.advance(b"abcdef");
    let snapshot = screen.viewport_snapshot(0);

    assert_eq!(snapshot.row(0).map(|row| row.wrapped), Some(false));
    assert_eq!(snapshot.row(1).map(|row| row.wrapped), Some(true));
}

#[test]
fn line_numbers_count_hard_lines_instead_of_soft_wrapped_rows() {
    for chunk_size in [1, 7, 128] {
        let mut screen = TerminalScreen::new(4, 16);
        let output = b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\nabcdefghijkl\r\nnext";
        for chunk in output.chunks(chunk_size) {
            screen.advance(chunk);
        }
        let snapshot = screen.snapshot();
        for (row, number) in [(10, 11), (11, 11), (12, 11), (13, 12)] {
            assert_eq!(snapshot.rows()[row].display_line_number, Some(number));
        }
        assert!(!snapshot.rows()[10].wrapped);
        assert!(snapshot.rows()[11].wrapped);
        assert!(snapshot.rows()[12].wrapped);
        assert!(!snapshot.rows()[13].wrapped);
    }
}

#[test]
fn logical_line_numbers_agree_across_scrolled_and_prefetched_snapshots() {
    let mut screen = TerminalScreen::new(4, 3);
    screen.advance(b"abcdefghijkl\r\nnext\r\nlast");
    assert_eq!(screen.snapshot().rows()[1].display_line_number, Some(2));
    let older = screen.viewport_snapshot(2);
    assert_eq!(older.rows()[0].display_line_number, Some(1));
    assert_eq!(older.rows()[1].display_line_number, Some(1));
    let window = screen.viewport_snapshot_with_window(0, 2, 0);
    assert_eq!(window.rows()[3].display_line_number, Some(2));
}

#[test]
fn logical_line_numbers_reflow_with_width_and_rebase_after_local_clear() {
    let mut screen = TerminalScreen::new(4, 6);
    screen.advance(b"abcdefghijkl\r\nnext");
    for cols in [6, 3, 12, 4] {
        screen.resize(cols, 6);
        let snapshot = screen.snapshot();
        let row = snapshot
            .rows()
            .iter()
            .find(|row| row.text.starts_with("nex"))
            .unwrap();
        assert_eq!(row.display_line_number, Some(2));
    }
    screen.clear_except_input();
    screen.advance(b"\r\nabcdefghijkl\r\nlast");
    assert_eq!(
        screen.snapshot().rows().last().unwrap().display_line_number,
        Some(3)
    );
    for cols in [6, 3, 12, 4] {
        screen.resize(cols, 6);
        let snapshot = screen.snapshot();
        let row = snapshot
            .rows()
            .iter()
            .find(|row| row.text.starts_with("las"))
            .unwrap();
        assert_eq!(
            row.display_line_number,
            Some(3),
            "cols {cols}: {:?}",
            snapshot
                .rows()
                .iter()
                .map(|row| (&row.text, row.display_line_number, row.cleared, row.wrapped))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn logical_line_numbers_keep_local_clear_origin_when_wrapped_history_is_pruned() {
    let mut screen = TerminalScreen::new(4, 2);
    screen.set_scrollback_limit(2);
    screen.clear_except_input();
    for _ in 0..10 {
        screen.advance(b"abcdefghijkl\r\n");
    }
    assert_eq!(screen.snapshot().rows()[1].display_line_number, Some(11));
}

#[test]
fn line_numbers_keep_increasing_after_scrollback_reaches_its_limit() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_scrollback_limit(8);
    for _ in 0..40 {
        screen.advance(b"line\r\n");
    }
    let numbers = screen
        .snapshot()
        .rows()
        .iter()
        .filter_map(|row| row.display_line_number)
        .collect::<Vec<_>>();
    // The visible rows are the newest lines of the session, so their numbers
    // must keep growing past the retained scrollback size instead of being
    // rebased and frozen at `scrollback_limit + screen rows`.
    let max = numbers.iter().copied().max().unwrap_or(0);
    assert!(
        max > 8 + 4,
        "line numbers stopped growing at the scrollback limit: {numbers:?}"
    );
}

#[test]
fn wrapped_rows_overflowing_scrollback_inside_one_burst_keep_exact_numbers() {
    // A single `advance` large enough to push rows past the limit used to drop
    // those rows before they were stamped, so their WRAPLINE flags never
    // reached the wrap index. Every source line here occupies two rows, so a
    // lost wrap would make the numbers climb faster than the real lines.
    let mut screen = TerminalScreen::new(7, 24);
    screen.set_scrollback_limit(100);
    let mut burst = Vec::new();
    for i in 0..100_000usize {
        burst.extend_from_slice(format!("{i:07}abcde\r\n").as_bytes());
    }
    screen.advance(&burst);

    let bottom = screen.snapshot();
    let newest = bottom
        .rows()
        .iter()
        .rev()
        .find(|row| !row.text.is_empty())
        .and_then(|row| row.display_line_number);
    assert_eq!(newest, Some(100_000), "newest line number must be absolute");
    assert_eq!(
        bottom.rows().last().unwrap().display_line_number,
        Some(100_001),
        "the trailing cursor row continues the session numbering"
    );
    for pair in bottom.rows().windows(2) {
        if pair[1].wrapped {
            assert_eq!(
                pair[0].display_line_number, pair[1].display_line_number,
                "a soft-wrapped row must share its first row's number"
            );
        }
    }

    // Back at the top of the pruned scrollback, hard rows still match their
    // text, so numbering and content correspond one to one.
    let top = screen.viewport_snapshot(screen.scrollback_len());
    let mut checked = 0;
    for row in top.rows() {
        let Some(number) = row.display_line_number else {
            continue;
        };
        if row.text == "abcde" {
            continue;
        }
        assert_eq!(
            row.text,
            format!("{:07}", number - 1),
            "line {number} does not hold its own content"
        );
        checked += 1;
    }
    assert!(
        checked >= 5,
        "too few hard rows checked at the scrollback top"
    );
}

#[test]
fn colored_wrapped_burst_past_scrollback_keeps_exact_numbers() {
    // SGR makes every slice layout-safe but not plain, and the chunk boundary
    // can fall inside a sequence. Wrapped rows must still be indexed before
    // eviction, so a regressed narrow scan would inflate the numbers here.
    let mut screen = TerminalScreen::new(7, 24);
    screen.set_scrollback_limit(100);
    let mut burst = Vec::new();
    for i in 0..20_000usize {
        burst.extend_from_slice(format!("\x1b[3{}m{i:07}abcde\x1b[0m\r\n", i % 8).as_bytes());
    }
    screen.advance(&burst);

    let newest = screen
        .snapshot()
        .rows()
        .iter()
        .rev()
        .find(|row| !row.text.is_empty())
        .and_then(|row| row.display_line_number);
    assert_eq!(newest, Some(20_000), "newest line number must be absolute");

    let top = screen.viewport_snapshot(screen.scrollback_len());
    let mut checked = 0;
    for row in top.rows() {
        let Some(number) = row.display_line_number else {
            continue;
        };
        if row.text == "abcde" {
            continue;
        }
        assert_eq!(
            row.text,
            format!("{:07}", number - 1),
            "line {number} does not hold its own content"
        );
        checked += 1;
    }
    assert!(
        checked >= 5,
        "too few hard rows checked at the scrollback top"
    );
}

#[test]
fn fifteen_lines_then_a_hundred_thousand_report_the_absolute_line() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(5_000);
    for i in 0..15 {
        screen.advance(format!("line {i}\r\n").as_bytes());
    }
    let mut burst = Vec::new();
    for i in 0..100_000usize {
        burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    screen.advance(&burst);
    let newest = screen
        .snapshot()
        .rows()
        .iter()
        .rev()
        .find(|row| !row.text.is_empty())
        .and_then(|row| row.display_line_number);
    assert_eq!(newest, Some(100_015));
}

#[test]
fn line_numbers_survive_resizing_an_inactive_primary_past_the_scrollback_limit() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(5_000);
    let mut early = String::new();
    for i in 0..15 {
        early.push_str(&format!("line {i}\r\n"));
    }
    screen.advance(early.as_bytes());
    // Fill and overflow the scrollback first: by the time the gutter gains a
    // digit the retained window is already pruned and its top no longer holds
    // the session origin.
    let mut fill = Vec::new();
    for i in 0..5_100usize {
        fill.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    screen.advance(&fill);
    screen.advance(b"\x1b[?1049h");
    screen.resize(79, 24);
    screen.advance(b"\x1b[?1049l");

    let mut tail = Vec::new();
    for i in 0..100_000usize {
        tail.extend_from_slice(format!("tail {i}\r\n").as_bytes());
    }
    screen.advance(&tail);

    let newest = screen
        .snapshot()
        .rows()
        .iter()
        .rev()
        .find(|row| !row.text.is_empty())
        .and_then(|row| row.display_line_number);
    assert_eq!(newest, Some(15 + 5_100 + 100_000));
}

#[test]
fn single_burst_past_scrollback_limit_keeps_session_line_numbers() {
    // `scrollback_limit + rows` (10000 + 97 = 10097) is the retained window,
    // not the numbering origin. A first burst that overflows the buffer
    // before numbering initializes must not rebase the gutter onto that
    // window, otherwise the newest line reports 10097 and every number
    // afterwards is off by the pruned amount.
    for lines in [10_000usize, 10_097, 10_098, 100_000] {
        let mut screen = TerminalScreen::new(80, 97);
        screen.set_scrollback_limit(10_000);
        let mut burst = Vec::with_capacity(lines * 8);
        for i in 0..lines {
            burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
        }
        screen.advance(&burst);

        let retention = 10_000 + 97;
        let global_rows = lines + 1;
        let expected_top = global_rows.saturating_sub(retention) + 1;
        let expected_top = expected_top.max(1);

        let top = screen.viewport_snapshot(screen.scrollback_len());
        let top_row = top.row(0).unwrap();
        assert_eq!(
            top_row.display_line_number,
            Some(expected_top),
            "lines={lines}: top of scrollback should be line {expected_top}"
        );
        assert_eq!(
            top_row.text,
            format!("line {}", expected_top - 1),
            "lines={lines}: top row text does not match its line number"
        );
        for (offset, row) in top.rows().iter().enumerate() {
            let number = row.display_line_number.unwrap();
            assert_eq!(number, expected_top + offset, "lines={lines}: {offset}");
            assert_eq!(row.text, format!("line {}", number - 1));
        }

        let newest = screen
            .snapshot()
            .rows()
            .iter()
            .rev()
            .find(|row| !row.text.is_empty())
            .and_then(|row| row.display_line_number);
        assert_eq!(
            newest,
            Some(lines),
            "lines={lines}: newest line number must stay absolute"
        );
    }
}

#[test]
fn trimming_past_a_hundred_thousand_lines_keeps_absolute_numbers() {
    // Trimming the buffer must never rebase the gutter onto the retained
    // window: surviving rows keep their session line number and the newest
    // row is still `lines`.
    for lines in [99_999usize, 100_000, 100_001, 150_000] {
        let mut screen = TerminalScreen::new(80, 24);
        screen.set_scrollback_limit(10_000);
        let mut burst = Vec::with_capacity(lines * 10);
        for i in 0..lines {
            burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
        }
        screen.advance(&burst);

        let retention = 10_000 + 24;
        let expected_top = (lines + 1).saturating_sub(retention) + 1;
        let expected_top = expected_top.max(1);
        let top = screen.viewport_snapshot(screen.scrollback_len());
        for (offset, row) in top.rows().iter().enumerate() {
            let number = row
                .display_line_number
                .unwrap_or_else(|| panic!("lines={lines}: row {offset} lost its number"));
            assert_eq!(
                number,
                expected_top + offset,
                "lines={lines}: row {offset} is not absolute"
            );
            if row.text.is_empty() {
                continue;
            }
            assert_eq!(
                row.text,
                format!("line {}", number - 1),
                "lines={lines}: row {offset} does not hold its own content"
            );
        }

        let newest = screen
            .snapshot()
            .rows()
            .iter()
            .rev()
            .find(|row| !row.text.is_empty())
            .and_then(|row| row.display_line_number);
        assert_eq!(newest, Some(lines), "lines={lines}: newest line rebased");
    }
}

#[test]
fn reflow_resize_after_trimming_keeps_numbers_continuous() {
    // A width reflow rewrites grid coordinates without advancing the scroll
    // epoch. The active screen must re-anchor numbering from its cursor, or
    // history rows lose their numbers and the screen restarts at 1.
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(10_000);
    let mut burst = Vec::with_capacity(150_000 * 10);
    for i in 0..150_000usize {
        burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    screen.advance(&burst);

    let newest_number = |screen: &TerminalScreen| {
        screen
            .snapshot()
            .rows()
            .iter()
            .rev()
            .find(|row| !row.text.is_empty())
            .and_then(|row| row.display_line_number)
    };
    assert_eq!(newest_number(&screen), Some(150_000));

    for cols in [100u16, 80] {
        screen.resize(cols, 24);
        let snapshot = screen.snapshot();
        let cursor_row = snapshot
            .rows()
            .iter()
            .find(|row| row.text == "line 149999")
            .expect("the cursor row survives a width reflow");
        assert_eq!(
            cursor_row.display_line_number,
            Some(150_000),
            "cols={cols}: cursor row number must stay absolute"
        );
        for (offset, row) in snapshot.rows().iter().enumerate() {
            let number = row
                .display_line_number
                .unwrap_or_else(|| panic!("cols={cols}: row {offset} lost its number"));
            assert!(
                number >= 140_000,
                "cols={cols}: row {offset} rebased to {number}"
            );
        }
    }
}

#[test]
fn switching_alternate_screen_after_trimming_restores_primary_numbers() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(10_000);
    let mut burst = Vec::with_capacity(150_000 * 10);
    for i in 0..150_000usize {
        burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    screen.advance(&burst);

    let before: Vec<(String, Option<usize>)> = screen
        .snapshot()
        .rows()
        .iter()
        .map(|row| (row.text.clone(), row.display_line_number))
        .collect();

    screen.advance(b"\x1b[?1049h");
    screen.advance(b"alternate\r\n");
    screen.advance(b"\x1b[?1049l");

    let after: Vec<(String, Option<usize>)> = screen
        .snapshot()
        .rows()
        .iter()
        .map(|row| (row.text.clone(), row.display_line_number))
        .collect();
    assert_eq!(after, before, "primary numbering changed after alt screen");
}

#[test]
fn width_reflow_preserves_absolute_numbers_with_wrapped_lines() {
    // Reflow only moves soft wraps; it must never change a logical line's
    // number. Tag each logical line with its index and check every hard row.
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(10_000);
    let mut burst = Vec::new();
    for i in 0..150_000usize {
        burst.extend_from_slice(format!("L{i} {}\r\n", "x".repeat(90)).as_bytes());
    }
    screen.advance(&burst);

    let check = |screen: &TerminalScreen, cols: u16| {
        let snapshot = screen.snapshot();
        let mut seen = Vec::new();
        for (offset, row) in snapshot.rows().iter().enumerate() {
            if row.text.is_empty() || row.wrapped {
                continue;
            }
            let Some(index) = row
                .text
                .split_whitespace()
                .next()
                .and_then(|tag| tag.strip_prefix('L'))
                .and_then(|digits| digits.parse::<usize>().ok())
            else {
                panic!("cols={cols}: row {offset} lost its tag: {:?}", row.text);
            };
            let number = row
                .display_line_number
                .unwrap_or_else(|| panic!("cols={cols}: row {offset} (L{index}) lost its number"));
            assert_eq!(
                number,
                index + 1,
                "cols={cols}: row {offset} (L{index}) misnumbered as {number}"
            );
            seen.push(number);
        }
        assert!(
            seen.windows(2).all(|window| window[0] < window[1]),
            "cols={cols}: numbers are not monotonic"
        );
    };

    check(&screen, 80);
    for cols in [100u16, 64, 80] {
        screen.resize(cols, 24);
        check(&screen, cols);
    }
}

#[test]
fn changing_scrollback_limit_keeps_absolute_numbers() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(10_000);
    let mut burst = Vec::new();
    for i in 0..150_000usize {
        burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    screen.advance(&burst);

    let check = |screen: &TerminalScreen, label: &str| {
        let snapshot = screen.snapshot();
        for (offset, row) in snapshot.rows().iter().enumerate() {
            if row.text.is_empty() || row.wrapped {
                continue;
            }
            let index = row
                .text
                .strip_prefix("line ")
                .and_then(|digits| digits.parse::<usize>().ok())
                .unwrap_or_else(|| {
                    panic!("{label}: row {offset} lost its content: {:?}", row.text)
                });
            let number = row
                .display_line_number
                .unwrap_or_else(|| panic!("{label}: row {offset} (line {index}) lost its number"));
            assert_eq!(
                number,
                index + 1,
                "{label}: row {offset} (line {index}) misnumbered as {number}"
            );
        }
    };

    check(&screen, "before shrink");
    for limit in [5_000usize, 20_000] {
        screen.set_scrollback_limit(limit);
        check(&screen, &format!("limit {limit}"));
    }
}

#[test]
fn resizing_on_the_alternate_screen_keeps_primary_numbers() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(10_000);
    let mut burst = Vec::new();
    for i in 0..150_000usize {
        burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    screen.advance(&burst);

    let before: Vec<(String, Option<usize>)> = screen
        .snapshot()
        .rows()
        .iter()
        .map(|row| (row.text.clone(), row.display_line_number))
        .collect();

    screen.advance(b"\x1b[?1049h");
    screen.advance(b"alternate\r\n");
    for cols in [100u16, 80] {
        screen.resize(cols, 24);
    }
    screen.advance(b"\x1b[?1049l");

    let after: Vec<(String, Option<usize>)> = screen
        .snapshot()
        .rows()
        .iter()
        .map(|row| (row.text.clone(), row.display_line_number))
        .collect();
    assert_eq!(
        after, before,
        "primary numbering changed after an alt resize"
    );
}

#[test]
fn resizing_rows_on_the_alternate_screen_after_trimming_keeps_primary_numbers() {
    // Row-count growth moves both grids in coordinate space, including the
    // inactive primary screen. Switching back must restore its exact numbers.
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_scrollback_limit(10_000);
    let mut burst = Vec::new();
    for i in 0..150_000usize {
        burst.extend_from_slice(format!("line {i}\r\n").as_bytes());
    }
    screen.advance(&burst);

    let before: Vec<(String, Option<usize>)> = screen
        .snapshot()
        .rows()
        .iter()
        .map(|row| (row.text.clone(), row.display_line_number))
        .collect();

    screen.advance(b"\x1b[?1049h");
    screen.advance(b"alternate\r\n");
    for rows in [30u16, 18, 24] {
        screen.resize(80, rows);
    }
    screen.advance(b"\x1b[?1049l");

    let after: Vec<(String, Option<usize>)> = screen
        .snapshot()
        .rows()
        .iter()
        .map(|row| (row.text.clone(), row.display_line_number))
        .collect();
    assert_eq!(
        after, before,
        "primary numbering changed after a rows-only alt resize"
    );
}

#[test]
fn snapshot_reports_the_numbering_base_its_rows_use() {
    let mut screen = TerminalScreen::new(80, 24);
    for i in 0..200 {
        screen.advance(format!("line {i}\r\n").as_bytes());
    }
    let first = screen.snapshot();
    assert!(
        first.line_number_base.is_some(),
        "initialized numbering exposes its base"
    );
    let numbered = first
        .rows()
        .iter()
        .find(|row| row.text == "line 199")
        .expect("newest row is visible");
    assert_eq!(numbered.display_line_number, Some(200));

    screen.resize(100, 24);
    let second = screen.snapshot();
    assert!(
        second.line_number_base.is_some(),
        "a reflow rebuilds numbering with an explicit base"
    );
    let numbered = second
        .rows()
        .iter()
        .find(|row| row.text == "line 199")
        .expect("newest row survives the reflow");
    assert_eq!(numbered.display_line_number, Some(200));
}

#[test]
fn plain_scroll_stamps_only_the_rows_it_exposes() {
    // Streamed plain text leaves the cursor on the last row, so each scroll
    // only rewrites that row and the rows the scroll exposed. Restamping the
    // whole screen per output line is wasted work.
    let mut screen = TerminalScreen::new(80, 200);
    for i in 0..400 {
        screen.advance(b"x\r\n");
        if i >= 250 {
            assert!(
                screen.last_signature_scan_count <= 3,
                "line {i} restamped {} rows",
                screen.last_signature_scan_count
            );
        }
    }
    assert!(
        screen
            .snapshot()
            .rows()
            .iter()
            .rev()
            .any(|row| row.text == "x")
    );
}

#[test]
fn split_cursor_sequence_forces_a_full_stamp_before_scrolling() {
    // The cursor-up sequence starts in one advance and ends in the next, so
    // the following slice contains no ESC but can still rewrite a row above
    // the bottom. The stamp must cover it even though a scroll follows.
    let mut screen = TerminalScreen::new(20, 6);
    screen.advance(b"\x1b[");
    let mut data = Vec::new();
    data.extend_from_slice(b"2A");
    data.extend_from_slice(b"MARK");
    data.extend_from_slice(b"\r\n\r\n\r\n\r\n\r\n\r\n");
    screen.advance(&data);
    assert!(
        screen.last_signature_scan_count > 6,
        "full stamp expected, scanned {}",
        screen.last_signature_scan_count
    );
    let top = screen.viewport_snapshot(screen.scrollback_len());
    assert!(top.rows().iter().any(|row| row.text.contains("MARK")));
}

#[test]
fn sgr_only_output_keeps_the_narrow_stamp() {
    // Colored output carries SGR before every line. Those sequences set the
    // pen but never move the cursor, so the slice can still only touch the
    // bottom row and must not pull the whole screen back into the scan.
    // The CJK glyph also covers UTF-8 bytes in the C1 range, which are text
    // rather than controls and must not be mistaken for cursor motion.
    let mut screen = TerminalScreen::new(40, 60);
    screen.set_scrollback_limit(80);
    for i in 0..800 {
        let line = format!("\x1b[3{}mline {i} 日本語\x1b[0m\r\n", i % 8);
        screen.advance(line.as_bytes());
        if i >= 70 {
            assert!(
                screen.last_signature_scan_count <= 3,
                "line {i} restamped {} rows",
                screen.last_signature_scan_count
            );
        }
    }
    assert!(
        screen
            .snapshot()
            .rows()
            .iter()
            .rev()
            .any(|row| row.text.starts_with("line 799"))
    );
}

#[test]
fn line_numbers_survive_width_reflow_from_gutter_growth() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_scrollback_limit(8);
    for _ in 0..40 {
        screen.advance(b"line\r\n");
    }
    let before = screen
        .snapshot()
        .rows()
        .iter()
        .filter_map(|row| row.display_line_number)
        .max()
        .unwrap_or(0);
    // The gutter grows a digit when the count crosses a power of ten, which
    // steals one column from the grid. That width reflow must not rebase the
    // numbering to the retained window.
    screen.resize(19, 4);
    let after = screen
        .snapshot()
        .rows()
        .iter()
        .filter_map(|row| row.display_line_number)
        .max()
        .unwrap_or(0);
    assert_eq!(
        after, before,
        "width reflow rebased the line numbers (before={before}, after={after})"
    );
    screen.advance(b"next\r\n");
    let continued = screen
        .snapshot()
        .rows()
        .iter()
        .filter_map(|row| row.display_line_number)
        .max()
        .unwrap_or(0);
    assert_eq!(
        continued,
        before + 1,
        "line numbers did not continue after the reflow (before={before}, continued={continued})"
    );
}

#[test]
fn logical_line_numbers_rebuild_primary_history_after_resizing_an_alternate_screen() {
    let mut screen = TerminalScreen::new(4, 3);
    screen.advance(b"abcdefghijkl\r\nnext\r\nlast");
    screen.advance(b"\x1b[?1049halternate");
    screen.resize(3, 3);
    screen.advance(b"\x1b[?1049l");
    let snapshot = screen.viewport_snapshot_with_window(0, 8, 0);
    let next = snapshot
        .rows()
        .iter()
        .find(|row| row.text == "nex")
        .unwrap();
    assert_eq!(next.display_line_number, Some(2));
    screen.advance(b"\x1bcabc\r\ndef");
    assert_eq!(screen.snapshot().rows()[1].display_line_number, Some(2));
}

#[test]
fn erasing_a_wrap_updates_following_line_numbers_and_invalidates_cached_rows() {
    let mut screen = TerminalScreen::new(4, 4);
    screen.advance(b"abcdefgh\r\nnext");
    let before = screen.snapshot();
    assert_eq!(before.rows()[2].display_line_number, Some(2));
    screen.advance(b"\x1b[H\x1b[2K");
    let after = screen.snapshot();
    assert!(!after.rows()[1].wrapped);
    assert_eq!(after.rows()[2].display_line_number, Some(3));
    assert!(!Arc::ptr_eq(&before.rows()[2], &after.rows()[2]));
}

#[test]
fn all_text_rows_preserve_wraps_across_scrollback_boundary() {
    let mut screen = TerminalScreen::new(5, 2);
    screen.advance(b"abcdef\r\nghij");

    let rows = screen.all_text_rows();
    assert_eq!(rows[0], ("abcde".to_string(), false));
    assert_eq!(rows[1], ("f".to_string(), true));
    assert_eq!(rows[2], ("ghij".to_string(), false));
}

#[test]
fn all_text_joins_soft_wraps_across_scrollback_and_keeps_hard_breaks() {
    let mut screen = TerminalScreen::new(5, 2);
    screen.advance("ab好ef\r\nghij\r\n\r\n".as_bytes());
    assert_eq!(screen.all_text().as_deref(), Some("ab好ef\nghij"));
}

#[test]
fn all_text_is_absent_for_a_blank_buffer() {
    let screen = TerminalScreen::new(5, 2);
    assert_eq!(screen.all_text(), None);
}

#[test]
fn all_text_rows_match_snapshot_text_for_wide_and_combining_cells() {
    let mut screen = TerminalScreen::new(5, 2);
    screen.advance("ab好e\u{301}f\r\ng".as_bytes());

    let rows = screen.all_text_rows();
    let snapshot = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    assert_eq!(rows.len(), snapshot.row_count());
    for (text_row, snapshot_row) in rows.iter().zip(snapshot.rows()) {
        assert_eq!(&text_row.0, &snapshot_row.text);
        assert_eq!(text_row.1, snapshot_row.wrapped);
    }
}

#[test]
fn changed_visible_lines_receive_timestamps() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"alpha\nbeta");
    let snap = screen.viewport_snapshot(0);

    assert!(
        snap.rows()
            .iter()
            .any(|row| row.timestamp_ms.is_some() && row.text.contains("alpha"))
    );
    assert!(
        snap.rows()
            .iter()
            .any(|row| row.timestamp_ms.is_some() && row.text.contains("beta"))
    );
}

#[test]
fn snapshot_includes_row_signatures() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"alpha\nbeta");
    let snap = screen.viewport_snapshot(0);

    assert!(snap.rows().iter().any(|row| row.signature != 0));
    assert!(snap.rows().iter().any(|row| row.revision != 0));
    for row in snap.rows() {
        assert_eq!(row.signature, render_row_signature(&row.cells));
    }
}

#[test]
fn consecutive_snapshots_share_unchanged_rows() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"alpha\r\nbeta");

    let (first, first_stats) = screen.viewport_snapshot_with_stats(0);
    let (second, second_stats) = screen.viewport_snapshot_with_stats(0);

    assert_eq!(first.row_count(), second.row_count());
    assert_eq!(
        first_stats.reused_rows + first_stats.rebuilt_rows,
        first.row_count()
    );
    assert_eq!(second_stats.reused_rows, second.row_count());
    assert_eq!(second_stats.rebuilt_rows, 0);
    assert!(
        first
            .rows()
            .iter()
            .zip(second.rows())
            .all(|(left, right)| Arc::ptr_eq(left, right) && left.revision == right.revision)
    );
}

#[test]
fn single_line_input_rebuilds_only_damaged_snapshot_row() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"alpha");
    let first = screen.viewport_snapshot(0);

    screen.advance(b"x");
    let (second, stats) = screen.viewport_snapshot_with_stats(0);
    let shared = first
        .rows()
        .iter()
        .zip(second.rows())
        .filter(|(left, right)| Arc::ptr_eq(left, right))
        .count();

    assert_eq!(stats.rebuilt_rows, 1);
    assert!(shared >= second.row_count().saturating_sub(1));
    assert!(
        first
            .rows()
            .iter()
            .zip(second.rows())
            .any(|(left, right)| left.revision != right.revision)
    );
}

#[test]
fn adjacent_snapshot_windows_share_overlapping_rows() {
    let mut screen = TerminalScreen::new(20, 4);
    for line in 0..20 {
        screen.advance(format!("line-{line:02}\r\n").as_bytes());
    }
    let window = screen.viewport_snapshot_with_window(4, 4, 4);
    let viewport = screen.viewport_snapshot(4);

    assert!(
        window.rows()[4..4 + viewport.row_count()]
            .iter()
            .zip(viewport.rows())
            .all(|(left, right)| Arc::ptr_eq(left, right))
    );
}

#[test]
fn snapshot_row_cache_uses_revision_as_authoritative_invalidation() {
    let mut screen = TerminalScreen::new(8, 1);
    screen.advance(b"alpha");
    let first = screen.viewport_snapshot(0);
    let original = first.rows()[0].clone();
    let mut conflicting = (*original).clone();
    conflicting.cells[0].text = "z".into();
    conflicting.text = "zlpha".to_string();
    let conflicting = Arc::new(conflicting);
    let key = TerminalSnapshotRowCacheKey {
        cleared: original.cleared,
        display_line_number: original.display_line_number,
        unwrapped_line_index: original.unwrapped_line_index,
        cols: screen.cols(),
        revision: original.revision,
        signature: original.signature,
        timestamp_ms: original.timestamp_ms,
        wrapped: original.wrapped,
        wraps_to_next: original.wraps_to_next,
        command_mark: original.command_mark,
        line_id: original.line_id,
        shell_input: original.shell_input,
        inferred_input: original.inferred_input,
        shell_input_columns: original.shell_input_columns,
        shell_integration: original.shell_integration,
    };
    screen.snapshot_row_cache.lock().unwrap().entries.insert(
        key,
        TerminalSnapshotRowCacheEntry {
            row: Arc::downgrade(&conflicting),
            last_used: 0,
        },
    );
    screen.advance(b"!");

    let (next, stats) = screen.viewport_snapshot_with_stats(0);

    assert_eq!(next.row(0).map(|row| row.text.as_str()), Some("alpha!"));
    assert!(!Arc::ptr_eq(&next.rows()[0], &conflicting));
    assert_eq!(stats.rebuilt_rows, 1);
    assert_ne!(next.rows()[0].revision, original.revision);
}

#[test]
fn snapshot_row_cache_prunes_to_limit() {
    let mut cache = TerminalSnapshotRowCache::default();
    for signature in 0..=TERMINAL_SNAPSHOT_ROW_CACHE_LIMIT as u64 {
        cache.entries.insert(
            TerminalSnapshotRowCacheKey {
                cleared: false,
                display_line_number: None,
                unwrapped_line_index: None,
                cols: 1,
                revision: signature,
                signature,
                timestamp_ms: None,
                wrapped: false,
                wraps_to_next: false,
                command_mark: None,
                line_id: None,
                shell_input: None,
                inferred_input: false,
                shell_input_columns: None,
                shell_integration: false,
            },
            TerminalSnapshotRowCacheEntry {
                row: Weak::new(),
                last_used: signature,
            },
        );
    }

    cache.prune(0);

    assert!(cache.entries.len() <= TERMINAL_SNAPSHOT_ROW_CACHE_LIMIT);
}

#[test]
fn snapshot_keeps_blank_cell_storage_allocation_free() {
    let screen = TerminalScreen::new(80, 24);
    let snapshot = screen.viewport_snapshot(0);

    assert!(
        snapshot
            .rows()
            .iter()
            .flat_map(|row| row.cells.iter())
            .all(|cell| cell.text.is_empty())
    );
    // Blank cells hold the inline empty text: no allocation, nothing shared.
    assert!(
        snapshot
            .rows()
            .iter()
            .flat_map(|row| row.cells.iter())
            .all(|cell| cell.text == crate::CellText::EMPTY)
    );
    assert!(snapshot.rows().iter().all(|row| row.text.is_empty()));
    assert!(snapshot.rows().iter().all(|row| {
        row.styled_spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<String>()
            == " ".repeat(snapshot.cols)
    }));
}

#[test]
fn snapshot_blank_cell_storage_preserves_wide_text_and_signatures() {
    let mut screen = TerminalScreen::new(8, 2);
    screen.advance("界 a".as_bytes());
    let snapshot = screen.viewport_snapshot(0);

    assert_eq!(snapshot.line(0), Some("界 a"));
    assert!(snapshot.cell(0, 1).is_some_and(|cell| cell.text.is_empty()));
    for row in snapshot.rows() {
        assert_eq!(row.signature, render_row_signature(&row.cells));
    }
}

#[test]
fn row_signatures_change_with_content_and_style() {
    let mut screen = TerminalScreen::new(20, 2);
    let initial = screen.viewport_snapshot(0).row(0).unwrap().signature;

    screen.advance(b"alpha");
    let text_signature = screen.viewport_snapshot(0).row(0).unwrap().signature;
    assert_ne!(text_signature, initial);

    screen.clear();
    screen.advance(b"\x1b[31malpha");
    let styled_signature = screen.viewport_snapshot(0).row(0).unwrap().signature;
    assert_ne!(styled_signature, text_signature);
}

#[test]
fn consecutive_input_scans_only_alacritty_damaged_lines() {
    let mut screen = TerminalScreen::new(80, 120);
    screen.advance(b"a");

    // Reapplying the worker's unchanged output configuration must not turn
    // the next single-cell update into full terminal damage.
    screen.set_scrollback_limit(5_000);
    screen.advance(b"b");

    assert!(screen.last_signature_scan_count > 0);
    assert!(
        screen.last_signature_scan_count < screen.rows(),
        "single-line input scanned {} of {} rows",
        screen.last_signature_scan_count,
        screen.rows()
    );
}

#[test]
fn scrolled_lines_keep_timestamps_in_history_viewport() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.advance(b"one\r\ntwo\r\nthree");
    assert!(screen.scrollback_len() > 0);

    let snap = screen.viewport_snapshot(1);
    assert!(
        snap.rows()
            .iter()
            .any(|row| row.timestamp_ms.is_some() && row.text.contains("one"))
    );
}

#[test]
fn output_burst_keeps_timestamps_above_the_final_screen() {
    for chunk_size in [1, 37, 4096] {
        let mut screen = TerminalScreen::new(40, 5);
        let output = (0..100)
            .map(|line| format!("line-{line:03}\r\n"))
            .collect::<String>();
        for chunk in output.as_bytes().chunks(chunk_size) {
            screen.advance(chunk);
        }
        let snapshot = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
        assert_eq!(
            snapshot
                .rows()
                .iter()
                .filter(|row| !row.text.is_empty())
                .count(),
            100
        );
        for row in snapshot.rows().iter().filter(|row| !row.text.is_empty()) {
            assert!(
                row.timestamp_ms.is_some(),
                "missing timestamp for {} with chunk size {chunk_size}",
                row.text
            );
        }
    }
}

#[test]
fn long_output_keeps_history_timestamps_after_width_change() {
    let mut screen = TerminalScreen::new(40, 5);
    let output = (0..100)
        .map(|line| format!("line-{line:03}\r\n"))
        .collect::<String>();
    screen.advance(output.as_bytes());
    let before = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);

    screen.resize(30, 5);
    let after = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    for (old, new) in before.rows().iter().zip(after.rows()) {
        assert_eq!(new.text, old.text);
        assert_eq!(
            new.timestamp_ms, old.timestamp_ms,
            "timestamp changed for {}",
            old.text
        );
    }
}

#[test]
fn width_reflow_preserves_wrapped_output_times_and_wide_characters() {
    let mut screen = TerminalScreen::new(12, 3);
    screen.advance("abcdef   中文e\u{301}ghijklmnopqrstuvwxyz\r\nnext\r\n".as_bytes());
    for metadata in screen.primary_lines.metadata.values_mut() {
        metadata.timestamp_ms = Some(123);
    }
    for cols in [7, 18, 5, 12] {
        screen.resize(cols, 3);
        let snapshot = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
        for row in snapshot.rows().iter().filter(|row| !row.text.is_empty()) {
            assert_eq!(
                row.timestamp_ms,
                Some(123),
                "timestamp changed for {} at width {cols}",
                row.text
            );
        }
    }
}

#[test]
fn width_reflow_keeps_distinct_times_for_repeated_lines_after_history_eviction() {
    let mut screen = TerminalScreen::new(12, 3);
    screen.set_scrollback_limit(5);
    screen.advance(b"repeated-line\r\nrepeated-line\r\nrepeated-line\r\n");
    for (index, metadata) in screen.primary_lines.metadata.values_mut().enumerate() {
        metadata.timestamp_ms = Some(100 + index as u64);
    }
    let before = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    screen.resize(6, 3);
    let after = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    // The last two complete repeated lines survive, even when the oldest is
    // partially evicted. Each new row inherits its source row's time.
    let last_complete = &after.rows()[after.row_count() - 7..after.row_count() - 1];
    for (index, row) in last_complete.iter().enumerate() {
        let source =
            &before.rows()[before.row_count() - 5 + index / 3 * 2 + usize::from(index % 3 == 2)];
        assert_eq!(row.timestamp_ms, source.timestamp_ms);
    }
    assert!(after.rows().iter().all(|row| row.timestamp_ms.is_some()));
}

#[test]
fn full_scrollback_rotation_keeps_metadata_and_cache_attached_to_original_line() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.set_scrollback_limit(1);
    screen.advance(b"one\r\ntwo\x1b]133;C\x07");
    let before = screen.snapshot();
    let two_before = before
        .rows()
        .iter()
        .find(|row| row.text == "two")
        .expect("two before scrolling");
    let revision = two_before.revision;
    let timestamp = two_before.timestamp_ms;
    assert_eq!(two_before.command_mark, Some(ShellCommandMark::Output));

    screen.advance(b"\r\nthree");
    screen.advance(b"\r\nfour");
    assert_eq!(screen.scrollback_len(), 1);
    let history = screen.viewport_snapshot(1);
    let two_after = history
        .rows()
        .iter()
        .find(|row| row.text == "two")
        .expect("two retained at full scrollback limit");

    assert_eq!(two_after.revision, revision);
    assert_eq!(two_after.timestamp_ms, timestamp);
    assert_eq!(two_after.command_mark, Some(ShellCommandMark::Output));
    assert!(screen.last_metadata_prune_count <= 1);
}

#[test]
fn repeated_lines_receive_distinct_revisions_after_full_scrollback_rotation() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.set_scrollback_limit(1);
    screen.advance(b"same\r\nsame");
    let second_revision = screen.snapshot().row(1).unwrap().revision;

    screen.advance(b"\r\nsame");
    screen.advance(b"\r\nsame");
    let history = screen.viewport_snapshot(1);

    assert_eq!(history.row(0).unwrap().revision, second_revision);
    assert_ne!(
        history.row(0).unwrap().revision,
        history.row(1).unwrap().revision
    );
}

#[test]
fn full_scrollback_rotation_keeps_image_on_original_line() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.set_scrollback_limit(1);
    screen.advance(b"one\r\ntwo\x1b_Ga=T,i=9,c=1,r=1;QUI=\x1b\\");
    assert_eq!(screen.snapshot().images.len(), 1);

    screen.advance(b"\r\nthree");
    screen.advance(b"\r\nfour");
    let history = screen.viewport_snapshot(1);

    assert_eq!(history.line(0), Some("two"));
    assert_eq!(history.images.len(), 1);
    assert_eq!(history.images[0].row, 0);
}

#[test]
fn alternate_screen_presentation_state_does_not_overwrite_primary() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.advance(b"primary\x1b]133;A\x07");
    let primary = screen.snapshot();
    let primary_row = primary.row(0).unwrap();
    let revision = primary_row.revision;
    let timestamp = primary_row.timestamp_ms;

    screen.advance(b"\x1b[?1049halt\r\nactivity\x1b[?1049l");
    let restored = screen.snapshot();
    let restored_row = restored.row(0).unwrap();

    assert_eq!(restored_row.text, "primary");
    assert_eq!(restored_row.revision, revision);
    assert_eq!(restored_row.timestamp_ms, timestamp);
    assert_eq!(restored_row.command_mark, Some(ShellCommandMark::Prompt));
}

#[test]
fn width_reflow_discards_uncertain_line_metadata() {
    let mut screen = TerminalScreen::new(10, 2);
    screen.advance(b"abcdefghij123");
    let old_revisions = screen
        .snapshot()
        .rows()
        .iter()
        .map(|row| row.revision)
        .collect::<Vec<_>>();

    screen.resize(6, 3);
    let reflowed = screen.snapshot();

    assert!(
        reflowed
            .rows()
            .iter()
            .all(|row| !old_revisions.contains(&row.revision))
    );
}

#[test]
fn window_snapshot_matches_adjacent_viewports() {
    let mut screen = TerminalScreen::new(20, 3);
    for line in 0..12 {
        screen.advance(format!("line-{line:02}\r\n").as_bytes());
    }
    let offset = 3;
    let older_rows = 2;
    let newer_rows = 2;
    let window = screen.viewport_snapshot_with_window(offset, older_rows, newer_rows);
    let base = screen.viewport_snapshot(offset);
    let older = screen.viewport_snapshot(offset + older_rows);
    let newer = screen.viewport_snapshot(offset - newer_rows);

    assert_eq!(window.viewport_rows, base.row_count());
    assert_eq!(
        window.row_count(),
        base.row_count() + older_rows + newer_rows
    );
    assert_eq!(
        &window.rows()[older_rows..older_rows + base.row_count()],
        base.rows()
    );
    assert_eq!(&window.rows()[..older_rows], &older.rows()[..older_rows]);
    assert_eq!(
        &window.rows()[older_rows + base.row_count()..],
        &newer.rows()[base.row_count() - newer_rows..]
    );
}

#[test]
fn live_window_snapshot_offsets_cursor_by_prepended_rows() {
    let mut screen = TerminalScreen::new(20, 3);
    for line in 0..8 {
        screen.advance(format!("line-{line:02}\r\n").as_bytes());
    }
    let base = screen.viewport_snapshot(0);
    let window = screen.viewport_snapshot_with_window(0, 4, 4);

    assert_eq!(window.row_count(), base.row_count() + 4);
    assert_eq!(window.cursor.row, base.cursor.row + 4);
    assert_eq!(window.total_rows, base.total_rows);
}

#[test]
fn scrollback_limit_updates_terminal_history() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.advance(b"one\r\ntwo\r\nthree\r\nfour");
    assert!(screen.scrollback_len() > 1);

    screen.set_scrollback_limit(1);
    assert_eq!(screen.scrollback_len(), 1);
    assert_eq!(screen.total_rows(), 3);
}

#[test]
fn iterm2_clear_scrollback_clears_history() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.advance(b"one\r\ntwo\r\nthree");
    assert!(screen.scrollback_len() > 0);

    screen.advance(b"\x1b]1337;ClearScrollback\x07");

    assert_eq!(screen.scrollback_len(), 0);
    assert!(screen.lines().iter().any(|line| line.contains("three")));
}

#[test]
fn clear_scrollback_then_scroll_same_chunk_stamps_history() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.advance(b"one\r\ntwo\r\nthree");
    assert!(screen.scrollback_len() > 0);

    screen.advance(b"\x1b]1337;ClearScrollback\x07\r\nfour");

    assert_eq!(screen.scrollback_len(), 1);
    let snap = screen.viewport_snapshot(1);
    assert!(
        snap.rows()
            .iter()
            .any(|row| row.timestamp_ms.is_some() && row.text.contains("two")),
        "{:?}",
        snap.rows()
            .iter()
            .map(|row| row.text.as_str())
            .collect::<Vec<_>>()
    );
}

#[test]
fn scrollback_limit_applies_before_output() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.set_scrollback_limit(1);
    screen.advance(b"one\r\ntwo\r\nthree\r\nfour");

    assert_eq!(screen.scrollback_len(), 1);
}

#[test]
fn clear_preserves_scrollback_limit() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.set_scrollback_limit(1);
    screen.advance(b"one\r\ntwo\r\nthree\r\nfour");
    assert_eq!(screen.scrollback_len(), 1);

    screen.clear();
    screen.advance(b"five\r\nsix\r\nseven\r\neight");

    assert_eq!(screen.scrollback_len(), 1);
}

#[test]
fn cached_snapshot_detects_in_place_output_without_history_change() {
    let mut screen = TerminalScreen::new(20, 6);
    // Clear archives the old screen, then the prompt lands on the fresh screen.
    screen.advance(b"old\r\nold\r\n\x1b[2J\x1b[Hroot# ");
    let cached = screen.viewport_snapshot_with_window(0, 2, 2);
    let history_before = screen.history_state();

    // New output repaints the live viewport without moving history at all.
    screen.advance(b"ls 2\r\n");
    let live = screen.viewport_snapshot_with_window(0, 2, 2);
    assert_eq!(screen.history_state(), history_before);
    assert!(!cached.content_agrees_with(&live));
    assert!(live.content_agrees_with(&live));

    let same = screen.viewport_snapshot_with_window(0, 2, 2);
    assert!(same.content_agrees_with(&live));
}

#[test]
fn clear_except_input_preserves_prompt_edit_and_cursor_but_removes_history() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"old one\r\nold two\r\nold three\r\nold four\r\n");
    screen.advance(b"\x1b[4;1Hbelow\x1b[3;1Hprompt> \x1b]133;B\x07draft");
    let before = screen.snapshot();
    assert!(screen.scrollback_len() > 0);

    screen.clear_except_input();

    let after = screen.snapshot();
    assert_eq!(screen.scrollback_len(), 0);
    assert!(before.cursor.row > 0);
    assert_eq!(after.cursor.row, before.cursor.row);
    assert_eq!(after.cursor.col, before.cursor.col);
    assert!(
        after.rows()[before.cursor.row]
            .text
            .contains("prompt> draft")
    );
    assert!(!screen.all_lines().join("\n").contains("old"));
    assert!(!screen.all_lines().join("\n").contains("below"));
    screen.advance(b"!\r\nnext");
    assert!(
        screen.snapshot().rows()[before.cursor.row]
            .text
            .contains("draft!")
    );
}

#[test]
fn clear_except_input_keeps_bottom_prompt_at_host_cursor_coordinates() {
    let mut screen = TerminalScreen::new(20, 12);
    screen.advance(b"\x1b[12;1Hroot# draft");
    screen.clear_except_input();

    let snapshot = screen.snapshot();
    assert_eq!(snapshot.cursor.row, 11);
    assert_eq!(snapshot.rows()[11].text, "root# draft");
    assert_eq!(snapshot.leading_cleared_rows(0), 11);
    assert!(
        snapshot
            .rows()
            .iter()
            .take(11)
            .all(|row| row.cleared && row.timestamp_ms.is_none())
    );
    assert!(!snapshot.rows()[11].cleared);
    assert!(
        snapshot
            .rows()
            .iter()
            .take(11)
            .all(|row| row.text.is_empty())
    );
    screen.advance(b"!");
    assert_eq!(screen.snapshot().rows()[11].text, "root# draft!");
}

#[test]
fn cleared_rows_follow_scrolling_and_host_rewrites() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"\x1b[4;1Hroot# draft");
    screen.clear_except_input();
    screen.advance(b"!\r\nresult");
    let snapshot = screen.snapshot();
    assert_eq!(snapshot.leading_cleared_rows(0), 2);
    assert!(
        snapshot
            .rows()
            .iter()
            .take(2)
            .all(|row| row.cleared && row.timestamp_ms.is_none())
    );
    assert_eq!(snapshot.rows()[2].text, "root# draft!");
    assert_eq!(snapshot.rows()[3].text, "result");
    assert_eq!(screen.scrollback_len(), 0);
    assert_eq!(snapshot.rows()[2].display_line_number, Some(1));
    assert_eq!(snapshot.rows()[3].display_line_number, Some(2));
    screen.advance(b"\x1b[Hnew");
    let snapshot = screen.snapshot();
    assert_eq!(snapshot.leading_cleared_rows(0), 0);
    assert!(!snapshot.rows()[0].cleared);
    assert!(snapshot.rows()[0].timestamp_ms.is_some());
}

#[test]
fn cleared_rows_do_not_hide_an_absolute_cursor_move_or_survive_reset() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"\x1b[4;1Hroot# draft");
    screen.clear_except_input();
    screen.advance(b"\x1b[H");
    assert_eq!(screen.snapshot().leading_cleared_rows(0), 0);
    screen.advance(b"\x1bc");
    assert!(screen.snapshot().rows().iter().all(|row| !row.cleared));
}

#[test]
fn clear_all_starts_numbering_at_one_and_scrolls_only_after_real_output_fills_viewport() {
    for chunk_size in [1, 8, 128] {
        let mut screen = TerminalScreen::new(20, 4);
        screen.advance(b"old\r\nold\r\nold\r\nroot# draft");
        screen.clear_except_input();
        assert_eq!(screen.snapshot().rows()[3].display_line_number, Some(1));
        let output = b"\r\ntwo\r\n\r\nfour";
        for chunk in output.chunks(chunk_size) {
            screen.advance(chunk);
        }
        assert_eq!(screen.scrollback_len(), 0, "chunk size {chunk_size}");
        let snapshot = screen.snapshot();
        assert_eq!(snapshot.scrollback_len, 0);
        assert_eq!(snapshot.total_rows, 4);
        assert_eq!(snapshot.leading_cleared_rows(0), 0);
        assert_eq!(snapshot.rows()[0].text, "root# draft");
        assert_eq!(snapshot.rows()[1].text, "two");
        assert!(snapshot.rows()[2].text.is_empty());
        assert!(
            !snapshot.rows()[2].cleared,
            "intentional blank output must survive"
        );
        for (index, row) in snapshot.rows().iter().enumerate() {
            assert_eq!(row.display_line_number, Some(index + 1));
        }
        screen.advance(b"\r\nfive");
        assert_eq!(screen.scrollback_len(), 1);
        let top = screen.viewport_snapshot(1);
        assert_eq!(top.rows()[0].text, "root# draft");
        assert_eq!(top.rows()[0].display_line_number, Some(1));
        assert_eq!(screen.snapshot().rows()[3].display_line_number, Some(5));
        assert!(
            screen
                .all_text()
                .unwrap()
                .starts_with("root# draft\ntwo\n\nfour\nfive")
        );
    }
}

#[test]
fn clear_all_preserves_new_blank_output_below_a_prompt_in_the_middle_of_the_screen() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"\x1b[2;1Hroot# draft");
    screen.clear_except_input();
    screen.advance(b"\r\n\r\nthree");
    let snapshot = screen.snapshot();
    assert!(!snapshot.rows()[2].cleared);
    assert_eq!(snapshot.rows()[2].display_line_number, Some(2));
    screen.advance(b"\r\nfour\r\nfive");
    assert_eq!(screen.scrollback_len(), 1);
    assert_eq!(screen.viewport_snapshot(1).rows()[0].text, "root# draft");
    assert_eq!(screen.viewport_snapshot(1).rows()[1].text, "");
    assert!(!screen.viewport_snapshot(1).rows()[1].cleared);
}

#[test]
fn clear_all_removes_old_history_again_and_keeps_the_configured_limit() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_scrollback_limit(2);
    screen.advance(b"\x1b[4;1Hroot# draft");
    screen.clear_except_input();
    screen.advance(b"\r\ntwo\r\nthree\r\nfour\r\nfive\r\nsix\r\nseven");
    assert_eq!(screen.scrollback_len(), 2);
    assert_eq!(screen.snapshot().rows()[3].display_line_number, Some(7));
    screen.clear_except_input();
    assert_eq!(screen.scrollback_len(), 0);
    assert_eq!(screen.snapshot().rows()[3].display_line_number, Some(1));
    screen.advance(b"\r\neight");
    assert_eq!(screen.scrollback_len(), 0);
    assert_eq!(screen.snapshot().rows()[3].display_line_number, Some(2));
}

#[test]
fn clear_all_survives_width_reflow_and_keeps_erased_rows_out_of_history() {
    let mut screen = TerminalScreen::new(20, 6);
    screen.advance(b"\x1b[6;1Hroot# draft");
    screen.clear_except_input();
    screen.advance(b"\r\ntwo");
    for cols in [30, 16, 25] {
        screen.resize(cols, 6);
        assert_eq!(screen.scrollback_len(), 0);
        let snapshot = screen.snapshot();
        let prompt = snapshot
            .rows()
            .iter()
            .position(|row| row.text == "root# draft")
            .unwrap();
        assert_eq!(snapshot.leading_cleared_rows(0), prompt);
        assert_eq!(snapshot.rows()[prompt].display_line_number, Some(1));
        assert_eq!(snapshot.rows()[prompt + 1].display_line_number, Some(2));
    }
    screen.advance(b"\r\nthree");
    assert_eq!(screen.scrollback_len(), 0);
    assert_eq!(
        screen.snapshot().rows().last().unwrap().display_line_number,
        Some(3)
    );
}

#[test]
fn host_redraw_after_clear_all_rebases_line_numbers_without_creating_history() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"\x1b[4;1Hroot# draft");
    screen.clear_except_input();
    screen.advance(b"\x1b[H\x1b[0Jroot# draft");
    assert_eq!(screen.scrollback_len(), 0);
    assert_eq!(screen.snapshot().rows()[0].display_line_number, Some(1));
    screen.advance(b"\r\ntwo");
    assert_eq!(screen.snapshot().rows()[1].display_line_number, Some(2));
}

#[test]
fn host_clear_restarts_line_numbers_once_scrollback_is_erased() {
    // What ncurses `clear` sends, and the order used by older versions.
    for erase in ["\x1b[H\x1b[2J\x1b[3J", "\x1b[3J\x1b[H\x1b[2J\x1b[3J"] {
        for chunk_size in [1, 3, 128] {
            let mut screen = TerminalScreen::new(20, 3);
            screen.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n");
            let output = format!("{erase}$ ls\r\na\r\nb\r\nc\r\n$ ");
            for chunk in output.as_bytes().chunks(chunk_size) {
                screen.advance(chunk);
            }
            let rows = screen.viewport_snapshot(screen.scrollback_len());
            assert_eq!(rows.rows()[0].text, "$ ls", "chunk size {chunk_size}");
            assert_eq!(rows.rows()[0].display_line_number, Some(1));
            assert_eq!(
                screen.snapshot().rows()[2].display_line_number,
                Some(5),
                "chunk size {chunk_size}"
            );
        }
    }
}

#[test]
fn synchronized_scrollback_erase_restarts_line_numbers() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    screen.advance(b"\x1b[?2026h\x1b[2J\x1b[3J\x1b[Ha\r\nb\x1b[?2026l");
    let snapshot = screen.snapshot();
    assert_eq!(snapshot.rows()[0].text, "a");
    assert_eq!(snapshot.rows()[0].display_line_number, Some(1));
    assert_eq!(snapshot.rows()[1].display_line_number, Some(2));
}

#[test]
fn erasing_only_the_screen_keeps_line_numbers() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"one\r\ntwo\r\nthree\r\nfour\x1b[H\x1b[2J$ ");
    let snapshot = screen.viewport_snapshot(screen.scrollback_len());
    assert_eq!(snapshot.rows()[0].text, "one");
    assert_eq!(snapshot.rows()[0].display_line_number, Some(1));
    assert!(screen.snapshot().rows()[0].display_line_number > Some(4));
}

#[test]
fn clearing_scrollback_on_the_alternate_screen_keeps_primary_line_numbers() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"one\r\ntwo\r\nthree\r\nfour");
    screen.advance(b"\x1b[?1049h\x1b[H\x1b[2J\x1b[3J\x1b[?1049l");
    assert_eq!(screen.snapshot().rows()[2].display_line_number, Some(4));
}

#[test]
fn clearing_scrollback_rebases_after_wrapped_history_for_every_chunk_size() {
    for clear in [
        "\x1b[H\x1b[2J\x1b[3J",
        "\x1b[H\x1b[2J\x1b]1337;ClearScrollback\x07",
        "\x1b[?2026h\x1b[H\x1b[2J\x1b[3J\x1b[?2026l",
    ] {
        for chunk_size in [1, 3, 128] {
            let mut screen = TerminalScreen::new(4, 3);
            screen.advance(b"aaaaBBBB\r\nccccDDDD\r\neeee\r\nffff\r\ngggg");
            let output = format!("{clear}x\r\ny\r\nz\r\nw");
            for chunk in output.as_bytes().chunks(chunk_size) {
                screen.advance(chunk);
            }

            let snapshot = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
            let rows = snapshot.rows();
            assert_eq!(
                rows.iter().map(|row| row.text.as_str()).collect::<Vec<_>>(),
                ["x", "y", "z", "w"],
                "clear {clear:?}, chunk size {chunk_size}"
            );
            assert_eq!(
                rows.iter()
                    .map(|row| row.display_line_number)
                    .collect::<Vec<_>>(),
                [Some(1), Some(2), Some(3), Some(4)],
                "clear {clear:?}, chunk size {chunk_size}"
            );
        }
    }
}

#[test]
fn clearing_wrapped_scrollback_keeps_retained_numbers_stable_after_scrolling() {
    for clear in ["\x1b[3J", "\x1b]1337;ClearScrollback\x07"] {
        let mut screen = TerminalScreen::new(4, 3);
        screen.advance(b"aaaaBBBB\r\nccccDDDD\r\neeee\r\nffff\r\ngggg");
        screen.advance(clear.as_bytes());
        assert_eq!(screen.scrollback_len(), 0);
        let before = screen.snapshot();
        for (index, row) in before.rows().iter().enumerate() {
            assert_eq!(row.display_line_number, Some(index + 1), "{clear:?}");
        }

        screen.advance(b"\r\nhhhh");
        let after = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
        for old in before.rows() {
            let retained = after
                .rows()
                .iter()
                .find(|row| row.line_id == old.line_id)
                .expect("clearing history must preserve live row identities");
            assert_eq!(retained.text, old.text);
            assert_eq!(retained.display_line_number, old.display_line_number);
        }
        assert_eq!(after.rows()[3].display_line_number, Some(4));
    }
}

#[test]
fn equivalent_scrollback_erase_sequences_restart_line_numbers() {
    for clear in ["\x1b[03J", "\x1b[3;0J", "\x1b[3\x00J", "\x1b[3\x07J"] {
        for chunk_size in 1..=clear.len() {
            let mut screen = TerminalScreen::new(20, 3);
            screen.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
            for chunk in clear.as_bytes().chunks(chunk_size) {
                screen.advance(chunk);
            }
            assert_eq!(screen.scrollback_len(), 0, "{clear:?}");
            assert_eq!(screen.snapshot().rows()[0].text, "three");
            assert_eq!(screen.snapshot().rows()[0].display_line_number, Some(1));
        }
    }
}

#[test]
fn cancelled_or_private_scrollback_erases_keep_history_and_line_numbers() {
    for sequence in ["\x1b[?3J", "\x1b[3\x18J", "\x1b[3\x1aJ", "\x1b[3 J"] {
        for chunk_size in 1..=sequence.len() {
            let mut screen = TerminalScreen::new(20, 3);
            screen.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
            let history = screen.scrollback_len();
            let number = screen.snapshot().rows()[0].display_line_number;
            for chunk in sequence.as_bytes().chunks(chunk_size) {
                screen.advance(chunk);
            }
            assert_eq!(screen.scrollback_len(), history, "{sequence:?}");
            assert_eq!(screen.snapshot().rows()[0].display_line_number, number);
        }
    }
}

#[test]
fn resetting_stream_state_discards_a_partial_scrollback_erase() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.advance(b"one\r\ntwo\r\nthree\r\nfour\r\nfive\x1b[3");
    let history = screen.scrollback_len();
    let number = screen.snapshot().rows()[0].display_line_number;
    screen.reset_stream_state();
    screen.advance(b"J");
    assert_eq!(screen.scrollback_len(), history);
    assert_eq!(screen.snapshot().rows()[0].display_line_number, number);
}

#[test]
fn clear_except_input_retains_wrapped_edit_rows() {
    let mut screen = TerminalScreen::new(8, 4);
    screen.advance(b"obsolete\r\ninput> \x1b]133;B\x07abcdefghij");
    let before = screen.snapshot();
    let start_row = before
        .rows()
        .iter()
        .position(|row| row.text.starts_with("input>"))
        .expect("input start");
    screen.clear_except_input();
    let after = screen.snapshot();
    assert_eq!(after.cursor.row, before.cursor.row);
    assert_eq!(after.cursor.col, before.cursor.col);
    assert!(after.rows()[start_row].text.starts_with("input>"));
    assert!(screen.all_lines().join("\n").contains("input>"));
    assert!(screen.all_lines().join("").contains("abcdefghij"));
    assert!(!screen.all_lines().join("\n").contains("obsolete"));
}

#[test]
fn clear_except_input_preserves_remote_saved_cursor_and_terminal_modes() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"\x1b[?2004h\x1b[4;1H\x1b7\x1b[3;1Hprompt> draft");
    screen.clear_except_input();
    assert!(screen.bracketed_paste());
    screen.advance(b"\x1b8X");
    let snapshot = screen.snapshot();
    assert!(snapshot.rows()[3].text.starts_with('X'));
    assert!(snapshot.rows()[2].text.contains("prompt> draft"));
}

#[test]
fn clear_except_input_keeps_wrapped_cursor_line_without_shell_markers() {
    let mut screen = TerminalScreen::new(8, 4);
    screen.advance(b"obsolete\r\nlong-prompt> edit");
    screen.clear_except_input();
    assert!(
        screen.snapshot().rows()[1].text.starts_with("long-pro"),
        "{:?}",
        screen.all_lines()
    );
    let text = screen.all_lines().join("");
    assert!(text.contains("long-prompt> edit"));
    assert!(!text.contains("obsolete"));
}

#[test]
fn sgr_truecolor_and_underline() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.advance(b"\x1b[4;38;2;255;128;0mhi\x1b[0m");
    let styled = screen.styled_lines();
    assert_eq!(styled[0][0].text, "hi");
    assert!(styled[0][0].style.underline);
    assert_eq!(styled[0][0].style.fg_rgb, Some(0xff8000));
}

#[test]
fn bracketed_paste_mode_tracks_decset() {
    let mut screen = TerminalScreen::new(20, 2);
    assert!(!screen.bracketed_paste());
    screen.advance(b"\x1b[?2004h");
    assert!(screen.bracketed_paste());
    screen.advance(b"\x1b[?2004l");
    assert!(!screen.bracketed_paste());
}

#[test]
fn osc52_clipboard_store_emits_effect() {
    let mut screen = TerminalScreen::new(20, 2);
    // base64("hello-osc52") == aGVsbG8tb3NjNTI=
    screen.advance(b"\x1b]52;c;aGVsbG8tb3NjNTI=\x07");
    let effects = screen.take_effects();
    assert_eq!(effects.clipboard_store.as_deref(), Some("hello-osc52"));
}

#[test]
fn osc52_clipboard_load_emits_formatter() {
    let mut screen = TerminalScreen::new(20, 2);
    // Query clipboard contents via OSC 52.
    screen.advance(b"\x1b]52;c;?\x07");
    let effects = screen.take_effects();
    assert_eq!(effects.clipboard_loads.len(), 1);
    let reply = (effects.clipboard_loads[0])("payload");
    assert!(reply.starts_with("\x1b]52;c;"));
    // base64("payload") == cGF5bG9hZA==
    assert!(reply.contains("cGF5bG9hZA=="));
}

#[test]
fn text_area_size_request_uses_cell_metrics() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.set_cell_metrics(10, 20);
    // CSI 14 t -> text area size in pixels
    screen.advance(b"\x1b[14t");
    let effects = screen.take_effects();
    assert_eq!(effects.pty_write.len(), 1);
    // height = 24*20 = 480, width = 80*10 = 800
    assert_eq!(effects.pty_write[0], b"\x1b[4;480;800t".to_vec());
}

#[test]
fn color_request_emits_rgb_reply() {
    let mut screen = TerminalScreen::new(20, 2);
    // OSC 10 ? -> query foreground
    screen.advance(b"\x1b]10;?\x07");
    let effects = screen.take_effects();
    assert_eq!(effects.pty_write.len(), 1);
    let reply = String::from_utf8(effects.pty_write[0].clone()).unwrap();
    assert!(reply.starts_with("\x1b]10;rgb:"));
    assert!(reply.contains("cccc"));
}

fn color_query_replies(screen: &mut TerminalScreen, query: &[u8]) -> String {
    screen.advance(query);
    String::from_utf8(screen.take_effects().pty_write.concat()).unwrap()
}

#[test]
fn color_queries_follow_host_palette_and_preserve_extended_ansi_colors() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.set_color_palette(TerminalColorPalette {
        foreground: 0x102030,
        background: 0xfafafa,
        cursor: 0x405060,
        ansi: [0x123456; 16],
        foreground_intense: None,
    });
    assert_eq!(
        color_query_replies(&mut screen, b"\x1b]10;?\x07\x1b]11;?\x1b\\\x1b]12;?\x07"),
        "\x1b]10;rgb:1010/2020/3030\x07\x1b]11;rgb:fafa/fafa/fafa\x1b\\\x1b]12;rgb:4040/5050/6060\x07"
    );
    assert_eq!(
        color_query_replies(&mut screen, b"\x1b]4;0;?;15;?;16;?;236;?\x07"),
        "\x1b]4;0;rgb:1212/3434/5656\x07\x1b]4;15;rgb:1212/3434/5656\x07\x1b]4;16;rgb:0000/0000/0000\x07\x1b]4;236;rgb:3030/3030/3030\x07"
    );
}

#[test]
fn osc_color_overrides_survive_theme_changes_and_reset_to_current_palette() {
    let mut screen = TerminalScreen::new(20, 2);
    screen
        .advance(b"\x1b]10;#112233\x07\x1b]11;#445566\x07\x1b]12;#778899\x07\x1b]4;1;#aabbcc\x07");
    screen.set_color_palette(TerminalColorPalette {
        foreground: 0x010203,
        background: 0xfdfdfd,
        cursor: 0x040506,
        ansi: [0x070809; 16],
        foreground_intense: None,
    });
    let query = b"\x1b]10;?\x07\x1b]11;?\x07\x1b]12;?\x07\x1b]4;1;?\x07";
    assert_eq!(
        color_query_replies(&mut screen, query),
        "\x1b]10;rgb:1111/2222/3333\x07\x1b]11;rgb:4444/5555/6666\x07\x1b]12;rgb:7777/8888/9999\x07\x1b]4;1;rgb:aaaa/bbbb/cccc\x07"
    );
    screen.advance(b"\x1b]110\x07\x1b]111\x07\x1b]112\x07\x1b]104;1\x07");
    assert_eq!(
        color_query_replies(&mut screen, query),
        "\x1b]10;rgb:0101/0202/0303\x07\x1b]11;rgb:fdfd/fdfd/fdfd\x07\x1b]12;rgb:0404/0505/0606\x07\x1b]4;1;rgb:0707/0808/0909\x07"
    );
}

#[test]
fn host_background_survives_clear_stream_reset_and_terminal_reset() {
    let mut screen = TerminalScreen::new(20, 2);
    screen.set_color_palette(TerminalColorPalette {
        background: 0xffffff,
        ..TerminalColorPalette::default()
    });
    screen.advance(b"\x1b]11;#123456\x07text");
    screen.clear();
    screen.reset_stream_state();
    screen.advance(b"\x1bc");
    assert_eq!(
        color_query_replies(&mut screen, b"\x1b]11;?\x07"),
        "\x1b]11;rgb:ffff/ffff/ffff\x07"
    );
}

#[test]
fn focus_reporting_mode_tracks_decset() {
    let mut screen = TerminalScreen::new(20, 2);
    assert!(!screen.focus_reporting());
    screen.advance(b"\x1b[?1004h");
    assert!(screen.focus_reporting());
    assert_eq!(
        TerminalScreen::encode_focus_report(true),
        b"\x1b[I".to_vec()
    );
    assert_eq!(
        TerminalScreen::encode_focus_report(false),
        b"\x1b[O".to_vec()
    );
    screen.advance(b"\x1b[?1004l");
    assert!(!screen.focus_reporting());
}

#[test]
fn mouse_reporting_modes_track_decset() {
    let mut screen = TerminalScreen::new(20, 2);
    assert!(!screen.mouse_reporting());
    assert!(!screen.mouse_sgr());
    assert!(!screen.mouse_drag_reporting());
    assert!(!screen.mouse_motion_reporting());
    screen.advance(b"\x1b[?1000h");
    screen.advance(b"\x1b[?1006h");
    assert!(screen.mouse_reporting());
    assert!(screen.mouse_sgr());
    assert!(!screen.mouse_drag_reporting());
    screen.advance(b"\x1b[?1002h");
    assert!(screen.mouse_drag_reporting());
    assert!(!screen.mouse_motion_reporting());
    screen.advance(b"\x1b[?1003h");
    assert!(screen.mouse_motion_reporting());
}

#[test]
fn application_cursor_keys_track_decset() {
    let mut screen = TerminalScreen::new(20, 5);
    assert!(!screen.application_cursor_keys());
    screen.advance(b"\x1b[?1h");
    assert!(screen.application_cursor_keys());
    screen.advance(b"\x1b[?1l");
    assert!(!screen.application_cursor_keys());
}

#[test]
fn application_keypad_tracks_deckpam() {
    let mut screen = TerminalScreen::new(40, 3);
    assert!(!screen.application_keypad());
    screen.advance(b"\x1b=");
    assert!(screen.application_keypad());
    screen.advance(b"\x1b>");
    assert!(!screen.application_keypad());
}

#[test]
fn kitty_keyboard_disambiguate_mode_tracks_csi_u() {
    let mut screen = TerminalScreen::new(40, 3);
    assert!(!screen.kitty_keyboard_disambiguate());
    assert!(!screen.kitty_keyboard_report_event_types());
    assert!(!screen.kitty_keyboard_report_alternate_keys());
    assert!(!screen.kitty_keyboard_report_all_keys_as_esc());
    assert!(!screen.kitty_keyboard_report_associated_text());
    screen.advance(b"\x1b[=1u");
    assert!(screen.kitty_keyboard_disambiguate());
    screen.advance(b"\x1b[=31u");
    assert!(screen.kitty_keyboard_disambiguate());
    assert!(screen.kitty_keyboard_report_event_types());
    assert!(screen.kitty_keyboard_report_alternate_keys());
    assert!(screen.kitty_keyboard_report_all_keys_as_esc());
    assert!(screen.kitty_keyboard_report_associated_text());
    screen.advance(b"\x1b[=0u");
    assert!(!screen.kitty_keyboard_disambiguate());
    assert!(!screen.kitty_keyboard_report_event_types());
    assert!(!screen.kitty_keyboard_report_alternate_keys());
    assert!(!screen.kitty_keyboard_report_all_keys_as_esc());
    assert!(!screen.kitty_keyboard_report_associated_text());
}

#[test]
fn session_input_reset_preserves_screens_and_history_and_allows_new_protocols() {
    for alternate in [false, true] {
        let mut screen = TerminalScreen::new(32, 3);
        screen.advance(b"history\r\none\r\ntwo\r\nthree\r\n");
        // Leave different Kitty stacks on both screens, including nested modes.
        screen.advance(b"\x1b[>31u\x1b[>3u\x1b[?1049h\x1b[>31uALT");
        if !alternate {
            screen.advance(b"\x1b[?1049l");
        }
        screen.advance(b"\x1b[?1;1000;1002;1003;1004;1005;1006;2004h\x1b=\x1b[?1007l");
        let before = screen.all_lines();
        let history = screen.scrollback_len();
        let cursor = screen.snapshot().cursor;

        screen.reset_session_input_protocols();

        assert_eq!(screen.all_lines(), before);
        assert_eq!(screen.scrollback_len(), history);
        assert_eq!(screen.snapshot().cursor, cursor);
        assert_eq!(screen.alternate_screen(), alternate);
        assert!(!screen.mouse_reporting());
        assert!(!screen.mouse_sgr());
        assert!(!screen.mouse_utf8());
        assert!(!screen.focus_reporting());
        assert!(!screen.bracketed_paste());
        assert!(!screen.application_cursor_keys());
        assert!(!screen.application_keypad());
        assert!(screen.alternate_scroll());
        assert!(
            !screen
                .term
                .mode()
                .intersects(alacritty_terminal::term::TermMode::KITTY_KEYBOARD_PROTOCOL)
        );

        // Popping or swapping must not revive either old keyboard stack.
        screen.advance(b"\x1b[<1u\x1b[?1049h\x1b[<1u\x1b[?1049l\x1b[<1u");
        assert!(
            !screen
                .term
                .mode()
                .intersects(alacritty_terminal::term::TermMode::KITTY_KEYBOARD_PROTOCOL)
        );
        assert!(
            screen
                .all_lines()
                .iter()
                .any(|line| line.contains("history"))
        );

        screen.advance(b"\x1b[>31u\x1b[?1003;1006;1004;2004h");
        assert!(screen.kitty_keyboard_disambiguate());
        assert!(screen.kitty_keyboard_report_event_types());
        assert!(screen.kitty_keyboard_report_all_keys_as_esc());
        assert!(screen.mouse_motion_reporting());
        assert!(screen.mouse_sgr());
        assert!(screen.focus_reporting());
        assert!(screen.bracketed_paste());
    }
}

#[test]
fn reconnect_primary_restore_keeps_wheel_on_local_scrollback() {
    let mut screen = TerminalScreen::new(32, 3);
    screen.advance(b"history\r\none\r\ntwo\r\nthree\r\n");
    let history = screen.scrollback_len();
    let primary = screen.all_lines();
    // tmux attach: alternate screen plus wheel mouse reporting; the clean-exit
    // `CSI ? 1049 l` is lost because the network dropped mid-session.
    screen.advance(b"\x1b[?1049h\x1b[?1000;1006;1007h");
    assert!(screen.alternate_screen());
    assert!(screen.mouse_reporting());

    // The reconnect entry sequence from frame_worker/desktop reset paths.
    screen.reset_stream_state();
    screen.reset_session_input_protocols();
    screen.restore_primary_screen_after_reconnect();

    assert!(!screen.alternate_screen());
    assert!(!screen.mouse_reporting());
    assert!(screen.alternate_scroll());
    // The wheel must scroll local history, not take the alternate-screen
    // cursor-key path.
    assert!(screen.alternate_scroll_payload(1).is_none());
    assert!(screen.alternate_scroll_payload(-1).is_none());
    assert_eq!(screen.scrollback_len(), history);
    assert_eq!(screen.all_lines(), primary);

    // A tmux re-attach enters the alternate screen again through the normal
    // stream, and a normal tmux detach leaves it again.
    screen.advance(b"\x1b[?1049h\x1b[?1000;1006;1007h");
    assert!(screen.alternate_screen());
    screen.advance(b"\x1b[?1049l");
    assert!(!screen.alternate_screen());
    assert_eq!(screen.scrollback_len(), history);
    assert_eq!(screen.all_lines(), primary);

    // Reconnecting a plain primary-screen session is a no-op.
    screen.reset_stream_state();
    screen.reset_session_input_protocols();
    screen.restore_primary_screen_after_reconnect();
    assert!(!screen.alternate_screen());
    assert_eq!(screen.all_lines(), primary);
}

#[test]
fn reconnect_primary_restore_resets_scroll_region_cursor_visibility_and_tui_modes() {
    use alacritty_terminal::term::TermMode;
    use alacritty_terminal::vte::ansi::Handler as _;

    let mut screen = TerminalScreen::new(32, 5);
    screen.advance(b"line0\r\nline1\r\nline2\r\nline3\r\nline4\r\nprompt$ ");
    let history_before = screen.scrollback_len();
    let cursor_before = screen.snapshot().cursor;
    assert_eq!(cursor_before.row, 4);
    assert_eq!(cursor_before.col, 8);

    // tmux/TUI enters alternate screen, narrows DECSTBM (top > 1 and bottom < rows),
    // hides cursor, enables origin/insert/LNM modes, and disables autowrap.
    screen.advance(b"\x1b[?1049h\x1b[2;4r\x1b[?6h\x1b[?25l\x1b[?7l\x1b[4h\x1b[20h");
    assert!(screen.alternate_screen());
    assert!(!screen.snapshot().cursor.visible);
    assert!(screen.origin_mode());
    assert_eq!(screen.scroll_region_tracker.bounds(), (1, 3));

    screen.reset_stream_state();
    screen.reset_session_input_protocols();
    screen.restore_primary_screen_after_reconnect();

    assert!(!screen.alternate_screen());
    assert!(!screen.origin_mode());
    assert_eq!(screen.scroll_region_tracker.bounds(), (0, 4));
    assert!(screen.term.mode().contains(TermMode::SHOW_CURSOR));
    assert!(screen.term.mode().contains(TermMode::LINE_WRAP));
    assert!(!screen.term.mode().contains(TermMode::INSERT));
    assert!(!screen.term.mode().contains(TermMode::LINE_FEED_NEW_LINE));
    // Primary cursor position must survive DECSTBM reset.
    let cursor_after = screen.snapshot().cursor;
    assert!(cursor_after.visible);
    assert_eq!(cursor_after.row, cursor_before.row);
    assert_eq!(cursor_after.col, cursor_before.col);

    // New lines after reconnect must scroll full-screen into scrollback history
    // rather than staying trapped inside the old TUI scroll region.
    screen.advance(b"\r\nafter1\r\nafter2\r\n");
    assert!(screen.scrollback_len() > history_before);

    // Also recover a restricted scroll region and hidden cursor left on the
    // primary screen (e.g. when ignore_alternate_screen is enabled).
    let primary_cursor = screen.snapshot().cursor;
    screen.advance(b"\x1b[2;4r\x1b[?25l");
    screen
        .term
        .goto(primary_cursor.row as i32, primary_cursor.col);
    assert_eq!(screen.scroll_region_tracker.bounds(), (1, 3));
    assert!(!screen.snapshot().cursor.visible);

    screen.restore_primary_screen_after_reconnect();

    assert_eq!(screen.scroll_region_tracker.bounds(), (0, 4));
    let restored_cursor = screen.snapshot().cursor;
    assert!(restored_cursor.visible);
    assert_eq!(restored_cursor.row, primary_cursor.row);
    assert_eq!(restored_cursor.col, primary_cursor.col);
    let history_mid = screen.scrollback_len();
    screen.advance(b"\r\nmore1\r\nmore2\r\nmore3\r\n");
    assert!(screen.scrollback_len() > history_mid);
}

#[test]
fn stream_discontinuity_keeps_negotiated_input_protocols() {
    let mut screen = TerminalScreen::new(32, 3);
    screen.advance(b"\x1b[>31u\x1b[?1;1003;1004;1006;2004h\x1b=\x1b[");
    let modes = *screen.term.mode();

    screen.reset_stream_state();
    screen.advance(b"31mTEXT");

    assert_eq!(*screen.term.mode(), modes);
    assert!(screen.lines().iter().any(|line| line.contains("31mTEXT")));
}

#[test]
fn cursor_shape_and_visibility_follow_decscusr() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"hi");
    let snap = screen.snapshot();
    assert!(snap.cursor.visible);
    assert_eq!(snap.cursor.shape, CursorShape::Block);

    // DECSCUSR 3 = blinking underline; 4 = steady underline; 6 = steady bar; 0/1 = block.
    screen.advance(b"\x1b[3 q");
    let snap = screen.snapshot();
    assert_eq!(snap.cursor.shape, CursorShape::Underline);
    assert!(snap.cursor.blinking);
    assert!(snap.cursor.visible);

    screen.advance(b"\x1b[6 q");
    let snap = screen.snapshot();
    assert_eq!(snap.cursor.shape, CursorShape::Beam);
    assert!(!snap.cursor.blinking);

    // DECTCEM hide cursor (CSI ?25l).
    screen.advance(b"\x1b[?25l");
    let snap = screen.snapshot();
    assert!(!snap.cursor.visible);
    assert_eq!(snap.cursor.shape, CursorShape::Hidden);

    screen.advance(b"\x1b[?25h");
    let snap = screen.snapshot();
    assert!(snap.cursor.visible);
}

#[test]
fn alternate_scroll_defaults_on_and_tracks_decset() {
    let mut screen = TerminalScreen::new(20, 5);
    // Alacritty enables ALTERNATE_SCROLL by default.
    assert!(screen.alternate_scroll());
    screen.advance(b"\x1b[?1007l");
    assert!(!screen.alternate_scroll());
    screen.advance(b"\x1b[?1007h");
    assert!(screen.alternate_scroll());
}

#[test]
fn alternate_scroll_payload_requires_qualified_terminal_state() {
    let mut screen = TerminalScreen::new(20, 5);
    assert!(screen.alternate_scroll());
    assert_eq!(screen.alternate_scroll_payload(1), None);

    screen.advance(b"\x1b[?1049h");
    assert_eq!(screen.alternate_scroll_payload(0), None);
    assert_eq!(
        screen.alternate_scroll_payload(2),
        Some(b"\x1b[A\x1b[A".to_vec())
    );
    assert_eq!(
        screen.alternate_scroll_payload(-1),
        Some(b"\x1b[B".to_vec())
    );

    screen.advance(b"\x1b[?1h");
    assert_eq!(screen.alternate_scroll_payload(1), Some(b"\x1bOA".to_vec()));
    assert_eq!(
        screen.alternate_scroll_payload(-1),
        Some(b"\x1bOB".to_vec())
    );

    let capped = screen.alternate_scroll_payload(20).unwrap();
    assert_eq!(capped, b"\x1bOA".repeat(8));

    screen.advance(b"\x1b[?1000h");
    assert_eq!(screen.alternate_scroll_payload(1), None);
    screen.advance(b"\x1b[?1000l");
    screen.advance(b"\x1b[?1007l");
    assert_eq!(screen.alternate_scroll_payload(1), None);
}

#[test]
fn alternate_scroll_key_bytes_respect_cursor_mode() {
    assert_eq!(alternate_scroll_key_bytes(true, false), b"\x1b[A".to_vec());
    assert_eq!(alternate_scroll_key_bytes(false, true), b"\x1bOB".to_vec());
}

#[test]
fn encode_mouse_report_sgr_and_legacy() {
    let mut screen = TerminalScreen::new(80, 24);
    assert!(encode_mouse_report(&screen, 0, 0, 0, true).is_empty());
    screen.advance(b"\x1b[?1000h");
    let legacy = encode_mouse_report(&screen, 0, 0, 0, true);
    assert_eq!(legacy, vec![0x1b, b'[', b'M', 32, 33, 33]);
    screen.advance(b"\x1b[?1006h");
    let sgr = encode_mouse_report(&screen, 0, 1, 2, true);
    assert_eq!(sgr, b"\x1b[<0;2;3M".to_vec());
}

#[test]
fn encode_mouse_report_release_motion_and_modifiers() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.advance(b"\x1b[?1000h");
    let legacy_release = encode_mouse_report(&screen, 0, 0, 0, false);
    assert_eq!(legacy_release, vec![0x1b, b'[', b'M', 35, 33, 33]);

    screen.advance(b"\x1b[?1006h");
    // SGR release reports the button that was released (0), not legacy code 3.
    let sgr_release = encode_mouse_report(&screen, 0, 3, 4, false);
    assert_eq!(sgr_release, b"\x1b[<0;4;5m".to_vec());
    let sgr_right_release = encode_mouse_report(&screen, 2, 1, 1, false);
    assert_eq!(sgr_right_release, b"\x1b[<2;2;2m".to_vec());

    let modified_motion =
        encode_mouse_report_with_modifiers(&screen, 0, 1, 2, true, true, true, true, true);
    assert_eq!(modified_motion, b"\x1b[<60;2;3M".to_vec());

    let any_motion =
        encode_mouse_report_with_modifiers(&screen, 3, 4, 5, true, true, false, false, false);
    assert_eq!(any_motion, b"\x1b[<35;5;6M".to_vec());
}

#[test]
fn graphics_iterm2_does_not_pollute_grid() {
    let mut screen = TerminalScreen::new(40, 8);
    // Minimal "PNG" base64 payload via iTerm2 inline.
    screen.advance(b"pre\x1b]1337;File=name=x.png;width=3;height=2;inline=1:UE5H\x07post");
    let snap = screen.snapshot();
    let joined = snapshot_text(&snap);
    assert!(joined.contains("pre"), "{joined:?}");
    assert!(joined.contains("post"), "{joined:?}");
    assert!(
        !joined.contains("1337") && !joined.contains("File="),
        "graphics payload leaked into grid: {joined:?}"
    );
    assert_eq!(snap.images.len(), 1);
    assert_eq!(snap.images[0].width_cells, 3);
    assert_eq!(snap.images[0].height_cells, 2);
    assert_eq!(snap.images[0].protocol, GraphicsProtocol::ITerm2);
    assert_eq!(snap.images[0].data.as_ref(), b"PNG");
}

#[test]
fn graphics_iterm2_file_without_inline_does_not_place_image() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"pre\x1b]1337;File=name=x.png;width=3;height=2:UE5H\x07post");
    let snap = screen.snapshot();
    let joined = snapshot_text(&snap);
    assert!(joined.contains("pre"), "{joined:?}");
    assert!(joined.contains("post"), "{joined:?}");
    assert!(
        !joined.contains("1337") && !joined.contains("File="),
        "download-only OSC 1337 leaked into grid: {joined:?}"
    );
    assert!(snap.images.is_empty());
}

#[test]
fn graphics_kitty_placement_appears_in_snapshot() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"\x1b_Ga=T,i=7,c=5,r=3;QUJD\x1b\\");
    let snap = screen.snapshot();
    assert_eq!(snap.images.len(), 1);
    assert_eq!(snap.images[0].protocol, GraphicsProtocol::Kitty);
    assert_eq!(snap.images[0].width_cells, 5);
    assert_eq!(snap.images[0].height_cells, 3);
    assert_eq!(snap.images[0].data.as_ref(), b"ABC");
}

#[test]
fn graphics_delete_clears_kitty_image() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"\x1b_Ga=T,i=3,c=2,r=2;QUI=\x1b\\");
    assert_eq!(screen.snapshot().images.len(), 1);
    screen.advance(b"\x1b_Ga=d,i=3\x1b\\");
    assert!(screen.snapshot().images.is_empty());
}

#[test]
fn graphics_kitty_multi_chunk_via_advance() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"\x1b_Ga=T,i=11,p=3,s=4,v=1,c=3,r=2,z=1,C=1,q=2,m=1;/wAA/wD/\x1b\\");
    assert!(screen.snapshot().images.is_empty());
    screen.advance(b"\x1b[2;5H\x1b_Gm=1;AP8AAP//\x1b");
    screen.advance(b"\\\x1b_Gm=0;AP8A/w==\x1b\\");
    let snap = screen.snapshot();
    assert_eq!(snap.images.len(), 1);
    assert_eq!(
        &snap.images[0].data[12..],
        &[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255
        ]
    );
    assert_eq!((snap.images[0].row, snap.images[0].col), (1, 4));
    assert_eq!(snap.images[0].width_cells, 3);
    assert_eq!(snap.images[0].height_cells, 2);
    assert!(snap.images[0].above_text);
    assert_eq!((snap.cursor.row, snap.cursor.col), (1, 4));
    assert!(screen.take_effects().pty_write.is_empty());

    screen.advance(b"\x1b_Ga=q,i=11,p=3\x1b\\");
    assert_eq!(
        screen.take_effects().pty_write.concat(),
        b"\x1b_Gi=11,p=3;OK\x1b\\"
    );
}

#[test]
fn graphics_kitty_uses_cursor_position_inside_synchronized_frames() {
    let mut screen = TerminalScreen::new(60, 12);
    screen.advance(b"\x1b[?1049h\x1b[12;31H");

    // A sidebar frame saves the cursor, moves it, and uploads a fixed placement.
    screen.advance(b"\x1b[?2026h\x1b7\x1b[3;24H\x1b_Ga=T,t=d,f=100,i=42,c=4,r=3,C=1,q=2,m=1;iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB\x1b\\");
    assert!(screen.snapshot().images.is_empty());
    screen.advance(b"\x1b_Gm=0;CAYAAAAfFcSJAAAADUlEQVR4nGP4z8DQAAAEgQGALFXOsAAAAABJRU5ErkJggg==\x1b\\\x1b8\x1b[?2026l");
    let snap = screen.snapshot();
    let [image] = snap.images.as_slice() else {
        panic!("expected one image in the sidebar");
    };
    assert_eq!((image.row, image.col, image.height_cells), (2, 23, 3));
    assert_eq!((snap.cursor.row, snap.cursor.col), (11, 30));

    // A redraw can move the stored image without uploading the pixels again.
    screen.advance(b"\x1b[?2026h\x1b7\x1b[5;28H\x1b_Ga=d,d=i,i=42,q=2;\x1b\\\x1b_Ga=p,i=42,c=4,r=3,C=1,q=2;\x1b\\\x1b8\x1b[?2026l");
    let snap = screen.snapshot();
    let [image] = snap.images.as_slice() else {
        panic!("expected one repositioned image");
    };
    assert_eq!((image.row, image.col, image.height_cells), (4, 27, 3));
    assert_eq!((snap.cursor.row, snap.cursor.col), (11, 30));
}

#[test]
fn text_only_synchronized_frames_stay_buffered_until_they_end() {
    let mut screen = TerminalScreen::new(20, 5);
    screen.advance(b"\x1b[?2026hcontent");
    assert_eq!(screen.snapshot().rows()[0].text, "");

    screen.advance(b"\x1b[?2026l");
    assert_eq!(screen.snapshot().rows()[0].text, "content");
}

#[test]
fn graphics_kitty_tiled_preview_keeps_each_crop_and_erases_by_placement_id() {
    use base64::Engine;

    let mut screen = TerminalScreen::new(20, 12);
    screen.advance(b"\x1b[?1049h");
    let pixels = base64::engine::general_purpose::STANDARD.encode([0_u8; 12 * 8 * 3]);
    screen.advance(format!("\x1b_Gq=2,a=t,i=42,f=24,s=12,v=8;{pixels}\x1b\\").as_bytes());
    for y in 0..8 {
        for x in 0..12 {
            let id = y * 12 + x + 1;
            screen.advance(
                format!(
                    "\x1b[{};{}H\x1b_Gq=2,a=p,i=42,p={id},x={x},y={y},w=1,h=1,c=1,r=1,C=1\x1b\\",
                    y + 2,
                    x + 3
                )
                .as_bytes(),
            );
        }
    }
    let snapshot = screen.snapshot();
    assert_eq!(snapshot.images.len(), 96);
    for (index, placement) in snapshot.images.iter().enumerate() {
        let x = index % 12;
        let y = index / 12;
        assert_eq!((placement.row, placement.col), (y + 1, x + 2));
        assert_eq!((placement.width_cells, placement.height_cells), (1, 1));
        let source = placement.source_rect.unwrap();
        assert_eq!(
            (source.x, source.y, source.width, source.height),
            (x as u32, y as u32, 1, 1)
        );
        assert!(Arc::ptr_eq(&placement.data, &snapshot.images[0].data));
        assert_eq!(placement.content_id, snapshot.images[0].content_id);
    }

    screen.advance(b"\x1b_Gq=2,a=d,d=i,i=42,p=1\x1b\\");
    let snapshot = screen.snapshot();
    assert_eq!(snapshot.images.len(), 95);
    assert_eq!((snapshot.images[0].row, snapshot.images[0].col), (1, 3));

    screen.advance(b"\x1b[2;3H\x1b_Gq=2,a=p,i=42,p=2,x=10,y=7,w=99,c=1,r=1,C=1\x1b\\");
    let snapshot = screen.snapshot();
    assert_eq!(snapshot.images.len(), 95);
    let replacement = snapshot.images.last().unwrap();
    assert_eq!((replacement.row, replacement.col), (1, 2));
    let clipped = replacement.source_rect.unwrap();
    assert_eq!(
        (clipped.x, clipped.y, clipped.width, clipped.height),
        (10, 7, 2, 1)
    );

    screen.advance(b"\x1b_Gq=2,a=d,d=I,i=42\x1b\\");
    assert!(screen.snapshot().images.is_empty());
    screen.advance(b"\x1b_Ga=p,i=42,p=1\x1b\\");
    assert_eq!(
        screen.take_effects().pty_write.concat(),
        b"\x1b_Gi=42,p=1;ENOENT\x1b\\"
    );
}

#[test]
fn graphics_same_payload_shares_content_id_across_placements() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"\x1b_Ga=T,i=7,p=1,c=2,r=1;QUJD\x1b\\");
    screen.advance(b"\x1b_Ga=T,i=8,p=2,c=2,r=1;QUJD\x1b\\");
    let snap = screen.snapshot();

    assert_eq!(snap.images.len(), 2);
    assert_ne!(snap.images[0].id, snap.images[1].id);
    assert_eq!(snap.images[0].content_id, snap.images[1].content_id);
    assert_eq!(snap.images[0].data.as_ref(), snap.images[1].data.as_ref());
}

#[test]
fn graphics_sixel_via_advance() {
    let mut screen = TerminalScreen::new(40, 8);
    // Solid red sixel column.
    screen.advance(b"\x1bP0;0;0q#0;2;100;0;0#0~\x1b\\");
    let snap = screen.snapshot();
    assert_eq!(snap.images.len(), 1);
    assert_eq!(snap.images[0].protocol, GraphicsProtocol::Sixel);
    assert!(snap.images[0].data.starts_with(b"NYAR"));
    assert!(snap.images[0].width_cells >= 1);
    assert!(snap.images[0].height_cells >= 1);
}

#[test]
fn graphics_kitty_cursor_motion_via_advance() {
    let mut screen = TerminalScreen::new(40, 8);
    // The default Kitty policy moves the cursor past the placement.
    screen.advance(b"\x1b_Ga=T,i=1,c=3,r=2;QUI=\x1b\\");
    let snap = screen.snapshot();
    assert_eq!(snap.images.len(), 1);
    // After CUD1 + CHA4: row=1, col=3 (0-based).
    assert_eq!(snap.cursor.row, 1);
    assert_eq!(snap.cursor.col, 3);
}

#[test]
fn graphics_kitty_inline_preview_scrolls_to_leave_the_prompt_below_the_image() {
    let mut screen = TerminalScreen::new(20, 5);
    // Chafa sends an empty transmit header, pixel chunks, and an empty terminator.
    screen.advance(b"\x1b[5;1H\x1b_Ga=T,f=32,s=1,v=1,c=4,r=3,m=1,q=2\x1b\\");
    screen.advance(b"\x1b_Gm=1;/wAA/w==\x1b\\");
    assert!(screen.snapshot().images.is_empty());
    screen.advance(b"\x1b_Gm=0\x1b\\\r\nprompt$");

    let snap = screen.snapshot();
    let [image] = snap.images.as_slice() else {
        panic!("expected one inline image");
    };
    assert!(image.above_text);
    assert_eq!((image.row, image.col, image.height_cells), (1, 0, 3));
    assert_eq!(snap.rows()[4].text, "prompt$");
    assert_eq!(snap.cursor.row, 4);
    assert_eq!(screen.scrollback_len(), 3);

    screen.advance(b"\r\nprompt$");
    assert_eq!(screen.snapshot().images[0].row, 0);
    assert_eq!(screen.viewport_snapshot(1).images[0].row, 1);
}

#[test]
fn graphics_kitty_no_cursor_motion_leaves_bottom_placement_clipped() {
    let mut screen = TerminalScreen::new(20, 5);
    screen.advance(b"\x1b[5;3H\x1b_Ga=T,f=24,s=1,v=1,c=4,r=3,C=1,z=-1;/wAA\x1b\\");

    let snap = screen.snapshot();
    let [image] = snap.images.as_slice() else {
        panic!("expected one fixed placement");
    };
    assert!(!image.above_text);
    assert_eq!((image.row, image.col, image.height_cells), (4, 2, 1));
    assert_eq!((snap.cursor.row, snap.cursor.col), (4, 2));
    assert_eq!(screen.scrollback_len(), 0);
}

#[test]
fn graphics_after_scroll_in_same_chunk_stays_on_live_screen() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"one\r\ntwo\r\nthree\r\n\x1b_Ga=T,i=1,c=1,r=1,C=1;QUI=\x1b\\");
    let snap = screen.snapshot();
    assert_eq!(snap.images.len(), 1);
    assert_eq!(
        snap.images[0].row, snap.cursor.row,
        "image placed after scroll should not be shifted into history"
    );
}

#[test]
fn graphics_kitty_rgb24_via_advance() {
    let mut screen = TerminalScreen::new(40, 8);
    // f=24,s=1,v=1 single red RGB pixel (base64 of FF 00 00 = /wAA)
    screen.advance(b"\x1b_Ga=T,i=1,f=24,s=1,v=1,c=1,r=1;/wAA\x1b\\");
    let snap = screen.snapshot();
    assert_eq!(snap.images.len(), 1);
    assert!(snap.images[0].data.starts_with(b"NYAR"));
    assert_eq!(&snap.images[0].data[12..16], &[255, 0, 0, 255]);
}

#[test]
fn graphics_kitty_query_via_advance() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"\x1b_Ga=t,i=4,c=1,r=1;QUI=\x1b\\");
    let effects = screen.take_effects();
    assert_eq!(effects.pty_write.len(), 1);
    assert!(
        String::from_utf8_lossy(&effects.pty_write[0]).contains("OK"),
        "{:?}",
        effects.pty_write
    );
    screen.advance(b"\x1b_Ga=q,i=4\x1b\\");
    let effects = screen.take_effects();
    assert!(
        String::from_utf8_lossy(&effects.pty_write[0]).contains("OK"),
        "{:?}",
        effects.pty_write
    );
    screen.advance(b"\x1b_Ga=q,i=99\x1b\\");
    let effects = screen.take_effects();
    assert!(
        String::from_utf8_lossy(&effects.pty_write[0]).contains("ENOENT"),
        "{:?}",
        effects.pty_write
    );
}

#[test]
fn graphics_kitty_capability_probe_replies_before_device_attributes_without_storing_data() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c");
    let effects = screen.take_effects();
    assert_eq!(effects.pty_write.len(), 2);
    assert_eq!(effects.pty_write[0], b"\x1b_Gi=31;OK\x1b\\");
    assert!(effects.pty_write[1].starts_with(b"\x1b[?"));
    assert!(screen.snapshot().images.is_empty());

    screen.advance(b"\x1b_Ga=p,i=31\x1b\\");
    assert_eq!(
        screen.take_effects().pty_write.concat(),
        b"\x1b_Gi=31;ENOENT\x1b\\"
    );
}

#[test]
fn graphics_kitty_malformed_continuation_aborts_the_transfer() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.advance(b"\x1b_Ga=T,i=7,f=24,s=2,v=1,q=1,m=1;/wAA\x1b\\");
    screen.advance(b"\x1b_Gm=1;@@@@\x1b\\");
    screen.advance(b"\x1b_Gm=0;AP8A\x1b\\");
    assert!(screen.snapshot().images.is_empty());
    assert_eq!(
        screen.take_effects().pty_write.concat(),
        b"\x1b_Gi=7;EINVAL:Invalid base64 payload\x1b\\"
    );
}

#[test]
fn encoding_gbk_output_decodes_to_grid() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.set_encoding("GBK").unwrap();
    // GBK "测"
    screen.advance(&[0xb2, 0xe2]);
    let snap = screen.snapshot();
    let joined = snapshot_text(&snap);
    assert!(joined.contains('测'), "grid={joined:?}");
}

#[test]
fn decoded_local_text_bypasses_session_charset() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.set_encoding("GBK").unwrap();

    screen.advance_decoded_text("本地提示");

    let joined = snapshot_text(&screen.snapshot());
    let compact = joined.replace(' ', "");
    assert!(compact.contains("本地提示"), "grid={joined:?}");
    assert!(!joined.contains('\u{fffd}'), "grid={joined:?}");
}

#[test]
fn encoding_gbk_output_decodes_split_multibyte_to_grid() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.set_encoding("GBK").unwrap();
    // GBK "测试" split in the middle of the first character.
    screen.advance(&[0xb2]);
    assert!(
        !snapshot_text(&screen.snapshot()).contains('\u{fffd}'),
        "incomplete byte should not render as replacement"
    );
    screen.advance(&[0xe2, 0xca, 0xd4]);
    let joined = snapshot_text(&screen.snapshot());
    assert!(
        joined.contains('测') && joined.contains('试') && !joined.contains('\u{fffd}'),
        "grid={joined:?}"
    );
}

#[test]
fn output_decoder_gbk_decodes_split_multibyte_text() {
    let mut decoder = TerminalOutputDecoder::new();
    decoder.set_encoding("GBK").unwrap();
    assert!(decoder.decode_output_text(&[0xb2]).is_empty());
    let text = decoder.decode_output_text(&[0xe2, 0xca, 0xd4]);
    assert_eq!(text, "测试");
}

#[test]
fn output_decoder_utf8_decodes_split_multibyte_text() {
    let mut decoder = TerminalOutputDecoder::new();
    let bytes = "测".as_bytes();
    assert!(decoder.decode_output_text(&bytes[..1]).is_empty());
    assert_eq!(decoder.decode_output_text(&bytes[1..]), "测");
}

#[test]
fn output_decoder_tail_keeps_only_the_last_bytes() {
    let mut decoder = TerminalOutputDecoder::new();
    assert_eq!(decoder.decode_output_text_tail(b"abcdefgh", 3), "fgh");
}

#[test]
fn output_decoder_tail_returns_everything_below_the_cap() {
    let mut decoder = TerminalOutputDecoder::new();
    assert_eq!(decoder.decode_output_text_tail(b"abc", 64), "abc");
}

/// The cap is a byte budget, but it must never slice a character in half.
#[test]
fn output_decoder_tail_snaps_to_a_character_boundary() {
    let mut decoder = TerminalOutputDecoder::new();
    // Each character is 3 bytes; a 4-byte budget can only fit the last one.
    assert_eq!(decoder.decode_output_text_tail("测试".as_bytes(), 4), "试");
}

/// Capping the *result* must not desync the decoder: a character split
/// across the chunk boundary still lands whole in the next call.
#[test]
fn output_decoder_tail_keeps_streaming_state_exact() {
    let mut decoder = TerminalOutputDecoder::new();
    let bytes = "测".as_bytes();
    let mut first = Vec::from(&b"abcdefgh"[..]);
    first.extend_from_slice(&bytes[..1]);

    assert_eq!(decoder.decode_output_text_tail(&first, 3), "fgh");
    assert_eq!(decoder.decode_output_text_tail(&bytes[1..], 64), "测");
}

/// Graphics payloads stay excluded from the text tail, exactly as they are
/// from the uncapped decode.
#[test]
fn output_decoder_tail_skips_graphics_payload() {
    let mut decoder = TerminalOutputDecoder::new();
    let text = decoder.decode_output_text_tail(b"pre\x1b_Ga=T,i=1,c=1,r=1;QUI=\x1b\\post", 64);
    assert_eq!(text, "prepost");
}

#[test]
fn output_decoder_skips_graphics_payload() {
    let mut decoder = TerminalOutputDecoder::new();
    decoder.set_encoding("GBK").unwrap();
    let text = decoder.decode_output_text(b"pre\x1b_Ga=T,i=1,c=1,r=1;QUI=\x1b\\post");
    assert_eq!(text, "prepost");
}

#[test]
fn output_decoder_skips_iterm2_graphics_payload() {
    let mut decoder = TerminalOutputDecoder::new();
    let text = decoder
        .decode_output_text(b"pre\x1b]1337;File=name=x.png;width=4;height=2;inline=1:UE5H\x07post");
    assert_eq!(text, "prepost");
}

#[test]
fn output_decoder_skips_sixel_graphics_payload() {
    let mut decoder = TerminalOutputDecoder::new();
    let text = decoder.decode_output_text(b"pre\x1bP0;0;0q#0;2;100;0;0#0~\x1b\\post");
    assert_eq!(text, "prepost");
}

#[test]
fn output_decoder_encoding_change_drops_pending_multibyte_state() {
    let mut decoder = TerminalOutputDecoder::new();
    decoder.set_encoding("GBK").unwrap();

    assert!(decoder.decode_output_text(&[0xb2]).is_empty());
    decoder.set_encoding("UTF-8").unwrap();

    assert_eq!(decoder.decode_output_text(b"ok"), "ok");
}

#[test]
fn terminal_screen_encoding_change_drops_pending_graphics_state() {
    let mut screen = TerminalScreen::new(40, 8);

    screen.advance(b"\x1b_Ga=T,i=1,c=1,r=1;QUI=");
    screen.set_encoding("GBK").unwrap();
    screen.advance(b"\x1b\\");

    assert!(
        screen.snapshot().images.is_empty(),
        "incomplete graphics should not survive an encoding switch"
    );
}

#[test]
fn encoding_outgoing_reencodes_utf8_text() {
    let mut screen = TerminalScreen::new(40, 8);
    screen.set_encoding("GBK").unwrap();
    assert_eq!(
        screen.encode_outgoing_str("测试").unwrap(),
        [0xb2, 0xe2, 0xca, 0xd4]
    );
    assert_eq!(screen.encode_outgoing(b"\x1b[A").unwrap(), b"\x1b[A");
}

#[test]
fn charset_controls_graphics_and_replies_are_independent_of_chunk_boundaries() {
    use nyaterm_core::character_encoding::CharacterEncoding;
    for (encoding, text) in [
        (CharacterEncoding::Utf8, "测试"),
        (CharacterEncoding::Gbk, "测试"),
        (CharacterEncoding::Gb18030, "测试😀"),
        (CharacterEncoding::Big5, "測試"),
        (CharacterEncoding::ShiftJis, "日本語"),
        (CharacterEncoding::EucKr, "한국어"),
    ] {
        let mut wire = b"\x1b[31m".to_vec();
        wire.extend(encoding.encode(text).unwrap());
        wire.extend_from_slice(b"\x1b[0m\x1b[2;3H\x1b]2;");
        wire.extend(encoding.encode(text).unwrap());
        wire.extend_from_slice(b"\x07\x1b_Ga=T,f=32,s=1,v=1,i=9;/wAA/w==\x1b\\");
        wire.extend_from_slice(b"\x1b_Ga=q,i=7;\x1b\\\x1b[6n");
        let mut baseline = TerminalScreen::new(30, 5);
        baseline.set_encoding(encoding.label()).unwrap();
        baseline.advance(&wire);
        let expected = baseline.snapshot();
        let expected_effects = baseline.take_effects();
        assert!(snapshot_text(&expected).contains(text));
        assert_eq!(expected.images.len(), 1);
        assert!(!expected_effects.pty_write.is_empty());
        for split in 0..=wire.len() {
            let mut screen = TerminalScreen::new(30, 5);
            screen.set_encoding(encoding.label()).unwrap();
            screen.advance(&wire[..split]);
            screen.advance(&wire[split..]);
            let snapshot = screen.snapshot();
            assert_eq!(snapshot.cursor, expected.cursor, "{encoding} split {split}");
            assert_eq!(
                snapshot.images.len(),
                expected.images.len(),
                "{encoding} split {split}"
            );
            for (actual, expected) in snapshot.images.iter().zip(&expected.images) {
                assert_eq!(actual.data, expected.data, "{encoding} split {split}");
                assert_eq!(
                    (
                        actual.row,
                        actual.col,
                        actual.width_cells,
                        actual.height_cells
                    ),
                    (
                        expected.row,
                        expected.col,
                        expected.width_cells,
                        expected.height_cells
                    ),
                    "{encoding} split {split}"
                );
            }
            for (actual, expected) in snapshot.rows().iter().zip(expected.rows()) {
                assert_eq!(actual.cells, expected.cells, "{encoding} split {split}");
                assert_eq!(
                    actual.styled_spans, expected.styled_spans,
                    "{encoding} split {split}"
                );
            }
            let effects = screen.take_effects();
            assert_eq!(
                effects.pty_write, expected_effects.pty_write,
                "{encoding} split {split}"
            );
            assert_eq!(
                effects.title, expected_effects.title,
                "{encoding} split {split}"
            );
        }
    }
}

#[test]
fn rejected_encoding_and_alias_switch_preserve_pending_characters() {
    let mut screen = TerminalScreen::new(20, 3);
    screen.set_encoding("GBK").unwrap();
    screen.advance(&[0xb2]);
    assert!(screen.set_encoding("KOI8-R").is_err());
    screen.set_encoding("CP936").unwrap();
    screen.advance(&[0xe2]);
    assert!(snapshot_text(&screen.snapshot()).contains('测'));
    let mut decoder = TerminalOutputDecoder::new();
    decoder.set_encoding("GBK").unwrap();
    assert!(decoder.decode_output_text(&[0xb2]).is_empty());
    assert!(decoder.set_encoding("UTF-16").is_err());
    decoder.set_encoding("GB2312").unwrap();
    assert_eq!(decoder.decode_output_text(&[0xe2]), "测");
}

#[test]
fn logical_input_rejects_unmappable_and_non_utf8_bytes() {
    use nyaterm_core::character_encoding::{CharacterEncoding, EncodingError};
    let mut screen = TerminalScreen::default();
    screen.set_encoding("GBK").unwrap();
    assert_eq!(
        screen.encode_outgoing_str("secret😀"),
        Err(EncodingError::UnrepresentableText(CharacterEncoding::Gbk))
    );
    assert_eq!(
        screen.encode_outgoing(&[0xff]),
        Err(EncodingError::InvalidUtf8Input)
    );
    screen.set_encoding("UTF-8").unwrap();
    assert_eq!(
        screen.encode_outgoing(&[0xff]),
        Err(EncodingError::InvalidUtf8Input)
    );
    screen.set_encoding("GB18030").unwrap();
    let encoded = screen.encode_outgoing_str("😀").unwrap();
    screen.advance(&encoded);
    assert!(snapshot_text(&screen.snapshot()).contains('😀'));
}

#[test]
fn utf8_mouse_coordinates_are_protocol_bytes_in_legacy_charset_sessions() {
    for label in ["UTF-8", "GBK", "GB18030", "Big5", "Shift_JIS", "EUC-KR"] {
        let mut screen = TerminalScreen::new(120, 120);
        screen.set_encoding(label).unwrap();
        screen.advance(b"\x1b[?1000h\x1b[?1005h");
        assert!(screen.mouse_utf8());
        assert_eq!(
            crate::encode_mouse_report(&screen, 0, 100, 110, true),
            b"\x1b[M \xc2\x85\xc2\x8f"
        );
        assert!(crate::encode_mouse_report(&screen, 0, 2015, 0, true).is_empty());
        screen.advance(b"\x1b[?1006h");
        assert_eq!(
            crate::encode_mouse_report(&screen, 0, 100, 110, true),
            b"\x1b[<0;101;111M"
        );
    }
}

#[test]
fn tab_cell_materializes_stop_columns_for_paint() {
    // The alacritty fork's `put_tab` keeps the literal tab in the starting cell
    // and leaves blank cells up to the next tab stop. The GPUI paint layer relies
    // on these exact columns: the tab span covers the tab cell plus the blanks,
    // so colored spans after it start at the stop. Changing tab handling in the
    // grid invalidates that contract.
    let mut screen = TerminalScreen::new(40, 2);
    screen.advance(b"System load:  \t\x1b[0;33;40m0.33\x1b[0m");
    let snapshot = screen.snapshot();
    let row = snapshot.row(0).unwrap();

    assert_eq!(row.cells[14].text(), "\t");
    assert!(row.cells[15].text().is_empty());
    assert_eq!(
        &row.cells[16..20]
            .iter()
            .map(|c| c.text())
            .collect::<String>(),
        "0.33"
    );
    assert!(
        row.cells[16..20]
            .iter()
            .all(|cell| cell.style.fg == Some(3) && cell.style.bg == Some(0))
    );

    // Span accounting must count the tab cell and the following blank as two
    // columns, so the colored span's background starts at the tab stop.
    assert_eq!(row.styled_spans[0].text, "System load:  \t ");
    assert_eq!(row.styled_spans[1].text, "0.33");
    assert_eq!(row.styled_spans[1].style.bg, Some(0));
}

#[test]
fn history_coordinates_distinguish_growth_from_full_buffer_rotation() {
    let mut screen = TerminalScreen::new(16, 3);
    screen.set_scrollback_limit(8);
    let initial = screen.history_state();
    screen.advance(b"0\r\n1\r\n2\r\n3\r\n4\r\n");
    let growing = screen.snapshot();
    assert!(growing.history.preserves_coordinates_from(initial));
    assert!(growing.history.scroll_count > initial.scroll_count);
    screen.advance(b"5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n");
    let full = screen.snapshot();
    assert_eq!(full.scrollback_len, 8);
    let reading = screen.viewport_snapshot(3);
    screen.advance(b"11\r\n12\r\n");
    let rotated = screen.snapshot();
    assert_eq!(rotated.scrollback_len, full.scrollback_len);
    assert_eq!(rotated.history.scrolled_since(full.history), Some(2));
    assert!(!rotated.history.preserves_coordinates_from(full.history));
    let anchored = rotated.history.reanchor_offset(full.history, 3);
    assert_eq!(anchored, 5);
    assert_eq!(screen.viewport_snapshot(anchored).line(0), reading.line(0));
    assert_eq!(rotated.history.reanchor_offset(full.history, 0), 0);
}

#[test]
fn history_changes_report_growth_and_eviction_without_changing_coordinate_contract() {
    let mut screen = TerminalScreen::new(16, 3);
    screen.set_scrollback_limit(8);
    let initial = screen.history_state();
    screen.advance(b"0\r\n1\r\n2\r\n3\r\n");
    let growing = screen.history_state();
    let change = growing.changes_since(initial).unwrap();
    assert_eq!(change.scrolled, change.grown);
    assert_eq!(change.evicted, 0);
    screen.advance(b"4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n");
    let full = screen.history_state();
    screen.advance(b"11\r\n12\r\n");
    let current = screen.history_state();
    let change = current.changes_since(full).unwrap();
    assert_eq!(change.scrolled, 2);
    assert_eq!(change.grown, 0);
    assert_eq!(change.evicted, 2);
    assert!(!current.preserves_coordinates_from(full));
    assert!(full.changes_since(current).is_none());
    screen.resize(20, 3);
    assert!(screen.history_state().changes_since(current).is_none());
}

#[test]
fn retained_history_rebase_shares_rows_and_rejects_evicted_or_mutable_windows() {
    let mut screen = TerminalScreen::new(16, 3);
    screen.set_scrollback_limit(16);
    for index in 0..20 {
        screen.advance_decoded_text(&format!("{index}\r\n"));
    }
    let old = screen.viewport_snapshot(6);
    let mutable = screen.viewport_snapshot(1);
    let oldest = screen.viewport_snapshot(16);
    screen.advance(b"20\r\n21\r\n");
    let current = screen.history_state();
    let rebased = old.reanchored_history(current).unwrap();
    assert!(std::sync::Arc::ptr_eq(&old.row_data, &rebased.row_data));
    assert_eq!(rebased.display_offset, 8);
    assert_eq!(rebased.line(0), screen.viewport_snapshot(8).line(0));
    assert!(mutable.reanchored_history(current).is_none());
    assert!(oldest.reanchored_history(current).is_none());
}

#[test]
fn history_rebase_preserves_prefetch_window_coordinates_during_growth_and_eviction() {
    let mut screen = TerminalScreen::new(16, 3);
    screen.set_scrollback_limit(32);
    for index in 0..24 {
        screen.advance_decoded_text(&format!("{index}\r\n"));
    }
    let mut snapshot = screen.viewport_snapshot_with_window(12, 2, 2);
    let original_rows = snapshot.row_data.clone();
    for index in 24..40 {
        let previous = snapshot.history;
        let old_start = snapshot.total_rows - snapshot.display_offset - snapshot.row_count();
        screen.advance_decoded_text(&format!("{index}\r\n"));
        let history = screen.history_state();
        let change = history.changes_since(previous).unwrap();
        snapshot = snapshot.reanchored_history(history).unwrap();
        assert!(std::sync::Arc::ptr_eq(&snapshot.row_data, &original_rows));
        let start = snapshot.total_rows - snapshot.display_offset - snapshot.row_count();
        assert_eq!(start, old_start - change.evicted);
        let fresh = screen.viewport_snapshot_with_window(snapshot.display_offset, 2, 2);
        for row in 0..snapshot.row_count() {
            assert_eq!(snapshot.line(row), fresh.line(row));
        }
    }
}

#[test]
fn late_history_prefetch_range_excludes_evicted_rows_and_mutable_live_rows() {
    let mut screen = TerminalScreen::new(16, 3);
    screen.set_scrollback_limit(16);
    screen.advance(&b"line\r\n".repeat(20));
    let oldest = screen.viewport_snapshot_with_window(16, 0, 8);
    let mixed = screen.viewport_snapshot_with_window(1, 4, 1);
    screen.set_logical_line_snapshots(true);
    let logical = screen.viewport_snapshot(16);
    screen.advance(b"new\r\nnew\r\n");
    let history = screen.history_state();
    assert_eq!(oldest.retained_history_row_range(history), Some(2..11));
    assert_eq!(mixed.retained_history_row_range(history), Some(0..5));
    assert!(logical.retained_history_row_range(history).is_none());
    screen.advance(&b"new\r\n".repeat(20));
    assert!(
        oldest
            .retained_history_row_range(screen.history_state())
            .is_none()
    );
    screen.advance(b"\x1bc");
    assert!(
        mixed
            .retained_history_row_range(screen.history_state())
            .is_none()
    );
}

#[test]
fn history_coordinates_reject_reset_resize_screen_switch_and_backwards_snapshots() {
    let mut screen = TerminalScreen::new(16, 3);
    screen.advance(b"0\r\n1\r\n2\r\n3\r\n");
    let before = screen.history_state();
    screen.advance(b"4\r\n");
    let after = screen.history_state();
    assert_eq!(before.scrolled_since(after), None);
    screen.advance(b"\x1b[?1049h");
    assert_eq!(screen.history_state().scrolled_since(after), None);
    screen.advance(b"\x1b[?1049l");
    let primary = screen.history_state();
    screen.resize(20, 3);
    assert_eq!(screen.history_state().scrolled_since(primary), None);
    let resized = screen.history_state();
    screen.advance(b"\x1bc");
    assert_eq!(screen.history_state().scrolled_since(resized), None);
}

#[test]
fn history_scroll_counter_wrap_preserves_a_continuous_observation() {
    let previous = super::TerminalHistoryState {
        scroll_count: u64::MAX,
        scrollback_len: 8,
        ..Default::default()
    };
    let current = super::TerminalHistoryState {
        scroll_count: 1,
        ..previous
    };
    assert_eq!(current.scrolled_since(previous), Some(2));
    assert_eq!(current.reanchor_offset(previous, 7), 8);
    assert!(!current.preserves_coordinates_from(previous));
}

#[test]
fn rows_resize_after_trimming_keeps_absolute_numbers() {
    let mut screen = TerminalScreen::new(80, 22);
    screen.set_scrollback_limit(40);
    for i in 1..=200 {
        screen.advance(format!("L{i}\r\n").as_bytes());
    }
    let check = |screen: &TerminalScreen, label: &str| {
        for offset in 0..=screen.scrollback_len() {
            let snapshot = screen.viewport_snapshot(offset);
            for row in snapshot.rows() {
                let Some(n) = row
                    .text
                    .trim()
                    .strip_prefix('L')
                    .and_then(|text| text.parse::<usize>().ok())
                else {
                    continue;
                };
                assert_eq!(
                    row.display_line_number,
                    Some(n),
                    "{label} offset {offset}: L{n} (scrollback {})",
                    screen.scrollback_len()
                );
            }
        }
    };
    check(&screen, "before");
    screen.resize(80, 30);
    check(&screen, "after grow");
    screen.resize(80, 18);
    check(&screen, "after shrink");
    for i in 201..=260 {
        screen.advance(format!("L{i}\r\n").as_bytes());
    }
    check(&screen, "after more output");
}

#[test]
fn mixed_resizes_trims_and_wraps_keep_every_line_number() {
    // Deterministic mixed workload: width reflow, row-count resize, scrollback
    // limit changes, plain text, and whitespace lines that soft-wrap. Every
    // tagged hard line must keep its absolute session number at every scroll
    // offset.
    let mut seed: u64 = 0x5eed;
    let mut next = move || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as u32
    };

    for round in 0..4 {
        let mut screen = TerminalScreen::new(80, 22);
        let mut produced = 0usize;
        for step in 0..44 {
            let action = next() % 8;
            match action {
                0 => {
                    let cols = [80, 100, 60, 120][(next() as usize) % 4];
                    screen.resize(cols, 22)
                }
                1 => {
                    let rows = [22, 18, 30][(next() as usize) % 3];
                    screen.resize(80, rows)
                }
                2 => {
                    let limit = [10000, 200, 40, 5000][(next() as usize) % 4];
                    screen.set_scrollback_limit(limit)
                }
                _ => {
                    let count = 1 + (next() as usize) % 40;
                    for _ in 0..count {
                        produced += 1;
                        let text = match next() % 6 {
                            0 => " ".repeat(10 + (next() as usize) % 200),
                            _ => format!("L{produced}"),
                        };
                        screen.advance(format!("{text}\r\n").as_bytes());
                    }
                }
            }
            for offset in 0..=screen.scrollback_len() {
                let snapshot = screen.viewport_snapshot(offset);
                for row in snapshot.rows() {
                    let Some(label) = row.text.trim().strip_prefix('L') else {
                        continue;
                    };
                    let Some(n) = label.parse::<usize>().ok() else {
                        panic!("round {round} step {step}: label {label}");
                    };
                    assert_eq!(
                        row.display_line_number,
                        Some(n),
                        "round {round} step {step} offset {offset}: content L{n} misnumbered"
                    );
                }
            }
        }
    }
}

#[test]
fn new_session_numbers_start_at_one_after_the_initial_viewport_resize() {
    // The host creates the terminal at 80x24 and immediately adopts the real
    // grid size. Row growth makes Alacritty create blank history rows and drop
    // them again, advancing the scroll epoch in the process; numbering must
    // still start at the session's first row.
    for &(cols, rows) in &[(100u16, 30u16), (100, 39), (120, 40), (80, 60), (80, 15)] {
        let mut screen = TerminalScreen::new(80, 24);
        screen.resize(cols, rows);
        let snapshot = screen.snapshot();
        assert_eq!(snapshot.line_number_base, Some(0), "{cols}x{rows}");
        assert_eq!(snapshot.cursor.row, 0, "{cols}x{rows}: cursor row");
        for (index, row) in snapshot.rows().iter().enumerate() {
            assert_eq!(
                row.display_line_number,
                Some(index + 1),
                "{cols}x{rows}: blank row {index}"
            );
        }

        let mut screen = TerminalScreen::new(80, 24);
        screen.resize(cols, rows);
        for i in 1..=10 {
            screen.advance(format!("banner {i}\r\n").as_bytes());
        }
        let full = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
        for row in full.rows() {
            let Some(label) = row.text.strip_prefix("banner ") else {
                continue;
            };
            let n = label.trim().parse::<usize>().unwrap();
            assert_eq!(
                row.display_line_number,
                Some(n),
                "{cols}x{rows}: first-screen {label} misnumbered"
            );
        }
    }
}

#[test]
fn new_session_banner_numbers_survive_subsequent_resizes() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.resize(100, 39);
    for i in 1..=5 {
        screen.advance(format!("banner {i}\r\n").as_bytes());
    }
    let check = |screen: &TerminalScreen, label: &str| {
        let snapshot = screen.snapshot();
        for row in snapshot.rows() {
            let Some(number) = row.text.strip_prefix("banner ") else {
                continue;
            };
            let number = number.trim().parse::<usize>().unwrap();
            assert_eq!(
                row.display_line_number,
                Some(number),
                "{label}: banner {number} misnumbered"
            );
        }
        assert_eq!(
            snapshot.row(0).and_then(|row| row.display_line_number),
            Some(1),
            "{label}: first row"
        );
    };
    check(&screen, "after banner");
    screen.resize(120, 40);
    check(&screen, "after columns and rows grow");
    screen.resize(80, 30);
    check(&screen, "after columns shrink and rows shrink");
    screen.resize(80, 24);
    check(&screen, "after rows shrink");
    screen.advance(b"banner 6\r\n");
    check(&screen, "after more output");
}

#[test]
fn row_signature_ignores_trailing_default_blanks_but_not_styled_ones() {
    let mut screen = TerminalScreen::new(40, 3);
    screen.advance(b"ab");
    let plain = screen.snapshot().row(0).unwrap().signature;

    screen.advance(b"\x1b[2K\rab");
    assert_eq!(screen.snapshot().row(0).unwrap().signature, plain);

    screen.advance(b"\x1b[2K\rab\x1b[44m   \x1b[0m");
    assert_ne!(screen.snapshot().row(0).unwrap().signature, plain);

    screen.advance(b"\x1b[2K\rab\x1b[0m");
    let erased_and_rewritten = screen.snapshot().row(0).unwrap().signature;
    assert_eq!(erased_and_rewritten, plain);
}

#[test]
fn osc_interruptions_invalidate_rewritten_rows_at_every_slice_boundary() {
    for interrupt in [b"\x1b".as_slice(), b"\x18\x1b", b"\x1a\x1b", b"\x1b\x1b"] {
        let mut data = b"\x1b]0;title".to_vec();
        data.extend_from_slice(interrupt);
        data.extend_from_slice(b"[HREPLACED!!\x1b[4;1H\r\n");
        for split in 0..=data.len() {
            let mut screen = TerminalScreen::new(8, 4);
            screen.advance(b"old\r\nb\r\nc\r\n");
            let before = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
            screen.advance(&data[..split]);
            screen.advance(&data[split..]);
            let after = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
            assert_eq!(after.row(0).unwrap().text, "REPLACED");
            assert_eq!(after.row(1).unwrap().text, "!!");
            assert_eq!(after.row(0).unwrap().display_line_number, Some(1));
            assert_eq!(after.row(1).unwrap().display_line_number, Some(1));
            for row in after.rows().iter().take(2) {
                let old = before
                    .rows()
                    .iter()
                    .find(|old| old.line_id == row.line_id)
                    .unwrap();
                assert_ne!(row.revision, old.revision, "split {split}");
            }
        }
    }
}

fn assert_same_retained_rows(expected: &TerminalScreen, actual: &TerminalScreen) {
    let expected = expected.viewport_snapshot_with_window(0, expected.scrollback_len(), 0);
    let actual = actual.viewport_snapshot_with_window(0, actual.scrollback_len(), 0);
    assert_eq!(expected.rows().len(), actual.rows().len());
    for (expected, actual) in expected.rows().iter().zip(actual.rows()) {
        assert_eq!(expected.text, actual.text);
        assert_eq!(expected.wrapped, actual.wrapped);
        assert_eq!(expected.wraps_to_next, actual.wraps_to_next);
        assert_eq!(expected.display_line_number, actual.display_line_number);
        assert_eq!(expected.line_id, actual.line_id);
        assert_eq!(expected.unwrapped_line_index, actual.unwrapped_line_index);
    }
}

#[test]
fn retained_rows_are_independent_of_parser_batch_boundaries() {
    for history in [0, 2, 24, 10_000] {
        for rows in [1, 2, 24, 200] {
            for cols in [3, 17] {
                let mut data = Vec::new();
                for index in 0..240 {
                    data.extend_from_slice(
                        format!("{index}:日本語-long-soft-wrap\r\n\r\n").as_bytes(),
                    );
                }
                for control in [
                    b"\x1b[3S\x1b[2T".as_slice(),
                    b"\x1b[1;2r\x1b[Hpartial\r\nscroll\r\n\x1b[r",
                    b"\x1b[2J\x1b[Hnew\r\n",
                    b"\x1b[?1049hALT\r\nwrap-wrap-wrap\x1b[?1049l",
                    b"\x1b[?2026hsynchronized\r\n\x1b[?2026l",
                ] {
                    data.extend_from_slice(control);
                }
                let make = || {
                    let mut screen = TerminalScreen::new(cols, rows);
                    screen.set_scrollback_limit(history);
                    screen.set_logical_line_snapshots(true);
                    screen
                };
                let mut whole = make();
                whole.advance(&data);
                let mut bytewise = make();
                for byte in &data {
                    bytewise.advance(std::slice::from_ref(byte));
                }
                assert_same_retained_rows(&whole, &bytewise);
                let mut random = make();
                let mut offset = 0;
                let mut seed = 7u32;
                while offset < data.len() {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let end = (offset + 1 + seed as usize % 257).min(data.len());
                    random.advance(&data[offset..end]);
                    offset = end;
                }
                assert_same_retained_rows(&whole, &random);
                for screen in [&mut whole, &mut bytewise, &mut random] {
                    screen.set_scrollback_limit(2);
                    screen.resize(cols + 2, rows + 1);
                    screen.advance(b"resize-wrap-wrap\r\n");
                }
                assert_same_retained_rows(&whole, &bytewise);
                assert_same_retained_rows(&whole, &random);
            }
        }
    }
}

#[test]
fn reset_and_alternate_generations_keep_output_from_the_same_batch() {
    for history in [0, 2, 24] {
        for reset in [b"\x1bc".as_slice(), b"\x1b[?1049h"] {
            let mut screen = TerminalScreen::new(3, 2);
            screen.set_scrollback_limit(history);
            screen.advance(b"old\r\nold\r\n");
            let mut data = reset.to_vec();
            data.extend_from_slice(b"\x1b[H");
            for _ in 0..100 {
                data.extend_from_slice(b"abcdef\r\n");
            }
            screen.advance(&data);
            assert_eq!(
                screen.snapshot().rows().last().unwrap().display_line_number,
                Some(101)
            );
            if reset != b"\x1bc" {
                screen.advance(b"\x1b[?1049l");
                assert_eq!(
                    screen.snapshot().rows().last().unwrap().display_line_number,
                    Some(3)
                );
            }
        }
    }
}

#[test]
fn non_grid_sequences_do_not_scan_signatures() {
    let mut screen = TerminalScreen::new(80, 24);
    screen.advance(b"text");
    screen.advance(b"\x1b[31m\x1b]0;title\x07\x1b[0m");
    assert_eq!(screen.last_signature_scan_count, 0);
}

#[test]
fn signature_style_runs_match_rendered_cells_across_attribute_changes() {
    let mut screen = TerminalScreen::new(17, 3);
    screen.set_scrollback_limit(24);
    for style in [
        "0",
        "1;3;4;7;9",
        "8",
        "31;44",
        "38;5;123;48;5;232",
        "38;2;1;2;3;48;2;4;5;6",
        "21",
        "0",
    ] {
        screen.advance(format!("a\x1b[{style}m日本語e\u{301}  \x1b[0mz\r\n").as_bytes());
    }
    screen.advance(b"\x1b]8;;https://example.test\x1b\\linked\x1b]8;;\x1b\\ plain");
    let snapshot = screen.viewport_snapshot_with_window(0, screen.scrollback_len(), 0);
    for row in snapshot.rows() {
        assert_eq!(row.signature, render_row_signature(&row.cells));
    }
}

#[test]
fn multiple_resets_and_alternate_entries_have_slice_independent_identities() {
    for prefix in [
        b"\x1bcfirst\r\n\x1bc".as_slice(),
        b"\x1b[?1049hfirst\r\n\x1b[?1049l\x1b[?1049h",
        b"\x1bc\x1b[?1049hfirst\x1b[?1049l\x1bc",
    ] {
        let mut data = prefix.to_vec();
        data.extend_from_slice(b"\x1b[H");
        data.extend_from_slice(&b"abcdef\r\n".repeat(100));
        let mut whole = TerminalScreen::new(3, 2);
        let mut sliced = TerminalScreen::new(3, 2);
        whole.set_scrollback_limit(2);
        sliced.set_scrollback_limit(2);
        whole.advance(&data);
        for byte in &data {
            sliced.advance(std::slice::from_ref(byte));
        }
        assert_same_retained_rows(&whole, &sliced);
    }
}

#[test]
fn ignoring_alternate_screen_keeps_full_screen_output_on_primary_scrollback() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"\x1b[?1049h");
    assert!(!screen.alternate_screen());
    for line in 1..=12 {
        screen.advance(format!("line{line}\r\n").as_bytes());
    }
    screen.advance(b"\x1b[?1049l");
    assert!(!screen.alternate_screen());
    assert!(
        screen.viewport_snapshot(0).scrollback_len > 0,
        "full-screen output must reach scrollback"
    );

    let mut standard = TerminalScreen::new(20, 4);
    standard.advance(b"\x1b[?1049h");
    assert!(standard.alternate_screen());
}

#[test]
fn enabling_alternate_screen_policy_mid_session_preserves_normal_exit() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"\x1b[?1049h");
    assert!(screen.alternate_screen());
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"\x1b[?1049l");
    assert!(!screen.alternate_screen());
}

#[test]
fn alternate_screen_switch_split_across_chunks_is_still_ignored() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"\x1b[?10");
    screen.advance(b"49hhello");
    assert!(!screen.alternate_screen());
}

#[test]
fn c0_inside_decset_must_not_bypass_filter() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"\x1b[?1049\x07h");
    assert!(
        !screen.alternate_screen(),
        "BEL is executable inside CSI, but the alternate switch must still be ignored"
    );
}

#[test]
fn valid_csi_must_not_leave_screen_dependent_on_chunking() {
    let enter = b"\x1b[?1049\x07hhello";
    let exit = b"\x1b[?1049l";
    let mut whole = TerminalScreen::new(20, 4);
    whole.set_ignore_alternate_screen(true);
    whole.advance(&[enter.as_slice(), exit.as_slice()].concat());
    let mut split = TerminalScreen::new(20, 4);
    split.set_ignore_alternate_screen(true);
    split.advance(enter);
    split.advance(exit);
    assert_eq!(
        whole.alternate_screen(),
        split.alternate_screen(),
        "same output must end on the same screen regardless of read boundaries"
    );
}

#[test]
fn cancelled_csi_must_not_join_across_removed_sequence() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"\x1b[?25\x1b[?1049hl");
    assert_eq!(screen.snapshot().row(0).unwrap().text.as_str(), "l");
}

#[test]
fn alternate_screen_policy_preserves_controls_and_survives_reset_and_reconfiguration() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"\x1b[?1049\x07;2004;1h");
    assert!(screen.take_visual_bell());
    assert!(screen.bracketed_paste());
    assert!(screen.application_cursor_keys());
    assert!(!screen.alternate_screen());
    screen.set_scrollback_limit(120);
    screen.reset_stream_state();
    screen.advance(b"\x1bc\x1b[?1049h");
    assert!(screen.ignores_alternate_screen());
    assert!(!screen.alternate_screen());
    screen.set_ignore_alternate_screen(false);
    screen.advance(b"\x1b[?1049h");
    assert!(screen.alternate_screen());
}

#[test]
fn alternate_screen_policy_preserves_unrelated_sequences_at_every_chunk_boundary() {
    let cases: &[&[u8]] = &[
        b"\x1b[?1049\x07hhello\x1b[?1049l",
        b"\x1b[?25\x1b[?1049hl",
        b"\x1b[?1049\x18h\x1b[?1049\x1ah",
        b"\x1b]0;title\x07\x1bP+qignored\x1b\\\x1b[?1049htext",
        b"\x1b[?00000000000000000000000000000000000000000000000000000000000000001049htext",
    ];
    for input in cases {
        let mut whole = TerminalScreen::new(20, 4);
        whole.set_ignore_alternate_screen(true);
        whole.advance(input);
        for split in 0..=input.len() {
            let mut sliced = TerminalScreen::new(20, 4);
            sliced.set_ignore_alternate_screen(true);
            sliced.advance(&input[..split]);
            sliced.advance(&input[split..]);
            assert!(!sliced.alternate_screen());
            assert_eq!(
                snapshot_text(&whole.snapshot()),
                snapshot_text(&sliced.snapshot()),
                "split {split}"
            );
        }
        let mut bytewise = TerminalScreen::new(20, 4);
        bytewise.set_ignore_alternate_screen(true);
        for byte in input.chunks(1) {
            bytewise.advance(byte);
        }
        assert!(!bytewise.alternate_screen());
        assert_eq!(
            snapshot_text(&whole.snapshot()),
            snapshot_text(&bytewise.snapshot())
        );
    }
}

#[test]
fn alternate_screen_policy_changes_during_partial_csi_apply_at_dispatch() {
    let mut screen = TerminalScreen::new(20, 4);
    screen.advance(b"\x1b[?10");
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"49hhello");
    assert!(!screen.alternate_screen());
    screen.advance(b"\x1b[?10");
    screen.set_ignore_alternate_screen(false);
    screen.advance(b"49h");
    assert!(screen.alternate_screen());
    screen.set_ignore_alternate_screen(true);
    screen.advance(b"\x1b[?1049l");
    assert!(!screen.alternate_screen());
}

#[test]
fn selection_search_requires_every_wrapped_segment_and_respects_block_columns() {
    use crate::search::TerminalSearchSelection;
    use crate::selection::{
        TerminalBufferCellPos as Pos, TerminalSelection, TerminalSelectionMode,
    };

    let mut screen = TerminalScreen::new(5, 3);
    screen.advance(b"abcde12345");
    let hits = |selection| {
        screen
            .search_grid_occurrences_in_selection(
                &search_query("de12"),
                1..2,
                TerminalSearchRangeMode::Intersects,
                TerminalSearchSelection::capture(selection, screen.history_state()),
            )
            .unwrap()
            .len()
    };
    let reverse = TerminalSelection::from_range(Pos::new(1, 1), Pos::new(0, 3));
    assert_eq!(hits(reverse), 1);
    assert_eq!(
        hits(TerminalSelection::from_range(
            Pos::new(0, 3),
            Pos::new(1, 0)
        )),
        0
    );
    assert_eq!(
        hits(TerminalSelection {
            mode: TerminalSelectionMode::Block,
            ..reverse
        }),
        0
    );
}

#[test]
fn selection_search_expands_wide_edges_and_excludes_evicted_rows() {
    use crate::search::TerminalSearchSelection;
    use crate::selection::{TerminalBufferCellPos as Pos, TerminalSelection};
    let mut screen = TerminalScreen::new(10, 2);
    screen.set_scrollback_limit(1);
    screen.advance("中中\r\n中中".as_bytes());
    let scope = TerminalSearchSelection::capture(
        TerminalSelection::from_range(Pos::new(0, 3), Pos::new(0, 3)),
        screen.history_state(),
    )
    .unwrap();
    let find = |screen: &TerminalScreen| {
        screen
            .search_grid_occurrences_in_selection(
                &search_query("中"),
                0..3,
                TerminalSearchRangeMode::StartsWithin,
                Some(scope),
            )
            .unwrap()
    };
    let hits = find(&screen);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].segments[0].start_col, 2);
    screen.advance("\r\n中中\r\n中中".as_bytes());
    assert!(find(&screen).is_empty());
}
