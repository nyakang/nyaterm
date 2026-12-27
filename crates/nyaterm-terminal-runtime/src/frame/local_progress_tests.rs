use super::TerminalFramePipeline;
use super::frame_commands::{TerminalFrameCommand, push_terminal_frame_command};
use nyaterm_terminal::local_progress::{LocalProgressCommand, LocalProgressFrame};
use std::collections::VecDeque;

#[test]
fn local_block_preserves_pending_input_and_later_shell_echo() {
    let pipe = TerminalFramePipeline::default();
    pipe.submit_output("s", b"host$ pending".to_vec(), "UTF-8", 100);
    pipe.submit_local_block("s".into(), "Background SSH\nresult".into());
    pipe.submit_output("s", b"-more".to_vec(), "UTF-8", 100);
    let text = futures::executor::block_on(pipe.request_all_text("s".into()))
        .unwrap()
        .unwrap();
    assert!(text.contains("Background SSH\nresult\nhost$ pending-more"));
}

fn frame(ratio: f64) -> LocalProgressFrame {
    LocalProgressFrame {
        title: "local file".into(),
        amount: "1 MB".into(),
        ratio: Some(ratio),
        elapsed_secs: 1,
        speed: "1 MB/s".into(),
        status: String::new(),
    }
}

#[test]
fn local_progress_coalesces_only_adjacent_updates_for_the_same_token() {
    let mut queue = VecDeque::new();
    for ratio in [0.1, 0.2, 0.3] {
        push_terminal_frame_command(
            &mut queue,
            TerminalFrameCommand::LocalProgress {
                session_id: "s".into(),
                command: Box::new(LocalProgressCommand::Update {
                    id: 1,
                    frame: frame(ratio),
                }),
            },
        );
    }
    assert_eq!(queue.len(), 1);
    push_terminal_frame_command(
        &mut queue,
        TerminalFrameCommand::ResizeSession {
            session_id: "s".into(),
            cols: 30,
            rows: 5,
        },
    );
    for id in [1, 2] {
        push_terminal_frame_command(
            &mut queue,
            TerminalFrameCommand::LocalProgress {
                session_id: "s".into(),
                command: Box::new(LocalProgressCommand::Update {
                    id,
                    frame: frame(0.4),
                }),
            },
        );
    }
    assert_eq!(queue.len(), 4);
}

#[test]
fn local_progress_survives_window_transfer_and_finishes_before_remote_output() {
    let source = TerminalFramePipeline::default();
    source.submit_output("s", b"rz waiting\r\n".to_vec(), "UTF-8", 100);
    source.submit_local_progress(
        "s".into(),
        LocalProgressCommand::Begin {
            id: 1,
            frame: frame(0.2),
        },
    );
    let session = source.take_session_for_transfer("s").unwrap().unwrap();
    let destination = TerminalFramePipeline::default();
    destination
        .insert_sessions_from_transfer(vec![("s".into(), session)])
        .unwrap();
    destination.resize_session("s", 40, 10);
    destination.submit_local_progress(
        "s".into(),
        LocalProgressCommand::Finish {
            id: 1,
            frame: frame(1.),
        },
    );
    destination.submit_output("s", b"shell$ ".to_vec(), "UTF-8", 100);
    destination.submit_local_progress(
        "s".into(),
        LocalProgressCommand::Update {
            id: 1,
            frame: frame(0.1),
        },
    );
    let text = futures::executor::block_on(destination.request_all_text("s".into()))
        .unwrap()
        .unwrap();
    assert_eq!(text.matches("local file").count(), 1);
    assert_eq!(text.matches('%').count(), 1);
    assert!(text.find("rz waiting").unwrap() < text.find("100%").unwrap());
    assert!(text.find("100%").unwrap() < text.find("shell$").unwrap());
}
