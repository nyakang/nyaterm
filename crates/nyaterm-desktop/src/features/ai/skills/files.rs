use nyaterm_core::ai::skills::{MAX_BYTES, Skill, valid_name};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use tempfile::NamedTempFile;

// Auto-matching scans the catalog before a request. Bound both filesystem
// work and the combined documents even when each individual Skill is valid.
const MAX_SCAN_ENTRIES: usize = 4096;
const MAX_SCAN_BYTES: usize = 16 * 1024 * 1024;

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
    let mut remaining = MAX_BYTES;
    read_with_budget(path, &mut remaining)
}

fn read_with_budget(path: &Path, remaining: &mut usize) -> Result<Skill, Error> {
    let metadata = path.symlink_metadata()?;
    let limit = MAX_BYTES.min(*remaining);
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err(Error::Invalid);
    }
    let mut bytes = Vec::new();
    let result = File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes);
    // Charge malformed files too, and never parse a prefix if a file grew.
    *remaining = remaining.saturating_sub(bytes.len());
    if result? > limit {
        return Err(Error::Invalid);
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| Error::Invalid)?;
    Skill::parse(text).ok_or(Error::Invalid)
}

pub(super) fn scan(root: &Path) -> Result<(Vec<Skill>, bool), Error> {
    scan_with_limits(root, MAX_SCAN_ENTRIES, MAX_SCAN_BYTES)
}

fn scan_with_limits(
    root: &Path,
    max_entries: usize,
    mut remaining: usize,
) -> Result<(Vec<Skill>, bool), Error> {
    directory(root)?;
    let mut directories = Vec::new();
    let mut skipped = false;
    for (index, entry) in fs::read_dir(root)?.enumerate() {
        if index == max_entries {
            skipped = true;
            break;
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        if !kind.is_dir() {
            skipped |= kind.is_symlink();
            continue;
        }
        directories.push(entry.file_name());
    }
    // Apply the byte budget in command-name order, independent of read_dir order.
    directories.sort_unstable();
    let mut entries = Vec::new();
    for name in directories {
        let file = root.join(&name).join("SKILL.md");
        if !file.try_exists()? {
            continue;
        }
        match read_with_budget(&file, &mut remaining) {
            Ok(skill) if name.to_str() == Some(skill.name.as_str()) => entries.push(skill),
            _ => skipped = true,
        }
    }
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
    use super::{Error, change, scan, scan_with_limits};
    use nyaterm_core::ai::skills::Skill;
    use std::fs;

    #[test]
    fn scan_bounds_directory_work_even_without_valid_skills() {
        let root = tempfile::tempdir().unwrap();
        for name in ["one", "two", "three"] {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        assert!(scan_with_limits(root.path(), 2, 100).unwrap().1);
        assert!(!scan_with_limits(root.path(), 3, 100).unwrap().1);
    }

    #[test]
    fn scan_charges_invalid_documents_and_never_parses_partial_skills() {
        let root = tempfile::tempdir().unwrap();
        let invalid = [0xff; 10];
        let valid = "---\nname: beta\ndescription: demo\n---\nbody";
        for (name, content) in [("beta", valid.as_bytes()), ("alpha", invalid.as_slice())] {
            let dir = root.path().join(name);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("SKILL.md"), content).unwrap();
        }
        let total = invalid.len() + valid.len();
        let (skills, skipped) = scan_with_limits(root.path(), 2, total - 2).unwrap();
        assert!(skills.is_empty() && skipped);
        let (skills, skipped) = scan_with_limits(root.path(), 2, total).unwrap();
        assert!(skipped);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].body, "body");
    }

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
