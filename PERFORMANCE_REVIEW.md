# Slate performance review: tab switching

Date: 2026-12-04

This review focuses on the intermittent lag when switching between tabs. The
switch itself is cheap: `Workspace::activate` only changes an index, focuses
the editor, scrolls the strip, and notifies (`src/workspace/mod.rs:319`).
Only the active editor is rendered (`src/workspace/mod.rs:729`). The cost is
therefore not the click; it is the work `activate` fans out into, plus the
first paint of the newly active document.

The findings below are ordered by likely impact. Defaults matter here:
`restore_session`, `show_minimap`, and `color_swatches` are all on
(`src/storage.rs:51-72`), so a normal tab switch exercises most of these paths.

## 1. Every tab switch schedules a full session snapshot and disk write

**Impact: highest.** `activate` always calls `schedule_session_save()`
(`src/workspace/mod.rs:330`). One second later `write_session` runs on the UI
thread (`src/workspace/session.rs:176`):

- `collect_session` (`src/workspace/session.rs:136`) calls `editor.value()`
  for every dirty or untitled buffer, materializing the complete rope
  (`gpui-base/src/input/base/state.rs:1257`).
- `to_json` pretty-prints the whole session (`src/storage.rs:259`).
- `write_atomic` performs a synchronous file write and rename
  (`src/storage.rs:264`).

The cost is proportional to all unsaved text, not the newly active tab, and it
happens even when only the active index changed. The one-second debounce makes
the hitch intermittent.

**Fix:** snapshot only cheap rope clones and metadata on the UI thread, then
materialize strings, serialize, and write on a background worker. Serialize
session writes through one worker so an older snapshot cannot overwrite a newer
one. Keep the explicit synchronous write for quitting/tests, but stop the
debounced tab-switch path from touching the UI thread.

## 2. First visit to a tab starts a full-document minimap build immediately

**Impact: high for large files.** `activate` calls `ensure_minimap()`
(`src/workspace/mod.rs:329`), which calls `refresh_minimap(id, Duration::ZERO,
...)` (`src/workspace/minimap.rs:81`). That copies the full rope to a
`String` and runs syntect over up to 2 MiB
(`MAX_HIGHLIGHT_BYTES`, `src/workspace/minimap.rs:21`). It is off-thread, but
rapid Ctrl+Tab cycling piles up full-document parses that compete with the UI.

**Fix:** use the existing 300 ms `REFRESH_DELAY` on tab activation
(`src/workspace/minimap.rs:19`), and cancel the previous tab's pending build
when leaving it. Theme and preference changes can keep their immediate path.

## 3. Swatch layout scans from the top of the document on every paint

**Impact: high for large, color-heavy files.** `layout_swatches`
(`src/workspace/color_swatches.rs:232`) walks every `ColorLine` from the
document start and calls `range_to_bounds` twice per line. `range_to_bounds`
itself loops the laid-out visible lines
(`gpui-base/src/input/base/state.rs:916`, `:3635`). Lines above the viewport
all map to the first visible row and are skipped, but they are still scanned.
A deep-scrolled CSS/HTML/JS file therefore costs
O(color lines above viewport x visible lines) on the switch frame and on every
paint while active.

**Fix:** use `EditorState::visible_row_range()` to get the visible byte range,
binary-search `ColorLine::end` to find the first intersecting line, and stop
once a line starts below the viewport.

## 4. With Find open, a tab switch runs a whole-document search synchronously

**Impact: medium-high.** `sync_find()` (`src/workspace/find_bar.rs:118`)
calls `run_search()` (`:133`) whenever the active buffer changes.
`set_search_query` runs `matcher.update(&self.text)` over the entire rope on
the UI thread (`gpui-base/src/input/editor/search.rs:172-181`). A large file
plus an open find bar produces a hitch on every visit.

**Fix:** defer the switch-triggered search briefly and re-check that the same
tab is still active. Query edits and explicit navigation can stay immediate.
Kit has no public API for injecting precomputed matches, so deferral is the
safe fix without forking the editor.

## 5. The whole workspace re-renders twice a second from cursor blink

**Impact: medium and continuous.** `Buffer::new` observes the editor with
`cx.observe(&editor, |_, _, cx| cx.notify())` (`src/workspace/buffer.rs:102`).
Kit's cursor blink toggles every 500 ms
(`gpui-base/src/input/base/blink_cursor.rs`), notifying the editor and then the
workspace. That rebuilds the tab strip, title bar, status bar, minimap wrapper,
and overlays.

Every tab-strip frame also does avoidable per-tab work:

- `tab_hsla()` rebuilds `theme_cycle(theme)` for every tab
  (`src/workspace/prefs.rs:16`), allocating a `Vec` and doing ten
  highlight-theme style lookups (`src/tab_color.rs`).
- `render_tab()` allocates a label, path string, drag group, aria label, and a
  context-menu closure box for each tab (`src/workspace/tab_strip.rs:90`,
  `:152`; `src/workspace/tab_menu.rs`).

**Fix:** only notify the workspace when the editor's cursor, selection, text
length, scroll position, or visible rows actually change. Cache the theme cycle
by highlight-theme address. Cache tab labels, path labels, and drag groups on
the buffer, and refresh them after Save As. Build menu data lazily from the
current workspace state.

## 6. File watches are recalculated on every activation

**Impact: low-medium.** `mod.rs:328` calls `sync_file_watches()`
(`src/workspace/disk_watch.rs:86`), which builds a `HashSet` of every open
buffer's parent directory and re-syncs watchers. That set only changes when
tabs open, close, or are saved under a new path.

**Fix:** move the sync to those events and remove it from `activate`.

## 7. Markdown/plain-text word count can copy the whole document

**Impact: medium for large prose files.** `render_status_bar` calls
`buffer.words(cx)` for Markdown and plain text (`src/workspace/chrome.rs:262`).
On a cold cache, `words()` does
`text().to_string().split_whitespace().count()`
(`src/workspace/buffer.rs:172`). Switching to a large Markdown tab whose count
was invalidated means a full text copy on the UI thread.

**Fix:** count words from a rope clone on the background executor after text
changes, with a per-buffer generation so only the newest result is applied.

## 8. Secondary hot paths

- `refresh_colors()` copies and scans up to 2 MiB on every keystroke
  (`src/workspace/color_swatches.rs:26`). Move the scan off-thread and cancel
  superseded scans.
- `sync_preview()` materializes the full editor value on every keystroke while
  the preview is open (`src/workspace/preview.rs:38`). Materialize the rope
  off-thread and only call `set_text` on the UI thread.
- `Buffer::new()` scans colors on the UI thread when opening a file
  (`src/workspace/buffer.rs:79`). Initial buffers can start with an empty scan
  and use the same background scan path as edits.

## Implementation order

1. Session snapshot/write off the UI thread.
2. Minimap activation debounce and cancellation.
3. Visible-range swatch layout.
4. Deferred Find search on tab switches.
5. Blink-driven render filtering, theme-cycle cache, tab-string cache.
6. File-watch sync on lifecycle events.
7. Async word count.
8. Async color and preview mirroring.
