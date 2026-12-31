//! Works with real repositories.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use clover_git::branches::Join;
use clover_git::joining::Pulled;
use clover_git::log::{Name, NameKind, Wanted};
use clover_git::program::{Access, Door, Problem, Repository, find};
use clover_git::status::{Change, Doing, Kind, Status};
use clover_git::submodules::State;
use clover_git::worktrees::Wanted as WantedBranch;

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
    find(Path::new("nowhere")).expect("the tests need Git")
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
    let commits = git.commits(&Wanted::default(), 0, 10).unwrap();
    assert_eq!(commits.len(), 4);
    assert_eq!(
        (commits[0].parents.len(), commits[0].author.as_str()),
        (2, "Ada")
    );
    assert_eq!(
        commits[0].names,
        [Name {
            words: "main".into(),
            kind: NameKind::Current
        }]
    );
    assert_eq!(
        git.commits(&Wanted::default(), 3, 10).unwrap()[0].subject,
        "First"
    );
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
fn shows_both_sides_of_a_conflict() {
    for (doing, style) in [(Doing::Merge, "merge"), (Doing::Rebase, "diff3")] {
        let place = Place::new();
        let git = &place.git;
        git.run(&["config", "merge.conflictStyle", style]).unwrap();
        let name = "src/été [1].c";
        place.write(name, "a\nb\nc\nd\ne\n");
        place.write("gone.c", "one\n");
        place.commit_all("First");
        git.run(&["branch", "-M", "main"]).unwrap();
        git.run(&["switch", "-q", "-c", "other"]).unwrap();
        place.write(name, "a\ntheirs\nc\nd\nmore\n");
        fs::remove_file(git.root.join("gone.c")).unwrap();
        place.commit_all("Theirs");
        git.run(&["switch", "-q", "main"]).unwrap();
        place.write(name, "a\nmine\nc\nd\ne\n");
        place.write("gone.c", "two\n");
        place.commit_all("Mine");
        git.run(&[doing.command(), "other"]).unwrap_err();
        // What someone wrote meanwhile isn't touched.
        let left = fs::read_to_string(git.root.join(name)).unwrap();
        place.write(name, "own\n");
        let status = place.status();
        let of = |name: &str| status.changes.iter().find(|it| it.name == name).unwrap();
        let sides = git.sides(of(name), status.doing).unwrap().unwrap();
        assert_eq!(sides.is_first_mine, doing == Doing::Merge);
        let (mine, theirs) = match sides.is_first_mine {
            true => (&sides.first, &sides.second),
            false => (&sides.second, &sides.first),
        };
        assert_eq!(mine, b"a\nmine\nc\nd\ne\n");
        assert_eq!(theirs, b"a\ntheirs\nc\nd\nmore\n");
        // The names after the marks are other ones.
        let plain = |text: &str| {
            let lines = text.lines().map(|line| match line.split_once(' ') {
                Some((mark, _)) if mark.len() == 7 => mark.to_owned(),
                _ => line.to_owned(),
            });
            lines.collect::<Vec<_>>()
        };
        let merged = String::from_utf8(sides.merged).unwrap();
        assert_eq!(plain(&merged), plain(&left));
        assert!(git.sides(of("gone.c"), status.doing).unwrap().is_none());
        let now = fs::read_to_string(git.root.join(name)).unwrap();
        assert_eq!(now, "own\n");
        assert_eq!(place.status().changes, status.changes);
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

/// A project that is one commit behind its server, which changed the files like this.
fn behind(before: &[(&str, &str)], there: &[(&str, &str)]) -> Place {
    let place = Place::new();
    for (name, text) in before {
        place.write(name, text);
    }
    place.commit_all("First");
    let git = &place.git;
    git.run(&["branch", "there"]).unwrap();
    git.run(&["switch", "-q", "there"]).unwrap();
    for (name, text) in there {
        place.write(name, text);
    }
    place.commit_all("From elsewhere");
    git.run(&["switch", "-q", "main"]).unwrap();
    git.run(&["branch", "-q", "--set-upstream-to=there"])
        .unwrap();
    place
}

#[test]
fn new_commits_join_open_changes_in_other_places() {
    let place = behind(
        &[("a.c", "1\n2\n3\n4\n5\n")],
        &[("a.c", "1\n2\n3\n4\nfive\n")],
    );
    // Something from earlier must never come back instead.
    place.write("a.c", "old\n");
    place.git.put_aside("Earlier").unwrap();
    let catch_up = || place.git.join_if_clear(&place.status(), Join::Forward, &GO);

    place.write("a.c", "one\n2\n3\n4\n5\n");
    assert_eq!(catch_up().unwrap(), Pulled::Done);
    let text = fs::read_to_string(place.git.root.join("a.c")).unwrap();
    assert_eq!(text, "one\n2\n3\n4\nfive\n");
    let status = place.status();
    assert_eq!((status.behind, status.changes.len()), (0, 1));
    assert_eq!(status.put_aside, 1);
}

#[test]
fn new_commits_wait_where_both_changed_the_same() {
    let there = [
        ("a.c", "theirs\n"),
        ("new.c", "their new one\n"),
        ("c.c", "c2\n"),
    ];
    let place = behind(&[("a.c", "a\n"), ("b.c", "b\n"), ("c.c", "c\n")], &there);
    let git = &place.git;
    place.write("a.c", "mine\n");
    place.write("b.c", "b mine\n");
    place.write("new.c", "my new one\n");
    let before = place.status();
    let Pulled::Clashes(clashes) = git.join_if_clear(&before, Join::Forward, &GO).unwrap() else {
        panic!("both changed a.c and new.c");
    };
    let names: Vec<_> = clashes.iter().map(|change| &change.name[..]).collect();
    assert_eq!(names, ["a.c", "new.c"]);
    assert_eq!(place.status(), before, "nothing happened yet");

    let conflict = git
        .join_with_changes(&before, Join::Forward, &GO)
        .unwrap_err();
    assert!(conflict.is_conflict(), "{conflict}");
    let status = place.status();
    assert_eq!(
        (status.behind, status.doing, status.put_aside),
        (0, None, 1)
    );
    let read = |name: &str| fs::read_to_string(git.root.join(name)).unwrap();
    assert_eq!(
        (read("b.c"), read("c.c")),
        ("b mine\n".into(), "c2\n".into())
    );
    for (name, mine, theirs) in [
        ("a.c", "mine\n", "theirs\n"),
        ("new.c", "my new one\n", "their new one\n"),
    ] {
        let change = status.changes.iter().find(|it| it.name == name).unwrap();
        assert!(change.is_conflict(), "{name}");
        let sides = git.sides(change, status.doing).unwrap().unwrap();
        assert!(!sides.is_first_mine);
        assert_eq!(String::from_utf8_lossy(&sides.second), mine);
        git.take(change, false, status.doing).unwrap();
        assert_eq!(read(name), theirs);
    }
    assert!(!place.status().has_conflicts());
}

#[test]
fn a_conflict_with_open_changes_is_known_as_one() {
    let place = behind(&[("a.c", "a\n")], &[("a.c", "theirs\n")]);
    place.write("a.c", "mine\n");
    let status = place.status();
    let pulled = place.git.join_with_changes(&status, Join::Forward, &GO);
    let conflict = pulled.unwrap_err();
    assert!(conflict.is_conflict(), "{conflict}");
    assert!(place.status().has_conflicts());
}

#[test]
fn new_commits_come_without_open_changes() {
    let place = behind(&[("a.c", "a\n")], &[("a.c", "theirs\n")]);
    place.write("a.c", "old\n");
    place.git.put_aside("Earlier").unwrap();
    let status = place.status();
    place
        .git
        .join_with_changes(&status, Join::Forward, &GO)
        .unwrap();
    assert_eq!((place.status().behind, place.status().put_aside), (0, 1));
    assert!(place.status().changes.is_empty());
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

    // Asking changes nothing here.
    let news = |place: &Place| place.git.newer_on_server(&place.status(), &GO).unwrap();
    assert_eq!(news(&place), other.status().unwrap().commit);
    assert_eq!((place.status().ahead, place.status().behind), (0, 0));

    place.git.fetch(&GO).unwrap();
    assert_eq!((place.status().ahead, place.status().behind), (0, 1));
    assert_eq!(news(&place), None, "it is here now");
    place.git.join(Join::Forward, &GO).unwrap();
    place.git.new_branch("only-here").unwrap();
    assert_eq!(news(&place), None, "a branch without a server");
    let branches = place.git.branches().unwrap();
    let main = branches.iter().find(|branch| branch.name == "main");
    place.git.switch(main.unwrap()).unwrap();
    assert!(place.git.root.join("b.c").is_file());

    // Now both sides go on.
    write(&other, "b.c", "b2\n");
    commit_all(&other, "Elsewhere again");
    other.push(&other.status().unwrap(), &GO).unwrap();
    place.write("a.c", "two\n");
    place.commit_all("Here");
    let problem = place.git.push(&place.status(), &GO).unwrap_err();
    assert!(problem.is_behind(), "{problem}");
    place.git.fetch(&GO).unwrap();
    assert!(place.git.join(Join::Forward, &GO).is_err());
    assert_eq!((place.status().ahead, place.status().behind), (1, 1));
    place.git.join(Join::Rebase, &GO).unwrap();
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
    assert!(Repository::around(&program(), place.folder.path()).is_none());
}

#[test]
fn works_with_earlier_commits() {
    let place = Place::new();
    let git = &place.git;
    let subjects = |wanted: Wanted| -> Vec<String> {
        let commits = git.commits(&wanted, 0, 10).unwrap();
        commits.into_iter().map(|commit| commit.subject).collect()
    };
    let words = |words: &str| Wanted {
        words: words.into(),
        ..Wanted::default()
    };
    place.write("a.c", "one\n");
    place.commit_all("First\n\nWith more words.");
    place.write("[b].c", "b\n");
    place.commit_all("Add b (part 1.)");
    fs::rename(git.root.join("a.c"), git.root.join("c.c")).unwrap();
    place.commit_all("Rename a");
    let made = git.commits(&Wanted::default(), 0, 10).unwrap();
    let (rename, add, first) = (&made[0], &made[1], &made[2]);

    assert_eq!(subjects(words("(PART 1.)")), ["Add b (part 1.)"]);
    assert_eq!(subjects(words("more words")), ["First"]);
    assert_eq!(subjects(words("ada")).len(), 3);
    assert_eq!(subjects(words(&first.id[..8])), ["First"]);
    assert_eq!(subjects(words("deadbeef")), [""; 0]);
    let of_file = |file: &str| Wanted {
        file: Some(file.into()),
        ..Wanted::default()
    };
    assert_eq!(subjects(of_file("c.c")), ["Rename a", "First"]);
    assert_eq!(subjects(of_file("[b].c")), ["Add b (part 1.)"]);

    let details = git.details(&first.id).unwrap();
    assert_eq!(details.message, "First\n\nWith more words.");
    assert_eq!(details.email, "ada@example.com");
    let touched = &git.details(&rename.id).unwrap().files[0];
    assert_eq!(touched.before.as_deref(), Some("a.c"));

    git.new_branch_at("older", &add.id).unwrap();
    assert!(git.root.join("a.c").exists());
    // In the same second, the same change on the same commit would get the same id.
    place.write("d.c", "d\n");
    place.commit_all("Add d");
    git.take_over(rename).unwrap();
    assert!(git.root.join("c.c").exists());
    // Nothing stays half done when the change is there already.
    let again = git.take_over(rename).unwrap_err().to_string();
    assert!(again.contains("already"), "{again}");
    assert_eq!(place.status().doing, None);
    let places = git.places().unwrap();
    git.undo_commit(add).unwrap();
    assert_ne!(git.places().unwrap(), places);
    assert!(!git.root.join("[b].c").exists());
    assert!(git.take_back(&add.id).is_err());
    let last = place.status().commit.unwrap();
    git.take_back(&last).unwrap();
    let status = place.status();
    assert_eq!(kinds(&status), [("[b].c", Some(Kind::Deleted), None)]);
    git.undo(&all(&status)).unwrap();

    git.new_tag("v1.0", &first.id).unwrap();
    assert!(git.new_tag("v1 0", &first.id).is_err());
    let every = Wanted {
        every_branch: true,
        ..Wanted::default()
    };
    let commits = git.commits(&every, 0, 10).unwrap();
    assert_eq!(commits.len(), 5);
    let last = commits.last().unwrap();
    assert_eq!(
        (last.names[0].words.as_str(), last.names[0].kind),
        ("v1.0", NameKind::Tag)
    );
    git.delete_tag("v1.0").unwrap();
    git.visit(&first.id).unwrap();
    assert_eq!(place.status().branch, None);
    assert_eq!(subjects(Wanted::default()), ["First"]);
    let here = git.commits(&Wanted::default(), 0, 1).unwrap();
    assert_eq!(here[0].names[0].kind, NameKind::Here);
}

#[test]
fn says_what_a_merge_brought() {
    let place = Place::new();
    let git = &place.git;
    let commit = |name: &str| {
        place.write(name, "text\n");
        place.commit_all(name);
        place.status().commit.unwrap()
    };
    let first = commit("first.c");
    git.new_branch("side").unwrap();
    commit("side.c");
    git.new_branch_at("other", &first).unwrap();
    commit("other.c");
    git.merge("side").unwrap();
    let merge = place.status().commit.unwrap();
    let files = git.details(&merge).unwrap().files;
    let names: Vec<_> = files.iter().map(|file| &file.name).collect();
    assert_eq!(names, ["side.c"]);

    // The file that an old commit made is another one now.
    place.write("side.c", "other text\n");
    place.commit_all("Change it");
    let commits = git.commits(&Wanted::default(), 0, 10).unwrap();
    let side = commits.iter().find(|it| it.subject == "side.c").unwrap();
    let problem = git.undo_commit(side).unwrap_err();
    assert!(problem.is_conflict(), "{problem}");
    assert_eq!(place.status().doing, Some(Doing::Revert));
}

#[test]
fn knows_who_wrote_a_line() {
    let place = Place::new();
    let git = &place.git;
    place.write("a.c", "first\n\tsecond\nthird\n");
    place.commit_all("Start");
    place.write("a.c", "first\nauthor Somebody\nthird\nfourth");
    place.commit_all("Change the middle");
    fs::rename(git.root.join("a.c"), git.root.join("ü b.c")).unwrap();
    place.commit_all("Rename");
    let commit = place.status().commit.unwrap();
    let origins = git.origins(&commit, "ü b.c").unwrap();
    let subjects = |lines: &[usize]| -> Vec<_> {
        let origins = lines.iter().map(|line| origins.of(*line).unwrap());
        origins.map(|origin| origin.subject.clone()).collect()
    };
    assert_eq!(
        subjects(&[0, 1, 2, 3]),
        ["Start", "Change the middle", "Start", "Change the middle"]
    );
    assert_eq!(origins.of(4), None);
    let origin = origins.of(0).unwrap();
    assert_eq!((origin.author.as_str(), origin.is_mine), ("Ada", true));
    assert_eq!(git.one_commit(&origin.commit).unwrap().subject, "Start");
}

#[test]
fn downloads_a_repository() {
    let place = Place::new();
    place.write("a.c", "int a;\n");
    place.commit_all("Start");
    let program = program();
    let address = format!(
        "file://{}",
        place.git.root.display().to_string().replace('\\', "/")
    );
    let elsewhere = tempfile::tempdir().unwrap();
    let folder = elsewhere.path().join("été neu/copy");
    let percent = Arc::<AtomicU8>::default();
    let get = |address: &str, stop| {
        Repository::download(&program, address, &folder, None, stop, &percent)
    };
    get(&address, &GO).unwrap();
    assert_eq!(percent.load(Ordering::Relaxed), 100);
    assert_eq!(
        fs::read_to_string(folder.join("a.c")).unwrap().trim(),
        "int a;"
    );
    let problem = get(&address, &GO).unwrap_err();
    assert!(problem.to_string().contains("already exists"), "{problem}");
    fs::remove_dir_all(&folder).unwrap();
    let stopped = AtomicBool::new(true);
    assert_eq!(get(&address, &stopped), Err(Problem::Stopped));
    assert!(!folder.exists());
}

struct Open(Access);

impl Door for Open {
    fn access(&self) -> Option<Access> {
        Some(self.0.clone())
    }
}

#[test]
fn gives_the_key_only_to_its_server() {
    let place = Place::new();
    let access = Access {
        server: "https://github.com".into(),
        name: "ada".into(),
        key: "it's \"secret\" $HOME".into(),
    };
    assert!(!format!("{access:?}").contains("secret"));
    let git = place.git.clone().with_door(Some(Arc::new(Open(access))));
    let ask = |host: &str| {
        // Git asks its helpers for the same things when it talks to a server.
        let address = format!("url=https://{host}");
        let alias = format!("alias.ask=!printf '%s\\n\\n' '{address}' | git credential fill");
        let answer = git.run_until(&["-c", &alias, "ask"], &GO);
        answer.map(|answer| String::from_utf8(answer).unwrap())
    };
    let answer = ask("github.com").unwrap();
    assert!(answer.contains("username=ada\n"), "{answer}");
    assert!(
        answer.contains("password=it's \"secret\" $HOME\n"),
        "{answer}"
    );
    assert!(ask("example.org").is_err());
}

#[test]
fn visits_pull_requests() {
    let place = Place::new();
    let folder = place.folder.path();
    place.write("a.c", "one\n");
    place.commit_all("First");
    let server = folder.join("server.git");
    let other = folder.join("other");
    for (from, to, bare) in [(&place.git.root, &server, true), (&server, &other, false)] {
        let mut clone = Command::new(program());
        clone.arg("clone").args(bare.then_some("--bare"));
        assert!(clone.arg(from).arg(to).output().unwrap().status.success());
    }
    place.git.add_remote(server.to_str().unwrap()).unwrap();
    let other = Repository::around(&program(), &other).unwrap();
    set_up(&other);
    let run = |arguments: &[&str]| {
        let mut git = Command::new(program());
        let done = git.args(arguments).current_dir(&other.root).output();
        assert!(done.unwrap().status.success());
    };

    // A branch of the same repository can get more commits from here.
    run(&["switch", "-c", "new/tails"]);
    write(&other, "a.c", "two\n");
    commit_all(&other, "Make tails\n\nThey were too short.");
    run(&["push", "origin", "new/tails", "HEAD:refs/pull/3/head"]);
    place
        .git
        .visit_branch_of("origin", "new/tails", &GO)
        .unwrap();
    let status = place.status();
    assert_eq!(status.branch.as_deref(), Some("new/tails"));
    assert_eq!(status.upstream.as_deref(), Some("origin/new/tails"));
    let messages = place.git.messages_since("main").unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].title, "Make tails");
    assert_eq!(messages[0].text, "They were too short.");

    // One from someone's copy gets a branch of its own.
    place.git.visit_pull("origin", 3, &GO).unwrap();
    assert_eq!(place.status().branch.as_deref(), Some("pull-3"));

    // New commits come with the next visit.
    write(&other, "a.c", "three\n");
    commit_all(&other, "Longer");
    run(&["push", "origin", "new/tails", "HEAD:refs/pull/3/head"]);
    let read = || fs::read_to_string(place.git.root.join("a.c")).unwrap();
    place.git.visit_pull("origin", 3, &GO).unwrap();
    assert_eq!(read(), "three\n");
    place
        .git
        .visit_branch_of("origin", "new/tails", &GO)
        .unwrap();
    assert_eq!(read(), "three\n");

    // But never over commits that were made here.
    place.write("a.c", "mine\n");
    place.commit_all("Mine");
    write(&other, "a.c", "four\n");
    commit_all(&other, "Again");
    run(&["push", "origin", "new/tails"]);
    place
        .git
        .visit_branch_of("origin", "new/tails", &GO)
        .unwrap();
    assert_eq!(read(), "mine\n");
}

