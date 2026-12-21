//! The system's own apps for files and folders: a folder shown in its file manager, a file
//! selected there where the system can, and a file opened with the app the system has for
//! its type, as an attached file is (#245). Each is started on its own and waited for on a
//! thread of its own, so it leaves nothing behind. Tests record what would be started, and
//! start nothing.

use std::path::Path;
#[cfg(not(test))]
use std::process::{Command, Stdio};

/// What was asked of the system.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launched {
    Shown(std::path::PathBuf),
    Opened(std::path::PathBuf),
}

#[cfg(test)]
thread_local! {
    /// What tests asked to show or open, in order.
    pub static LAUNCHED: std::cell::RefCell<Vec<Launched>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

/// Show `path` in the system's file manager: a folder itself; for a file, its folder, the
/// file selected in it on macOS and Windows (Linux's file managers can't be asked to).
pub fn show_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    {
        let shown = Launched::Shown(path.to_path_buf());
        LAUNCHED.with(|l| l.borrow_mut().push(shown));
        Ok(())
    }
    #[cfg(not(test))]
    {
        let folder = path.is_dir();
        #[cfg(target_os = "windows")]
        let cmd = {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("explorer");
            if folder {
                c.arg(path);
            } else {
                // Explorer reads its own quoting, which `arg` doesn't give.
                c.raw_arg(format!("/select,\"{}\"", path.display()));
            }
            c
        };
        #[cfg(target_os = "macos")]
        let cmd = {
            let mut c = Command::new("open");
            if !folder {
                c.arg("-R");
            }
            c.arg(path);
            c
        };
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let cmd = {
            let mut c = Command::new("xdg-open");
            c.arg(match folder {
                true => path,
                false => path.parent().unwrap_or(path),
            });
            c
        };
        start(cmd)
    }
}

/// Open `file` with the app the system has for its type.
pub fn open_with_app(file: &Path) -> std::io::Result<()> {
    #[cfg(test)]
    {
        let opened = Launched::Opened(file.to_path_buf());
        LAUNCHED.with(|l| l.borrow_mut().push(opened));
        Ok(())
    }
    #[cfg(not(test))]
    {
        #[cfg(target_os = "windows")]
        let cmd = {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("explorer");
            c.raw_arg(format!("\"{}\"", file.display()));
            c
        };
        #[cfg(target_os = "macos")]
        let cmd = {
            let mut c = Command::new("open");
            c.arg(file);
            c
        };
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let cmd = {
            let mut c = Command::new("xdg-open");
            c.arg(file);
            c
        };
        start(cmd)
    }
}

/// Start `cmd` with nothing to read or write, and wait for it on a thread of its own, so it
/// isn't left behind when it ends.
#[cfg(not(test))]
fn start(mut cmd: Command) -> std::io::Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
