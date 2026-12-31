//! Runs the shared relay loop between an app and its agent, passing messages in both directions
//! through the client's protocol handler.

use super::{Relay, Result};
use crate::{
    development::CommandExt as _,
    processes::{
        child::{Child, Seat},
        ending,
        signals::{Endings, Work},
    },
    worktree::CommandExt as _,
};
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, Write},
    process::{ChildStdin, Command, ExitCode, Stdio},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};

pub(in crate::agents) trait Handler {
    /// Only a protocol that holds an app's messages back needs these: the next one to send, and
    /// whether any is still held.
    fn ready(&mut self) -> Result<Option<Delivery>> {
        Ok(None)
    }
    fn preparing(&self) -> bool {
        false
    }
    /// A finite input stream can still have a long-running final turn.
    fn drain_limit(&self) -> Option<Duration> {
        None
    }

    fn app(&mut self, message: serde_json::Result<Value>) -> Result<Delivery>;
    fn agent(&mut self, message: &Value) -> Result<Delivery>;
}

pub(in crate::agents) enum Delivery {
    Pass,
    Replace(Value),
    /// The first message, then the one that came, or the second in its place.
    Prepend(Value, Option<Value>),
    Consumed,
    Stop(ExitCode),
}

impl Delivery {
    fn write(self, bytes: &[u8], mut out: impl Write) -> Result<Option<ExitCode>> {
        match self {
            Self::Pass => out.write_all(bytes)?,
            Self::Replace(message) => out.write_all(format!("{message}\n").as_bytes())?,
            Self::Prepend(first, message) => {
                out.write_all(format!("{first}\n").as_bytes())?;
                match message {
                    Some(message) => out.write_all(format!("{message}\n").as_bytes())?,
                    None => out.write_all(bytes)?,
                }
            }
            Self::Consumed => return Ok(None),
            Self::Stop(code) => return Ok(Some(code)),
        }
        out.flush()?;
        Ok(None)
    }
}

pub(in crate::agents) fn run(
    relay: &Relay,
    command: Command,
    mut handler: impl Handler,
) -> Result<ExitCode> {
    let mut pipes = Pipes::start(command)?;
    let _ = relay.ended.set(pipes.endings.shared_flag());
    loop {
        if let Some(input) = pipes.input.as_mut()
            && let Some(delivery) = handler.ready()?
            && let Some(code) = delivery.write(&[], input)?
        {
            return Ok(code);
        }
        let stop = match pipes.receive(handler.drain_limit(), handler.preparing())? {
            Event::Tick => continue,
            Event::App(bytes) => {
                let delivery = handler.app(serde_json::from_slice(&bytes))?;
                let input = pipes.input.as_mut().ok_or("agent input is closed")?;
                delivery.write(&bytes, input)?
            }
            Event::Agent(bytes) => {
                let delivery = match serde_json::from_slice(&bytes) {
                    Ok(message) => handler.agent(&message)?,
                    Err(_) => Delivery::Pass,
                };
                delivery.write(&bytes, io::stdout().lock())?
            }
            Event::Closed | Event::Exited => return pipes.finish(),
            Event::Failed(error) => return Err(error.into()),
        };
        if let Some(code) = stop {
            return Ok(code);
        }
    }
}

enum Event {
    Tick,
    App(Vec<u8>),
    Agent(Vec<u8>),
    Closed,
    Exited,
    Failed(io::Error),
}

fn read(
    input: impl io::Read + Send + 'static,
    send: SyncSender<Event>,
    line: fn(Vec<u8>) -> Event,
    end: Event,
) {
    thread::spawn(move || {
        let mut input = BufReader::new(input);
        loop {
            let mut bytes = Vec::new();
            match input.read_until(b'\n', &mut bytes) {
                Ok(0) => {
                    let _ = send.send(end);
                    break;
                }
                Ok(_) => {
                    if send.send(line(bytes)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = send.send(Event::Failed(e));
                    break;
                }
            }
        }
    });
}

/// One reader in each direction keeps a full pipe from blocking the other.
struct Pipes {
    child: Option<Child>,
    input: Option<ChildStdin>,
    events: Receiver<Event>,
    endings: Endings,
    eof: bool,
    deadline: Option<Instant>,
}
impl Pipes {
    fn start(mut command: Command) -> Result<Self> {
        super::isolate(&mut command);
        command
            .without_repository()
            .on_own_profiles()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // The callback handles cross-session refusals. Accepting one here
        // would terminate every chat sharing this relay.
        let endings = Endings::take(Work::Service, |_| false)?;
        let mut child = Child::start(command, Seat::Apart)?;
        let (input, output) = child.take_pipes().ok_or("cannot open agent pipes")?;
        let (tx, events) = mpsc::sync_channel(64);
        read(io::stdin(), tx.clone(), Event::App, Event::Closed);
        read(output, tx, Event::Agent, Event::Exited);
        Ok(Self {
            child: Some(child),
            input: Some(input),
            events,
            endings,
            eof: false,
            deadline: None,
        })
    }
    fn receive(&mut self, drain: Option<Duration>, preparing: bool) -> Result<Event> {
        loop {
            if self.eof && !preparing && self.input.take().is_some() {
                self.deadline = drain.map(|limit| Instant::now() + limit);
            }
            if self.endings.asked() || self.deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(Event::Exited);
            }
            match self.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Closed) => {
                    // Drain through the protocol handler. The app can close its input
                    // while a request (including our own initialization) is in flight.
                    self.eof = true;
                }
                Ok(event) => return Ok(event),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(Event::Exited),
                Err(mpsc::RecvTimeoutError::Timeout) => return Ok(Event::Tick),
            }
        }
    }

    fn finish(&mut self) -> Result<ExitCode> {
        self.input.take();
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && !self.endings.asked() {
            if let Some(status) = self.child.as_mut().ok_or("missing client")?.try_wait()? {
                return Ok(status
                    .code()
                    .and_then(|c| u8::try_from(c).ok())
                    .map_or(ExitCode::FAILURE, ExitCode::from));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(ExitCode::SUCCESS)
    }
}
impl Drop for Pipes {
    fn drop(&mut self) {
        self.input.take();
        if let Some(child) = self.child.take() {
            let _ = ending::end(vec![child]);
        }
    }
}
