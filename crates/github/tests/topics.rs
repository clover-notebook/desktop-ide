//! Pull requests and issues of a server that answers as GitHub does.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use clover_github::topics::{
    Filter, Id, Kind, Merging, NewPull, Outcome, Remark, Said, Side, State, Verdict, Way, Which,
};
use clover_github::web::{Key, Problem, Server};
use serde_json::{Value, json};

/// What was asked: `GET /path`, and what was sent with it.
type Asked = Arc<Mutex<Vec<(String, Value)>>>;

fn answer(mut stream: TcpStream, asked: &Asked, answers: &[(&str, u16, Value)]) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Some(count) = line.to_lowercase().strip_prefix("content-length:") {
            length = count.trim().parse().unwrap();
        }
        if line.trim().is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let question = first.rsplit_once(' ').unwrap().0.to_owned();
    let path = question.split('?').next().unwrap();
    let found = answers.iter().find(|(known, ..)| *known == path);
    let (status, answer) = found.map_or((404, json!({ "message": "Not Found" })), |it| {
        (it.1, it.2.clone())
    });
    let answer = if status == 204 {
        String::new()
    } else {
        answer.to_string()
    };
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    asked.lock().unwrap().push((question, body));
    write!(
        stream,
        "HTTP/1.1 {status} x\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
        answer.len()
    )
    .unwrap();
}

fn serve(answers: Vec<(&'static str, u16, Value)>) -> (Server, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server::pretended(&format!("http://{}", listener.local_addr().unwrap()));
    let asked = Asked::default();
    let (log, answers) = (asked.clone(), Arc::new(answers));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (log, answers) = (log.clone(), answers.clone());
            // The parts of a page are asked for at the same time.
            thread::spawn(move || answer(stream.unwrap(), &log, &answers));
        }
    });
    (server, asked)
}

fn id() -> Id {
    Id {
        repository: "ada/engine".into(),
        number: 7,
    }
}

fn topic(is_pull: bool) -> Value {
    let mut topic = json!({
        "number": 7, "title": "Longer tails", "state": "open", "user": { "login": "ada" },
        "labels": [{ "name": "bug", "color": "d73a4a" }], "comments": 1,
        "created_at": "2026-12-26T10:00:00Z", "updated_at": "2026-12-27T10:00:00Z",
        "body": "Why.",
    });
    if is_pull {
        topic["pull_request"] = json!({ "merged_at": null });
    }
    topic
}

fn remark(id: u64, first: Option<u64>, line: Option<u64>) -> Value {
    json!({
        "id": id, "in_reply_to_id": first, "user": null, "body": "Hm.", "path": "a.c",
        "created_at": "2026-12-26T12:00:00Z", "line": line, "side": "LEFT",
        "subject_type": "line", "diff_hunk": "@@ -1 +1 @@\n-one",
    })
}

#[test]
fn reads_everything_about_a_pull_request() {
    let place = |branch: &str, repository: Value| json!({ "ref": branch, "sha": "abc", "repo": repository });
    let threads = json!({ "data": { "repository": { "pullRequest": { "reviewThreads": {
        "nodes": [{ "id": "T1", "isResolved": true,
            "comments": { "nodes": [{ "fullDatabaseId": "11" }] } }],
    } } } } });
    let (server, asked) = serve(vec![
        ("GET /repos/ada/engine/issues/7", 200, topic(true)),
        (
            "GET /repos/ada/engine/issues/7/comments",
            200,
            json!([{ "id": 1, "user": { "login": "bob" }, "body": "Later",
                "created_at": "2026-12-26T13:00:00Z" }]),
        ),
        (
            "GET /repos/ada/engine/pulls/7",
            200,
            json!({
                "node_id": "P7", "mergeable": true, "mergeable_state": "unstable",
                "head": place("tails", Value::Null),
                "base": place("main", json!({ "full_name": "ada/engine" })),
                "commits": 2, "changed_files": 3, "additions": 4, "deletions": 5,
            }),
        ),
        (
            "GET /repos/ada/engine/pulls/7/reviews",
            200,
            json!([
                { "id": 2, "user": { "login": "bob" }, "body": "", "state": "APPROVED",
                  "submitted_at": "2026-12-26T11:00:00Z" },
                { "id": 3, "user": { "login": "bob" }, "body": "", "state": "COMMENTED",
                  "submitted_at": "2026-12-26T11:00:00Z" },
                { "id": 4, "user": { "login": "ada" }, "body": "Not sent", "state": "PENDING" },
            ]),
        ),
        (
            "GET /repos/ada/engine/pulls/7/comments",
            200,
            json!([
                remark(11, None, Some(4)),
                remark(12, None, None),
                remark(13, Some(11), Some(4))
            ]),
        ),
        (
            "GET /repos/ada/engine/commits/abc/check-runs",
            200,
            json!({ "check_runs": [
                { "name": "Linux", "conclusion": "success", "html_url": "https://a.net" },
                { "name": "Windows", "conclusion": "failure", "html_url": null,
                  "output": { "title": "One failed" } },
                { "name": "macOS", "conclusion": null, "html_url": null },
            ] }),
        ),
        ("POST /graphql", 200, threads),
    ]);
    let page = server.page(&id(), Some(&Key::new("secret"))).unwrap();
    assert_eq!(page.topic.kind, Kind::Pull);
    assert_eq!(page.topic.state, State::Open);
    assert_eq!(page.topic.labels[0].color, 0x00d7_3a4a);
    assert_eq!(page.text, "Why.");

    let pull = page.pull.unwrap();
    // The copy that it came from is gone.
    assert!(pull.is_from_a_copy());
    assert_eq!(pull.merging, Merging::Unsure);
    assert_eq!(
        (pull.commits, pull.files, pull.added, pull.removed),
        (2, 3, 4, 5)
    );

    let said: Vec<_> = page.comments.iter().map(|it| (it.id, it.said)).collect();
    assert_eq!(said, [(2, Said::Approved), (1, Said::Comment)]);

    assert_eq!(page.threads.len(), 2);
    let first = &page.threads[0];
    assert_eq!((first.line, first.side), (Some(4), Side::Before));
    assert_eq!(first.comments.len(), 2);
    assert_eq!(first.comments[0].author, "ghost");
    assert!(first.is_solved && !first.is_old);
    assert_eq!(first.node.as_deref(), Some("T1"));
    assert!(page.threads[1].is_old && !page.threads[1].is_solved);

    let checks: Vec<_> = page
        .checks
        .iter()
        .map(|it| (it.name.as_str(), it.outcome))
        .collect();
    let expected = [
        ("Windows", Outcome::Bad),
        ("macOS", Outcome::Running),
        ("Linux", Outcome::Good),
    ];
    assert_eq!(checks, expected);
    assert_eq!(page.checks[0].detail, "One failed");
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .all(|(it, _)| !it.contains("secret"))
    );
}

