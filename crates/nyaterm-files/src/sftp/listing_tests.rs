//! Tests for directory listing speed.
//!
//! The byte-level fake SFTP server in `filename_tests` records the peak
//! number of in-flight STAT requests, so this test can observe *how* a
//! listing talks to the server, not just what it returns.
//!
//! Request kind codes (SFTP v3): 17 = STAT.

use super::filename_tests::service;
use crate::sftp::RemoteFilePath;
use std::time::Duration;

const STAT: u8 = 17;

#[test]
fn symlink_targets_resolve_concurrently() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0", "/dir/target1"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file2".to_vec(), b"data".to_vec());
        for index in 0..8 {
            let target = if index % 2 == 0 {
                format!("/dir/target{}", index % 2)
            } else {
                "/dir/file2".to_string()
            };
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                target.into_bytes(),
            );
        }
        // Each STAT takes 50ms server-side. A sequential client would
        // spend 8 x 50ms here; a pipelined client spends about 50ms.
        files.request_delay.insert(STAT, Duration::from_millis(50));
    }
    let entries = service.list_dir_path(&RemoteFilePath::new("/dir"))?;
    assert_eq!(entries.len(), 11);
    for index in 0..8 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert_eq!(
            entry.symlink_target_is_directory,
            index % 2 == 0,
            "link{index} target kind is wrong"
        );
    }
    let max_active = files.lock().unwrap().max_active_stats;
    assert!(
        max_active > 1,
        "symlink STATs ran sequentially (peak in flight: {max_active})"
    );
    Ok(())
}
