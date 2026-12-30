//! Thousands of libraries that others describe: vcpkg, which is open source and made by
//! Microsoft and many others. Its list and its program come once someone asks for them, at
//! a fixed version. Everything is built with the compiler of the person, and only for it.

mod failure;
pub mod installed;
mod port;
mod supports;

use std::collections::BTreeSet;
use std::env::{self, consts};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::Duration;

use clover_cmake::run::run;
use clover_libraries::{Files, Problem, Watch, fingerprint, unpack};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::options::Ready;
use clover_toolchain::process;
use clover_words::t;
use sha2::{Digest, Sha256};

pub use failure::Failure;
use installed::{Installed, System};
pub use port::{Port, search};

/// What `microsoft/vcpkg` was like when it was tried for Clover Notebook. For another one,
/// the example `note` prints the fingerprint.
const COMMIT: &str = "9533fbaf585901c1614020b8e7e283b510f6ce3d";
const FINGERPRINT: &str = "58b70896b0ab8115959fa38fd54f65722636df56ae8c1856dd4e643ddaee5f8f";
/// How large its archive is, about.
pub const LIST_SIZE: u64 = 5_735_849;
/// More than all of its files have.
const MOST_BYTES: u64 = 200 << 20;

/// The version that `scripts/vcpkg-tool-metadata.txt` there names.
const TOOL: &str = "2026-11-30";
const TOOLS: &[(&str, &str, &str, &str)] = &[
    (
        "windows",
        "x86_64",
        "vcpkg.exe",
        "7c4019759e715731e068fe689b91e3c95c0dd2d3e64da80300c0e90cc3ca565b",
    ),
    (
        "windows",
        "aarch64",
        "vcpkg-arm64.exe",
        "24812d9349972037c5cb5c21d535a7a86904845463eb16041bfbe6165dbc3ecf",
    ),
    (
        "macos",
        "",
        "vcpkg-macos",
        "12937c49856d2be825c337cecb39f853d544a9263a3b8b511fe7e38911dacaeb",
    ),
    (
        "linux",
        "x86_64",
        "vcpkg-glibc",
        "3a5511d35669995261b4e9befe2a947d0f30633b5cd7f316cdbe27d21aff7d81",
    ),
    (
        "linux",
        "aarch64",
        "vcpkg-glibc-arm64",
        "c94e9b3b1b7cc539da60a762c4e0a015d7154e6e4bf8ffe667d4bdea58e20911",
    ),
];

/// The folder with all of this, among those of the other libraries.
pub const FOLDER: &str = "vcpkg";

/// How the folders for what is being built start.
const BUILDING: &str = "building-";

/// Before the name of a library, so that `Watch` doesn't mix it up with one of the catalog.
pub fn id(name: &str) -> String {
    format!("{FOLDER}:{name}")
}

#[derive(Clone, Debug)]
pub struct Vcpkg {
    root: PathBuf,
}

impl Vcpkg {
    /// In the folder that has all libraries.
    pub fn new(libraries: &Path) -> Self {
        Self {
            root: libraries.join(FOLDER),
        }
    }

    /// The files of vcpkg itself, another folder for another version.
    fn registry(&self) -> PathBuf {
        self.root.join(&COMMIT[..12])
    }

    fn list(&self) -> PathBuf {
        self.registry().join("clover-list.json")
    }

    pub fn is_here(&self) -> bool {
        self.list().is_file()
    }

    /// Whether this computer can have it at all.
    pub fn is_possible() -> bool {
        tool().is_some()
    }

    /// Whether it can build for this compiler. Its libraries for Visual Studio would come
    /// from the compiler `cl`, and what we describe to it is our own Clang. In WSL it would
    /// need the vcpkg for Linux.
    pub fn builds_with(compiler: &Compiler) -> bool {
        !compiler.boxed && compiler.visual_studio.is_none() && compiler.wsl.is_none()
    }

