//! `dffy comments listen`, a coding agent's session waiting for what viewers
//! hand over, and `dffy comments listening`, what the session says it did.
//!
//! An agent's monitor runs `listen` and takes its exit, whatever the status,
//! for something to react to. So it only ends with its session or when
//! `dffy daemon stop --all` ends it, and waits out everything else: no
//! repository, no dffyd, one too old to know it.

use std::collections::HashSet;
use std::io::{self, Write as _};
use std::ops::Range;
use std::path::Path;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use super::client::{self, Client};
use super::{WALKTHROUGH, number, object, text};
use crate::Error;
use crate::plugin::json::{self, Value};

/// The wait before connecting again, doubling to the end while connections
/// don't last.
pub(super) const BACKOFF: Range<Duration> = Duration::from_millis(100)..Duration::from_secs(30);
/// How long [`listening`] waits for dffyd: an agent waits for its hooks.
const REPORT: Duration = Duration::from_secs(1);

/// `dffy comments listen`: prints each prompt handed over in `dir`'s working
/// tree as a line, that for a walkthrough too when it `explains` its change.
/// A session that reviews is handed nothing: what it found would come back
/// for it to fix.
///
/// # Errors
///
/// When stdout can't be written.
pub(crate) fn listen(
    dir: Option<&Path>,
    (name, key): (&str, Option<&str>),
    explains: bool,
) -> Result<ExitCode, Error> {
    thread::Builder::new()
        .name("dffy-session".into())
        .spawn(|| {
            if session::ended() {
                leave();
            }
        })?;
    let Some(worktree) = place(dir).filter(|_| !crate::agents::in_review()) else {
        loop {
            thread::park();
        }
    };
    let mut params = vec![
        ("worktree", text(worktree)),
        ("pid", number(u64::from(std::process::id()))),
    ];
    params.extend(key.map(|k| ("key", text(k))));
    let takes = explains.then(|| text(WALKTHROUGH)).into_iter().collect();
    params.push(("takes", Value::Array(takes)));
    let params = object(params);
    let mut said = HashSet::new();
    let mut wait = BACKOFF.start;
    loop {
        let since = Instant::now();
        match client::connect_or_start(name) {
            Ok(mut client) => {
                if attend(&mut client, &params, &mut said)? {
                    return Ok(ExitCode::SUCCESS);
                }
            }
            Err(e) => say(
                &mut said,
                format!("dffyd can't be reached ({e}); trying again"),
            ),
        }
        if since.elapsed() >= BACKOFF.end {
            wait = BACKOFF.start;
        }
        thread::sleep(wait);
        wait = (wait * 2).min(BACKOFF.end);
    }
}

/// The working tree `dir`, or the current directory, is in, as viewers
/// register theirs. Outside of any it's the directory itself, which no viewer
/// has: a session there may move into one.
fn place(dir: Option<&Path>) -> Option<String> {
    let dir = crate::base_dir(dir).ok()?;
    let place = client::worktree_of(&dir).unwrap_or_else(|| dir.canonicalize().unwrap_or(dir));
    place.into_os_string().into_string().ok()
}

/// Prints the prompts handed over on `client` until its dffyd is gone, or
/// until it says to stop listening, which is true.
fn attend(client: &mut Client, params: &Value, said: &mut HashSet<String>) -> io::Result<bool> {
    loop {
        match client.call("comments/listen", params.clone()) {
            Ok(result) => {
                let Some(prompt) = result.get("prompt").and_then(Value::as_str) else {
                    return Ok(false);
                };
                let mut out = io::stdout().lock();
                writeln!(out, "{}", crate::render::plain(prompt))?;
                out.flush()?;
            }
            Err(fault) if fault.code == "unknown_method" => {
                say(
                    said,
                    "the running dffyd is older than this dffy and can't hand over threads; \
                     replace it with: dffy daemon stop"
                        .to_owned(),
                );
                client.wait_gone();
                return Ok(false);
            }
            Err(fault) if fault.code == "stopped" => {
                say(said, fault.message);
                return Ok(true);
            }
            Err(_) => return Ok(false),
        }
    }
}

/// Says `message` on stderr, once.
fn say(said: &mut HashSet<String>, message: String) {
    if !said.contains(&message) {
        writeln!(
            io::stderr().lock(),
            "dffy: {}",
            crate::render::plain(&message)
        )
        .ok();
        said.insert(message);
    }
}

/// What `dffy comments listening` tells of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Told {
    /// It was prompted, where it is.
    Prompted,
    /// It edited a file. Where isn't told, as a subagent may edit in a
    /// working tree of its own.
    Edited,
    /// Where it is.
    Moved,
    /// What it's called, from the list of sessions on stdin.
    Called,
}

/// `dffy comments listening`: [`tell`] with what's on stdin, which is read
/// for a list of sessions, or when it's a `hook`.
pub(crate) fn listening(dir: Option<&Path>, key: &str, told: Told, hook: bool) {
    let input = if hook || told == Told::Called {
        crate::asked::input()
    } else {
        None
    };
    tell(dir, key, told, input.as_deref());
}

/// Tells dffyd `told` of the session listening with `key`. `input` is the
/// list of sessions for [`Told::Called`]. Otherwise it's a hook's JSON, which
/// says where the session is unless `dir` does. Nobody may be listening, so a
/// failure is nothing to say.
pub(crate) fn tell(dir: Option<&Path>, key: &str, told: Told, input: Option<&[u8]>) {
    let mut params = vec![("key", text(key))];
    match told {
        Told::Edited => params.push(("edited", Value::Bool(true))),
        Told::Called => match input.and_then(|list| title(list, key)) {
            Some(title) => params.push(("title", text(title))),
            None => return,
        },
        Told::Prompted | Told::Moved => {
            if told == Told::Prompted {
                params.push(("edited", Value::Bool(false)));
            }
            let input = input.and_then(|input| json::parse(input).ok());
            let of = |key| input.as_ref()?.get(key)?.as_str();
            // A subagent may be in a working tree of its own.
            if of("agent_id").is_none() {
                let place = place(dir.or_else(|| of("cwd").map(Path::new)));
                params.extend(place.map(|place| ("worktree", text(place))));
            }
        }
    }
    let Ok(Some(mut client)) = client::connect_within("dffy comments", REPORT) else {
        return;
    };
    client.call("comments/listening", object(params)).ok();
}

