//! Real WSL filesystem regression. Run explicitly on Windows with WSL installed.
#![cfg(windows)]

use nyaterm_files::file_browser::{
    FileBrowserBackendKind, FileBrowserService, file_browser_path_eq,
    local_shell_cwd_to_browser_path_with_distro,
};
use nyaterm_files::remote_file::RemoteTextWriteResult;
use nyaterm_files::sftp::{RemoteFilePath, SftpTransferControl};
use nyaterm_files::sftp_transfer_types::{SftpPathTransferOptions, SftpTransferOptions};
use nyaterm_transport::local_shell::LocalShellPathStyle;
use std::process::Command;

#[test]
#[ignore = "requires WSL; defaults to Ubuntu, override with NYATERM_TEST_WSL_DISTRO"]
fn wsl_unc_browser_operates_on_case_distinct_guest_directories() {
    let distro = std::env::var("NYATERM_TEST_WSL_DISTRO").unwrap_or_else(|_| "Ubuntu".into());
    let mapped = |path: &str| {
        local_shell_cwd_to_browser_path_with_distro(LocalShellPathStyle::Wsl, path, Some(&distro))
            .expect("representable WSL path")
    };
    // /var/tmp survives a distribution start (which may remount/clear /tmp).
    // The guard owns only this randomly named test directory, including on failure.
    let root = tempfile::Builder::new()
        .prefix("nyaterm-wsl-browser-")
        .tempdir_in(mapped("/var/tmp"))
        .expect("WSL temporary directory");
    let guest_root = format!(
        "/var/tmp/{}",
        root.path().file_name().unwrap().to_str().unwrap()
    );
    let output = Command::new("wsl.exe")
        .args(["--distribution", &distro, "--exec", "/bin/mkdir", "--"])
        .args([
            format!("{guest_root}/Project"),
            format!("{guest_root}/project"),
        ])
        .output()
        .expect("create Linux case-distinct fixtures");
    assert!(
        output.status.success(),
        "WSL fixture setup failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let service = FileBrowserService::local();
    let backend = FileBrowserBackendKind::Local;
    let root_path = RemoteFilePath::new(mapped(&guest_root));
    let upper = service.child_path(&root_path, "Project").unwrap();
    let lower = service.child_path(&root_path, "project").unwrap();
    assert!(!file_browser_path_eq(
        backend,
        &upper.display_path,
        &lower.display_path
    ));
    let entries = service.list_dir_path(&root_path).unwrap();
    assert_eq!(entries.len(), 2);
    for name in ["Project", "project"] {
        assert!(entries.iter().any(|entry| entry.name == name));
    }
    assert_ne!(entries[0].identity_key(), entries[1].identity_key());
    let upper_file = service.child_path(&upper, "marker.txt").unwrap();
    let lower_file = service.child_path(&lower, "marker.txt").unwrap();
    for (path, content) in [(&upper_file, "UPPER"), (&lower_file, "lower")] {
        service.create_file_remote_path(path, None).unwrap();
        assert!(matches!(
            service
                .write_text_document_path(path, content, None, true)
                .unwrap(),
            RemoteTextWriteResult::Saved { .. }
        ));
        assert_eq!(
            service
                .read_file_bytes_path(path, 64)
                .unwrap()
                .content_bytes,
            content.as_bytes()
        );
    }
    assert_eq!(
        service
            .read_text_document_path(&upper_file, 64)
            .unwrap()
            .content,
        "UPPER"
    );
    service
        .validate_copy_destination(&upper, &service, &lower, true)
        .unwrap();
    assert!(
        service
            .validate_copy_destination(&upper, &service, &upper, true)
            .is_err()
    );

    let host = tempfile::tempdir().unwrap();
    for existing in [false, true] {
        let target = host.path().join(if existing { "existing" } else { "new" });
        if existing {
            std::fs::create_dir(&target).unwrap();
            std::fs::write(target.join("keep.txt"), b"untouched").unwrap();
        }
        let error = service
            .download_remote_path_with_progress_and_path_options(
                &root_path,
                target.clone(),
                SftpTransferControl::new(),
                SftpPathTransferOptions::default(),
                |_| {},
            )
            .unwrap_err();
        assert!(matches!(
            error.downcast_ref(),
            Some(nyaterm_files::file_browser::FileTransferEntryError::InvalidDestination)
        ));
        if existing {
            assert_eq!(
                std::fs::read(target.join("keep.txt")).unwrap(),
                b"untouched"
            );
            assert_eq!(std::fs::read_dir(target).unwrap().count(), 1);
        } else {
            assert!(!target.exists());
        }
    }
    // A WSL destination can represent both names and must not apply NTFS folding.
    let guest_copy = tempfile::Builder::new()
        .prefix("nyaterm-wsl-copy-")
        .tempdir_in(mapped("/var/tmp"))
        .unwrap();
    let copied = guest_copy.path().join("copied");
    service
        .upload_remote_path_with_progress_and_path_options(
            root.path().to_path_buf(),
            &RemoteFilePath::new(copied.to_str().unwrap()),
            SftpTransferControl::new(),
            SftpPathTransferOptions::default(),
            |_| {},
        )
        .unwrap();
    assert_eq!(
        std::fs::read(copied.join("Project/marker.txt")).unwrap(),
        b"UPPER"
    );
    assert_eq!(
        std::fs::read(copied.join("project/marker.txt")).unwrap(),
        b"lower"
    );
    guest_copy.close().unwrap();

    let new_dir = service.child_path(&lower, "新建 notes").unwrap();
    service.create_dir_remote_path(&new_dir, None).unwrap();
    assert!(service.list_dir_path(&new_dir).unwrap().is_empty());
    let source = host.path().join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("data.bin"), [0_u8, 1, 255]).unwrap();
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    std::fs::File::options()
        .write(true)
        .open(source.join("data.bin"))
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let options = SftpPathTransferOptions::default()
        .with_transfer_options(SftpTransferOptions::default().with_preserve_timestamps(true));
    let guest = service.child_path(&new_dir, "uploaded").unwrap();
    let upload = service
        .upload_remote_path_with_progress_and_path_options(
            source,
            &guest,
            SftpTransferControl::new(),
            options.clone(),
            |_| {},
        )
        .unwrap();
    assert_eq!(upload.bytes, 3);
    assert_eq!(
        std::fs::read(std::path::Path::new(&guest.display_path).join("data.bin")).unwrap(),
        [0, 1, 255]
    );
    assert_eq!(
        std::fs::metadata(std::path::Path::new(&guest.display_path).join("data.bin"))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    let downloaded = host.path().join("downloaded");
    let download = service
        .download_remote_path_with_progress_and_path_options(
            &guest,
            downloaded.clone(),
            SftpTransferControl::new(),
            options,
            |_| {},
        )
        .unwrap();
    assert_eq!(download.bytes, 3);
    assert_eq!(
        std::fs::read(downloaded.join("data.bin")).unwrap(),
        [0, 1, 255]
    );
    assert_eq!(
        std::fs::metadata(downloaded.join("data.bin"))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    assert!(file_browser_path_eq(
        backend,
        &service.parent_path(&new_dir).unwrap().display_path,
        &lower.display_path
    ));
    let renamed = service.child_path(&lower, "renamed.txt").unwrap();
    service
        .rename_remote_paths_no_replace(&lower_file, &renamed)
        .unwrap();
    assert_eq!(
        service
            .read_file_bytes_path(&renamed, 64)
            .unwrap()
            .content_bytes,
        b"lower"
    );
    assert_eq!(
        service
            .read_file_bytes_path(&upper_file, 64)
            .unwrap()
            .content_bytes,
        b"UPPER"
    );
    service.delete_remote_path(&renamed).unwrap();
    service.delete_remote_path(&new_dir).unwrap();
    assert!(service.list_dir_path(&lower).unwrap().is_empty());
    assert_eq!(service.list_dir_path(&upper).unwrap().len(), 1);
    service.delete_remote_path(&upper_file).unwrap();
    service.delete_remote_path(&upper).unwrap();
    service.delete_remote_path(&lower).unwrap();
    assert!(service.list_dir_path(&root_path).unwrap().is_empty());
    root.close().expect("clean up the owned test directory");
}
