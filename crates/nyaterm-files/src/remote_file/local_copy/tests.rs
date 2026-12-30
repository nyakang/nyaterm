use super::{NamePolicy, execute_with_policy, set_directory_modified};
use crate::file_browser::FileBrowserService;
use crate::remote_file::{FileCopyRequest, FileTransferEndpoint};
use crate::sftp::{RemoteFilePath, SftpTransferControl};
use crate::sftp_transfer_types::{SftpPathTransferOptions, SftpTransferOptions};
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

#[test]
fn uploads_and_downloads_honor_file_and_nested_directory_timestamp_settings() {
    for preserve in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir_all(source.join("nested/empty")).unwrap();
        fs::write(source.join("nested/data.bin"), [0_u8, 1, 255]).unwrap();
        let modified = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(source.join("nested/data.bin"))
            .unwrap()
            .set_modified(modified)
            .unwrap();
        for relative in ["nested/empty", "nested", ""] {
            set_directory_modified(&source.join(relative), modified).unwrap();
        }
        let options = SftpPathTransferOptions::default().with_transfer_options(
            SftpTransferOptions::default().with_preserve_timestamps(preserve),
        );
        let service = FileBrowserService::local();
        let uploaded = root.path().join("uploaded");
        let remote = RemoteFilePath::new(uploaded.to_str().unwrap());
        let upload = service
            .upload_remote_path_with_progress_and_path_options(
                source,
                &remote,
                SftpTransferControl::new(),
                options.clone(),
                |_| {},
            )
            .unwrap();
        assert_eq!(upload.bytes, 3);
        let downloaded = root.path().join("downloaded");
        let download = service
            .download_remote_path_with_progress_and_path_options(
                &remote,
                downloaded.clone(),
                SftpTransferControl::new(),
                options,
                |_| {},
            )
            .unwrap();
        assert_eq!(download.bytes, 3);
        for target in [uploaded, downloaded] {
            assert_eq!(
                fs::read(target.join("nested/data.bin")).unwrap(),
                [0, 1, 255]
            );
            for relative in ["nested/data.bin", "nested/empty", "nested", ""] {
                let actual = fs::metadata(target.join(relative))
                    .unwrap()
                    .modified()
                    .unwrap();
                assert_eq!(
                    actual == modified,
                    preserve,
                    "{relative}: preserve={preserve}"
                );
            }
        }
    }
}

#[test]
fn overwriting_a_file_preserves_its_requested_source_time() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    fs::write(&source, b"new").unwrap();
    fs::write(&target, b"previous contents").unwrap();
    let modified = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    FileCopyRequest {
        source: FileTransferEndpoint::Local(source),
        destination: FileTransferEndpoint::Local(target.clone()),
        control: SftpTransferControl::new(),
        options: SftpPathTransferOptions::default()
            .with_transfer_options(SftpTransferOptions::default().with_preserve_timestamps(true)),
    }
    .execute()
    .unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(fs::metadata(target).unwrap().modified().unwrap(), modified);
}

#[test]
fn destination_name_comparison_preserves_sensitive_names_and_folds_insensitive_names() {
    for case_insensitive in [false, true] {
        let policy = NamePolicy {
            case_insensitive,
            windows_names: false,
        };
        assert_eq!(
            policy.key(OsStr::new("Readme")).unwrap() == policy.key(OsStr::new("README")).unwrap(),
            case_insensitive
        );
        assert_eq!(
            policy.key(OsStr::new("é.txt")).unwrap()
                == policy.key(OsStr::new("e\u{301}.txt")).unwrap(),
            case_insensitive
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn nested_case_collisions_fail_before_creating_or_overwriting_any_destination() {
    use crate::file_browser::FileTransferEntryError;

    for directories in [false, true] {
        for existing in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("source");
            let nested = source.join("nested");
            fs::create_dir_all(&nested).unwrap();
            for name in ["Readme", "README"] {
                if directories {
                    fs::create_dir(nested.join(name)).unwrap();
                    fs::write(nested.join(name).join("data"), name).unwrap();
                } else {
                    fs::write(nested.join(name), name).unwrap();
                }
            }
            let target = root.path().join("target");
            if existing {
                fs::create_dir_all(target.join("nested")).unwrap();
                fs::write(target.join("nested/Readme"), b"keep this").unwrap();
            }
            // Exercise the production planner on Linux with Windows target semantics;
            // creating the case-distinct source does not require WSL on this platform.
            let error = execute_with_policy(
                FileCopyRequest {
                    source: FileTransferEndpoint::Local(source.clone()),
                    destination: FileTransferEndpoint::Local(target.clone()),
                    control: SftpTransferControl::new(),
                    options: SftpPathTransferOptions::default(),
                },
                |_| {},
                NamePolicy {
                    case_insensitive: true,
                    windows_names: false,
                },
            )
            .unwrap_err();
            assert!(matches!(
                error.downcast_ref(),
                Some(FileTransferEntryError::InvalidDestination)
            ));
            if existing {
                assert_eq!(
                    fs::read(target.join("nested/Readme")).unwrap(),
                    b"keep this"
                );
                assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
                assert_eq!(fs::read_dir(target.join("nested")).unwrap().count(), 1);
            } else {
                assert!(!target.exists());
            }
            // A case-sensitive destination must retain both source names.
            let sensitive = root.path().join("sensitive");
            FileCopyRequest {
                source: FileTransferEndpoint::Local(source),
                destination: FileTransferEndpoint::Local(sensitive.clone()),
                control: SftpTransferControl::new(),
                options: SftpPathTransferOptions::default(),
            }
            .execute()
            .unwrap();
            assert_eq!(fs::read_dir(sensitive.join("nested")).unwrap().count(), 2);
        }
    }
}

#[cfg(windows)]
#[test]
fn windows_destination_policy_keeps_wsl_aliases_case_sensitive() {
    for destination in [
        r"\\wsl.localhost\Ubuntu\home\user",
        r"\\wsl$\ubuntu\home\user",
        r"\\?\UNC\wsl.localhost\Ubuntu\home\user",
        "//WSL.LOCALHOST/Ubuntu/home/user",
    ] {
        let names = NamePolicy::for_destination(Path::new(destination));
        assert!(!names.case_insensitive);
        assert!(!names.windows_names);
    }
    for destination in [r"C:\Downloads", r"\\server\share", r"\\?\C:\Downloads"] {
        let names = NamePolicy::for_destination(Path::new(destination));
        assert!(names.case_insensitive);
        assert!(names.windows_names);
        assert!(names.key(OsStr::new("CON.txt")).is_err());
    }
}

#[cfg(not(windows))]
#[test]
fn native_destination_policy_retains_platform_comparison_rules() {
    let names = NamePolicy::for_destination(Path::new("/tmp/destination"));
    assert_eq!(names.case_insensitive, cfg!(target_os = "macos"));
    assert!(!names.windows_names);
}
