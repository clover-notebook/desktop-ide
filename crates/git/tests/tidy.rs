//! Puts real commits in another order.

use std::fs;
use std::path::Path;

use clover_git::log::{Commit, Wanted};
use clover_git::program::{Problem, Repository, find};
use clover_git::tidy::Step;

struct Place {
    _folder: tempfile::TempDir,
    git: Repository,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::Builder::new().prefix("été [a] ").tempdir();
        let folder = folder.unwrap();
        let root = folder.path().join("project");
        fs::create_dir(&root).unwrap();
        let program = find(Path::new("nowhere")).expect("the tests need Git");
        let git = Repository::create(&program, &root).unwrap();
        for (name, value) in [
            ("user.name", "Ada"),
            ("user.email", "ada@example.com"),
            ("commit.gpgSign", "false"),
            ("core.autocrlf", "false"),
        ] {
            git.run(&["config", name, value]).unwrap();
        }
        let _folder = folder;
        Self { _folder, git }
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.git.root.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.git.root.join(name)).unwrap()
    }

    fn commit(&self, name: &str, text: &str, message: &str) {
        self.write(name, text);
        self.git.run(&["add", "--", name]).unwrap();
        self.git.commit(message, false).unwrap();
    }

    fn own(&self) -> Vec<Commit> {
        self.git.own_commits().unwrap()
    }

    fn subjects(&self) -> Vec<String> {
        let commits = self.git.commits(&Wanted::default(), 0, 20).unwrap();
        commits.into_iter().map(|commit| commit.subject).collect()
    }
}

fn step(own: &[Commit], subjects: &[&str], message: Option<&str>) -> Step {
    let find = |subject: &&str| {
        let commit = own.iter().find(|commit| commit.subject == **subject);
        commit.unwrap().id.clone()
    };
    Step {
        commits: subjects.iter().map(find).collect(),
        message: message.map(str::to_owned),
    }
}

/// Four commits, of which the fourth corrects the second.
fn four() -> Place {
    let place = Place::new();
    place.commit(
        "main.c",
        "one\ntwo\nthree\nfour\nfive\nsix\nseven\n",
        "Start",
    );
    place.commit("a.c", "int a = 1;\n", "Add a");
    place.commit("été.c", "int b;\n", "Add b");
    place.commit("a.c", "int a = 2;\n", "Correct a");
    place
}

#[test]
fn joins_and_changes_the_order_and_keeps_the_files() {
    let place = four();
    let own = place.own();
    assert_eq!(own.len(), 4);
    // Chosen for the next commit, and not even that.
    place.write("été.c", "int b = 5;\n");
    place.git.run(&["add", "--", "été.c"]).unwrap();
    place.write("main.c", "mine\n");
    let steps = [
        step(&own, &["Start"], None),
        step(
            &own,
            &["Add a", "Correct a"],
            Some("Add a\n\nWith the right number."),
        ),
        step(&own, &["Add b"], None),
    ];
    let tidied = place.git.plan_tidy(&own, &steps).unwrap();
    assert!(tidied.keeps_files && tidied.changes_something());
    // Nothing happened yet.
    assert_eq!(place.subjects()[0], "Correct a");
    let status = place.git.text(&["status", "--porcelain"]).unwrap();
    place.git.use_tidied(&tidied).unwrap();
    assert_eq!(place.subjects(), ["Add b", "Add a", "Start"]);
    assert_eq!(place.git.text(&["status", "--porcelain"]).unwrap(), status);
    assert_eq!(place.read("main.c"), "mine\n");
    let middle = place.own()[1].clone();
    let details = place.git.details(&middle.id).unwrap();
    assert_eq!(details.message, "Add a\n\nWith the right number.");
    assert_eq!(details.files.len(), 1);
    // The first one didn't change, so it is the same commit still.
    assert_eq!(place.own()[2].id, own[3].id);
    // And back.
    place.git.use_tidied(&tidied.undone()).unwrap();
    assert_eq!(place.own(), own);
    let left = fs::read_dir(&place.git.data).unwrap().flatten();
    let is_ours = |name: &str| name.starts_with("clover-");
    assert!(
        !left
            .into_iter()
            .any(|entry| is_ours(&entry.file_name().to_string_lossy()))
    );
}

#[test]
fn keeps_the_author_and_the_time() {
    let place = Place::new();
    place.commit("a.c", "a\n", "One");
    place.write("b.c", "b\n");
    place.git.run(&["add", "b.c"]).unwrap();
    let by = "--author=Zoë <zoe@example.com>";
    place
        .git
        .run(&[
            "commit",
            "-q",
            by,
            "--date=2001-02-03T04:05:06+01:00",
            "-m",
            "Two",
        ])
        .unwrap();
    let own = place.own();
    let steps = [step(&own, &["Two"], None), step(&own, &["One"], None)];
    let tidied = place.git.plan_tidy(&own, &steps).unwrap();
    place.git.use_tidied(&tidied).unwrap();
    assert_eq!(place.subjects(), ["One", "Two"]);
    let facts = place
        .git
        .text(&["log", "-1", "--format=%an %ae %aI", "HEAD~1"])
        .unwrap();
    assert_eq!(facts, "Zoë zoe@example.com 2001-02-03T04:05:06+01:00");
}

