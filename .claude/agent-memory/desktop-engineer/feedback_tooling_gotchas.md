---
name: tooling-gotchas
description: Shell and tooling quirks hit while editing this repo on Windows
metadata:
  type: feedback
---

Bash heredocs containing quotes can fail through the rtk hook ("unexpected EOF"), and `rtk read` rewrites get blocked in auto mode. Write multi-line edit scripts with the Write tool into the scratchpad and run them with `uv run <file>`; read files with the Read tool.

**Why:** two bash calls failed this way in the Gmail/toast task.
**How to apply:** for multi-replace edits, Write a small Python script (assert each old string occurs once) instead of a heredoc.

`bash scripts/cargo.sh` with `CARGO_TARGET_DIR=C:/Users/hibat/cal-target-settings` works; C: is nearly full, so never add another target dir. `windows` 0.61 gates `RegisterClassW`/`WNDCLASSW` behind `Win32_Graphics_Gdi`.

- Never run `git rm --cached` or an interactive `rm` to delete a tracked file: it stages the deletion and `rm` can hang on a prompt. Use `rm -f` and leave the index alone.
- Tests: `debug_bounds` needs `.debug_selector` on the element and takes a `&'static str`; a gpui test window ignores the drawn width for layout limits, so assert `<=` limits, not exact fits.
