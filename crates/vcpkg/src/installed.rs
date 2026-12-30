//! What vcpkg has built in a folder, read from the lists that it keeps there.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use clover_toolchain::options::Ready;
use sha2::{Digest, Sha256};

/// As many as vcpkg names itself.
const MOST_TARGETS: usize = 4;

/// One library that was built.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Package {
    pub version: String,
    /// Another one means that it was built from something else.
    abi: String,
    needs: BTreeSet<String>,
    /// Paths from the folder for this compiler.
    files: Vec<String>,
}

impl Package {
    /// The names that programs write after `#include`.
    pub fn headers(&self) -> impl Iterator<Item = &str> {
        let headers = self.files.iter();
        headers.filter_map(|file| file.strip_prefix("include/"))
    }

    /// The header that people include, if its name tells: the one named like the library.
    pub fn main_header(&self, name: &str) -> Option<&str> {
        let plain = |text: &str| -> String {
            let letters = text.chars().filter(char::is_ascii_alphanumeric);
            letters.collect::<String>().to_lowercase()
        };
        let name = plain(name);
        // Such as `png.h` of libpng and `json/json.h` of jsoncpp.
        let short = name.strip_prefix("lib").unwrap_or(&name);
        let headers = self.headers().filter(|file| is_header(file));
        let named = headers.filter_map(|file| {
            let stem = plain(&Path::new(file).file_stem()?.to_string_lossy());
            let is_part = stem.len() >= 3 && short.starts_with(&stem);
            let rank = (stem != name, stem != short, file.matches('/').count());
            (stem == name || is_part).then_some((rank, file.len(), file))
        });
        named.min().map(|(_, _, file)| file)
    }

    /// Those that aren't inside of others, the shortest names first.
    pub fn first_headers(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.headers().filter(|file| is_header(file)).collect();
        all.sort_by_key(|file| (file.matches('/').count(), file.len(), *file));
        all
    }
}

fn is_header(file: &str) -> bool {
    match Path::new(file).extension() {
        Some(extension) => ["h", "hpp", "hh", "hxx"].iter().any(|it| extension == *it),
        // As those of the C++ standard library, also in Eigen.
        None => true,
    }
}

/// All libraries for one compiler.
#[derive(Clone, Debug, Default)]
pub struct Installed {
    /// With the folders `include` and `lib`.
    pub folder: PathBuf,
    pub packages: BTreeMap<String, Package>,
    /// Which library has a header.
    headers: HashMap<String, String>,
}

impl Installed {
    pub fn read(root: &Path, triplet: &str) -> Self {
        let mut packages = BTreeMap::new();
        let vcpkg = root.join("vcpkg");
        read_notes(&vcpkg.join("status"), triplet, &mut packages);
        // Newer facts wait there until vcpkg starts again.
        let updates = fs::read_dir(vcpkg.join("updates")).into_iter().flatten();
        let mut updates: Vec<PathBuf> = updates.flatten().map(|entry| entry.path()).collect();
        updates.sort();
        for update in &updates {
            read_notes(update, triplet, &mut packages);
        }
        let mut headers = HashMap::new();
        for (name, package) in &mut packages {
            let list = format!("{name}_{}_{triplet}.list", package.version);
            let list = fs::read_to_string(vcpkg.join("info").join(list)).unwrap_or_default();
            let files = list.lines().filter_map(|line| {
                let inner = line.trim_end().strip_prefix(triplet)?.strip_prefix('/')?;
                (!inner.is_empty() && !inner.ends_with('/')).then(|| inner.to_owned())
            });
            package.files = files.collect();
            for header in package.headers() {
                headers.insert(header.to_owned(), name.clone());
            }
        }
        Self {
            folder: root.join(triplet),
            packages,
            headers,
        }
    }

    /// Everything that these need, and they themselves.
    pub fn with_needs<'a>(&'a self, names: impl IntoIterator<Item = &'a str>) -> BTreeSet<&'a str> {
        let mut found = BTreeSet::new();
        let mut open: Vec<&str> = names.into_iter().collect();
        while let Some(name) = open.pop() {
            let Some((name, package)) = self.packages.get_key_value(name) else {
                continue;
            };
            if found.insert(name.as_str()) {
                open.extend(package.needs.iter().map(String::as_str));
            }
        }
        found
    }

