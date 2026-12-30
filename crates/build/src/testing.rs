//! The tests of a project: which files have some, which programs run them and what the
//! project lists itself.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use clover_cmake::listed::Listed;
use clover_cmake::model::Configuration;
use clover_run::ending::Ending;
use clover_tests::find::{Found, Read, together};
use clover_tests::inputs::{self, Case};
use clover_tests::{Failure, Framework, Kind, Test};
use clover_toolchain::language;
use clover_words::t;

use crate::system::System;

/// Folders with the code of others, whose tests are their own business.
const OF_OTHERS: &[&str] = &[
    "_deps",
    "boost",
    "build",
    "catch2",
    "deps",
    "doctest",
    "extern",
    "external",
    "googletest",
    "node_modules",
    "subprojects",
    "third-party",
    "third_party",
    "thirdparty",
    "vcpkg_installed",
    "vendor",
];

/// Test frameworks that people put beside their own tests.
const FILES_OF_OTHERS: &[&str] = &[
    "catch.hpp",
    "catch_amalgamated.cpp",
    "catch_amalgamated.hpp",
    "doctest.h",
    "unity.c",
    "unity.h",
    "unity_internals.h",
];

/// More text than this isn't written by hand.
pub const MOST_BYTES: u64 = 4 * 1024 * 1024;

/// A program with tests, and which of them to run. `T` says what to build for it.
#[derive(Clone)]
pub struct Job<T> {
    pub target: T,
    pub framework: Framework,
    pub files: Vec<PathBuf>,
    /// Without it, all.
    pub chosen: Option<Vec<Test>>,
}

/// Whether someone who works on the project wrote this source file.
pub fn is_own_source(path: &Path, root: &Path) -> bool {
    language::of_source(path).is_some() && !is_of_others(path, root)
}

/// Whether a file came with a library or a build.
pub fn is_of_others(path: &Path, root: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if FILES_OF_OTHERS.contains(&name.as_ref()) {
        return true;
    }
    let inside = path.strip_prefix(root).unwrap_or(path);
    let mut folders = inside.parent().into_iter().flat_map(Path::components);
    folders.any(|folder| {
        let name = folder.as_os_str().to_string_lossy().to_lowercase();
        OF_OTHERS.contains(&name.as_str())
    })
}

/// The tests in the code of these files, and the inputs beside them.
pub fn found_in<'a>(
    read: Vec<(PathBuf, Read)>,
    sources: impl IntoIterator<Item = &'a PathBuf>,
) -> Vec<(PathBuf, Found)> {
    let mut found = together(read);
    found.extend(inputs::find(sources));
    found.sort_by(|(a, _), (b, _)| a.cmp(b));
    found
}

/// What to start for the inputs in these folders.
pub fn cases(folders: &[PathBuf], tests: &[Test]) -> Result<Vec<Case>, String> {
    let of_folder = folders.iter().flat_map(|folder| {
        let read = |test: &Test| Case::read(folder, &test.name, clover_project::arguments::split);
        tests.iter().map(read).collect::<Vec<_>>()
    });
    of_folder.collect()
}

/// Adds what a project of CMake or Meson lists, each test only once: those of a
/// framework are better known one by one from the code.
pub fn with_listed(
    mut found: Vec<(PathBuf, Found)>,
    system: System,
    configuration: &Configuration,
    root: &Path,
) -> Vec<(PathBuf, Found)> {
    let has_framework = |file: &PathBuf| {
        let mut known = found.iter();
        known.any(|(path, found)| path == file && found.framework != Framework::Plain)
    };
    let framework = match system {
        System::Meson => Framework::Meson,
        _ => Framework::CTest,
    };
    let mut listed: Vec<(PathBuf, Found)> = Vec::new();
    let mut started = HashSet::new();
    for test in &configuration.tests {
        let mut targets = configuration.targets.iter();
        let target = targets.find(|it| it.file.as_ref() == Some(&test.program));
        let sources = target.map_or(&[][..], |target| &target.sources);
        let is_ours = test.file.starts_with(root) && !is_of_others(&test.file, root);
        if !is_ours || sources.iter().any(has_framework) {
            continue;
        }
        started.extend(sources);
        let test_found = Test {
            suite: None,
            name: test.name.clone(),
            kind: Kind::Single,
            line: test.line,
        };
        match listed.iter_mut().find(|(path, _)| *path == test.file) {
            Some((_, found)) => found.tests.push(test_found),
            None => {
                let found = Found {
                    framework,
                    tests: vec![test_found],
                };
                listed.push((test.file.clone(), found));
            }
        }
    }
    found.retain(|(path, found)| found.framework != Framework::Plain || !started.contains(path));
    found.extend(listed);
    found.sort_by(|(a, _), (b, _)| a.cmp(b));
    found
}

