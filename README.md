# Slate

**A fast, minimal text editor, built with GPUI Kit**

![Slate editor](screenshot.png)

## Features

- Tabs: open as many files as you like, drag to reorder, middle-click to close
- Color-coded tabs: a thin colored line along the top of each tab makes it easy to find in a crowded row. By default, tabs cycle through the current theme's syntax colors, so they change with the theme. You can switch to coloring by language, or turn it off, in Settings. Right-click a tab to give it its own color (a preset or any custom color), which is remembered per file. The same menu has Copy Path and Reveal in File Manager
- Open and save files with your desktop's native file dialogs, or from the terminal with `slate notes.md todo.txt`
- An Open Recent menu next to the Open button
- A file sidebar for browsing a folder, toggled from the View menu or the command palette. It hides dotfiles and folders like `node_modules` until you ask for them, updates by itself when files change, and remembers how wide you dragged it. The header is a clickable path, so you can go up a level, jump to any folder above, or right-click a folder to make it the new root
- Build with `Ctrl+B`: `cargo build` for a Cargo project, `npm run build --if-present` for a `package.json`, `make` for a Makefile, `rustc` for a standalone Rust file, and `python3` for a Python file. The output streams into a panel along the bottom, which also takes input so builds that ask questions keep working
- Syntax highlighting for 23 languages, picked automatically from the file name
- Line numbers, code folding, undo and redo, and multiple cursors (`Alt+Click`, or `Alt+Shift+Up/Down`)
- Line shortcuts: duplicate a line (`Ctrl+Shift+D`), move lines up or down (`Alt+Up/Down`), and comment or uncomment them (`Ctrl+/`), and join them (`Ctrl+J`). Sort Lines and Uppercase / Lowercase / Title Case are in the command palette. Comments use the right syntax for the language, and languages without line comments (HTML, CSS, Markdown) get each line wrapped instead
- Ctrl+click a URL to open it in your browser, or a file path to open it in a tab. Holding Ctrl underlines it first. Relative paths are looked up next to the current file, then in the sidebar folder
- Go to Line (`Ctrl+G`). Type `42`, or `42:10` to land on a column too
- Quick Open (`Ctrl+P`) for fuzzy-finding a file in the sidebar folder. With no folder open, it searches the folder of the file you're on, and with no file either, it lists your recent files
- Find in Files (`Ctrl+Shift+F`) searches the text of every file in that same folder. Pick a result and the file opens right on the matching line
- Closed a tab by accident? `Ctrl+Shift+T` brings it back
- Zoom the editor text with `Ctrl+=` and `Ctrl+-`, `Ctrl`+scroll, and `Ctrl+0` to reset. Zoom only lasts until you close Slate, so your real font size stays whatever Settings says
- A find and replace bar (`Ctrl+F`, `Ctrl+H`) with a match counter and a Match Case toggle. It starts at your cursor and selects the match it lands on
- Session restore: start Slate without any files and it reopens your last tabs and sidebar folder, unsaved edits included. Quitting doesn't nag you about unsaved tabs, because they'll be right there next time. You can turn this off in Settings
- Slate notices when an open file changes on disk. Tabs without edits just reload. If you have unsaved edits, a bar asks whether to reload or keep yours. Compare on that bar (or Compare with Disk in the palette) opens a read-only tab showing exactly what's different. A deleted file stays open, marked unsaved, so saving puts it back
- A dot by the file name when you have unsaved edits. Closing an unsaved tab asks Save / Don't Save / Cancel, and so does quitting when session restore is off or you opened Slate with files
- Word wrap (`Alt+Z`) and Show Whitespace toggles in the status bar, next to the cursor position, a count of what's selected, and the language. Markdown and plain text tabs get a word count there too
- Slate guesses each file's indentation (tabs or spaces, and how wide) and line endings when it opens. When a file doesn't show its own indentation, Slate uses the Tab width from Settings. Both show in the status bar, and clicking them lets you switch. A CRLF file stays CRLF when you save, unless you change it there
- One Slate at a time: running `slate notes.txt` while Slate is already open adds a tab to that window instead of starting a second copy. Launched from an app launcher or file manager, it brings that window to the front too
- 39 built-in themes, including Slate Dark (charcoal surfaces with a muted cyan-blue accent), Slate Blue (blue-gray slate with blue, cyan, and purple syntax), Neon (dark charcoal with bright neon syntax colors), Catppuccin, Gruvbox, Tokyo Night, and Solarized. Switch from the palette button in the title bar
- A minimap (`Ctrl+Shift+M`) with syntax colors along the right edge. Click or drag it to move around
- A live Markdown preview (`Ctrl+Shift+V`) that opens next to the editor and updates as you type
- Color swatches: a small square after any line with a hex, `rgb()`, or `hsl()` color in it. Click it (or run Edit Color from the palette with your cursor on the value) to pick a new color, and Slate rewrites the value in the same format
- Word completion: as you type, the rest of a word from the same file (or another open tab) shows up in gray, and Tab accepts it
- A command palette (`Ctrl+Shift+P`) for running any command by name, with its shortcut shown next to it
- A settings panel (`Ctrl+,`) for the theme, interface and editor fonts, font sizes, tab width, word wrap, the minimap, color swatches, word completion, trimming whitespace on save, session restore, tab color mode, and hidden files

