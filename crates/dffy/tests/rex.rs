//! dffy's actions in Rex and its Review block, run as Rex runs them: the Lua
//! that `dffy rex install` writes, in the Lua that Rex has, on this dffy. Rex
//! itself is a stand-in.
#![expect(
    clippy::expect_used,
    reason = "fixture helpers fail the test at the step that broke"
)]

mod common;

use std::io::Write as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use mlua::serde::SerializeOptions;
use mlua::{FromLuaMulti, Function, IntoLuaMulti, Lua, LuaSerdeExt as _, Table};

/// Where dffy runs: with the test plugin as `dffy-agent`, whose agent `stub`
/// reviews, and where its viewers and sessions meet.
#[derive(Clone)]
struct Place {
    bin: PathBuf,
    runtime: PathBuf,
}

impl Place {
    fn run(&self, dir: &Path, argv: &[String], input: &str) -> std::io::Result<Output> {
        let mut child = self
            .command(&argv[0])
            .args(&argv[1..])
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("a pipe");
        // One that takes no input may be gone already.
        stdin.write_all(input.as_bytes()).ok();
        drop(stdin);
        child.wait_with_output()
    }

    fn command(&self, program: &str) -> Command {
        let mut command = common::dffy_at(Path::new(program));
        command
            .env("PATH", format!("{}:{}", self.bin.display(), common::TOOLS))
            .env("STUB", &self.bin)
            .env("XDG_RUNTIME_DIR", &self.runtime)
            .env("XDG_CONFIG_HOME", self.bin.join("none"))
            .env("DFFY_DAEMON_IDLE_SECS", "1");
        command
    }
}

struct Rex {
    test: Table,
    _lua: Lua,
    place: Place,
    root: PathBuf,
    _dirs: [tempfile::TempDir; 3],
}

/// `dffy comments listen`, killed on drop.
struct Listening(Child);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

impl Rex {
    /// A session with no panes, and a repository with a change that's on the
    /// branch `feature`.
    fn new() -> Self {
        let dirs = [(); 3].map(|()| tempfile::tempdir().expect("tempdir"));
        let [root, bin, runtime] =
            (dirs.each_ref()).map(|dir| dir.path().canonicalize().expect("canonical"));
        let place = Place { bin, runtime };
        let plugin = place.bin.join("dffy-agent");
        std::fs::write(&plugin, include_str!("fixtures/stubs/review-plugin.sh")).expect("write");
        std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let answer = format!(
            r#"{{"jsonrpc":"2.0","id":@ID@,"result":{{"protocol":1,"agents":[],"handoffs":[{{"name":"stub","program":"{}","args":["{{prompt}}"],"review":{{"args":["{{prompt}}"]}}}}]}}}}"#,
            plugin.display()
        );
        std::fs::write(place.bin.join("initialize.out"), answer + "\n").expect("write");

        let lua = Lua::new();
        let test = stand_in(&lua, &place).expect("the stand-in runs");
        let rex = Self {
            test,
            _lua: lua,
            place,
            root,
            _dirs: dirs,
        };
        rex.git(&["init", "-q", "-b", "feature"]);
        std::fs::write(rex.root.join("a.rs"), "one\ntwo\n").expect("write");
        rex.git(&["add", "-A"]);
        rex.git(&["commit", "-q", "-m", "one"]);
        std::fs::write(rex.root.join("a.rs"), "one\n2\nthree\n").expect("write");
        rex
    }

    fn git(&self, args: &[&str]) -> String {
        let user = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let args = [&["git"], &user[..], &["-c", "commit.gpgsign=false"], args].concat();
        self.said(&args, "")
    }

    fn dffy(&self, args: &[&str], input: &str) -> String {
        self.said(&[&[env!("CARGO_BIN_EXE_dffy")], args].concat(), input)
    }

