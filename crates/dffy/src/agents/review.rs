//! `dffy agents review`: starting a coding agent to review a change, in the
//! terminal it's run in. The agent gives what it found with `dffy findings
//! apply`, as the viewer's `C` has a session do. Which agents can, and how
//! each is kept from its tools that edit, is the agent plugin's to say.

use std::io::{self, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Command, ExitCode};

use crate::plugin::agent;
use crate::review::groups::findings::command::to_review;
use crate::{Ctx, Error};

/// Set for an agent started to review, and so for what its hooks and monitors
/// run.
const REVIEWER: &str = "DFFY_REVIEWER";

/// Whether this runs for an agent that was started to review.
pub(crate) fn in_review() -> bool {
    std::env::var_os(REVIEWER).is_some()
}

/// `dffy agents review --list`: each agent that can, the one that does
/// without `--with` first, and what it may still do.
pub(crate) fn list(dir: Option<&Path>, ctx: &Ctx) -> Result<ExitCode, Error> {
    let root = crate::base_dir(dir)?;
    let all = agent::reviewers(&root, ctx.config.agent.clone()).map_err(Error::fatal)?;
    let mut out = io::stdout().lock();
    for of in all {
        let still = of
            .still
            .map_or_else(String::new, |still| format!("  {still}"));
        writeln!(out, "{}{still}", of.name)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// `dffy agents review`: becomes the agent, at the top of the working tree.
/// Returns only when it can't.
pub(crate) fn start(
    at: (Option<&Path>, Option<&Path>),
    with: Option<&str>,
    revs: &[String],
    ctx: &Ctx,
) -> Result<ExitCode, Error> {
    let (root, line) = to_review(at, revs, ctx)?;
    let all = agent::reviewers(&root, ctx.config.agent.clone()).map_err(Error::fatal)?;
    let reviewer = agent::pick_reviewer(&all, with).map_err(Error::fatal)?;
    let command = reviewer.command(&line);
    if let Some(still) = &reviewer.still {
        writeln!(io::stderr(), "warning: {} {still}", reviewer.name)?;
    }
    let why = Command::new(&command[0])
        .args(&command[1..])
        .current_dir(root)
        .env(REVIEWER, "1")
        .exec();
    Err(Error::fatal(format!(
        "can't start {}: {why}",
        reviewer.name
    )))
}
