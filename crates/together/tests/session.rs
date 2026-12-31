//! Several people in one session, over real connections to a relay in this test.

use std::collections::{BTreeSet, HashMap};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use clover_together::files::{Content, File, Files, Format};
use clover_together::guest::{Ending, Guest, Phase};
use clover_together::host::Host;
use clover_together::link::Invitation;
use clover_together::messages::Role;
use clover_together::wire::News;
use tungstenite::handshake::server::{Request, Response};
use tungstenite::protocol::{CloseFrame, frame::coding::CloseCode};
use tungstenite::{Message, accept_hdr};

/// Passes messages on like `helper/together/relay.js` of the web IDE.
#[derive(Default)]
struct Room {
    host: Option<mpsc::Sender<Message>>,
    guests: HashMap<u32, mpsc::Sender<Message>>,
    last: u32,
}

fn start_relay() -> (String, Arc<Mutex<Room>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("ws://{}", listener.local_addr().unwrap());
    let room = Arc::<Mutex<Room>>::default();
    let to = room.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, room) = (stream.unwrap(), to.clone());
            thread::spawn(move || serve(stream, &room));
        }
    });
    (address, room)
}

fn serve(stream: TcpStream, room: &Mutex<Room>) {
    let mut is_host = false;
    #[allow(clippy::result_large_err)]
    let answer = |request: &Request, mut response: Response| {
        assert_eq!(request.headers()["origin"], clover_together::ORIGIN);
        let wanted = request.headers()["sec-websocket-protocol"]
            .to_str()
            .unwrap();
        is_host = wanted.contains("host.");
        let ours = "clover-together-1".parse().unwrap();
        response
            .headers_mut()
            .insert("sec-websocket-protocol", ours);
        Ok(response)
    };
    let mut socket = accept_hdr(stream, answer).unwrap();
    let wait = Some(Duration::from_millis(2));
    socket.get_ref().set_read_timeout(wait).unwrap();
    let (sender, outgoing) = mpsc::channel();
    let mut me = 0;
    {
        let mut room = room.lock().unwrap();
        if is_host {
            room.host = Some(sender);
        } else if let Some(host) = room.host.clone() {
            room.last += 1;
            me = room.last;
            room.guests.insert(me, sender);
            let _ = host.send(Message::text(format!("{{\"joined\":{me}}}")));
        } else {
            let _ = sender.send(Message::Close(Some(CloseFrame {
                code: CloseCode::Library(4404),
                reason: "".into(),
            })));
        }
    }
    let number = |bytes: &[u8]| u32::from_be_bytes(bytes[..4].try_into().unwrap());
    loop {
        while let Ok(message) = outgoing.try_recv() {
            let _ = socket.send(message);
        }
        let message = match socket.read() {
            Ok(message) => message,
            Err(tungstenite::Error::Io(error))
                if [std::io::ErrorKind::WouldBlock, std::io::ErrorKind::TimedOut]
                    .contains(&error.kind()) =>
            {
                continue;
            }
            Err(_) => break,
        };
        let mut room = room.lock().unwrap();
        match message {
            Message::Text(text) if text.as_str() == "ping" => {
                let _ = socket.send(Message::text("pong"));
            }
            Message::Text(text) => {
                let digits = text.chars().filter(char::is_ascii_digit);
                let guest: u32 = digits.collect::<String>().parse().unwrap();
                if let Some(guest) = room.guests.remove(&guest) {
                    let _ = guest.send(Message::Close(None));
                }
            }
            Message::Binary(bytes) if is_host => {
                let mut rest = bytes.as_ref();
                while !rest.is_empty() {
                    let length = number(&rest[4..]) as usize;
                    if let Some(guest) = room.guests.get(&number(rest)) {
                        let _ = guest.send(Message::binary(rest[8..8 + length].to_vec()));
                    }
                    rest = &rest[8 + length..];
                }
            }
            Message::Binary(bytes) => {
                let all = [&me.to_be_bytes(), bytes.as_ref()].concat();
                // A guest can write before the answer that nobody is here reached them.
                if let Some(host) = &room.host {
                    let _ = host.send(Message::binary(all));
                }
            }
            _ => {}
        }
    }
    let mut room = room.lock().unwrap();
    if is_host {
        room.host = None;
        for (_, guest) in room.guests.drain() {
            let _ = guest.send(Message::Close(None));
        }
    } else {
        room.guests.remove(&me);
        if let Some(host) = &room.host {
            let _ = host.send(Message::text(format!("{{\"left\":{me}}}")));
        }
    }
}

