//! The files of Visual Studio: a `.vcxproj` for a project, and a `.sln` or `.slnx` that
//! lists some. Its options are said again in the words of GCC and Clang.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clover_cmake::model::Kind;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::language;
use clover_words::t;
use roxmltree::Node;

use crate::model::{Found, Part};
use crate::{ends_with, load, options, parse, place};

/// Files that include each other would never end.
const DEEPEST: usize = 8;

pub fn read(
    file: &Path,
    compiler: &Compiler,
    kind: &str,
    found: &mut Found,
) -> Result<(), Box<Diagnostic>> {
    if !found.is_new(file) {
        return Ok(());
    }
    let folder = file.parent().unwrap_or(file).to_owned();
    if ends_with(file, "vcxproj") {
        return project(file, &folder, compiler, kind, found);
    }
    let text = load(file)?;
    let names: Vec<(u32, String)> = if ends_with(file, "slnx") {
        let document = parse(file, &text)?;
        let all = document.descendants().filter_map(|it| {
            let path = it.has_tag_name("Project").then(|| it.attribute("Path"));
            let line = document.text_pos_at(it.range().start).row;
            Some((line, path??.to_owned()))
        });
        all.collect()
    } else {
        // Project("{…}") = "name", "folder\name.vcxproj", "{…}"
        let lines = (1..).zip(text.lines());
        let all = lines.filter(|(_, line)| line.trim_start().starts_with("Project("));
        all.filter_map(|(at, line)| Some((at, line.split('"').nth(5)?.to_owned())))
            .collect()
    };
    for (line, name) in names {
        let path = place(&folder, &name);
        if !ends_with(&path, "vcxproj") {
            continue;
        }
        if path.is_file() {
            if found.is_new(&path) {
                let own = path.parent().unwrap_or(&path);
                project(&path, own, compiler, kind, found)?;
            }
        } else {
            let words = t!("The project names {name}, but this file isn't there", name);
            found.warn(file, line, words);
        }
    }
    Ok(())
}

/// The way to build that comes closest to `kind`, for the usual computers of today.
fn configuration(root: Node, kind: &str) -> (String, String) {
    let all = root.descendants();
    let all = all.filter(|it| it.has_tag_name("ProjectConfiguration"));
    let all = all.filter_map(|it| it.attribute("Include")?.split_once('|'));
    let wanted = if kind == "RelWithDebInfo" || kind == "MinSizeRel" {
        "Release"
    } else {
        kind
    };
    let (name, platform) = all
        .min_by_key(|(name, platform)| {
            let is_named = name.eq_ignore_ascii_case(wanted);
            let is_near = name.to_lowercase().contains(&wanted.to_lowercase());
            (!is_named, !is_near, !platform.eq_ignore_ascii_case("x64"))
        })
        .unwrap_or(("Debug", "x64"));
    (name.to_owned(), platform.to_owned())
}

fn project(
    file: &Path,
    folder: &Path,
    compiler: &Compiler,
    kind: &str,
    found: &mut Found,
) -> Result<(), Box<Diagnostic>> {
    let text = load(file)?;
    let document = parse(file, &text)?;
    let root = document.root_element();
    let (name, platform) = configuration(root, kind);
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let with_end = |path: &Path| format!("{}/", path.display());
    let solution = found.files.first().and_then(|file| file.parent());
    let mut values = BTreeMap::new();
    for (key, value) in [
        ("Configuration", name),
        ("Platform", platform),
        ("ProjectName", stem.to_string()),
        ("MSBuildProjectName", stem.to_string()),
        ("ProjectDir", with_end(folder)),
        ("MSBuildProjectDirectory", folder.display().to_string()),
        ("MSBuildThisFileDirectory", with_end(folder)),
        ("SolutionDir", with_end(solution.unwrap_or(folder))),
    ] {
        values.insert(key.to_lowercase(), value);
    }
    let mut reader = Reader {
        folder: folder.to_owned(),
        values,
        items: BTreeMap::new(),
        sources: Vec::new(),
        needs: Vec::new(),
        steps: None,
    };
    reader.file(file, root, found, 0)?;
    if let Some(line) = reader.steps {
        let words = t(
            "The steps that this project runs before or after a build are left out. Tasks can do the same.",
        );
        found.warn(file, line, words.to_owned());
    }
    if let Some(part) = reader.part(file, compiler) {
        found.parts.push(part);
    }
    Ok(())
}

/// Goes through a project from its start to its end, as Visual Studio does.
struct Reader {
    folder: PathBuf,
    /// By their names in small letters, because capitals don't matter.
    values: BTreeMap<String, String>,
    /// Such as `clcompile.languagestandard`.
    items: BTreeMap<String, String>,
    sources: Vec<PathBuf>,
    needs: Vec<PathBuf>,
    /// The line of a command that isn't run.
    steps: Option<u32>,
}