    /// Everything on its list.
    pub fn ports(&self) -> io::Result<Vec<Port>> {
        Ok(serde_json::from_str(&fs::read_to_string(self.list())?)?)
    }

    /// Downloads the list, the descriptions of how to build each and the program.
    pub fn get(&self, watch: &Watch) -> Result<(), Problem> {
        if self.is_here() {
            return Ok(());
        }
        let (_, _, file, expected) = tool().ok_or(Problem::Gone)?;
        watch.step(FOLDER, FOLDER, false);
        let program = download_tool(file, watch)?;
        if hex(&Sha256::digest(&program)) != *expected {
            return Err(Problem::Changed);
        }
        let files = download_list(watch)?;
        if fingerprint(&files) != FINGERPRINT {
            return Err(Problem::Changed);
        }
        let ports = port::read(&files);
        // The folder gets its name only once it is complete, so nobody finds half of it.
        fs::create_dir_all(&self.root)?;
        let folder = tempfile::tempdir_in(&self.root)?;
        let inside = folder.path().join("files");
        let mut known = BTreeSet::new();
        for (index, (name, bytes)) in files.iter().enumerate() {
            if watch.is_stopped() {
                return Err(Problem::Stopped);
            }
            // The download was about as long as this is on a slow disk.
            watch.got((files.len() + index) as u64, files.len() as u64 * 2);
            let path = inside.join(name);
            let parent = path.parent().unwrap_or(&inside);
            if known.insert(parent.to_owned()) {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, bytes)?;
            // Some are started while a library is built.
            if bytes.starts_with(b"#!") {
                make_runnable(&path)?;
            }
        }
        let path = inside.join(program_name());
        fs::write(&path, program)?;
        make_runnable(&path)?;
        let list = serde_json::to_string(&ports).map_err(io::Error::from)?;
        fs::write(inside.join("clover-list.json"), list)?;
        match fs::rename(&inside, self.registry()) {
            // Another window of the app was faster.
            Err(_) if self.is_here() => {}
            result => result?,
        }
        Ok(())
    }

    /// The same for the same compiler, and another one for each other.
    fn triplet(compiler: &Compiler) -> String {
        let mut mark = Sha256::new();
        for part in [
            &compiler.target,
            &compiler.version,
            &*compiler.c.to_string_lossy(),
        ] {
            mark.update(part.as_bytes());
            mark.update([0]);
        }
        format!("clover-{}", &hex(&mark.finalize())[..8])
    }

    fn built(&self, compiler: &Compiler) -> PathBuf {
        self.root.join("built").join(Self::triplet(compiler))
    }

    pub fn installed(&self, compiler: &Compiler) -> Installed {
        Installed::read(&self.built(compiler), &Self::triplet(compiler))
    }

    /// Where `find_package` of CMake finds them, if there are any.
    pub fn for_cmake(&self, compiler: &Compiler) -> Option<PathBuf> {
        if !Self::builds_with(compiler) {
            return None;
        }
        let folder = self.built(compiler).join(Self::triplet(compiler));
        folder.is_dir().then_some(folder)
    }

    /// For the editor, which only reads headers.
    pub fn for_editor(&self, compiler: &Compiler) -> Option<Ready> {
        let folder = self.for_cmake(compiler)?.join("include");
        folder.is_dir().then(|| Ready {
            include: vec![folder],
            ..Ready::default()
        })
    }

    /// The names that the person chose. The others only came with these.
    pub fn chosen(&self, compiler: &Compiler) -> BTreeSet<String> {
        let text = fs::read_to_string(self.built(compiler).join("chosen.json"));
        serde_json::from_str(&text.unwrap_or_default()).unwrap_or_default()
    }

    fn choose(&self, chosen: &BTreeSet<String>, compiler: &Compiler) -> io::Result<()> {
        let folder = self.built(compiler);
        fs::create_dir_all(&folder)?;
        let file = tempfile::NamedTempFile::new_in(&folder)?;
        fs::write(file.path(), serde_json::to_string(chosen)?)?;
        file.persist(folder.join("chosen.json"))?;
        Ok(())
    }

