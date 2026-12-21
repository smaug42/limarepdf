//! Attached files opened outside LimarePDF (#245, the plan's Q2). A PDF opens in a tab of
//! its own; programs, scripts and files with no type are never opened, only saved; any other
//! file opens with the app the system has for its type, after a warning, every time. Such a
//! file is written read-only into this run's own folder under the system's temporary folder,
//! private to the user, which goes when LimarePDF closes; on Windows it is marked as come
//! from the internet, as a download is. The run holds a lock in it: a
//! folder whose lock nobody holds was left by a run that stopped without closing, and goes
//! at the next start.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The start of each run's folder's name in the temporary folder.
const PREFIX: &str = "limarepdf-opened-";
/// The lock file in it, held while the run lasts.
const LOCK: &str = ".lock";

/// What the warning before opening an attached file says (the plan's Q2).
pub const WARNING: &str =
    "Files attached to a document can harm your computer. Open it only if you trust who sent it.";

/// How an attached file named `name` is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// A PDF, in a LimarePDF tab of its own.
    Here,
    /// With the system's app for its type, after the warning.
    Outside,
    /// Never: a program or a script, or a file with no type. It can only be saved.
    SaveOnly,
}

/// The extensions of programs and scripts on Windows, macOS and Linux, and of what runs
/// them (shortcuts, installers, settings files, disk images that would be mounted), lower
/// case, each system's in a list: never opened.
const RUNS: [&str; 4] = [
    // Windows: programs, installers, scripts and what runs them.
    "exe com bat cmd msi msp mst msu msc scr pif cpl dll ocx sys drv ps1 ps1xml ps2 ps2xml \
     psc1 psc2 psd1 psm1 vb vbe vbs vbscript js jse wsf wsh wsc ws sct hta lnk reg inf url scf \
     shb shs application appref-ms gadget appx appxbundle msix msixbundle ppkg jar jnlp chm hlp \
     library-ms search-ms searchconnector-ms settingcontent-ms xll xbap website diagcab msh \
     msh1 msh2 mshxml iso img vhd vhdx",
    // macOS, its location files too, which can start an app.
    "app command tool pkg mpkg scpt scptd applescript workflow terminal action osax prefpane \
     kext dylib dmg fileloc webloc inetloc afploc ftploc mailloc",
    // Linux and Unix.
    "sh bash zsh csh tcsh ksh fish run bin out elf so appimage desktop deb rpm snap flatpakref",
    // Scripts any system may run.
    "py pyc pyo pyw pyz pl pm rb php lua tcl r awk",
];

/// How an attached file named `name` is opened: by its extension, any case.
pub fn opens(name: &str) -> Opens {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let runs = |e: &str| RUNS.iter().any(|l| l.split_whitespace().any(|r| r == e));
    match ext.as_deref() {
        None | Some("") => Opens::SaveOnly,
        Some("pdf") => Opens::Here,
        Some(e) if runs(e) => Opens::SaveOnly,
        Some(_) => Opens::Outside,
    }
}

/// Whether an attached file named `name` is opened at all, here or outside: not only saved.
pub fn can_open(name: &str) -> bool {
    opens(name) != Opens::SaveOnly
}

/// This run's folder for opened files, made at first use in the temporary folder, with the
/// lock that says the run is still using it.
pub struct Opened {
    /// Where the run's folder is made: the system's temporary folder, a test's own in tests.
    temp: PathBuf,
    held: Option<(PathBuf, File)>,
    /// How many files it has been given: each goes in a folder of its own, so two of the
    /// same name don't meet.
    count: usize,
}

impl Default for Opened {
    fn default() -> Self {
        Self::in_folder(std::env::temp_dir())
    }
}

impl Opened {
    /// Its folder to be made in `temp`.
    pub fn in_folder(temp: PathBuf) -> Self {
        Self {
            temp,
            held: None,
            count: 0,
        }
    }

