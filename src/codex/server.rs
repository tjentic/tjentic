//! A `codex app-server` that TJ starts, asks what it needs and closes.

use std::{
    io::{self, BufRead, BufReader, Write},
    process::{ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;
use thiserror::Error;

use super::wire::{
    Call, Capabilities, ClientInfo, Failure, Incoming, Initialize, Initialized, Request,
};
use crate::{
    domain::session::Group,
    processes::{
        child::{Child, Seat, StartError},
        ending,
    },
};

/// How long Codex has to answer one request.
const PATIENCE: Duration = Duration::from_mins(1);
/// How long a closed server has to exit before it is ended.
const CLOSING: Duration = Duration::from_secs(2);
/// How often a closing server is checked.
const POLL: Duration = Duration::from_millis(20);

/// The app-server didn't answer as its protocol says.
#[derive(Debug, Error)]
pub enum ServerError {
    /// It couldn't be started.
    #[error("cannot start Codex's app-server")]
    Start(#[source] StartError),
    /// It started without the pipes TJ talks over.
    #[error("Codex's app-server started without its pipes")]
    Pipes,
    /// A request couldn't be written.
    #[error("cannot send {method} to Codex")]
    Send {
        /// The method.
        method: &'static str,
        /// Why.
        source: io::Error,
    },
    /// No answer came in time.
    #[error("Codex timed out during {0}")]
    Timeout(&'static str),
    /// The server closed its output first.
    #[error("Codex exited before answering {0}")]
    Exited(&'static str),
    /// The server asked TJ something, which needs a person's answer TJ can't give.
    #[error("Codex asked for {request} during {method}, which TJ can't answer")]
    Input {
        /// TJ's method.
        method: &'static str,
        /// The server's.
        request: String,
    },
    /// Codex refused the request.
    #[error("Codex refused {method}: {message}")]
    Rejected {
        /// The method.
        method: &'static str,
        /// Codex's message.
        message: String,
    },
    /// The answer isn't what the protocol describes.
    #[error("Codex answered {method} with something TJ can't read")]
    Invalid {
        /// The method.
        method: &'static str,
        /// What didn't fit.
        source: serde_json::Error,
    },
}

/// A running `codex app-server`, in a process group of its own, closed and ended when dropped.
pub struct Server {
    child: Option<Child>,
    input: Option<ChildStdin>,
    lines: Receiver<io::Result<String>>,
    next: u64,
}

impl Server {
    /// Start `codex`, with the settings it already has, as an app-server, and shake hands as
    /// this `version` of TJ. Its errors are dropped: TJ reads only its answers.
    pub fn start(mut codex: Command, version: &str) -> Result<Self, ServerError> {
        codex
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = Child::start(codex, Seat::Apart).map_err(ServerError::Start)?;
        let (input, output) = child.take_pipes().ok_or(ServerError::Pipes)?;
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            child: Some(child),
            input: Some(input),
            lines,
            next: 0,
        };
        server.call(&Initialize {
            client_info: ClientInfo {
                name: "tjentic",
                title: "TJentic",
                version: version.to_owned(),
            },
            capabilities: Capabilities {
                experimental_api: true,
            },
        })?;
        server.write(Initialize::METHOD, &Initialized::NOTIFICATION)?;
        Ok(server)
    }

    /// Its process group, to record under the session process while it runs.
    pub fn group(&self) -> Option<Group> {
        self.child.as_ref().map(Child::group)
    }

    /// Send `call` and read its answer, skipping notifications. A request of the server's own
    /// fails the call, since none of TJ's calls should raise one.
    pub fn call<C: Call>(&mut self, call: &C) -> Result<C::Answer, ServerError> {
        let method = C::METHOD;
        self.next += 1;
        let id = self.next;
        self.write(
            method,
            &Request {
                id,
                method,
                params: call,
            },
        )?;
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(Ok(line)) => line,
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(ServerError::Exited(method));
                }
                Err(RecvTimeoutError::Timeout) => return Err(ServerError::Timeout(method)),
            };
            let invalid = |source| ServerError::Invalid { method, source };
            let incoming: Incoming = serde_json::from_str(&line).map_err(invalid)?;
            match (incoming.id, incoming.method) {
                (Some(_), Some(request)) => return Err(ServerError::Input { method, request }),
                (Some(Value::Number(answered)), None) if answered.as_u64() == Some(id) => {
                    if let Some(Failure { message }) = incoming.error {
                        return Err(ServerError::Rejected { method, message });
                    }
                    return serde_json::from_value(incoming.result.unwrap_or(Value::Null))
                        .map_err(invalid);
                }
                _ => {}
            }
        }
    }

    /// Write one message as a line.
    fn write(
        &mut self,
        method: &'static str,
        message: &impl serde::Serialize,
    ) -> Result<(), ServerError> {
        let send = |source| ServerError::Send { method, source };
        let input = self
            .input
            .as_mut()
            .ok_or_else(|| send(io::ErrorKind::BrokenPipe.into()))?;
        let mut line = serde_json::to_vec(message).map_err(|error| send(error.into()))?;
        line.push(b'\n');
        input
            .write_all(&line)
            .and_then(|()| input.flush())
            .map_err(send)
    }

    /// Close its input, which ends it, give it two seconds to exit, then end its group, with
    /// anything it left running.
    pub fn close(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        drop(self.input.take());
        let Some(mut child) = self.child.take() else {
            return;
        };
        let deadline = Instant::now() + CLOSING;
        while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
            thread::sleep(POLL);
        }
        // Best effort: what can't be ended is logged by nothing, and the runtime's sweep of
        // recorded groups is the last resort.
        let _ = ending::end(vec![child]);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shut();
    }
}
