# Coding agents

`dffy agents setup` teaches your coding agent to read diffs and your threads with dffy instead of `git diff`, and to reply under your comments. It installs a small skill for any agent with a shell.

```sh
dffy agents setup          # install the skill for Claude Code, Codex, Pi and Amp
dffy agents status         # is it there, and current?
dffy agents show           # the guide the skill points agents to
dffy agents remove         # delete it
```

If your agent has no shell, or runs in a sandbox that blocks writes to `.git` or Unix sockets, use [the MCP server](mcp.md) instead.

## What an agent does

The guide that `dffy agents show` prints teaches the agent these commands:

| Task | Commands |
|---|---|
| Read the changes | `dffy --json --stat`, then `dffy --json -- <path>` per file ([json.md](json.md)). |
| Read its own turn | `--since-checkpoint` ([git.md](git.md#checkpoints)). |
| Read review threads | `dffy comments --open`, `dffy comments prompt <id>` ([comments.md](comments.md#as-a-prompt-dffy-comments-prompt)). |
| Reply | `dffy comments apply --as <name>` ([comments.md](comments.md#writing-dffy-comments-apply)). |
| Explain a change | `dffy walkthrough apply --as <name>` ([walkthrough.md](walkthrough.md)). |
| Review a change, or bring in what a review found | `dffy findings apply --as <name> --checked <what>`, then `-- <path>…` when that was only some files ([findings.md](findings.md)). |
| Take threads while it runs, or a request to explain its change | `dffy comments listen --as <name> --takes walkthrough` ([comments.md](comments.md#listening-dffy-comments-listen)). |
| Use your viewer | `dffy ctl selection`, `open`, `focus`, `apply-suggestion` ([control.md](control.md)). |

An agent's comments are its own. In a review session they stay [private](comments.md#drafts) until you make them yours. An agent never resolves a thread, never posts to a code host, and never makes a comment yours or removes one.

## The skill

`dffy agents setup` writes `dffy/SKILL.md`, in the [Agent Skills](https://agentskills.io) format, to `~/.claude/skills/` for Claude Code and to `~/.agents/skills/` for Codex, Pi and Amp.

The skill only tells the agent to run `dffy agents show`, so the guide always matches the dffy you have installed.

`dffy agents status` reports each place as `current`, `outdated`, `foreign` (a `dffy/SKILL.md` dffy didn't write) or `missing`. `setup` rewrites an outdated skill. `remove` deletes only files dffy wrote.

| Flag | Effect |
|---|---|
| `--agent <agent>` | Only the place `claude`, `codex`, `pi` or `amp` reads. Repeatable. |
| `--project` | The repository's `.claude/skills/` and `.agents/skills/` instead, so you can commit them. |
| `--force` | Lets `setup` replace a `dffy/SKILL.md` that dffy didn't write. Without it, `setup` refuses. |
| `--dry-run` | Print what `setup` or `remove` would do, and do nothing. |
| `--json` | Print the result as JSON. |

## Start one to review

`dffy agents review` starts an agent in this terminal to review your change, in a session like any other, with nothing to type. It gives what it finds with [`dffy findings apply`](findings.md), so that shows in the viewer as it comes.

```sh
dffy agents review                 # the uncommitted changes
dffy agents review --with pi       # with another agent
dffy agents review main..          # a branch
dffy agents review --list          # who can review
```

It needs the [agent plugin](plugins.md#agent-plugins), and works with Claude Code and Pi. Without `--with` it's the agent that [`agent`](config.md) names, if that one can review, else the first listed. The review is for what `everything` on the overview's [`C` list](viewer.md#checking-a-change) is for.

Codex can't be started this way: its sandbox keeps it from saving what it finds.

The agent starts without its tools that edit files: `Edit`, `Write` and `NotebookEdit` for Claude Code, `edit` and `write` for Pi. It keeps its shell, as running the code finds the most.

Be careful: a command can still change files, and running the code can leave some behind. The agent asks you before every one, whatever you let it run outside a review. So it does before it uses an MCP tool or fetches a page. Pi also lets you allow all others in the review at once.

A session started to review is never sent a thread and can't [send one](comments.md#sending-dffy-comments-send), and its prompts aren't kept as what you asked for. Start another to have something fixed.

## Claude Code

dffy's Claude Code plugin makes every Claude Code session listen for threads. When you press `f` or `h` in the viewer, the thread goes to a session already running in the same working tree instead of a new agent ([viewer.md](viewer.md#sending-to-a-running-session)). When you press `` ` ``, the session that edited files there explains its change ([walkthrough.md](walkthrough.md#from-the-session-that-made-the-change)).

It needs dffy 0.16.0 or later on `PATH`. To install it, run:

```sh
claude plugin marketplace add dffydev/dffy
claude plugin install dffy@dffy
```

If a new session starts by itself with a message that dffy's monitor ended, its `dffy` is missing or older than that: upgrade dffy and start the session again.

Then start a new Claude Code session, in the same working tree as `dffy`, or go there from one with `/cd`: it counts there from its next prompt. A thread you send wakes the session. It edits under its own permission mode, replies as `claude`, and leaves resolving the thread to you.

It listens only in folders you trust, and not with `-p`. The viewer shows it by its title, which `/rename` sets.

Be careful: the session takes a thread you send as your request, whoever wrote the comments in it. It does the code change the thread asks for, and treats anything more in someone else's comment as information only. These are instructions to a model. The session's own permissions are the only limit.

The plugin also keeps the text of each prompt you type, so dffy can show a change beside what you asked for ([asked.md](asked.md)).

Prompts can hold secrets. They stay on this machine, in the git directory, for 30 days, and go to an agent only when you ask it to judge a change.

`dffy asked rm --all` deletes them. To turn this off, set `keep-prompts = false` in the [config file](config.md).

After you upgrade dffy, run `claude plugin update dffy@dffy` and `dffy daemon stop`, and reopen your viewers and sessions. A session that started with an older plugin takes threads, but may show without its title, and may not be one you can ask to explain its change. `dffy doctor` says when the plugin is too old for your dffy, or needs a newer one. To turn the plugin off, run `claude plugin disable dffy@dffy`. To remove it, run `claude plugin uninstall dffy@dffy`.

### In a plugin of your own

A Claude Code plugin can hand all of this to dffy with two commands. Start each with `exec`, as dffy names the session by the process that started it, which has to be Claude Code's.

| Command | What it does |
|---|---|
| `exec dffy agents claude listen` | For a monitor. Prints what [`dffy comments listen`](comments.md#listening-dffy-comments-listen) does, requests to explain a change included, and ends when it does. It prints no warnings. |
| `exec dffy agents claude hook` | For hooks. Reads the event from the hook's JSON on stdin, and always exits 0. |

| Event | What `hook` does |
|---|---|
| `SessionStart` | Prints what tells the session how to take a hand-over. It prints nothing for the others. |
| `UserPromptSubmit` | Tells dffy that the session was prompted, where it is and its title, and keeps the prompt ([asked.md](asked.md)). |
| `PostToolUse` | Tells dffy that the session edited a file, and its title. Match only the tools that edit. |
| `CwdChanged` | Tells dffy where the session is. Don't make it `async`: of two quick changes, the last has to be told last. |
| `Stop` | Tells dffy the session's title. |

The title comes from `claude agents --json`.

### Other agents

Other agents that can run a command in the background can listen the same way. `dffy agents show` tells them how.
