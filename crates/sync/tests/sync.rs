//! Two computers that share a repository.

mod pretended;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clover_github::branch::Trouble;
use clover_github::web::{Key, Server};
use clover_sync::run::{Memory, Report, Syncer};
use clover_sync::settings::Shared;
use clover_sync::state::{State, Synced};
use clover_workspace::history::History;
use pretended::Repository;
use tempfile::TempDir;

struct Computer {
    server: Server,
    home: TempDir,
    state: State,
    memory: Memory,
}

impl Computer {
    fn new(server: &Server) -> Self {
        Self {
            server: server.clone(),
            home: TempDir::with_prefix("mon été ").unwrap(),
            state: State::default(),
            memory: Memory::default(),
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        self.home.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.at(path)).ok()
    }

    /// Shares a folder that is here, or gets one with this id.
    fn share(&mut self, name: &str, id: &str) {
        let folder = self.at(name);
        fs::create_dir_all(&folder).unwrap();
        self.state.folders.push(Synced {
            folder,
            id: id.into(),
            name: name.into(),
            ..Synced::default()
        });
    }

    fn try_sync(&mut self) -> Result<Report, Trouble> {
        let history = History::new(self.at("history"));
        let settings = [Shared {
            name: "settings.json",
            path: self.at("settings.json"),
            depth: 2,
            own: &["build.compiler"],
        }];
        let syncer = Syncer {
            server: &self.server,
            key: &Key::new("secret"),
            repository: "ada/clover-workspaces",
            history: &history,
            settings: &settings,
        };
        syncer.sync(&mut self.state, &mut self.memory)
    }

    fn sync(&mut self) -> Report {
        let report = self.try_sync().unwrap();
        assert_eq!(report.problems, []);
        report
    }

    fn versions(&self, path: &str) -> usize {
        let history = History::new(self.at("history"));
        history.versions(&self.at(path)).len()
    }
}

fn two() -> (Computer, Computer, Arc<Mutex<Repository>>) {
    let (server, repository) = pretended::start();
    let mut first = Computer::new(&server);
    first.write("Game/main.c", "int main;");
    first.write("Game/src/list.c", "list");
    first.write("Game/build/main.o", "made by a tool");
    fs::create_dir_all(first.at("Game/art/new")).unwrap();
    fs::write(first.at("Game/face.png"), [0x89, 0, 0xff]).unwrap();
    first.share("Game", "");
    first.sync();
    let mut second = Computer::new(&server);
    let others = second.sync().others;
    assert_eq!((others.len(), others[0].files), (1, 3));
    second.share("Game", &others[0].id.clone());
    second.sync();
    (first, second, repository)
}

#[test]
fn a_folder_goes_to_another_computer() {
    let (mut first, mut second, repository) = two();
    let names: Vec<_> = repository.lock().unwrap().files().into_keys().collect();
    assert_eq!(
        names,
        [
            "Game/.clover.json",
            "Game/face.png",
            "Game/main.c",
            "Game/src/list.c",
            "README.md"
        ]
    );
    assert_eq!(second.read("Game/src/list.c").unwrap(), "list");
    assert_eq!(
        fs::read(second.at("Game/face.png")).unwrap(),
        [0x89, 0, 0xff]
    );
    assert!(second.at("Game/art/new").is_dir());
    assert!(!second.at("Game/build").exists());

    // Without news, there are only a few short questions.
    repository.lock().unwrap().asked.clear();
    for computer in [&mut first, &mut second] {
        let report = computer.sync();
        assert_eq!((report.sent, report.received.len()), (0, 0));
    }
    let asked = repository.lock().unwrap().asked.len();
    assert!(asked <= 6, "{asked}");
}

