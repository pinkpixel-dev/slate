# Code Review: `text_format.rs`

## Summary

This module handles three core concerns: **line endings**, **normalization**, and **indentation detection**. The implementation is generally solid, but there are a few areas that could be improved or clarified.

---

### 1. `LineEnding::detect` — Minor Edge Case

```rust
pub fn detect(text: &str) -> Self {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    if crlf > 0 && crlf >= lf { Self::Crlf } else { Self::Lf }
}
```

**Potential issue**: If a file contains only `\r` (old Mac-style, no `\n`), then `crlf = 0`, `lf = 0`, and it returns `Lf`. That's reasonable behavior. However, the comment says "CRLF when at least half of the file's line breaks are `\r\n`" — but the condition is `crlf >= lf`, which means **more than or equal to** LF breaks, not necessarily a majority. This is fine, but could be clearer in a doc comment.

---

### 2. `Indent::detect` — Logic Complexity & Ambiguity

The indentation detection algorithm is clever (it uses step-counting to avoid being fooled by one-space indents from block comments), but it's **opaque** and has some subtle behaviors:

- **It only looks at leading whitespace**, ignoring trailing spaces/tabs. This means a file with `  \t` (two spaces then tab) would be misread — the algorithm sees three different step sizes and might pick the wrong width.
  
- **The "one-space steps are from block comments" heuristic** is reasonable, but there's no way to distinguish between actual one-space indents (e.g., in a minified file or certain linters) vs. comment stars. The code treats them identically — which is fine for most cases.

- **It picks the maximum width that appears**, so if a file has both 2-space and 4-space indents, it returns 4. This could be misleading in mixed-style projects.

---

### 3. `Indent::detect` Returns Default Width When Tabs Dominate

```rust
if tab_lines > space_lines {
    return Some(Self {
        hard_tabs: true,
        width: DEFAULT_INDENT_WIDTH, // always 4
    });
}
```

This is a bit arbitrary — why 4? What if the file uses tabs with width 2 or 8? The code ignores that and just returns `hard_tabs: true` with width 4. This could be confusing to users who expect the actual tab width to be detected.

---

### 4. No Handling of Empty/Single-Line Files

The function handles empty strings (returns `None`), but what about a file with exactly one line? It would also return `None`, which is fine, but there's no comment explaining why.

---

### 5. The `INDENT_SAMPLE_LINES` Constant

Setting this to 2000 seems arbitrary. A better approach might be:
- Use a smaller number (e.g., 100) for most files — the algorithm is O(n), so it doesn't need to scan huge files.
- Or make it configurable via an environment variable or feature flag.

---

### 6. Missing Error Handling / Edge Cases

The function panics if `spaces - previous` goes out of bounds (e.g., if a line has more than 8 leading spaces). This is fine for typical code, but could be documented as a precondition.

---

## Recommendations

1. **Add doc comments** explaining the heuristics used in `Indent::detect`.
2. **Consider making `INDENT_SAMPLE_LINES` configurable** (e.g., via an environment variable or feature flag).
3. **Handle the "tabs dominate" case more gracefully** — either detect the actual tab width or document that it defaults to 4.
4. **Add a test for mixed indentation widths** to ensure the algorithm doesn't break on real-world codebases.

---

## Overall Assessment

The module is functional and well-tested, but the logic in `Indent::detect` is somewhat opaque. For a production library, I'd recommend adding more documentation and perhaps splitting out the step-counting logic into its own function for clarity.