# dffy for Claude Code

A Claude Code plugin. With it:

- `f` (one thread) and `h` (all your open threads) in dffy hand review threads to a Claude Code session already running in the same working tree, instead of starting a new agent.
- `` ` `` in dffy asks the session that edited files there to explain its change, in parts that dffy shows ([docs/walkthrough.md](../../docs/walkthrough.md)).
- dffy keeps what you ask Claude Code for, on this machine, to show beside the changes it makes. `keep-prompts = false` in dffy's config turns that off ([docs/asked.md](../../docs/asked.md)).

```sh
claude plugin marketplace add dffydev/dffy
claude plugin install dffy@dffy
```

It needs dffy 0.16.0 or later on `PATH`. [docs/agents.md](../../docs/agents.md#claude-code) says how to use it and turn it off.

| File | What it does |
|---|---|
| `monitors/monitors.json` | Runs `dffy agents claude listen` for the session's life. What it prints wakes the session. |
| `hooks/hooks.json` | Runs `dffy agents claude hook` on each event that dffy hears of, and `dffy asked add` on each prompt. |

What each command does is in dffy ([docs/agents.md](../../docs/agents.md#in-a-plugin-of-your-own)), in `crates/dffy/src/agents/claude.rs`, with what a session is told as it starts beside it.

For whoever changes it:

- Keep the logic in dffy. A new event needs an entry in `hooks.json` with the same command, and an arm in dffy's `hook`. A dffy that doesn't know the event does nothing for it.
- A command here that the latest release doesn't have breaks the plugin for everyone, as each commit is a version to update to: `plugin.json` has no `version`. Release dffy first. A `version` there would hold everyone on their copy until it's changed.
- `dffy asked add` is there for a dffy older than 0.16.0, which has no `dffy agents claude hook` to keep prompts. A newer one is handed each prompt twice and keeps it once.
- `listen` and `hook` start with `exec`: dffy names the session by its parent process, which has to be Claude Code's. That stays the same through `/clear`.
- Any exit of the monitor's command, 0 included, starts a turn in the session. `listen` ends only with the session or on `dffy daemon stop --all`, but a missing dffy, or one older than 0.16.0, ends at once.
- The hooks are `async`, except two. `SessionStart`'s has to print before the session starts. Of two quick `CwdChanged`, the last has to be told last.
- dffy's tests run the commands as they're written here, and those of the plugin before dffy 0.16, which people still have installed.

Check it with `claude plugin validate integrations/claude-code` and `claude plugin validate .` at the repository root, which has the marketplace. Try it in a session with `claude --plugin-dir integrations/claude-code`, which takes the place of the installed one there.