    /// Whether some library has this header.
    pub fn has_header(&self, name: &str) -> bool {
        self.headers.contains_key(name)
    }

    /// How CMake projects use it, in the words of its makers.
    pub fn usage(&self, name: &str) -> Option<String> {
        let usage = self.folder.join("share").join(name).join("usage");
        let text = fs::read_to_string(usage).unwrap_or_default();
        match text.trim() {
            "" => self.found_usage(name),
            text => Some(text.to_owned()),
        }
    }

    /// Many makers don't write it down, but the files for `find_package` tell it.
    fn found_usage(&self, name: &str) -> Option<String> {
        let files = self.packages.get(name)?.files.iter();
        let files = files.filter(|file| file.starts_with("share/") && file.ends_with(".cmake"));
        let mut wanted = None;
        let mut targets = Vec::new();
        for file in files {
            let stem = Path::new(file).file_stem()?.to_string_lossy();
            let named = stem.strip_suffix("-config").or(stem.strip_suffix("Config"));
            if let Some(named) = named.filter(|named| !named.is_empty()) {
                wanted.get_or_insert(named.to_owned());
            }
            let text = fs::read_to_string(self.folder.join(file)).unwrap_or_default();
            for line in text.lines() {
                let made = line.trim().strip_prefix("add_library(");
                let mut words = made.unwrap_or_default().split([' ', ')']);
                let target = words.next().unwrap_or_default();
                let is_for_others = words.any(|word| matches!(word, "IMPORTED" | "ALIAS"));
                let is_plain = !target.is_empty() && !target.contains('$');
                if is_for_others && is_plain && !targets.iter().any(|it| it == target) {
                    targets.push(target.to_owned());
                }
            }
        }
        // More of them are parts, and nobody needs all.
        let targets = targets.get(..targets.len().min(MOST_TARGETS))?;
        let wanted = wanted.filter(|_| !targets.is_empty())?;
        let targets = targets.join(" ");
        Some(format!(
            "find_package({wanted} CONFIG REQUIRED)\ntarget_link_libraries(main PRIVATE {targets})"
        ))
    }

    fn mark<'a>(&self, names: impl Iterator<Item = &'a str>) -> String {
        let mut mark = Sha256::new();
        for name in names {
            mark.update(name);
            mark.update(&self.packages[name].abi);
        }
        let mark = mark.finalize();
        mark[..8].iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// What a program that includes these headers has to be built with.
    pub fn ready_for<'a>(
        &self,
        included: impl IntoIterator<Item = &'a str>,
        system: System,
    ) -> Option<Ready> {
        let named = included.into_iter().filter_map(|it| self.headers.get(it));
        let names = self.with_needs(named.map(String::as_str));
        if names.is_empty() {
            return None;
        }
        let files = names.iter().flat_map(|name| &self.packages[*name].files);
        let mut archives = Vec::new();
        let mut shared = Vec::new();
        let mut notes = Vec::new();
        for file in files {
            let Some(name) = file.strip_prefix("lib/") else {
                continue;
            };
            let path = self.folder.join("lib").join(name);
            match name.strip_prefix("pkgconfig/") {
                Some(note) if note.ends_with(".pc") => notes.push(path),
                // The ones in folders are for programs that ask for them by name.
                _ if name.contains('/') => {}
                _ if name.ends_with(".a") => archives.push(path),
                _ if name.ends_with(".so") || name.ends_with(".dylib") => shared.push(path),
                _ => {}
            }
        }
        let written = |path: &PathBuf| path.to_string_lossy().into_owned();
        let mut links = Vec::new();
        // Nobody says in which order they need each other.
        let has_groups = system != System::Apple && !archives.is_empty();
        if has_groups {
            links.push("-Wl,--start-group".to_owned());
        }
        links.extend(archives.iter().map(written));
        if has_groups {
            links.push("-Wl,--end-group".to_owned());
        }
        if !shared.is_empty() {
            links.extend(shared.iter().map(written));
            let folder = self.folder.join("lib");
            links.push(format!("-Wl,-rpath,{}", folder.display()));
        }
        let ours: BTreeSet<String> = archives.iter().filter_map(|it| linked_name(it)).collect();
        let mut others: Vec<String> = Vec::new();
        for note in &notes {
            let text = fs::read_to_string(note).unwrap_or_default();
            for link in system_links(&text, &ours) {
                if !others.contains(&link) {
                    others.push(link);
                }
            }
        }
        // Many say it only to CMake. One that nobody needs changes nothing.
        let usual: &[&str] = match system {
            System::Windows => &[
                "ws2_32", "bcrypt", "crypt32", "iphlpapi", "secur32", "ole32", "oleaut32", "uuid",
                "shell32", "shlwapi", "user32", "gdi32", "advapi32", "winmm", "dbghelp", "version",
            ],
            System::Linux => &["pthread", "dl", "m"],
            System::Apple => &[],
        };
        for name in usual {
            let link = format!("-l{name}");
            if !others.contains(&link) {
                others.push(link);
            }
        }
        links.extend(others);
        Some(Ready {
            include: vec![self.folder.join("include")],
            links,
            version: self.mark(names.into_iter()),
            ..Ready::default()
        })
    }
}

