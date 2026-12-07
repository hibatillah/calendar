//! Operating-system services shared by both processes: data paths, the one-time data migration,
//! the cache key (DPAPI), the diagnostics log, single-instance names and the secret vault.
//!
//! Windows is the only supported target. The non-Windows branches exist so the workspace compiles
//! and its tests run on a Linux development machine and in review sandboxes; they are in-process
//! stand-ins, not features. No GUI and no network code lives here.

pub mod calendar_preferences;
pub mod instance;
pub mod key;
pub mod logging;
pub mod migrate;
pub mod paths;
pub mod settings;
pub mod vault;
