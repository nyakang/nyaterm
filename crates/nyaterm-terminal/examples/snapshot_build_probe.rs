//! Measure rebuilding rows separately from parsing and highlighter computation.
use nyaterm_terminal::TerminalScreen;
use std::hint::black_box;
use std::time::Instant;

fn main() {
    println!("case,sample,ns");
    for (case, input) in [
        (
            "ascii",
            "worker 12345 request=GET /api status=200".to_owned(),
        ),
        (
            "mixed",
            "worker 12345 服务正常 🙂 e\u{301} status=200".to_owned(),
        ),
        ("wrap", "argument ".repeat(908)),
    ] {
        let mut screen = TerminalScreen::new(120, 40);
        screen.advance(format!("{input}\r\n").repeat(40).as_bytes());
        let build = || {
            let (snapshot, stats) = screen.viewport_snapshot_with_stats(0);
            assert_eq!(stats.rebuilt_rows, 40);
            black_box(snapshot);
        };
        for _ in 0..10 {
            build();
        }
        for sample in 0..11 {
            let start = Instant::now();
            for _ in 0..100 {
                build();
            }
            println!("{case},{sample},{}", start.elapsed().as_nanos() / 100);
        }
    }
}