fn text(name: &str, source: &str) -> File {
    File {
        name: name.into(),
        content: Content::Text(source.into()),
        format: Format::default(),
    }
}

struct Group {
    host: Host,
    news: Receiver<News>,
    guests: Vec<(Guest, Receiver<News>)>,
}

impl Group {
    fn new(relay: &str) -> Self {
        let mut files = Files::default();
        files.put("a", text("a.c", "int main() {}\n"));
        files.set_name("Work");
        let (host, news) = Host::new(relay, files, "Ada");
        Self {
            host,
            news,
            guests: Vec::new(),
        }
    }

    fn step(&mut self) {
        let now = Instant::now();
        while let Ok(news) = self.news.try_recv() {
            if self.host.hear(news).files {
                self.host.files.receive();
            }
        }
        self.host.tick(now);
        for (guest, news) in &mut self.guests {
            while let Ok(news) = news.try_recv() {
                if guest.hear(news).files {
                    guest.files.receive();
                }
            }
            guest.tick(now);
        }
        thread::sleep(Duration::from_millis(2));
    }

    #[track_caller]
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            self.step();
        }
    }

    fn ask(&mut self, relay: &str, name: &str) -> usize {
        let link = Invitation::read(&self.host.link()).unwrap();
        self.guests.push(Guest::new(relay, link, name));
        self.guests.len() - 1
    }

    fn join(&mut self, relay: &str, name: &str, role: Role) -> usize {
        let at = self.ask(relay, name);
        self.until("asks", |it| !it.host.asking().is_empty());
        let asking = self.host.asking()[0].clone();
        self.until("waits", |it| it.guests[at].0.phase() == Phase::Waiting);
        assert_eq!(self.guests[at].0.code(), Some(asking.code.as_str()));
        assert_eq!(self.guests[at].0.files.known().len(), 0);
        self.host.let_in(asking.connection, role);
        self.until("is in", |it| it.guests[at].0.is_connected());
        at
    }

    fn write(&mut self, at: usize, source: &str) {
        let guest = &mut self.guests[at].0;
        guest.files.put("a", text("a.c", source));
        guest.changed();
    }

    fn sources(&self) -> BTreeSet<&str> {
        let guests = self.guests.iter().map(|(guest, _)| &guest.files);
        std::iter::once(&self.host.files)
            .chain(guests)
            .filter_map(|files| files.known().get("a")?.text(None))
            .collect()
    }
}

