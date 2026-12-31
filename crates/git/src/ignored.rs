//! What Git leaves out of a repository, such as what a build made.

use std::collections::HashSet;
use std::path::Path;

use crate::program::{Problem, Repository};

impl Repository {
    /// The files and whole folders below `folder` that Git ignores, as paths from there.
    /// It may be asked before anyone trusts the repository: this command starts none of the
    /// programs that a repository can name, except the one that watches files, which is off.
    pub fn ignored(&self, folder: &Path) -> Result<HashSet<String>, Problem> {
        let asked =
            "-c core.fsmonitor=false ls-files -z --others --ignored --exclude-standard --directory";
        let answer = self.run(&asked.split(' ').collect::<Vec<_>>())?;
        let inside = self.name_of(folder).unwrap_or_default();
        let inside = match inside.is_empty() {
            true => String::new(),
            false => inside + "/",
        };
        let answer = String::from_utf8_lossy(&answer);
        let paths = answer.split('\0').filter_map(|path| {
            let path = path.strip_prefix(&inside)?.trim_end_matches('/');
            (!path.is_empty()).then(|| path.to_owned())
        });
        Ok(paths.collect())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::program::find;

    use super::*;

    #[test]
    fn finds_what_is_ignored_without_starting_anything() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("été 1");
        fs::create_dir_all(root.join("app/build")).unwrap();
        fs::create_dir_all(root.join("app/src")).unwrap();
        let git = Repository::create(&find(Path::new("")).unwrap(), &root).unwrap();
        fs::write(root.join(".gitignore"), "build/\n*.log\n").unwrap();
        for name in ["app/build/a.o", "app/src/main.c", "app/ü.log", "top.log"] {
            fs::write(root.join(name), "").unwrap();
        }
        // What someone else's repository could try.
        let mark = root.join("started");
        let watcher = format!("touch '{}'", mark.display());
        git.run(&["config", "core.fsmonitor", &watcher]).unwrap();
        let of = |names: &[&str]| {
            names
                .iter()
                .map(|&it| it.to_owned())
                .collect::<HashSet<_>>()
        };
        let all = git.ignored(&root).unwrap();
        assert_eq!(all, of(&["app/build", "app/ü.log", "top.log"]));
        let inside = git.ignored(&root.join("app")).unwrap();
        assert_eq!(inside, of(&["build", "ü.log"]));
        assert!(!mark.exists());
    }
}
