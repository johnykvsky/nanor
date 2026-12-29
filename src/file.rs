//! Reading and saving, without losing the old file or its details.

use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, fchown};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rustix::fs::{Access, AtFlags, CWD, accessat, fgetxattr, flistxattr, fsetxattr};
use rustix::io::Errno;

use crate::text::Text;

/// Larger files would need several times their size in memory.
const MAX_SIZE: u64 = 1 << 30;

/// Tells whether another program has changed the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn new(m: &Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            size: m.len(),
            modified: m.modified().ok(),
        }
    }
}

/// `None` if there is no file.
pub fn stamp(path: &Path) -> Option<Stamp> {
    fs::metadata(path).ok().map(|m| Stamp::new(&m))
}

#[derive(Debug)]
pub struct Opened {
    pub text: Text,
    /// `None` for a new file.
    pub stamp: Option<Stamp>,
    /// Something to know before typing.
    pub note: Option<String>,
}

pub fn open(path: &Path) -> Result<Opened, String> {
    let metadata = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return new_file(path),
        Err(e) => return Err(e.to_string()),
    };
    if metadata.is_dir() {
        return Err("is a folder".into());
    }
    if !metadata.is_file() {
        // Opening a pipe could wait forever.
        return Err("is not a regular file. For a pipe use: command | nanorust -".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    // Taken first: a change while reading is then noticed when saving.
    let stamp = file.metadata().map(|m| Stamp::new(&m)).ok();
    let text = read(file)?;
    let note = if accessat(CWD, path, Access::WRITE_OK, AtFlags::EACCESS).is_err() {
        Some("Read-only: changes can only be saved under another name".into())
    } else if rescue_name(path, 0).exists() {
        let name = rescue_name(path, 0);
        Some(format!(
            "There is text from an interrupted session in {}",
            name.display()
        ))
    } else {
        None
    };
    Ok(Opened { text, stamp, note })
}

pub fn read(from: impl Read) -> Result<Text, String> {
    let mut data = Vec::new();
    from.take(MAX_SIZE + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_SIZE {
        return Err("is larger than 1 GB".into());
    }
    Text::from_bytes(&data)
}

fn new_file(path: &Path) -> Result<Opened, String> {
    // `Path` ignores the slash at the end.
    if path.as_os_str().as_encoded_bytes().ends_with(b"/") {
        return Err("does not exist".into());
    }
    let target = follow(path);
    if !folder_of(&target).is_dir() {
        return Err(format!(
            "the folder {} does not exist",
            folder_of(&target).display()
        ));
    }
    Ok(Opened {
        text: Text::default(),
        stamp: None,
        note: Some("New file".into()),
    })
}

fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Where a link leads, also if nothing is there yet.
fn follow(path: &Path) -> PathBuf {
    let mut path = path.to_path_buf();
    // The same limit as in Linux.
    for _ in 0..40 {
        if let Ok(real) = fs::canonicalize(&path) {
            return real;
        }
        let Ok(next) = fs::read_link(&path) else {
            break;
        };
        path = folder_of(&path).join(next);
    }
    path
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    follow(a) == follow(b)
}

/// The old file is replaced in one step where possible, so that there is never
/// half a file. Where that would lose something it is overwritten.
pub fn save(path: &Path, data: &[u8]) -> Result<Option<Stamp>, String> {
    let target = follow(path);
    let result = match fs::metadata(&target) {
        Ok(m) if m.is_dir() => return Err("is a folder".into()),
        Ok(m) if !m.is_file() => return Err("is not a regular file".into()),
        Ok(m) => overwrite(&target, &m, data),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            replace(&target, None, data).map_err(|Failed { error, .. }| error.to_string())
        }
        Err(e) => Err(e.to_string()),
    };
    result.map(|()| stamp(&target))
}

fn overwrite(target: &Path, old: &Metadata, data: &[u8]) -> Result<(), String> {
    // Also the check for read-only files, which could be replaced.
    let mut file = OpenOptions::new()
        .write(true)
        .open(target)
        .map_err(|e| e.to_string())?;
    // The other names of a file with several would keep the old text.
    if old.nlink() == 1 {
        match replace(target, Some(old), data) {
            Ok(()) => return Ok(()),
            Err(failed) if !failed.may_overwrite => return Err(failed.error.to_string()),
            Err(_) => {}
        }
    }
    // Shortened last: on a full disk the space of the old text is still there.
    file.write_all(data)
        .and_then(|()| file.set_len(data.len() as u64))
        .and_then(|()| sync(&file))
        .map_err(|e| format!("{e}. The file may be damaged now, save under another name"))
}

struct Failed {
    error: io::Error,
    /// The reason has to do with the folder or the owner, not with the disk.
    may_overwrite: bool,
}

fn replace(target: &Path, old: Option<&Metadata>, data: &[u8]) -> Result<(), Failed> {
    let unsuited = |error: io::Error| Failed {
        may_overwrite: !matches!(
            error.kind(),
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded
        ),
        error,
    };
    let broken = |error| Failed {
        error,
        may_overwrite: false,
    };
    // Short, so that it fits where a long name does.
    let temp = folder_of(target).join(format!(".nanorust-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        // Private until it has the permissions of the old file.
        .mode(if old.is_some() { 0o600 } else { 0o666 })
        .open(&temp)
        .map_err(unsuited)?;
    let result = (|| {
        file.write_all(data).map_err(broken)?;
        if let Some(old) = old {
            copy_details(target, old, &file).map_err(unsuited)?;
        }
        sync(&file).map_err(broken)?;
        // Fails for example if the file is a mount point.
        fs::rename(&temp, target).map_err(unsuited)
    })();
    if result.is_err() {
        // The first error is the interesting one.
        let _ = fs::remove_file(&temp);
    }
    result?;
    // The swap itself should survive a power cut too. Not every disk can.
    let _ = File::open(folder_of(target)).and_then(|f| f.sync_all());
    Ok(())
}

/// Owner, permissions, access lists and the like.
fn copy_details(from: &Path, old: &Metadata, to: &File) -> io::Result<()> {
    let new = to.metadata()?;
    if (new.uid(), new.gid()) != (old.uid(), old.gid()) {
        fchown(to, Some(old.uid()), Some(old.gid()))?;
    }
    // After the owner, because that change resets some.
    to.set_permissions(old.permissions())?;
    let from = File::open(from)?;
    let names = match attribute(|buffer| flistxattr(&from, buffer)) {
        Err(Errno::NOTSUP) => return Ok(()),
        names => names?,
    };
    for name in names.split(|&b| b == 0).filter(|n| !n.is_empty()) {
        let value = attribute(|buffer| fgetxattr(&from, name, buffer))?;
        // Some are set by the system and cannot be changed.
        if attribute(|buffer| fgetxattr(to, name, buffer)).as_ref() != Ok(&value) {
            fsetxattr(to, name, &value, rustix::fs::XattrFlags::empty())?;
        }
    }
    Ok(())
}

fn attribute(get: impl Fn(&mut [u8]) -> Result<usize, Errno>) -> Result<Vec<u8>, Errno> {
    // The limit in Linux.
    let mut buffer = vec![0; 65536];
    let size = get(&mut buffer)?;
    buffer.truncate(size);
    Ok(buffer)
}

fn sync(file: &File) -> io::Result<()> {
    match file.sync_all() {
        // Some file systems have nothing to sync.
        Err(e) if matches!(e.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => Ok(()),
        result => result,
    }
}

fn rescue_name(path: &Path, number: u32) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".save");
    if number > 0 {
        name.push(format!(".{number}"));
    }
    path.with_file_name(name)
}

/// Unsaved text when the program has to end. Never replaces anything.
pub fn rescue(path: Option<&Path>, data: &[u8]) -> io::Result<PathBuf> {
    let unnamed = PathBuf::from(format!("nanorust.{}", std::process::id()));
    let path = path.unwrap_or(&unnamed);
    let name = path.file_name().map_or_else(OsString::new, Into::into);
    let mut result = Err(io::Error::other("no folder to write to"));
    let elsewhere = [std::env::home_dir(), Some(std::env::temp_dir())];
    let elsewhere = elsewhere.into_iter().flatten().map(|f| f.join(&name));
    for path in std::iter::once(path.to_path_buf()).chain(elsewhere) {
        result = rescue_to(&path, data);
        if result.is_ok() {
            break;
        }
    }
    result
}

fn rescue_to(path: &Path, data: &[u8]) -> io::Result<PathBuf> {
    let mut number = 0;
    loop {
        let name = rescue_name(path, number);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&name);
        match file {
            Ok(mut file) => {
                file.write_all(data)?;
                sync(&file)?;
                return Ok(name);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists && number < 1000 => number += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn is_root() -> bool {
        rustix::process::geteuid().is_root()
    }

    #[test]
    fn keeps_links_permissions_and_attributes() {
        let dir = tempfile::tempdir().unwrap();
        let (file, link) = (dir.path().join("file"), dir.path().join("link"));
        fs::write(&file, "old and longer").unwrap();
        set_mode(&file, 0o4750);
        symlink("file", &link).unwrap();
        let empty = rustix::fs::XattrFlags::empty();
        // Not every file system has them.
        let attributes = rustix::fs::setxattr(&file, "user.note", b"mine", empty).is_ok();
        save(&link, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert!(link.is_symlink());
        assert_eq!(mode(&file), 0o4750);
        if attributes {
            let mut value = [0; 9];
            let size = rustix::fs::getxattr(&file, "user.note", &mut value).unwrap();
            assert_eq!(&value[..size], b"mine");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "no leftovers");
    }

    #[test]
    fn other_names_of_the_file_get_the_new_text() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        fs::write(&a, "old and longer").unwrap();
        fs::hard_link(&a, &b).unwrap();
        save(&a, b"new").unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"new");
    }

    #[test]
    fn saves_in_a_folder_that_cannot_be_written() {
        if is_root() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "old and longer").unwrap();
        set_mode(dir.path(), 0o500);
        let result = save(&file, b"new");
        set_mode(dir.path(), 0o700);
        result.unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
    }

    #[test]
    fn read_only_files_stay_as_they_are() {
        if is_root() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "keep").unwrap();
        set_mode(&file, 0o444);
        assert!(open(&file).unwrap().note.unwrap().contains("Read-only"));
        assert!(save(&file, b"new").is_err());
        assert_eq!(fs::read(&file).unwrap(), b"keep");
    }

    #[test]
    fn a_link_to_nowhere_creates_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("link");
        symlink("target", &link).unwrap();
        assert!(open(&link).unwrap().stamp.is_none());
        save(&link, b"new").unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read(dir.path().join("target")).unwrap(), b"new");
        // In a circle: an error, not an endless loop.
        symlink("b", dir.path().join("a")).unwrap();
        symlink("a", dir.path().join("b")).unwrap();
        assert!(open(&dir.path().join("a")).is_err());
    }

    #[test]
    fn new_files_get_the_usual_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let (ours, usual) = (dir.path().join("ours"), dir.path().join("usual"));
        fs::write(&usual, "").unwrap();
        save(&ours, b"").unwrap();
        assert_eq!(mode(&ours), mode(&usual));
        let long = dir.path().join("ż".repeat(127));
        save(&long, b"long name").unwrap();
        save(&long, b"twice").unwrap();
        assert_eq!(fs::read(&long).unwrap(), b"twice");
    }

    #[test]
    fn refuses_what_is_not_a_text_file() {
        let dir = tempfile::tempdir().unwrap();
        let error = |name: &str| open(&dir.path().join(name)).unwrap_err();
        assert_eq!(error(""), "is a folder");
        assert!(error("missing/file").contains("missing does not exist"));
        assert!(error("missing/").contains("does not exist"));
        assert!(
            open(Path::new("/dev/zero"))
                .unwrap_err()
                .contains("regular")
        );
        let huge = File::create(dir.path().join("huge")).unwrap();
        huge.set_len(MAX_SIZE + 1).unwrap();
        // Checked while reading, because the size can be wrong, as in /proc.
        assert!(open(Path::new("/proc/self/status")).unwrap().text.len() > 5);
    }

    #[test]
    fn notices_changes_by_others() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "one").unwrap();
        let before = open(&file).unwrap().stamp;
        assert_eq!(before, stamp(&file));
        fs::write(&file, "other").unwrap();
        assert_ne!(before, stamp(&file));
        assert_eq!(save(&file, b"mine").unwrap(), stamp(&file));
    }

    #[test]
    fn rescued_text_replaces_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "old").unwrap();
        let first = rescue(Some(&file), b"one").unwrap();
        let second = rescue(Some(&file), b"two").unwrap();
        assert_eq!(first, dir.path().join("file.save"));
        assert_eq!(second, dir.path().join("file.save.1"));
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(mode(&first), 0o600);
        assert!(open(&file).unwrap().note.unwrap().contains("file.save"));
    }
}
