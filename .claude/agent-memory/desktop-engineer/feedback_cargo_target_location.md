---
name: cargo-target-location
description: Cargo target directories for release or test builds must live under C:\Users\hibat\code\, not C:\Users\hibat\
metadata:
  type: feedback
---

Use `CARGO_TARGET_DIR=C:/Users/hibat/code/cal-target-<name>` (for example `cal-target-release`), never a folder directly under `C:\Users\hibat\`. Also keep build and test logs under `C:\Users\hibat\code\` or the scratchpad.

**Why:** the user's stated preference (coordinator message, 2026-12-08); the coordinator moves the old `C:\Users\hibat\cal-target-release` and `cal-target-settings` after a report.
**How to apply:** every release build and every parallel-agent target dir. The release exe is then `C:\Users\hibat\code\cal-target-<name>\release\brief-ui.exe`.
