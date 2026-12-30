//! CMake and Ninja for computers that don't have them. They come from PyPI, where the
//! makers of both let Python programmers get them, for all systems and with addresses
//! that never change. Python itself isn't needed. On Windows these are the signed
//! programs of CMake's own page.

use std::env::consts::{ARCH, EXE_SUFFIX, OS};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_web::Failure;
use clover_words::t;
use clover_workspace::zip::unzip;
use sha2::{Digest, Sha256};

use crate::tools::{Tools, number};

const SITE: &str = "https://files.pythonhosted.org/packages";

/// One of them for one system.
#[derive(Debug, PartialEq, Eq)]
pub struct Package {
    /// As people know it.
    pub name: &'static str,
    pub version: &'static str,
    /// Of the archive, in bytes.
    pub size: u64,
    os: &'static str,
    /// Nothing if it runs on every one.
    arch: Option<&'static str>,
    address: &'static str,
    fingerprint: &'static str,
}

/// To update one, take the addresses, sizes and SHA-256 from
/// `https://pypi.org/pypi/cmake/json` and `https://pypi.org/pypi/ninja/json`, then run
/// the test that downloads them.
const PACKAGES: &[Package] = &[
    cmake(
        "windows",
        Some("x86_64"),
        43_911_938,
        "fc/a1/d8c4cfbf1a484915cdc4019597754e69d2a7a7d0d2397a9f1543f279decc/cmake-4.5.1-py3-none-win_amd64.whl",
        "0ed06e4d5cee956328663a33ad6b76f0ec36a8df611dba8b212c282776263fdb",
    ),
    cmake(
        "windows",
        Some("aarch64"),
        41_614_383,
        "10/47/c088aa47a4c1e2521328b1db1a2c66746f7fbe923335459b4feab6e50e8c/cmake-4.5.1-py3-none-win_arm64.whl",
        "55ab6f654bf2c1f2606ff63c4d8bb2a9dfd1e8a02e584beef3dfb5378b5e1d48",
    ),
    cmake(
        "macos",
        None,
        56_761_098,
        "f2/d5/aff5921cd3d6aaedac40498690de967c324445c031084f4f0f3bd7acfc77/cmake-4.5.1-py3-none-macosx_10_10_universal2.whl",
        "0186dbbe478778bf84be5285ae3ed7efdf16cd7956aa10b150b52d3d3846c853",
    ),
    cmake(
        "linux",
        Some("x86_64"),
        31_224_463,
        "5c/ca/22ec0453672516eea31f2fc245505b7aef435e5b4b9d76a08b846fafc0c9/cmake-4.5.1-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
        "05f9049726eea26e73392069898c454035e0e27b81a0b17bbaab92250e38fe08",
    ),
    cmake(
        "linux",
        Some("aarch64"),
        31_248_584,
        "63/6d/7c9298fa4b74dc9a05103deec32507a14c3435842a3f025b3178440069b3/cmake-4.5.1-py3-none-manylinux2014_aarch64.manylinux_2_17_aarch64.whl",
        "6254189b778313382cc47450733602c4d9865e618a643a675277ac94f62fc300",
    ),
    ninja(
        "windows",
        Some("x86_64"),
        311_798,
        "3f/dd/3766b5f4d32e8a9b97d195496b0b01fbbe2e1a41669dab0cd6492a6ce199/ninja-1.13.2-py3-none-win_amd64.whl",
        "1293f4078278b70d0ee4b6cc8f3a9e030656c9b2f59909970343c4fe76070118",
    ),
    ninja(
        "windows",
        Some("aarch64"),
        290_620,
        "b7/8d/59a31fa508070d042571d9d226b541a21000756817313f397da22287ad34/ninja-1.13.2-py3-none-win_arm64.whl",
        "1db9852e528efa7702f5123969f86678663e46d57ff28ab13f5fd84d64a85fb1",
    ),
    ninja(
        "macos",
        None,
        306_611,
        "b5/b8/90a9518f2264637084d6199bc20c2f3fb97fefc4c474d277720150c3bd6d/ninja-1.13.2-py3-none-macosx_10_9_universal2.whl",
        "fd82e26c0706ad4ab88e5fdd26f3fab0a987a90f810160f6c322e752c6af298b",
    ),
    ninja(
        "linux",
        Some("x86_64"),
        183_365,
        "6e/53/ebfed7b689c338dd8ebeec9c0730c8d56821292f14e2536e5f3ef1a05744/ninja-1.13.2-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl",
        "65a24341b5ac09fcadcc37082660be40a94174e51a937fabf6e2cae26225fa2c",
    ),
    ninja(
        "linux",
        Some("aarch64"),
        177_180,
        "35/54/7368ce188625e39acc03ee362bb86cc9bfa6ad15e25c50889ae36e2889b3/ninja-1.13.2-py3-none-manylinux2014_aarch64.manylinux_2_17_aarch64.whl",
        "d775a5e43e9088f507a6250d57fcf5678eb31268c545feb5064ffeee33735622",
    ),
];

