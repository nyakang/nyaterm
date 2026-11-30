use crate::TerminalScreen;
use crate::graphics::{GraphicsEvent, GraphicsSegmentRef};
use crate::synchronized_output::{Output, PENDING_LIMIT, SynchronizedOutput};

const STORE: &[u8] = b"\x1b_Ga=t,f=24,s=1,v=1,i=42,q=2;/wAA\x1b\\";
const PLACE: &[u8] = b"\x1b_Ga=p,i=42,c=4,r=3,C=1,q=2;\x1b\\";

#[test]
fn store_only_graphics_keeps_preceding_text_buffered_until_frame_end() {
    let mut screen = TerminalScreen::new(20, 5);
    screen.advance(b"old");
    screen.advance(b"\x1b[?2026h\rnew");
    screen.advance(STORE);
    assert_eq!(screen.snapshot().rows()[0].text, "old");
    screen.advance(b"\x1b[?2026l");
    assert_eq!(screen.snapshot().rows()[0].text, "new");
}

#[test]
fn graphics_keeps_following_remote_and_local_text_buffered_until_frame_end() {
    let mut screen = TerminalScreen::new(20, 5);
    screen.advance(b"old");
    screen.advance(b"\x1b[?2026h");
    screen.advance(STORE);
    screen.advance(b"\rnew");
    screen.advance_decoded_text(" local");
    assert_eq!(screen.snapshot().rows()[0].text, "old");
    screen.advance(b"\x1b[?2026l");
    assert_eq!(screen.snapshot().rows()[0].text, "new local");
}

#[test]
fn image_replacement_and_screen_switch_commit_together_at_every_byte_boundary() {
    let frame = [
        b"\x1b[?2026h\x1b[?1049h\rnew\x1b7\x1b[3;4H".as_slice(),
        b"\x1b_Ga=d,d=i,i=42,q=2;\x1b\\",
        PLACE,
        b"\x1b8\x1b[?2026l",
    ]
    .concat();
    for split in 0..frame.len() {
        let mut screen = TerminalScreen::new(20, 8);
        screen.advance(b"old");
        screen.advance(STORE);
        screen.advance(PLACE);
        let before = screen.snapshot();
        screen.advance(&frame[..split]);
        assert_eq!(screen.snapshot(), before, "split {split}");
        assert!(!screen.alternate_screen());
        screen.advance(&frame[split..]);
        let after = screen.snapshot();
        assert!(screen.alternate_screen());
        assert_eq!(after.rows()[0].text, "new");
        assert_eq!((after.cursor.row, after.cursor.col), (0, 3));
        assert_eq!(after.images.len(), 1);
        assert_eq!((after.images[0].row, after.images[0].col), (2, 3));
    }
}

#[test]
fn bytewise_chunked_upload_uses_final_chunk_cursor_and_preserves_old_frame() {
    let mut screen = TerminalScreen::new(20, 8);
    screen.advance(b"old");
    let before = screen.snapshot();
    let frame = b"\x1b[?2026h\rnew\x1b_Ga=T,f=24,s=1,v=1,c=2,r=2,C=1,m=1,q=2;\x1b\\\x1b[4;6H\x1b_Gm=0;/wAA\x1b\\\x1b[?2026l";
    for (index, byte) in frame.iter().enumerate() {
        screen.advance(&[*byte]);
        if index + 1 < frame.len() {
            assert_eq!(screen.snapshot(), before, "byte {index}");
        }
    }
    let after = screen.snapshot();
    assert_eq!(after.rows()[0].text, "new");
    assert_eq!((after.images[0].row, after.images[0].col), (3, 5));
    assert_eq!((after.cursor.row, after.cursor.col), (3, 5));
}

#[test]
fn consecutive_frames_and_repeated_begin_do_not_publish_the_next_frame() {
    let mut screen = TerminalScreen::new(20, 8);
    screen.advance(b"old\x1b[?2026h\rone\x1b[?2026l\x1b[?2026h\rtwo");
    screen.advance(STORE);
    screen.advance(b"\x1b[?2026h\rnew");
    assert_eq!(screen.snapshot().rows()[0].text, "one");
    screen.advance(b"\x1b[?2026l");
    assert_eq!(screen.snapshot().rows()[0].text, "new");
}

