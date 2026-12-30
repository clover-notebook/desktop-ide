//! Why a library couldn't be built, out of thousands of lines.

use std::fs;
use std::io;
use std::path::PathBuf;

use clover_libraries::Problem;
use clover_words::t;

/// A log is rarely longer, and its end says the most.
const MOST_READ: usize = 200_000;

#[derive(Debug)]
pub struct Failure {
    pub problem: Problem,
    /// Everything that was said, for those who want to know.
    pub log: String,
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self {
            problem,
            log: String::new(),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Problem::Disk(error).into()
    }
}

impl Failure {
    /// `output` is what vcpkg said while it built `name`. It names files that say more.
    pub(crate) fn read(output: &str, name: &str) -> Self {
        let mut log = output.to_owned();
        let mut said = String::new();
        for path in output.lines().filter_map(named_log) {
            let text = fs::read(&path).unwrap_or_default();
            let text = String::from_utf8_lossy(&text[text.len().saturating_sub(MOST_READ)..]);
            if !text.trim().is_empty() && !log.contains(&format!("\n== {} ==\n", path.display())) {
                log.push_str(&format!("\n== {} ==\n{text}", path.display()));
                said.push_str(&text);
            }
        }
        Self {
            problem: explain(output, &said, name),
            log,
        }
    }
}

/// vcpkg lists them one in a line, with spaces before.
fn named_log(line: &str) -> Option<PathBuf> {
    // Some are written as for a terminal.
    let line = line.trim().replace("\\ ", " ");
    let path = PathBuf::from(line);
    let is_log = path.extension().is_some_and(|extension| extension == "log");
    (is_log && path.is_absolute() && path.is_file()).then_some(path)
}

fn explain(output: &str, logs: &str, name: &str) -> Problem {
    let failed = output.lines().find_map(|line| {
        let rest = line.strip_prefix("error: building ")?;
        rest.split(':').next()
    });
    let failed = failed.unwrap_or(name);
    if output.contains("curl operation failed") || output.contains("Download failed") {
        return Problem::NoLibrary(t!(
            "The files of {name} can't be downloaded. Check the connection and try again.",
            name = failed
        ));
    }
    if output.contains("is only supported on") {
        return Problem::NoLibrary(t!(
            "{name} doesn't work on this system, or not with this compiler.",
            name = failed
        ));
    }
    if output.contains("Paths with embedded space") {
        return Problem::NoLibrary(t!(
            "{name} can't be built in a folder with a space in its path. Choose another folder for downloads in Settings, then try again.",
            name = failed
        ));
    }
    // It says what to install on Linux and macOS.
    let missing = output.lines().find(|line| {
        let line = line.to_lowercase();
        line.contains("could not find") || line.contains("needs the following")
    });
    let is_error = |line: &&str| {
        let line = line.to_lowercase();
        let is_error = line.contains("error:") || line.contains("permission denied");
        // The last words of vcpkg only say that something went wrong.
        is_error && !line.contains("-werror") && !line.contains("failed with: build_failed")
    };
    let reason = logs.lines().find(is_error).or(missing);
    let reason = reason.or_else(|| output.lines().find(is_error));
    let reason = reason.map(str::trim).unwrap_or(t("no reason given"));
    let short: String = reason.chars().take(240).collect();
    Problem::NoLibrary(t!(
        "{name} can't be built with this compiler. Its first mistake: {reason}",
        name = failed,
        reason = short
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_first_mistake() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("install-ours-rel-out.log");
        fs::write(
            &log,
            "[1/2] cc a.c\na.c:3:1: error: unknown type name 'foo'\n",
        )
        .unwrap();
        let output = format!(
            "Building needy:ours@1...\nSee logs for more information:\n      {}\n\
             error: building needy:ours failed with: BUILD_FAILED\n",
            log.display()
        );
        let failure = Failure::read(&output, "app");
        let words = failure.problem.to_string();
        assert!(words.starts_with("needy can't be built"), "{words}");
        assert!(words.ends_with("a.c:3:1: error: unknown type name 'foo'"));
        assert!(failure.log.contains("[1/2] cc a.c"));
    }

    #[test]
    fn a_missing_connection_is_no_mistake_of_the_library() {
        let output = "error: curl operation failed with response code 403.\n\
                      error: building fmt:ours failed with: BUILD_FAILED\n";
        let words = Failure::read(output, "spdlog").problem.to_string();
        assert!(words.starts_with("The files of fmt can't be downloaded"));
    }
}