const fn cmake(
    os: &'static str,
    arch: Option<&'static str>,
    size: u64,
    address: &'static str,
    fingerprint: &'static str,
) -> Package {
    let (name, version) = ("CMake", "4.5.1");
    Package {
        name,
        version,
        size,
        os,
        arch,
        address,
        fingerprint,
    }
}

const fn ninja(
    os: &'static str,
    arch: Option<&'static str>,
    size: u64,
    address: &'static str,
    fingerprint: &'static str,
) -> Package {
    let (name, version) = ("Ninja", "1.13.2");
    Package {
        name,
        version,
        size,
        os,
        arch,
        address,
        fingerprint,
    }
}

#[derive(Debug)]
pub enum Problem {
    Stopped,
    Offline(String),
    /// It isn't what was tried for the app.
    Changed,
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

/// What this computer lacks to build a project, which can need a newer CMake. Nothing if
/// there is no package for it.
pub fn missing(tools: Option<&Tools>, needed: Option<(u32, u32)>) -> Vec<&'static Package> {
    let fits =
        |package: &&Package| package.os == OS && package.arch.is_none_or(|arch| arch == ARCH);
    let is_missing = |package: &&Package| match package.name {
        "CMake" => tools.is_none_or(|tools| {
            // Where ours isn't enough either, CMake says so itself.
            !tools.is_enough_for(needed) && number(package.version) >= needed
        }),
        _ => tools.is_none_or(|tools| !tools.can_build()),
    };
    PACKAGES.iter().filter(fits).filter(is_missing).collect()
}

/// Where the programs of all packages would be, for `tools::find`.
pub fn folders(shelf: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<_> = PACKAGES
        .iter()
        .filter(|package| package.os == OS)
        .map(|package| package.place(shelf).join("bin"))
        .collect();
    folders.dedup();
    folders
}

/// The folders of all packages that are on the shelf, also of older versions. Nothing else
/// there is ours.
pub fn kept(shelf: &Path) -> Vec<PathBuf> {
    let Ok(all) = fs::read_dir(shelf) else {
        return Vec::new();
    };
    let is_ours = |name: &str| {
        let kind = name.split_once('-').map(|(kind, _)| kind);
        PACKAGES
            .iter()
            .any(|package| kind == Some(package.name.to_lowercase().as_str()))
    };
    let names = all.flatten().filter(|entry| entry.path().is_dir());
    let names = names.map(|entry| entry.file_name());
    names
        .filter(|name| name.to_str().is_some_and(is_ours))
        .map(PathBuf::from)
        .collect()
}

