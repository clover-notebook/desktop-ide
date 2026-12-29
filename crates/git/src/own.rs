//! Git for computers that have none. It is the one that GitHub Desktop brings: made by
//! its team to run from any folder, for all systems, at fixed addresses. It is a program of
//! its own under the GPL, so the installers don't have it. People get it from its makers
//! with one button.

use std::env::{self, consts};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_web::Failure;
use clover_words::t;
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};

/// To update it, take all of these from `script/embedded-git.json` in the npm package
/// `dugite`, then run the test that downloads it.
const VERSION: &str = "2.56.1";
const SITE: &str = "https://github.com/desktop/dugite-native/releases/download/v2.56.1-1/dugite-native-v2.56.1-43cd244";

/// The system, the processor, how its archive is called, and the SHA-256 of that.
const PACKAGES: &[(&str, &str, &str, &str)] = &[
    (
        "windows",
        "x86_64",
        "windows-x64",
        "1f5d4b9bea63233fdf76edd66b5b9555da12e5ca6769fc5bed2937a7d9bd4725",
    ),
    (
        "windows",
        "aarch64",
        "windows-arm64",
        "81ca7b488dd09fa1a6d034130ed567f9ab59f3bfbf3006a0f383f43d37641a09",
    ),
    (
        "macos",
        "x86_64",
        "macOS-x64",
        "4522e2bdcc52c8f205f5fe561d337a24fa0a16d190ac47eb85fcc09a5fdb9da4",
    ),
    (
        "macos",
        "aarch64",
        "macOS-arm64",
        "50d3cc0c2370304a137f52083912607b458fd05b2e1fed323379a8d264b5582a",
    ),
    (
        "linux",
        "x86_64",
        "ubuntu-x64",
        "ec5d29407d0cf0a0cbd00bbd89b79a91a8213c03581893fcc5e3709387c9ca19",
    ),
    (
        "linux",
        "aarch64",
        "ubuntu-arm64",
        "6b6ee4dd181bc513d4a5b63be9ddfd11c629c870a6bcd4fa5485ab9348f6e8be",
    ),
];

/// A file with this name says that a folder was made here, and what it is.
const NOTE: &str = "from-clover-notebook.txt";

#[derive(Debug)]
pub enum Problem {
    Stopped,
    Offline(String),
    /// It isn't what was tried for the app.
    Changed,
    /// There is none for this kind of computer.
    NoPackage,
    Disk(io::Error),
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Stopped => formatter.write_str(t("It was stopped.")),
            Self::Offline(why) => {
                let why = why.trim_start_matches("io: ");
                formatter.write_str(&t!("It can't be downloaded: {why}. Check the connection and try again.", why))
            }
            Self::Changed => formatter.write_str(
                t("The file that came isn't the one that was checked for Clover Notebook, so it wasn't kept."),
            ),
            Self::NoPackage => formatter.write_str(
                t("There is no download for this kind of computer. Install the package “git” with your system."),
            ),
            Self::Disk(error) => formatter.write_str(&t!("The files can't be written: {error}", error)),
        }
    }
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Stopped => Self::Stopped,
            Failure::Gone => Self::Offline(t("the server doesn't have it anymore").into()),
            Failure::Offline(why) => Self::Offline(why),
        }
    }
}

fn folder() -> String {
    format!("git-{VERSION}")
}

/// The program on the shelf, if it was downloaded.
pub(crate) fn on_shelf(shelf: &Path) -> Option<PathBuf> {
    let program = program_in(&shelf.join(folder()));
    program.is_file().then_some(program)
}

fn program_in(root: &Path) -> PathBuf {
    match cfg!(windows) {
        true => root.join("cmd").join("git.exe"),
        false => root.join("bin").join("git"),
    }
}

/// The folders on the shelf that were made here, also of older versions.
pub fn kept(shelf: &Path) -> Vec<PathBuf> {
    let Ok(all) = fs::read_dir(shelf) else {
        return Vec::new();
    };
    let ours = all.flatten().filter(|it| it.path().join(NOTE).is_file());
    ours.map(|it| PathBuf::from(it.file_name())).collect()
}

