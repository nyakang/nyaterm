use super::{MAX_OSC_BUF, OscStripper};

#[test]
fn cwd_reports_survive_every_split_and_mixed_terminators_without_swallowing_output() {
    let input = "before\x1b]9;9;D:\\中文;100%\x1b\\middle\x1b]7;file://localhost/tmp/a%20b\x07after\x1b]9;message\x07\x1b[31mred";
    let expected = b"beforemiddleafter\x1b]9;message\x07\x1b[31mred";
    for split in 0..=input.len() {
        let mut stripper = OscStripper::new("unused", None);
        let first = stripper.push(&input.as_bytes()[..split]);
        let second = stripper.push(&input.as_bytes()[split..]);
        let paths: Vec<_> = first
            .cwd_paths
            .into_iter()
            .chain(second.cwd_paths)
            .collect();
        assert_eq!(paths, [r"D:\中文;100%", "/tmp/a b"]);
        let visible: Vec<_> = first
            .visible
            .into_iter()
            .chain(second.visible)
            .chain(stripper.flush())
            .collect();
        assert_eq!(visible, expected);
    }
    let mut stripper = OscStripper::new("unused", None);
    let mut paths = Vec::new();
    let mut visible = Vec::new();
    for byte in input.as_bytes() {
        let output = stripper.push(&[*byte]);
        paths.extend(output.cwd_paths);
        visible.extend(output.visible);
    }
    assert_eq!(paths, [r"D:\中文;100%", "/tmp/a b"]);
    assert_eq!(visible, expected);
}

#[test]
fn invalid_and_oversized_reports_never_produce_a_cwd_event() {
    let mut stripper = OscStripper::new("unused", None);
    for input in [
        b"\x1b]9;9;relative\x07".to_vec(),
        b"\x1b]9;9;C:\\\xff\x07".to_vec(),
        format!("\x1b]9;9;C:\\{}\x07", "x".repeat(MAX_OSC_BUF)).into_bytes(),
    ] {
        assert!(stripper.push(&input).cwd_paths.is_empty());
    }
    assert_eq!(stripper.push(b"\x1b]9;9;D:\\ok\x07").cwd_paths, [r"D:\ok"]);
}

#[test]
fn a_report_after_a_large_plain_output_chunk_retains_its_split_escape_prefix() {
    let mut stripper = OscStripper::new("unused", None);
    let mut plain = vec![b'x'; MAX_OSC_BUF + 1];
    plain.push(b'\x1b');
    let output = stripper.push(&plain);
    assert_eq!(output.visible, &plain[..plain.len() - 1]);
    assert_eq!(
        stripper.push(b"]9;9;C:\\folder\x07").cwd_paths,
        [r"C:\folder"]
    );
}
