//! A WebSocket: a connection on which both sides can say something at any time.
//!
//! One thread waits for the network and another one does everything else, so nobody ever
//! looks again and again whether something came.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::BuilderVerifierExt;
use tungstenite::client::{ClientRequestBuilder, client_with_config};
use tungstenite::http::Uri;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket};

const CONNECT: Duration = Duration::from_secs(10);
/// How long the network may take for something that we send, or for the first answer.
const SLOWEST: Duration = Duration::from_secs(20);
/// Something larger is only meant to fill the memory.
const LARGEST: usize = 16 << 20;
const BEAT: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(10);
const GOODBYE: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Open,
    Said(Said),
    /// The last one. A server can give a number as its reason.
    Closed(Option<u16>),
}

enum Work {
    Read(Vec<u8>),
    /// Nothing more comes from the network.
    End,
    Say(Said),
    Close,
}

/// Ends the connection when it is dropped, after everything that was said before.
pub struct Socket(mpsc::Sender<Work>);

impl Socket {
    /// Starts to connect. `on` gets everything that happens, on another thread, until it
    /// answers that nobody listens anymore.
    /// `beat` is what to say now and then to find out whether the other side is there:
    /// a computer that slept doesn't notice that the connection is gone.
    pub fn open(
        address: &str,
        origin: &str,
        protocols: Vec<String>,
        beat: &'static str,
        on: impl Fn(Event) -> bool + Send + 'static,
    ) -> Self {
        let (sender, work) = mpsc::channel();
        let back = sender.clone();
        let (address, origin) = (address.to_owned(), origin.to_owned());
        thread::spawn(move || {
            let reason = match connect(&address, &origin, protocols) {
                Ok(socket) => talk(socket, back, &work, beat, &on),
                Err(_) => None,
            };
            on(Event::Closed(reason));
        });
        Self(sender)
    }

    pub fn say(&self, it: Said) {
        let _ = self.0.send(Work::Say(it));
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = self.0.send(Work::Close);
    }
}

/// The network as the second thread sees it: what the first one read, or nothing yet.
struct Fed {
    network: TcpStream,
    read: VecDeque<u8>,
    is_fed: bool,
    is_over: bool,
}

impl Read for Fed {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !self.is_fed {
            return self.network.read(buffer);
        }
        match self.read.read(buffer)? {
            0 if !self.is_over => Err(io::ErrorKind::WouldBlock.into()),
            count => Ok(count),
        }
    }
}

impl Write for Fed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.network.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.network.flush()
    }
}

#[allow(clippy::large_enum_variant)] // There is only one.
enum Line {
    Plain(Fed),
    Locked(StreamOwned<ClientConnection, Fed>),
}

impl Line {
    fn fed(&mut self) -> &mut Fed {
        match self {
            Self::Plain(fed) => fed,
            Self::Locked(stream) => &mut stream.sock,
        }
    }
}

impl Read for Line {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(fed) => fed.read(buffer),
            Self::Locked(stream) => stream.read(buffer),
        }
    }
}

impl Write for Line {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(fed) => fed.write(bytes),
            Self::Locked(stream) => stream.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(fed) => fed.flush(),
            Self::Locked(stream) => stream.flush(),
        }
    }
}

fn connect(
    address: &str,
    origin: &str,
    protocols: Vec<String>,
) -> Result<WebSocket<Line>, Box<dyn std::error::Error>> {
    let uri: Uri = address.parse()?;
    let host = uri.host().ok_or("no host")?.to_owned();
    let is_locked = uri.scheme_str() == Some("wss");
    let port = uri.port_u16().unwrap_or(if is_locked { 443 } else { 80 });
    let network = reach(&uri, &host, port)?;
    network.set_nodelay(true)?;
    network.set_read_timeout(Some(SLOWEST))?;
    network.set_write_timeout(Some(SLOWEST))?;
    let fed = Fed {
        network,
        read: VecDeque::new(),
        is_fed: false,
        is_over: false,
    };
    let line = if is_locked {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_platform_verifier()?
            .with_no_client_auth();
        let name = ServerName::try_from(host)?;
        Line::Locked(StreamOwned::new(
            ClientConnection::new(Arc::new(config), name)?,
            fed,
        ))
    } else {
        Line::Plain(fed)
    };
    let mut request = ClientRequestBuilder::new(uri).with_header("Origin", origin);
    for protocol in protocols {
        request = request.with_sub_protocol(protocol);
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(LARGEST))
        .max_frame_size(Some(LARGEST));
    let (mut socket, _) =
        client_with_config(request, line, Some(config)).map_err(|error| error.to_string())?;
    let fed = socket.get_mut().fed();
    fed.is_fed = true;
    // From now on, only the first thread reads, and silence is normal.
    fed.network.set_read_timeout(None)?;
    Ok(socket)
}