fn elements<'a, 'b>(node: Node<'a, 'b>) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children().filter(Node::is_element)
}

fn text_of(node: Node) -> String {
    node.text().unwrap_or_default().trim().to_owned()
}

impl Reader {
    fn file(
        &mut self,
        file: &Path,
        root: Node,
        found: &mut Found,
        depth: usize,
    ) -> Result<(), Box<Diagnostic>> {
        for node in elements(root) {
            if !self.counts(node) {
                continue;
            }
            match node.tag_name().name() {
                "PropertyGroup" => {
                    for value in elements(node).filter(|it| it.has_children()) {
                        if self.counts(value) {
                            let text = self.filled(&text_of(value));
                            let name = value.tag_name().name().to_lowercase();
                            self.values.insert(name, text);
                        }
                    }
                }
                "ItemDefinitionGroup" => {
                    for item in elements(node) {
                        if self.counts(item) {
                            self.definitions(item);
                        }
                    }
                }
                "ItemGroup" => {
                    for item in elements(node) {
                        if self.counts(item) {
                            self.item(item);
                        }
                    }
                }
                "Import" => self.import(file, node, found, depth)?,
                "ImportGroup" => {
                    for import in elements(node) {
                        if import.has_tag_name("Import") && self.counts(import) {
                            self.import(file, import, found, depth)?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Settings that a project keeps in a file of its own. Those of Visual Studio itself
    /// aren't here.
    fn import(
        &mut self,
        file: &Path,
        node: Node,
        found: &mut Found,
        depth: usize,
    ) -> Result<(), Box<Diagnostic>> {
        let name = self.filled(node.attribute("Project").unwrap_or_default());
        let path = place(file.parent().unwrap_or(file), &name);
        if name.contains("$(") || !path.is_file() || depth == DEEPEST {
            return Ok(());
        }
        let text = load(&path)?;
        let document = parse(&path, &text)?;
        if !found.files.contains(&path) {
            found.files.push(path.clone());
        }
        let here = "msbuildthisfiledirectory".to_owned();
        let own = path.parent().unwrap_or(&path);
        let before = self
            .values
            .insert(here.clone(), format!("{}/", own.display()));
        self.file(&path, document.root_element(), found, depth + 1)?;
        self.values.insert(here, before.unwrap_or_default());
        Ok(())
    }

    fn definitions(&mut self, item: Node) {
        let kind = item.tag_name().name().to_lowercase();
        for value in elements(item) {
            if !self.counts(value) {
                continue;
            }
            let name = value.tag_name().name();
            let key = format!("{kind}.{}", name.to_lowercase());
            let before = self.items.get(&key).cloned().unwrap_or_default();
            let text = self.filled(&text_of(value));
            let text = text.replace(&format!("%({name})"), &before);
            let is_step = ["prebuildevent", "prelinkevent", "postbuildevent"];
            if is_step.contains(&kind.as_str()) && name == "Command" && !text.is_empty() {
                self.steps = Some(value.document().text_pos_at(value.range().start).row);
            }
            self.items.insert(key, text);
        }
    }

    fn item(&mut self, item: Node) {
        let include = self.filled(item.attribute("Include").unwrap_or_default());
        match item.tag_name().name() {
            "ClCompile" => {
                let is_left_out = elements(item).any(|it| {
                    it.has_tag_name("ExcludedFromBuild")
                        && self.counts(it)
                        && text_of(it).eq_ignore_ascii_case("true")
                });
                for name in list(&include).filter(|_| !is_left_out) {
                    let path = place(&self.folder, name);
                    if language::of_source(&path).is_some() {
                        self.sources.push(path);
                    }
                }
            }
            "ProjectReference" => {
                let all = list(&include).map(|name| place(&self.folder, name));
                self.needs.extend(all);
            }
            _ => {}
        }
    }

    /// Whether its condition is true. One that nobody here understands isn't.
    fn counts(&self, node: Node) -> bool {
        let Some(condition) = node.attribute("Condition") else {
            return true;
        };
        let condition = self.filled(condition);
        let lower = condition.to_lowercase();
        lower.split(" and ").all(|one| {
            let value = |text: &str| text.trim().trim_matches('\'').to_owned();
            if let Some((left, right)) = one.split_once("==") {
                value(left) == value(right)
            } else if let Some((left, right)) = one.split_once("!=") {
                value(left) != value(right)
            } else {
                false
            }
        })
    }

    /// With the values that are known.
    fn filled(&self, text: &str) -> String {
        let mut filled = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("$(") {
            let (before, after) = rest.split_at(at);
            filled += before;
            let Some(end) = after.find(')') else {
                rest = after;
                break;
            };
            match self.values.get(&after[2..end].to_lowercase()) {
                Some(value) => filled += value,
                None => filled += &after[..=end],
            }
            rest = &after[end + 1..];
        }
        filled + rest
    }

    fn value(&self, name: &str) -> &str {
        self.values.get(name).map_or("", String::as_str)
    }

    fn setting(&self, name: &str) -> &str {
        self.items.get(name).map_or("", String::as_str)
    }

    fn part(&self, file: &Path, compiler: &Compiler) -> Option<Part> {
        let kind = match self.value("configurationtype") {
            "Application" | "" => Kind::Program,
            "StaticLibrary" | "DynamicLibrary" => Kind::Library,
            _ => return None,
        };
        let name = self.value("projectname");
        let output = match self.value("targetname") {
            "" => name,
            other => other,
        };
        Some(Part {
            file: file.to_owned(),
            project: name.to_owned(),
            name: name.to_owned(),
            kind,
            output: output.to_owned(),
            sources: self.sources.clone(),
            options: self.options(),
            links: self.links(compiler),
            needs: self.needs.clone(),
        })
    }

    fn folders(&self, names: [&str; 2], sign: &str) -> Vec<String> {
        let all = names.iter().flat_map(|names| list(names));
        // What is still open is a folder of Visual Studio itself.
        let all = all.filter(|name| !name.contains("$("));
        all.map(|name| format!("{sign}{}", place(&self.folder, name).display()))
            .collect()
    }

    fn options(&self) -> Vec<String> {
        let folders = [
            self.setting("clcompile.additionalincludedirectories"),
            self.value("includepath"),
        ];
        let mut all = self.folders(folders, "-I");
        let defines = list(self.setting("clcompile.preprocessordefinitions"));
        all.extend(defines.map(|name| format!("-D{name}")));
        match self.value("characterset") {
            "Unicode" => all.extend(["-DUNICODE".to_owned(), "-D_UNICODE".to_owned()]),
            "MultiByte" => all.push("-D_MBCS".to_owned()),
            _ => {}
        }
        let standards = [
            ("stdcpp14", "c++14"),
            ("stdcpp17", "c++17"),
            ("stdcpp20", "c++20"),
            ("stdcpp23preview", "c++23"),
            ("stdcpp23", "c++23"),
            ("stdcpplatest", "c++23"),
            ("stdc11", "c11"),
            ("stdc17", "c17"),
            ("stdclatest", "c23"),
        ];
        for name in ["clcompile.languagestandard", "clcompile.languagestandard_c"] {
            let chosen = self.setting(name);
            let known = standards.iter().find(|(theirs, _)| *theirs == chosen);
            // With the extensions of GCC, because Visual Studio has some of them too.
            all.extend(known.map(|(_, ours)| format!("-std={}", ours.replace('c', "gnu"))));
        }
        for name in list(self.setting("clcompile.forcedincludefiles")) {
            all.push(format!("-include{}", place(&self.folder, name).display()));
        }
        all
    }

    fn links(&self, compiler: &Compiler) -> Vec<String> {
        let folders = [
            self.setting("link.additionallibrarydirectories"),
            self.value("librarypath"),
        ];
        let mut all = self.folders(folders, "-L");
        let libraries = list(self.setting("link.additionaldependencies"));
        let libraries = libraries.filter(|name| !name.contains("$("));
        all.extend(libraries.filter_map(|name| options::link(name, &self.folder, compiler)));
        if !compiler.for_windows {
            return all;
        }
        let texts = self.sources.iter();
        let texts: Vec<String> = texts
            .filter_map(|source| std::fs::read(source).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .collect();
        // Only the compiler of Microsoft reads these lines.
        for line in texts.iter().flat_map(|text| text.lines()) {
            let name = line.trim_start().strip_prefix("#pragma comment");
            let name = name.filter(|rest| rest.replace(' ', "").starts_with("(lib,"));
            let name = name.and_then(|rest| rest.split('"').nth(1));
            let link = name.and_then(|name| options::link(name, &self.folder, compiler));
            all.extend(link.filter(|link| !all.contains(link)));
        }
        if self.setting("link.subsystem") == "Windows" {
            all.push("-mwindows".to_owned());
        }
        if texts.iter().any(|text| {
            ["wmain(", "wWinMain("]
                .iter()
                .any(|main| text.contains(main))
        }) {
            all.push("-municode".to_owned());
        }
        all
    }
}

/// The parts of a list. `%(…)` stands for what was there before, which is nothing by now.
fn list(text: &str) -> impl Iterator<Item = &str> {
    let parts = text.split(';').map(str::trim);
    parts.filter(|part| !part.is_empty() && !part.starts_with("%("))
}
