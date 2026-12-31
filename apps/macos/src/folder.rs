//! A folder that stays the one that was looked at. Orbis can change folders while the app works in
//! them: a folder swapped for a link between the check and the write would lead the app, which has
//! no sandbox, to another place. So the folder is opened once, checked by its true path, and from
//! then on every file in it is reached from there by its name alone, never through a link.

use std::ffi::{CString, OsStr, c_char};
use std::fs::{File, Metadata};
use std::io::{Error, ErrorKind, Result};
use std::os::fd::{AsRawFd as _, FromRawFd as _};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

const O_WRONLY: i32 = 0x1;
const O_NONBLOCK: i32 = 0x4;
const O_NOFOLLOW: i32 = 0x100;
const O_CREAT: i32 = 0x200;
const O_EXCL: i32 = 0x800;
const O_DIRECTORY: i32 = 0x10_0000;
/// Opens a link itself.
const O_SYMLINK: i32 = 0x20_0000;
const O_CLOEXEC: i32 = 0x100_0000;
/// Only to reach what is inside: asks for no right to list it (Downloads, Documents).
const O_SEARCH: i32 = 0x4000_0000 | O_DIRECTORY;
const AT_REMOVEDIR: i32 = 0x80;
const ELOOP: i32 = 62;
/// ENOTTY, ENOTSUP and EOPNOTSUPP: what a drive answers that does not offer a request.
const NOT_OFFERED: [i32; 3] = [25, 45, 102];

unsafe extern "C" {
    fn openat(folder: i32, name: *const c_char, flags: i32, ...) -> i32;
    fn mkdirat(folder: i32, name: *const c_char, mode: u16) -> i32;
    fn unlinkat(folder: i32, name: *const c_char, flags: i32) -> i32;
    fn renameat(from: i32, name: *const c_char, to: i32, new: *const c_char) -> i32;
    fn linkat(from: i32, name: *const c_char, to: i32, new: *const c_char, flags: i32) -> i32;
    fn fsync(file: i32) -> i32;
    fn fclonefileat(file: i32, to: i32, name: *const c_char, flags: u32) -> i32;
    fn fsetxattr(
        file: i32,
        name: *const c_char,
        value: *const std::ffi::c_void,
        size: usize,
        position: u32,
        options: i32,
    ) -> i32;
}

pub struct Folder(File);

/// One name, no way: `a/b` or `..` would leave the folder.
fn plain(name: &OsStr) -> Result<CString> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes == b"." || bytes == b".." || bytes.contains(&b'/') {
        return Err(Error::new(ErrorKind::InvalidInput, "not a file name"));
    }
    CString::new(bytes).map_err(|_| Error::new(ErrorKind::InvalidInput, "nul in name"))
}

fn done(status: i32) -> Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(Error::last_os_error())
    }
}

impl Folder {
    /// The folder at `path`, also through links: what counts is where it is (`true_path`).
    pub fn open(path: &Path) -> Result<Self> {
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(O_SEARCH)
            .open(path)
            .map(Self)
    }

