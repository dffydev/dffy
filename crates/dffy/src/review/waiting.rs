//! Whose turn each open thread of a working tree is: what waits for the user,
//! and what's with an agent they handed it to. A panel beside the agents shows
//! this rather than every open thread, which in a repository used for a while
//! is hundreds. `dffy comments waiting` prints it, and docs/comments.md is the
//! contract.

use std::path::{Path, PathBuf};

use dffy_core::git::Repo;

use super::finding::{self, Finding};
use super::model::text::{epoch, now, one_line};
use super::{Branches, Comment, Purpose, Review, Select, Sent, threads};
use crate::control::{line, number, object, text};
use crate::plugin::json::Value;

/// How long after the last that happened in it a thread still waits; from then
/// on it's one of the others.
const WAITS: u64 = 7 * 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    /// The user's: somebody answered them in it.
    Answered,
    /// The user's: somebody else started it, and they said nothing in it, or
    /// asked for a finding's fix and sent it to nobody.
    New,
    /// An agent's: the user handed it over and nobody answered since.
    Sent,
}

impl Turn {
    /// Whose turn `thread` is, and since when; `None` for one that waits for
    /// nobody, such as a note of the user's.
    fn of(thread: &[&Comment]) -> Option<(Self, Option<u64>)> {
        let (first, last) = (thread.first()?, thread.last()?);
        let said = epoch(&last.created);
        if !last.author.is_empty() {
            let theirs = first.sent.is_some() || thread.iter().any(|c| c.author.is_empty());
            return Some((if theirs { Self::Answered } else { Self::New }, said));
        }
        // What the user said after it went isn't with the agent.
        let sent = first.sent.as_ref().map(|of| epoch(&of.at));
        if let Some(sent) = sent.filter(|sent| *sent >= said) {
            return Some((Self::Sent, sent));
        }
        // A fix they asked for that reached no agent is still to be sent.
        let asked = first.finding.is_some() && last.purpose == Some(Purpose::Fix);
        asked.then_some((Self::New, said))
    }

    fn name(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::New => "new",
            Self::Sent => "sent",
        }
    }
}

#[derive(Debug)]
struct Row<'a> {
    turn: Turn,
    since: Option<u64>,
    first: &'a Comment,
    last: &'a Comment,
}

/// The open threads of `review` on `branch` that wait for somebody at `now`,
/// what's the user's first, and the first comments of the others. The newest
/// come first of all but what's new, where it's what matters most.
fn waiting<'a>(
    review: &'a Review,
    branch: Option<&str>,
    now: u64,
) -> (Vec<Row<'a>>, Vec<&'a Comment>) {
    let select = Select {
        resolved: Some(false),
        branches: Branches::On(branch),
        ..Select::default()
    };
    let (mut rows, mut others) = (Vec::new(), Vec::new());
    let open = threads(review.selected(&select));
    for thread in open.chunk_by(|_, next| next.in_reply_to.is_some()) {
        match Turn::of(thread) {
            Some((turn, since)) if since.is_none_or(|at| now.saturating_sub(at) < WAITS) => {
                rows.push(Row {
                    turn,
                    since,
                    first: thread[0],
                    last: thread[thread.len() - 1],
                });
            }
            _ => others.push((thread[0], epoch(&thread[thread.len() - 1].created))),
        }
    }
    others.sort_by_key(|(_, said)| std::cmp::Reverse(*said));
    let others = others.into_iter().map(|(first, _)| first).collect();
    let worst = |row: &Row| {
        let of = (row.first.finding.as_ref()).map(|of| (of.check.clone(), of.harm));
        (row.turn == Turn::New).then_some((of.is_none(), of))
    };
    let newest = |row: &Row| (row.turn != Turn::New).then_some(std::cmp::Reverse(row.since));
    rows.sort_by_cached_key(|row| (row.turn, newest(row), worst(row)));
    (rows, others)
}

impl Row<'_> {
    fn to_value(&self) -> Value {
        let first = self.first;
        let said = |of: &str| text(one_line(of.trim().lines().next().unwrap_or_default()));
        let mut fields = vec![
            ("id", text(first.id.clone())),
            ("turn", text(self.turn.name())),
            ("path", text(first.path.clone())),
        ];
        if let Some((_, lines)) = first.range() {
            fields.push(("line", number(lines.start as u64 + 1)));
        }
        fields.push(("author", text(first.author.clone())));
        fields.push(("says", said(finding::words(first).0)));
        fields.push(("text", text(first.text.clone())));
        if let Some(finding) = &first.finding {
            fields.push(("finding", Finding::to_value(finding)));
        }
        if let Some(Sent { to, at }) = &first.sent {
            let sent = vec![("to", text(to.clone())), ("at", text(at.clone()))];
            fields.push(("sent", object(sent)));
        }
        let last = vec![
            ("author", text(self.last.author.clone())),
            ("says", said(&self.last.text)),
            ("text", text(self.last.text.clone())),
            ("created", text(self.last.created.clone())),
        ];
        fields.push(("last", object(last)));
        object(fields)
    }
}

/// A working tree, with those of the directories asked about that are in it.
struct Tree {
    repo: Repo,
    root: PathBuf,
    dirs: Vec<PathBuf>,
}

