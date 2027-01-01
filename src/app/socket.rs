//! Carries what a chat's sessions ask, such as a handoff, a restart or a subagent, from the
//! installed `tj` to the relay that holds the chat's access to its app.

use super::{Access, Ask, Copies, Failure, OpenError, Result, Step};
use crate::ipc::{
    endpoint::SocketPath,
    link::Connector,
    listener,
    runtime::{Runtime, tokio},
};
use display_full_error::DisplayFullErrorExt as _;
use interprocess::local_socket::tokio::{Listener as Socket, Stream, prelude::*};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    sync::oneshot,
    task::{JoinSet, spawn_blocking},
    time::{sleep, timeout},
};
use uuid::Uuid;

/// How long a program that connected has to say what it asks, or to read the answer.
const ASK: Duration = Duration::from_secs(10);
/// How long the relay has to do it, which takes several calls to the app.
const ANSWER: Duration = Duration::from_secs(120);
/// More than an [`Ask`] takes.
const LONGEST: u64 = 1024;

type Read = dyn Fn(Ask) -> Result<Step> + Send + Sync;

fn address(state: &Path, launch: Uuid) -> Result<SocketPath> {
    let endpoint = Runtime::of(state).endpoint()?;
    Ok(endpoint.chat(launch)?)
}

/// A private socket for one open chat. Only the relay holds its access.
pub(crate) struct Listener {
    access: Arc<Mutex<Option<Access>>>,
    /// Dropping it ends the wait for the next request.
    _stop: oneshot::Sender<()>,
    worker: JoinHandle<()>,
}

impl Listener {
    /// Do what each session of this user asks, once `read` finds what the store has for it. Any
    /// program of the user can connect, so nothing it says but the [`Ask`] is used.
    pub(crate) fn start(
        state: &Path,
        launch: Uuid,
        access: Option<Access>,
        read: impl Fn(Ask) -> Result<Step> + Send + Sync + 'static,
    ) -> Result<Self> {
        let endpoint = Runtime::of(state).endpoint()?;
        let address = address(state, launch)?;
        let runtime = tokio()?;
        let socket = {
            let _inside = runtime.enter();
            listener::Listener::options(&endpoint, &address)?.create_tokio()?
        };
        let access = Arc::new(Mutex::new(access));
        let (stop, stopped) = oneshot::channel();
        let shared = Arc::clone(&access);
        let worker = thread::Builder::new().spawn(move || {
            runtime.block_on(serve(
                socket,
                stopped,
                &shared,
                &(Arc::new(read) as Arc<Read>),
            ));
        })?;
        Ok(Self {
            access,
            _stop: stop,
            worker,
        })
    }

    /// Do what is asked later with `access`, or refuse what needs it without any. A request already
    /// on its way keeps what it started with.
    pub(crate) fn replace(&self, access: Option<Access>) {
        *self.access.lock().unwrap_or_else(PoisonError::into_inner) = access;
    }

    /// Take no more requests. The thread ends once each one already taken has its answer, which
    /// can take the app minutes, so only a relay with no chats left waits for it.
    pub(crate) fn stop(self) -> JoinHandle<()> {
        self.worker
    }
}

async fn serve(
    socket: Socket,
    mut stopped: oneshot::Receiver<()>,
    access: &Mutex<Option<Access>>,
    read: &Arc<Read>,
) {
    let mut requests = JoinSet::new();
    let copies = Arc::new(Copies::default());
    loop {
        tokio::select! {
            biased;
            _ = &mut stopped => break,
            Some(_) = requests.join_next() => {}
            accepted = socket.accept() => match accepted {
                Ok(stream) => {
                    let access = access.lock().unwrap_or_else(PoisonError::into_inner).clone();
                    let answer = answer(stream, access, Arc::clone(&copies), Arc::clone(read));
                    requests.spawn(answer);
                }
                // As when the process is out of file handles, which another request can free.
                Err(_) => sleep(Duration::from_millis(100)).await,
            },
        }
    }
    drop(socket);
    while requests.join_next().await.is_some() {}
}