    /// `open`, and what is missing of `path` is made (0700), never through a link. `allowed` is asked
    /// with the true path of every folder before it is made.
    pub fn open_or_make(path: &Path, allowed: &dyn Fn(&Path) -> bool) -> Result<Self> {
        match Self::open(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            other => return other,
        }
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(ErrorKind::NotFound.into());
        };
        let parent = Self::open_or_make(parent, allowed)?;
        if !allowed(&parent.true_path()?.join(name)) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        parent.inner_or_make(name)
    }

    /// The folder `name` in this one, made (0700) when it is missing.
    pub fn inner_or_make(&self, name: &OsStr) -> Result<Self> {
        let made = plain(name)?;
        // SAFETY: an open descriptor and a name that ends with a zero.
        match done(unsafe { mkdirat(self.0.as_raw_fd(), made.as_ptr(), 0o700) }) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error),
            _ => self.inner(name),
        }
    }

    pub fn inner(&self, name: &OsStr) -> Result<Self> {
        self.reach(name, O_SEARCH | O_NOFOLLOW, 0).map(Self)
    }

    pub fn true_path(&self) -> Result<PathBuf> {
        crate::host::true_path(&self.0)
    }

    pub fn metadata(&self) -> Result<Metadata> {
        self.0.metadata()
    }

    fn reach(&self, name: &OsStr, flags: i32, mode: std::ffi::c_uint) -> Result<File> {
        let name = plain(name)?;
        // SAFETY: an open descriptor and a name that ends with a zero.
        let file = unsafe { openat(self.0.as_raw_fd(), name.as_ptr(), flags | O_CLOEXEC, mode) };
        if file < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: a new descriptor that nobody else has.
        Ok(unsafe { File::from_raw_fd(file) })
    }

    /// The regular file `name`, to read.
    pub fn read(&self, name: &OsStr) -> Result<File> {
        let file = self.reach(name, O_NOFOLLOW | O_NONBLOCK, 0)?;
        if file.metadata()?.is_file() {
            Ok(file)
        } else {
            Err(Error::new(ErrorKind::InvalidInput, "not a file"))
        }
    }

    /// The file `name`, to write into what is there. Made (0600) when it is missing.
    pub fn write(&self, name: &OsStr) -> Result<File> {
        self.reach(name, O_WRONLY | O_CREAT | O_NOFOLLOW | O_NONBLOCK, 0o600)
    }

    /// A new file; `AlreadyExists` when anything has the name, also a link.
    pub fn create_new(&self, name: &OsStr, mode: u16) -> Result<File> {
        let flags = O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW;
        self.reach(name, flags, mode.into())
    }

    /// Whether anything has this name, also a link that leads nowhere or what cannot be opened.
    pub fn has(&self, name: &OsStr) -> bool {
        self.reach(name, O_SYMLINK | O_NONBLOCK, 0)
            .map_or_else(|error| error.kind() != ErrorKind::NotFound, |_| true)
    }

    /// Whether the name leads to a folder, also through a link. Nothing is done there.
    pub fn leads_to_folder(&self, name: &OsStr) -> bool {
        self.reach(name, O_SEARCH, 0).is_ok()
    }

    /// Never follows a link.
    pub fn remove(&self, name: &OsStr) -> Result<()> {
        let name = plain(name)?;
        // SAFETY: an open descriptor and a name that ends with a zero.
        done(unsafe { unlinkat(self.0.as_raw_fd(), name.as_ptr(), 0) })
    }

    /// Removes the folder `name` with everything in it. `at` is where this folder was found: it only
    /// tells the names, and each is deleted from the opened folder.
    pub fn remove_tree(&self, name: &OsStr, at: &Path) -> Result<()> {
        let at = at.join(name);
        let inner = self.inner(name)?;
        for entry in std::fs::read_dir(&at)?.flatten() {
            let name = entry.file_name();
            if inner.inner(&name).is_ok() {
                inner.remove_tree(&name, &at)?;
            } else {
                inner.remove(&name)?;
            }
        }
        let name = plain(name)?;
        // SAFETY: an open descriptor and a name that ends with a zero.
        done(unsafe { unlinkat(self.0.as_raw_fd(), name.as_ptr(), AT_REMOVEDIR) })
    }

    /// `to` is replaced, a link there itself.
    pub fn rename(&self, from: &OsStr, to: &OsStr) -> Result<()> {
        let (from, to, folder) = (plain(from)?, plain(to)?, self.0.as_raw_fd());
        // SAFETY: an open descriptor and names that end with a zero.
        done(unsafe { renameat(folder, from.as_ptr(), folder, to.as_ptr()) })
    }

    /// A second name; `AlreadyExists` when anything has it.
    pub fn link(&self, from: &OsStr, to: &OsStr) -> Result<()> {
        let (from, to, folder) = (plain(from)?, plain(to)?, self.0.as_raw_fd());
        // SAFETY: an open descriptor and names that end with a zero; no flag, so no link is followed.
        done(unsafe { linkat(folder, from.as_ptr(), folder, to.as_ptr(), 0) })
    }

    /// Puts what `file` holds into the new file `name`: on the same disk it takes no room.
    pub fn copy_in(&self, file: &mut File, name: &OsStr) -> Result<()> {
        let to = plain(name)?;
        // SAFETY: open descriptors and a name that ends with a zero.
        if unsafe { fclonefileat(file.as_raw_fd(), self.0.as_raw_fd(), to.as_ptr(), 0) } == 0 {
            return Ok(());
        }
        std::io::copy(file, &mut self.create_new(name, 0o600)?).map(drop)
    }

    /// The names of this folder reach the disk.
    pub fn sync(&self) -> Result<()> {
        // SAFETY: an open descriptor and a constant name.
        let folder = unsafe { openat(self.0.as_raw_fd(), c".".as_ptr(), O_CLOEXEC) };
        if folder < 0 {
            return Err(Error::last_os_error());
        }
        // SAFETY: a new descriptor that nobody else has.
        let folder = unsafe { File::from_raw_fd(folder) };
        match settle(&folder) {
            // The file has its name and what it holds is safe; the drive offers no more for a folder.
            Err(error) if not_offered(&error) => Ok(()),
            other => other,
        }
    }
}

