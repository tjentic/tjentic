//! Has Codex load a chat's thread again for a restart, with its project's skills and settings as they
//! are now. The app-server runs on, since it can serve other chats, and the app sees none of it.

use super::{
    Job, Opening, Operation, Origin, Pending, RequestId, Requests, Result, parameters, relay,
};
use display_full_error::DisplayFullErrorExt as _;
use serde_json::{Value, json};
use std::mem;
use uuid::Uuid;

/// A thread Codex has loaded for the app. It can go on after the app closes its chat.
pub(super) struct Loaded {
    /// What the app opened it with.
    params: Value,
    /// TJ's standards it was loaded with, which each compaction puts back.
    standards: Option<String>,
    /// Whether anything was said in it, without which Codex has saved nothing to load again.
    is_begun: bool,
    is_running: bool,
}

impl Loaded {
    pub(super) fn new(
        params: Value,
        standards: Option<String>,
        is_begun: bool,
        is_running: bool,
    ) -> Self {
        Self {
            params,
            standards,
            is_begun,
            is_running,
        }
    }

    pub(super) fn standards(&self) -> Option<&str> {
        self.standards.as_deref()
    }

    /// What loads it again.
    fn again(&self, id: Uuid) -> Result<Value> {
        if !self.is_begun || self.params["ephemeral"] == true {
            return Err("Codex has saved nothing of this chat to open again".into());
        }
        let mut params = self.params.clone();
        parameters::keep_changed(&mut params);
        params["threadId"] = json!(id);
        // The app has them.
        params["excludeTurns"] = json!(true);
        Ok(params)
    }
}

/// A thread that TJ has Codex load again.
pub(super) struct Reopening {
    /// TJ's request that loads it.
    request: RequestId,
    /// Whether Codex was told to unload it, which it would tell the app.
    is_unloading: bool,
    /// What the app sent for it meanwhile.
    held: Vec<Value>,
}

impl<'a> Requests<'a> {
    /// Follow what Codex says of the turn of `thread`.
    pub(super) fn runs(&mut self, thread: Uuid, is_running: bool) {
        if let Some(loaded) = self.loaded.get_mut(&thread) {
            loaded.is_running = is_running;
            loaded.is_begun = true;
        }
    }

    /// Whether a turn of `thread` runs.
    pub(super) fn is_running(&self, thread: Uuid) -> bool {
        self.loaded
            .get(&thread)
            .is_some_and(|loaded| loaded.is_running)
    }

    /// Whether the app asked for a turn of `thread` that Codex has yet to answer.
    pub(super) fn is_starting(&self, thread: Uuid) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::Turn(id) if *id == thread))
    }

    /// Whether `thread` can be unloaded now without ending or losing anything.
    fn is_resting(&self, thread: Uuid) -> bool {
        self.loaded.contains_key(&thread)
            && !self.is_running(thread)
            && !self.is_bringing_standards(thread)
            && !self.is_starting(thread)
            && self.available(thread, Operation::Transition).is_ok()
    }

    /// Prepare the threads that are due a restart and have no turn running.
    pub(super) fn reopen_due(&mut self) {
        let due = self.threads.due();
        let due: Vec<_> = due
            .filter(|id| !self.reopening.contains_key(id) && self.is_resting(*id))
            .collect();
        for thread in due {
            let request = RequestId::Text(Uuid::new_v4().to_string());
            let again = self.loaded[&thread].again(thread);
            let scheduled = again.and_then(|params| {
                let message = json!({"id":request, "method":"thread/resume", "params":params});
                self.schedule(request.clone(), message, None, Origin::Resume(thread))
            });
            match scheduled {
                Ok(_) => {
                    let reopening = Reopening {
                        request,
                        is_unloading: false,
                        held: Vec::new(),
                    };
                    self.reopening.insert(thread, reopening);
                }
                Err(why) => self.threads.restarted(thread, Err(why)),
            }
        }
    }

    /// The thread that `request`, one of TJ's own, loads again.
    pub(super) fn reopens_with(&self, request: &RequestId) -> Option<Uuid> {
        let mut reopening = self.reopening.iter();
        reopening.find_map(|(id, reopening)| (reopening.request == *request).then_some(*id))
    }

    /// Have Codex unload `thread`, which it then loads as the prepared `job` says.
    pub(super) fn unload(&mut self, thread: Uuid, mut job: Job, opening: Result<Opening<'a>>) {
        // A turn that began meanwhile goes on, and the restart waits for its end.
        if !self.is_resting(thread) {
            return self.reopened(thread);
        }
        if let Err(why) = opening.and_then(|opening| self.open(&mut job, opening)) {
            self.threads.restarted(thread, Err(why));
            return self.reopened(thread);
        }
        if let Some(reopening) = self.reopening.get_mut(&thread) {
            reopening.is_unloading = true;
        }
        let request = Uuid::new_v4().to_string();
        self.deliveries.push_back(json!({
            "id":request, "method":"thread/unsubscribe", "params":{"threadId":thread}
        }));
        self.pending
            .insert(RequestId::Text(request), Pending::Unload(job.message));
    }

    /// Whether the app is to hear nothing of `method` about `thread`.
    pub(super) fn hides(&self, thread: Uuid, method: &Value) -> bool {
        self.reopening
            .get(&thread)
            .is_some_and(|reopening| reopening.is_unloading)
            && (method == "thread/closed" || method == "thread/status/changed")
    }

    /// End the restart of `thread` as Codex answered: `reply` says whether it has it loaded.
    pub(super) fn reloaded(&mut self, thread: Uuid, reply: Result<()>) -> Result<()> {
        let is_loaded = reply.is_ok();
        let reply = reply.map_err(|why| {
            let why = why.display_full();
            format!("Codex closed the conversation and couldn't open it again: {why}").into()
        });
        self.threads.restarted(thread, reply);
        if !is_loaded {
            self.closed(thread);
            relay::reply(&json!({"method":"thread/closed", "params":{"threadId":thread}}))?;
        }
        self.reopened(thread);
        Ok(())
    }

    /// Hold `msg` when it is about a thread that TJ has Codex load again.
    pub(super) fn holds(&mut self, msg: &Value) -> bool {
        let thread = super::result_object::<parameters::Subscription>(&msg["params"]);
        let reopening = thread
            .ok()
            .and_then(|on| self.reopening.get_mut(&on.thread_id));
        if let Some(reopening) = reopening {
            reopening.held.push(msg.clone());
            return true;
        }
        false
    }

    /// Go on with what the app sent for `thread` meanwhile.
    fn reopened(&mut self, thread: Uuid) {
        if let Some(mut reopening) = self.reopening.remove(&thread) {
            self.released.extend(mem::take(&mut reopening.held));
        }
    }
}
