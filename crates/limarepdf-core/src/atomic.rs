//! Replacing a file in one step: the new contents go to a temporary file beside it, which is
//! synced and then renamed over it, so a failure part way leaves any existing file as it
//! was. The folder is synced after the rename, so a power cut can't undo it (Unix).
//!
//! The temporary file is always created new (`create_new`, which fails when anything is at
//! the name, a symbolic link included, and never follows one), under a fresh name each time.
//! So a stale or planted file at a name is never opened, truncated, given new permissions or
//! removed; another name is tried instead. On Unix the temporary file is for this user only
//! (mode 600) from the moment it exists whenever its contents may be private: when it
//! replaces a file, and always for [`Access::Private`].

use crate::Result;
use anyhow::{anyhow, bail, Context};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{BufWriter, ErrorKind};
use std::path::{Path, PathBuf};

/// How many names are tried, each found taken, before giving up.
const TRIES: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    /// A document: a symbolic link is followed, and an existing file keeps its permissions,
    /// its group and its extended attributes ([`Had`]). A new file gets the default ones.
    Keep,
    /// For this user only (mode 600 on Unix). A symbolic link at `path` is replaced, not
    /// followed.
    Private,
}

/// A file was replaced, but the folder holding it couldn't be synced, so a power cut now
/// could still undo the replacement (decision D7 of the third audit). It is a third outcome,
/// apart from saved and failed: the new file is in place, so callers treat the file as the
/// new one, never as the old one kept, and say it may need saving again.
#[derive(Debug)]
pub struct NotConfirmed {
    pub path: PathBuf,
    pub why: String,
}

impl std::fmt::Display for NotConfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} was saved, but your system couldn't confirm it is safely on disk ({})",
            self.path.display(),
            self.why
        )
    }
}

impl std::error::Error for NotConfirmed {}

/// A file wasn't replaced: another app (or tab) changed it while the new contents were being
/// written, so it no longer held what the caller expected (PB-99). Nothing was renamed and the
/// temporary file is removed: the file is as the other app left it.
#[derive(Debug)]
pub struct ChangedOnDisk {
    pub path: PathBuf,
    /// The file as it now is.
    pub now: crate::disk::Version,
}

impl std::fmt::Display for ChangedOnDisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        write!(
            f,
            "\"{}\" was changed by another app while it was being saved, so it wasn't replaced",
            name.to_string_lossy()
        )
    }
}

impl std::error::Error for ChangedOnDisk {}

/// Writes a file through `write` to a temporary file beside `path`, then renames it over
/// `path` and syncs the folder. On failure only the temporary file this call created is
/// removed. When only the folder sync fails, the error is a [`NotConfirmed`].
///
/// With `expect`, the file at `path` is compared with it just before the rename: when it
/// holds anything else, nothing is renamed and the error is a [`ChangedOnDisk`]. A file gone
/// or unreadable then is replaced, as the app's stale check treats one.
pub(crate) fn replace(
    path: &Path,
    access: Access,
    expect: Option<&crate::disk::Version>,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    commit(path, access, Over::Replace { expect }, write)
}

/// Writes a new file through `write` for this user only, as [`replace`] does, but never over
/// anything at `path`: when something is there by the time the file is written, nothing is
/// put there and the error is an [`ErrorKind::AlreadyExists`], so the caller can choose
/// another name (PB-134).
pub(crate) fn create_new(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    commit(path, Access::Private, Over::Never, write)
}

/// What a new file does to one already at its name.
#[derive(Clone, Copy)]
enum Over<'a> {
    /// Replaces it, when it is still as `expect` found it ([`replace`]).
    Replace {
        expect: Option<&'a crate::disk::Version>,
    },
    /// Never: the new file isn't put there ([`create_new`]).
    Never,
}