/// Answer one connection. Each has a task of its own, so a program that says nothing holds up no
/// other.
async fn answer(stream: Stream, access: Option<Access>, copies: Arc<Copies>, read: Arc<Read>) {
    let mut stream = BufReader::new(stream);
    let done = async {
        let mut line = String::new();
        timeout(ASK, (&mut stream).take(LONGEST).read_line(&mut line)).await??;
        let ask: Ask = serde_json::from_str(&line)?;
        let closed = "this chat's app gave TJ no access to its chats";
        if access.is_none() && ask.is_for_app() {
            return Err(closed.into());
        }
        if ask == Ask::Access {
            return Ok(String::new());
        }
        spawn_blocking(move || match (read(ask)?, access) {
            (Step::Done, _) => Ok(String::new()),
            (Step::Open(open), Some(mut access)) => access.0.open(&open, &copies),
            (Step::GoOn(go_on), Some(mut access)) => access.0.go_on(&go_on),
            (Step::Open(_) | Step::GoOn(_), None) => Err(closed.into()),
        })
        .await?
    }
    .await
    .map_err(|error: Failure| error.display_full().to_string());
    let reply = format!("{}\n", serde_json::json!(done));
    let _ = timeout(ASK, async {
        stream.write_all(reply.as_bytes()).await?;
        stream.flush().await
    })
    .await;
}

pub(super) fn send(state: &Path, launch: Uuid, ask: Ask) -> std::result::Result<String, OpenError> {
    let address = address(state, launch).map_err(OpenError::Locate)?;
    let endpoint = Runtime::of(state)
        .endpoint()
        .map_err(|error| OpenError::Locate(error.into()))?;
    let runtime = tokio().map_err(|error| OpenError::Locate(error.into()))?;
    runtime.block_on(async {
        let stream = Connector::open(&address).await?;
        if !stream.peer_creds().is_ok_and(|peer| endpoint.serves(peer)) {
            return Err(OpenError::Stranger);
        }
        let mut stream = BufReader::new(stream);
        let request = format!("{}\n", serde_json::to_string(&ask)?);
        stream.write_all(request.as_bytes()).await?;
        let mut response = String::new();
        timeout(ANSWER, stream.read_line(&mut response))
            .await
            .map_err(std::io::Error::from)??;
        let result: std::result::Result<String, String> = serde_json::from_str(&response)?;
        result.map_err(OpenError::Refused)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn access() -> Option<Access> {
        // Nothing listens there, and no case below gets as far as the app.
        let server =
            serde_json::json!({"url":"http://127.0.0.1:9/","headers":{"Authorization":"fixture"}});
        Access::read(&server)
    }

    fn refused(answer: std::result::Result<String, OpenError>) -> String {
        match answer {
            Err(OpenError::Refused(why)) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_silent_program_holds_up_no_handoff() {
        let state = tempfile::tempdir().unwrap();
        let (launch, transfer) = (Uuid::new_v4(), Uuid::new_v4());
        let _listener = Listener::start(state.path(), launch, access(), move |asked| {
            assert_eq!(asked, Ask::Open(transfer));
            Err("read the offer".into())
        })
        .unwrap();
        let address = address(state.path(), launch).unwrap();
        let runtime = tokio().unwrap();
        let _silent = runtime.block_on(Connector::open(&address)).unwrap();

        assert_eq!(
            refused(send(state.path(), launch, Ask::Open(transfer))),
            "read the offer"
        );
    }

    #[test]
    fn a_stopped_chat_finishes_the_handoff_it_took_without_anyone_waiting() {
        let state = tempfile::tempdir().unwrap();
        let launch = Uuid::new_v4();
        let (taken, take) = mpsc::channel();
        let (release, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let listener = Listener::start(state.path(), launch, access(), move |_| {
            taken.send(()).unwrap();
            wait.lock().unwrap().recv().unwrap();
            Err("the app answered".into())
        })
        .unwrap();
        thread::scope(|scope| {
            let sent = scope.spawn(|| send(state.path(), launch, Ask::Open(Uuid::new_v4())));
            take.recv_timeout(ASK).unwrap();

            let worker = listener.stop();
            assert!(!worker.is_finished());
            release.send(()).unwrap();

            assert_eq!(refused(sent.join().unwrap()), "the app answered");
            worker.join().unwrap();
        });
    }

    #[test]
    fn a_chat_that_lost_its_access_asks_for_no_offer() {
        let state = tempfile::tempdir().unwrap();
        let launch = Uuid::new_v4();
        let listener =
            Listener::start(state.path(), launch, access(), |_| panic!("read an offer")).unwrap();
        listener.replace(None);

        let why = refused(send(state.path(), launch, Ask::GoOn(Uuid::new_v4())));

        assert!(why.contains("no access"), "{why}");
    }
}
