//! A server that answers like GitHub, with one repository in its memory.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clover_github::web::Server;
use clover_sync::content::Hash;
use serde_json::{Value, json};

type Tree = BTreeMap<String, (String, String)>;

#[derive(Default)]
pub struct Repository {
    pub is_public: bool,
    /// Questions that were asked.
    pub asked: Vec<String>,
    /// Someone else saves this file right before the next commit counts.
    pub faster: Option<(String, String)>,
    blobs: HashMap<String, Vec<u8>>,
    trees: Vec<Tree>,
    commits: Vec<usize>,
    head: Option<usize>,
}

impl Repository {
    /// The files as they are now.
    pub fn files(&self) -> BTreeMap<String, String> {
        let Some(head) = self.head else {
            return BTreeMap::new();
        };
        let tree = &self.trees[self.commits[head]];
        let text = |sha: &String| String::from_utf8_lossy(&self.blobs[sha]).into_owned();
        tree.iter()
            .map(|(path, (_, sha))| (path.clone(), text(sha)))
            .collect()
    }

    /// Someone changes something on GitHub's page.
    pub fn change(&mut self, edit: impl FnOnce(&mut BTreeMap<String, String>)) {
        let old = self.files();
        let mut files = old.clone();
        edit(&mut files);
        let before = self.head.map(|head| self.trees[self.commits[head]].clone());
        let before = before.unwrap_or_default();
        let tree = files.into_iter().map(|(path, text)| {
            let kept = before.get(&path).filter(|_| old.get(&path) == Some(&text));
            let entry = match kept {
                Some(kept) => kept.clone(),
                None => ("100644".into(), self.add(text.into_bytes())),
            };
            (path, entry)
        });
        let tree = tree.collect();
        self.trees.push(tree);
        self.commits.push(self.trees.len() - 1);
        self.head = Some(self.commits.len() - 1);
    }

    fn add(&mut self, bytes: Vec<u8>) -> String {
        let sha = Hash::Sha1.name(&bytes);
        self.blobs.insert(sha.clone(), bytes);
        sha
    }

    fn answer(&mut self, method: &str, path: &str, body: &Value) -> (u16, Vec<u8>) {
        let (status, answer) = self.json(method, path, body);
        if status == 0 {
            return (200, answer["raw"].as_str().map(raw).unwrap_or_default());
        }
        (status, answer.to_string().into_bytes())
    }

    fn json(&mut self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        const AT: &str = "/repos/ada/clover-workspaces";
        let missing = (404, json!({ "message": "Not Found" }));
        let Some(path) = path.strip_prefix(AT) else {
            return missing;
        };
        let commit_name = |number: usize| format!("{number:040x}");
        let number = |name: &str| usize::from_str_radix(name, 16).unwrap();
        match (method, path) {
            ("GET", "") => (
                200,
                json!({ "id": 7, "full_name": "ada/clover-workspaces", "default_branch": "main", "private": !self.is_public }),
            ),
            ("GET", "/branches?per_page=1") => match self.head {
                Some(_) => (200, json!([{ "name": "main" }])),
                None => (200, json!([])),
            },
            ("GET", "/git/ref/heads/main") => match self.head {
                Some(head) => (200, json!({ "object": { "sha": commit_name(head) } })),
                None => (409, json!({ "message": "Git Repository is empty." })),
            },
            ("PUT", "/contents/README.md") => {
                let text = BASE64_STANDARD
                    .decode(body["content"].as_str().unwrap())
                    .unwrap();
                let text = String::from_utf8(text).unwrap();
                self.change(|files| drop(files.insert("README.md".into(), text)));
                (
                    201,
                    json!({ "commit": { "sha": commit_name(self.head.unwrap()) } }),
                )
            }
            ("POST", "/git/blobs") => {
                let bytes = BASE64_STANDARD
                    .decode(body["content"].as_str().unwrap())
                    .unwrap();
                (201, json!({ "sha": self.add(bytes) }))
            }
            ("POST", "/git/trees") => {
                let mut tree = self.trees[number(body["base_tree"].as_str().unwrap())].clone();
                for item in body["tree"].as_array().unwrap() {
                    let path = item["path"].as_str().unwrap().to_owned();
                    let mode = item["mode"].as_str().unwrap().to_owned();
                    if let Some(text) = item["content"].as_str() {
                        let sha = self.add(text.as_bytes().to_vec());
                        tree.insert(path, (mode, sha));
                    } else if let Some(sha) = item["sha"].as_str() {
                        tree.insert(path, (mode, sha.into()));
                    } else {
                        assert!(tree.remove(&path).is_some(), "{path} isn't there");
                    }
                }
                self.trees.push(tree);
                (201, json!({ "sha": commit_name(self.trees.len() - 1) }))
            }
            ("POST", "/git/commits") => {
                self.commits.push(number(body["tree"].as_str().unwrap()));
                if let Some((path, text)) = self.faster.take() {
                    let mine = self.commits.len() - 1;
                    self.change(|files| drop(files.insert(path, text)));
                    return (201, json!({ "sha": commit_name(mine) }));
                }
                (201, json!({ "sha": commit_name(self.commits.len() - 1) }))
            }
            ("PATCH", "/git/refs/heads/main") => {
                assert_eq!(body["force"], false);
                let new = number(body["sha"].as_str().unwrap());
                if Some(new) < self.head {
                    return (422, json!({ "message": "Update is not a fast forward" }));
                }
                self.head = Some(new);
                (200, json!({}))
            }
            _ => {
                if let Some(name) = path.strip_prefix("/git/commits/") {
                    let tree = self.commits[number(name)];
                    return (200, json!({ "tree": { "sha": commit_name(tree) } }));
                }
                if let Some(name) = path.strip_prefix("/git/trees/") {
                    let name = name.strip_suffix("?recursive=1").unwrap();
                    let tree = &self.trees[number(name)];
                    let entries = tree.iter().map(|(path, (mode, sha))| {
                        json!({ "path": path, "mode": mode, "type": "blob", "sha": sha, "size": self.blobs[sha].len() })
                    });
                    let entries: Vec<_> = entries.collect();
                    return (200, json!({ "tree": entries, "truncated": false }));
                }
                if let Some(sha) = path.strip_prefix("/git/blobs/")
                    && let Some(bytes) = self.blobs.get(sha)
                {
                    return (0, json!({ "raw": BASE64_STANDARD.encode(bytes) }));
                }
                missing
            }
        }
    }
}

fn raw(text: &str) -> Vec<u8> {
    BASE64_STANDARD.decode(text).unwrap()
}

fn talk(mut stream: TcpStream, repository: &Mutex<Repository>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    if reader.read_line(&mut first).unwrap_or(0) == 0 {
        return;
    }
    let mut length = 0;
    let mut has_key = false;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let line = line.trim().to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        has_key |= line == "authorization: bearer secret";
    }
    assert!(has_key, "{first} came without the key");
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    let (status, answer) = {
        let mut repository = repository.lock().unwrap();
        repository.asked.push(format!("{method} {path}"));
        repository.answer(method, path, &body)
    };
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&answer);
}

pub fn start() -> (Server, Arc<Mutex<Repository>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let repository = Arc::<Mutex<Repository>>::default();
    let shared = repository.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let shared = shared.clone();
            thread::spawn(move || talk(stream, &shared));
        }
    });
    (Server::pretended(&address), repository)
}
