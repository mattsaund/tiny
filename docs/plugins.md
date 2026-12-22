# Plugins

A plugin is a Lua file in the `plugins` folder beside `tiny.conf`, or a folder in
there with an `init.lua`. `Plugins` in the settings opens it. Drop one in and
`*reload`. The same file works on every system, and nothing has to be installed for
it.

```lua
-- words.lua: *words counts the words of the file
tiny.command("words", function()
  local n = 0
  for _ in (tiny.text() or ""):gmatch("%S+") do n = n + 1 end
  tiny.status(n .. " words")
end)
```

```lua
-- tidy.lua: no spaces at the end of a line in a file that is saved
tiny.on("save", function(path)
  if path:match("%.md$") then return end
  local text = tiny.text()
  if text then tiny.set_text((text:gsub("[ \t]+\n", "\n"))) end
end)
```

```lua
-- look.lua: a plugin can set tiny up, too
tiny.set("theme.heading", "cyan bold")
tiny.set("tab_width", 2)
```

## What a plugin can call

| call | what it does |
|---|---|
| `tiny.command(name, f)` | `*name` calls `f` with a list of the words typed after it |
| `tiny.on("open", f)` | calls `f` with the path of each file that is opened |
| `tiny.on("save", f)` | the same for each file that is saved, and saves what `f` changes in it |
| `tiny.status(text)` | says something at the bottom left, as `print` does |
| `tiny.text()` | all of the file being edited, or `nil` if none is |
| `tiny.set_text(text)` | puts `text` in place of all of it |
| `tiny.insert(text)` | types `text` where the cursor is |
| `tiny.cursor()` | the line and the column the cursor is at, both counted from 1 |
| `tiny.go(line, column)` | moves it there, and `column` can be left out |
| `tiny.path()` | the path of the file, or of what the browser is on |
| `tiny.root()` | the path of the folder tiny is open on |
| `tiny.open(path)` | opens a file, by a path from that folder or a whole one |
| `tiny.get(name)` | what a [setting](settings.md) is: `true` or `false`, a number, or text |
| `tiny.set(name, value)` | changes one, for as long as tiny is open |
| `tiny.version` | which tiny this is, as text |

## Good to know

- What a plugin changes in a file at once is one step for undo.
- With several plugins that change a file as it is saved, each gets it as the one
  before left it, in alphabetical order.
- A command is one word. It cannot have the name of one of tiny's own, and of two
  plugins that want the same one the first gets it. tiny says so when it starts.
- After `tiny.open`, changes are for the file that was opened. What is in it can be
  read the next time tiny calls the plugin.
- `require("mine.parts")` loads `plugins/mine/parts.lua`.
- A mistake in a plugin is said at the bottom left, with its line, and nothing it
  was about to do is done. One that takes more than two seconds is stopped.
- Lua is version 5.4 with its own library, files and programs included. A plugin
  can do whatever you can, so look at one before you use it.
