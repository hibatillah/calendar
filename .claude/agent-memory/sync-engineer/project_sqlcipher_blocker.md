---
name: sqlcipher-blocker
description: SQLCipher cannot be built on the owner's Windows machine (no Windows Perl for vendored OpenSSL); the encrypted cache is feature-gated and unverified until Strawberry Perl is installed
metadata:
  type: project
---

`brief-sync` has a `sqlcipher` feature (`rusqlite/bundled-sqlcipher-vendored-openssl`), off by default. On this machine only Git's MSYS Perl exists and the build of `openssl-sys` fails in OpenSSL's `Configure` with `Can't locate Locale/Maketext/Simple.pm in @INC` ... `'perl' reported failure with exit code: 2` (checked 2026-11-29). No OpenSSL install, no NASM (not needed: `no-asm`). GitHub's `windows-latest` has Strawberry Perl.

**Why:** the lead asked for encryption but a default-on feature would break `bash scripts/cargo.sh test` for everyone on this host.

**How to apply:** the encrypted code path (`store/cipher.rs`, tests under `cfg(feature = "sqlcipher")`) is only compile-checked here. Once Strawberry Perl is installed, run `bash scripts/cargo.sh test -p brief-sync --features sqlcipher` first; those tests have never run. Then make it a default feature or add `--features brief-sync/sqlcipher` to CI and the release build. See [[tooling-gotchas]].
