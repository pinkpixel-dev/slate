# Maintainer notes

Facts that are easy to rediscover the hard way. Written for whoever picks this up next,
so the reasoning is here and not just the conclusion.

---

## ropey 2.0.0-beta.1: a pinned beta we inherit

**TL;DR** — Slate builds against a pre-release rope library that it does not depend on
directly. Two layers of the UI stack pin it by exact version. Leave it alone: it cannot
move on its own, and nothing we write in `Cargo.toml` changes it.

### The chain

`ropey` appears in `cargo tree` but `grep ropey Cargo.toml` finds nothing. It arrives
transitively:

```
slate
└── gpui-kit 0.7.1            Cargo.toml: gpui-kit = { version = "0.7.1", ... }
    └── gpui-component 0.7.1
        └── gpui-base 0.7.1
            └── ropey = "=2.0.0-beta.1"
```

`gpui-component` pins ropey the same way. Both use **exact equality**
(`=2.0.0-beta.1`), not a range. That is the part worth remembering:

- We cannot bump ropey without gpui-base and gpui-component moving first.
- We cannot drop to 1.6.1 (the last stable) — different major, different shape.
- `Cargo.lock` is committed, so the version *and its checksum* are pinned in the repo.
  `cargo update` will not move it. There is no ambient drift here.

So the only event that changes any of this is a gpui-kit bump — a moment we choose.

### What is ropey's, and what is gpui-base's

This distinction matters when something breaks, because the two move independently.

`gpui_kit::component` is a plain re-export of `gpui_component`, and
`gpui_component::input::Rope` is `pub use ropey::Rope;` in gpui-base. So the `Rope` in
our signatures is ropey's own type, verbatim. `RopeExt`, by contrast, is **gpui-base's
own trait** (`gpui-base/src/input/base/rope_ext.rs`), implemented for ropey's types —
it is not part of ropey at all.

| What we call | Where it comes from |
| --- | --- |
| `Rope` (the type) | `ropey::Rope`, re-exported |
| `slice()`, `len()`, `len_chars()` | ropey |
| `lines_len()`, `line_start_offset()`, `line_end_offset()`, `slice_line()`, `slice_lines()` | gpui-base `RopeExt` |

gpui-base also selects the ropey features `metric_chars`, `metric_lines_lf` and
`metric_utf16`. ropey's own default is `metric_lines_lf_cr` + `simd`, so gpui-base
overrides the line metric. That selection is part of the contract with us — one more
reason the version is not ours to choose.

### Where it bites

Seven files touch the rope surface, for roughly 27 call sites:

- `src/workspace/chrome.rs`
- `src/workspace/color_swatches.rs`
- `src/workspace/go_to_line.rs`
- `src/workspace/links.rs`
- `src/workspace/minimap.rs`
- `src/workspace/session.rs`
- `src/workspace/word_complete.rs`

That is small enough to fix by hand in half an hour. It is **not** worth building an
isolation layer to funnel them through one module — more work now than it saves later.

### Version history

- `2.0.0-beta.1` — 2025-08-02. Newest published version. Not yanked.
- `2.0.0-alpha.3` — 2025-06-01
- `2.0.0-alpha.2`, `2.0.0-alpha.1` — 2024
- `1.6.1` — 2023-10-18, the last stable release

The 2.0 line has never gone stable.

### What would change this

A gpui-kit bump. As of 2026-12-04, gpui-kit 0.10.0 and 0.11.0 exist in the registry
and **still pin `=2.0.0-beta.1`**, so the pin has held across 0.7.1 → 0.11.0 with no sign
of moving. The thing to watch is gpui-kit 0.7.1 → 0.8.0, not ropey — and note that the
same bump could also move `text()` / `value()` and the `RopeExt` surface, which is the
part that actually reached commit `48ded05 fix: repair build after ropey 2 API changes`.

### If it does break

It breaks at `cargo check`, loudly, and only when someone bumps gpui-kit. The fix is
mechanical:

1. `cargo tree -i ropey` to see what pinned what.
2. Re-check the `Rope` / `RopeExt` split in the table above against the new gpui-base.
3. Fix the seven files. Expect changes around `&Rope` versus owned, and around
   `text()` / `value()`.

Do not try to override the pin from Slate's side. It will resolve, and then gpui-base will
be compiled against a rope whose feature set and line metric it did not ask for.

---

## Settings defaults: what `#[serde(default)]` actually does

**TL;DR** — adding a setting is safe for existing configs. Flipping one is a behaviour
change for anyone whose saved file lacks the key. Both are pinned by tests now.

`Settings` carries `#[serde(default)]` at the container level (`src/storage.rs`). That
fills a missing key from `Settings::default()` — the struct's own impl — not from each
field type's `Default`. `a_partial_settings_file_fills_from_the_struct_default` covers
it: a config holding only `{"word_wrap": true}` still gets `indent_width` from
`DEFAULT_INDENT_WIDTH`, not `0`.

Worth having tested, because the other reading is wrong in a way that would survive.
If serde filled from field types, every numeric setting would silently become its type's
zero on a config written before that setting existed. It doesn't — but nothing asserted
that until 2026-12-04.

### The corollary, which is the part that bites

Because the default lives in `Settings::default()`, changing a default changes behaviour
for existing users whose saved config predates the key, and leaves alone anyone who
saved it explicitly. `color_swatches` went `true` → `false` on 2026-12-04 and that is
the intended effect.

When writing it up, don't claim "fresh installs only" without checking what a saved file
actually contains. `save_settings` writes the whole struct, so a user who has ever
toggled *any* setting has a complete file — and one who never has, doesn't.

### Test helper trap

`open_workspace` (`src/workspace/tests.rs`) builds a `Storage::in_dir` over a fresh temp
dir, so every test starts from `Settings::default()`. Flip a default and tests that were
quietly relying on the old one break somewhere you weren't looking — not at the assertion
you'd guess.

This is how the swatch flip surfaced: `colors_are_found_on_open_and_follow_typing` failed
with `left: []`, because `refresh_colors` early-returns when swatches are off and
`buffer.colors` stayed empty. Four tests went at once.

Fix pattern, applied in `css_tab`: ask for the feature the way a user would, then park.
`set_color_swatches` schedules a `background_spawn`, so without a `cx.run_until_parked()`
immediately after it, `colors` is still empty at the first assert.

---

## Ranking: check the arithmetic before the framing

`layout_swatches` was ranked the top open item on the strength of a comment in the source
that said "O(V²)". It is O(V²), where V is the viewport row count — 30 to 60. A few
thousand pointer-chases per paint, against an editor already doing full layout. It should
have been near the bottom, and it is now written up as deliberately unfixed in
`OPEN_ITEMS.md`.

The habit to avoid: taking a complexity annotation at face value and ranking on it.
Substitute the real constant, then decide. `OPEN_ITEMS.md` records the reasoning for that
one so the next person doesn't re-rank it from stale notes.

---

*Verified against gpui-kit / gpui-component / gpui-base 0.7.1 and the crates.io index on
2026-12-04. Re-verify the table before trusting it after a gpui-kit bump.*