/// The kind of system that programs are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Linux,
    Windows,
    Apple,
}

/// `z` for `libz.a`.
fn linked_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let name = name.strip_suffix(".a")?;
    let name = name.strip_suffix(".dll").unwrap_or(name);
    Some(name.strip_prefix("lib").unwrap_or(name).to_owned())
}

/// What a `.pc` file wants from the system.
fn system_links(text: &str, ours: &BTreeSet<String>) -> Vec<String> {
    let lines = text.lines().filter_map(|line| {
        let line = line.trim();
        line.strip_prefix("Libs.private:")
            .or_else(|| line.strip_prefix("Libs:"))
    });
    let mut found = Vec::new();
    for line in lines {
        let mut words = line.split_whitespace();
        while let Some(word) = words.next() {
            if word == "-framework" {
                if let Some(name) = words.next() {
                    found.extend([format!("-Wl,-framework,{name}")]);
                }
            } else if word == "-pthread" {
                found.push(word.to_owned());
            } else if let Some(name) = word.strip_prefix("-l") {
                let is_plain = |sign: char| sign.is_ascii_alphanumeric() || "._+-".contains(sign);
                if !ours.contains(name) && name.chars().all(is_plain) && !name.is_empty() {
                    found.push(word.to_owned());
                }
            }
        }
    }
    found
}