#[test]
fn opens_a_second_branch_in_a_folder_of_its_own() {
    let place = Place::new();
    place.write("main.c", "int main(void) { return 0; }\n");
    place.commit_all("Start");
    place.write("main.c", "int main(void) { return 1; }\n");
    let git = &place.git;

    // The folder for temporary files is behind a link on a Mac, which Git follows.
    let real = |path: &Path| path.canonicalize().unwrap();
    let beside = |name: &str| real(&place.folder.path().join(name));

    let first = git.add_worktree(&WantedBranch::New("new/menu".into()));
    let first = first.unwrap();
    assert_eq!(real(&first), beside("project-new-menu"));
    // The open changes stay where they are.
    let there = Repository::around(&program(), &first).unwrap();
    assert_eq!(there.status().unwrap().changes, []);
    assert_eq!(place.status().changes.len(), 1);

    let known = git.worktrees().unwrap();
    let about = |index: usize| (known[index].is_main, known[index].is_here);
    assert_eq!(
        (known.len(), about(0), about(1)),
        (2, (true, true), (false, false))
    );
    assert_eq!(known[1].branch.as_deref(), Some("new/menu"));
    assert!(there.worktrees().unwrap()[1].is_here);

    // Also from there, a new one goes beside the main folder. Taken names are left.
    let second = there.add_worktree(&WantedBranch::New("new-menu".into()));
    let second = second.unwrap();
    assert_eq!(real(&second), beside("project-new-menu-2"));

    // Work that is in no commit is never lost.
    write(&there, "main.c", "int x;\n");
    assert!(git.remove_worktree(&first).unwrap_err().needs_a_commit());
    assert!(first.join("main.c").is_file());
    commit_all(&there, "Begin the menu");
    git.remove_worktree(&first).unwrap();
    assert!(!first.exists());

    // Its branch is still there and can get a folder again.
    let branches = git.branches().unwrap();
    let branch = branches
        .into_iter()
        .find(|branch| branch.name == "new/menu");
    let again = git.add_worktree(&WantedBranch::Known(branch.unwrap()));
    assert_eq!(
        fs::read_to_string(again.unwrap().join("main.c")).unwrap(),
        "int x;\n"
    );

    fs::remove_dir_all(&second).unwrap();
    assert!(git.worktrees().unwrap().iter().any(|folder| folder.is_gone));
    git.forget_lost_worktrees().unwrap();
    assert_eq!(git.worktrees().unwrap().len(), 2);
}