#[test]
fn people_join_write_and_leave() {
    let (relay, room) = start_relay();
    let mut group = Group::new(&relay);
    group.until("the room is open", |it| it.host.is_connected());
    let bo = group.join(&relay, "Bo", Role::Edit);
    let cy = group.join(&relay, "bo", Role::View);
    group.until("everyone is known", |it| {
        it.guests
            .iter()
            .all(|(guest, _)| guest.members().len() == 3)
    });
    let names: Vec<_> = group.host.members().into_iter().map(|it| it.name).collect();
    assert_eq!(names, ["Ada", "Bo", "bo (2)"]);
    assert!(group.guests[bo].0.can_edit() && !group.guests[cy].0.can_edit());
    assert_eq!(group.guests[bo].0.files.name(), "Work");

    // At the same time.
    group.write(bo, "int main() { return 1; }\n");
    group
        .host
        .files
        .put("a", text("a.c", "// 🍀\nint main() {}\n"));
    group.host.changed();
    group.until("everyone has both changes", |it| {
        it.sources() == BTreeSet::from(["// 🍀\nint main() { return 1; }\n"])
    });

    // Where someone is reaches the others.
    let place = group.guests[bo].0.files.place("a", None, 0, 7);
    group.guests[bo].0.move_to(Some(place));
    let id = group.guests[bo].0.me().unwrap();
    group.until("Cy sees the cursor of Bo", |it| {
        let files = &it.guests[cy].0.files;
        let places = it.guests[cy].0.places();
        places
            .iter()
            .any(|(who, place)| *who == id && files.find(place) == Some((0, 7)))
    });

    // Someone who may only look can't change anything, whatever their app does.
    group.write(cy, "mine");
    for _ in 0..60 {
        group.step();
    }
    assert!(
        group.host.files.known()["a"]
            .text(None)
            .unwrap()
            .contains("return 1")
    );
    let id = group.guests[cy].0.me().unwrap();
    group.host.change_role(id, Role::Edit);
    group.until("Cy has the files of the others again", |it| {
        it.sources().len() == 1
    });
    group.write(cy, "ours");
    group.until("Cy can write", |it| {
        it.sources() == BTreeSet::from(["ours"])
    });

    // A lost connection comes back, with what both did meanwhile.
    let lost = {
        let mut room = room.lock().unwrap();
        room.guests
            .drain()
            .map(|(_, guest)| guest)
            .collect::<Vec<_>>()
    };
    for guest in lost {
        guest.send(Message::Close(None)).unwrap();
    }
    group.until("it is noticed", |it| !it.guests[bo].0.is_connected());
    group.write(bo, "ours!");
    group.host.files.put("a", text("a.c", "all ours"));
    group.host.changed();
    group.until("both came back", |it| {
        it.sources() == BTreeSet::from(["all ours!"])
            && it.host.members().iter().all(|member| !member.away)
    });

    group.host.remove(id);
    group.until("Cy is out", |it| {
        it.guests[cy].0.phase() == Phase::Over(Ending::Removed)
    });
    group.host.stop();
    group.until("it is over", |it| {
        it.guests[bo].0.phase() == Phase::Over(Ending::Ended)
    });
    // What was shared is still there.
    assert_eq!(
        group.guests[bo].0.files.known()["a"].text(None),
        Some("all ours!")
    );
}

#[test]
fn nobody_gets_in_without_a_yes() {
    let (relay, _room) = start_relay();
    let mut group = Group::new(&relay);
    group.until("the room is open", |it| it.host.is_connected());
    let bo = group.ask(&relay, "Bo");
    group.until("asks", |it| !it.host.asking().is_empty());
    group.host.refuse(group.host.asking()[0].connection);
    group.until("Bo hears it", |it| {
        it.guests[bo].0.phase() == Phase::Over(Ending::Refused)
    });

    group.host.set_closed(true);
    let cy = group.ask(&relay, "Cy");
    group.until("Cy hears it", |it| {
        it.guests[cy].0.phase() == Phase::Over(Ending::Refused)
    });
    assert_eq!(group.host.asking(), []);
    assert!(
        group
            .guests
            .iter()
            .all(|(it, _)| it.files.known().is_empty())
    );

    // A link to the same room with another host in it.
    let mine = Group::new("ws://127.0.0.1:9").host.link();
    let code = |link: &str| link.split_once('=').unwrap().1.to_owned();
    let (mine, real) = (code(&mine), code(&group.host.link()));
    let mixed = format!("together={}{}{}", &real[..21], &mine[21..43], &real[43..]);
    let link = Invitation::read(&mixed).unwrap();
    group.guests.push(Guest::new(&relay, link, "Di"));
    group.until("Di is warned", |it| {
        it.guests[2].0.phase() == Phase::Over(Ending::Unsafe)
    });
}

#[test]
fn a_link_to_nothing_says_so() {
    let (relay, _room) = start_relay();
    let mut nobody = Group::new("ws://127.0.0.1:9");
    let at = nobody.ask(&relay, "Bo");
    nobody.until("nobody is there", |it| {
        it.guests[at].0.phase() == Phase::Over(Ending::Nobody)
    });
}
