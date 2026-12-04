# How `tj codex` tracks the thread it starts

A new `tj codex` launch tracks one Codex thread: the oldest root thread it starts. [The session lifecycle design](../../designs/session-lifecycle/tabs-and-work.md#12-the-work) gives the reasons and the options it weighed for when and which thread is bound; this page describes what TJ does. Codex assigns the thread's ID, so TJ finds it by the launch's own UUID, which it puts in the developer instructions it gives Codex. The oldest thread whose rollout holds that exact message is the launch's. A user quotation or a fork can't claim the launch, and the directory and creation time only narrow the search.

## When TJ looks

While Codex runs, TJ asks Codex for the CLI threads' rollout paths about 3 seconds in, and then again after waits that double up to 30 seconds. The first look that finds the thread binds it to the launch. A look that fails, because its app server died or its listing or bind failed, is retried on a new app server after the next wait.

TJ looks once more when Codex exits, and when a hangup or terminate signal reaches the launcher. This last look binds a thread the earlier looks missed, such as one Codex wrote less than 30 seconds before you closed the tab. A launch that ends before Codex has written any thread tracks none. If Codex wrote one that the last look missed, `tj recover` still finds it in Codex's history.

## When the terminal closes

The launcher's one signal handler only records a signal and wakes its event loop. A signal never cancels a bind that has started: a bind that started before the signal finishes, in at most the 15 seconds every bind is allowed, which is above the 10 seconds the listener waits for a busy store. If the running look's bind recorded the thread, the last look has none to bind. A thread first found after a signal is bound only if the last look finishes within 3 seconds.

If a signal arrives before Codex starts, Codex doesn't start and the launch ends as `not-started`. TJ checks for one right before it spawns Codex, but a signal in the few instructions between that check and the spawn can't stop Codex: it starts and, for a new launch, keeps running while TJ looks, because TJ stops Codex only after the look. The launch then ends as `hangup` or `terminated`.

After a signal TJ gives its looking one deadline, 3 seconds from the signal. Looking is listing the threads and running the app server, for the look that ran while Codex did and for the last look. When the deadline passes, TJ cancels the look and kills the app server and everything it started, which is its process group on POSIX and, on Windows, the child processes TJ listed while the server lived. A bind that started after the signal is cancelled at the deadline too: TJ kills its listener and the bind counts as unconfirmed. Then TJ records how the launch ended, which is never skipped. Stopping a Codex that still runs comes after the look and can take up to 2 more seconds. Every look is cancelled after 30 seconds without a signal, the ones that run while Codex does included, so a hung app server start or listing is cut off and retried at the next interval; for the running look the 30 seconds cover starting the app server and its first listing together. A Ctrl+C during the last look, or while the running look is stopping or its bind is awaited, cancels the look, kills the bind's listener before the ending is recorded, and says that the new thread wasn't recorded.

The app servers for these looks, and the `sessions bind` and `sessions end` calls, run in a session or process group of their own, so a hangup or terminate signal sent to the terminal's group doesn't kill them. On Windows they also get a console of their own, with no window, so closing the terminal's console doesn't reach them. The tests don't close a real Windows console, so that part rests on how Windows delivers a console close. The bind and the scans of rollouts run off the event loop. Recording the ending writes to the same database as the bind, so it waits for a locked store too.

## What TJ tells you

A launch holds one session. Threads you start inside it, such as with `/new`, are untracked. At the last look TJ warns on stderr that the launch started more threads than the one it tracks and names the others. If TJ didn't record any thread, because its bind failed, the warning says so and names every thread a look found, the oldest included, even when the last look failed after an earlier one saw them. If a bind's outcome is unknown, because the 3 seconds ended it or the listener timed out, the warning says the listed threads may include the one TJ tracks. Resume one with `tj recover --resume THREAD_UUID`.

TJ says what the looks found only after Codex has stopped, so it never lands on Codex's screen. That includes a Ctrl+C during the last look, which still says what was and wasn't recorded. If you closed the tab there is no terminal to show it, and the names are lost: `tj recover` lists the conversations. When the last look fails or runs out of time, TJ warns that:

- it couldn't look for the new thread, or couldn't record a thread it found, which it names by its ID, when a look while Codex ran failed and nothing recorded the thread later;
- it couldn't record a thread, naming it, with the bind's own error, even if the 3 seconds ended while the app server shut down, or the look was cancelled while its bind was refused. A thread whose bind was refused twice, by the running look and the last look, has one line;
- it couldn't record the new thread, with the look's own error, when the last look failed before it found one;
- it couldn't confirm whether thread X was recorded, naming it, because its bind was cancelled at the deadline or the listener timed out on it, which is one line and not also a failure to record;
- it couldn't check for other threads, when a look while Codex ran had already recorded the thread.

A failed look that a later look made up for is not mentioned. Only when nothing recorded the thread does TJ say that a look while Codex ran couldn't look for it.
