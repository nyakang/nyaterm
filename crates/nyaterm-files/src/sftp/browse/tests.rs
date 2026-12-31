use crate::file_browser::browse::BrowseEvent;
use crate::sftp::filename_tests::service;
use crate::sftp::{RemoteFilePath, SftpTransferControl};
use std::sync::{Arc, mpsc};
use std::time::Duration;

#[test]
fn browse_publishes_entries_before_link_classification_and_preserves_raw_paths()
-> anyhow::Result<()> {
    let (mut service, files) = service("UTF-8");
    service.config.sftp.compatibility_mode = false;
    let (stats_tx, stats) = mpsc::channel();
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/dir".to_vec());
        files.directories.insert(b"/dir/target".to_vec());
        files.contents.insert(b"/dir/\xff".to_vec(), vec![1]);
        files
            .links
            .insert(b"/dir/link".to_vec(), b"/dir/target".to_vec());
        files.stat_started = Some(stats_tx);
    }
    let (tx, events) = mpsc::channel();
    std::thread::scope(|scope| -> anyhow::Result<()> {
        let worker = scope.spawn(move || {
            service.browse_directory(
                &RemoteFilePath::new("/dir"),
                SftpTransferControl::new(),
                Arc::new(move |event| {
                    let _ = tx.send(event);
                }),
            )
        });
        let stat = stats.recv_timeout(Duration::from_secs(5))?;
        let BrowseEvent::Entries(entries) = events.recv_timeout(Duration::from_secs(5))? else {
            panic!("entries first")
        };
        assert_eq!(entries.len(), 3);
        assert!(
            entries
                .iter()
                .any(|entry| entry.remote_path().raw_path().unwrap().as_deref()
                    == Some(b"/dir/\xff"))
        );
        assert!(
            events.try_recv().is_err(),
            "listing must await the held link result"
        );
        stat.reply()?;
        let BrowseEvent::Links(links) = events.recv_timeout(Duration::from_secs(5))? else {
            panic!("link metadata")
        };
        assert_eq!(links.len(), 1);
        assert!(links[0].1);
        assert!(matches!(
            events.recv_timeout(Duration::from_secs(5))?,
            BrowseEvent::Complete
        ));
        worker.join().unwrap()?;
        Ok(())
    })?;
    assert_eq!(files.lock().unwrap().open_handles, 0);
    Ok(())
}

#[test]
fn browse_cancellation_does_not_publish_a_complete_directory() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    let (stats_tx, stats) = mpsc::channel();
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/dir".to_vec());
        files.links.insert(b"/dir/link".to_vec(), b"/dir".to_vec());
        files.stat_started = Some(stats_tx);
    }
    let control = SftpTransferControl::new();
    let worker_control = control.clone();
    let (tx, events) = mpsc::channel();
    std::thread::scope(|scope| -> anyhow::Result<()> {
        let worker = scope.spawn(move || {
            service.browse_directory(
                &RemoteFilePath::new("/dir"),
                worker_control,
                Arc::new(move |event| {
                    let _ = tx.send(event);
                }),
            )
        });
        let stat = stats.recv_timeout(Duration::from_secs(5))?;
        control.cancel();
        assert!(worker.join().unwrap().is_err());
        drop(stat);
        assert!(
            !events
                .try_iter()
                .any(|event| matches!(event, BrowseEvent::Complete))
        );
        Ok(())
    })
}

#[test]
fn browse_keeps_compatibility_link_requests_serial() -> anyhow::Result<()> {
    let (service, files) = service("UTF-8");
    {
        let mut files = files.lock().unwrap();
        files.directories.insert(b"/dir".to_vec());
        files.reject_parallel_stats = true;
        for index in 0..20 {
            files
                .links
                .insert(format!("/dir/link{index}").into_bytes(), b"/dir".to_vec());
        }
    }
    let (tx, events) = mpsc::channel();
    service.browse_directory(
        &RemoteFilePath::new("/dir"),
        SftpTransferControl::new(),
        Arc::new(move |event| {
            let _ = tx.send(event);
        }),
    )?;
    assert_eq!(files.lock().unwrap().max_active_stats, 1);
    assert_eq!(
        events
            .try_iter()
            .filter_map(|event| match event {
                BrowseEvent::Links(links) => Some(links),
                _ => None,
            })
            .flatten()
            .filter(|(_, directory)| *directory)
            .count(),
        20
    );
    Ok(())
}

