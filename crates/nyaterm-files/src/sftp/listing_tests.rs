//! Directory listing request windows, raw paths and reply ordering.

use super::filename_tests::{Files, StatRequest, service};
use crate::sftp::{RemoteFilePath, SftpFileEntry, SftpService};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

// These waits only prevent a broken implementation from hanging the test.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

fn controlled_listing(
    service: SftpService,
    files: &Arc<Mutex<Files>>,
    drive: impl FnOnce(&mpsc::Receiver<StatRequest>) -> anyhow::Result<()>,
) -> anyhow::Result<Vec<SftpFileEntry>> {
    let (started, requests) = mpsc::channel();
    files.lock().unwrap().stat_started = Some(started);
    std::thread::scope(move |scope| {
        let pending_requests = requests;
        let worker = scope.spawn(move || service.list_dir_path(&RemoteFilePath::new("/dir")));
        let driven = drive(&pending_requests);
        // Dropping queued tickets and disconnecting future notifications opens
        // every reply gate before joining, including when the driver fails.
        drop(pending_requests);
        let entries = worker.join().expect("directory listing thread panicked")?;
        driven?;
        Ok(entries)
    })
}

#[test]
fn symlink_targets_resolve_concurrently() -> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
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
    }
    let entries = controlled_listing(service, &files, |requests| {
        let pending = (0..8)
            .map(|_| requests.recv_timeout(REQUEST_TIMEOUT))
            .collect::<Result<Vec<_>, _>>()?;
        for request in pending {
            request.reply()?;
        }
        Ok(())
    })?;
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
    assert_eq!(max_active, 8);
    Ok(())
}

#[test]
fn symlink_stat_failure_does_not_affect_other_links() -> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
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
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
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
    }
    let entries = controlled_listing(service, &files, |requests| {
        // Fill the whole window before releasing any reply. Continue driving
        // subsequent requests so the bound is checked across multiple windows.
        let pending = (0..16)
            .map(|_| requests.recv_timeout(REQUEST_TIMEOUT))
            .collect::<Result<Vec<_>, _>>()?;
        for request in pending {
            request.reply()?;
        }
        for _ in 16..40 {
            requests.recv_timeout(REQUEST_TIMEOUT)?.reply()?;
        }
        Ok(())
    })?;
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
    assert_eq!(files.max_active_stats, 16);
    assert_eq!(files.active_stats, 0);
    Ok(())
}

#[test]
fn listing_returns_entries_when_all_symlink_stats_fail() -> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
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

#[test]
fn compatibility_mode_keeps_directory_links_on_servers_rejecting_parallel_stats()
-> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    assert!(service.config.sftp.compatibility_mode);
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/target"].map(|path| path.as_bytes().to_vec()));
        for index in 0..8 {
            files.links.insert(
                format!("/dir/link{index}").into_bytes(),
                b"/dir/target".to_vec(),
            );
        }
        files.reject_parallel_stats = true;
    }
    let entries = controlled_listing(service, &files, |requests| {
        for _ in 0..8 {
            requests.recv_timeout(REQUEST_TIMEOUT)?.reply()?;
        }
        Ok(())
    })?;
    assert_eq!(entries.len(), 9);
    assert!(entries.iter().all(SftpFileEntry::is_directory));
    assert_eq!(files.lock().unwrap().max_active_stats, 1);
    Ok(())
}

#[test]
fn reversed_stat_replies_preserve_raw_paths_target_kinds_and_directory_order() -> anyhow::Result<()>
{
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
    let directory_link = b"/dir/z-dir-\x80".to_vec();
    let file_link = b"/dir/a-file-\x81".to_vec();
    let failed_link = b"/dir/m-fail-\x82".to_vec();
    {
        let mut files = files.lock().unwrap();
        files
            .directories
            .extend(["/dir", "/dir/directory"].map(|path| path.as_bytes().to_vec()));
        files.contents.insert(b"/dir/file".to_vec(), Vec::new());
        files.links.extend([
            (directory_link.clone(), b"/dir/directory".to_vec()),
            (file_link.clone(), b"/dir/file".to_vec()),
            (failed_link.clone(), b"/dir/directory".to_vec()),
        ]);
        files.fail_stat_paths.insert(failed_link.clone());
    }
    let entries = controlled_listing(service, &files, |requests| {
        let pending = (0..3)
            .map(|_| requests.recv_timeout(REQUEST_TIMEOUT))
            .collect::<Result<Vec<_>, _>>()?;
        let mut paths = pending
            .iter()
            .map(|request| request.path.clone())
            .collect::<Vec<_>>();
        paths.sort();
        let mut expected = vec![
            directory_link.clone(),
            file_link.clone(),
            failed_link.clone(),
        ];
        expected.sort();
        assert_eq!(paths, expected);
        // Each ticket waits until its response is written before the next
        // ticket opens, forcing wire replies into reverse request order.
        for request in pending.into_iter().rev() {
            request.reply()?;
        }
        Ok(())
    })?;
    for (path, is_directory) in [
        (directory_link, true),
        (file_link, false),
        (failed_link, false),
    ] {
        let token = URL_SAFE_NO_PAD.encode(path);
        let entry = entries
            .iter()
            .find(|entry| entry.raw_path_token.as_deref() == Some(token.as_str()))
            .expect("raw symlink path missing");
        assert_eq!(entry.symlink_target_is_directory, is_directory);
    }
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["directory", "z-dir-�", "a-file-�", "file", "m-fail-�"]
    );
    Ok(())
}
