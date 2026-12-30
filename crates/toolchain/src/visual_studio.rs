//! Finds Visual Studio and the Windows SDK. Clang can use their headers and libraries,
//! which some programs need, and CMake and Meson can use the compiler `cl` itself.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::{env, fs};

use crate::compiler::Compiler;
use crate::process;

/// What a prompt of Visual Studio would set for the processor of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualStudio {
    /// Such as "Visual Studio 2022".
    pub name: String,
    /// Where it is installed.
    pub folder: PathBuf,
    /// The compiler `cl`.
    pub program: PathBuf,
    /// Of the compiler, such as "14.44.35207".
    version: String,
    tools: PathBuf,
    /// The programs of the compiler and of the SDK.
    pub programs: Vec<PathBuf>,
    include: Vec<PathBuf>,
    libraries: Vec<PathBuf>,
}

impl VisualStudio {
    /// Reads what is in the folder of one, or nothing if it has no compiler for C++.
    /// `kit` is the folder of the Windows SDK, and `processor` a name such as "x64".
    fn read(name: String, folder: &Path, kit: &Path, processor: &str) -> Option<Self> {
        let all = folder.join("VC").join("Tools").join("MSVC");
        let noted = folder.join(r"VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt");
        let noted = fs::read_to_string(noted).unwrap_or_default();
        let has_compiler = |version: &str| {
            let host = all
                .join(version)
                .join("bin")
                .join(format!("Host{processor}"));
            host.join(processor).join("cl.exe").is_file()
        };
        let version = Some(noted.trim().to_owned())
            .filter(|version| !version.is_empty() && has_compiler(version))
            .or_else(|| newest(&all, |version| has_compiler(version)))?;
        let tools = all.join(&version);
        let bin = tools
            .join("bin")
            .join(format!("Host{processor}"))
            .join(processor);

        let headers = kit.join("Include");
        let of_kit = newest(&headers, |version| {
            headers.join(version).join("ucrt").join("stdio.h").is_file()
                && headers.join(version).join("um").join("windows.h").is_file()
        })?;
        let headers = headers.join(&of_kit);
        let mut include = vec![tools.join("include"), tools.join("atlmfc").join("include")];
        include.extend(["ucrt", "shared", "um", "winrt", "cppwinrt"].map(|it| headers.join(it)));
        let archives = kit.join("Lib").join(&of_kit);
        let mut libraries = vec![
            tools.join("lib").join(processor),
            tools.join("atlmfc").join("lib").join(processor),
        ];
        libraries.extend(["ucrt", "um"].map(|it| archives.join(it).join(processor)));
        let mut programs = vec![bin.clone(), kit.join("bin").join(&of_kit).join(processor)];
        for folders in [&mut include, &mut libraries, &mut programs] {
            folders.retain(|folder| folder.is_dir());
        }
        Some(Self {
            name,
            folder: folder.to_owned(),
            program: bin.join("cl.exe"),
            version,
            tools,
            programs,
            include,
            libraries,
        })
    }

    /// The variables that its own compiler and Clang read.
    pub fn environment(&self) -> Vec<(&'static str, OsString)> {
        // No folder in these lists comes from a person, so none has a semicolon.
        let list = |folders: &[PathBuf]| env::join_paths(folders).unwrap_or_default();
        let mut tools = self.tools.clone().into_os_string();
        tools.push(std::path::MAIN_SEPARATOR_STR);
        vec![
            ("INCLUDE", list(&self.include)),
            ("LIB", list(&self.libraries)),
            ("VCToolsInstallDir", tools),
            // The messages of its compiler. Without these letters they are in the language
            // of Windows, and in its old letters.
            ("VSLANG", "1033".into()),
        ]
    }

    /// Has Clang make programs like `cl` does. `target` is what Clang makes otherwise.
    pub fn flags_for_clang(&self, target: &str) -> Vec<String> {
        let processor = target.split('-').next().unwrap_or("x86_64");
        let mut flags = vec![format!("--target={processor}-pc-windows-msvc")];
        // "14.44.35207" belongs to the compiler 19.44.35207.
        if let Some(minor) = self.version.strip_prefix("14.") {
            flags.push(format!("-fms-compatibility-version=19.{minor}"));
        }
        flags
    }

    /// The Clang that uses it, made from one that has its own headers and libraries.
    pub fn with(self, clang: &Compiler) -> Compiler {
        let processor = clang.target.split('-').next().unwrap_or("x86_64");
        Compiler {
            included: false,
            target: format!("{processor}-pc-windows-msvc"),
            visual_studio: Some(self),
            ..clang.clone()
        }
    }
}

/// The folder in `folder` with the highest version for its name that fits.
fn newest(folder: &Path, fits: impl Fn(&str) -> bool) -> Option<String> {
    let names = fs::read_dir(folder).ok()?.flatten();
    let names = names.filter_map(|entry| entry.file_name().into_string().ok());
    let parts = |name: &str| -> Option<Vec<u32>> {
        name.split('.').map(|part| part.parse().ok()).collect()
    };
    names
        .filter(|name| parts(name).is_some() && fits(name))
        .max_by_key(|name| parts(name))
}

/// "Visual Studio 2022" of "Visual Studio Community 2022", which also says it for those that
/// only have the build tools.
fn short_name(name: &str) -> String {
    let year = name.split_whitespace().find(|word| {
        word.len() == 4 && word.starts_with("20") && word.bytes().all(|it| it.is_ascii_digit())
    });
    match year {
        Some(year) => format!("Visual Studio {year}"),
        None => name.to_owned(),
    }
}

