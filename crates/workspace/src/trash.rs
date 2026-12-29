//! Moves files to the trash of the system, where people can get them back. It
//! never deletes anything itself.

use clover_words::t;
use std::io;
use std::path::Path;
#[cfg(not(target_os = "linux"))]
use std::process::Command;

#[cfg(target_os = "windows")]
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let kind = if path.is_dir() { "Directory" } else { "File" };
    // The path goes in through the environment, so that no name can be read as
    // a part of the script.
    let script = format!(
        "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName Microsoft.VisualBasic; \
         [Microsoft.VisualBasic.FileIO.FileSystem]::Delete{kind}($env:CLOVER_TRASH, \
         'OnlyErrorDialogs', 'SendToRecycleBin')"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env("CLOVER_TRASH", path)
        .creation_flags(NO_WINDOW)
        .output()?;
    check(output, path)
}

#[cfg(target_os = "macos")]
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    // Part of macOS since version 14. Before, only Finder can do it.
    let trash = Path::new("/usr/bin/trash");
    let output = if trash.exists() {
        Command::new(trash).arg(path).output()?
    } else {
        Command::new("osascript")
            .args(["-e", "on run argv"])
            .args([
                "-e",
                "tell application \"Finder\" to delete (POSIX file (item 1 of argv) as alias)",
            ])
            .args(["-e", "end run"])
            .arg(path)
            .output()?
    };
    check(output, path)
}

#[cfg(not(target_os = "linux"))]
fn check(output: std::process::Output, path: &Path) -> io::Result<()> {
    if output.status.success() && path.symlink_metadata().is_err() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    let reason = message.lines().next().unwrap_or(t("the system refused it"));
    Err(io::Error::other(reason.to_owned()))
}

/// Follows the [trash specification](https://specifications.freedesktop.org/trash-spec/latest/)
/// of Linux desktops.
#[cfg(target_os = "linux")]
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(".local/share")))
        .ok_or_else(|| io::Error::other(t("there is no home folder")))?;
    move_to(path, &data.join("Trash"))
}

#[cfg(target_os = "linux")]
fn move_to(path: &Path, trash: &Path) -> io::Result<()> {
    use std::fs;
    use std::io::Write;

    let path = std::path::absolute(path)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other(t("this is not a file")))?
        .to_string_lossy()
        .into_owned();
    let (files, facts) = (trash.join("files"), trash.join("info"));
    fs::create_dir_all(&files)?;
    fs::create_dir_all(&facts)?;
    for number in 1.. {
        let free = if number == 1 {
            name.clone()
        } else {
            format!("{name}.{number}")
        };
        let (target, note) = (files.join(&free), facts.join(format!("{free}.trashinfo")));
        if target.symlink_metadata().is_ok() {
            continue;
        }
        let mut file = match fs::File::create_new(&note) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            file => file?,
        };
        write!(
            file,
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            encode_path(&path),
            local_time()
        )?;
        let moved = fs::rename(&path, &target).or_else(|error| {
            if error.kind() != io::ErrorKind::CrossesDevices {
                return Err(error);
            }
            // The home folder is on another disk.
            crate::files::copy(&path, &target)?;
            if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            }
        });
        if moved.is_err() {
            let _ = fs::remove_file(&note);
        }
        return moved;
    }
    unreachable!("numbers don't end")
}

#[cfg(target_os = "linux")]
fn encode_path(path: &Path) -> String {
    let mut encoded = String::new();
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// The standard library doesn't know the time zone, and `date` is part of every
/// Linux. The date is only shown to people.
#[cfg(target_os = "linux")]
fn local_time() -> String {
    std::process::Command::new("date")
        .arg("+%Y-%m-%dT%H:%M:%S")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "1970-01-01T00:00:00".to_owned())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn keeps_what_it_moves() {
        let folder = tempfile::tempdir().unwrap();
        let trash = folder.path().join("Trash");
        for text in ["one", "two"] {
            let file = folder.path().join("é a.c");
            fs::write(&file, text).unwrap();
            move_to(&file, &trash).unwrap();
            assert!(!file.exists());
        }
        assert_eq!(
            fs::read_to_string(trash.join("files/é a.c")).unwrap(),
            "one"
        );
        assert_eq!(
            fs::read_to_string(trash.join("files/é a.c.2")).unwrap(),
            "two"
        );
        let note = fs::read_to_string(trash.join("info/é a.c.trashinfo")).unwrap();
        assert!(note.contains("/%C3%A9%20a.c\nDeletionDate=20"), "{note}");
    }

    #[test]
    fn a_failure_leaves_no_note() {
        let folder = tempfile::tempdir().unwrap();
        let trash = folder.path().join("Trash");
        assert!(move_to(&folder.path().join("missing"), &trash).is_err());
        assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 0);
    }
}

#[cfg(all(test, not(target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn moves_a_file_away() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("it's a test.c");
        std::fs::write(&file, "").unwrap();
        move_to_trash(&file).unwrap();
        assert!(!file.exists());
        assert!(move_to_trash(&file).is_err());
    }
}