#[test]
fn sftp_only_properties_and_pickers_share_listing_names_without_exec() -> anyhow::Result<()> {
    use crate::sftp::editor_save_tests::seeded_peer;
    use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
    for supported in [false, true] {
        let (mut service, _) = seeded_peer(false, supported);
        service.config.runtime_mode = SshRuntimeMode::Sftp;
        let path = RemoteFilePath::new("/file.txt");
        let properties = service.remote_file_properties(&path)?;
        let (owner, group) = if supported {
            ("www", "dev")
        } else {
            ("1000", "1000")
        };
        assert_eq!(properties.uid, Some(1000));
        assert_eq!(properties.gid, Some(1000));
        assert_eq!(properties.owner, owner);
        assert_eq!(properties.group, group);
        let entries = service.list_dir_path(&RemoteFilePath::new("/"))?;
        assert_eq!(entries[0].owner, owner);
        assert_eq!(entries[0].group, group);
        for (database, expected) in [("passwd", owner), ("group", group)] {
            let catalog = service.list_remote_identities(database)?;
            if supported {
                assert_eq!(catalog.len(), 1);
                assert_eq!(catalog[0].name, expected);
                assert_eq!(catalog[0].id, 1000);
            } else {
                assert!(catalog.is_empty());
            }
        }
    }
    Ok(())
}

#[test]
fn sftp_only_single_identity_updates_preserve_the_other_id() -> anyhow::Result<()> {
    use crate::sftp::{SftpAttributeUpdate, editor_save_tests::seeded_service};
    use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
    let (mut service, _) = seeded_service(false);
    service.config.runtime_mode = SshRuntimeMode::Sftp;
    let path = RemoteFilePath::new("/file.txt");
    for (owner, group, expected) in [
        (Some("1001"), None, (1001, 1000)),
        (None, Some("42"), (1001, 42)),
    ] {
        service.update_remote_path_attributes(
            &path,
            SftpAttributeUpdate {
                owner: owner.map(str::to_owned),
                group: group.map(str::to_owned),
                ..Default::default()
            },
        )?;
        let props = service.remote_file_properties(&path)?;
        assert_eq!((props.uid, props.gid), (Some(expected.0), Some(expected.1)));
    }
    Ok(())
}

#[test]
fn streaming_sftp_only_listing_supplies_names_for_legacy_server_properties() -> anyhow::Result<()> {
    use crate::sftp::editor_save_tests::seeded_service;
    use nyaterm_core::models::ssh_runtime::SshRuntimeMode;
    let (mut service, files) = seeded_service(false);
    service.config.runtime_mode = SshRuntimeMode::Sftp;
    files.lock().unwrap().listing_text =
        Some("-rw-r--r-- 1 www dev 3 Jan 01 00:00 file.txt".into());
    let (tx, rx) = mpsc::channel();
    service.browse_directory(
        &RemoteFilePath::new("/"),
        SftpTransferControl::new(),
        Arc::new(move |event| tx.send(event).unwrap()),
    )?;
    let Some(BrowseEvent::Identities { owners, groups }) = rx.try_iter().last() else {
        panic!("missing identity event")
    };
    assert_eq!(owners[&1000], "www");
    assert_eq!(groups[&1000], "dev");
    let properties = service.remote_file_properties(&RemoteFilePath::new("/file.txt"))?;
    assert_eq!(properties.owner, "www");
    assert_eq!(properties.group, "dev");
    assert_eq!(service.list_remote_identities("group")?[0].name, "dev");
    Ok(())
}