    /// Whether a port can work with this compiler, by what its makers say.
    pub fn fits(port: &Port, compiler: &Compiler) -> bool {
        let facts = supports::facts(&compiler.target, compiler.for_windows);
        let expression = port.supports.as_deref();
        Self::builds_with(compiler) && expression.is_none_or(|it| supports::is_true(it, &facts))
    }

    /// Downloads and builds a library and all that it needs. `tools` are the folders with
    /// CMake, Ninja and Git.
    pub fn install(
        &self,
        port: &Port,
        compiler: &Compiler,
        tools: &[PathBuf],
        watch: &Watch,
    ) -> Result<(), Failure> {
        if !Self::builds_with(compiler) {
            return Err(Problem::NoLibrary(
                t("Libraries from vcpkg can't be built for this compiler. Choose another one in Settings.")
                    .to_owned(),
            )
            .into());
        }
        self.get(watch)?;
        let _turn = turn(watch)?;
        watch.step(&id(&port.name), &port.name, true);
        self.describe(compiler)?;
        self.forget_old_work();
        // Building leaves up to some gigabytes behind when it fails. This goes by itself.
        let work = tempfile::Builder::new()
            .prefix(BUILDING)
            .tempdir_in(self.work())?;
        let mut command = self.command(compiler, tools, work.path());
        command.arg("install").arg(&port.name);
        command.args([
            "--clean-buildtrees-after-build",
            "--clean-packages-after-build",
            "--clean-downloads-after-build",
            "--binarysource=clear",
        ]);
        let on_line = |line: &str| {
            if let Some((number, all, name)) = step(line) {
                watch.step(&id(name), name, true);
                watch.got(number - 1, all);
            }
        };
        let finished = run(command, watch.stopping(), on_line)?;
        let result = match finished {
            None => Err(Problem::Stopped.into()),
            Some(finished) if finished.is_good => Ok(()),
            Some(finished) => Err(Failure::read(&finished.output, &port.name)),
        };
        result?;
        let mut chosen = self.chosen(compiler);
        chosen.insert(port.name.clone());
        self.choose(&chosen, compiler)?;
        Ok(())
    }

    /// Removes a library, and those that only came with it.
    pub fn remove(&self, name: &str, compiler: &Compiler) -> Result<(), Failure> {
        let _turn = turn(&Watch::default())?;
        let mut chosen = self.chosen(compiler);
        chosen.remove(name);
        let installed = self.installed(compiler);
        let needed = installed.with_needs(chosen.iter().map(String::as_str));
        let mut gone: Vec<&str> = installed.packages.keys().map(String::as_str).collect();
        gone.retain(|name| !needed.contains(name));
        if !gone.is_empty() && self.is_here() {
            self.describe(compiler)?;
            let mut command = self.command(compiler, &[], &self.work());
            command.arg("remove").args(&gone).arg("--recurse");
            if let Some(finished) = run(command, &false.into(), |_| {})?
                && !finished.is_good
            {
                return Err(Failure::read(&finished.output, name));
            }
        }
        // Another library can still need it. Then it only isn't shown anymore.
        self.choose(&chosen, compiler)?;
        Ok(())
    }

    fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    /// What stayed when the app was ended in the middle. A build of another window is newer.
    fn forget_old_work(&self) {
        let Ok(all) = fs::read_dir(self.work()) else {
            return;
        };
        for entry in all.flatten() {
            let is_ours = entry.file_name().to_string_lossy().starts_with(BUILDING);
            let changed = entry.metadata().and_then(|facts| facts.modified());
            let age = changed.ok().and_then(|time| time.elapsed().ok());
            if is_ours && age.is_some_and(|age| age > Duration::from_hours(48)) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    fn command(&self, compiler: &Compiler, tools: &[PathBuf], work: &Path) -> Command {
        let registry = self.registry();
        let mut command = process::command(&registry.join(program_name()));
        // What someone has set for a vcpkg of their own isn't meant for this one.
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("VCPKG_") {
                command.env_remove(name);
            }
        }
        for name in ["CFLAGS", "CXXFLAGS", "LDFLAGS", "CC", "CXX"] {
            command.env_remove(name);
        }
        command.env("VCPKG_DISABLE_METRICS", "1");
        if consts::OS == "linux" && consts::ARCH != "x86_64" {
            // It has no tools of its own for these.
            command.env("VCPKG_FORCE_SYSTEM_BINARIES", "1");
        }
        if let Some(path) = search_path(compiler, tools) {
            command.env("PATH", path);
        }
        let triplet = Self::triplet(compiler);
        let mut option = |name: &str, value: &Path| {
            let mut text = OsString::from(format!("--{name}="));
            text.push(value);
            command.arg(text);
        };
        option("vcpkg-root", &registry);
        option("overlay-triplets", &self.root.join("triplets"));
        option("triplet", triplet.as_ref());
        option("host-triplet", triplet.as_ref());
        option("x-install-root", &self.built(compiler));
        option("x-buildtrees-root", &work.join("build"));
        option("x-packages-root", &work.join("packages"));
        option("downloads-root", &self.work().join("downloads"));
        // Another window can be building one too.
        command.arg("--x-wait-for-lock").current_dir(&registry);
        command
    }

    /// Writes for vcpkg which compiler to use, and that libraries become a part of the
    /// program instead of files beside it.
    fn describe(&self, compiler: &Compiler) -> io::Result<()> {
        let name = Self::triplet(compiler);
        let (triplets, toolchains) = (self.root.join("triplets"), self.root.join("toolchains"));
        for folder in [
            &triplets,
            &toolchains,
            &self.built(compiler),
            &self.work().join("downloads"),
        ] {
            fs::create_dir_all(folder)?;
        }
        let toolchain = toolchains.join(format!("{name}.cmake"));
        let (system, usual) = match system(compiler) {
            System::Windows => ("MinGW", "mingw"),
            System::Apple => ("Darwin", "osx"),
            System::Linux => ("Linux", "linux"),
        };
        let usual = format!("scripts/toolchains/{usual}.cmake");
        let architecture = supports::architecture(&compiler.target);
        let mut text = format!(
            "set(CMAKE_C_COMPILER {})\nset(CMAKE_CXX_COMPILER {})\n",
            quoted(&compiler.c),
            quoted(&compiler.cpp)
        );
        text.push_str(&format!(
            "include({})\n",
            quoted(&self.registry().join(usual))
        ));
        fs::write(&toolchain, text)?;
        let mut text = format!(
            "set(VCPKG_TARGET_ARCHITECTURE {architecture})\nset(VCPKG_CMAKE_SYSTEM_NAME {system})\n\
             set(VCPKG_CRT_LINKAGE dynamic)\nset(VCPKG_LIBRARY_LINKAGE static)\n\
             set(VCPKG_BUILD_TYPE release)\nset(VCPKG_CHAINLOAD_TOOLCHAIN_FILE {})\n",
            quoted(&toolchain)
        );
        match system {
            "MinGW" => text.push_str("set(VCPKG_ENV_PASSTHROUGH_UNTRACKED PATH)\n"),
            "Darwin" => {
                let name = if architecture == "arm64" {
                    "arm64"
                } else {
                    "x86_64"
                };
                text.push_str(&format!("set(VCPKG_OSX_ARCHITECTURES {name})\n"));
            }
            _ => {}
        }
        fs::write(triplets.join(format!("{name}.cmake")), text)
    }
}

/// Only one is built at a time, because vcpkg uses the whole processor for it.
static TURN: Mutex<()> = Mutex::new(());

fn turn(watch: &Watch) -> Result<MutexGuard<'static, ()>, Problem> {
    loop {
        match TURN.try_lock() {
            Ok(turn) => return Ok(turn),
            Err(TryLockError::Poisoned(turn)) => return Ok(turn.into_inner()),
            Err(_) if watch.is_stopped() => return Err(Problem::Stopped),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

pub fn system(compiler: &Compiler) -> System {
    if compiler.for_windows {
        System::Windows
    } else if supports::is_apple(&compiler.target) {
        System::Apple
    } else {
        System::Linux
    }
}

/// Fits both quotes of CMake and its way to write paths.
fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    let path = match cfg!(windows) {
        true => path.replace('\\', "/"),
        false => path.replace('\\', "\\\\"),
    };
    format!("\"{}\"", path.replace('"', "\\\"").replace('$', "\\$"))
}

fn search_path(compiler: &Compiler, tools: &[PathBuf]) -> Option<OsString> {
    let before = env::var_os("PATH").unwrap_or_default();
    let folders = compiler.library_folders().into_iter();
    let folders = folders
        .chain(compiler.stand_ins())
        .chain(tools.iter().cloned())
        .chain(env::split_paths(&before));
    env::join_paths(folders).ok()
}

/// Reads "Installing 2/6 zlib:clover-0123@1.4...".
fn step(line: &str) -> Option<(u64, u64, &str)> {
    let (count, rest) = line.strip_prefix("Installing ")?.split_once(' ')?;
    let (number, all) = count.split_once('/')?;
    let number: u64 = number.parse().ok().filter(|number| *number > 0)?;
    let name = rest.split([':', '[']).next()?;
    Some((number, all.parse().ok()?, name))
}

fn tool() -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    let mut all = TOOLS.iter();
    all.find(|it| it.0 == consts::OS && (it.1.is_empty() || it.1 == consts::ARCH))
}

fn program_name() -> String {
    format!("vcpkg{}", consts::EXE_SUFFIX)
}

fn download_tool(file: &str, watch: &Watch) -> Result<Vec<u8>, Problem> {
    let address =
        format!("https://github.com/microsoft/vcpkg-tool/releases/download/{TOOL}/{file}");
    let take = |body: &mut dyn Read| {
        let mut bytes = Vec::new();
        body.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let on_bytes = |read: u64, all: Option<u64>| watch.got(read, all.unwrap_or(0) * 5);
    let agent = clover_web::agent(true, None);
    Ok(clover_web::download(
        &agent,
        &address,
        watch.stopping(),
        on_bytes,
        take,
    )?)
}

/// The files of vcpkg that are needed to build. Old versions and tests aren't.
pub fn download_list(watch: &Watch) -> Result<Files, Problem> {
    let address = format!("https://codeload.github.com/microsoft/vcpkg/tar.gz/{COMMIT}");
    let is_wanted = |name: &str| {
        let folders = ["ports/", "scripts/", "triplets/"];
        let left_out = ["scripts/azure-pipelines/", "scripts/test"];
        [".vcpkg-root", "LICENSE.txt"].contains(&name)
            || folders.iter().any(|folder| name.starts_with(folder))
                && !left_out.iter().any(|folder| name.starts_with(folder))
    };
    // After the program, and before the files are written.
    let on_bytes = |read: u64, _| watch.got(LIST_SIZE * 2 + read * 3, LIST_SIZE * 10);
    let take = |body: &mut dyn Read| unpack(body, MOST_BYTES, is_wanted);
    let agent = clover_web::agent(true, None);
    Ok(clover_web::download(
        &agent,
        &address,
        watch.stopping(),
        on_bytes,
        take,
    )?)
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_what_is_being_built() {
        let line = "Installing 2/6 zlib:clover-0123@1.4...";
        assert_eq!(step(line), Some((2, 6, "zlib")));
        let line = "Installing 1/3 curl[core,ssl]:clover-0123@8.1#2...";
        assert_eq!(step(line), Some((1, 3, "curl")));
        assert_eq!(step("-- Installing: /a/b.h"), None);
    }

    #[test]
    fn writes_paths_for_cmake() {
        assert_eq!(quoted(Path::new("/a b/$x\"y")), "\"/a b/\\$x\\\"y\"");
    }
}
