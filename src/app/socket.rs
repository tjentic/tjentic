//! Carries local handoff requests from TJ to the relay that holds the sending thread's app
//! access.

use super::{Access, Open, OpenError, Result};
use crate::{
    folders::Folders,
    ipc::{endpoint::SocketPath, listener, runtime::Runtime},
};
use interprocess::local_socket::{
    GenericFilePath, ListenerNonblockingMode, Stream, ToFsName, prelude::*,
};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use uuid::Uuid;

fn address(state: &Path, launch: Uuid) -> Result<SocketPath> {
    let endpoint = Runtime::of(state).endpoint()?;
    Ok(endpoint.chat(launch)?)
}

/// A private socket for one open chat. Only the relay holds its access.
pub(crate) struct Listener {
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Listener {
    /// Stop taking new handoffs without waiting for a pending app reply.
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn listen(launch: Uuid, access: Option<Access>) -> Result<Option<Listener>> {
    let Some(Access(mut access)) = access else {
        return Ok(None);
    };
    let folders = Folders::from_environment()?;
    let state = folders.state()?;
    let endpoint = Runtime::of(state).endpoint()?;
    let address = address(state, launch)?;
    let socket = listener::Listener::options(&endpoint, &address)?.create_sync()?;
    socket.set_nonblocking(ListenerNonblockingMode::Accept)?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stop);
    let worker = thread::Builder::new().spawn(move || {
        while !stopping.load(Ordering::Acquire) {
            match socket.accept() {
                Ok(mut stream) => {
                    if stopping.load(Ordering::Acquire) {
                        break;
                    }
                    let result = (|| -> Result<String> {
                        stream.set_recv_timeout(Some(Duration::from_secs(10)))?;
                        let mut line = String::new();
                        BufReader::new(&stream).read_line(&mut line)?;
                        access.open(&serde_json::from_str(&line)?)
                    })()
                    .map_err(|e| e.to_string());
                    let _ = writeln!(stream, "{}", serde_json::json!(result));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::park_timeout(Duration::from_millis(100));
                }
                Err(_) => break,
            }
        }
    })?;
    Ok(Some(Listener {
        stop,
        worker: Some(worker),
    }))
}

pub(super) fn send(
    state: &Path,
    launch: Uuid,
    request: &Open,
) -> std::result::Result<String, OpenError> {
    let address = address(state, launch).map_err(OpenError::Locate)?;
    let mut stream = Stream::connect(address.as_path().to_fs_name::<GenericFilePath>()?)?;
    stream.set_recv_timeout(Some(Duration::from_secs(120)))?;
    writeln!(stream, "{}", serde_json::to_string(request)?)?;
    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response)?;
    let result: std::result::Result<String, String> = serde_json::from_str(&response)?;
    result.map_err(OpenError::Refused)
}