/// Downloads it into a folder of its own on the shelf.
pub fn get(shelf: &Path, stop: &AtomicBool, on_percent: impl Fn(u8)) -> Result<(), Problem> {
    let fits =
        |package: &&(&str, &str, &str, &str)| package.0 == consts::OS && package.1 == consts::ARCH;
    let package = PACKAGES.iter().find(fits).ok_or(Problem::NoPackage)?;
    let address = format!("{SITE}-{}.tar.gz", package.2);
    let on_bytes = |read: u64, all: Option<u64>| {
        let all = all.unwrap_or(0).max(1);
        // Unpacking comes after the last byte.
        on_percent((read * 95 / all).min(95) as u8);
    };
    let take = |body: &mut dyn Read| {
        let mut bytes = Vec::new();
        body.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let agent = clover_web::agent(true, None);
    let archive = clover_web::download(&agent, &address, stop, on_bytes, take)?;
    unpack(&archive, package.3, shelf)
}

fn unpack(archive: &[u8], fingerprint: &str, shelf: &Path) -> Result<(), Problem> {
    let digest = Sha256::digest(archive);
    let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    if digest != fingerprint {
        return Err(Problem::Changed);
    }
    // The folder gets its name only once it is complete, so nobody finds half of it.
    fs::create_dir_all(shelf)?;
    let folder_for_now = tempfile::tempdir_in(shelf)?;
    let inside = folder_for_now.path().join("files");
    fs::create_dir_all(&inside)?;
    // This keeps links and what can be run, and never leaves the folder.
    tar::Archive::new(GzDecoder::new(archive)).unpack(&inside)?;
    fs::write(
        inside.join(NOTE),
        "Clover Notebook downloaded this Git from https://github.com/desktop/dugite-native\n\
         Its license is the GNU General Public License, version 2: https://git-scm.com\n",
    )?;
    let place = shelf.join(folder());
    match fs::rename(&inside, &place) {
        // Another window of the app was faster.
        Err(_) if place.is_dir() => Ok(()),
        result => Ok(result?),
    }
}

/// A Git that wasn't installed has to be told where its own parts are. This does what its
/// makers do in `lib/git-environment.ts` of dugite.
pub(crate) fn tell_places(command: &mut Command, program: &Path) {
    let Some(root) = program.parent().and_then(Path::parent) else {
        return;
    };
    if !root.join(NOTE).is_file() {
        return;
    }
    if cfg!(windows) {
        let system = match consts::ARCH {
            "aarch64" => "clangarm64",
            _ => "ucrt64",
        };
        let system = root.join(system);
        let path = env::var_os("PATH").unwrap_or_default();
        let folders = [system.join("bin"), system.join("usr").join("bin")];
        let folders = folders.into_iter().chain(env::split_paths(&path));
        if let Ok(path) = env::join_paths(folders) {
            command.env("PATH", path);
        }
        command.env("GIT_EXEC_PATH", system.join("libexec").join("git-core"));
        return;
    }
    command
        .env("GIT_EXEC_PATH", root.join("libexec/git-core"))
        .env("GIT_TEMPLATE_DIR", root.join("share/git-core/templates"));
    if env::var_os("GIT_CONFIG_SYSTEM").is_none() {
        command.env("GIT_CONFIG_SYSTEM", root.join("etc/gitconfig"));
    }
    if cfg!(target_os = "linux") {
        command.env("PREFIX", root);
        if env::var_os("GIT_SSL_CAINFO").is_none() {
            command.env("GIT_SSL_CAINFO", root.join("ssl/cacert.pem"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{self, Repository};
    use flate2::Compression;
    use flate2::write::GzEncoder;

    fn archive() -> Vec<u8> {
        let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let program = program_in(Path::new("."));
        let mut header = tar::Header::new_gnu();
        header.set_size(7);
        header.set_mode(0o755);
        archive
            .append_data(&mut header, program, "program".as_bytes())
            .unwrap();
        archive.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn keeps_only_what_was_checked() {
        let shelf = tempfile::tempdir().unwrap();
        let problem = unpack(&archive(), "not this one", shelf.path()).unwrap_err();
        assert!(matches!(problem, Problem::Changed));
        assert_eq!(fs::read_dir(shelf.path()).unwrap().count(), 0);
    }

    #[test]
    fn finds_what_it_unpacked() {
        let shelf = tempfile::tempdir().unwrap();
        assert_eq!(on_shelf(shelf.path()), None);
        let archive = archive();
        let digest = Sha256::digest(&archive);
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        unpack(&archive, &digest, shelf.path()).unwrap();
        // Someone else's folder with such a name isn't ours.
        fs::create_dir(shelf.path().join("git-1")).unwrap();
        assert_eq!(kept(shelf.path()), [PathBuf::from(folder())]);
        let program = on_shelf(shelf.path()).unwrap();
        assert_eq!(fs::read_to_string(&program).unwrap(), "program");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&program).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }
        let mut command = Command::new(&program);
        tell_places(&mut command, &program);
        let parts = command
            .get_envs()
            .find(|(name, _)| *name == "GIT_EXEC_PATH");
        assert!(Path::new(parts.unwrap().1.unwrap()).starts_with(shelf.path()));
        // The Git of the computer knows its places.
        let mut command = Command::new("git");
        tell_places(&mut command, Path::new("/usr/bin/git"));
        assert_eq!(command.get_envs().count(), 0);
    }

    #[test]
    fn every_system_gets_it() {
        for os in ["windows", "macos", "linux"] {
            for arch in ["x86_64", "aarch64"] {
                let fits = PACKAGES.iter().filter(|it| it.0 == os && it.1 == arch);
                assert_eq!(fits.count(), 1, "{os} {arch}");
            }
        }
    }

    #[test]
    #[ignore = "downloads Git, and a small repository from GitHub"]
    fn it_works_here() {
        let place = tempfile::tempdir().unwrap();
        // A folder with accents and spaces, like those that people have.
        let shelf = place.path().join("les été");
        get(&shelf, &AtomicBool::new(false), |_| {}).unwrap();
        let git = on_shelf(&shelf).expect("it is on the shelf");
        let project = place.path().join("projet é");
        fs::create_dir(&project).unwrap();
        let repository = Repository::create(&git, &project).unwrap();
        fs::write(project.join("a.c"), "int a;\n").unwrap();
        assert_eq!(repository.status().unwrap().changes.len(), 1);
        let copy = place.path().join("copie");
        Repository::download(
            &git,
            "https://github.com/octocat/Hello-World.git",
            &copy,
            None,
            &AtomicBool::new(false),
            &Default::default(),
        )
        .unwrap();
        assert!(copy.join("README").is_file());
        assert!(program::find(&shelf).is_some());
    }
}