/// What `dffy comments waiting` prints of the working trees that `dirs` are
/// in, each once. One in none is left out: who asks goes by where programs
/// run, which may be anywhere.
pub(crate) fn json(dirs: &[PathBuf]) -> Result<String, String> {
    let mut trees: Vec<Tree> = Vec::new();
    for dir in dirs {
        let Ok(repo) = Repo::discover(dir) else {
            continue;
        };
        let Some(root) = repo.workdir().map(canonical) else {
            continue;
        };
        match trees.iter_mut().find(|tree| tree.root == root) {
            Some(tree) => tree.dirs.push(dir.clone()),
            None => trees.push(Tree {
                repo,
                root,
                dirs: vec![dir.clone()],
            }),
        }
    }
    let trees: Vec<Value> = trees.iter().map(Tree::to_value).collect::<Result<_, _>>()?;
    Ok(line(&object(vec![("trees", Value::Array(trees))])))
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

impl Tree {
    fn to_value(&self) -> Result<Value, String> {
        let utf8 = |path: &Path| {
            (path.to_str().map(text)).ok_or_else(|| format!("{} isn't UTF-8", path.display()))
        };
        let file = super::local_file_read_only(&self.repo)
            .ok_or_else(|| format!("{} has no comments file", self.root.display()))?;
        // One that can't be read is no reason to keep quiet about the others.
        let (review, error) = match super::read(&file) {
            Ok(review) => (review, None),
            Err(why) => (Review::default(), Some(why)),
        };
        let branch = super::current_branch(&self.repo);
        let (rows, others) = waiting(&review, branch.as_deref(), now());
        let mut watch = vec![utf8(&file)?];
        // Another branch checked out has other threads.
        if let Some(git_dir) = self.repo.git_dir() {
            watch.push(utf8(&canonical(git_dir).join("HEAD"))?);
        }
        let dirs = self.dirs.iter().map(|dir| utf8(dir));
        let mut fields = vec![
            ("root", utf8(&self.root)?),
            ("dirs", Value::Array(dirs.collect::<Result<_, _>>()?)),
            ("branch", branch.map_or(Value::Null, text)),
            ("watch", Value::Array(watch)),
        ];
        fields.extend(error.map(|why| ("error", text(why))));
        fields.extend([
            (
                "threads",
                Value::Array(rows.iter().map(Row::to_value).collect()),
            ),
            (
                "others",
                Value::Array(others.iter().map(|c| text(c.id.clone())).collect()),
            ),
        ]);
        Ok(object(fields))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread is the user's turn once somebody answered them, or started
    /// one they said nothing in, and the agent's from when it's handed over
    /// until an answer. The rest wait for nobody: what the user wrote and sent
    /// to no one, or said since, and what nobody touched in a week.
    #[test]
    fn a_thread_waits_for_who_has_to_say_something() {
        let file = br#"{"version":1,"comments":[
{"id":"slow","path":"a.rs","text":"It's slow","author":"pi","created":"2026-11-17T10:00:00Z","finding":{"check":"slow","harm":"wrong","known":"ran"}},
{"id":"wrong","path":"b.rs","text":"It's wrong\n\nSo it breaks.","author":"pi","created":"2026-11-17T10:00:00Z","finding":{"check":"wrong","harm":"wrong","known":"ran"}},
{"id":"plain","path":"a.rs","text":"Look here","author":"pi","created":"2026-11-17T10:00:00Z"},
{"id":"asked","path":"a.rs","text":"It's slow too","author":"pi","created":"2026-11-17T10:00:00Z","finding":{"check":"slow","harm":"wrong","known":"ran"}},
{"id":"asked-2","path":"a.rs","text":"Fix this.","author":"","created":"2026-11-17T10:02:00Z","in_reply_to":"asked","purpose":"fix"},
{"id":"note","path":"a.rs","text":"Rename it","author":"","created":"2026-11-17T10:00:00Z"},
{"id":"with","path":"a.rs","text":"Fix it","author":"","created":"2026-11-17T10:00:00Z","sent":{"to":"claude","at":"2026-11-17T12:00:00+02:00"}},
{"id":"more","path":"a.rs","text":"Fix it","author":"","created":"2026-11-17T10:00:00Z","sent":{"to":"claude","at":"2026-11-17T10:01:00Z"}},
{"id":"more-2","path":"a.rs","text":"And that","author":"","created":"2026-11-17T10:02:00Z","in_reply_to":"more"},
{"id":"back","path":"a.rs","text":"Fix it","author":"","created":"2026-11-17T10:00:00Z","sent":{"to":"claude","at":"2026-11-17T10:00:00Z"}},
{"id":"back-2","path":"a.rs","text":"Fixed","author":"claude","created":"2026-11-17T10:03:00Z","in_reply_to":"back"},
{"id":"newer","path":"z.rs","text":"Why?","author":"","created":"2026-11-17T10:00:00Z"},
{"id":"newer-2","path":"z.rs","text":"Because","author":"claude","created":"2026-11-17T10:04:00Z","in_reply_to":"newer"},
{"id":"old","path":"a.rs","text":"It's wrong","author":"pi","created":"2026-11-01T10:00:00Z"},
{"id":"done","path":"a.rs","text":"It's wrong","author":"pi","created":"2026-11-17T10:00:00Z","resolved":true},
{"id":"there","path":"a.rs","text":"It's wrong","author":"pi","created":"2026-11-17T10:00:00Z","branch":"other"}
]}"#;
        let review = Review::parse(file).expect("parses");
        let now = epoch("2026-11-17T11:00:00Z").expect("a time");
        let (rows, others) = waiting(&review, Some("main"), now);
        let rows: Vec<(&str, &str)> = (rows.iter())
            .map(|row| (row.first.id.as_str(), row.turn.name()))
            .collect();
        assert_eq!(
            rows,
            [
                ("newer", "answered"),
                ("back", "answered"),
                ("wrong", "new"),
                ("slow", "new"),
                ("asked", "new"),
                ("plain", "new"),
                ("with", "sent"),
            ]
        );
        let others: Vec<&str> = others.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(others, ["more", "note", "old"]);
    }
}
