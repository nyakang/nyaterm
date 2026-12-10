use super::filename_tests::service;
use super::{SftpFileType, SftpTransferControl};
use crate::sftp_transfer_types::{SftpPathTransferOptions, SftpTransferOptions};

#[test]
fn fresh_downloads_accept_source_changes_without_reusing_the_result() -> anyhow::Result<()> {
    for promised in [false, true] {
        for size in [0, 3 * 63 * 1024] {
            for append in [false, true] {
                for change_at_end in [false, true] {
                    let (remote, files) = service("UTF-8");
                    let content = vec![7; size];
                    files
                        .lock()
                        .unwrap()
                        .contents
                        .insert(b"/file".to_vec(), content.clone());
                    let root = tempfile::tempdir()?;
                    let target = root.path().join("file");
                    let options = if promised {
                        SftpPathTransferOptions::for_promised_download(
                            SftpTransferOptions::default(),
                            SftpFileType::File,
                        )
                    } else {
                        SftpPathTransferOptions::default()
                    };
                    let peer = files.clone();
                    let mut changed = false;
                    let summary = remote.download_path_with_progress_and_path_options(
                        "/file",
                        &target,
                        SftpTransferControl::new(),
                        options.with_transfer_options(options.transfer_options().clone()),
                        move |progress| {
                            if !changed
                                && (!change_at_end || progress.bytes_transferred == size as u64)
                            {
                                changed = true;
                                let mut peer = peer.lock().unwrap();
                                peer.modified = Some(42);
                                if append {
                                    peer.contents
                                        .get_mut(b"/file".as_slice())
                                        .unwrap()
                                        .extend_from_slice(b"appended log");
                                }
                            }
                        },
                    )?;
                    assert_eq!(summary.bytes, size as u64);
                    assert_eq!(std::fs::read(&target)?, content);
                    assert_eq!(std::fs::read_dir(root.path())?.count(), 1);
                    {
                        let mut peer = files.lock().unwrap();
                        assert!(
                            peer.reads
                                .iter()
                                .all(|(offset, length)| offset + *length as u64 <= size as u64)
                        );
                        // Even if the old metadata reappears, the changed source
                        // must not have left a reusable completion checkpoint.
                        peer.modified = None;
                        peer.contents.insert(b"/file".to_vec(), vec![8; size]);
                        peer.reads.clear();
                        peer.open_flags.clear();
                    }
                    remote.download_path_with_progress_and_path_options(
                        "/file",
                        &target,
                        SftpTransferControl::new(),
                        options.with_transfer_options(options.transfer_options().clone()),
                        |_| {},
                    )?;
                    assert_eq!(std::fs::read(&target)?, vec![8; size]);
                    assert_eq!(files.lock().unwrap().open_flags.len(), 1);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn downloads_without_a_reported_size_read_to_eof_when_the_source_grows() -> anyhow::Result<()> {
    let (remote, files) = service("UTF-8");
    {
        let mut peer = files.lock().unwrap();
        peer.omit_size = true;
        peer.contents.insert(b"/file".to_vec(), b"initial".to_vec());
    }
    let root = tempfile::tempdir()?;
    let target = root.path().join("file");
    let peer = files.clone();
    let summary = remote.download_file_with_progress_and_control_options(
        "/file",
        &target,
        SftpTransferControl::new(),
        SftpTransferOptions::default(),
        move |progress| {
            if progress.bytes_transferred == 0 {
                let mut peer = peer.lock().unwrap();
                peer.contents
                    .get_mut(b"/file".as_slice())
                    .unwrap()
                    .extend_from_slice(b" appended");
                peer.modified = Some(42);
            }
        },
    )?;
    assert_eq!(std::fs::read(&target)?, b"initial appended");
    assert_eq!(summary.bytes, 16);
    Ok(())
}