    /// Write `bytes` as `name` (already made safe to save) into this run's folder,
    /// read-only; its path.
    pub fn write(&mut self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        let dir = match &self.held {
            Some((dir, _)) => dir.clone(),
            None => {
                let (dir, lock) = make_folder(&self.temp)?;
                self.held = Some((dir.clone(), lock));
                dir
            }
        };
        self.count += 1;
        let inner = dir.join(self.count.to_string());
        private_dir(&inner)?;
        let path = inner.join(name);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o400);
        }
        let written = o.open(&path).and_then(|mut f| {
            use std::io::Write;
            f.write_all(bytes)?;
            // Before it is read-only, which Windows holds its marks to too.
            mark_from_internet(&path);
            let mut read_only = f.metadata()?.permissions();
            read_only.set_readonly(true);
            f.set_permissions(read_only)
        });
        if let Err(e) = written {
            let _ = remove_all(&inner);
            return Err(e);
        }
        Ok(path)
    }

    /// This run's folder, once made.
    #[cfg(test)]
    pub fn folder(&self) -> Option<&Path> {
        self.held.as_ref().map(|(dir, _)| dir.as_path())
    }

    /// Remove this run's folder and what was opened from it, at close. An app may still
    /// have a file open: what can't be removed then goes at a later start.
    pub fn remove(&mut self) {
        if let Some((dir, lock)) = self.held.take() {
            drop(lock);
            let _ = remove_all(&dir);
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Remove the folders earlier runs left in `temp`: those whose lock no running LimarePDF
/// holds. Ours and other users' are left as they are.
pub fn clear_left(temp: &Path) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        if !name.to_string_lossy().starts_with(PREFIX) {
            continue;
        }
        // A folder, not a link to one, and this user's.
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !m.is_dir() || !ours(&m) {
            continue;
        }
        let dir = e.path();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join(LOCK));
        let free = match lock {
            Ok(f) => match f.try_lock() {
                Ok(()) => true,
                Err(std::fs::TryLockError::WouldBlock) => false,
                Err(std::fs::TryLockError::Error(_)) => false,
            },
            // Stopped before its lock was made.
            Err(e) => e.kind() == io::ErrorKind::NotFound,
        };
        if free {
            let _ = remove_all(&dir);
        }
    }
}

/// Make this run's folder in `temp`, under a name no other has, private to the user, with
/// its lock taken.
fn make_folder(temp: &Path) -> io::Result<(PathBuf, File)> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let pid = std::process::id();
    for n in 0..100u32 {
        let dir = temp.join(format!("{PREFIX}{pid}-{stamp:x}-{n}"));
        match private_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        let lock = File::create_new(dir.join(LOCK)).and_then(|f| match f.try_lock() {
            Ok(()) => Ok(f),
            Err(std::fs::TryLockError::WouldBlock) => Err(io::Error::other("already held")),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        });
        return match lock {
            Ok(f) => Ok((dir, f)),
            Err(e) => {
                let _ = remove_all(&dir);
                Err(e)
            }
        };
    }
    Err(io::Error::other("no free name in the temporary folder"))
}

/// Mark `file` as come from the internet, as Windows marks a download (its "mark of the
/// web"), so the app that opens it is as careful as with one: Office's Protected View, say.
/// Where it can't be marked (not on NTFS), it is opened all the same, after the warning.
fn mark_from_internet(file: &Path) {
    #[cfg(windows)]
    {
        let mut stream = file.as_os_str().to_os_string();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(windows))]
    let _ = file;
}

/// Make the folder `dir`, new, that only this user may enter.
fn private_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(dir)
    }
    // The user's own temporary folder, which only they may enter.
    #[cfg(not(unix))]
    std::fs::create_dir(dir)
}

/// Whether the folder `m` describes is this user's (always, but on Unix).
fn ours(m: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        m.uid() == limarepdf_core::disk::user_id()
    }
    #[cfg(not(unix))]
    {
        let _ = m;
        true
    }
}

