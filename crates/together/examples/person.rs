//! One person of a session, told what to do line by line. `with-web.mjs` beside it lets
//! this and the code of the web IDE work together.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use clover_together::files::{Files, Received};
use clover_together::guest::Guest;
use clover_together::host::Host;
use clover_together::link::Invitation;
use clover_together::messages::{Place, Role};
use clover_together::{folder, wire::News};
use serde_json::{Value, json};

enum Person {
    Host(Host),
    Guest(Guest),
}

impl Person {
    fn files(&mut self) -> &mut Files {
        match self {
            Self::Host(it) => &mut it.files,
            Self::Guest(it) => &mut it.files,
        }
    }

    fn hear(&mut self, news: News) -> Received {
        let happened = match self {
            Self::Host(it) => it.hear(news),
            Self::Guest(it) => it.hear(news),
        };
        let files = self.files();
        if happened.replaced {
            files.receive_instead(BTreeMap::new())
        } else {
            files.receive()
        }
    }

    fn state(&mut self) -> Value {
        let places = match self {
            Self::Host(it) => it.places(),
            Self::Guest(it) => it.places(),
        };
        let files = self.files();
        let at: Vec<_> = places
            .iter()
            .filter_map(|(id, place)| {
                let (anchor, head) = files.find(place)?;
                let text = files.known()[&place.file].text(place.cell.as_deref())?;
                Some(json!({ "id": id, "before": text[..head], "selected": text[anchor.min(head)..anchor.max(head)] }))
            })
            .collect();
        let known: BTreeMap<_, _> = files
            .known()
            .values()
            .map(|file| {
                let bytes = folder::to_bytes(file, None);
                (
                    file.name.clone(),
                    String::from_utf8_lossy(&bytes).into_owned(),
                )
            })
            .collect();
        let about = match self {
            Self::Host(it) => json!({
                "link": it.link(), "connected": it.is_connected(), "members": it.members(),
                "asking": it.asking().iter()
                    .map(|it| json!({ "name": it.name, "code": it.code, "connection": it.connection }))
                    .collect::<Vec<_>>(),
            }),
            Self::Guest(it) => json!({
                "phase": format!("{:?}", it.phase()), "code": it.code(),
                "connected": it.is_connected(), "members": it.members(),
            }),
        };
        json!({ "about": about, "files": known, "places": at })
    }

    fn act(&mut self, order: &Value) {
        let text = |key: &str| order[key].as_str().unwrap_or_default().to_owned();
        let connection = order["connection"].as_u64().unwrap_or_default() as u32;
        match order["do"].as_str().unwrap_or_default() {
            "write" => {
                let name = text("name");
                let files = self.files();
                let known = files.known().iter().find(|(_, file)| file.name == name);
                let known = known.map(|(id, file)| (id.clone(), file.clone()));
                let mut file = folder::from_bytes(&name, text("text").as_bytes());
                let id = match &known {
                    Some((id, before)) => {
                        folder::keep_ids(&mut file, before);
                        id.clone()
                    }
                    None => clover_together::files::new_id(),
                };
                files.put(&id, file);
            }
            "delete" => {
                let name = text("name");
                let files = self.files();
                let known = files.known().iter().find(|(_, file)| file.name == name);
                let id = known.map(|(id, _)| id.clone());
                files.remove(&id.expect("the file is there"));
            }
            "select" => {
                let name = text("name");
                let files = self.files();
                let known = files.known().iter().find(|(_, file)| file.name == name);
                let (id, file) = known.expect("the file is there");
                let at = |key: &str| order[key].as_u64().unwrap_or_default() as usize;
                let cell = match &file.content {
                    clover_together::files::Content::Notebook { cells, .. } => {
                        Some(cells[at("cell")].id.clone())
                    }
                    _ => None,
                };
                let place: Place = files.place(id, cell.as_deref(), at("anchor"), at("head"));
                match self {
                    Self::Host(it) => it.move_to(Some(place)),
                    Self::Guest(it) => it.move_to(Some(place)),
                }
            }
            "stop" => match self {
                Self::Host(it) => it.stop(),
                Self::Guest(it) => it.stop(),
            },
            "let in" => {
                if let Self::Host(it) = self {
                    let role = if order["edit"] == true {
                        Role::Edit
                    } else {
                        Role::View
                    };
                    it.let_in(connection, role);
                }
            }
            "role" => {
                if let Self::Host(it) = self {
                    it.change_role(order["id"].as_u64().unwrap() as u32, Role::Edit);
                }
            }
            other => panic!("unknown order {other}"),
        }
        match self {
            Self::Host(it) => it.changed(),
            Self::Guest(it) => it.changed(),
        }
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (mut person, news) = match arguments.as_slice() {
        [relay, name] => {
            let mut files = Files::default();
            files.set_name("Desktop work");
            let (host, news) = Host::new(relay, files, name);
            (Person::Host(host), news)
        }
        [relay, name, link] => {
            let link = Invitation::read(link).expect("a whole link");
            let (guest, news) = Guest::new(relay, link, name);
            (Person::Guest(guest), news)
        }
        _ => panic!("person <relay> <name> [<link>]"),
    };
    let (sender, orders) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let order: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if sender.send(order).is_err() {
                return;
            }
        }
        std::process::exit(0);
    });
    let mut said = Value::Null;
    loop {
        while let Ok(it) = news.try_recv() {
            person.hear(it);
        }
        for order in orders.try_iter() {
            person.act(&order);
        }
        let now = Instant::now();
        match &mut person {
            Person::Host(it) => it.tick(now),
            Person::Guest(it) => it.tick(now),
        }
        let state = person.state();
        if state != said {
            println!("{state}");
            std::io::stdout().flush().unwrap();
            said = state;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
