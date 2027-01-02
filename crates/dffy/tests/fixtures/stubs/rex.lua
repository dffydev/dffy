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

-- The tab's layout, as Rex gives it: a block, or a split of two such parts.
local layout

-- The part that's the block or the split `id`.
local function part_of(node, id)
  if not node then return end
  if node.block_id == id then return node end
  local split = node.split
  if not split then return end
  if split.split_id == id then return node end
  return part_of(split.before, id) or part_of(split.after, id)
end

local function measure(node, x, y, w, h)
  node.rect = { x, y, w, h }
  local split = node.split
  if not split then return end
  if split.direction == "horizontal" then
    measure(split.before, x, y, w * split.ratio, h)
    measure(split.after, x + w * split.ratio, y, w * (1 - split.ratio), h)
  else
    measure(split.before, x, y, w, h * split.ratio)
    measure(split.after, x, y + h * split.ratio, w, h * (1 - split.ratio))
  end
end

local function add(block, of)
  test.count = (test.count or 0) + 1
  block.block_id = "block:" .. test.count
  blocks[#blocks + 1] = block
  local new = { block_id = block.block_id }
  if not layout then
    layout = new
  else
    -- A pane of the test's own goes below the others.
    of = of or { direction = "vertical", side = "after" }
    local at = of.anchor_id and part_of(layout, of.anchor_id) or layout
    local old = { block_id = at.block_id, split = at.split }
    local first = of.side == "before"
    at.block_id, at.split = nil, {
      split_id = "split:" .. test.count, direction = of.direction, ratio = of.ratio or 0.5,
      before = first and new or old, after = first and old or new,
    }
  end
  measure(layout, 0, 0, 1, 1)
  return block.block_id
end

-- Takes the block `id` out of the layout, whose space goes to what's beside it.
local function take_out(node, id)
  local split = node and node.split
  if not split then return end
  for side, other in pairs{ before = "after", after = "before" } do
    if split[side].block_id == id then
      node.block_id, node.split = split[other].block_id, split[other].split
      return
    end
  end
  take_out(split.before, id)
  take_out(split.after, id)
end

local function find(id)
  for at, block in ipairs(blocks) do
    if block.block_id == id then return block, at end
  end
  error("no block " .. tostring(id))
end

-- Each character as one cell, which those the block draws are.
local function width(words)
  return select(2, words:gsub("[^\128-\191]", ""))
end

local terminal = {
  process = function(block) return { foreground = { cwd = block.cwd } } end,
  size = function(block)
    return { columns = math.floor(200 * part_of(layout, block.block_id).rect[3]) }
  end,
  program_status = function(block)
    return { records = { block.state and {
      app = block.app, effective_app = block.app, state = block.state, msg = block.msg, kind = block.waits_for,
    } } }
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
    width = width,
    truncate = function(words, most, tail)
      if width(words) <= most then return words end
      return words:sub(1, most - width(tail)) .. tail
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
      local layer = { layer_id = "layer:1", kind = "tiled", blocks = blocks, layout = layout }
      return { windows = { { window_id = "window:1", layers = { layer } } } }
    end,
    focus_block = function(of) test.focused = of.block_id end,
    new_split = function(of)
      assert(part_of(layout, of.anchor_id), of.anchor_id)
      local new = of.layout.block
      local creator = new.flavor:match("^(.*)%.")
      local block = { creator_name = creator, label = new.label, cwd = new.options.cwd }
      -- The viewer reports its state, as dffy itself.
      if creator == TERMINAL and not new.label then block.app, block.state = "dffy", "idle" end
      local id = add(block, of)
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

function test.reports(id, state, msg, waits_for)
  local block = find(id)
  block.state, block.msg, block.waits_for = state, msg, waits_for
  kind.on["terminal.program_status_changed"](review)
  settle()
end

function test.close(id)
  local _, at = find(id)
  table.remove(blocks, at)
  take_out(layout, id)
  measure(layout, 0, 0, 1, 1)
  test.focused = nil
  kind.on.block_closed(review, { block_id = id })
  settle()
end

-- The tab's panes by what runs in them: `|` is between two side by side, and
-- `/` between one above the other.
function test.arranged()
  local function name(node)
    if node.block_id then return find(node.block_id).app or "review" end
    local between = node.split.direction == "horizontal" and " | " or " / "
    return "(" .. name(node.split.before) .. between .. name(node.split.after) .. ")"
  end
  return name(layout)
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
  function frame:print(x, y, ...)
    local line = lines[from + y]
    lines[from + y] = line .. (" "):rep(x - 1 - width(line)) .. table.concat({ ... })
  end
  function frame:print_right(y, ...)
    self:print(self.width + 1 - width(table.concat({ ... })), y, ...)
  end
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

-- What the Review block shows, with `height` lines or 40.
function test.screen(height)
  local lines = {}
  for i = 1, height or 40 do lines[i] = "" end
  kind.draw(review, part(lines, 0, #lines))
  return (table.concat(lines, "\n"):gsub("\n+$", ""))
end

return test
