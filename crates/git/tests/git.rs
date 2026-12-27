//! Works with real repositories.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_git::branches::Join;
use clover_git::program::{Problem, Repository, find};
use clover_git::status::{Change, Doing, Kind, Status};

static GO: AtomicBool = AtomicBool::new(false);

/// A repository in a folder that is hard to write, away from the settings of the
/// person who runs the tests.
struct Place {
    folder: tempfile::TempDir,
    git: Repository,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::Builder::new()
            .prefix("été [a] ")
            .tempdir()
            .unwrap();
        let root = folder.path().join("project");
        fs::create_dir(&root).unwrap();
        let git = Repository::create(&program(), &root).unwrap();
        let place = Self { folder, git };
        set_up(&place.git);
        place
    }

    fn write(&self, name: &str, text: &str) {
        write(&self.git, name, text);
    }

    fn status(&self) -> Status {
        self.git.status().unwrap()
    }

    fn commit_all(&self, message: &str) {
        commit_all(&self.git, message);
    }
}

fn program() -> std::path::PathBuf {
    find().expect("the tests need Git")
}

fn set_up(git: &Repository) {
    for (name, value) in [
        ("user.name", "Ada"),
        ("user.email", "ada@example.com"),
        ("commit.gpgSign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git.run(&["config", name, value]).unwrap();
    }
}

fn write(git: &Repository, name: &str, text: &str) {
    let path = git.root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn commit_all(git: &Repository, message: &str) {
    let changes = git.status().unwrap().changes;
    git.choose(&changes.iter().collect::<Vec<_>>()).unwrap();
    git.commit(message, false).unwrap();
}

fn kinds(status: &Status) -> Vec<(&str, Option<Kind>, Option<Kind>)> {
    let changes = status.changes.iter();
    changes
        .map(|change| (change.name.as_str(), change.chosen, change.open))
        .collect()
}

fn all(status: &Status) -> Vec<&Change> {
    status.changes.iter().collect()
}

#[test]
fn reads_what_changed() {
    let place = Place::new();
    let status = place.status();
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert_eq!((status.commit, status.changes.len()), (None, 0));
    place.write("src/main.c", "int main(void) {\n    return 0;\n}\n");
    place.write("été [x].h", "#pragma once\n");
    place.write("old.c", "a\nb\nc\nd\ne\nf\n");
    place.write("gone.c", "gone\n");
    // Nothing was committed yet, which is a case of its own for Git.
    let status = place.status();
    place.git.choose(&all(&status)).unwrap();
    assert!(place.status().has_chosen());
    place.git.leave_out(&all(&place.status())).unwrap();
    assert!(!place.status().has_chosen());
    place.commit_all("First\n\nWith é and a second part.");
    assert_eq!(place.status().changes, []);
    assert_eq!(
        place.git.last_message().unwrap(),
        "First\n\nWith é and a second part."
    );

    place.write("src/main.c", "int main(void) {\n    return 1;\n}\n");
    place.write("new file.c", "new\n");
    fs::remove_file(place.git.root.join("gone.c")).unwrap();
    fs::rename(place.git.root.join("old.c"), place.git.root.join("name.c")).unwrap();
    let status = place.status();
    let of = |name: &str| {
        status
            .changes
            .iter()
            .find(|change| change.name == name)
            .unwrap()
    };
    place
        .git
        .choose(&[of("name.c"), of("old.c"), of("src/main.c")])
        .unwrap();
    place.write("src/main.c", "int main(void) {\n    return 2;\n}\n");
    let status = place.status();
    assert_eq!(
        kinds(&status),
        [
            ("gone.c", None, Some(Kind::Deleted)),
            ("name.c", Some(Kind::Renamed), None),
            ("new file.c", None, Some(Kind::New)),
            ("src/main.c", Some(Kind::Changed), Some(Kind::Changed)),
        ]
    );
    let renamed = &status.changes[1];
    assert_eq!(renamed.committed_name(), Some("old.c"));
    assert_eq!(place.git.name_of(&renamed.path).as_deref(), Some("name.c"));
    assert_eq!(
        place.git.file_at("HEAD", "old.c").unwrap(),
        b"a\nb\nc\nd\ne\nf\n"
    );
    assert!(
        place
            .git
            .file_at("", "src/main.c")
            .unwrap()
            .ends_with(b"return 1;\n}\n")
    );
}

#[test]
fn undoes_changes_but_keeps_new_files() {
    let place = Place::new();
    place.write("a.c", "a\n");
    place.write("b [2].c", "b\n");
    place.write("b 2.c", "b2\n");
    place.commit_all("First");
    place.write("a.c", "changed\n");
    place.write("b [2].c", "changed\n");
    place.write("b 2.c", "changed\n");
    place.write("new.c", "new\n");
    fs::rename(place.git.root.join("a.c"), place.git.root.join("c.c")).unwrap();
    let status = place.status();
    let named = status
        .changes
        .iter()
        .find(|change| change.name == "b [2].c")
        .unwrap();
    place.git.undo(&[named]).unwrap();
    let read = |name: &str| fs::read_to_string(place.git.root.join(name)).unwrap();
    // This is a name, and not a pattern that fits "b 2.c".
    assert_eq!(
        (read("b [2].c"), read("b 2.c")),
        ("b\n".into(), "changed\n".into())
    );
    place.git.choose(&all(&place.status())).unwrap();
    place.git.undo(&all(&place.status())).unwrap();
    assert_eq!((read("a.c"), read("new.c")), ("a\n".into(), "new\n".into()));
}

#[test]
fn works_with_branches_and_conflicts() {
    let place = Place::new();
    let git = &place.git;
    place.write("a.c", "one\n");
    place.commit_all("First");
    assert!(matches!(
        git.new_branch("two words"),
        Err(Problem::Refused(_))
    ));
    assert!(git.new_branch("--orphan").is_err());
    git.new_branch("feature/one").unwrap();
    place.write("a.c", "two\n");
    place.commit_all("Second");
    let branches = git.branches().unwrap();
    assert_eq!(
        (branches[0].name.as_str(), branches[0].is_current),
        ("feature/one", true)
    );
    git.switch(&branches[1]).unwrap();
    assert_eq!(place.status().branch.as_deref(), Some("main"));
    place.write("a.c", "three\n");
    // Git keeps changes that switching would write over.
    let problem = git.switch(&branches[0]).unwrap_err();
    assert!(problem.needs_a_commit(), "{problem}");
    place.commit_all("Third");
    let kept = git.delete_branch("feature/one", false).unwrap_err();
    assert!(kept.would_lose_commits(), "{kept}");
    let conflict = git.merge("feature/one").unwrap_err();
    assert!(conflict.is_conflict(), "{conflict}");
    let status = place.status();
    assert_eq!(
        (status.doing, status.has_conflicts()),
        (Some(Doing::Merge), true)
    );
    assert!(git.prepared_message().unwrap().starts_with("Merge branch"));
    git.give_up(Doing::Merge).unwrap();
    assert_eq!(
        (place.status().doing, place.status().changes.len()),
        (None, 0)
    );
    assert!(git.merge("feature/one").is_err());
    place.write("a.c", "both\n");
    git.choose(&all(&place.status())).unwrap();
    git.go_on(Doing::Merge).unwrap();
    let commits = git.commits(0, 10, None).unwrap();
    assert_eq!(commits.len(), 4);
    assert_eq!(
        (commits[0].parents.len(), commits[0].author.as_str()),
        (2, "Ada")
    );
    assert_eq!(commits[0].names, ["main"]);
    assert_eq!(git.commits(3, 10, None).unwrap()[0].subject, "First");
    let touched = git.touched(&commits[3].id).unwrap();
    assert_eq!(
        (touched[0].name.as_str(), touched[0].kind),
        ("a.c", Kind::Added)
    );
    git.delete_branch("feature/one", false).unwrap();
}

#[test]
fn solves_a_conflict_with_one_side() {
    // The same in a merge and in a rebase, where Git calls the sides the other
    // way round.
    for doing in [Doing::Merge, Doing::Rebase] {
        for mine in [true, false] {
            let place = Place::new();
            let git = &place.git;
            place.write("both.c", "start\n");
            place.write("gone.c", "start\n");
            place.commit_all("First");
            git.new_branch("other").unwrap();
            place.write("both.c", "theirs\n");
            place.write("gone.c", "theirs\n");
            place.commit_all("Theirs");
            git.run(&["switch", "-q", "main"]).unwrap();
            place.write("both.c", "mine\n");
            fs::remove_file(git.root.join("gone.c")).unwrap();
            place.commit_all("Mine");
            let joined = git.run(&[doing.command(), "other"]).unwrap_err();
            assert!(joined.is_conflict(), "{joined}");
            let status = place.status();
            assert_eq!(status.doing, Some(doing));
            assert_eq!(
                status.changes.iter().filter(|it| it.is_conflict()).count(),
                2
            );
            for change in &status.changes {
                git.take(change, mine, status.doing).unwrap();
            }
            assert!(!place.status().has_conflicts());
            git.go_on(doing).unwrap();
            assert_eq!(place.status().doing, None);
            let text = fs::read_to_string(git.root.join("both.c")).unwrap();
            assert_eq!(text, if mine { "mine\n" } else { "theirs\n" });
            assert_eq!(git.root.join("gone.c").exists(), !mine);
        }
    }
}

#[test]
fn counts_lines() {
    let place = Place::new();
    place.write("a.c", "1\n2\n3\n");
    let status = place.status();
    assert_eq!(place.git.count_lines(&status)["a.c"], (3, 0));
    place.commit_all("First");
    place.write("a.c", "1\n3\n4\n5\n");
    place.write("é.c", "1\nno end");
    place.write("picture.png", "\0\0");
    let lines = place.git.count_lines(&place.status());
    assert_eq!((lines["a.c"], lines["é.c"]), ((2, 1), (2, 0)));
    assert!(!lines.contains_key("picture.png"));
}

#[test]
fn puts_changes_aside() {
    let place = Place::new();
    place.write("a.c", "one\n");
    place.commit_all("First");
    place.write("a.c", "two\n");
    place.write("new.c", "new\n");
    place.git.put_aside("for later").unwrap();
    let status = place.status();
    assert_eq!((status.put_aside, status.changes.len()), (1, 0));
    assert!(place.git.aside().unwrap()[0].ends_with("for later"));
    place.git.bring_back(0).unwrap();
    assert_eq!(
        (place.status().put_aside, place.status().changes.len()),
        (0, 2)
    );
}

#[test]
fn talks_to_a_server() {
    let place = Place::new();
    let server = place.folder.path().join("server.git");
    let folder = place.folder.path();
    let make = |arguments: &[&Path]| {
        let done = Command::new(program())
            .arg("clone")
            .args(arguments)
            .current_dir(folder)
            .output();
        assert!(done.unwrap().status.success());
    };
    place.write("a.c", "one\n");
    place.commit_all("First");
    let problem = place.git.push(&place.status(), &GO).unwrap_err();
    assert!(problem.to_string().contains("no server"), "{problem}");
    make(&[Path::new("--bare"), &place.git.root, &server]);
    place.git.add_remote(server.to_str().unwrap()).unwrap();
    assert!(!place.status().is_sent());
    place.git.push(&place.status(), &GO).unwrap();
    assert_eq!(place.status().upstream.as_deref(), Some("origin/main"));
    assert!(place.status().is_sent());

    let other = folder.join("other");
    make(&[&server, &other]);
    let other = Repository::around(&program(), &other).unwrap();
    set_up(&other);
    write(&other, "b.c", "b\n");
    commit_all(&other, "From elsewhere");
    other.push(&other.status().unwrap(), &GO).unwrap();

    place.git.fetch(&GO).unwrap();
    assert_eq!((place.status().ahead, place.status().behind), (0, 1));
    place.git.pull(Join::Forward, &GO).unwrap();
    assert!(place.git.root.join("b.c").is_file());

    // Now both sides go on.
    write(&other, "b.c", "b2\n");
    commit_all(&other, "Elsewhere again");
    other.push(&other.status().unwrap(), &GO).unwrap();
    place.write("a.c", "two\n");
    place.commit_all("Here");
    let problem = place.git.push(&place.status(), &GO).unwrap_err();
    assert!(problem.is_behind(), "{problem}");
    assert!(place.git.pull(Join::Forward, &GO).is_err());
    assert_eq!((place.status().ahead, place.status().behind), (1, 1));
    place.git.pull(Join::Rebase, &GO).unwrap();
    place.git.push(&place.status(), &GO).unwrap();
    assert_eq!((place.status().ahead, place.status().behind), (0, 0));

    other.new_branch("side").unwrap();
    other.push(&other.status().unwrap(), &GO).unwrap();
    place.git.fetch(&GO).unwrap();
    let branches = place.git.branches().unwrap();
    let side = branches
        .iter()
        .find(|branch| branch.is_remote && branch.name.ends_with("side"));
    place.git.switch(side.unwrap()).unwrap();
    assert_eq!(place.status().upstream.as_deref(), Some("origin/side"));
}

#[test]
fn finds_the_repository_around_a_folder() {
    let place = Place::new();
    place.write("src/deep/a.c", "a\n");
    let inside = place.git.root.join("src/deep");
    let found = Repository::around(&program(), &inside).unwrap();
    // Written as the folder that was opened, also behind a link.
    assert_eq!(found.root, place.git.root);
    assert!(inside.starts_with(&found.root));
    assert!(found.data.join("HEAD").is_file());
    assert_eq!(Repository::around(&program(), place.folder.path()), None);
}
