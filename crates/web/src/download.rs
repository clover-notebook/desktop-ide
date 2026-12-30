//! Downloads that can be followed and stopped, and that try again.

use clover_words::t;
use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use ureq::Agent;

/// More than anything here has, so that a wrong answer can't fill the memory.
const MOST_BYTES: u64 = 400 << 20;
const TRIES: u32 = 5;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Stopped,
    /// The server doesn't have it.
    Gone,
    /// The server didn't answer, or not until the end.
    Offline(String),
}

/// Gives what a server sends to `take`, and tells `on_bytes` how much came so far, and
/// how much there is if the server says so.
/// Servers have bad moments, mostly with many questions at once, so `take` may have to
/// start again.
pub fn download<T>(
    agent: &Agent,
    address: &str,
    stop: &AtomicBool,
    on_bytes: impl Fn(u64, Option<u64>),
    take: impl Fn(&mut dyn Read) -> io::Result<T>,
) -> Result<T, Failure> {
    download_with_key(agent, address, None, stop, on_bytes, take)
}

/// The same with a key that lets us in. Only this server gets it: where it sends us
/// on to another one, that one doesn't.
pub fn download_with_key<T>(
    agent: &Agent,
    address: &str,
    key: Option<&str>,
    stop: &AtomicBool,
    on_bytes: impl Fn(u64, Option<u64>),
    take: impl Fn(&mut dyn Read) -> io::Result<T>,
) -> Result<T, Failure> {
    let mut tries = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(Failure::Stopped);
        }
        tries += 1;
        let result = ask(agent, address, key).and_then(|(body, all)| {
            let mut body = Counted {
                inner: body.take(MOST_BYTES),
                read: 0,
                all,
                stop,
                on_bytes: &on_bytes,
            };
            take(&mut body).map_err(|error| Failure::Offline(error.to_string()))
        });
        match result {
            Err(_) if stop.load(Ordering::Relaxed) => return Err(Failure::Stopped),
            Err(Failure::Offline(_)) if tries < TRIES => {
                thread::sleep(Duration::from_millis(300) * 2_u32.pow(tries));
            }
            result => return result,
        }
    }
}

fn ask(
    agent: &Agent,
    address: &str,
    key: Option<&str>,
) -> Result<(impl Read + use<>, Option<u64>), Failure> {
    let mut request = agent.get(address);
    if let Some(key) = key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let answer = request
        .call()
        .map_err(|error| Failure::Offline(error.to_string()))?;
    match answer.status().as_u16() {
        200 => {
            let body = answer.into_body();
            let all = body.content_length();
            Ok((body.into_reader(), all))
        }
        404 => Err(Failure::Gone),
        status => Err(Failure::Offline(t!("the server says {status}", status))),
    }
}

struct Counted<'a, R> {
    inner: R,
    read: u64,
    all: Option<u64>,
    stop: &'a AtomicBool,
    on_bytes: &'a dyn Fn(u64, Option<u64>),
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(io::Error::other("stopped"));
        }
        let count = self.inner.read(buffer)?;
        self.read += count as u64;
        (self.on_bytes)(self.read, self.all);
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicU64;

    /// Gives these answers, one after the other.
    fn server(answers: &'static [&'static str]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/file", listener.local_addr().unwrap());
        thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                while !lines.next().unwrap().unwrap().is_empty() {}
                write!(stream, "HTTP/1.1 {answer}").unwrap();
            }
        });
        address
    }

    fn text(body: &mut dyn Read) -> io::Result<String> {
        let mut text = String::new();
        body.read_to_string(&mut text)?;
        Ok(text)
    }

    #[test]
    fn tries_again_and_counts() {
        let address = server(&[
            "503 Busy\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            "200 OK\r\nConnection: close\r\nContent-Length: 9\r\n\r\nhalf",
            "200 OK\r\nConnection: close\r\nContent-Length: 5\r\n\r\nwhole",
        ]);
        let (agent, count) = (crate::agent(false, None), AtomicU64::new(0));
        let on_bytes = |bytes, _| count.store(bytes, Ordering::Relaxed);
        let found = download(&agent, &address, &AtomicBool::new(false), on_bytes, text);
        assert_eq!(found, Ok("whole".to_owned()));
        assert_eq!(count.into_inner(), 5);
    }

    #[test]
    fn only_the_first_server_gets_the_key() {
        /// Answers once and gives back what it was asked.
        fn listen(answer: String) -> (String, thread::JoinHandle<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://{}/file", listener.local_addr().unwrap());
            let asked = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let lines = lines.map(Result::unwrap);
                let asked: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
                write!(stream, "HTTP/1.1 {answer}").unwrap();
                asked.join("\n").to_lowercase()
            });
            (address, asked)
        }
        let end = "Connection: close\r\nContent-Length";
        let (second, by_second) = listen(format!("200 OK\r\n{end}: 4\r\n\r\ntext"));
        let (first, by_first) = listen(format!(
            "302 Found\r\nLocation: {second}\r\n{end}: 0\r\n\r\n"
        ));
        let (agent, stop) = (crate::agent(false, None), AtomicBool::new(false));
        let found = download_with_key(&agent, &first, Some("secret"), &stop, |_, _| {}, text);
        assert_eq!(found, Ok("text".to_owned()));
        assert!(by_first.join().unwrap().contains("bearer secret"));
        assert!(!by_second.join().unwrap().contains("secret"));
    }

    #[test]
    fn gives_up_at_once_if_it_is_gone_or_stopped() {
        let address = server(&["404 No\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"]);
        let (agent, stop) = (crate::agent(false, None), AtomicBool::new(false));
        let found = download(&agent, &address, &stop, |_, _| {}, text);
        assert_eq!(found, Err(Failure::Gone));

        let address = server(&["200 OK\r\nConnection: close\r\nContent-Length: 4\r\n\r\ntext"]);
        let on_bytes = |_, _| stop.store(true, Ordering::Relaxed);
        let found = download(&agent, &address, &stop, on_bytes, text);
        assert_eq!(found, Err(Failure::Stopped));
    }
}