#[test]
fn follows_repositories_inside_of_this_one() {
    static STOP: AtomicBool = AtomicBool::new(false);
    let place = Place::new();
    let git = &place.git;
    place.write("main.c", "int main(void) { return 0; }\n");
    place.commit_all("Start");
    assert_eq!(git.submodules(&place.status()).unwrap(), []);

    // One that is there already is only noted, which needs no server.
    let name = "libs/little list";
    fs::create_dir_all(git.root.join(name)).unwrap();
    let inner = Repository::create(&program(), &git.root.join(name)).unwrap();
    set_up(&inner);
    write(&inner, "list.h", "int one;\n");
    commit_all(&inner, "One");
    git.add_submodule("https://example.com/list.git", name, &STOP)
        .unwrap();
    git.run(&["submodule", "absorbgitdirs"]).unwrap();
    place.commit_all("Add the list");

    let look = || {
        let found = git.submodules(&place.status()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, name);
        (found[0].state, found[0].has_changes)
    };
    assert_eq!(look(), (State::AsNoted, false));
    // A file in it is compared with the last commit of its own repository.
    let around = Repository::around(&program(), &inner.root).unwrap();
    assert_eq!(around.root, inner.root);
    let commit = around.last_commit().unwrap();
    assert_ne!(git.last_commit().unwrap(), commit);
    assert_eq!(around.file_at(&commit, "list.h").unwrap(), b"int one;\n");
    write(&inner, "list.h", "int two;\n");
    assert_eq!(look(), (State::AsNoted, true));
    commit_all(&inner, "Two");
    assert_eq!(look(), (State::Elsewhere, false));
    assert_eq!(git.submodule_news(name).unwrap(), ["> Two"]);

    // Its branch keeps the commit.
    git.bring_submodules(&[name], &STOP).unwrap();
    assert_eq!(look(), (State::AsNoted, false));
    assert_eq!(
        fs::read_to_string(git.root.join(name).join("list.h")).unwrap(),
        "int one;\n"
    );

    // Without a branch, a commit would be lost.
    let inner = Repository::around(&program(), &git.root.join(name)).unwrap();
    write(&inner, "list.h", "int three;\n");
    commit_all(&inner, "Three");
    let refused = git.bring_submodules(&[name], &STOP).unwrap_err();
    assert!(refused.to_string().contains("on no branch"), "{refused}");
    inner.new_branch("three").unwrap();
    git.bring_submodules(&[name], &STOP).unwrap();

    // Changes in no commit of its own that are in the way stay too.
    git.run(&["-C", name, "switch", "-q", "three"]).unwrap();
    write(&inner, "list.h", "int four;\n");
    assert!(git.bring_submodules(&[name], &STOP).is_err());
    assert_eq!(
        fs::read_to_string(inner.root.join("list.h")).unwrap(),
        "int four;\n"
    );
    inner
        .run(&["checkout", "-q", "HEAD", "--", "list.h"])
        .unwrap();

    // As after a download without it.
    git.run(&["submodule", "deinit", "-q", "-f", "--", name])
        .unwrap();
    assert_eq!(look().0, State::Missing);
    git.bring_submodules(&[name], &STOP).unwrap();
    assert_eq!(look(), (State::AsNoted, false));
}