fn not_offered(error: &Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| NOT_OFFERED.contains(&code))
}

/// What `file` holds reaches the disk. `sync_all` only knows Apple's full sync, which many network
/// drives do not offer; there the usual `fsync` has to do.
pub fn settle(file: &File) -> Result<()> {
    settle_with(
        || file.sync_all(),
        // SAFETY: an open descriptor.
        || done(unsafe { fsync(file.as_raw_fd()) }),
    )
}

fn settle_with(
    full: impl FnOnce() -> Result<()>,
    simple: impl FnOnce() -> Result<()>,
) -> Result<()> {
    match full() {
        Err(error) if not_offered(&error) => simple(),
        other => other,
    }
}

/// Sets an attribute of an open file.
pub fn set_attribute(file: &File, name: &std::ffi::CStr, value: &str) -> Result<()> {
    // SAFETY: an open descriptor, a name that ends with a zero and as many bytes as named.
    done(unsafe {
        fsetxattr(
            file.as_raw_fd(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            0,
        )
    })
}

/// An empty file (0600) at a fixed place of the app. What had the name goes, a link itself: commands of
/// an Orbi can write into the app's folder, and one planted there would empty another file.
pub fn fresh(path: &Path) -> Result<File> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Opens a file at a fixed place of the app that keeps what it holds. A link there is taken away.
pub fn keep(options: &mut std::fs::OpenOptions, path: &Path) -> Result<File> {
    options.custom_flags(O_NOFOLLOW);
    match options.open(path) {
        Err(error) if error.raw_os_error() == Some(ELOOP) => {
            std::fs::remove_file(path)?;
            options.open(path)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write as _;
    use std::os::unix::fs::symlink;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ob-folder-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("d/sub/deep")).unwrap();
        fs::create_dir_all(dir.join("outside/sub/deep")).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn everything_stays_in_the_opened_folder_after_a_swap() {
        let dir = temp("swap");
        let folder = Folder::open(&dir.join("d")).unwrap();
        assert_eq!(folder.true_path().unwrap(), dir.join("d"));
        fs::write(dir.join("source"), "text").unwrap();
        for place in ["d", "outside"] {
            fs::write(dir.join(place).join("sub/deep/keep"), "x").unwrap();
        }
        fs::rename(dir.join("d"), dir.join("old")).unwrap();
        symlink(dir.join("outside"), dir.join("d")).unwrap();
        let name = OsStr::new;
        folder.write(name("a")).unwrap().write_all(b"a").unwrap();
        folder.link(name("a"), name("b")).unwrap();
        folder.rename(name("a"), name("c")).unwrap();
        folder.create_new(name("new"), 0o600).unwrap();
        folder.remove(name("new")).unwrap();
        let mut source = File::open(dir.join("source")).unwrap();
        folder.copy_in(&mut source, name("copy")).unwrap();
        folder.inner_or_make(name("made")).unwrap();
        folder.sync().unwrap();
        folder.remove_tree(name("sub"), &dir.join("d")).unwrap();
        let names = |place: &str| {
            let mut names: Vec<_> = fs::read_dir(dir.join(place))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names("old"), ["b", "c", "copy", "made"]);
        assert_eq!(names("outside"), ["sub"]);
        assert!(dir.join("outside/sub/deep/keep").exists());
        assert_eq!(fs::read_to_string(dir.join("old/copy")).unwrap(), "text");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_drive_without_the_full_sync_gets_the_usual_one() {
        let fails = |code: i32| move || Err(Error::from_raw_os_error(code));
        for code in [25, 45, 102] {
            settle_with(fails(code), || Ok(())).unwrap();
            let error = settle_with(fails(code), fails(5)).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(5));
        }
        // EIO and ENOSPC: the file is not safe, and a second try must not hide that.
        for code in [5, 28] {
            let error = settle_with(fails(code), || panic!("asked again")).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(code));
        }
        let dir = temp("settle");
        fs::write(dir.join("d/a"), "text").unwrap();
        settle(&File::open(dir.join("d/a")).unwrap()).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn links_and_ways_in_a_name_are_refused() {
        let dir = temp("names");
        let folder = Folder::open(&dir.join("d")).unwrap();
        fs::write(dir.join("outside/file"), "the user's").unwrap();
        symlink(dir.join("outside/file"), dir.join("d/link")).unwrap();
        symlink(dir.join("nowhere"), dir.join("d/dangling")).unwrap();
        symlink(dir.join("outside"), dir.join("d/folder")).unwrap();
        for name in ["link", "dangling"].map(OsStr::new) {
            assert!(folder.has(name) && folder.read(name).is_err() && folder.write(name).is_err());
            let taken = folder.create_new(name, 0o600).unwrap_err();
            assert_eq!(taken.kind(), ErrorKind::AlreadyExists);
        }
        assert!(folder.inner(OsStr::new("folder")).is_err());
        assert!(folder.inner_or_make(OsStr::new("folder")).is_err());
        assert!(folder.leads_to_folder(OsStr::new("folder")));
        assert!(!folder.has(OsStr::new("none")));
        for name in ["../outside/file", "..", ".", "", "sub/deep"] {
            assert!(folder.read(OsStr::new(name)).is_err(), "{name}");
            assert!(folder.remove(OsStr::new(name)).is_err(), "{name}");
        }
        // Making folders asks for each and goes through no link that leads to a closed place.
        let closed = dir.join("outside");
        let allowed = |path: &Path| !path.starts_with(&closed);
        assert!(Folder::open_or_make(&dir.join("d/folder/x/y"), &allowed).is_err());
        assert!(!dir.join("outside/x").exists());
        Folder::open_or_make(&dir.join("d/x/y"), &allowed).unwrap();
        assert!(dir.join("d/x/y").is_dir());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_link_planted_at_a_fixed_place_empties_no_other_file() {
        let dir = temp("planted");
        let (users, place) = (dir.join("outside/file"), dir.join("d/log"));
        fs::write(&users, "the user's").unwrap();
        symlink(&users, &place).unwrap();
        fresh(&place).unwrap().write_all(b"new").unwrap();
        assert_eq!(fs::read_to_string(&place).unwrap(), "new");
        fs::remove_file(&place).unwrap();
        symlink(&users, &place).unwrap();
        for text in ["a", "b"] {
            let mut options = fs::OpenOptions::new();
            let file = keep(options.create(true).append(true), &place);
            file.unwrap().write_all(text.as_bytes()).unwrap();
        }
        assert_eq!(fs::read_to_string(&place).unwrap(), "ab");
        assert_eq!(fs::read_to_string(&users).unwrap(), "the user's");
        fs::remove_dir_all(dir).unwrap();
    }
}
