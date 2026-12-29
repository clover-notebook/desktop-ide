//! The files of Code::Blocks: a `.cbp` for a project, and a `.workspace` that lists some.

use std::path::Path;

use clover_cmake::model::Kind;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::language;
use clover_words::t;
use roxmltree::Node;

use crate::model::{Found, Part};
use crate::{ends_with, load, options, parse, place};

pub fn read(
    file: &Path,
    compiler: &Compiler,
    kind: &str,
    found: &mut Found,
) -> Result<(), Box<Diagnostic>> {
    if !found.is_new(file) {
        return Ok(());
    }
    let text = load(file)?;
    let document = parse(file, &text)?;
    let folder = file.parent().unwrap_or(file);
    if ends_with(file, "workspace") {
        let projects = document
            .descendants()
            .filter(|it| it.has_tag_name("Project"));
        for project in projects {
            let Some(name) = project.attribute("filename") else {
                continue;
            };
            let path = place(folder, name);
            if path.is_file() {
                read(&path, compiler, kind, found)?;
            } else {
                let line = document.text_pos_at(project.range().start).row;
                let words = t!("The project names {name}, but this file isn't there", name);
                found.warn(file, line, words);
            }
        }
        return Ok(());
    }
    let project = document.descendants().find(|it| it.has_tag_name("Project"));
    if let Some(project) = project {
        Reader {
            file,
            folder,
            compiler,
            found,
        }
        .project(project, kind);
    }
    Ok(())
}

struct Reader<'a> {
    file: &'a Path,
    folder: &'a Path,
    compiler: &'a Compiler,
    found: &'a mut Found,
}

/// What it says in an `Option` below this element.
fn option<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let options = node.children().filter(|it| it.has_tag_name("Option"));
    options.into_iter().find_map(|it| it.attribute(name))
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|it| it.has_tag_name(name))
}

/// Code::Blocks makes two targets for every new project. For us they are one program.
/// Whether another one is this, built in the way that someone wants.
fn has_better(title: &str, titles: &[&str], kind: &str) -> bool {
    let title = title.to_lowercase();
    let (wanted, other) = match kind {
        "Debug" | "RelWithDebInfo" => ("debug", "release"),
        _ => ("release", "debug"),
    };
    title.contains(other)
        && titles
            .iter()
            .any(|it| it.to_lowercase() == title.replace(other, wanted))
}

impl Reader<'_> {
    fn project(&mut self, project: Node, kind: &str) {
        let stem = self.file.file_stem().unwrap_or_default().to_string_lossy();
        let title = option(project, "title").filter(|title| !title.trim().is_empty());
        let title = title.unwrap_or(&stem);
        let build = child(project, "Build");
        let targets = build.into_iter().flat_map(|it| it.children());
        let targets: Vec<Node> = targets.filter(|it| it.has_tag_name("Target")).collect();
        let titles: Vec<&str> = targets
            .iter()
            .filter_map(|it| it.attribute("title"))
            .collect();
        let is_chosen =
            |target: &&Node| !has_better(target.attribute("title").unwrap_or(""), &titles, kind);
        let chosen: Vec<Node> = targets.iter().filter(is_chosen).copied().collect();
        for target in &chosen {
            let name = target.attribute("title").unwrap_or(title);
            let is_only = chosen.len() == 1;
            // Such as "Debug", which says nothing about the program.
            let is_way = ["debug", "release", "default"].contains(&name.to_lowercase().as_str());
            let shown = if is_only || is_way { title } else { name };
            self.target(project, *target, name, title, shown);
        }
        for commands in project
            .descendants()
            .filter(|it| it.has_tag_name("ExtraCommands"))
        {
            if commands.children().any(|it| it.is_element()) {
                let line = line_of(commands);
                let words = t(
                    "The steps that this project runs before or after a build are left out. Tasks can do the same.",
                );
                self.found.warn(self.file, line, words.to_owned());
            }
        }
    }

    fn target(&mut self, project: Node, target: Node, title: &str, of: &str, shown: &str) {
        let kind = match option(target, "type").unwrap_or("1") {
            "0" | "1" | "5" => Kind::Program,
            "2" | "3" => Kind::Library,
            _ => return,
        };
        let mut part = Part {
            file: self.file.to_owned(),
            project: of.to_owned(),
            name: shown.to_owned(),
            kind,
            output: option(target, "output")
                .map_or(shown, options::base)
                .to_owned(),
            sources: Vec::new(),
            options: Vec::new(),
            links: Vec::new(),
            needs: Vec::new(),
        };
        if option(target, "type") == Some("0") && self.compiler.for_windows {
            part.links.push("-mwindows".to_owned());
        }
        for level in [project, target] {
            if let Some(compiler) = child(level, "Compiler") {
                self.add(compiler, title, of, "-I", &mut part.options);
            }
            if let Some(linker) = child(level, "Linker") {
                self.add(linker, title, of, "-L", &mut part.links);
            }
        }
        // It would take away what a debugger needs.
        part.links.retain(|link| link != "-s");
        for unit in project.children().filter(|it| it.has_tag_name("Unit")) {
            let Some(name) = unit.attribute("filename") else {
                continue;
            };
            let path = place(self.folder, name);
            let options = || unit.children().filter(|it| it.has_tag_name("Option"));
            let mut of_targets = options().filter_map(|it| it.attribute("target"));
            let is_in_all = options().all(|it| it.attribute("target").is_none());
            let is_left_out = option(unit, "compile") == Some("0")
                || option(unit, "link") == Some("0")
                || !(is_in_all || of_targets.any(|it| it == title));
            if !is_left_out && language::of_source(&path).is_some() {
                part.sources.push(path);
            }
        }
        self.found.parts.push(part);
    }

    /// The options, folders and libraries below an element.
    fn add(&mut self, node: Node, target: &str, project: &str, folder: &str, to: &mut Vec<String>) {
        for item in node.children().filter(|it| it.has_tag_name("Add")) {
            let Some(attribute) = item.attributes().next() else {
                continue;
            };
            let Some(value) = self.filled(attribute.value(), target, project) else {
                let words = t!(
                    "“{value}” is only known to Code::Blocks on the computer where it was set, so it is left out",
                    value = attribute.value()
                );
                self.found.warn(self.file, line_of(item), words);
                continue;
            };
            match attribute.name() {
                "option" => match options::answered(&value, self.folder) {
                    Ok(words) => to.extend(words),
                    Err(command) => {
                        let words = t!("“{command}” doesn't work on this computer", command);
                        self.found.warn(self.file, line_of(item), words);
                    }
                },
                "directory" => {
                    let path = place(self.folder, &value);
                    to.push(format!("{folder}{}", path.display()));
                }
                "library" => to.extend(options::link(&value, self.folder, self.compiler)),
                _ => {}
            }
        }
    }

    /// With the variables that a project always has. `None` if there is another one.
    fn filled(&self, value: &str, target: &str, project: &str) -> Option<String> {
        let mut text = value.to_owned();
        let folder = self.folder.to_string_lossy();
        for (name, value) in [
            ("PROJECT_DIR", format!("{folder}/")),
            ("PROJECTDIR", format!("{folder}/")),
            ("PROJECT_NAME", project.to_owned()),
            ("TARGET_NAME", target.to_owned()),
        ] {
            for form in [format!("$({name})"), format!("${{{name}}}")] {
                text = text.replace(&form, &value);
            }
        }
        let is_open = text.contains("$(") || text.contains("${") || text.contains("$#");
        (!is_open).then_some(text)
    }
}

fn line_of(node: Node) -> u32 {
    node.document().text_pos_at(node.range().start).row
}
