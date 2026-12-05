# Open items

A ranked tracker, so work survives between sessions. Each entry says what is still
true, where it is, and what fixing it would take — checked against the source, not
remembered.

Line numbers below were verified on 2026-12-04 against the working tree. They drift;
the function and file names do not. Re-check before trusting a line number.

Detailed reasoning for several of these is in `PERFORMANCE_REVIEW.md`, which was
written as a tab-switching review and covers the same ground from a different angle.
Where the two disagree, the source wins.

---

## Ranked, most valuable first

### 1. macOS fails 15 tests in CI, and 14 of them are deterministic

Linux and Windows are green at the same commits. Only macOS is red: 179 pass, 15 fail.

Ranked first because it is the only open item with a failing test suite attached, and
because the obvious theory — that the `ctrl-` spelling was wrong on macOS — turned out
to be mostly irrelevant. Record that before someone re-derives it.

**Update 2026-12-05.** The `cmd-home`, `cmd-end`, `cmd-shift-home` and
`cmd-shift-end` chords are now bound in `src/workspace/mod.rs` `init` (context
`"Input"`), mirroring the `ctrl-` variants that gpui-base installs only off macOS.
The macOS CI run at `c6ad615` went from 15 failures to 3: the 12 cursor-placement
failures listed below now pass. The remaining 3 are separate: the two minimap tests
(`0` vs `301` lines) and `find_in_files_opens_the_match_at_its_line`
(`assertion failed: dialog_open(cx, handle)`).

**What the three runs say.** Across `29e75fe`, `2f00531` and `b954f96` the failing set
has been 18, 16, 15. Four tests were fixed by binding chords as `secondary-`
(`applying_a_color_keeps_the_format_and_undoes_in_one_step`, `ctrl_g_jumps_to_a_line`,
`saving_trims_line_ends_and_undo_brings_them_back`,
`sort_lines_runs_on_the_whole_file_as_one_undo_step`), two others broke and later
recovered, and **the remaining 14 have byte-identical assertion values in all three
runs**. Identical values across runs means deterministic, not flaky.

**They are a cursor-placement bug, not a key-mapping bug.** Every one of the 14 shares
a single signature: the cursor or selection lands somewhere the test did not expect,
usually at the document end instead of the start.

- `find_tests` (all three) report `"3 of 3"` where `"1 of 3"` is expected — the
  cursor was on the last match, i.e. still at the end, so the `secondary-home` in the
  `workspace_with` helper did not move it
- `colors_are_found_on_open_and_follow_typing` returns the two colors in reverse
  order — text typed after `secondary-end` landed at the document *start*
- `line_shortcuts_duplicate_move_and_undo` duplicates the last line (`"a\nb\nc\nc"`)
  where the first was expected (`"a\na\nb\nc"`)
- `disk_tests` and `session_tests` show typed text joined the other way round

**Control-modified keys do reach the keymap on macOS.** `navigation_tests` and
`palette_tests` press `ctrl-w`, `ctrl-p`, `ctrl-shift-f`, `ctrl-shift-t` and were
fully green before the conversion. So "macOS drops Control chords" is wrong, and the
`secondary-` work — which is correct on its own merits and gives Mac users `Cmd+F`,
`Cmd+S` — was never going to fix these.

**The one genuinely new failure.** `navigation_tests::find_in_files_opens_the_match_at_
its_line` fails on `assertion failed: dialog_open(cx, handle)` and has failed in both
runs since the conversion; `find_in_files` runs a background search, so it may be the
only timing-sensitive one in the set. Start there if you want a quick signal.

**Next pass.** Establish where the cursor actually is after `type_text` into a fresh
tab on macOS, and which of the first mover keys is being dropped. `find_tests` is the
smallest reproduction: its helper types, presses `secondary-home`, then opens Find, and
the very first assertion distinguishes the two.

### 2. Clippy: 3 warnings, all pre-existing — fixed

