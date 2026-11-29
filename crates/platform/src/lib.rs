//! Operating-system services shared by both processes: data paths, the diagnostics log, single
//! instance names and the secret vault.
//!
//! Windows is the only supported target. The non-Windows branches exist so the workspace compiles
//! and its tests run on a Linux development machine and in review sandboxes; they are in-process
//! stand-ins, not features. No GUI and no network code lives here.

pub mod instance;
pub mod logging;
pub mod paths;
pub mod settings;
pub mod vault;