#[test]
fn combined_private_modes_commit_without_leaving_vte_buffered() {
    let mut screen = TerminalScreen::new(20, 8);
    screen.advance(b"old\x1b[?2026;25h\rnew");
    screen.advance(STORE);
    assert_eq!(screen.snapshot().rows()[0].text, "old");
    screen.advance(b"\x1b[?2026;25l!");
    assert_eq!(screen.snapshot().rows()[0].text, "new!");
}

#[test]
fn frame_overflow_releases_graphics_and_text_in_order_and_resumes_output() {
    let mut screen = TerminalScreen::new(20, 8);
    screen.advance(STORE);
    screen.advance(b"\x1b[?2026h\x1b[3;4H");
    screen.advance(PLACE);
    // SGR creates no output while exercising the byte budget.
    screen.advance(&b"\x1b[0m".repeat(PENDING_LIMIT / 4 + 1));
    screen.advance(b"done");
    let snapshot = screen.snapshot();
    assert_eq!(snapshot.images.len(), 1);
    assert_eq!((snapshot.images[0].row, snapshot.images[0].col), (2, 3));
    assert_eq!(snapshot.rows()[2].text, "   done");
    screen.advance(b"\x1b[?2026l!");
    assert_eq!(screen.snapshot().rows()[2].text, "   done!");
}

#[test]
fn event_overhead_counts_toward_the_pending_budget() {
    let mut output = SynchronizedOutput::default();
    output.advance(GraphicsSegmentRef::Terminal(b"\x1b[?2026h"), |_| {});
    let mut released = 0;
    let count = PENDING_LIMIT / size_of::<crate::graphics::GraphicsSegment>() + 1;
    for _ in 0..count {
        output.advance(
            GraphicsSegmentRef::Event(GraphicsEvent::Query {
                image_id: Some(42),
                placement_id: None,
            }),
            |segment| {
                if matches!(segment, Output::Segment(GraphicsSegmentRef::Event(_))) {
                    released += 1;
                }
            },
        );
    }
    assert_eq!(released, count);
    assert!(!output.active);
    assert_eq!(output.pending_bytes, 0);
}

#[test]
fn clear_and_stream_reset_discard_uncommitted_text_and_images() {
    for clear in [false, true] {
        let mut screen = TerminalScreen::new(20, 8);
        screen.advance(b"old\x1b[?2026h\rnew");
        screen.advance(STORE);
        screen.advance(PLACE);
        if clear {
            screen.clear();
        } else {
            screen.reset_stream_state();
        }
        screen.advance(b"\x1b[?2026l\rnext");
        let snapshot = screen.snapshot();
        assert_eq!(snapshot.rows()[0].text, "next");
        assert!(snapshot.images.is_empty());
        assert!(screen.parser.sync_timeout().sync_timeout().is_none());
    }
}

#[test]
fn resize_and_encoding_changes_commit_before_changing_interpretation() {
    for resize in [false, true] {
        let mut screen = TerminalScreen::new(20, 8);
        screen.advance(b"old\x1b[?2026h\rnew\x1b[3;4H");
        screen.advance(STORE);
        screen.advance(PLACE);
        // An equivalent charset is a no-op and must not end the frame.
        screen.set_encoding("UTF-8").unwrap();
        assert_eq!(screen.snapshot().rows()[0].text, "old");
        if resize {
            screen.resize(21, 8);
        } else {
            screen.set_encoding("GBK").unwrap();
        }
        let snapshot = screen.snapshot();
        assert_eq!(snapshot.rows()[0].text, "new");
        // Width reflow deliberately clears placements; encoding changes do not.
        let expected_images = usize::from(!resize);
        assert_eq!(snapshot.images.len(), expected_images);
        if !resize {
            assert_eq!((snapshot.images[0].row, snapshot.images[0].col), (2, 3));
        }
        screen.advance(b"\x1b[?2026l!");
        assert_eq!(screen.snapshot().images.len(), expected_images);
    }
}