/// Remove `dir` and all in it, read-only files too (Windows won't remove those).
fn remove_all(dir: &Path) -> io::Result<()> {
    #[cfg(windows)]
    writable(dir);
    std::fs::remove_dir_all(dir)
}

/// Make the files in `dir` writable again, and in the folders in it, for Windows to remove
/// them. Links aren't followed.
#[cfg(windows)]
fn writable(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if m.is_dir() {
            writable(&e.path());
        } else if m.permissions().readonly() {
            let mut p = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(false);
            let _ = std::fs::set_permissions(e.path(), p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder of its own for a test, empty; removed when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("limarepdf-test-{name}-{}", std::process::id()));
            let _ = remove_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = remove_all(&self.0);
        }
    }

    /// The run's folders in `temp`.
    fn folders(temp: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(temp)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(PREFIX))
            .collect();
        out.sort();
        out
    }

    /// Q2: a PDF opens here; programs, scripts and files with no type only save, whatever
    /// the case of their extension; anything else opens outside, after the warning.
    #[test]
    fn programs_scripts_and_files_with_no_type_are_only_saved() {
        assert_eq!(opens("plan.pdf"), Opens::Here);
        assert_eq!(opens("PLAN.PDF"), Opens::Here);
        let only_saved = "setup.exe run.BAT x.cmd go.sh tool.js a.vbs s.ps1 m.py Thing.app \
                          w.lnk k.desktop x.AppImage disk.iso a.fileloc readme dotted. .hidden \
                          invoice.pdf.exe";
        for name in only_saved.split(' ') {
            assert_eq!(opens(name), Opens::SaveOnly, "{name}");
        }
        for name in "notes.txt budget.xlsx photo.JPG letter.docx song.mp3".split(' ') {
            assert_eq!(opens(name), Opens::Outside, "{name}");
        }
    }

    /// Files are written read-only, each in a folder of its own in the run's private folder,
    /// so two of the same name don't meet; the folder goes at close.
    #[test]
    fn files_are_written_read_only_in_the_runs_own_folder_which_goes_at_close() {
        let temp = Temp::new("opened-write");
        let mut o = Opened::in_folder(temp.0.clone());
        let a = o.write("notes.txt", b"walrus one").unwrap();
        let b = o.write("notes.txt", b"walrus two").unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), b"walrus one");
        assert_eq!(std::fs::read(&b).unwrap(), b"walrus two");
        assert!(std::fs::metadata(&a).unwrap().permissions().readonly());
        let dir = o.folder().unwrap().to_path_buf();
        assert!(a.starts_with(&dir) && b.starts_with(&dir));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "not private");
        }
        assert_eq!(folders(&temp.0).len(), 1);
        o.remove();
        assert!(folders(&temp.0).is_empty(), "left at close");
    }

    /// At start, a folder whose lock nobody holds goes, one made before its lock too; one a
    /// running LimarePDF holds stays, and so does anything else in the temporary folder.
    #[test]
    fn folders_left_by_runs_that_stopped_go_at_the_next_start() {
        let temp = Temp::new("opened-left");
        let mut running = Opened::in_folder(temp.0.clone());
        running.write("held.txt", b"walrus").unwrap();
        // One that stopped: its folder and file, its lock let go.
        let mut stopped = Opened::in_folder(temp.0.clone());
        stopped.write("left.txt", b"walrus").unwrap();
        let (left, lock) = stopped.held.take().unwrap();
        drop(lock);
        // One that stopped before its lock was made.
        let bare = temp.0.join(format!("{PREFIX}bare"));
        std::fs::create_dir(&bare).unwrap();
        let other = temp.0.join("someone-else");
        std::fs::create_dir(&other).unwrap();
        clear_left(&temp.0);
        let now = folders(&temp.0);
        let held = running.folder().unwrap().file_name().unwrap();
        assert_eq!(now, [held.to_string_lossy()], "{now:?}");
        assert!(!left.exists() && !bare.exists());
        assert!(other.exists(), "another's folder went");
    }
}
