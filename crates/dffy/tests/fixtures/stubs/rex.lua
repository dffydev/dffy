-- Rex as far as dffy's actions and its Review block use it, for a test that
-- runs both: a session of one tab, whose panes, keys and clock are the test's.
-- It's given what Rex does outside Lua: `run`, `stat`, `encode`, `decode` and
-- the dffy to run, `bin`.

local host = ...

local TERMINAL = "com.superlogical.terminal"

-- Which shell runs the reviewers' list is the user's own to say.
os.getenv = function() end

local test = { opened = {}, focused = nil }
local blocks, picks, actions = {}, {}, {}
-- The Review block's type, and the one that's open.
local kind, review
local clock, timers = 0, {}

-- Runs what's due, and what becomes due by that.
local function settle()
  local ran
  repeat
    ran = false
    for i, timer in ipairs(timers) do
      if timer.at <= clock then
        if timer.every then timer.at = clock + timer.every else table.remove(timers, i) end
        timer.fn(review)
        ran = true
        break
      end
    end
  until not ran
end

local function add(block)
  test.count = (test.count or 0) + 1
  block.block_id = "block:" .. test.count
  blocks[#blocks + 1] = block
  return block.block_id
end

local function find(id)
  for at, block in ipairs(blocks) do
    if block.block_id == id then return block, at end
  end
  error("no block " .. tostring(id))
end

local terminal = {
  process = function(block) return { foreground = { cwd = block.cwd } } end,
  size = function() return { columns = 200 } end,
  program_status = function(block)
    return { records = { block.state and { app = block.app, state = block.state } } }
  end,
}

rex = {
  settings = { bin = host.bin },
  exec = host.run,
  fs = { stat = host.stat },
  json = { encode = host.encode, decode = host.decode },
  plugin = function() end,
  action = function(of) actions[of.name] = of end,
  block_type = function(of)
    for name, method in pairs(of.methods) do
      -- Rex takes "R" for "r".
      assert(not method.keys or method.keys == method.keys:lower(), name)
    end
    kind = of
  end,
  layout = { block = function(of) return { block = of } end },
  text = {
    wrap = function(words, width)
      local lines = {}
      for at = 1, math.max(1, #words), width do lines[#lines + 1] = words:sub(at, at + width - 1) end
      return lines
    end,
  },
  tui = { style = function() return function(words) return words end end },
  ui = { pick = function() return table.remove(picks, 1) end },
  block = {
    call = function(creator, method, args)
      local block = find(args.block_id)
      if block.creator_name ~= creator then return nil, "another creator's block" end
      if creator == TERMINAL then return terminal[method] and terminal[method](block) end
      return kind.methods[method].run(review, args)
    end,
  },
  session = {
    list_blocks = function() return { blocks = blocks } end,
    view = function()
      local layer = { layer_id = "layer:1", kind = "tiled", blocks = blocks }
      return { windows = { { window_id = "window:1", layers = { layer } } } }
    end,
    focus_block = function(of) test.focused = of.block_id end,
    new_split = function(of)
      find(of.anchor_id)
      local new = of.layout.block
      local creator = new.flavor:match("^(.*)%.")
      local id = add{ creator_name = creator, label = new.label, cwd = new.options.cwd }
      if creator == TERMINAL then
        test.anchor = of.anchor_id
        test.opened[#test.opened + 1] = string.format("%s in %s%s",
          table.concat(new.options.command, " ", 2), new.options.cwd,
          of.focus and "" or ", behind")
      else
        review = {
          id = id, options = new.options, cache = {},
          redraw = function() end,
          input = function(_, of)
            for field in pairs(of) do assert(field == "title" or field == "value", field) end
            test.asked = of.title
            return test.typed
          end,
          after = function(_, secs, fn) timers[#timers + 1] = { at = clock + secs, fn = fn } end,
          every = function(_, secs, fn)
            timers[#timers + 1] = { at = clock + secs, every = secs, fn = fn }
            return #timers
          end,
        }
        kind.create(review)
      end
      return { block_ids = { id } }
    end,
  },
}

-- A pane where `app` runs in `cwd` and reports `state`.
function test.pane(cwd, app, state)
  return add{ creator_name = TERMINAL, cwd = cwd, app = app, state = state }
end

function test.reports(id, state)
  find(id).state = state
  kind.on["terminal.program_status_changed"](review)
  settle()
end

function test.close(id)
  local _, at = find(id)
  table.remove(blocks, at)
  test.focused = nil
  kind.on.block_closed(review, { block_id = id })
  settle()
end

-- Runs an action from the pane `id`, whose lists are answered with `answers`.
function test.act(name, id, answers)
  picks = answers
  actions[name].run({ block_id = id })
  settle()
end

function test.pass(secs)
  for _ = 1, secs do
    clock = clock + 1
    settle()
  end
end

-- Presses a key in the Review block: a method's, else one for the block.
function test.press(key)
  local run = function() kind.key(review, { key = key }) end
  for _, method in pairs(kind.methods) do
    if method.keys == key then run = function() method.run(review) end end
  end
  run()
  settle()
end

local function part(lines, from, height)
  local frame = { height = height, width = 72 }
  function frame:print(_, y, ...)
    lines[from + y] = lines[from + y] .. table.concat({ ... })
  end
  function frame:apply() lines[from + 1] = ">" .. lines[from + 1] end
  function frame:row(y) return part(lines, from + y - 1, 1) end
  function frame:hints(all)
    for _, hint in ipairs(all) do
      lines[from + 1] = lines[from + 1] .. hint.key .. " " .. hint.label .. "  "
    end
  end
  function frame:cut_bottom(n)
    return part(lines, from, height - n), part(lines, from + height - n, n)
  end
  return frame
end

-- What the Review block shows, with `>` before the row selected.
function test.screen()
  local lines = {}
  for i = 1, 40 do lines[i] = "" end
  kind.draw(review, part(lines, 0, #lines))
  return (table.concat(lines, "\n"):gsub("\n+$", ""))
end

return test
