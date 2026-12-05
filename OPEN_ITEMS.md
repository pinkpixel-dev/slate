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

### 1. `sync_preview` has no debounce

`Workspace::sync_preview` (`src/workspace/preview.rs`) runs from `text_changed`
(`src/workspace/mod.rs:390`) on every keystroke while a Markdown preview is open.
It clones the rope, spawns a task, `background_spawn`s a full-document string
materialization, and sets the preview text — once per keypress.

The other three mirrors `text_changed` fans out to are all debounced now:

- `recount_words` — `WORD_COUNT_DELAY`, 200 ms (`src/workspace/mod.rs:112`)
- `refresh_minimap` — `REFRESH_DELAY`, 300 ms (`src/workspace/minimap.rs:75`)
- `refresh_colors` — no timer, but early-returns unless `settings.color_swatches`,
  which now defaults to **off** (`src/storage.rs:66`)

So `sync_preview` is the only un-debounced per-keystroke path left, and it only
bites for Markdown-with-preview. That is a much smaller surface than it was before
the swatch default flipped, which is why it sits here rather than first.

**Fix.** Give it the same treatment as `recount_words`: one task per buffer,
replaced on each edit, with a timer before the work. Or fold it into a shared
debounce — see "Approaches considered" below.

### 2. `SessionWriter` uses an unbounded channel

`src/workspace/session.rs:76`, `:84`, `:114`. `mpsc::unbounded::<QueuedSnapshot>()`
with `unbounded_send`. There is no backpressure: a fast typist in a large file can
queue more snapshots than the writer drains, and each queued snapshot is a fully
materialized session string.

Worth noting what already helps — `schedule_session_save` debounces by a second, so
the queue only grows during a sustained second of typing, not per keystroke. That
makes this a tail-latency and memory concern rather than a per-keypress one.

Note the three debounce constants are not unified: 200 ms for word count, 300 ms for
the minimap, 1 s for the session. That may be deliberate, but if it isn't, it is
cheaper to notice now than after someone adds a fourth.

**Fix.** `mpsc::channel(n)` with a small bound, and `try_send` that drops the oldest
snapshot when full. Coalescing to the newest snapshot is strictly better than
queueing them, since only the last one is ever written.

### 3. Clippy: 4 warnings, all pre-existing

`cargo clippy --all-targets` currently reports exactly four. None were introduced by
the swatch-default or aria-label work:

| Where | Warning |
| --- | --- |
| `src/main.rs:210` | items after a test module |
| `src/single_instance.rs:60` | reference immediately dereferenced |
| `src/tab_color.rs:41` | very complex type |
| `src/workspace/buffer.rs:107` | too many arguments (8/7) — `Buffer::new` |

All four are cosmetic and none are in the hot paths. `Buffer::new`'s argument count
predates this session's changes; a `BufferParams` struct would fix it but touches
every construction site.

### 4. The `RenderKey` whitelist is untested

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

### 5. The syntax highlighter is dropped when a refresh is cancelled

`cancel_minimap_refresh` (`src/workspace/minimap.rs:96`) clears
`buffer.minimap.refresh` and nothing else. The highlighter built for the cancelled
pass goes with it, so the next refresh rebuilds it via `SyntaxHighlighter::new`.

Correct, just wasteful: cancel-and-restart cycles (typing through a burst) throw away
a built highlighter each time. Low impact — the rebuild is not on the per-frame path
— but it is the kind of thing that gets re-discovered and re-litigated.

**Fix.** Keep the last built highlighter on the buffer and reuse it when the language
hasn't changed.

### 6. `layout_swatches` is O(V²) per paint — deliberately not fixed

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

## Approaches considered for the debounce (item 1)

The shared-mirror idea — one debounced task doing colors, preview, and minimap
together — was tried three times and never landed; each attempt came back with no
usable edit. It is also arguably the wrong shape now:

- A single task would re-run *all* mirrors after every debounce, including the color
  scan even when swatches are off.
- The mirrors have different natural triggers. The minimap and word count want a
  typing pause; the preview wants one too, but only when a preview exists.
- Per-mirror debounce (what `recount_words` already does) is simpler and local.

Recommendation: copy the `recount_words` pattern into `sync_preview` and stop there.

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
  `partition_point` before this session; see item 6 above for what remains.

---

*193 tests pass as of 2026-12-04. Re-run `cargo test` and `cargo clippy
--all-targets` before acting on the line numbers here.*