/// [`replace`] or [`create_new`], as `over` says.
fn commit(
    path: &Path,
    access: Access,
    over: Over,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<()>,
) -> Result<()> {
    let path = match access {
        Access::Keep => std::fs::canonicalize(path).unwrap_or_else(|_| path.into()),
        Access::Private => path.into(),
    };
    let name = path.file_name().context("no file name to save to")?;
    let old = match access {
        Access::Keep => Had::of(&path),
        Access::Private => None,
    };
    let (tmp, file) = create(&path, name, access == Access::Private || old.is_some())?;
    let written = (|| -> Result<()> {
        #[cfg(unix)]
        if access == Access::Private {
            // The umask may have taken away this user's own read access.
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(test)]
        tests::observe(&tmp);
        let mut w = BufWriter::with_capacity(1 << 20, file);
        write(&mut w)?;
        let f = w.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        #[cfg(test)]
        tests::observe(&tmp);
        if let Some(had) = old {
            had.give(&f)?;
        }
        drop(f);
        #[cfg(any(test, feature = "test-seams"))]
        commit_seam::wait(&path);
        let expect = match over {
            Over::Replace { expect } => expect,
            Over::Never => {
                place_new(&tmp, &path).with_context(|| format!("saving {}", path.display()))?;
                return Ok(());
            }
        };
        // Checked as late as possible, by the bytes (PB-28 (2)): a change after this, before
        // the rename, is still replaced (there is no locking).
        if let Some(known) = expect {
            if let Ok(crate::disk::OnDisk::Changed(now)) = crate::disk::compare_bytes(&path, known)
            {
                return Err(ChangedOnDisk {
                    path: path.clone(),
                    now,
                }
                .into());
            }
        }
        std::fs::rename(&tmp, &path).with_context(|| format!("replacing {}", path.display()))?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return written;
    }
    match sync_folder(&path) {
        Ok(()) => Ok(()),
        // Nothing more can be done there, as on Windows.
        Err(e) if matches!(e.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => Ok(()),
        Err(e) => Err(NotConfirmed {
            path,
            why: e.to_string(),
        }
        .into()),
    }
}

/// What a file about to be replaced has that the file replacing it is given too, as the new
/// one is another file under the old one's name: its permissions and, on Unix, its group and
/// its extended attributes (on Linux its access control list is one of them).
struct Had {
    permissions: std::fs::Permissions,
    #[cfg(unix)]
    group: u32,
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    attributes: Vec<(Vec<u8>, Vec<u8>)>,
}

/// The extended attribute Linux keeps a file's access control list in.
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
const ACCESS_LIST: &[u8] = b"system.posix_acl_access";

impl Had {
    /// What the file at `path` has, if there is one.
    fn of(path: &Path) -> Option<Self> {
        let m = std::fs::metadata(path).ok()?;
        Some(Self {
            permissions: m.permissions(),
            #[cfg(unix)]
            group: std::os::unix::fs::MetadataExt::gid(&m),
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            attributes: attributes(path),
        })
    }

    /// Gives `file`, written and still under its temporary name, what the old file had. The
    /// permissions go on last, and fail the save when they can't be set, as before. The
    /// group and the attributes are given as far as the system allows: when the group or
    /// the access control list can't be kept, the new file gives its group no access, so
    /// nobody the old file kept out can read the new one.
    fn give(self, file: &File) -> Result<()> {
        #[allow(unused_mut)]
        let mut permissions = self.permissions;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            #[allow(unused_mut)]
            let mut kept = file.metadata()?.gid() == self.group
                || std::os::unix::fs::fchown(file, None, Some(self.group)).is_ok();
            #[cfg(any(target_vendor = "apple", target_os = "linux"))]
            for (name, value) in &self.attributes {
                let set = rustix::fs::fsetxattr(
                    file,
                    name.as_slice(),
                    value,
                    rustix::fs::XattrFlags::empty(),
                );
                kept &= set.is_ok() || name != ACCESS_LIST;
            }
            if !kept {
                permissions.set_mode(permissions.mode() & !0o070);
            }
        }
        file.set_permissions(permissions)?;
        Ok(())
    }
}

/// The extended attributes of the file at `path`, each with its value; none when they can't
/// be read, or the disk has none.
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
fn attributes(path: &Path) -> Vec<(Vec<u8>, Vec<u8>)> {
    use rustix::fs::{getxattr, getxattr_query, listxattr, listxattr_query};
    let names = (|| {
        let mut names = vec![0u8; listxattr_query(path)?];
        let n = listxattr(path, names.as_mut_slice())?;
        names.truncate(n);
        Ok::<_, rustix::io::Errno>(names)
    })();
    let mut all = Vec::new();
    for name in names.unwrap_or_default().split(|&b| b == 0) {
        if name.is_empty() {
            continue;
        }
        let value = (|| {
            let mut value = vec![0u8; getxattr_query(path, name)?];
            let n = getxattr(path, name, value.as_mut_slice())?;
            value.truncate(n);
            Ok::<_, rustix::io::Errno>(value)
        })();
        if let Ok(value) = value {
            all.push((name.to_vec(), value));
        }
    }
    all
}

/// A test seam (REL-10): folder syncs fail, on every thread, for files in folders a test
/// chooses, so the tests of the app and the CLI reach their "saved, not confirmed" paths
/// (decision D7) through the real writes. Built only for tests: core's own, and the app's and
/// the CLI's through the `test-seams` feature, which only their dev-dependencies turn on, so
/// a release build never has it (CI checks the release binaries for [`sync_seam::VAR`]).
#[cfg(any(test, feature = "test-seams"))]
pub mod sync_seam {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// Names a folder in which every folder sync fails, for a program a test runs (the CLI).
    pub const VAR: &str = "LIMAREPDF_TEST_SYNC_FAILS";

    static FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    /// From now on, folder syncs fail for files in `dir` or a folder inside it.
    pub fn fail_in(dir: &Path) {
        lock().push(canonical(dir));
    }

    /// Folder syncs in `dir` work again.
    pub fn stop_failing_in(dir: &Path) {
        let dir = canonical(dir);
        lock().retain(|d| *d != dir);
    }

    fn lock() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
        FOLDERS.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn canonical(dir: &Path) -> PathBuf {
        std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
    }

    /// Whether the folder sync after replacing the file `path` is to fail.
    pub(super) fn fails(path: &Path) -> bool {
        let folder = canonical(path.parent().unwrap_or(Path::new(".")));
        let named = std::env::var_os(VAR).map(|d| canonical(Path::new(&d)));
        lock()
            .iter()
            .chain(named.as_ref())
            .any(|d| folder.starts_with(d))
    }
}

/// A test seam (PB-99): replacing a file in a folder a test holds stops on any thread just
/// before the file is checked and renamed over, and waits there until the test lets it go,
/// so the test can change the file from outside at that moment. Built only for tests, as
/// [`sync_seam`] is.
#[cfg(any(test, feature = "test-seams"))]
pub mod commit_seam {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Condvar, Mutex, MutexGuard};
    use std::time::Duration;

    /// How long a test waits for a replacement to arrive before it fails.
    const PATIENCE: Duration = Duration::from_secs(60);

    #[derive(Default)]
    struct State {
        /// Files whose replacement waits at the boundary, not yet taken by [`Hold::arrived`].
        arrived: Vec<PathBuf>,
        /// Releases given and not yet used.
        released: usize,
        /// The hold was dropped: every replacement goes on.
        ended: bool,
    }

    #[derive(Default)]
    struct Gate {
        state: Mutex<State>,
        changed: Condvar,
    }

    impl Gate {
        fn lock(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(|e| e.into_inner())
        }
    }

    static HOLDS: Mutex<Vec<(PathBuf, Arc<Gate>)>> = Mutex::new(Vec::new());

    fn holds() -> MutexGuard<'static, Vec<(PathBuf, Arc<Gate>)>> {
        HOLDS.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn canonical(dir: &Path) -> PathBuf {
        std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
    }

    /// Replacements of files in one folder, held until released one at a time. Dropping it
    /// lets every one go.
    pub struct Hold {
        dir: PathBuf,
        gate: Arc<Gate>,
    }

    /// From now on, each replacement of a file directly in `dir` waits at the boundary for a
    /// [`Hold::release`].
    pub fn hold(dir: &Path) -> Hold {
        let dir = canonical(dir);
        let gate = Arc::new(Gate::default());
        holds().push((dir.clone(), gate.clone()));
        Hold { dir, gate }
    }

    impl Hold {
        /// Waits until a replacement arrives at the boundary, and returns the file it is to
        /// replace. Panics when none arrives within a minute.
        pub fn arrived(&self) -> PathBuf {
            let mut s = self.gate.lock();
            while s.arrived.is_empty() {
                let (g, wait) = self
                    .gate
                    .changed
                    .wait_timeout(s, PATIENCE)
                    .unwrap_or_else(|e| e.into_inner());
                s = g;
                assert!(
                    !wait.timed_out() || !s.arrived.is_empty(),
                    "no replacement arrived in {}",
                    self.dir.display()
                );
            }
            s.arrived.remove(0)
        }

        /// Lets one held replacement go on (the next to arrive, when none waits yet).
        pub fn release(&self) {
            self.gate.lock().released += 1;
            self.gate.changed.notify_all();
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            holds().retain(|(_, g)| !Arc::ptr_eq(g, &self.gate));
            self.gate.lock().ended = true;
            self.gate.changed.notify_all();
        }
    }

    /// Called just before the file `path` is checked and replaced: waits there while a test
    /// holds its folder.
    pub(super) fn wait(path: &Path) {
        let folder = canonical(path.parent().unwrap_or(Path::new(".")));
        let gate = holds()
            .iter()
            .find(|(d, _)| *d == folder)
            .map(|(_, g)| g.clone());
        let Some(gate) = gate else { return };
        let mut s = gate.lock();
        s.arrived.push(path.to_path_buf());
        gate.changed.notify_all();
        while s.released == 0 && !s.ended {
            s = gate.changed.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        s.released = s.released.saturating_sub(1);
    }
}

/// Puts the written temporary file `tmp` at `path` only when nothing is there. Where the file
/// system has hard links, in one step: linked there, which fails when the name is taken, then
/// its temporary name removed. Without them, `path` is looked at just before the rename, which
/// leaves a moment for another writer to take the name.
fn place_new(tmp: &Path, path: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    let linked = match tests::links_fail(path) {
        true => Err(std::io::Error::other("a test made the link fail")),
        false => std::fs::hard_link(tmp, path),
    };
    #[cfg(not(test))]
    let linked = std::fs::hard_link(tmp, path);
    match linked {
        Ok(()) => {
            // The file is in place: a temporary name left behind only takes room.
            let _ = std::fs::remove_file(tmp);
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
        Err(_) if std::fs::symlink_metadata(path).is_ok() => Err(ErrorKind::AlreadyExists.into()),
        Err(_) => std::fs::rename(tmp, path),
    }
}

/// Syncs the folder holding `path`, which makes its rename durable (Unix). Windows has no
/// call for it: there the file is synced before the rename, and a power cut just after it
/// can still lose the rename (the platform note in docs/developer/architecture.md).
fn sync_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(r) = tests::folder_sync(path) {
        return r;
    }
    #[cfg(any(test, feature = "test-seams"))]
    if sync_seam::fails(path) {
        return Err(std::io::Error::other("a test made the folder sync fail"));
    }
    #[cfg(unix)]
    {
        let dir = path
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Creates a new, empty temporary file beside `path` for this user only, under a fresh name,
/// for a caller that writes, syncs and renames it itself.
pub(crate) fn create_private(path: &Path) -> Result<(PathBuf, File)> {
    let name = path.file_name().context("no file name to write")?;
    let (tmp, file) = create(path, name, true)?;
    #[cfg(unix)]
    {
        // The umask may have taken away this user's own read access.
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = file.set_permissions(std::fs::Permissions::from_mode(0o600)) {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
    }
    Ok((tmp, file))
}

/// Creates a new temporary file beside `path`, private to this user on Unix when `private`.
fn create(path: &Path, name: &OsStr, private: bool) -> Result<(PathBuf, File)> {
    #[cfg(not(unix))]
    let _ = private;
    for _ in 0..TRIES {
        let mut n = OsString::from(".");
        n.push(name);
        n.push(format!(".limarepdf-{}.tmp", suffix()));
        let tmp = path.with_file_name(n);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        match o.open(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(anyhow!(e).context(format!("creating {}", tmp.display()))),
        }
    }
    bail!(
        "couldn't make a temporary file beside {}: all {TRIES} names tried were taken",
        path.display()
    )
}

/// A fresh part for a temporary file's name: the process, a count and a random number (the
/// time when the system's random source fails). Only exclusive creation makes the temporary
/// file safe; the name just makes collisions rare.
fn suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    #[cfg(test)]
    if let Some(s) = tests::next_suffix() {
        return s;
    }
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let random = crate::pkcs12::random::<8>()
        .map(u64::from_ne_bytes)
        .unwrap_or_else(|_| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64)
        });
    format!("{}-{count}-{random:016x}", std::process::id())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io::Write;

    thread_local! {
        static SUFFIXES: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
        #[allow(clippy::type_complexity)]
        static OBSERVER: RefCell<Option<Box<dyn FnMut(&Path)>>> = const { RefCell::new(None) };
        #[allow(clippy::type_complexity)]
        static FOLDER_SYNC: RefCell<Option<Box<dyn FnMut(&Path) -> std::io::Result<()>>>> =
            const { RefCell::new(None) };
    }

    /// The folders where linking a new file into place fails.
    static NO_LINKS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

    /// From now on, linking a new file into place in `dir` fails on every thread, as on a disk
    /// without hard links (PB-168).
    pub(crate) fn no_links_in(dir: &Path) {
        let mut d = NO_LINKS.lock().unwrap_or_else(|e| e.into_inner());
        d.push(dir.to_path_buf());
    }

    /// Whether linking a new file to `path` is to fail ([`no_links_in`]).
    pub(super) fn links_fail(path: &Path) -> bool {
        let d = NO_LINKS.lock().unwrap_or_else(|e| e.into_inner());
        path.parent().is_some_and(|p| d.iter().any(|d| d == p))
    }

    /// What a test made of the sync of the folder holding `path`, in place of the real one.
    pub(super) fn folder_sync(path: &Path) -> Option<std::io::Result<()>> {
        FOLDER_SYNC.with(|s| s.borrow_mut().as_mut().map(|f| f(path)))
    }

    /// `f` is called in place of each folder sync on this thread, with the file replaced,
    /// until [`unwatch`].
    pub(crate) fn on_folder_sync(f: impl FnMut(&Path) -> std::io::Result<()> + 'static) {
        FOLDER_SYNC.with(|s| *s.borrow_mut() = Some(Box::new(f)));
    }

    /// The next name part a test chose, if any are left.
    pub(super) fn next_suffix() -> Option<String> {
        SUFFIXES.with(|s| s.borrow_mut().pop_front())
    }

    /// Called with the temporary file before its first byte and after its last one.
    pub(super) fn observe(tmp: &Path) {
        OBSERVER.with(|o| {
            if let Some(f) = o.borrow_mut().as_mut() {
                f(tmp)
            }
        })
    }

    /// The names this thread's next temporary files try first, in order.
    fn choose(suffixes: &[&str]) {
        SUFFIXES.with(|s| *s.borrow_mut() = suffixes.iter().map(|s| s.to_string()).collect());
    }

    /// `f` is called with the temporary file at the two points [`observe`] marks, on this
    /// thread, until [`unwatch`].
    #[cfg_attr(not(unix), allow(dead_code))]
    fn watch(f: impl FnMut(&Path) + 'static) {
        OBSERVER.with(|o| *o.borrow_mut() = Some(Box::new(f)));
    }

    pub(crate) fn unwatch() {
        OBSERVER.with(|o| *o.borrow_mut() = None);
        FOLDER_SYNC.with(|s| *s.borrow_mut() = None);
    }

    /// A fresh, empty folder for one test.
    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("limarepdf-atomic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The temporary name a chosen suffix gives for `doc`.
    fn tmp_name(dir: &Path, doc: &str, suffix: &str) -> PathBuf {
        dir.join(format!(".{doc}.limarepdf-{suffix}.tmp"))
    }

    /// Every file in `dir` with its contents, sorted, symbolic links as their target.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, String)> {
        let mut v: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                let what = match std::fs::read_link(&p) {
                    Ok(t) => format!("link to {}", t.display()),
                    Err(_) => String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned(),
                };
                (p, what)
            })
            .collect();
        v.sort();
        v
    }

    #[cfg(unix)]
    fn mode(p: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    fn set_mode(p: &Path, m: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    }

    /// Asserts every file in `dir` other than `skip` is for this user only, and that there
    /// is at least one.
    #[cfg(unix)]
    fn all_private(dir: &Path, skip: &[&Path]) {
        let mut seen = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if skip.contains(&p.as_path()) {
                continue;
            }
            assert_eq!(mode(&p) & 0o077, 0, "{} is readable by others", p.display());
            seen += 1;
        }
        assert!(seen > 0, "no temporary file was found");
    }

    /// A document's contents are never readable by others through the temporary file, from
    /// before its first byte to after its last.
    #[cfg(unix)]
    #[test]
    fn replacing_a_private_file_stays_private() {
        let dir = folder("private");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        set_mode(&doc, 0o600);
        let (d, o) = (dir.clone(), doc.clone());
        replace(&doc, Access::Keep, None, |w| {
            all_private(&d, &[&o]);
            for _ in 0..1000 {
                w.write_all(&[b'x'; 1024])?;
            }
            w.flush()?;
            all_private(&d, &[&o]);
            Ok(())
        })
        .unwrap();
        assert_eq!(mode(&doc), 0o600);
        assert_eq!(std::fs::read(&doc).unwrap().len(), 1024 * 1000);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The same through `write_file`, the path signed saves take, and `Pdf::save`.
    #[cfg(unix)]
    #[test]
    fn signed_and_plain_saves_stay_private() {
        let dir = folder("write-file");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        set_mode(&doc, 0o600);
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let (d, o, c) = (dir.clone(), doc.clone(), calls.clone());
        watch(move |tmp| {
            assert!(tmp.exists());
            all_private(&d, &[&o]);
            c.set(c.get() + 1);
        });
        crate::write_file(&doc, b"signed").unwrap();
        assert_eq!(calls.get(), 2);
        let mut p = crate::Pdf::new();
        p.insert_blank(0, 300.0, 200.0).unwrap();
        p.save(&doc).unwrap();
        assert_eq!(calls.get(), 4);
        unwatch();
        assert_eq!(mode(&doc), 0o600);
        assert!(std::fs::read(&doc).unwrap().starts_with(b"%PDF"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A saved file keeps the original's mode; a new file gets the default one.
    #[cfg(unix)]
    #[test]
    fn modes_of_saved_files() {
        let dir = folder("modes");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        set_mode(&doc, 0o644);
        crate::write_file(&doc, b"new").unwrap();
        assert_eq!(mode(&doc), 0o644);
        set_mode(&doc, 0o640);
        crate::write_file(&doc, b"newer").unwrap();
        assert_eq!(mode(&doc), 0o640);
        let plain = dir.join("plain");
        File::create(&plain).unwrap();
        let fresh = dir.join("fresh.pdf");
        crate::write_file(&fresh, b"new").unwrap();
        assert_eq!(mode(&fresh), mode(&plain));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A stale file at the name older versions used (or one another user planted) is left
    /// as it is, and the save still succeeds.
    #[test]
    fn a_stale_temporary_file_is_left_alone() {
        let dir = folder("stale");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        let pid = std::process::id().to_string();
        let stale = tmp_name(&dir, "doc.pdf", &pid);
        std::fs::write(&stale, "stale").unwrap();
        #[cfg(unix)]
        {
            set_mode(&doc, 0o600);
            set_mode(&stale, 0o644);
            let (d, o, s) = (dir.clone(), doc.clone(), stale.clone());
            watch(move |tmp| {
                assert_ne!(tmp, s);
                all_private(&d, &[&o, &s]);
            });
        }
        choose(&[&pid]);
        crate::write_file(&doc, b"new").unwrap();
        unwatch();
        assert_eq!(std::fs::read(&doc).unwrap(), b"new");
        assert_eq!(std::fs::read(&stale).unwrap(), b"stale");
        #[cfg(unix)]
        assert_eq!(mode(&stale), 0o644);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A symbolic link at a chosen name is neither followed nor removed.
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_name_is_not_followed() {
        let dir = folder("link");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        let target = dir.join("target");
        std::fs::write(&target, "keep").unwrap();
        set_mode(&target, 0o644);
        let link = tmp_name(&dir, "doc.pdf", "a");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let dangling = tmp_name(&dir, "doc.pdf", "b");
        std::os::unix::fs::symlink(dir.join("nothing"), &dangling).unwrap();
        choose(&["a", "b"]);
        crate::write_file(&doc, b"new").unwrap();
        assert_eq!(std::fs::read(&doc).unwrap(), b"new");
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        assert_eq!(mode(&target), 0o644);
        assert_eq!(std::fs::read_link(&link).unwrap(), target);
        assert_eq!(std::fs::read_link(&dangling).unwrap(), dir.join("nothing"));
        assert!(!dir.join("nothing").exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Taken names are skipped; when every name tried is taken, the save fails and nothing
    /// changes.
    #[test]
    fn collisions() {
        let dir = folder("collide");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        let names: Vec<String> = (0..TRIES).map(|i| format!("taken{i}")).collect();
        for n in &names {
            std::fs::write(tmp_name(&dir, "doc.pdf", n), n).unwrap();
        }
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();

        choose(&refs[..3]);
        crate::write_file(&doc, b"new").unwrap();
        assert_eq!(std::fs::read(&doc).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), TRIES + 1);

        let before = snapshot(&dir);
        choose(&refs);
        let e = crate::write_file(&doc, b"newer").unwrap_err();
        assert!(e.to_string().contains("names tried were taken"), "{e}");
        assert_eq!(snapshot(&dir), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// `write_private` gets the same exclusive creation, and is private throughout.
    #[test]
    fn private_files() {
        let dir = folder("write-private");
        let file = dir.join("trust.txt");
        std::fs::write(&file, "old").unwrap();
        let stale = tmp_name(&dir, "trust.txt", "stale");
        std::fs::write(&stale, "stale").unwrap();
        let old_name = dir.join("trust.txt.tmp");
        std::fs::write(&old_name, "older").unwrap();
        #[cfg(unix)]
        {
            set_mode(&stale, 0o644);
            set_mode(&old_name, 0o644);
            let (d, f, s, n) = (dir.clone(), file.clone(), stale.clone(), old_name.clone());
            watch(move |_| all_private(&d, &[&f, &s, &n]));
        }
        choose(&["stale"]);
        crate::write_private(&file, b"new").unwrap();
        unwatch();
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(std::fs::read(&stale).unwrap(), b"stale");
        assert_eq!(std::fs::read(&old_name).unwrap(), b"older");
        #[cfg(unix)]
        {
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(&stale), 0o644);
            let target = dir.join("target");
            std::fs::write(&target, "keep").unwrap();
            std::os::unix::fs::symlink(&target, tmp_name(&dir, "trust.txt", "link")).unwrap();
            choose(&["link"]);
            crate::write_private(&file, b"newer").unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), b"keep");
            assert_eq!(std::fs::read(&file).unwrap(), b"newer");
            std::fs::remove_file(target).unwrap();
            std::fs::remove_file(tmp_name(&dir, "trust.txt", "link")).unwrap();
        }

        let names: Vec<String> = (0..TRIES).map(|i| format!("taken{i}")).collect();
        for n in &names {
            std::fs::write(tmp_name(&dir, "trust.txt", n), n).unwrap();
        }
        let before = snapshot(&dir);
        choose(&names.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(crate::write_private(&file, b"newest").is_err());
        assert_eq!(snapshot(&dir), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Recovery copies' temporary files (`disk::create_private_temp`): a stale file and a
    /// symbolic link at a name are skipped, not opened, followed or removed, and the file is
    /// private from the start.
    #[test]
    fn private_temporary_files() {
        let dir = folder("private-temp");
        let copy = dir.join("t1-2-3.pdf");
        let stale = tmp_name(&dir, "t1-2-3.pdf", "stale");
        std::fs::write(&stale, "stale").unwrap();
        let mut names = vec!["stale"];
        #[cfg(unix)]
        {
            let target = dir.join("target");
            std::fs::write(&target, "keep").unwrap();
            std::os::unix::fs::symlink(&target, tmp_name(&dir, "t1-2-3.pdf", "link")).unwrap();
            names.push("link");
        }
        names.push("fresh");
        choose(&names);
        let before = snapshot(&dir);
        let (tmp, f) = crate::disk::create_private_temp(&copy).unwrap();
        drop(f);
        assert_eq!(tmp, tmp_name(&dir, "t1-2-3.pdf", "fresh"));
        assert_eq!(std::fs::read(&tmp).unwrap(), b"");
        #[cfg(unix)]
        assert_eq!(mode(&tmp), 0o600);
        std::fs::remove_file(&tmp).unwrap();
        assert_eq!(snapshot(&dir), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A write that fails half way leaves the original's bytes and permissions, and no
    /// temporary file (R2).
    #[test]
    fn a_failed_write_leaves_the_original() {
        let dir = folder("half");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "original").unwrap();
        #[cfg(unix)]
        set_mode(&doc, 0o640);
        let e = replace(&doc, Access::Keep, None, |w| {
            w.write_all(&[b'x'; 3 << 20])?;
            bail!("the disk is full")
        })
        .unwrap_err();
        assert_eq!(e.to_string(), "the disk is full");
        assert_eq!(std::fs::read(&doc).unwrap(), b"original");
        #[cfg(unix)]
        assert_eq!(mode(&doc), 0o640);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A replaced document keeps its group, as it keeps its permissions: the new file isn't
    /// left with the group new files get, which the permissions would then give access to.
    /// Checked with another group this user is in; with no other, there is nothing to check.
    #[cfg(unix)]
    #[test]
    fn a_replaced_document_keeps_its_group() {
        use std::os::unix::fs::MetadataExt;
        let dir = folder("group");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "original").unwrap();
        let first = std::fs::metadata(&doc).unwrap().gid();
        let other = (rustix::process::getgroups().unwrap().into_iter())
            .map(|g| g.as_raw())
            .find(|&g| g != first && std::os::unix::fs::chown(&doc, None, Some(g)).is_ok());
        if let Some(other) = other {
            set_mode(&doc, 0o640);
            replace(&doc, Access::Keep, None, |w| Ok(w.write_all(b"new")?)).unwrap();
            assert_eq!(std::fs::read(&doc).unwrap(), b"new");
            assert_eq!(std::fs::metadata(&doc).unwrap().gid(), other);
            assert_eq!(mode(&doc), 0o640);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A replaced document keeps its extended attributes (on macOS its tags and where it
    /// was downloaded from; on Linux its access control list is one). On a disk without
    /// them there is nothing to check.
    #[cfg(any(target_vendor = "apple", target_os = "linux"))]
    #[test]
    fn a_replaced_document_keeps_its_extended_attributes() {
        use rustix::fs::{setxattr, XattrFlags};
        let dir = folder("attributes");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "original").unwrap();
        let (name, value) = ("user.limarepdf.test", b"kept \0 as it was".as_slice());
        if setxattr(&doc, name, value, XattrFlags::empty()).is_ok() {
            replace(&doc, Access::Keep, None, |w| Ok(w.write_all(b"new")?)).unwrap();
            assert_eq!(std::fs::read(&doc).unwrap(), b"new");
            let had = attributes(&doc);
            assert!(
                had.contains(&(name.as_bytes().to_vec(), value.to_vec())),
                "{had:?}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The folder is synced once per save, after the rename (R04): the new file is in place
    /// and the temporary one gone. The same for documents and private files.
    #[test]
    fn the_folder_is_synced_after_the_rename() {
        let dir = folder("sync");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let (d, c) = (dir.clone(), calls.clone());
        on_folder_sync(move |path| {
            assert_eq!(path.parent(), Some(d.canonicalize().unwrap().as_path()));
            assert_eq!(std::fs::read(path).unwrap(), b"new");
            assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
            c.set(c.get() + 1);
            Ok(())
        });
        crate::write_file(&doc, b"new").unwrap();
        assert_eq!(calls.get(), 1);
        std::fs::remove_file(&doc).unwrap();
        crate::write_private(&dir.canonicalize().unwrap().join("doc.pdf"), b"new").unwrap();
        assert_eq!(calls.get(), 2);
        unwatch();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A folder sync that fails after the rename is a third outcome, apart from saved and
    /// failed (decision D7): the error says the file was saved but not confirmed on disk,
    /// and the new file is in place. A file system that can't sync folders at all counts as
    /// synced.
    #[test]
    fn a_failed_folder_sync_is_not_confirmed() {
        let dir = folder("sync-fails");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        on_folder_sync(|_| Err(std::io::Error::other("test failure")));
        let e = crate::write_file(&doc, b"new").unwrap_err();
        let n = e.downcast_ref::<NotConfirmed>().expect("not confirmed");
        assert_eq!(n.path, doc.canonicalize().unwrap());
        assert!(e.to_string().contains("couldn't confirm"), "{e}");
        assert_eq!(std::fs::read(&doc).unwrap(), b"new");
        let mut p = crate::Pdf::new();
        p.insert_blank(0, 300.0, 200.0).unwrap();
        let e = p.save(&doc).unwrap_err();
        assert!(e.downcast_ref::<NotConfirmed>().is_some(), "{e:#}");
        assert!(std::fs::read(&doc).unwrap().starts_with(b"%PDF"));
        let e = crate::write_private(&doc, b"private").unwrap_err();
        assert!(e.downcast_ref::<NotConfirmed>().is_some(), "{e:#}");
        assert_eq!(std::fs::read(&doc).unwrap(), b"private");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        on_folder_sync(|_| Err(std::io::ErrorKind::InvalidInput.into()));
        crate::write_file(&doc, b"unsyncable").unwrap();
        on_folder_sync(|_| Err(std::io::ErrorKind::Unsupported.into()));
        crate::write_file(&doc, b"unsupported").unwrap();
        unwatch();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// REL-10: a split whose parts are written on rayon's threads, each folder sync failing
    /// (the seam reaches every thread): every part is written all the same, and the error is
    /// one part's "not confirmed", not a failure saying how many were written before it.
    #[test]
    fn a_split_not_confirmed_writes_every_part() {
        let dir = folder("split-unconfirmed");
        let mut p = crate::Pdf::new();
        for i in 0..6 {
            p.insert_blank(i, 300.0, 200.0).unwrap();
        }
        let part = |n: usize, _: Option<&str>| dir.join(format!("part-{n}.pdf"));
        super::sync_seam::fail_in(&dir);
        let e = p.split(crate::SplitBy::Every(1), part).unwrap_err();
        super::sync_seam::stop_failing_in(&dir);
        let n = e.downcast_ref::<NotConfirmed>().expect("not confirmed");
        // A new part is named as given, not resolved (on macOS the temporary folder is behind
        // a link, on Windows resolving adds `\\?\`), so both sides are resolved to compare.
        let named = n.path.canonicalize().unwrap();
        assert!(named.starts_with(dir.canonicalize().unwrap()), "{e:#}");
        assert!(!format!("{e:#}").contains("were written before"), "{e:#}");
        for n in 1..=6 {
            let part = std::fs::read(dir.join(format!("part-{n}.pdf"))).unwrap();
            assert!(part.starts_with(b"%PDF"), "part {n}");
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 6);
        // Working again, the same split is done.
        assert_eq!(p.split(crate::SplitBy::Every(1), part).unwrap(), 6);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Runs `save` on this thread, with `outside` done (as another app would) while the save
    /// waits at the replacement boundary, its temporary file complete. What `save` returns.
    fn at_the_boundary(
        dir: &Path,
        outside: impl FnOnce() + Send,
        save: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let hold = super::commit_seam::hold(dir);
        std::thread::scope(|s| {
            s.spawn(|| {
                let arrived = hold.arrived();
                assert_eq!(
                    arrived.parent(),
                    Some(dir.canonicalize().unwrap().as_path())
                );
                let tmp: Vec<_> = std::fs::read_dir(dir)
                    .unwrap()
                    .map(|e| e.unwrap())
                    .filter(|e| e.file_name().to_string_lossy().contains(".limarepdf-"))
                    .collect();
                assert_eq!(tmp.len(), 1, "one temporary file");
                assert!(tmp[0].metadata().unwrap().len() > 0, "written");
                outside();
                hold.release();
            });
            save()
        })
    }

    /// PB-99: a file another app changes while the new contents are written isn't replaced.
    /// The save is refused at the replacement boundary with a `ChangedOnDisk`: the file keeps
    /// the other app's bytes, no temporary file is left and the folder isn't synced. The same
    /// through `write_file_expecting` (signed saves) and `Pdf::save_expecting`.
    #[test]
    fn a_file_changed_while_it_is_saved_is_not_replaced() {
        let dir = folder("changed");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        let known = crate::disk::version(&doc).unwrap();
        let syncs = std::rc::Rc::new(std::cell::Cell::new(0));
        let c = syncs.clone();
        on_folder_sync(move |_| {
            c.set(c.get() + 1);
            Ok(())
        });
        // Written over in place, as an app that doesn't save atomically does.
        let e = at_the_boundary(
            &dir,
            || std::fs::write(&doc, "outside").unwrap(),
            || crate::write_file_expecting(&doc, b"new", Some(&known)),
        )
        .unwrap_err();
        let changed = e.downcast_ref::<ChangedOnDisk>().expect("changed on disk");
        assert_eq!(changed.path, doc.canonicalize().unwrap());
        assert!(changed.now.same_bytes(&crate::disk::version(&doc).unwrap()));
        assert_eq!(
            e.to_string(),
            "\"doc.pdf\" was changed by another app while it was being saved, so it wasn't \
             replaced"
        );
        assert_eq!(std::fs::read(&doc).unwrap(), b"outside");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(syncs.get(), 0);

        // Replaced by another file, as an app that saves atomically does.
        let known = crate::disk::version(&doc).unwrap();
        let mut p = crate::Pdf::new();
        p.insert_blank(0, 300.0, 200.0).unwrap();
        let other = dir.join("other");
        let e = at_the_boundary(
            &dir,
            || {
                std::fs::write(&other, "renamed over").unwrap();
                std::fs::rename(&other, &doc).unwrap();
            },
            || p.save_expecting(&doc, Some(&known)),
        )
        .unwrap_err();
        assert!(e.downcast_ref::<ChangedOnDisk>().is_some(), "{e:#}");
        assert_eq!(std::fs::read(&doc).unwrap(), b"renamed over");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(syncs.get(), 0);
        unwatch();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// PB-28 (2): a file changed in place at the same size, its time then put back, isn't
    /// replaced. Its size, time and inode are as they were read, long enough ago to be
    /// trusted, so only its bytes tell the change; the boundary always compares them.
    #[test]
    fn a_change_that_keeps_the_size_and_time_is_not_replaced() {
        let dir = folder("kept-time");
        let doc = dir.join("doc.pdf");
        std::fs::write(&doc, "old").unwrap();
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let open = || std::fs::OpenOptions::new().write(true).open(&doc).unwrap();
        open().set_modified(hour_ago).unwrap();
        let known = crate::disk::version(&doc).unwrap();
        let e = at_the_boundary(
            &dir,
            || {
                let f = open();
                (&f).write_all(b"0ld").unwrap();
                f.set_modified(hour_ago).unwrap();
                // The quick check alone takes it as unchanged.
                let quick = crate::disk::compare(&doc, &known).unwrap();
                assert!(matches!(quick, crate::disk::OnDisk::Same(_)), "{quick:?}");
            },
            || crate::write_file_expecting(&doc, b"new", Some(&known)),
        )
        .unwrap_err();
        let changed = e.downcast_ref::<ChangedOnDisk>().expect("changed on disk");
        assert!(changed.now.same_bytes(&crate::disk::version(&doc).unwrap()));
        assert_eq!(std::fs::read(&doc).unwrap(), b"0ld");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// With an expectation, a file still as expected at the boundary is replaced as before:
    /// unchanged, touched with the same bytes, removed, or unreadable. Private files, kept
    /// permissions and "saved, not confirmed" are as without one.
    #[test]
    fn an_expected_file_is_replaced() {
        let dir = folder("expected");
        let doc = dir.join("doc.pdf");
        let now = || crate::disk::version(&doc).unwrap();
        let read = || std::fs::read(&doc).unwrap();
        std::fs::write(&doc, "old").unwrap();
        #[cfg(unix)]
        set_mode(&doc, 0o640);
        let known = now();
        at_the_boundary(
            &dir,
            || {},
            || crate::write_file_expecting(&doc, b"new", Some(&known)),
        )
        .unwrap();
        assert_eq!(read(), b"new");
        #[cfg(unix)]
        assert_eq!(mode(&doc), 0o640);

        // Touched: written again with the same bytes, so its time is new.
        let known = now();
        at_the_boundary(
            &dir,
            || std::fs::write(&doc, "new").unwrap(),
            || crate::write_file_expecting(&doc, b"newer", Some(&known)),
        )
        .unwrap();
        assert_eq!(read(), b"newer");

        let known = now();
        at_the_boundary(
            &dir,
            || std::fs::remove_file(&doc).unwrap(),
            || crate::write_file_expecting(&doc, b"again", Some(&known)),
        )
        .unwrap();
        assert_eq!(read(), b"again");

        // A user who can read anything finds it unchanged, which is replaced too.
        #[cfg(unix)]
        {
            let known = now();
            at_the_boundary(
                &dir,
                || set_mode(&doc, 0o000),
                || crate::write_file_expecting(&doc, b"unreadable", Some(&known)),
            )
            .unwrap();
            assert_eq!(read(), b"unreadable");
            assert_eq!(mode(&doc), 0o640);
        }

        let known = now();
        replace(&doc, Access::Private, Some(&known), |w| {
            Ok(w.write_all(b"private")?)
        })
        .unwrap();
        assert_eq!(read(), b"private");
        #[cfg(unix)]
        assert_eq!(mode(&doc), 0o600);

        let known = now();
        super::sync_seam::fail_in(&dir);
        let e = crate::write_file_expecting(&doc, b"unconfirmed", Some(&known)).unwrap_err();
        super::sync_seam::stop_failing_in(&dir);
        assert!(e.downcast_ref::<NotConfirmed>().is_some(), "{e:#}");
        assert_eq!(read(), b"unconfirmed");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
