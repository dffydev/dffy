//! `dffy agents claude`: what a Claude Code plugin runs as its monitor and as
//! its hooks, so that what each does is decided here and the plugin only
//! starts them. Also whether dffy's own plugin, as it's installed, goes with
//! this dffy ([`plugins`]).
//!
//! Both name the session by the process that started them, which is Claude
//! Code's own when the plugin's shell `exec`s dffy.
//!
//! To have dffy hear of another of Claude Code's events, give it an arm in
//! [`hook`] and an entry in the plugin's `hooks.json`.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::CommandFactory as _;

use crate::asked;
use crate::control::listen::{self, Told, tell};
use crate::plugin::json::{self, Value};

/// The name its sessions go by.
const NAME: &str = "claude";

/// What a session is told as it starts: how to take what [`listen`] prints.
const SESSION_START: &str =
    include_str!("../../../../integrations/claude-code/hooks/session-start.json");

/// `dffy agents claude listen`: `dffy comments listen` for the session that
/// started it, which takes all that dffy can hand over.
pub(crate) fn listen(dir: Option<&Path>) {
    hush();
    // It fails when nobody reads what it prints, and there's no one to tell.
    listen::listen(dir, (NAME, session().as_deref()), true).ok();
}

/// `dffy agents claude hook`: does what the event in the hook's JSON on stdin
/// is for. Only a session's start prints, as Claude reads what hooks print.
/// `keep` is whether prompts are kept.
pub(crate) fn hook(dir: Option<&Path>, keep: bool) {
    hush();
    let (Some(input), Some(key)) = (asked::input(), session()) else {
        return;
    };
    let Ok(given) = json::parse(&input) else {
        return;
    };
    match given.get("hook_event_name").and_then(Value::as_str) {
        Some("SessionStart") => {
            io::stdout().write_all(SESSION_START.as_bytes()).ok();
        }
        Some("CwdChanged") => tell(dir, &key, Told::Moved, Some(&input)),
        Some("PostToolUse") => {
            tell(dir, &key, Told::Edited, None);
            tell_title(dir, &key);
        }
        Some("UserPromptSubmit") => {
            tell(dir, &key, Told::Prompted, Some(&input));
            asked::hear(dir, NAME, &input, keep);
            tell_title(dir, &key);
        }
        Some("Stop") => tell_title(dir, &key),
        _ => {}
    }
}

/// Tells the session's title. No hook is given the one Claude Code makes up,
/// which comes some time after the first prompt.
fn tell_title(dir: Option<&Path>, key: &str) {
    let list = Command::new("claude")
        .args(["agents", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    if let Ok(list) = list {
        tell(dir, key, Told::Called, Some(&list.stdout));
    }
}

/// dffy's plugin as Claude Code has it installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plugin {
    /// Its name and its marketplace's, as `claude plugin` takes it.
    pub id: String,
    pub version: String,
    pub path: PathBuf,
    pub enabled: bool,
    /// Whether it goes with this dffy, or why Claude Code doesn't load it or
    /// its files can't be read.
    pub fit: Result<Fit, String>,
}

/// Whether a plugin goes with this dffy, by the commands it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fit {
    Fits,
    /// It tells dffy less than this one can take: no titles, and it may not
    /// take a request to explain a change.
    Older,
    /// It runs this command, which this dffy doesn't have.
    Newer(String),
}

/// dffy's plugin in each scope it's installed in, as Claude Code lists them
/// in `dir`; `None` when there's no Claude Code to say.
pub(crate) fn plugins(dir: &Path) -> Option<Vec<Plugin>> {
    let list = Command::new("claude")
        .args(["plugin", "list", "--json"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let list = json::parse(&list.stdout).ok()?;
    let plugin = |of: &Value| {
        let text = |key| of.get(key).and_then(Value::as_str);
        let id = text("id").filter(|id| id.starts_with("dffy@"))?;
        let path = PathBuf::from(text("installPath")?);
        Some(Plugin {
            id: id.to_owned(),
            version: text("version").unwrap_or_default().to_owned(),
            enabled: of.get("enabled") == Some(&Value::Bool(true)),
            fit: match of.get("errors").and_then(Value::as_array) {
                Some([Value::String(why), ..]) => Err(why.clone()),
                _ => fit(&path),
            },
            path,
        })
    };
    Some(list.as_array()?.iter().filter_map(plugin).collect())
}

/// Whether the plugin at `path` goes with this dffy.
fn fit(path: &Path) -> Result<Fit, String> {
    let mut lines = Vec::new();
    for file in ["monitors/monitors.json", "hooks/hooks.json"] {
        let file = path.join(file);
        let unread = |why: String| format!("can't read {}: {why}", file.display());
        let input = std::fs::read(&file).map_err(|e| unread(e.to_string()))?;
        let given = json::parse(&input).map_err(unread)?;
        commands(&given, &mut lines);
    }
    if let Some(command) = lines.iter().find_map(|line| lacks(line)) {
        return Ok(Fit::Newer(command));
    }
    // Every plugin that tells titles takes a request to explain a change.
    let titles = |line: &String| line.contains("agents claude hook") || line.contains("--sessions");
    Ok(if lines.iter().any(titles) {
        Fit::Fits
    } else {
        Fit::Older
    })
}

/// Adds every `command` in `value`, at any depth.
fn commands(value: &Value, lines: &mut Vec<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| commands(item, lines)),
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::String(line) if key == "command" => lines.push(line.clone()),
                    value => commands(value, lines),
                }
            }
        }
        _ => {}
    }
}

/// The first dffy command that `line`, a shell's, runs and this dffy doesn't
/// have.
fn lacks(line: &str) -> Option<String> {
    let dffy = crate::cli::Cli::command();
    line.split([';', '|', '&', '(', ')', '\n']).find_map(|run| {
        let mut words = run.split_whitespace().skip_while(|word| *word != "dffy");
        let mut named = words.next()?.to_owned();
        let mut at = &dffy;
        for word in words {
            if !at.has_subcommands() || !word.starts_with(|c: char| c.is_ascii_lowercase()) {
                break;
            }
            named = format!("{named} {word}");
            match at.find_subcommand(word) {
                Some(sub) => at = sub,
                None => return Some(named),
            }
        }
        None
    })
}

/// The process that started this one.
fn session() -> Option<String> {
    let parent = rustix::process::getppid()?;
    Some(parent.as_raw_nonzero().to_string())
}

/// Drops all that's written to stderr from here on, by what this starts too:
/// Claude Code takes a monitor's for something to react to.
fn hush() {
    if let Ok(null) = std::fs::File::options().write(true).open("/dev/null") {
        rustix::stdio::dup2_stderr(null).ok();
    }
}
