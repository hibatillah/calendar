---
name: tooling-gotchas
description: Shell and cargo gotchas on this Windows repo that cost time (cargo.sh cwd, rm prompts, RTK-filtered output, CRLF edits, disk space, heredocs)
metadata:
  type: feedback
---

`scripts/cargo.sh` does `cd` to the repo root, so a scratch crate must be built with `--manifest-path`; otherwise it builds the whole repo (a release desktop build took 6+ minutes).

**Why:** a probe build run from the scratchpad silently compiled the GPUI app instead.

**How to apply:** use your own `CARGO_TARGET_DIR` and `--manifest-path <scratch>/Cargo.toml` for size or memory probes. Use `rm -f` (plain `rm` prompts and hangs). Shell output from `grep`/`cat` may be filtered by RTK and truncated; use the Read tool for exact file content.

Also: a Python `subprocess.run(["bash", ...])` resolves to WSL bash and fails; use `C:/Program Files/Git/bin/bash.exe`. `-D warnings` rejects unused `pub` items in the binary crate `calendar-desktop`/`brief-ui`; use `#[allow(dead_code, reason = ...)]` (or `expect` with `cfg_attr(not(test), ...)` when the lint certainly fires) for API that a later UI step will call. A `Fake::count("POST")` must skip the `/token` POSTs.

Editing and tools (learned 2026-11-29):
- Bash heredocs that contain triple quotes (Python scripts) fail to parse in the tool: write the script with the Write tool, run it with `uv run python <path>`.
- Python text-mode `open(p, "w")` on Windows rewrites every line ending as CRLF and can split `"\r\n"` string literals across lines; read and write files in binary (`"rb"`/`"wb"`, decode utf-8, replace `\r\n` with `\n`) and run `bash scripts/cargo.sh fmt` after.
- rustfmt reformats files between edits, so an exact-match replace written from memory can miss; assert `count == 1` in the edit helper and re-read the region first.
- The C: drive was at 100% (about 2 GB free) during the Gmail work. A full GPUI debug target is about 5.4 GB; `C:/Users/hibat/cal-target-settings` already held one, so reuse it (only one builder at a time) instead of creating a new target dir. `du` on a target dir takes minutes.
- The permission classifier refused extracting and running a downloaded Strawberry Perl; do not try to install build tools on the host, report the blocker.
- Compile-check a feature that cannot be built here (`brief-sync/sqlcipher`): `cargo rustc -p brief-sync --lib --profile test -- --cfg 'feature="sqlcipher"'` (the flag reaches only that crate; it type-checks the cfg code, it does not run it).
- The google/sync fake servers do not percent-decode paths: use alphanumeric ids in fakes (`-` becomes `%2D` through `segment`).
- `brief-platform` `vault::tests::round_trips_per_account_and_deletes_under_a_test_owned_service` failed once in a workspace run (Credential Manager timing, as the service tests' `VAULT_TESTS` lock notes) and passed on every rerun; rerun it alone before blaming a change (2026-12-07).
- Opening a rollback-journal SQLite file from several threads at once can return `database is locked` at the `journal_mode=WAL` switch (not covered by busy_timeout); tests that race `Store::configure` must create the file in WAL mode first.
- A `pub(super)` fn in a test module (`service/tests/reminders_and_offline.rs`) is shared with sibling test modules; the new `cache_and_accounts.rs` uses it.