/// Git refuses to remove such a folder at all, and its other way asks about nothing.
#[test]
fn removes_a_folder_with_submodules_only_if_nothing_is_lost() {
    static STOP: AtomicBool = AtomicBool::new(false);
    let place = Place::new();
    let git = &place.git;
    let server = place.folder.path().join("list");
    fs::create_dir(&server).unwrap();
    let server = Repository::create(&program(), &server).unwrap();
    set_up(&server);
    write(&server, "list.h", "int one;\n");
    commit_all(&server, "One");
    // Git doesn't download from a folder for a submodule unless it is allowed.
    let address = server.root.to_str().unwrap().replace('\\', "/");
    let clone = |git: &Repository| {
        let as_it_is = "core.autocrlf=false";
        git.run(&["-c", as_it_is, "clone", "-q", &address, "list"])
            .unwrap();
        let inner = Repository::around(&program(), &git.root.join("list")).unwrap();
        set_up(&inner);
        inner
    };
    clone(git);
    git.add_submodule("https://example.com/list.git", "list", &STOP)
        .unwrap();
    git.run(&["submodule", "absorbgitdirs"]).unwrap();
    place.commit_all("Add the list");

    let folder = git.add_worktree(&WantedBranch::New("menu".into())).unwrap();
    let there = Repository::around(&program(), &folder).unwrap();
    fs::remove_dir(folder.join("list")).unwrap();
    let inner = clone(&there);
    there.run(&["submodule", "absorbgitdirs"]).unwrap();
    assert_eq!(there.status().unwrap().changes, []);

    inner.new_branch("mine").unwrap();
    write(&inner, "list.h", "int two;\n");
    commit_all(&inner, "Two");
    inner.run(&["switch", "-q", "main"]).unwrap();
    let refused = git.remove_worktree(&folder).unwrap_err();
    assert!(refused.to_string().contains("on no server"), "{refused}");
    assert!(folder.join("list/list.h").is_file());

    inner.delete_branch("mine", true).unwrap();
    git.remove_worktree(&folder).unwrap();
    assert!(!folder.exists());
}

#[test]
fn tells_how_files_grew() {
    let place = Place::new();
    place.write("main.c", "1\n2\n3\n");
    place.commit_all("Start");
    fs::create_dir(place.folder.path().join("project/src")).unwrap();
    place.git.run(&["mv", "main.c", "src/début.c"]).unwrap();
    place.write("other.h", "1\n");
    place.commit_all("Move it");
    place.write("src/début.c", "1\n2\n3\n4\n5\n");
    place.commit_all("Write more");
    let files = [("src/début.c".to_owned(), 5), ("other.h".to_owned(), 1)];
    let growth = place.git.growth(&files, 100).unwrap();
    let subjects: Vec<_> = growth.moments.iter().map(|it| &*it.subject).collect();
    assert_eq!(subjects, ["Start", "Move it", "Write more"]);
    let lines = |file| (0..3).map(|at| growth.lines(file, at)).collect::<Vec<_>>();
    assert_eq!(lines(0), [3, 3, 5]);
    assert_eq!(lines(1), [0, 1, 1]);
}