/// Connects to a server, through the proxy that the system names, if there is one.
fn reach(uri: &Uri, host: &str, port: u16) -> io::Result<TcpStream> {
    let proxy = ureq::Proxy::try_from_env().filter(|proxy| {
        let is_usual = proxy.protocol() == ureq::ProxyProtocol::Http;
        is_usual && uri.scheme_str() == Some("wss") && !proxy.is_no_proxy(uri)
    });
    let Some(proxy) = proxy else {
        return dial(host, port);
    };
    let mut network = dial(proxy.host(), proxy.port())?;
    network.set_read_timeout(Some(SLOWEST))?;
    let mut ask = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if let Some(name) = proxy.username() {
        let words = format!("{name}:{}", proxy.password().unwrap_or_default());
        let words = base64::engine::general_purpose::STANDARD.encode(words);
        ask += &format!("Proxy-Authorization: Basic {words}\r\n");
    }
    network.write_all((ask + "\r\n").as_bytes())?;
    // One byte after the other, because what follows is for someone else.
    let (mut answer, mut byte) = (Vec::new(), [0]);
    while !answer.ends_with(b"\r\n\r\n") && answer.len() < 8192 {
        network.read_exact(&mut byte)?;
        answer.push(byte[0]);
    }
    let is_open = answer.split(|byte| *byte == b' ').nth(1) == Some(b"200");
    match is_open {
        true => Ok(network),
        false => Err(io::Error::other("the proxy refused")),
    }
}

fn dial(host: &str, port: u16) -> io::Result<TcpStream> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let mut last = io::Error::from(io::ErrorKind::NotFound);
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, CONNECT) {
            Ok(network) => return Ok(network),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Until the connection ends. The answer is the reason that the server gave.
fn talk(
    mut socket: WebSocket<Line>,
    back: mpsc::Sender<Work>,
    work: &mpsc::Receiver<Work>,
    beat: &str,
    on: &impl Fn(Event) -> bool,
) -> Option<u16> {
    let network = socket.get_mut().fed().network.try_clone().ok()?;
    let mut reader = network.try_clone().ok()?;
    thread::spawn(move || {
        let mut buffer = vec![0; 64 << 10];
        while let Ok(count @ 1..) = reader.read(&mut buffer) {
            if back.send(Work::Read(buffer[..count].to_vec())).is_err() {
                return;
            }
        }
        let _ = back.send(Work::End);
    });
    let mut reason = None;
    if on(Event::Open) {
        let mut heard = Instant::now();
        let mut asked = None;
        // The server can have said something in the same moment as it opened.
        let mut is_new = true;
        loop {
            if std::mem::take(&mut is_new) && !listen(&mut socket, on, &mut reason) {
                break;
            }
            let end = match asked {
                Some(asked) if asked > heard => asked + SILENCE,
                _ => heard + BEAT,
            };
            match work.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Work::Read(bytes)) => {
                    socket.get_mut().fed().read.extend(bytes);
                    (heard, is_new) = (Instant::now(), true);
                }
                Ok(Work::End) => {
                    socket.get_mut().fed().is_over = true;
                    is_new = true;
                }
                Ok(Work::Say(it)) => {
                    let message = match it {
                        Said::Text(text) => Message::text(text),
                        Said::Bytes(bytes) => Message::binary(bytes),
                    };
                    if socket.send(message).is_err() {
                        break;
                    }
                }
                Ok(Work::Close) | Err(RecvTimeoutError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    // Hanging up while the server still answers could lose what was said.
                    let _ = network.shutdown(Shutdown::Write);
                    let end = Instant::now() + GOODBYE;
                    while let Ok(work) = work.recv_timeout(end - Instant::now().min(end)) {
                        if matches!(work, Work::End) {
                            break;
                        }
                    }
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {
                    if asked.is_some_and(|asked| asked > heard)
                        || socket.send(Message::text(beat.to_owned())).is_err()
                    {
                        break;
                    }
                    asked = Some(Instant::now());
                }
            }
        }
    }
    // The first thread still waits for it.
    let _ = network.shutdown(Shutdown::Both);
    reason
}