/// Downloads these and puts each in a folder of its own on the shelf.
pub fn get(
    packages: &[&Package],
    shelf: &Path,
    stop: &AtomicBool,
    on_percent: impl Fn(u8),
) -> Result<(), Problem> {
    let agent = clover_web::agent(true, None);
    let all: u64 = packages.iter().map(|package| package.size).sum();
    let mut before = 0;
    for package in packages {
        let on_bytes =
            |read: u64, _| on_percent(((before + read) * 100 / all.max(1)).min(100) as u8);
        let take = |body: &mut dyn Read| {
            let mut bytes = Vec::with_capacity(package.size as usize);
            body.read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        let address = format!("{SITE}/{}", package.address);
        let archive = clover_web::download(&agent, &address, stop, on_bytes, take)?;
        package.unpack(&archive, shelf)?;
        before += package.size;
    }
    Ok(())
}

impl Package {
    fn place(&self, shelf: &Path) -> PathBuf {
        shelf.join(format!("{}-{}", self.name.to_lowercase(), self.version))
    }

    fn unpack(&self, archive: &[u8], shelf: &Path) -> Result<(), Problem> {
        let digest = Sha256::digest(archive);
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        if digest != self.fingerprint {
            return Err(Problem::Changed);
        }
        let files = unzip(archive, place_of)?;
        // The folder gets its name only once it is complete, so nobody finds half of it.
        fs::create_dir_all(shelf)?;
        let folder = tempfile::tempdir_in(shelf)?;
        let inside = folder.path().join("files");
        for (name, bytes) in files {
            let path = inside.join(&name);
            fs::create_dir_all(path.parent().unwrap_or(&inside))?;
            fs::write(&path, bytes)?;
            if name.starts_with("bin/") {
                make_runnable(&path)?;
            }
        }
        let place = self.place(shelf);
        match fs::rename(&inside, &place) {
            // Another window of the app was faster.
            Err(_) if place.is_dir() => Ok(()),
            result => Ok(result?),
        }
    }
}

/// Where a file of an archive goes, or nothing for those that nobody needs here, such as
/// CMake's own window. They would take another 100 MB.
fn place_of(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split('/').collect();
    let programs = ["cmake", "ctest", "ninja"].map(|program| format!("{program}{EXE_SUFFIX}"));
    match parts[..] {
        ["cmake", "data", "bin", program] | [_, "scripts", program] => programs
            .iter()
            .any(|known| known == program)
            .then(|| format!("bin/{program}")),
        ["cmake", "data", "share", modules, ..] if modules.starts_with("cmake-") => {
            // A path that leads elsewhere has no place here.
            let is_inside = parts.iter().all(|part| !matches!(*part, "" | "." | ".."));
            is_inside.then(|| parts[2..].join("/"))
        }
        [.., "cmake-licenses", "LICENSE.rst"] => Some("LICENSE.rst".into()),
        [_, "licenses", "LICENSE_Apache_20"] => Some("LICENSE".into()),
        _ => None,
    }
}

#[cfg(unix)]
fn make_runnable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_runnable(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help::{Help, Kind};
    use crate::tools;
    use clover_workspace::zip::zip;

    #[test]
    fn offers_a_newer_cmake_only_where_that_helps() {
        let tools = Tools {
            cmake: "cmake".into(),
            version: "3.28.3".into(),
            number: (3, 28),
            ninja: Some("ninja".into()),
            has_make: false,
        };
        let names = |needed| -> Vec<_> {
            let all = missing(Some(&tools), needed);
            all.iter().map(|package| package.name).collect()
        };
        assert_eq!(names(Some((4, 0))), ["CMake"]);
        assert!(names(None).is_empty() && names(Some((3, 28))).is_empty());
        assert!(names(Some((99, 0))).is_empty());
    }

    #[test]
    fn takes_only_what_builds_need() {
        let program = format!("cmake{EXE_SUFFIX}");
        assert_eq!(
            place_of(&format!("cmake/data/bin/{program}")).unwrap(),
            format!("bin/{program}")
        );
        assert_eq!(place_of("cmake/data/bin/cmake-gui.exe"), None);
        assert_eq!(
            place_of("cmake/data/share/cmake-4.5/Modules/FindZLIB.cmake").unwrap(),
            "share/cmake-4.5/Modules/FindZLIB.cmake"
        );
        assert_eq!(place_of("cmake/data/share/cmake-4.5/../../x"), None);
        assert_eq!(place_of("cmake/data/share/vim/vimfiles/x.vim"), None);
        assert!(place_of(&format!("ninja-1.data/scripts/ninja{EXE_SUFFIX}")).is_some());
        assert_eq!(place_of("ninja/__init__.py"), None);
    }

    #[test]
    fn keeps_only_what_was_checked() {
        let shelf = tempfile::tempdir().unwrap();
        let name = format!("ninja-1.data/scripts/ninja{EXE_SUFFIX}");
        let archive = zip(&[(&name, "program")]);
        let package = ninja(OS, None, 1, "", "not this one");
        let problem = package.unpack(&archive, shelf.path()).unwrap_err();
        assert!(matches!(problem, Problem::Changed));
        assert_eq!(fs::read_dir(shelf.path()).unwrap().count(), 0);
    }

    #[test]
    fn knows_which_folders_are_ours() {
        let shelf = tempfile::tempdir().unwrap();
        assert!(kept(&shelf.path().join("nothing")).is_empty());
        for name in ["cmake-4.0.0", "ninja-1.12", "photos", "cmakes-1", ".tmp123"] {
            fs::create_dir(shelf.path().join(name)).unwrap();
        }
        fs::write(shelf.path().join("cmake-notes"), "").unwrap();
        let mut all = kept(shelf.path());
        all.sort();
        assert_eq!(all, ["cmake-4.0.0", "ninja-1.12"].map(PathBuf::from));
    }

    #[test]
    fn every_system_gets_both() {
        for (os, arch) in [
            ("windows", "x86_64"),
            ("windows", "aarch64"),
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "x86_64"),
            ("linux", "aarch64"),
        ] {
            let fits = |package: &&Package| {
                package.os == os && package.arch.is_none_or(|known| known == arch)
            };
            let names: Vec<_> = PACKAGES.iter().filter(fits).map(|it| it.name).collect();
            assert_eq!(names, ["CMake", "Ninja"], "{os} {arch}");
        }
    }

    #[test]
    #[ignore = "downloads 60 MB"]
    fn they_work_here() {
        let shelf = tempfile::tempdir().unwrap();
        let packages = missing(None, None);
        get(&packages, shelf.path(), &AtomicBool::new(false), |_| {}).unwrap();
        let found = tools::find_in(&folders(shelf.path()), None).expect("CMake starts");
        assert_eq!(found.version, packages[0].version);
        assert!(found.can_build());
        assert!(missing(Some(&found), None).is_empty());
        let help = Help::read(&found);
        let explained = help.explain(Kind::Command, "add_executable", None).unwrap();
        assert!(explained.contains("<name>") && explained.contains("executable to the project"));
        assert!(
            help.names(Kind::Variable)
                .contains(&"CMAKE_CXX_FLAGS".to_owned())
        );
        assert!(!explained.contains(":ref:"), "{explained}");
    }
}
