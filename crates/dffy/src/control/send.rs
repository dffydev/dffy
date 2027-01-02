//! `dffy comments send`: what a viewer's `f` does for a session that listens,
//! from a command line. dffyd hands a session's request to views only, so the
//! command is one for the moment this takes.

use std::path::{Path, PathBuf};
use std::time::Instant;

use dffy_core::git::Repo;

use super::client::{self, Client};
use super::viewer::{Facts, GAP, Listens, Named, clear_target};
use super::{number, object, text};
use crate::plugin::json::Value;

const NAME: &str = "dffy comments send";

/// A session whose request the command holds.
struct Session {
    listens: Listens,
    key: Option<String>,
}

impl Named for Session {
    fn client(&self) -> Option<&str> {
        self.listens.client.as_deref()
    }

    fn facts(&self) -> &Facts {
        &self.listens.facts
    }
}

impl Session {
    /// The one that dffyd's `message` hands over, if it's that.
    fn of(message: &Value) -> Option<Self> {
        if message.get("method")?.as_str()? != "comments/listen" {
            return None;
        }
        let params = message.get("params");
        let client = message.get("client").and_then(Value::as_str);
        Some(Self {
            listens: Listens::parse(message.get("id")?, params, client).ok()?,
            key: params?
                .get("key")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }

    fn is(&self, named: &str) -> bool {
        self.key.as_deref() == Some(named) || self.client() == Some(named)
    }

    /// Its row, after what `--to` takes for it alone of those `here`: its
    /// key, else its name where no other has it, else `-`.
    fn listed(&self, here: &[&Self]) -> String {
        let name = self.client().filter(|name| {
            let alone = here.iter().filter(|of| of.is(name)).count() == 1;
            alone && !name.contains(char::is_whitespace)
        });
        let to = self.key.as_deref().or(name).unwrap_or("-");
        format!("{}  {}", crate::render::escape(to.as_bytes()), self.row())
    }
}

/// The request that dffyd's `message` calls off.
fn called_off(message: &Value) -> Option<u64> {
    let off = message.get("method")?.as_str()? == "$/cancelRequest";
    let id = message.get("params")?.get("id")?.as_usize()?;
    off.then_some(id as u64)
}

/// Hands the prompt that `ready` gives to a session listening in `repo`'s
/// working tree: the one called `to`, by its name or its key, else the one a
/// viewer would send it to. Gives the session's name, and that with what
/// tells it from others here. `ready` runs once it's clear which session
/// that is.
///
/// # Errors
///
/// With why it reached none, in words for the user.
pub(crate) fn send(
    repo: &Repo,
    to: Option<&str>,
    ready: impl FnOnce() -> Result<String, String>,
) -> Result<(String, String), String> {
    let (worktree, repository) = place(repo)?;
    let nobody = || {
        format!(
            "no session listens for threads in {}",
            crate::render::escape(worktree.as_os_str().as_encoded_bytes())
        )
    };
    let mut client = client::connect(NAME)
        .map_err(|e| e.to_string())?
        .ok_or_else(nobody)?;
    let here = sessions(&mut client, (&worktree, &repository))?;
    let held: Vec<&Session> = here.iter().collect();
    let named: Vec<&Session> = match to {
        Some(to) => held.iter().copied().filter(|of| of.is(to)).collect(),
        None => held.clone(),
    };
    let list = |of: &[&Session]| {
        let rows = of.iter().map(|of| format!("\n  {}", of.listed(&held)));
        rows.collect::<String>()
    };
    let session = match (&held[..], to) {
        ([], _) => return Err(nobody()),
        (_, Some(to)) if named.is_empty() => {
            return Err(format!(
                "no session called {to} listens here:{}",
                list(&held)
            ));
        }
        // A key is one session's, and a name may be that of several.
        (_, Some(to)) => (named.iter().copied())
            .find(|of| of.key.as_deref() == Some(to))
            .or_else(|| clear_target(&named, |_| false)),
        (_, None) => clear_target(&held, |_| false),
    };
    let session = session.ok_or_else(|| {
        format!(
            "{} sessions listen here: name one with --to, by what's first in its line:{}",
            named.len(),
            list(&named)
        )
    })?;
    let request = session.listens.request;
    let prompt = ready()?;
    client
        .answer(request, object(vec![("prompt", text(prompt))]))
        .map_err(|e| e.to_string())?;
    // dffyd answers in order, so by now it took the prompt, or had said that
    // somebody else's came first.
    let mut taken = false;
    client
        .call_seeing(("views/list", object(Vec::new())), |message| {
            taken |= called_off(message) == Some(request);
        })
        .map_err(|fault| fault.message)?;
    let name = session.name();
    let shown = format!("{name}{}", session.told_apart(here.len() > 1));
    if taken {
        return Err(format!("{shown} stopped listening; send again"));
    }
    Ok((name, shown))
}

/// The sessions listening in `repo`'s working tree, a line each: what `--to`
/// takes for it alone, then what it's called.
pub(crate) fn list(repo: &Repo) -> Result<String, String> {
    let (worktree, repository) = place(repo)?;
    let Some(mut client) = client::connect(NAME).map_err(|e| e.to_string())? else {
        return Ok(String::new());
    };
    let here = sessions(&mut client, (&worktree, &repository))?;
    let here: Vec<&Session> = here.iter().collect();
    let rows = here.iter().flat_map(|of| [of.listed(&here), "\n".into()]);
    Ok(rows.collect())
}

/// `repo`'s working tree and its shared git directory, as dffyd has them.
fn place(repo: &Repo) -> Result<(PathBuf, PathBuf), String> {
    let (worktree, repository) = (repo.workdir().zip(repo.common_dir()))
        .ok_or("there's no working tree for an agent to change")?;
    let canonical = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    Ok((canonical(worktree), canonical(repository)))
}

/// The sessions listening in `worktree` whose requests this connection, a view
/// of it from now on, holds.
fn sessions(
    client: &mut Client,
    (worktree, repository): (&Path, &Path),
) -> Result<Vec<Session>, String> {
    let utf8 = |path: &Path| {
        let named = path.to_str().map(text);
        named.ok_or_else(|| format!("{} isn't UTF-8", path.display()))
    };
    let (worktree, repository) = (utf8(worktree)?, utf8(repository)?);
    let listed = client
        .call("listeners/list", object(Vec::new()))
        .map_err(|fault| fault.message)?;
    let listed = listed.get("listeners").and_then(Value::as_array);
    let here = listed.unwrap_or_default().iter();
    let count = here
        .filter(|of| of.get("worktree") == Some(&worktree))
        .count();
    if count == 0 {
        return Ok(Vec::new());
    }
    let params = object(vec![
        ("pid", number(u64::from(std::process::id()))),
        ("worktree", worktree),
        ("repository", repository),
        ("diff", text(NAME)),
    ]);
    client
        .call("views/register", params)
        .map_err(|fault| fault.message)?;
    let until = Instant::now() + GAP;
    let mut held: Vec<Session> = Vec::new();
    while held.len() < count {
        let Some(message) = client.next_until(until) else {
            break;
        };
        if let Some(off) = called_off(&message) {
            held.retain(|of| of.listens.request != off);
        }
        held.extend(Session::of(&message));
    }
    Ok(held)
}