/// Tells about all messages that are complete. False once it is over.
fn listen(
    socket: &mut WebSocket<Line>,
    on: &impl Fn(Event) -> bool,
    reason: &mut Option<u16>,
) -> bool {
    loop {
        let said = match socket.read() {
            Ok(Message::Text(text)) => Said::Text(text.to_string()),
            Ok(Message::Binary(bytes)) => Said::Bytes(bytes.into()),
            Ok(Message::Close(frame)) => {
                *reason = frame.map(|frame| frame.code.into());
                let _ = socket.flush();
                return false;
            }
            Ok(_) => continue,
            Err(Error::Io(error)) if error.kind() == io::ErrorKind::WouldBlock => return true,
            Err(_) => return false,
        };
        if !on(Event::Said(said)) {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::protocol::CloseFrame;

    fn events(address: &str, protocols: &[&str]) -> (Socket, mpsc::Receiver<Event>) {
        let (sender, events) = mpsc::channel();
        let protocols = protocols.iter().map(|it| it.to_string()).collect();
        let on = move |event| sender.send(event).is_ok();
        (
            Socket::open(address, "app://test", protocols, "ping", on),
            events,
        )
    }

    fn next(events: &mpsc::Receiver<Event>) -> Event {
        events.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    #[allow(clippy::result_large_err)] // The library wants it this way.
    fn talks_in_both_directions() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}/room", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            use tungstenite::handshake::server::{Request, Response};
            let (stream, _) = listener.accept().unwrap();
            let check = |request: &Request, mut answer: Response| {
                assert_eq!(request.headers()["Origin"], "app://test");
                let spoken = request.headers()["Sec-WebSocket-Protocol"].clone();
                answer
                    .headers_mut()
                    .insert("Sec-WebSocket-Protocol", spoken);
                Ok(answer)
            };
            let mut socket = tungstenite::accept_hdr(stream, check).unwrap();
            // Both at once: neither side waits for the other.
            socket.send(Message::binary(vec![7; 1 << 20])).unwrap();
            let heard = socket.read().unwrap();
            socket.send(heard).unwrap();
            let frame = CloseFrame {
                code: 4404.into(),
                reason: "no host".into(),
            };
            socket.close(Some(frame)).unwrap();
            while socket.read().is_ok() {}
        });
        let (socket, events) = events(&address, &["one"]);
        socket.say(Said::Text("été".into()));
        assert_eq!(next(&events), Event::Open);
        assert_eq!(next(&events), Event::Said(Said::Bytes(vec![7; 1 << 20])));
        assert_eq!(next(&events), Event::Said(Said::Text("été".into())));
        assert_eq!(next(&events), Event::Closed(Some(4404)));
        server.join().unwrap();
    }

    #[test]
    fn says_everything_before_it_closes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}/", listener.local_addr().unwrap());
        let (socket, _events) = events(&address, &[]);
        for number in 0..100 {
            socket.say(Said::Text(number.to_string()));
        }
        drop(socket);
        let mut server = tungstenite::accept(listener.accept().unwrap().0).unwrap();
        for number in 0..100 {
            assert_eq!(server.read().unwrap(), Message::text(number.to_string()));
        }
        assert!(matches!(server.read(), Ok(Message::Close(_))));
    }

    #[test]
    fn notices_that_nobody_is_there() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}/", listener.local_addr().unwrap());
        drop(listener);
        let (_socket, events) = events(&address, &[]);
        assert_eq!(next(&events), Event::Closed(None));
    }
}
