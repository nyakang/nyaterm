use nyaterm_core::{SecretString, session_export::SessionExportOptions};
use nyaterm_store::{StoreBlockingClient, StoreDomain, session_export::ExportPlan};
use rust_xlsxwriter::XlsxError;
use std::{
    io,
    path::{Path, PathBuf},
};
use time::{OffsetDateTime, macros::format_description};

#[derive(Clone)]
pub(super) struct Pending {
    pub plan: ExportPlan,
    path: PathBuf,
}

pub(super) struct SessionExportReport {
    pub count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    Password,
    Stale,
    Read,
    File,
    Exists,
    Limit,
}

impl Failure {
    pub fn label(self) -> &'static str {
        match self {
            Self::Password => "excel.badPassword",
            Self::Stale => "excel.stale",
            Self::Read => "excel.readFailed",
            Self::File => "excel.fileFailed",
            Self::Exists => "excel.exists",
            Self::Limit => "excel.limit",
        }
    }
}

pub(super) fn filename() -> String {
    let date = OffsetDateTime::now_utc()
        .format(format_description!(
            "[year][month][day]_[hour][minute][second]"
        ))
        .unwrap_or_default();
    format!("NyaTerm_Connections_{date}.xlsx")
}

impl Pending {
    pub fn prepare(
        store: StoreBlockingClient,
        mut path: PathBuf,
        ids: Vec<String>,
        options: SessionExportOptions,
    ) -> Result<Self, Failure> {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
        {
            path.add_extension("xlsx");
        }
        if path.try_exists().map_err(|_| Failure::File)? {
            return Err(Failure::Exists);
        }
        let plan = store
            .request_fn(StoreDomain::Connections, move |db| {
                db.prepare_session_export(ids, options)
            })
            .map_err(|_| Failure::Read)?;
        Ok(Self { plan, path })
    }

    pub fn write(
        self,
        store: &StoreBlockingClient,
        password: Option<SecretString>,
        locale: &str,
        active: impl Fn() -> bool,
    ) -> Result<SessionExportReport, Failure> {
        if !active() {
            return Err(Failure::Stale);
        }
        let plan = self.plan.clone();
        let data = store
            .request_fn(StoreDomain::Security, move |db| {
                db.load_session_export(&plan, password.as_ref())
            })
            .map_err(|_| Failure::Read)?
            .ok_or(Failure::Password)?;
        if !active() {
            return Err(Failure::Stale);
        }
        let count = data.rows.len();
        let mut temp = private_file(&self.path).map_err(|_| Failure::File)?;
        super::workbook::write(&data, locale, temp.as_file_mut()).map_err(|err| match err {
            XlsxError::MaxStringLengthExceeded | XlsxError::RowColumnLimitError => Failure::Limit,
            _ => Failure::File,
        })?;
        drop(data);
        temp.as_file().sync_all().map_err(|_| Failure::File)?;
        let plan = self.plan;
        if !active()
            || !store
                .request_fn(StoreDomain::Connections, move |db| {
                    db.session_export_current(&plan)
                })
                .map_err(|_| Failure::Read)?
            || !active()
        {
            return Err(Failure::Stale);
        }
        temp.persist_noclobber(self.path).map_err(|err| {
            if err.error.kind() == io::ErrorKind::AlreadyExists {
                Failure::Exists
            } else {
                Failure::File
            }
        })?;
        Ok(SessionExportReport { count })
    }
}

fn private_file(path: &Path) -> io::Result<tempfile::NamedTempFile> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    #[cfg(windows)]
    let file = crate::platform::windows_acl::private_tempfile_in(dir).map_err(io::Error::other)?;
    #[cfg(not(windows))]
    let file = tempfile::NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}