`cargo clippy --all-targets` reported exactly three. None were introduced by
the swatch-default, aria-label, or debounce work:

| Where | Warning | Fix |
| --- | --- | --- |
| `src/single_instance.rs:60` | needless borrow (a Unix-only view) | the borrow is required on Windows, where `path_bytes` returns `Vec<u8>`; `path_bytes` now returns `Vec<u8>` on every platform, so `&path_bytes(path)` is correct everywhere and clippy stays quiet on Linux |
| `src/tab_color.rs:41` | very complex type | the `THEME_CYCLE` cache tuple is now a `ThemeCycle` struct |
| `src/workspace/buffer.rs:107` | too many arguments (8/7) — `Buffer::new` | `Buffer::new` now takes `(id, BufferParams, window, cx)`; `BufferParams` groups document, text, indent width, show-whitespace, and word-wrap |

The `BufferParams` struct was
introduced at the one construction site (`push_buffer`); there were no other call
sites to touch.

The fourth, `main.rs` "items after a test module", is gone — moving the test module
to the end of the file fixed it.

### 3. The `RenderKey` whitelist is untested

`RenderKey` (`src/workspace/buffer.rs:25`) lists five fields — cursor, selection,
text length, scroll, visible row range. The observer compares it to decide whether a
cursor-blink notify should repaint the window.

It is a whitelist by construction: anything not in the key is invisible to the
repaint decision. That is the point, and also the risk. If a future change makes the
status bar or minimap depend on something outside the key, tabs stop redrawing and
nothing fails loudly. There is no test asserting that a blink-only notify skips the
repaint, so a regression would be silent.

**Fix.** A test that counts `cx.notify()`-driven repaints across a blink and asserts
the count does not move. Then adding a field to `RenderKey` becomes a deliberate,
covered act.

### 4. The syntax highlighter is dropped when a refresh is cancelled

`cancel_minimap_refresh` (`src/workspace/minimap.rs:96`) clears
`buffer.minimap.refresh` and nothing else. The highlighter built for the cancelled
pass goes with it, so the next refresh rebuilds it via `SyntaxHighlighter::new`.

Correct, just wasteful: cancel-and-restart cycles (typing through a burst) throw away
a built highlighter each time. Low impact — the rebuild is not on the per-frame path
— but it is the kind of thing that gets re-discovered and re-litigated.

**Fix.** Keep the last built highlighter on the buffer and reuse it when the language
hasn't changed.

### 5. `layout_swatches` is O(V²) per paint — deliberately not fixed

Kept here so it does not get re-ranked from the top of the list by someone reading
the old notes. It was ranked first in an earlier review and that was wrong.

`layout_swatches` (`src/workspace/color_swatches.rs`) calls `range_to_bounds` twice
per visible color line, and `range_to_bounds` scans `last_layout.lines` linearly per
call. So the naive reading is O(V²).

Three things make it a non-issue:

1. **V is the viewport row count**, roughly 30–60, and the loop breaks at
   `line.start > viewport_end`. A few thousand pointer-chases per paint, against an
   editor that is already doing full layout and paint.
2. **It is gated on content.** `render_with_swatches` returns early when
   `buffer.colors.is_empty()`, so files with no color values never call it at all.
3. **It is gated on the setting,** which now defaults off.

**The constraint that blocks a real fix.** `LastLayout` and its
`visible_line_byte_offsets` are `pub(super)` inside gpui-base, and
`line_and_position_for_offset` is not public. `range_to_bounds` is the *only*
public offset→pixels accessor on `EditorState`. There is no public way to reach the
layout rows, so a binary search from Slate is not possible — it would need a
gpui-base change or an upstream API.

Recording a `line` index on `ColorLine` during `scan()` would not fix it either: the
index gives you the row, but the swatch x still needs glyph-level layout, which is
what `range_to_bounds` is for. Don't bother without the upstream change.

---

## The debounce question is settled: per-mirror, not shared

The shared-mirror idea — one debounced task doing colors, preview, and minimap
together — was tried three times and never landed. It was also the wrong shape:

