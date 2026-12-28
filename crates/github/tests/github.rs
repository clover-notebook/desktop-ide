//! Talks to a server that answers as GitHub does.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use clover_github::keeper::{Keeper, now};
use clover_github::repositories::{Account, Wish};
use clover_github::sign_in::{Answer, Keys};
use clover_github::web::{Key, Problem, Server};
use serde_json::{Value, json};

/// Gives these answers one after the other, and sends what was asked.
fn serve(answers: Vec<(u16, Value)>) -> (Server, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server::pretended(&format!("http://{}", listener.local_addr().unwrap()));
    let (sender, asked) = channel();
    thread::spawn(move || {
        for (status, answer) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let small = line.to_lowercase();
                if let Some(count) = small.strip_prefix("content-length:") {
                    length = count.trim().parse().unwrap();
                }
                request.push_str(&line);
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            request.push_str(&String::from_utf8(body).unwrap());
            let answer = answer.to_string();
            write!(
                stream,
                "HTTP/1.1 {status} x\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
            sender.send(request).unwrap();
        }
    });
    (server, asked)
}

#[test]
fn signs_in_with_a_code() {
    let (server, asked) = serve(vec![
        (
            200,
            json!({
                "device_code": "long", "user_code": "ABCD-1234", "expires_in": 900,
                "verification_uri": "https://github.com/login/device", "interval": 5,
            }),
        ),
        (200, json!({ "error": "authorization_pending" })),
        (200, json!({ "error": "slow_down", "interval": 10 })),
        (
            200,
            json!({ "access_token": "one", "refresh_token": "next", "expires_in": 28800 }),
        ),
        (200, json!({ "access_token": "two" })),
        (200, json!({ "error": "bad_refresh_token" })),
    ]);
    let mut code = server.new_code("us").unwrap();
    assert_eq!(code.words, "ABCD-1234");
    assert_eq!(code.pause().as_secs(), 6);
    assert!(asked.recv().unwrap().contains("client_id=us&scope=repo"));
    let mut ask = || server.was_typed("us", &mut code, 1000).unwrap();
    assert!(ask() == Answer::NotYet);
    assert!(ask() == Answer::NotYet);
    let Answer::Yes(keys) = ask() else {
        panic!("someone typed it");
    };
    assert_eq!(code.pause().as_secs(), 11);
    assert!(asked.recv().unwrap().contains("device_code=long"));
    assert_eq!(keys.access(), Key::new("one"));
    assert!(!keys.needs_renewal(1000));
    assert!(keys.needs_renewal(29_700));

    let renewed = server.renew("us", &keys, 29_700).unwrap();
    assert_eq!(renewed.access(), Key::new("two"));
    assert!(!renewed.needs_renewal(u64::MAX / 2));
    assert!(server.renew("us", &keys, 29_700) == Err(Problem::Key));
}

#[test]
fn says_when_signing_in_fails() {
    let code = json!({
        "device_code": "long", "user_code": "ABCD-1234", "expires_in": 900,
        "verification_uri": "https://github.com/login/device", "interval": 5,
    });
    let (server, _asked) = serve(vec![
        (200, code),
        (200, json!({ "error": "access_denied" })),
        (200, json!({ "error": "expired_token" })),
        (
            200,
            json!({ "error": "device_flow_disabled", "error_description": "Device Flow must be enabled" }),
        ),
    ]);
    let mut code = server.new_code("us").unwrap();
    assert!(server.was_typed("us", &mut code, 0).unwrap() == Answer::No);
    assert!(server.was_typed("us", &mut code, 0).unwrap() == Answer::TooLate);
    let Err(problem) = server.was_typed("us", &mut code, 0) else {
        panic!("it is disabled");
    };
    assert!(problem.to_string().contains("must be enabled"));
}

#[test]
fn lists_and_makes_repositories() {
    let one = |name: &str| {
        json!({
            "full_name": name, "description": null, "private": true, "fork": false,
            "clone_url": format!("https://github.com/{name}.git"),
            "html_url": format!("https://github.com/{name}"), "size": 12,
        })
    };
    let page: Vec<_> = (0..100).map(|at| one(&format!("ada/{at}"))).collect();
    let (server, asked) = serve(vec![
        (200, json!(page)),
        (200, json!([one("engine/last")])),
        (201, one("engine/new")),
        (404, json!({ "message": "Not Found" })),
    ]);
    let key = Key::new("secret");
    let found = server.repositories(&key).unwrap();
    assert_eq!(found.len(), 101);
    let last = found.last().unwrap();
    assert_eq!((last.owner(), last.short_name()), ("engine", "last"));
    let first = asked.recv().unwrap();
    assert!(
        first
            .to_lowercase()
            .contains("authorization: bearer secret")
    );
    assert!(asked.recv().unwrap().contains("page=2"));

    let account = Account {
        id: 7,
        login: "ada".into(),
        name: None,
        picture: String::new(),
    };
    assert_eq!(account.address(), "7+ada@users.noreply.github.com");
    let wish = Wish {
        owner: "engine".into(),
        name: "new".into(),
        description: "It \"flies\"".into(),
        is_private: true,
        has_readme: false,
    };
    let made = server.new_repository(&account, &wish, &key).unwrap();
    assert_eq!(made.address, "https://github.com/engine/new.git");
    let asked = asked.recv().unwrap();
    assert!(asked.starts_with("POST /orgs/engine/repos "), "{asked}");
    assert!(asked.contains(r#""description":"It \"flies\"""#), "{asked}");
    assert_eq!(server.repository("a/b", None), Err(Problem::Missing));
}

#[test]
fn renews_a_key_once() {
    let (server, asked) = serve(vec![(
        200,
        json!({ "access_token": "new", "refresh_token": "b", "expires_in": 28800 }),
    )]);
    let keeper = Keeper::new(server, "us");
    assert_eq!(keeper.key(), Err(Problem::Key));
    let old = json!({ "access": "old", "refresh": "a", "ends": 5 });
    let old: Keys = serde_json::from_value(old).unwrap();
    keeper.put(Some(old));
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(keeper.key(), Ok(Key::new("new"))));
        }
    });
    assert!(asked.recv().unwrap().contains("refresh_token=a"));
    assert!(
        keeper
            .new_keys()
            .is_some_and(|keys| keys.access() == Key::new("new"))
    );
    assert!(keeper.new_keys().is_none());
    keeper.put(Some(Keys::own(" mine ")));
    assert_eq!(keeper.key(), Ok(Key::new("mine")));
}

/// Another window of the app exchanged the keys first.
#[test]
fn takes_newer_keys_from_the_safe() {
    let (server, _asked) = serve(Vec::new());
    let keeper = Keeper::new(server, "us");
    let keys = |access: &str, ends: u64| -> Keys {
        let keys = json!({ "access": access, "refresh": "r", "ends": ends });
        serde_json::from_value(keys).unwrap()
    };
    let later = now() + 28_800;
    // Whoever signed out stays out.
    assert!(!keeper.adopt(keys("theirs", later)));
    assert_eq!(keeper.key(), Err(Problem::Key));

    keeper.put(Some(keys("old", 5)));
    assert!(keeper.needs_renewal());
    assert!(!keeper.adopt(keys("older", 4)));
    assert!(keeper.adopt(keys("theirs", later)));
    assert!(!keeper.needs_renewal());
    assert_eq!(keeper.key(), Ok(Key::new("theirs")));
    // They come from the safe, so nobody has to write them there.
    assert!(keeper.new_keys().is_none());
}