#[test]
fn changes_go_both_ways() {
    let (mut first, mut second, _) = two();
    first.write("Game/main.c", "int main(void);");
    second.write("Game/src/list.c", "better list");
    second.write("Game/notes/todo.md", "- more");
    fs::remove_file(second.at("Game/face.png")).unwrap();
    fs::remove_dir_all(second.at("Game/art")).unwrap();
    first.sync();
    let report = second.sync();
    assert_eq!(report.received, [second.at("Game").join("main.c")]);
    first.sync();
    for computer in [&first, &second] {
        assert_eq!(computer.read("Game/main.c").unwrap(), "int main(void);");
        assert_eq!(computer.read("Game/src/list.c").unwrap(), "better list");
        assert_eq!(computer.read("Game/notes/todo.md").unwrap(), "- more");
        assert!(!computer.at("Game/face.png").exists());
        assert!(!computer.at("Game/art").exists());
    }
    // What was replaced can come back.
    assert_eq!(second.versions("Game/main.c"), 1);
    assert_eq!(first.versions("Game/face.png"), 1);
}

#[test]
fn nothing_is_lost_when_both_changed_a_file() {
    let (mut first, mut second, _) = two();
    first.write("Game/main.c", "of the first");
    second.write("Game/main.c", "of the second");
    // One deletes what the other changed, both ways.
    fs::remove_file(first.at("Game/src/list.c")).unwrap();
    second.write("Game/src/list.c", "changed");
    first.sync();
    let report = second.sync();
    assert_eq!(report.both.len(), 1);
    assert_eq!(
        report.both[0].theirs,
        second.at("Game").join("main-github.c")
    );
    first.sync();
    for computer in [&first, &second] {
        assert_eq!(computer.read("Game/main.c").unwrap(), "of the second");
        assert_eq!(computer.read("Game/main-github.c").unwrap(), "of the first");
        assert_eq!(computer.read("Game/src/list.c").unwrap(), "changed");
    }
    assert_eq!(second.sync().both, []);

    first.write("Game/main.c", "again");
    fs::remove_file(second.at("Game/main.c")).unwrap();
    second.sync();
    first.sync();
    second.sync();
    assert_eq!(second.read("Game/main.c").unwrap(), "again");
}

#[test]
fn a_faster_computer_goes_first() {
    let (mut first, _, repository) = two();
    first.write("Game/main.c", "mine");
    let theirs = ("Game/src/list.c".to_owned(), "theirs".to_owned());
    repository.lock().unwrap().faster = Some(theirs);
    first.sync();
    assert_eq!(first.read("Game/src/list.c").unwrap(), "theirs");
    let files = repository.lock().unwrap().files();
    assert_eq!(files["Game/main.c"], "mine");
    assert_eq!(files["Game/src/list.c"], "theirs");
}

#[test]
fn a_missing_folder_deletes_nothing() {
    let (mut first, _, repository) = two();
    let before = repository.lock().unwrap().files();
    // A disk that isn't connected, with and without the empty folder that stays then.
    fs::rename(first.at("Game"), first.at("away")).unwrap();
    for _ in 0..2 {
        let report = first.try_sync().unwrap();
        assert_eq!(report.problems.len(), 1);
        assert_eq!(report.others, []);
        assert_eq!(repository.lock().unwrap().files(), before);
        let _ = fs::create_dir(first.at("Game"));
    }
    fs::remove_dir(first.at("Game")).unwrap();
    fs::rename(first.at("away"), first.at("Game")).unwrap();
    first.sync();
    // Someone deletes the whole project on GitHub's page: it comes back from here.
    let mut on_github = repository.lock().unwrap();
    on_github.change(|files| files.retain(|path, _| !path.starts_with("Game/")));
    drop(on_github);
    first.sync();
    assert_eq!(repository.lock().unwrap().files(), before);
    assert_eq!(first.read("Game/main.c").unwrap(), "int main;");
}

#[test]
fn a_public_repository_gets_nothing() {
    let (mut first, _, repository) = two();
    first.write("Game/main.c", "secret plans");
    repository.lock().unwrap().is_public = true;
    let name = "ada/clover-workspaces".to_owned();
    assert_eq!(first.try_sync(), Err(Trouble::Public(name)));
    let files = repository.lock().unwrap().files();
    assert_eq!(files["Game/main.c"], "int main;");
}

