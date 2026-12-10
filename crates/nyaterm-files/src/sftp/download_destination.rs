//! Explicit single-file downloads freeze destination authorization before connecting.
use crate::download_path::{
    DownloadTargetAccess, FileIdentity, open_without_following, target_exists,
};
use crate::sftp_transfer_types::SftpPathTransferOptions;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum DownloadDestinationError {
    #[error("Download destination requires an absolute ordinary filesystem filename")]
    InvalidPath,
    #[error("Download destination must be a regular file, not a link or special file")]
    InvalidFile,
    #[error("Download destination already exists")]
    DestinationExists,
    #[error("Download destination or its parent changed during transfer")]
    DestinationChanged,
    #[error("Download destination is unavailable")]
    Unavailable(#[source] std::io::Error),
}

/// Created on a blocking worker. The resolved parent and existing target identity
/// stay fixed through connection setup and all automatic retries.
pub struct SftpDownloadDestination {
    path: PathBuf,
    parent_identity: FileIdentity,
    access: DownloadTargetAccess,
}

impl SftpDownloadDestination {
    pub fn prepare(path: &Path, overwrite: bool) -> Result<Self, DownloadDestinationError> {
        let raw = path.to_str().ok_or(DownloadDestinationError::InvalidPath)?;
        if !path.is_absolute()
            || raw.ends_with(['/', '\\'])
            || raw
                .split(['/', '\\'])
                .any(|part| matches!(part, "." | ".."))
        {
            return Err(DownloadDestinationError::InvalidPath);
        }
        #[cfg(windows)]
        {
            use std::path::Prefix;
            if !matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _)))
            {
                return Err(DownloadDestinationError::InvalidPath);
            }
        }
        for component in path.components() {
            if let Component::Normal(name) = component {
                crate::download_path::validate_name(
                    name.to_str().ok_or(DownloadDestinationError::InvalidPath)?,
                )
                .map_err(|_| DownloadDestinationError::InvalidPath)?;
            }
        }
        let filename = path
            .file_name()
            .ok_or(DownloadDestinationError::InvalidPath)?;
        let parent = path
            .parent()
            .ok_or(DownloadDestinationError::InvalidPath)?
            .canonicalize()
            .map_err(DownloadDestinationError::Unavailable)?;
        if !parent.is_dir() {
            return Err(DownloadDestinationError::InvalidPath);
        }
        let path = parent.join(filename);
        let parent_identity =
            FileIdentity::from_path(&parent).map_err(DownloadDestinationError::Unavailable)?;
        let access = if target_exists(&path).map_err(DownloadDestinationError::Unavailable)? {
            if !overwrite {
                return Err(DownloadDestinationError::DestinationExists);
            }
            let metadata =
                std::fs::symlink_metadata(&path).map_err(DownloadDestinationError::Unavailable)?;
            if !metadata.is_file() {
                return Err(DownloadDestinationError::InvalidFile);
            }
            let file = open_without_following(&path, false, false)
                .map_err(|_| DownloadDestinationError::InvalidFile)?;
            let metadata = file
                .metadata()
                .map_err(DownloadDestinationError::Unavailable)?;
            if !metadata.is_file() {
                return Err(DownloadDestinationError::InvalidFile);
            }
            DownloadTargetAccess::ReplaceKnownTarget(
                FileIdentity::from_file(&file).map_err(DownloadDestinationError::Unavailable)?,
                Some((
                    metadata.len(),
                    metadata
                        .modified()
                        .map_err(DownloadDestinationError::Unavailable)?,
                )),
            )
        } else {
            DownloadTargetAccess::CreateNew
        };
        let destination = Self {
            path,
            parent_identity,
            access,
        };
        destination.validate()?;
        Ok(destination)
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn validate(&self) -> Result<(), DownloadDestinationError> {
        let parent = self
            .path
            .parent()
            .ok_or(DownloadDestinationError::InvalidPath)?;
        if FileIdentity::from_path(parent).ok().as_ref() != Some(&self.parent_identity) {
            return Err(DownloadDestinationError::DestinationChanged);
        }
        match &self.access {
            DownloadTargetAccess::CreateNew => {
                if target_exists(&self.path).map_err(DownloadDestinationError::Unavailable)? {
                    return Err(DownloadDestinationError::DestinationExists);
                }
            }
            DownloadTargetAccess::ReplaceKnownTarget(identity, stamp) => {
                let file = open_without_following(&self.path, false, false)
                    .map_err(|_| DownloadDestinationError::DestinationChanged)?;
                let metadata = file
                    .metadata()
                    .map_err(DownloadDestinationError::Unavailable)?;
                if !metadata.is_file()
                    || FileIdentity::from_file(&file).ok().as_ref() != Some(identity)
                    || stamp.is_some_and(|(length, modified)| {
                        metadata.len() != length || metadata.modified().ok() != Some(modified)
                    })
                {
                    return Err(DownloadDestinationError::DestinationChanged);
                }
            }
        }
        Ok(())
    }

    pub(super) fn authorize(&self, options: &SftpPathTransferOptions) -> anyhow::Result<()> {
        self.validate()?;
        let mut runtime = options.download_runtime()?;
        runtime.track_directory(self.path.parent().expect("validated parent"))?;
        runtime.authorize_file(&self.path, self.access.clone());
        Ok(())
    }
}