#[test]
fn leaves_one_out_unless_it_is_needed() {
    let place = four();
    let own = place.own();
    // The last one changes a line that this one writes.
    let steps = ["Start", "Add b", "Correct a"].map(|subject| step(&own, &[subject], None));
    let Err(Problem::Refused(why)) = place.git.plan_tidy(&own, &steps) else {
        panic!("this can't work");
    };
    assert!(why.contains("Correct a"), "{why}");
    let steps = ["Start", "Add a", "Correct a"].map(|subject| step(&own, &[subject], None));
    let tidied = place.git.plan_tidy(&own, &steps).unwrap();
    assert!(!tidied.keeps_files);
    // A change that would be lost is in the way.
    place.write("été.c", "int b = 7;\n");
    assert!(place.git.use_tidied(&tidied).is_err());
    assert_eq!(place.read("été.c"), "int b = 7;\n");
    assert_eq!(place.own(), own);
    place.write("été.c", "int b;\n");
    place.write("main.c", "mine\n");
    place.git.use_tidied(&tidied).unwrap();
    assert!(!place.git.root.join("été.c").exists());
    assert_eq!(place.read("main.c"), "mine\n");
    assert_eq!(place.subjects(), ["Correct a", "Add a", "Start"]);
}

#[test]
fn leaves_what_a_server_has() {
    let place = four();
    let server = place.git.root.parent().unwrap().join("server");
    place
        .git
        .run(&["clone", "-q", "--bare", ".", &server.to_string_lossy()])
        .unwrap();
    place
        .git
        .run(&["remote", "add", "origin", &server.to_string_lossy()])
        .unwrap();
    place
        .git
        .run(&["push", "-q", "-u", "origin", "main"])
        .unwrap();
    assert!(place.own().is_empty());
    place.commit("c.c", "c\n", "Add c");
    place.commit("d.c", "d\n", "Add d");
    let own = place.own();
    assert_eq!(own.len(), 2);
    // Someone made one more meanwhile.
    let steps = [step(&own, &["Add d"], None), step(&own, &["Add c"], None)];
    let tidied = place.git.plan_tidy(&own, &steps).unwrap();
    place.commit("e.c", "e\n", "Add e");
    assert!(place.git.use_tidied(&tidied).is_err());
    assert_eq!(place.own().len(), 3);
    // A merge ends the list.
    place
        .git
        .run(&["checkout", "-q", "-b", "other", "HEAD~1"])
        .unwrap();
    place.commit("f.c", "f\n", "Add f");
    place.git.run(&["checkout", "-q", "main"]).unwrap();
    place
        .git
        .run(&["merge", "-q", "--no-edit", "other"])
        .unwrap();
    assert!(place.own().is_empty());
    place.commit("g.c", "g\n", "Add g");
    assert_eq!(place.own().len(), 1);
}

#[test]
fn pictures_and_changes_far_apart_come_through() {
    let place = Place::new();
    let lines: Vec<String> = (0..60).map(|line| format!("line {line}\r\n")).collect();
    place.commit("long.txt", &lines.concat(), "Start");
    let mut top = lines.clone();
    top[2] = "top  \r\n".into();
    place.commit("long.txt", &top.concat(), "Change the top");
    let mut both = top.clone();
    both[50] = "bottom".into();
    place.commit("long.txt", &both.concat(), "Change the bottom");
    fs::write(place.git.root.join("a.png"), [0u8, 159, 146, 150, 0, 1]).unwrap();
    place.git.run(&["add", "a.png"]).unwrap();
    place.git.commit("Add a picture", false).unwrap();
    let own = place.own();
    let order = [
        "Start",
        "Add a picture",
        "Change the bottom",
        "Change the top",
    ];
    let steps = order.map(|subject| step(&own, &[subject], None));
    let tidied = place.git.plan_tidy(&own, &steps).unwrap();
    assert!(tidied.keeps_files);
    place.git.use_tidied(&tidied).unwrap();
    assert_eq!(place.git.text(&["status", "--porcelain"]).unwrap(), "");
    // The very first one can go too, when nothing needs it.
    let own = place.own();
    let only = [step(&own, &["Add a picture"], None)];
    let tidied = place.git.plan_tidy(&own, &only).unwrap();
    place.git.use_tidied(&tidied).unwrap();
    assert_eq!(place.subjects(), ["Add a picture"]);
    assert!(place.git.plan_tidy(&place.own(), &[]).is_err());
}