/// Reads notes in the form of Debian: lines with names, and an empty one after each.
fn read_notes(path: &Path, triplet: &str, packages: &mut BTreeMap<String, Package>) {
    let text = fs::read_to_string(path).unwrap_or_default();
    let text = text.replace("\r\n", "\n");
    for note in text.split("\n\n") {
        let fact = |name: &str| {
            let mut lines = note.lines();
            lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
        };
        let Some(name) = fact("Package") else {
            continue;
        };
        if fact("Architecture") != Some(triplet) {
            continue;
        }
        let is_feature = fact("Feature").is_some();
        if fact("Status") != Some("install ok installed") {
            if !is_feature {
                packages.remove(name);
            }
            continue;
        }
        let package = packages.entry(name.to_owned()).or_default();
        if !is_feature {
            package.version = fact("Version").unwrap_or_default().to_owned();
            package.abi = fact("Abi").unwrap_or_default().to_owned();
        }
        let needs = fact("Depends").unwrap_or_default().split(", ");
        // Such as `curl[core, ssl]` or `zlib:x64-linux`.
        let needs = needs.filter_map(|need| need.split(['[', ':', ' ']).next());
        let needs = needs.filter(|need| !need.is_empty() && *need != name);
        package.needs.extend(needs.map(str::to_owned));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = root.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let note = |name: &str, version: &str, needs: &str| {
            format!(
                "Package: {name}\nVersion: {version}\nDepends: {needs}\nArchitecture: ours\n\
                 Abi: {name}{version}\nStatus: install ok installed\n\n"
            )
        };
        let old = "Package: old\nVersion: 1\nArchitecture: ours\nAbi: 1\n";
        write(
            "vcpkg/status",
            &(note("zlib", "1.4", "")
                + &note("gone", "1", "")
                + "Package: zlib\nVersion: 1.4\nArchitecture: other\nStatus: install ok installed\n\n"
                + old
                + "Status: install ok half-installed\n\n"),
        );
        write("vcpkg/updates/0000000001", &note("libpng", "1.6", "zlib"));
        write(
            "vcpkg/updates/0000000002",
            "Package: gone\nVersion: 1\nArchitecture: ours\nStatus: purge ok not-installed\n",
        );
        write(
            "vcpkg/info/zlib_1.4_ours.list",
            "ours/\nours/include/\nours/include/zlib.h\nours/include/zconf.h\nours/lib/libz.a\n",
        );
        write(
            "vcpkg/info/libpng_1.6_ours.list",
            "ours/include/png.h\nours/include/libpng16/png.h\nours/lib/libpng16.a\n\
             ours/lib/manual-link/libpngmain.a\nours/lib/pkgconfig/libpng.pc\n\
             ours/share/png/pngConfig.cmake\nours/share/png/pngTargets.cmake\n",
        );
        write(
            "ours/share/png/pngTargets.cmake",
            "add_library(PNG::png STATIC IMPORTED)\nadd_library(${name} INTERFACE IMPORTED)\n\
             add_library(PNG::png ALIAS other)\nadd_library(own a.c)\n",
        );
        write(
            "ours/lib/pkgconfig/libpng.pc",
            "Libs: \"-L${libdir}\" -lpng16 -lm\nLibs.private: -lz -framework Accelerate -l$(rm)\n",
        );
        root
    }

    #[test]
    fn says_how_cmake_uses_one() {
        let root = folder();
        let installed = Installed::read(root.path(), "ours");
        assert_eq!(
            installed.usage("libpng").as_deref(),
            Some(
                "find_package(png CONFIG REQUIRED)\n\
                 target_link_libraries(main PRIVATE PNG::png)"
            )
        );
        assert_eq!(installed.usage("zlib"), None);
        let own = root.path().join("ours/share/zlib");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("usage"), "find_package(ZLIB)\n").unwrap();
        assert_eq!(
            installed.usage("zlib").as_deref(),
            Some("find_package(ZLIB)")
        );
    }

    #[test]
    fn reads_what_is_there() {
        let root = folder();
        let installed = Installed::read(root.path(), "ours");
        let names: Vec<_> = installed.packages.keys().collect();
        assert_eq!(names, ["libpng", "zlib"]);
        assert!(installed.has_header("libpng16/png.h") && !installed.has_header("old.h"));
        let zlib = &installed.packages["zlib"];
        assert_eq!(zlib.main_header("zlib"), Some("zlib.h"));
        assert_eq!(
            installed.packages["libpng"].main_header("libpng"),
            Some("png.h")
        );
        let package = |files: &[&str]| Package {
            files: files.iter().map(|it| format!("include/{it}")).collect(),
            ..Package::default()
        };
        let json = package(&["json/value.h", "json/json.h", "json/allocator.h"]);
        assert_eq!(json.main_header("jsoncpp"), Some("json/json.h"));
        let database = package(&["leveldb/cache.h", "leveldb/db.h"]);
        assert_eq!(database.main_header("leveldb"), None);
        assert_eq!(
            database.first_headers(),
            ["leveldb/db.h", "leveldb/cache.h"]
        );
    }

    #[test]
    fn a_program_gets_what_its_libraries_need() {
        let root = folder();
        let installed = Installed::read(root.path(), "ours");
        assert!(installed.ready_for(["stdio.h"], System::Linux).is_none());
        let ready = installed
            .ready_for(["png.h", "stdio.h"], System::Linux)
            .unwrap();
        let lib = root.path().join("ours").join("lib");
        let path = |name: &str| lib.join(name).to_string_lossy().into_owned();
        assert_eq!(
            ready.links,
            [
                "-Wl,--start-group",
                &path("libpng16.a"),
                &path("libz.a"),
                "-Wl,--end-group",
                "-lm",
                "-Wl,-framework,Accelerate",
                "-lpthread",
                "-ldl",
            ]
        );
        let only = installed.ready_for(["zlib.h"], System::Apple).unwrap();
        assert_eq!(only.links, [path("libz.a")]);
        assert_ne!(only.version, ready.version);
    }
}