#[test]
fn searches_topics() {
    let (server, asked) = serve(vec![
        (
            "GET /search/issues",
            200,
            json!({ "items": [topic(false)] }),
        ),
        ("GET /repos/ada/engine/issues/7", 200, topic(false)),
    ]);
    let filter = |words: &str| Filter {
        kind: Kind::Issue,
        which: Which::Open,
        words: words.into(),
    };
    let found = server
        .topics("ada/engine", &filter("été label:bug"), 2, None)
        .unwrap();
    assert_eq!(found[0].kind, Kind::Issue);
    let question = asked.lock().unwrap()[0].0.clone();
    let words = "q=repo%3Aada%2Fengine%20is%3Aissue%20is%3Aopen%20%C3%A9t%C3%A9%20label%3Abug&";
    assert!(question.contains(words), "{question}");
    assert!(question.ends_with("page=2"), "{question}");

    let by_number = server.topics("ada/engine", &filter("#7"), 1, None);
    assert_eq!(by_number.unwrap().len(), 1);
    let nothing = server.topics("ada/engine", &filter("8"), 1, None);
    assert_eq!(nothing, Ok(Vec::new()));
}

#[test]
fn sends_what_people_do() {
    let (server, asked) = serve(vec![
        ("POST /repos/ada/engine/pulls", 201, json!({ "number": 8 })),
        ("POST /repos/ada/engine/pulls/7/reviews", 200, json!({})),
        ("PATCH /repos/ada/engine/issues/7", 200, json!({})),
        (
            "PUT /repos/ada/engine/pulls/7/merge",
            409,
            json!({ "message": "Head branch was modified." }),
        ),
        (
            "DELETE /repos/ada/engine/git/refs/heads/new/t%C3%A9",
            204,
            Value::Null,
        ),
        (
            "POST /graphql",
            200,
            json!({ "errors": [{ "message": "You can't do this." }] }),
        ),
    ]);
    let key = Key::new("secret");
    let new = NewPull {
        title: "Tails".into(),
        text: "Why.".into(),
        from: "bob:tails".into(),
        into: "main".into(),
        is_draft: true,
    };
    assert_eq!(server.new_pull("ada/engine", &new, &key), Ok(8));
    let about = Remark {
        path: "a.c".into(),
        side: Side::After,
        line: 9,
        from: Some((7, Side::Before)),
        text: "Hm.".into(),
    };
    server
        .review(&id(), "abc", Verdict::AskForChanges, "No.", &[about], &key)
        .unwrap();
    server
        .set_open(&id(), Kind::Issue, false, false, &key)
        .unwrap();
    let changed = server.merge(&id(), "abc", Way::Squash, &key).unwrap_err();
    assert!(changed.to_string().contains("modified"), "{changed}");
    server.delete_branch("ada/engine", "new/té", &key).unwrap();
    let refused = server.set_solved("T1", true, &key).unwrap_err();
    assert!(matches!(refused, Problem::Refused(_)), "{refused}");

    let asked = asked.lock().unwrap();
    let sent: Vec<_> = asked.iter().map(|(_, body)| body).collect();
    assert_eq!(
        *sent[0],
        json!({ "title": "Tails", "body": "Why.", "head": "bob:tails", "base": "main", "draft": true })
    );
    assert_eq!(
        *sent[1],
        json!({
            "commit_id": "abc", "event": "REQUEST_CHANGES", "body": "No.",
            "comments": [{ "path": "a.c", "line": 9, "side": "RIGHT", "body": "Hm.",
                "start_line": 7, "start_side": "LEFT" }],
        })
    );
    assert_eq!(
        *sent[2],
        json!({ "state": "closed", "state_reason": "not_planned" })
    );
    assert_eq!(*sent[3], json!({ "merge_method": "squash", "sha": "abc" }));
}