    fn said(&self, argv: &[&str], input: &str) -> String {
        let argv: Vec<String> = argv.iter().map(|&arg| arg.to_owned()).collect();
        let out = self.place.run(&self.root, &argv, input).expect("runs");
        assert!(out.status.success(), "{argv:?}: {out:?}");
        String::from_utf8(out.stdout).expect("utf-8")
    }

    /// Two findings of `pi`'s, the first of them the worse.
    fn finds_two(&self) {
        let finding = |line: u8, check: &str| {
            format!(
                r#"{{"path":"a.rs","start":{line},"check":"{check}","says":"Line {line} is off.","because":"B.","harm":"wrong","known":"ran"}}"#
            )
        };
        let found = format!("[{},{}]", finding(2, "wrong"), finding(3, "untested"));
        self.dffy(&["findings", "apply", "--as", "pi"], &found);
    }

    fn listen(&self, args: &[&str]) -> Listening {
        let child = (self.place.command(env!("CARGO_BIN_EXE_dffy")))
            .args(["comments", "listen"])
            .args(args)
            .current_dir(&self.root)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        Listening(child.expect("dffy comments listen runs"))
    }

    /// Waits until this many sessions listen.
    fn listening(&self, count: usize) {
        let start = Instant::now();
        while self
            .dffy(&["comments", "send", "--list"], "")
            .lines()
            .count()
            < count
        {
            assert!(start.elapsed() < Duration::from_secs(20), "never {count}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[track_caller]
    fn call<R: FromLuaMulti>(&self, name: &str, args: impl IntoLuaMulti) -> R {
        let function: Function = self.test.get(name).expect("there");
        function.call(args).expect("it runs")
    }

    fn pane(&self, app: &str, state: &str) -> String {
        self.call("pane", (self.root.to_str(), app, state))
    }

    #[track_caller]
    fn act(&self, name: &str, pane: &str, answers: &[&str]) {
        self.call::<()>("act", (name, pane, answers.to_vec()));
    }

    #[track_caller]
    fn press(&self, keys: &[&str]) {
        for key in keys {
            self.call::<()>("press", *key);
        }
    }

    /// What was opened in new terminal panes.
    fn opened(&self) -> Vec<String> {
        self.test.get("opened").expect("a list")
    }

    #[track_caller]
    fn shows(&self, words: &str) {
        let screen: String = self.call("screen", ());
        assert!(screen.contains(words), "no {words:?} in:\n{screen}");
    }
}

/// The stand-in with both of dffy's files loaded, and what it gives the test.
fn stand_in(lua: &Lua, place: &Place) -> mlua::Result<Table> {
    let host = lua.create_table()?;
    host.set("bin", env!("CARGO_BIN_EXE_dffy"))?;
    let place = place.clone();
    let run = lua.create_function(move |lua, (argv, how): (Vec<String>, Table)| {
        let dir: String = how.get("cwd")?;
        let input: Option<String> = how.get("stdin")?;
        let out = place.run(Path::new(&dir), &argv, &input.unwrap_or_default())?;
        let result = lua.create_table()?;
        result.set("ok", out.status.success())?;
        result.set("stdout", lua.create_string(&out.stdout)?)?;
        result.set("stderr", lua.create_string(&out.stderr)?)?;
        Ok(result)
    })?;
    host.set("run", run)?;
    let stat = lua.create_function(|lua, path: String| {
        let Ok(file) = std::fs::metadata(path) else {
            return Ok(None);
        };
        let result = lua.create_table()?;
        result.set("size", file.size())?;
        // Each write is another time, whatever a float keeps of it.
        result.set(
            "mtime",
            file.mtime() % 1000 * 1_000_000 + file.mtime_nsec() / 1000,
        )?;
        Ok(Some(result))
    })?;
    host.set("stat", stat)?;
    let decode = lua.create_function(|lua, json: String| {
        let value: serde_json::Value =
            serde_json::from_str(&json).map_err(mlua::Error::external)?;
        let nil = SerializeOptions::new()
            .serialize_none_to_null(false)
            .serialize_unit_to_null(false);
        lua.to_value_with(&value, nil)
    })?;
    host.set("decode", decode)?;
    let encode = lua.create_function(|lua, value: mlua::Value| {
        let value: serde_json::Value = lua.from_value(value)?;
        Ok(value.to_string())
    })?;
    host.set("encode", encode)?;

    let test = lua
        .load(include_str!("fixtures/stubs/rex.lua"))
        .set_name("stubs/rex.lua")
        .call(host)?;
    let actions: Table = lua
        .load(include_str!("../src/rex.lua"))
        .set_name("rex.lua")
        .eval()?;
    let setup = lua.create_table()?;
    setup.set("bin", env!("CARGO_BIN_EXE_dffy"))?;
    actions.get::<Function>("setup")?.call::<()>(setup)?;
    lua.register_module("plugins.dffy.init", actions)?;
    lua.load(include_str!("../src/rex_block.lua"))
        .set_name("rex_block.lua")
        .exec()?;
    Ok(test)
}

/// An agent's state is at the right edge of its first line. The second says
/// what it does or waits for, and a reviewer at work has none.
#[test]
fn each_agents_state_is_at_the_edge() {
    let rex = Rex::new();
    let claude = rex.pane("claude", "idle");
    rex.act("dffy_block", &claude, &[]);
    rex.act("dffy_review_with_agent", &claude, &["stub"]);
    rex.shows("nothing waits for you");
    let reviewer = format!("block:{}", rex.test.get::<u32>("count").expect("a count"));
    let edge = |name: &str, state: &str| format!("{name:<w$}{state}", w = 72 - state.len());

    rex.call::<()>("reports", (reviewer.as_str(), "working", "Reading"));
    rex.call::<()>("reports", (claude.as_str(), "done", "x".repeat(80)));
    rex.shows(&format!(
        "AGENTS\n{}\n▌   {}…\n{}\n\nTHREADS\nstub is reviewing",
        edge("▌ ● claude", "done"),
        "x".repeat(67),
        edge("  ◐ stub · reviewer", "working"),
    ));

    rex.call::<()>("reports", (reviewer, "blocked", "Reading", "permission"));
    rex.shows(&format!(
        "{}\n    permission\n",
        edge("  ● stub · reviewer", "needs you")
    ));
    rex.shows("nothing waits for you");
}

/// A review asked for while an agent is at work in the working tree starts
/// when it stops, and not before. The user is at something else by then, so
/// it takes no focus.
#[test]
fn a_review_waits_for_the_agent_at_work_to_stop() {
    let rex = Rex::new();
    let claude = rex.pane("claude", "working");
    rex.act("dffy_block", &claude, &[]);
    rex.press(&["shift+r", "enter"]);
    rex.shows("CLAUDE IS STILL AT WORK");
    rex.press(&["enter"]);
    rex.shows("stub  reviews when the others stop");
    rex.call::<()>("reports", (claude.as_str(), "blocked"));
    rex.call::<()>("pass", 3);
    assert_eq!(rex.opened(), [""; 0]);
    rex.call::<()>("reports", (claude, "idle"));
    let review = format!(
        "agents review --with stub in {}, behind",
        rex.root.display()
    );
    assert_eq!(rex.opened(), [review.as_str()]);
    rex.call::<()>("pass", 3);
    assert_eq!(rex.opened(), [review], "once");
}

/// The palette's action leaves the wait to the Review block, here one that's
/// open on another directory, and the agent may stop by being closed.
#[test]
fn a_review_from_the_palette_waits_in_the_block() {
    let rex = Rex::new();
    let other = tempfile::tempdir().expect("tempdir");
    let other = other.path().to_str().expect("utf-8");
    rex.git(&["init", "-q", other]);
    let shell: String = rex.call("pane", (other, "sh", "idle"));
    rex.act("dffy_block", &shell, &[]);
    let claude = rex.pane("claude", "working");
    rex.act("dffy_review_with_agent", &claude, &["stub", "later"]);
    rex.call::<()>("pass", 3);
    assert_eq!(rex.opened(), [""; 0]);
    rex.call::<()>("close", claude);
    assert_eq!(
        rex.opened(),
        [format!(
            "agents review --with stub in {}, behind",
            rex.root.display()
        )]
    );
}

/// The palette's actions work from the Review block as from a terminal: in
/// the repository of the row selected, here not the one the block was opened
/// on, and beside a terminal rather than in the block's own narrow column.
#[test]
fn the_palette_works_from_the_block() {
    let rex = Rex::new();
    let other = tempfile::tempdir().expect("tempdir");
    let other = other.path().to_str().expect("utf-8");
    rex.git(&["init", "-q", other]);
    let shell: String = rex.call("pane", (other, "sh", "idle"));
    rex.act("dffy_block", &shell, &[]);
    let block = format!("block:{}", rex.test.get::<u32>("count").expect("a count"));
    rex.finds_two();
    let claude = rex.pane("claude", "idle");
    rex.call::<()>("reports", (claude.as_str(), "idle"));
    rex.shows("▌ wrong  Line 2 is off.");

    rex.act("dffy_review_with_agent", &block, &["stub"]);
    rex.act("dffy_review", &block, &[]);
    let root = rex.root.display();
    assert_eq!(
        rex.opened(),
        [
            format!("agents review --with stub in {root}"),
            format!("--watch in {root}"),
        ]
    );
    assert_eq!(rex.test.get::<String>("anchor").expect("one"), claude);
}

/// The thread selected stays so through a choice, and it's the one sent. When
/// it isn't clear which session is meant they're all offered, one that gave
/// no key among them.
#[test]
fn the_thread_selected_is_the_one_sent() {
    let rex = Rex::new();
    rex.finds_two();
    let pane = rex.pane("pi", "idle");
    let _sessions = [
        rex.listen(&["--as", "claude"]),
        rex.listen(&["--as", "pi", "--key", "pi-1"]),
    ];
    rex.listening(2);
    rex.act("dffy_block", &pane, &[]);
    rex.shows("▌ wrong  Line 2 is off.");
    rex.press(&["j"]);
    rex.shows("▌ untested  Line 3 is off.");
    rex.press(&["shift+r", "esc"]);
    rex.shows("▌ untested  Line 3 is off.");
    rex.press(&["f"]);
    rex.shows("SEND TO");
    let screen: String = rex.call("screen", ());
    if !screen.contains("▌ claude") {
        rex.press(&["j"]);
    }
    rex.shows("▌ claude");
    rex.press(&["enter"]);
    rex.shows("WITH AN AGENT  1\n▌ untested  Line 3 is off.\n▌ a.rs:3 · with claude");
    rex.shows("NEW  1\n  wrong  Line 2 is off.");
}

/// An answer can be read whole in the block, and settled there: resolved,
/// that taken back, or replied to, which hands the thread to the agent again.
#[test]
fn an_answer_is_read_and_settled_in_the_block() {
    let rex = Rex::new();
    rex.finds_two();
    let json = rex.dffy(&["comments", "waiting"], "");
    let (_, id) = json.split_once(r#""id":""#).expect("a thread");
    let id = &id[..16];
    let add = |text: &str| {
        format!(r#"[{{"op":"add","comment":{{"in_reply_to":"{id}","text":"{text}"}}}}]"#)
    };
    rex.dffy(&["comments", "apply"], &add("Why is it off?"));
    let answer = add(r"Fixed, with a test.\n\nThe guard was missing in both callers.");
    rex.dffy(&["comments", "apply", "--as", "claude"], &answer);

    let pane = rex.pane("claude", "idle");
    rex.act("dffy_block", &pane, &[]);
    rex.shows("ANSWERED  1\n▌ wrong  Line 2 is off.\n▌ a.rs:2 · claude: Fixed, with a test.\n");
    rex.shows("B.");
    rex.shows("The guard was missing in both callers.");
    rex.shows("enter open  r reply  x resolve  R review");
    rex.press(&["x"]);
    rex.shows("resolved: u takes it back");
    rex.shows("NEW  1\n▌ untested");
    rex.press(&["u"]);
    rex.shows("ANSWERED  1\n▌ wrong  Line 2 is off.");

    let _session = rex.listen(&["--as", "claude"]);
    rex.listening(1);
    rex.press(&["r"]);
    rex.shows("ANSWERED  1");
    rex.test.set("typed", "Guard it once").expect("set");
    rex.press(&["r"]);
    assert_eq!(
        rex.test.get::<String>("asked").expect("asked"),
        "Reply to claude: "
    );
    rex.shows("WITH AN AGENT  1\n▌ wrong  Line 2 is off.");
    rex.shows("Guard it once");
}

/// Quitting the viewer that a thread was opened in goes back to the block,
/// for the next one. Another pane that closes moves nothing.
#[test]
fn quitting_the_viewer_goes_back_to_the_block() {
    let rex = Rex::new();
    rex.finds_two();
    let pane = rex.pane("claude", "idle");
    let other = rex.pane("sh", "idle");
    rex.act("dffy_block", &pane, &[]);
    let block = format!("block:{}", rex.test.get::<u32>("count").expect("a count"));
    rex.press(&["enter"]);
    assert_eq!(rex.opened().len(), 1);
    let viewer = format!("block:{}", rex.test.get::<u32>("count").expect("a count"));
    let focused = || rex.test.get::<Option<String>>("focused").expect("read");
    rex.call::<()>("close", other);
    assert_eq!(focused(), None);
    rex.call::<()>("close", viewer);
    assert_eq!(focused(), Some(block));
}

/// dffy opens between the block and the agents, at the full height, and the
/// agents keep their panes. That of another working tree goes below it. Each
/// goes back to the block when it's quit.
#[test]
fn dffy_opens_between_the_block_and_the_agents() {
    let rex = Rex::new();
    let other = tempfile::tempdir().expect("tempdir");
    let other = other.path().canonicalize().expect("canonical");
    let other = other.to_str().expect("utf-8");
    rex.git(&["init", "-q", other]);
    let claude = rex.pane("claude", "idle");
    rex.call::<String>("pane", (other, "pi", "idle"));
    rex.act("dffy_block", &claude, &[]);
    let block = format!("block:{}", rex.test.get::<u32>("count").expect("a count"));
    let arranged = || rex.call::<String>("arranged", ());
    let last = || format!("block:{}", rex.test.get::<u32>("count").expect("a count"));
    assert_eq!(arranged(), "(review | (claude / pi))");
    rex.shows("enter go to claude  d diff  R review");

    rex.press(&["d"]);
    let first = last();
    assert_eq!(arranged(), "(review | (dffy | (claude / pi)))");
    rex.press(&["j", "d"]);
    let second = last();
    assert_eq!(arranged(), "(review | ((dffy / dffy) | (claude / pi)))");
    let root = rex.root.display();
    assert_eq!(
        rex.opened(),
        [format!("--watch in {root}"), format!("--watch in {other}")]
    );

    for viewer in [first, second] {
        rex.call::<()>("close", viewer);
        let focused: Option<String> = rex.test.get("focused").expect("read");
        assert_eq!(focused.as_ref(), Some(&block));
    }
    assert_eq!(arranged(), "(review | (claude / pi))");
}

/// The list scrolls to the row selected in a small pane, and is whole again
/// once the pane has room for it.
#[test]
fn a_pane_that_grows_shows_the_list_from_its_top() {
    let rex = Rex::new();
    rex.finds_two();
    let pane = rex.pane("claude", "idle");
    rex.act("dffy_block", &pane, &[]);
    rex.press(&["j"]);
    let small: String = rex.call("screen", 6);
    assert!(
        small.contains("▌ untested") && !small.contains("AGENTS"),
        "{small}"
    );
    rex.shows("AGENTS\n");
    rex.shows("▌ untested");
}

/// A reply is kept when there's no session to hand it to.
#[test]
fn a_reply_that_reaches_nobody_is_kept() {
    let rex = Rex::new();
    rex.finds_two();
    let pane = rex.pane("claude", "idle");
    rex.act("dffy_block", &pane, &[]);
    rex.test.set("typed", "Guard it once").expect("set");
    rex.press(&["r"]);
    rex.shows("your reply is kept, but no session listens for threads in");
    rex.shows("1 other open thread");
    assert!(
        rex.dffy(&["comments", "--json"], "")
            .contains("Guard it once")
    );
}

/// The branch's diff has what's committed too, but no untracked file, whose
/// threads open in the uncommitted changes.
#[test]
fn a_thread_opens_in_the_diff_that_has_its_file() {
    let rex = Rex::new();
    rex.git(&["branch", "main"]);
    std::fs::write(rex.root.join("new.rs"), "one\n").expect("write");
    let found = r#"[{"path":"new.rs","start":1,"check":"wrong","says":"New.","because":"B.","harm":"wrong","known":"ran"},
        {"path":"a.rs","start":2,"check":"untested","says":"Old.","because":"B.","known":"ran"}]"#;
    rex.dffy(&["findings", "apply", "--as", "pi"], found);
    let pane = rex.pane("claude", "idle");
    rex.act("dffy_block", &pane, &[]);
    rex.shows("▌ wrong  New.");
    rex.press(&["enter", "j", "enter"]);
    let opened = rex.opened();
    assert!(opened[0].starts_with("--watch --thread "), "{opened:?}");
    assert!(
        opened[1].starts_with("diff --watch --thread "),
        "{opened:?}"
    );
}

/// A thread whose file isn't in the change any more has no lines to open:
/// that's said, where a viewer would show another file.
#[test]
fn a_thread_on_a_file_thats_gone_opens_no_viewer() {
    let rex = Rex::new();
    std::fs::write(rex.root.join("sketch.html"), "<p>\n").expect("write");
    let found = r#"[{"path":"sketch.html","start":1,"check":"simpler","says":"It's unused.","because":"B.","known":"traced"}]"#;
    rex.dffy(&["findings", "apply", "--as", "pi"], found);
    std::fs::remove_file(rex.root.join("sketch.html")).expect("remove");
    let pane = rex.pane("claude", "idle");
    rex.act("dffy_block", &pane, &[]);
    rex.press(&["enter"]);
    rex.shows("sketch.html isn't in the change any more");
    assert_eq!(rex.opened(), [""; 0]);
    rex.press(&["x"]);
    rex.shows("nothing waits for you");
}

/// While a rebase is stopped no branch is checked out, and the threads are
/// still those of the one that's rebased.
#[test]
fn other_threads_are_listed_while_a_rebase_is_stopped() {
    let rex = Rex::new();
    let note = r#"[{"op":"add","comment":{"path":"a.rs","text":"Name it","branch":"feature"}}]"#;
    rex.dffy(&["comments", "apply"], note);
    // As git leaves it.
    let head = rex.git(&["rev-parse", "HEAD"]);
    let git = rex.root.join(".git");
    std::fs::create_dir(git.join("rebase-merge")).expect("mkdir");
    std::fs::write(git.join("rebase-merge/head-name"), "refs/heads/feature\n").expect("write");
    std::fs::write(git.join("HEAD"), head).expect("write");

    let pane = rex.pane("claude", "idle");
    rex.act("dffy_block", &pane, &[]);
    rex.press(&["j"]);
    rex.shows("▌ 1 other open thread");
    rex.press(&["enter"]);
    rex.shows("OTHER OPEN THREADS\n▌ Name it");
    rex.press(&["enter"]);
    let opened = rex.opened();
    assert!(opened[0].starts_with("--watch --thread "), "{opened:?}");
}
