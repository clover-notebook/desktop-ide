//! A language server: a program that answers questions about code, by the protocol
//! that VS Code made (LSP). Nothing here is about C or C++.

use std::collections::HashMap;
use std::io::{self, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use clover_wire::{read, write};
use clover_words::t;
use lsp_types::notification::{self, Notification};
use lsp_types::request::{self, Request};
use lsp_types::{
    ExecuteCommandParams, InitializeResult, OptionalVersionedTextDocumentIdentifier,
    ProgressParams, PublishDiagnosticsParams, Range, ServerCapabilities, WorkspaceEdit,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// How long a server may take to say goodbye.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum Event {
    Ready(Box<ServerCapabilities>),
    Diagnostics(PublishDiagnosticsParams),
    Progress(ProgressParams),
    /// Only clangd knows this one.
    LeftOut(LeftOut),
    /// It stopped without being asked to.
    Ended,
}

/// The lines of a file that aren't compiled, because an `#if` leaves them out.
#[derive(Debug, Deserialize)]
pub struct LeftOut {
    #[serde(rename = "textDocument")]
    pub text_document: OptionalVersionedTextDocumentIdentifier,
    pub regions: Vec<Range>,
}

/// Greets a server with more than what the protocol has.
enum Hello {}

impl Request for Hello {
    type Params = Value;
    type Result = InitializeResult;
    const METHOD: &'static str = request::Initialize::METHOD;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The server has ended.
    Gone,
    /// It can't answer, and says why.
    Refused(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Gone => formatter.write_str(t("clangd has stopped")),
            Self::Refused(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for Failure {}

type Reply = async_channel::Sender<Result<Value, Failure>>;
/// `None` once the server has ended, so that nobody waits for it any more.
type Waiting = Arc<Mutex<Option<HashMap<i64, Reply>>>>;

type Wanted = Arc<Mutex<Option<WorkspaceEdit>>>;

pub struct Server {
    outgoing: mpsc::Sender<Value>,
    waiting: Waiting,
    next: AtomicI64,
    /// The last change that the server wanted to make by itself.
    wanted: Wanted,
    child: Mutex<Option<Child>>,
}

impl Server {
    /// `on_event` is called from another thread.
    pub fn start(
        mut command: Command,
        initialize: Value,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // It writes a diary there, which nobody reads.
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other(t("the server has no input or output")));
        };
        let waiting: Waiting = Arc::new(Mutex::new(Some(HashMap::new())));
        let (outgoing, messages) = mpsc::channel();
        let wanted = Wanted::default();
        let server = Self {
            outgoing: outgoing.clone(),
            waiting: waiting.clone(),
            next: AtomicI64::new(1),
            wanted: wanted.clone(),
            child: Mutex::new(Some(child)),
        };

        let hello = server.request::<Hello>(initialize);
        // The first message goes out alone: the others have to wait for its answer.
        let (ready, is_ready) = mpsc::channel();
        thread::spawn(move || write_all(input, &messages, &is_ready));
        let reader = move || {
            let mut output = BufReader::new(output);
            let mut hello = Some((hello, ready));
            while let Some(message) = read(&mut output) {
                receive(message, &waiting, &wanted, &outgoing, &on_event);
                if let Some((answer, _)) = &hello
                    && let Some(result) = answer.now()
                {
                    let Ok(result) = result else { break };
                    on_event(Event::Ready(Box::new(result.capabilities)));
                    // Dropping the sender lets the other thread go on.
                    hello = None;
                }
            }
            lock(&waiting).take();
            on_event(Event::Ended);
        };
        thread::spawn(reader);
        Ok(server)
    }

    /// Dropping the answer before it came tells the server that nobody needs it.
    pub fn request<R: Request>(&self, params: R::Params) -> Answer<R::Result> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = async_channel::bounded(1);
        if let Some(waiting) = lock(&self.waiting).as_mut() {
            waiting.insert(id, reply);
            let message =
                json!({"jsonrpc": "2.0", "id": id, "method": R::METHOD, "params": params});
            let _ = self.outgoing.send(message);
        }
        Answer {
            id,
            waiting: self.waiting.clone(),
            outgoing: self.outgoing.clone(),
            result,
            kind: std::marker::PhantomData,
        }
    }

    /// What a command of the server would change. Only one may be asked at a time.
    pub async fn change_of(
        &self,
        command: lsp_types::Command,
    ) -> Result<Option<WorkspaceEdit>, Failure> {
        lock(&self.wanted).take();
        let answer = self.request::<request::ExecuteCommand>(ExecuteCommandParams {
            command: command.command,
            arguments: command.arguments.unwrap_or_default(),
            work_done_progress_params: Default::default(),
        });
        answer.get().await?;
        Ok(lock(&self.wanted).take())
    }

    /// Ends it at once, for when the app closes. A busy server would go on for seconds, and
    /// on Windows nobody could remove or replace its file meanwhile.
    pub fn end(&self) {
        if let Some(mut child) = lock(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn notify<N: Notification>(&self, params: N::Params) {
        let _ = self.outgoing.send(notice::<N>(params));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self
            .outgoing
            .send(json!({"jsonrpc": "2.0", "id": 0, "method": request::Shutdown::METHOD}));
        self.notify::<notification::Exit>(());
        let Some(mut child) = lock(&self.child).take() else {
            return;
        };
        thread::spawn(move || {
            for _ in 0..PATIENCE.as_millis() / 50 {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// What the server will say, in the end.
pub struct Answer<T> {
    id: i64,
    waiting: Waiting,
    outgoing: mpsc::Sender<Value>,
    result: async_channel::Receiver<Result<Value, Failure>>,
    kind: std::marker::PhantomData<fn() -> T>,
}

impl<T: serde::de::DeserializeOwned> Answer<T> {
    fn read(result: Result<Value, Failure>) -> Result<T, Failure> {
        serde_json::from_value(result?).map_err(|error| Failure::Refused(error.to_string()))
    }

    fn now(&self) -> Option<Result<T, Failure>> {
        self.result.try_recv().ok().map(Self::read)
    }

    pub async fn get(self) -> Result<T, Failure> {
        let result = self.result.recv().await;
        Self::read(result.unwrap_or(Err(Failure::Gone)))
    }

    /// For tests and threads that have nothing else to do.
    pub fn wait(self) -> Result<T, Failure> {
        let result = self.result.recv_blocking();
        Self::read(result.unwrap_or(Err(Failure::Gone)))
    }
}

impl<T> Drop for Answer<T> {
    fn drop(&mut self) {
        let unanswered = lock(&self.waiting)
            .as_mut()
            .is_some_and(|waiting| waiting.remove(&self.id).is_some());
        if unanswered {
            let id = lsp_types::CancelParams {
                id: lsp_types::NumberOrString::Number(self.id as i32),
            };
            let _ = self.outgoing.send(notice::<notification::Cancel>(id));
        }
    }
}

fn notice<N: Notification>(params: N::Params) -> Value {
    json!({"jsonrpc": "2.0", "method": N::METHOD, "params": params})
}

/// A thread that stopped in the middle doesn't make the list wrong.
fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write_all(mut input: impl Write, messages: &mpsc::Receiver<Value>, ready: &mpsc::Receiver<()>) {
    let mut first = true;
    for message in messages {
        if write(&mut input, &message).is_err() {
            return;
        }
        if first {
            first = false;
            // This ends once the answer was read, or the server has ended.
            let _ = ready.recv();
            let hello = notice::<notification::Initialized>(lsp_types::InitializedParams {});
            if write(&mut input, &hello).is_err() {
                return;
            }
        }
        if message["method"] == notification::Exit::METHOD {
            return;
        }
    }
}

fn receive(
    mut message: Value,
    waiting: &Waiting,
    wanted: &Wanted,
    outgoing: &mpsc::Sender<Value>,
    on_event: &impl Fn(Event),
) {
    let method = message["method"].as_str().map(str::to_owned);
    match (method.as_deref(), message.get("id").cloned()) {
        (None, Some(id)) => {
            let reply = id
                .as_i64()
                .and_then(|id| lock(waiting).as_mut()?.remove(&id));
            let result = match message.get("error") {
                Some(error) => Err(Failure::Refused(
                    error["message"]
                        .as_str()
                        .unwrap_or(t("no reason"))
                        .to_owned(),
                )),
                None => Ok(message["result"].take()),
            };
            if let Some(reply) = reply {
                let _ = reply.try_send(result);
            }
        }
        // The server asks us, for example whether it may show how far it is. It
        // would wait forever for an answer that doesn't come.
        (Some(method), Some(id)) => {
            let answer = if method == request::WorkDoneProgressCreate::METHOD {
                json!({"jsonrpc": "2.0", "id": id, "result": null})
            } else if method == request::ApplyWorkspaceEdit::METHOD {
                // It goes to the one who asked for the change and decides about it.
                *lock(wanted) = serde_json::from_value(message["params"]["edit"].take()).ok();
                json!({"jsonrpc": "2.0", "id": id, "result": {"applied": true}})
            } else {
                let error = json!({"code": -32601, "message": t("not supported")});
                json!({"jsonrpc": "2.0", "id": id, "error": error})
            };
            let _ = outgoing.send(answer);
        }
        (Some(method), None) => {
            let params = message["params"].take();
            let event = match method {
                notification::PublishDiagnostics::METHOD => {
                    serde_json::from_value(params).ok().map(Event::Diagnostics)
                }
                notification::Progress::METHOD => {
                    serde_json::from_value(params).ok().map(Event::Progress)
                }
                "textDocument/inactiveRegions" => {
                    serde_json::from_value(params).ok().map(Event::LeftOut)
                }
                _ => None,
            };
            if let Some(event) = event {
                on_event(event);
            }
        }
        (None, None) => {}
    }
}