#[test]
fn the_same_project_on_two_computers_is_one() {
    let (server, repository) = pretended::start();
    let (mut first, mut second) = (Computer::new(&server), Computer::new(&server));
    for computer in [&mut first, &mut second] {
        computer.write("Game/main.c", "same");
        computer.write("Other/main.c", &computer.home.path().display().to_string());
        computer.share("Game", "");
        computer.share("Other", "");
        computer.sync();
    }
    let files = repository.lock().unwrap().files();
    let mut folders: Vec<_> = files
        .keys()
        .filter_map(|path| path.strip_suffix("/.clover.json"))
        .collect();
    folders.sort_unstable();
    assert_eq!(folders, ["Game", "Other", "Other 2"]);
    assert!(files["Other 2/.clover.json"].contains("\"name\": \"Other 2\""));
}

#[test]
fn nothing_leaves_its_folder() {
    let (mut first, mut second, repository) = two();
    #[cfg(unix)]
    {
        fs::create_dir(second.at("outside")).unwrap();
        std::os::unix::fs::symlink(second.at("outside"), second.at("Game/link")).unwrap();
    }
    let mut on_github = repository.lock().unwrap();
    on_github.change(|files| {
        for path in [
            "../../evil.c",
            ".git/hooks/post-checkout",
            "link/evil.c",
            "good.c",
        ] {
            files.insert(format!("Game/{path}"), "new".into());
        }
    });
    let before = on_github.files();
    drop(on_github);
    second.sync();
    assert_eq!(second.read("Game/good.c").unwrap(), "new");
    assert!(!second.at("Game/.git").exists());
    assert!(!second.at("outside/evil.c").exists());
    assert!(!second.at("../evil.c").exists() && !second.at("evil.c").exists());
    // And it stays there.
    first.sync();
    assert_eq!(repository.lock().unwrap().files(), before);
}

#[test]
fn settings_go_along_but_not_those_of_the_computer() {
    let (server, repository) = pretended::start();
    let (mut first, mut second) = (Computer::new(&server), Computer::new(&server));
    let is_same = |path: &Path, words: &[&str]| {
        let text = fs::read_to_string(path).unwrap();
        words.iter().all(|word| text.contains(word))
    };
    first.state.has_settings = true;
    second.state.has_settings = true;
    first.write(
        "settings.json",
        r#"{ "editor": { "font": "A", "vim": true }, "build": { "compiler": "/usr/bin/gcc" } }"#,
    );
    second.write(
        "settings.json",
        r#"{ "build": { "compiler": "C:/clang.exe" } }"#,
    );
    first.sync();
    assert_eq!(second.sync().settings, ["settings.json"]);
    assert!(is_same(
        &second.at("settings.json"),
        &["\"A\"", "vim", "C:/clang.exe"]
    ));
    let files = repository.lock().unwrap().files();
    assert!(!files[".clover-desktop/settings.json"].contains("compiler"));

    first.write(
        "settings.json",
        r#"{ "editor": { "font": "B", "vim": true } }"#,
    );
    second.write(
        "settings.json",
        r#"{ "editor": { "font": "A", "wrap": true } }"#,
    );
    first.sync();
    second.sync();
    first.sync();
    for computer in [&first, &second] {
        assert!(is_same(&computer.at("settings.json"), &["\"B\"", "wrap"]));
        assert!(!is_same(&computer.at("settings.json"), &["vim"]));
    }
    assert_eq!(first.sync().sent + second.sync().sent, 0);
    // A mistake in the file costs nothing.
    first.write("settings.json", "{ \"editor\": ");
    assert_eq!(first.try_sync().unwrap().problems.len(), 1);
    assert_eq!(first.read("settings.json").unwrap(), "{ \"editor\": ");
    // The state survives the end of the app.
    let path = first.at("sync.json");
    first.state.save(&path).unwrap();
    assert_eq!(State::load(&path).unwrap(), first.state);
}
