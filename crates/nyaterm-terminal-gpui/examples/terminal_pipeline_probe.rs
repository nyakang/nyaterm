//! Synthetic CPU stages. Run in release mode, compare paired process runs.
use nyaterm_terminal::{
    TerminalScreen, TerminalSearchDirection, TerminalSearchQuery, TerminalSearchRangeMode,
};
use nyaterm_terminal_gpui::geometry::terminal_line_number_digits;
use nyaterm_terminal_gpui::gutter::{TerminalTimestampFormatter, terminal_gutter_labels};
use std::hint::black_box;
use std::time::Instant;

fn measure<T>(case: &str, repeats: usize, mut run: impl FnMut() -> T) {
    for _ in 0..3 {
        black_box(run());
    }
    for sample in 0..11 {
        let start = Instant::now();
        for _ in 0..repeats {
            black_box(run());
        }
        println!(
            "{case},{sample},{}",
            start.elapsed().as_nanos() / repeats as u128
        );
    }
}

fn main() {
    println!("case,sample,ns");
    let mut screen = TerminalScreen::new(120, 40);
    screen.set_scrollback_limit(12000);
    screen.advance(&b"INFO user@nyaterm status=200 /synthetic/path user@nyaterm\r\n".repeat(10000));
    let snapshot = screen.snapshot();
    let formatter = TerminalTimestampFormatter::new("YYYY-MM-DD HH:mm:ss.SSS");
    for (case, timestamps, numbers) in [
        ("numbers", false, true),
        ("timestamps", true, false),
        ("both", true, true),
    ] {
        measure(case, 300, || {
            let digits = terminal_line_number_digits(black_box(&snapshot));
            for (index, row) in snapshot.rows().iter().enumerate() {
                black_box(terminal_gutter_labels(
                    Some(row),
                    index + 1,
                    timestamps,
                    numbers,
                    digits,
                    &formatter,
                ));
            }
        });
    }
    for (case, pattern, regex, case_sensitive, rows, expected) in [
        ("find-miss", "missing", false, false, 10000, 0),
        ("find-dense", "user", false, false, 10000, 1000),
        ("find-regex", "status=[0-9]+", true, false, 10000, 1000),
        ("selected-visible", "user", false, true, 40, 80),
        ("selected-miss", "missing", false, true, 10000, 0),
        ("selected-dense", "user", false, true, 10000, 2000),
    ] {
        let selected = case.starts_with("selected");
        let query = TerminalSearchQuery {
            pattern: pattern.into(),
            regex,
            case_sensitive,
            whole_word: false,
            direction: TerminalSearchDirection::Forward,
            limit: if selected { 2000 } else { 1000 },
        };
        let run = || {
            if selected {
                black_box(
                    screen
                        .search_grid_in_absolute_range(&query, 0..rows)
                        .unwrap(),
                )
                .len()
            } else {
                black_box(
                    screen
                        .search_grid_occurrences_in_absolute_range(
                            &query,
                            0..rows,
                            TerminalSearchRangeMode::StartsWithin,
                        )
                        .unwrap(),
                )
                .len()
            }
        };
        assert_eq!(run(), expected);
        measure(case, if rows == 40 { 100 } else { 3 }, run);
    }
    let mut commands = TerminalScreen::new(120, 40);
    commands.set_scrollback_limit(12000);
    let command =
        b"\x1b]133;A\x07$ \x1b]133;B\x07echo hi\x1b]133;C\x07\r\none\r\ntwo\r\n\x1b]133;D;0\x07";
    commands.advance(&command.repeat(3000));
    let retained = commands.snapshot();
    let blocks = &retained.command_blocks;
    assert_eq!(blocks.len(), 3000);
    measure("commands", 100, || commands.snapshot());
    commands.set_collapsed_commands(blocks.iter().rev().take(8).map(|block| block.id).collect());
    let folded = commands.snapshot();
    assert!(folded.display_rows.as_ref().unwrap().has_folds());
    measure("folds", 100, || commands.snapshot());
}
