# Project workflow

- Follow the explicit identifier and module ownership conventions in `CONTRIBUTING.md`; use names such as `calendar_id` and `operation_id`, never cryptic abbreviations.
- Keep work local. Commit, push, publish or deploy only when the user explicitly requests it. Continue authorized implementation without repeated permission questions.
- Work on a feature branch. The owner merges to `main` directly, without a PR; merge or push to `main` only when asked. CI runs on every push to `main`; check its result after a merge. Releases come only from a `v*` tag the owner asks for (see `CONTRIBUTING.md`).
- On Windows, use `bash scripts/cargo.sh` so the MSVC linker and Windows SDK are selected correctly. Run Python through `uv run`, including one-liners.
- Use `bash scripts/start.sh` when a rebuild/relaunch is part of the task; it stops this repo's running app. Review-only and documentation-only work should leave it running.
- Keep calendar domain and layout crates independent of GPUI, HTTP and storage. Keep native OS code behind target gates; use the background service for network/database work.
- When `.codegraph/` exists, use CodeGraph before text searches to locate or understand code. Without an index, use targeted searches; creating an index is the user's decision.
- For GitHub work, prefer available GitHub MCP tools; use `gh` for capabilities they lack. Honor the user's requested scope.