/// The names and folders in the answer of `vswhere`, the tool of Visual Studio that lists
/// what is installed.
fn installed(answer: &str) -> Vec<(String, PathBuf)> {
    let all: Vec<serde_json::Value> = serde_json::from_str(answer).unwrap_or_default();
    let all = all.iter().filter_map(|one| {
        let folder = one["installationPath"].as_str()?;
        let name = one["displayName"].as_str().unwrap_or("Visual Studio");
        Some((short_name(name), PathBuf::from(folder)))
    });
    all.collect()
}

/// All of this computer that have a compiler for C++, the newest first.
pub fn find() -> Vec<VisualStudio> {
    if cfg!(not(windows)) {
        return Vec::new();
    }
    let programs = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let programs = programs.unwrap_or_else(|| r"C:\Program Files (x86)".into());
    let tool = programs.join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    if !tool.is_file() {
        return Vec::new();
    }
    let mut command = process::command(&tool);
    command.args([
        "-all",
        "-products",
        "*",
        "-sort",
        "-format",
        "json",
        "-utf8",
    ]);
    let answer = process::run(command, &AtomicBool::new(false));
    let Some(answer) = answer.ok().flatten() else {
        return Vec::new();
    };
    let kit = noted_kit().map_or_else(|| programs.join(r"Windows Kits\10"), PathBuf::from);
    let processor = match env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "x64",
    };
    let all = installed(&answer.output).into_iter();
    all.filter_map(|(name, folder)| VisualStudio::read(name, &folder, &kit, processor))
        .collect()
}

/// Where the installer of the Windows SDK says that it is.
#[cfg(windows)]
fn noted_kit() -> Option<String> {
    let noted = [
        r"SOFTWARE\WOW6432Node\Microsoft\Windows Kits\Installed Roots",
        r"SOFTWARE\Microsoft\Windows Kits\Installed Roots",
    ];
    noted.iter().find_map(|key| {
        let key = windows_registry::LOCAL_MACHINE.open(key).ok()?;
        key.get_string("KitsRoot10").ok()
    })
}

#[cfg(not(windows))]
fn noted_kit() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::Family;

    #[test]
    fn reads_what_the_tool_of_visual_studio_says() {
        let answer = r#"[
            {"instanceId": "1", "installationPath": "C:\\VS\\18\\Community",
             "displayName": "Visual Studio Community 2026"},
            {"installationPath": "C:\\VS\\2022\\BuildTools",
             "displayName": "Visual Studio Build Tools 2022"},
            {"displayName": "Without a place"}
        ]"#;
        let all = installed(answer);
        assert_eq!(
            all[0],
            ("Visual Studio 2026".into(), r"C:\VS\18\Community".into())
        );
        assert_eq!(all[1].0, "Visual Studio 2022");
        assert_eq!(all.len(), 2);
        assert!(installed("").is_empty());
    }

    #[test]
    fn finds_the_newest_headers_and_libraries() {
        let root = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = root.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let read = || {
            let (studio, kit) = (root.path().join("vs"), root.path().join("kit"));
            VisualStudio::read("Visual Studio 2022".into(), &studio, &kit, "x64")
        };
        for version in ["14.9.1", "14.44.35207"] {
            let tools = format!("vs/VC/Tools/MSVC/{version}");
            write(&format!("{tools}/bin/Hostx64/x64/cl.exe"), "");
            write(&format!("{tools}/include/vector"), "");
            write(&format!("{tools}/lib/x64/libcmt.lib"), "");
        }
        // A newer folder that lacks what it needs, as after an update that was stopped.
        write("vs/VC/Tools/MSVC/14.50.1/include/vector", "");
        assert!(read().is_none(), "the SDK is missing");
        for version in ["10.0.9.0", "10.0.26100.0"] {
            write(&format!("kit/Include/{version}/ucrt/stdio.h"), "");
            write(&format!("kit/Include/{version}/um/windows.h"), "");
            write(&format!("kit/Lib/{version}/um/x64/kernel32.lib"), "");
        }
        write("kit/Include/10.0.30000.0/ucrt/stdio.h", "");
        write("kit/Include/wdf/ucrt/stdio.h", "");

        let found = read().unwrap();
        assert!(
            found
                .program
                .ends_with("14.44.35207/bin/Hostx64/x64/cl.exe")
        );
        assert!(found.include[1].ends_with("10.0.26100.0/ucrt"));
        assert!(found.libraries[1].ends_with("10.0.26100.0/um/x64"));
        assert_eq!(found.include.len(), 3, "{:?}", found.include);

        // What it says itself goes first.
        write(
            "vs/VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt",
            "14.9.1\r\n",
        );
        let found = read().unwrap();
        assert_eq!(found.version, "14.9.1");

        let mut clang = Compiler::for_tests(Family::Clang, 23);
        clang.target = "x86_64-w64-windows-gnu".into();
        let compiler = found.with(&clang);
        assert_eq!(compiler.target, "x86_64-pc-windows-msvc");
        assert!(compiler.name().ends_with("Visual Studio 2022"));
        assert_eq!(
            compiler.base_flags(),
            [
                "--target=x86_64-pc-windows-msvc",
                "-fms-compatibility-version=19.9.1"
            ]
        );
    }
}