/// The `name` of the session whose `pid` is `key` in `list`, a JSON array of
/// sessions.
fn title(list: &[u8], key: &str) -> Option<String> {
    let list = json::parse(list).ok()?;
    let is_it = |of: &&Value| {
        let pid = of.get("pid").and_then(Value::as_usize);
        pid.is_some_and(|pid| pid.to_string() == key)
    };
    let name = list.as_array()?.iter().find(is_it)?.get("name")?.as_str()?;
    Some(name.trim().to_owned()).filter(|name| !name.is_empty())
}

/// Whether the session that a viewer asked for a walkthrough with `key`
/// edited files in the working tree at `root`, as its hooks told dffyd. Not
/// so when nobody can say. A key is good once.
pub(crate) fn asked_editor(root: &Path, key: &str) -> bool {
    let Ok(Some(mut client)) = client::connect_within("dffy walkthrough", REPORT) else {
        return false;
    };
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    let params = object(vec![
        ("key", text(key)),
        ("worktree", text(root.to_string_lossy())),
    ]);
    let edited = client.call("walkthrough/asked", params);
    edited.is_ok_and(|of| of.get("edited") == Some(&Value::Bool(true)))
}

#[expect(
    clippy::exit,
    reason = "ends the process from outside the thread that waits on dffyd"
)]
fn leave() -> ! {
    std::process::exit(0)
}

/// The end of the session that reads a listener: its parent exits, or
/// nobody reads its stdout any more. A signal ends the listener by itself.
///
/// What stays unseen: the session's end behind a parent that outlives it,
/// such as a shell that didn't `exec` the listener, when stdout is a file or
/// `/dev/null` and so has no reader; and a parent that was gone before the
/// listener looked.
mod session {
    #[cfg(target_os = "macos")]
    use macos as system;
    #[cfg(not(target_os = "macos"))]
    use polled as system;

    /// Waits for the session's end; false when the system can't say.
    pub(super) fn ended() -> bool {
        system::ended()
    }

    /// macOS polls neither processes nor the write end alone, so a kernel
    /// queue does.
    #[cfg(target_os = "macos")]
    mod macos {
        use nix::errno::Errno;
        use nix::sys::event::{EventFilter, EventFlag, FilterFlag, KEvent, Kqueue};

        pub(super) fn ended() -> bool {
            let Ok(queue) = Kqueue::new() else {
                return false;
            };
            let event = |ident, filter, flags, note| KEvent::new(ident, filter, flags, note, 0, 0);
            // Cleared once seen, so it isn't woken by stdout staying
            // writable, only by its becoming so.
            let stdout = event(
                1,
                EventFilter::EVFILT_WRITE,
                EventFlag::EV_ADD | EventFlag::EV_CLEAR,
                FilterFlag::empty(),
            );
            let parent = rustix::process::getppid();
            let exit = parent
                .and_then(|pid| usize::try_from(pid.as_raw_nonzero().get()).ok())
                .map(|pid| {
                    event(
                        pid,
                        EventFilter::EVFILT_PROC,
                        EventFlag::EV_ADD,
                        FilterFlag::NOTE_EXIT,
                    )
                });
            // One at a time: one the system refuses doesn't lose the other.
            for change in std::iter::once(stdout).chain(exit) {
                queue.kevent(&[change], &mut [], None).ok();
            }
            if rustix::process::getppid() != parent {
                return true;
            }
            let mut events = [stdout; 2];
            loop {
                let seen = match queue.kevent(&[], &mut events, None) {
                    Ok(seen) => seen,
                    Err(Errno::EINTR) => continue,
                    Err(_) => return false,
                };
                if events[..seen].iter().any(|e| {
                    e.filter() == Ok(EventFilter::EVFILT_PROC)
                        || e.flags().contains(EventFlag::EV_EOF)
                }) {
                    return true;
                }
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    mod polled {
        use std::os::fd::OwnedFd;

        use rustix::event::{PollFd, PollFlags, poll};
        use rustix::io::Errno;
        use rustix::process::{Pid, getppid};

        pub(super) fn ended() -> bool {
            let parent = getppid();
            let exit = parent.and_then(watch);
            if getppid() != parent {
                return true;
            }
            let stdout = std::io::stdout();
            // With no events asked for, only the reader going is reported.
            let mut fds = vec![PollFd::new(&stdout, PollFlags::empty())];
            fds.extend(exit.iter().map(|fd| PollFd::new(fd, PollFlags::IN)));
            loop {
                match poll(&mut fds, None) {
                    Ok(_) => return true,
                    Err(Errno::INTR) => {}
                    Err(_) => return false,
                }
            }
        }

        /// Readable once `pid` exits; `None` before Linux 5.3.
        #[cfg(target_os = "linux")]
        fn watch(pid: Pid) -> Option<OwnedFd> {
            use rustix::process::{PidfdFlags, pidfd_open};
            pidfd_open(pid, PidfdFlags::empty()).ok()
        }

        #[cfg(not(target_os = "linux"))]
        fn watch(_: Pid) -> Option<OwnedFd> {
            None
        }
    }
}
