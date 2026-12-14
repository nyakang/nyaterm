use nyaterm_core::ai::skills::{MAX_BYTES, Skill, valid_name};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    Invalid,
    Conflict,
    Io,
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

fn directory(path: &Path) -> Result<(), Error> {
    if !path.try_exists()? {
        fs::create_dir_all(path)?;
    }
    if !path.symlink_metadata()?.is_dir() {
        return Err(Error::Invalid);
    }
    Ok(())
}

pub(super) fn read(path: &Path) -> Result<Skill, Error> {
    if !path.symlink_metadata()?.is_file() {
        return Err(Error::Invalid);
    }
    let mut text = String::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    Skill::parse(&text).ok_or(Error::Invalid)
}

pub(super) fn scan(root: &Path) -> Result<(Vec<Skill>, bool), Error> {
    directory(root)?;
    let mut entries = Vec::new();
    let mut skipped = false;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if !kind.is_dir() {
            skipped |= kind.is_symlink();
            continue;
        }
        let file = entry.path().join("SKILL.md");
        if !file.try_exists()? {
            continue;
        }
        match read(&file) {
            Ok(skill) if entry.file_name() == skill.name.as_str() => entries.push(skill),
            _ => skipped = true,
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((entries, skipped))
}

fn write(path: &Path, skill: &Skill, replace: bool) -> Result<(), Error> {
    let text = skill.document().ok_or(Error::Invalid)?;
    let mut temp = NamedTempFile::new_in(path.parent().ok_or(Error::Io)?)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    if replace {
        temp.persist(path).map_err(|_| Error::Io)?;
    } else {
        temp.persist_noclobber(path).map_err(|err| {
            if err.error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::Conflict
            } else {
                Error::Io
            }
        })?;
    }
    Ok(())
}

pub(super) fn export(path: &Path, skill: &Skill) -> Result<(), Error> {
    write(path, skill, false)
}

// Serialize compare-and-replace across application windows. Never remove a
// user's adjacent scripts or resources, even when deleting a Skill.
static CHANGES: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(super) fn change(
    root: &Path,
    before: Option<&Skill>,
    after: Option<&Skill>,
) -> Result<(), Error> {
    let _guard = CHANGES.lock().map_err(|_| Error::Io)?;
    let name = &after.or(before).ok_or(Error::Invalid)?.name;
    if !valid_name(name) {
        return Err(Error::Invalid);
    }
    directory(root)?;
    let dir = root.join(name);
    directory(&dir)?;
    let path = dir.join("SKILL.md");
    if let Some(old) = before
        && (old.name != *name || read(&path).as_ref() != Ok(old))
    {
        return Err(Error::Conflict);
    }
    if let Some(skill) = after {
        write(&path, skill, before.is_some())?;
    } else {
        fs::remove_file(path)?;
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Error, change, scan};
    use nyaterm_core::ai::skills::Skill;
    use std::fs;
    #[test]
    fn writes_reject_conflicts_and_delete_only_the_document() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let doc = Skill::parse("---\nname: demo\ndescription: demo\n---\nbody").unwrap();
        change(root, None, Some(&doc)).unwrap();
        assert_eq!(change(root, None, Some(&doc)), Err(Error::Conflict));
        let mut next = doc.clone();
        next.enabled = false;
        change(root, Some(&doc), Some(&next)).unwrap();
        assert_eq!(change(root, Some(&doc), None), Err(Error::Conflict));
        assert!(scan(root).unwrap().0 == vec![next.clone()]);
        fs::write(root.join("demo/other"), "keep").unwrap();
        change(root, Some(&next), None).unwrap();
        assert!(root.join("demo/other").exists());
    }
    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_directories() {
        let temp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), temp.path().join("demo")).unwrap();
        let doc = Skill::parse("---\nname: demo\ndescription: demo\n---\nbody").unwrap();
        assert_eq!(change(temp.path(), None, Some(&doc)), Err(Error::Invalid));
        assert!(!outside.path().join("SKILL.md").exists());
    }
}