/// What the project builds for a listed test. A test can also start something else.
pub fn program_of_listed(configuration: &Configuration, test: &Test) -> Option<String> {
    let listed = find_listed(&configuration.tests, test)?;
    let mut targets = configuration.targets.iter();
    let target = targets.find(|it| it.file.as_ref() == Some(&listed.program))?;
    Some(target.name.clone())
}

/// The one program that these listed tests start, or nothing if there are more.
pub fn only_program_of(configuration: &Configuration, tests: &[Test]) -> Option<String> {
    let mut names = tests
        .iter()
        .map(|test| program_of_listed(configuration, test));
    let first = names.next().flatten()?;
    names
        .all(|name| name.as_ref() == Some(&first))
        .then_some(first)
}

/// Tests in different folders can have the same name.
pub fn find_listed<'a>(listed: &'a [Listed], test: &Test) -> Option<&'a Listed> {
    let mut named = listed.iter().filter(|listed| listed.name == test.name);
    let first = named.clone().next();
    named.find(|listed| listed.line == test.line).or(first)
}

/// A file with the tests of it that are wanted. Without a list, all of them.
pub type Wanted = (PathBuf, Option<Vec<Test>>);

/// Puts the wanted tests of each file together to programs. `is_all` says that nobody
/// chose some of them. What the project lists comes last, as one job for all folders.
pub fn jobs<T: Clone + PartialEq>(
    found: &[(PathBuf, Found)],
    wanted: Vec<Wanted>,
    is_all: bool,
    target_of: impl Fn(&Path, &Found) -> T,
    target_of_listed: impl Fn(&[Test]) -> T,
) -> Vec<Job<T>> {
    let mut jobs: Vec<Job<T>> = Vec::new();
    let mut listed: Option<Job<T>> = None;
    for (file, tests) in wanted {
        let known = found.iter().find(|(path, _)| *path == file);
        let Some((_, found)) = known else { continue };
        let target = target_of(&file, found);
        let is_listed = found.framework.is_listed();
        // The project can also list tests that the panel leaves out.
        // All of a file aren't all of a program with several files.
        let is_chosen = !is_all || is_listed;
        let tests = is_chosen.then(|| tests.unwrap_or(found.tests.clone()));
        if is_listed {
            // It runs those of all folders at once.
            let job = listed.get_or_insert(Job {
                target: target.clone(),
                framework: found.framework,
                files: Vec::new(),
                chosen: Some(Vec::new()),
            });
            job.files.push(file);
            job.chosen
                .iter_mut()
                .zip(tests)
                .for_each(|(all, more)| all.extend(more));
            continue;
        }
        match jobs.iter_mut().find(|job| {
            job.target == target
                && job.framework == found.framework
                // Those of two folders can have the same names.
                && found.framework != Framework::Inputs
        }) {
            Some(job) => {
                job.files.push(file);
                job.chosen = job.chosen.take().zip(tests).map(|(mut all, more)| {
                    all.extend(more);
                    all
                });
            }
            None => jobs.push(Job {
                target,
                framework: found.framework,
                files: vec![file],
                chosen: tests,
            }),
        }
    }
    if let Some(mut job) = listed {
        job.target = target_of_listed(job.chosen.as_deref().unwrap_or_default());
        jobs.push(job);
    }
    for job in &mut jobs {
        if !job.framework.can_choose() {
            // It runs all of them, also those in its other files.
            job.chosen = None;
            let others = found.iter().filter(|(path, it)| {
                it.framework == job.framework && target_of(path, it) == job.target
            });
            job.files = others.map(|(path, _)| path.clone()).collect();
        }
    }
    jobs
}

/// The whole path of a file that a program names, which can be from another folder.
pub fn find_named(files: &[PathBuf], name: &str, place: &Path) -> String {
    if name.is_empty() {
        return String::new();
    }
    let path = place.join(name);
    let found = match path.is_file() {
        true => Some(&path),
        false => files.iter().find(|file| file.ends_with(name)),
    };
    found.map_or(name.to_owned(), |path| path.to_string_lossy().into_owned())
}

pub fn without_place(message: String) -> Failure {
    Failure {
        message,
        ..Failure::default()
    }
}

/// Why a program failed although none of its tests did.
pub fn explain(ending: &Ending, output: &str) -> Failure {
    let mut words = match ending.reason() {
        Some(reason) => format!("{}. {reason}", ending.title()),
        None => t!("{title}, although no test failed.", title = ending.title()),
    };
    let lines: Vec<_> = output.lines().filter(|line| !line.is_empty()).collect();
    for line in &lines[lines.len().saturating_sub(12)..] {
        words.push('\n');
        words.push_str(line);
    }
    without_place(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_the_code_of_others() {
        let root = Path::new("/home/vendor/project");
        let is_own = |name: &str| is_own_source(&root.join(name), root);
        assert!(is_own("tests/list_test.cpp"));
        assert!(!is_own("extern/googletest/test/a.cc"));
        assert!(!is_own("Vendor/a.c"));
        assert!(!is_own("tests/notes.md"));
        assert!(!is_own("tests/unity.c"));
    }
}
