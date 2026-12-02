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

#[test]
fn symlink_stat_failure_does_not_affect_other_links() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file".to_vec(), b"data".to_vec());
        for index in 0..4 {
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                b"/dir/target0".to_vec(),
            );
        }
        // Only link1's STAT fails: it must degrade to "not a
        // directory" while the other links still resolve.
        files.fail_stat_paths.insert(b"/dir/link1".to_vec());
    }
    let entries = service.list_dir_path(&RemoteFilePath::new("/dir"))?;
    assert_eq!(entries.len(), 6);
    for index in 0..4 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert_eq!(
            entry.symlink_target_is_directory,
            index != 1,
            "link{index} target kind is wrong"
        );
    }
    Ok(())
}

#[test]
fn symlink_stats_are_bounded_with_many_links() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0", "/dir/target1"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file".to_vec(), b"data".to_vec());
        for index in 0..40 {
            let target = if index % 2 == 0 {
                "/dir/target0"
            } else {
                "/dir/target1"
            };
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                target.as_bytes().to_vec(),
            );
        }
        files.request_delay.insert(STAT, Duration::from_millis(50));
    }
    let started = std::time::Instant::now();
    let entries = service.list_dir_path(&RemoteFilePath::new("/dir"))?;
    let elapsed = started.elapsed();
    assert_eq!(entries.len(), 43);
    for index in 0..40 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert!(
            entry.symlink_target_is_directory,
            "link{index} target should be a directory"
        );
    }
    let files = files.lock().unwrap();
    assert!(
        files.max_active_stats > 1,
        "symlink STATs ran sequentially (peak in flight: {})",
        files.max_active_stats
    );
    assert!(
        files.max_active_stats <= 16,
        "symlink STATs were not bounded (peak in flight: {})",
        files.max_active_stats
    );
    // 40 sequential 50ms round trips would take ~2s; bounded batches
    // take ~150ms. Keep a wide margin for loaded runners.
    assert!(
        elapsed < Duration::from_millis(1000),
        "listing took {elapsed:?}; concurrency did not batch the STATs"
    );
    Ok(())
}

#[test]
fn listing_returns_entries_when_all_symlink_stats_fail() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target0"].map(|path| path.as_bytes().to_vec()));
        files
            .contents
            .insert(b"/dir/file".to_vec(), b"data".to_vec());
        for index in 0..4 {
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                b"/dir/target0".to_vec(),
            );
            files
                .fail_stat_paths
                .insert(format!("/dir/link{index}").into_bytes());
        }
    }
    let entries = service.list_dir_path(&RemoteFilePath::new("/dir"))?;
    assert_eq!(entries.len(), 6);
    for index in 0..4 {
        let entry = entries
            .iter()
            .find(|entry| entry.name == format!("link{index}"))
            .expect("symlink entry missing");
        assert!(
            !entry.symlink_target_is_directory,
            "link{index} must degrade to not-a-directory when its STAT fails"
        );
    }
    // The plain file and the target directory are unaffected.
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "file" && !entry.symlink_target_is_directory)
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "target0" && entry.is_directory())
    );
    Ok(())
}
