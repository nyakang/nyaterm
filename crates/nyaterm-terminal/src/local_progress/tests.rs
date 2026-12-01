use super::{LocalProgressCommand, LocalProgressFrame, progress_line, width};
use crate::TerminalScreen;

fn frame(ratio: Option<f64>) -> LocalProgressFrame {
    LocalProgressFrame {
        title: "Sending: 中文-file.bin".into(),
        amount: "42 MB".into(),
        ratio,
        elapsed_secs: 3661,
        speed: "4 MB/s".into(),
        status: String::new(),
    }
}

#[test]
fn updates_replace_one_row_and_finish_before_the_shell_prompt() {
    let mut screen = TerminalScreen::new(80, 8);
    screen.advance(b"$ rz\r\nrz waiting\r");
    screen.apply_local_progress(LocalProgressCommand::Begin {
        id: 1,
        frame: frame(Some(0.)),
    });
    for percent in 1..100 {
        screen.apply_local_progress(LocalProgressCommand::Update {
            id: 1,
            frame: frame(Some(percent as f64 / 100.)),
        });
    }
    assert_eq!(screen.scrollback_len(), 0);
    let mut done = frame(Some(1.));
    done.status = "Completed".into();
    screen.apply_local_progress(LocalProgressCommand::Finish { id: 1, frame: done });
    screen.advance(b"$ echo ok\r\nok");
    let text = screen.all_text().unwrap();
    assert!(text.contains("rz waiting"));
    assert_eq!(text.matches("Sending:").count(), 1);
    assert_eq!(text.matches('%').count(), 1);
    assert!(text.contains("100%"));
    assert!(text.find("Completed").unwrap() < text.find("$ echo ok").unwrap());
    assert!(!screen.apply_local_progress(LocalProgressCommand::Update {
        id: 1,
        frame: frame(Some(0.2))
    }));
    assert!(!screen.apply_local_progress(LocalProgressCommand::Begin {
        id: 1,
        frame: frame(None)
    }));
}

#[test]
fn resize_never_leaves_wrapped_progress_fragments() {
    let mut screen = TerminalScreen::new(100, 12);
    screen.advance(b"keep this output\r\n");
    screen.apply_local_progress(LocalProgressCommand::Begin {
        id: 1,
        frame: frame(Some(0.82)),
    });
    // Application grids have at least 20 columns; also exercise narrow grids
    // that can still represent a two-cell glyph. One-cell formatting is tested
    // separately without asking the upstream grid to reflow wide characters.
    for cols in [20, 8, 2, 70, 10, 100] {
        screen.resize(cols, 12);
        let rows = screen.all_text_rows();
        assert!(rows.iter().filter(|(text, _)| text.contains('%')).count() <= 1);
    }
    let text = screen.all_text().unwrap();
    assert_eq!(text.matches("82%").count(), 1);
    assert_eq!(text.matches("MB/s").count(), 1);
    assert!(text.contains("keep this output"));
}

#[test]
fn interleaved_output_is_never_erased_and_reconnect_retires_the_token() {
    let mut screen = TerminalScreen::new(80, 10);
    screen.apply_local_progress(LocalProgressCommand::Begin {
        id: 1,
        frame: frame(Some(0.2)),
    });
    screen.advance(b"remote notice");
    screen.apply_local_progress(LocalProgressCommand::Update {
        id: 1,
        frame: frame(Some(0.3)),
    });
    assert!(screen.all_text().unwrap().contains("remote notice"));
    screen.retire_local_progress();
    screen.advance(b"new shell$ ");
    assert!(!screen.apply_local_progress(LocalProgressCommand::Finish {
        id: 1,
        frame: frame(Some(1.))
    }));
    assert!(screen.all_text().unwrap().contains("new shell$"));
}

#[test]
fn local_progress_preserves_parser_styles_modes_and_saved_cursor() {
    let mut screen = TerminalScreen::new(100, 10);
    screen.advance(b"\x1b[31m\x1b[?1h\x1b[?2004h\x1b7\x1b]2;remote");
    let template = screen.term.grid().cursor.template.clone();
    let mode = *screen.term.mode();
    let mut progress = frame(Some(0.5));
    progress.title = "evil\x1b[2J\r\nfile".into();
    screen.apply_local_progress(LocalProgressCommand::Begin {
        id: 1,
        frame: progress.clone(),
    });
    screen.apply_local_progress(LocalProgressCommand::Finish {
        id: 1,
        frame: progress,
    });
    assert_eq!(screen.term.grid().cursor.template, template);
    assert_eq!(*screen.term.mode(), mode);
    assert!(
        screen
            .all_text()
            .unwrap()
            .contains("evil\\u{1b}[2J\\r\\nfile")
    );
    // The unfinished remote OSC was not consumed/reset by local progress.
    screen.advance(b" title\x07\x1b8X");
    assert_eq!(screen.snapshot().cursor.row, 0);
    assert_eq!(screen.snapshot().cursor.col, 1);
    let effects = screen.take_effects();
    assert_eq!(effects.title.as_deref(), Some("remote title"));
    assert!(effects.pty_write.is_empty());
}

#[test]
fn unknown_sizes_and_narrow_unicode_statuses_fit_in_cells() {
    for cols in 0..100 {
        for ratio in [None, Some(0.), Some(0.5), Some(3.), Some(f64::NAN)] {
            let mut progress = frame(ratio);
            progress.status = "正在取消".into();
            assert!(width(&progress_line(&progress, cols)) <= cols);
        }
    }
    let mut progress = frame(None);
    progress.amount = "0 B".into();
    assert!(progress_line(&progress, 80).starts_with("0 B"));
    assert!(!progress_line(&progress, 80).contains('%'));
}