Slate only opens UTF-8 text. Binary files and other encodings get an error message instead of loading as garbled text, so saving can't quietly damage them.

### Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+N` | New file |
| `Ctrl+O` | Open |
| `Ctrl+S` | Save |
| `Ctrl+Shift+S` | Save As |
| `Ctrl+Shift+O` | Open folder |
| `Ctrl+B` | Build |
| `Ctrl+Shift+P` | Command palette |
| `Ctrl+P` | Quick Open |
| `Ctrl+Shift+F` | Find in Files |
| `Ctrl+G` | Go to Line |
| `Ctrl+Shift+V` | Markdown preview |
| `Ctrl+Shift+M` | Minimap |
| `Ctrl+,` | Settings |
| `Ctrl+W` | Close tab |
| `Ctrl+Shift+T` | Reopen closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+F` | Find |
| `Ctrl+H` | Find and replace |
| `F3` / `Shift+F3` | Next / previous match |
| `Ctrl+Shift+D` | Duplicate line |
| `Alt+Up` / `Alt+Down` | Move line up / down |
| `Ctrl+/` | Toggle comment |
| `Ctrl+J` | Join lines |
| `Ctrl+Click` | Open the URL or file path under the mouse |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` / `Ctrl`+scroll | Zoom in / out / reset |
| `Alt+Z` | Word wrap |
| `Ctrl+Q` | Quit |

### Preferences

Your preferences live in `~/.config/slate/settings.json`, and custom themes go in `~/.config/slate/themes/`. Recent files and tab colors live in `~/.local/state/slate/state.json`, and your last session (including the text of unsaved tabs) lives in `~/.local/state/slate/session.json`. They're all plain JSON, so you can edit or delete them. Slate falls back to defaults if one is missing.

### Custom themes

Slate uses GPUI Kit's theme format. The easiest way to start is to copy one of the files from [`themes/`](themes) into `~/.config/slate/themes/`, rename the theme inside it, and edit the colors. The Open Folder button in Settings takes you straight there.

Slate watches that folder, so your changes show up as soon as you save the file. If you give your theme the same name as a built-in one, yours replaces it. If a file has a JSON mistake, you'll get an error notification telling you which file.

### Languages

Bash/Shell, C, C++, CSS, Diff, Go, HTML, Java, JavaScript, JSON, Lua, Makefile, Markdown, PHP, Python, Ruby, Rust, SQL, TOML, TSX, TypeScript, YAML, and Zig. Anything else opens as plain text.

## Install

On Arch and Arch-based distros (CachyOS, EndeavourOS, Manjaro), Slate is on the AUR as `slate-editor`. The name `slate` was already taken by a pixel art editor, and both install a `slate` command, so pacman won't let you have the two at once.

```bash
yay -S slate-editor
```

OR 

```bash
paru -S slate-editor
```

On anything else, build it yourself with the steps below.

## Requirements

- macOS, Windows, or Linux
- Rust 1.92 or newer
- A working graphics driver for GPUI's renderer

Slate is cross-platform, but Linux has the most direct package/runtime notes today. On Linux, Wayland and X11 sessions are supported. File dialogs and "Reveal in File Manager" use the platform's native integrations; on Linux that means an XDG desktop portal backend should be available on most desktop environments.

On Arch-based Linux systems, you probably already have the runtime libraries. If the build complains about something missing, these are the usual ones:

```bash
sudo pacman -S --needed base-devel vulkan-icd-loader libxkbcommon libxkbcommon-x11 wayland fontconfig openssl
```

If Slate prints "couldn't open a window" on Linux and exits, it may not have found a usable Vulkan driver. Run `vulkaninfo --summary` to check. On Arch, the driver packages are `vulkan-radeon`, `vulkan-intel`, and `nvidia-utils`. Also check that `VK_LOADER_DRIVERS_SELECT` isn't set to a filter that hides your GPU's driver.

## Build and run

```bash
git clone https://github.com/pinkpixel-dev/slate.git
cd slate
cargo run --release
```

To open files straight away, pass them after `--`. A folder opens in the sidebar, and a path that doesn't exist yet opens as an empty file and gets created when you save:

```bash
cargo run --release -- path/to/file.md
```

Run `slate --help` to see the options and `slate --version` for the version. A file whose name starts with a dash has to go after `--`, or be written as `./name`.

The first build compiles a lot of dependencies, so it takes a few minutes. After that, rebuilds are quick.

## License

Apache 2.0. See [`LICENSE`](LICENSE).

The themes in `themes/kit/` come from [GPUI Kit](https://github.com/longbridge/gpui-kit) v0.7.1, which is also Apache 2.0.

## Notes for maintainers

[`MAINTAINER_NOTES.md`](MAINTAINER_NOTES.md) records dependency facts that are easy to rediscover the hard way — starting with why Slate builds against a beta of ropey that it does not depend on directly.

Made with 💖 by [Pink Pixel](https://pinkpixel.dev)
