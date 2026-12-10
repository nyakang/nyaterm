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