- A single task would re-run *all* mirrors after every debounce, including the color
  scan even when swatches are off.
- The mirrors have different natural triggers.
- Per-mirror debounce (what `recount_words` already does) is simpler and local.

Per-mirror won, and `sync_preview` now follows it with `PREVIEW_SYNC_DELAY`. Don't
re-open this without a reason.

### The trap that comes with any new debounce

A debounce moves work off the keystroke and onto a timer, and tests that type-then-
assert immediately stop seeing the update. Two preview tests broke this way and were
fixed with a `settle` helper (`advance_clock(400 ms)` then `run_until_parked`),
matching `minimap_tests`. Any new debounced path needs the same treatment in the
tests that exercise it.

---

## Done, for the record

So these do not get re-investigated:

- **`render_tab` allocated a `String` per tab per frame.** Fixed: `Buffer` now caches
  the accessibility label in a `RefCell` keyed on the dirty flag, and `render_tab`
  reads it. Lazy at read time rather than synced at every dirty transition, because
  the dirty flag flips from six files and a missed hook would show up as a stale
  "unsaved" label.
- **Color swatches defaulted to on.** Now off by default (`src/storage.rs`). The
  scan it schedules ran on every text change whether or not the file had color
  values, so non-web files paid for it and never saw a swatch. `swatches_start_off_
  and_the_toggle_catches_up` pins the new default and that toggling reaches text
  that was already open. See `MAINTAINER_NOTES.md` for what the flip does to
  existing saved configs.
- **`layout_swatches` scanning from the document start.** Already bounded by a
  `partition_point` before the perf work; see item 4 above for what remains.
- **`sync_preview` had no debounce.** Fixed: `PREVIEW_SYNC_DELAY`, 200 ms, in
  `src/workspace/mod.rs`. Follows the `recount_words` pattern rather than a shared
  mirror task.
- **`SessionWriter` used an unbounded channel.** Fixed: `mpsc::channel(1)` with
  `try_send`, and the worker drains to the newest snapshot before writing. Note
  `try_recv` yields the item directly where `try_next` yielded an `Option` — the
  shapes are not interchangeable.
- **`refresh_labels` was missing on the pristine-tab reuse path.** Fixed in
  `src/workspace/files.rs`; a tab that started as "Untitled" and was later given a
  file kept the stale label. `opening_a_file_into_pristine_untitled_renames_tab`
  covers it.
- **Test temp directories were keyed on the test's name.** Fixed: `temp_dir` /
  `test_dir` now append an atomic counter, so no two calls can share a directory
  whatever name they pass. Applied to all three copies (`src/storage.rs`,
  `src/workspace/tests.rs`, `src/theme/mod.rs`) — the other two had unique names only
  by luck. This was the intermittent Linux CI failure, where two storage tests both
  passed `"partial"` and each call's `remove_dir_all` wiped the other's files between
  the write and the read.

  **The trap, for any new path that reads files a test wrote.** `load_json`
  (`src/storage.rs`) falls back to `T::default()` on anything it cannot parse. A test
  that races therefore does not error, it silently gets the struct default and asserts
  against that. Look for a value that equals `Settings::default()` before looking for
  anything exotic.
- **Chords were spelled `ctrl-` everywhere.** Fixed: `secondary-`, which gpui resolves
  to `Cmd` on macOS and `Ctrl` elsewhere. `Ctrl+Tab` and `Ctrl+Shift+Tab` stay on
  `Ctrl` deliberately — macOS gives `Cmd+Tab` to the window manager. This is item 1's
  premise and it did not hold: the conversion moved the macOS count from 18 to 15 and
  changed *which* tests failed, without touching the deterministic core.

---

*194 tests pass locally as of 2026-12-05, and Linux and Windows CI were green at
`b954f96`. macOS CI fails 3 — item 1. Re-run `cargo test` and
`cargo clippy --all-targets` before acting on the line numbers here.*
