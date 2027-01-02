# Rex

In the [Rex](https://www.superlogical.com/rex) terminal, dffy has actions in the command palette and a Review block: a pane that shows what your coding agents are doing and which review threads wait for you.

```sh
dffy rex install   # write both and load them in Rex
dffy rex status    # are they there, and current?
dffy rex remove    # take them out
```

`install` writes to `plugins/dffy` beside Rex's config file, and adds marked lines to that file that load it. If Rex finds an error in the file, or can't start the block, every file is put back as it was. If you load dffy in Rex by lines of your own, take those out first.

[viewer.md](viewer.md#rexs-command-palette) has the actions. The Review block needs Rex 1.1 or later, whose blocks are experimental.

## The Review block

`Dffy: Show Review Block` in the command palette opens it on the repository of the focused pane, or goes to the one that's open. With the block focused, the palette's other dffy actions run in the repository of the row you selected. After you install another version of dffy's actions, close an open block and open it again: it keeps the old version until then.

```
AGENTS
  ◐ claude                               working
    Say who gets live events
  ● pi · reviewer                           done

ANSWERED  1
▌ untested  No test covers a refund.
▌ bank.py:8 · claude: Fixed, with a test.

NEW  1
  wrong  Divides by 0.
  orders.py:42 · pi ran it

WITH AN AGENT  1
  unsafe  Prints the token.
  login.py:17 · with claude

  3 other open threads
────────────────────────────────────────────────
bank.py:8
No test covers a refund.

claude
Fixed, with a test. It refunds an order twice.

enter open · r reply · x resolve · R review
```

A review with it goes like this:

1. `d` opens the changes in dffy, where you can read them and [have them checked](viewer.md#checking-a-change). Or `R` starts an agent in a pane to review them. What either finds shows under `NEW`.
2. `f` has the finding you select fixed by your agent's session, and it moves to `WITH AN AGENT`.
3. The answer shows under `ANSWERED`. Read it below the list, then press `x` if you're done with it. If you aren't, `r` tells the agent what's left to do.

- `AGENTS` are the programs in this Rex session that report what they do, as Claude Code and Pi can, and the reviewers dffy started.
- `ANSWERED` has threads you took part in where somebody else spoke last, and `NEW` those that others started.
- `WITH AN AGENT` has what you sent, until it's answered.
- The other open threads are a count: yours that you sent to nobody, and those nobody touched in a week. `enter` lists them.

It lists the current branch's threads from your own changes' comments file, not those of a code host's review. When agents work in several working trees, each has its own part.

| Key | Does |
|---|---|
| `enter` | Opens the thread in dffy, or goes to the agent's pane. `q` in dffy comes back |
| `d` | Opens the working tree's uncommitted changes in dffy, or goes to the dffy that's open there |
| `f` | Sends a new thread to the agent's session that listens ([viewer.md](viewer.md#sending-to-a-running-session)). If it isn't clear which, you pick |
| `r` | Replies, and sends the thread as `f` does. When it reaches no session, your reply is kept |
| `x` | Resolves the thread. `u` takes the last one back |
| `R` | Starts an agent on a review of the working tree's changes, as [`dffy agents review`](agents.md#start-one-to-review) does |

`j` and `k`, the arrows, the wheel and a click select. `ctrl+d` and `ctrl+u` scroll a thread too long for the block. To open the block with a key, bind its action in Rex's config file:

```lua
rex.bind("cmd+shift+r", "dffy_block")
```

dffy opens between the block and the panes right of it, so your agents keep theirs. With a dffy open in the tab already, for another working tree, the new one shares its space.

If an agent is still at work in the working tree, `R` offers to wait until it stops, since a finding on lines that change meanwhile is lost. Press `R` again to take that back.

If the block doesn't show, `dffy doctor` says whether Rex runs it, and why not.

## A block of your own

`dffy comments waiting` gives what the Review block shows as JSON ([comments.md](comments.md#whose-turn-it-is-dffy-comments-waiting)), so a block of yours can show it another way. This one lists the threads, opens one in dffy with `enter`, and with `s` sends it to your other blocks as a [RexKit `selection` message](https://github.com/ZBGC/rexkit/blob/main/docs/block-messages.md), which a notes or chat block can take.

Save it as `waiting/block.lua` in Rex's config directory, `~/.config/rex`:

```lua
local dim = rex.tui.style{ dim = true }
local dffy = rex.settings.dffy

local function read(self)
  local cache = self.cache
  cache.tree, cache.threads, cache.problem = nil, {}, nil
  local ran, why = rex.exec({ dffy, "comments", "waiting", self.options.dir }, { timeout = 10 })
  if ran and ran.ok then
    cache.tree = rex.json.decode(ran.stdout).trees[1]
    cache.threads = cache.tree and cache.tree.threads or {}
    cache.problem = cache.tree and cache.tree.error
  else
    cache.problem = why or ran.stderr
  end
  self:redraw()
end

-- Runs dffy only when a file the threads come from changed.
local function look(self)
  local stamp = ""
  for _, path in ipairs(self.cache.tree and self.cache.tree.watch or {}) do
    local file = rex.fs.stat(path)
    stamp = stamp .. " " .. (file and file.mtime or 0)
  end
  if stamp ~= self.cache.stamp then
    self.cache.stamp = stamp
    read(self)
  end
end

local function start(self)
  if self.cache.timer then return end
  self.cache.threads = {}
  self.cache.timer = self:every(1, look)
  self:after(0, read)
end

local function selected(self)
  return self.cache.threads[self.cache.at or 1]
end

rex.block_type{
  name = "com.example.waiting.pane",
  title = "Waiting",
  description = "The review threads that wait.",
  create = start,
  draw = function(self, frame)
    -- A block that Rex restores is drawn without create.
    if not self.cache.timer then return self:after(0, start) end
    if self.cache.problem then return frame:print(1, 1, self.cache.problem) end
    self.cache.list = frame:list{
      items = self.cache.threads,
      selected = self.cache.at or 1,
      last = self.cache.list,
      columns = { {}, { align = "right" } },
      row = function(thread)
        return { thread.says:gsub("%c", " ") .. " ", dim(thread.turn .. " · " .. thread.path) }
      end,
    }
  end,
  key = function(self, event)
    local step = ({ up = -1, down = 1 })[event.key]
    if step and self.cache.list then
      self.cache.at = self.cache.list:move(self.cache.at or 1, step)
    end
  end,
  methods = {
    open = {
      title = "Open in dffy",
      description = "Open the thread in a split.",
      keys = "enter",
      run = function(self)
        local thread = selected(self)
        if not thread then return end
        rex.session.new_split{
          anchor_id = self.id, direction = "horizontal", side = "after", focus = true,
          layout = { block = {
            flavor = "com.superlogical.terminal.shell",
            options = { command = { dffy, "--thread", thread.id }, cwd = self.cache.tree.root },
          } },
        }
      end,
    },
    share = {
      title = "Send to other blocks",
      description = "Send the thread to the session's blocks that take a selection.",
      keys = "s",
      run = function(self)
        local thread = selected(self)
        if not thread then return end
        local data = rex.json.encode{
          directory = self.cache.tree.root, path = thread.path, line = thread.line,
          note = thread.says,
        }
        -- After this method, so that two blocks can't wait for each other.
        self:after(0, function()
          for _, block in ipairs(rex.session.list_blocks{}.blocks) do
            if block.block_id ~= self.id then
              -- One that takes no messages answers with an error.
              rex.block.call(block.creator_name, "block_message", {
                block_id = block.block_id, topic = "selection", data = data, from = self.id,
              })
            end
          end
        end)
      end,
    },
  },
}
```

Load it in `init.lua`, with the path `which dffy` prints, as Rex's own `PATH` may not have it:

```lua
rex.plugin{
  name = "waiting", module = "waiting.block", settings = { dffy = "/opt/homebrew/bin/dffy" },
}
```

Then open it from a pane in your repository:

```sh
rex config reload
rex block new --split=left com.example.waiting.pane "{\"dir\":\"$PWD\"}"
```

A block that can't load gives no error there. `rex api call server.status '{}'` says why under `plugins`.
