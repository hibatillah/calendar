//! Where Brief keeps its files. Never relative to the working directory.

use std::path::PathBuf;

/// `BRIEF_DATA_DIR` for tests and portable use, otherwise `%LOCALAPPDATA%\Brief`.
pub fn data_directory() -> Option<PathBuf> {
    if let Some(directory) = std::env::var_os("BRIEF_DATA_DIR") {
        return Some(PathBuf::from(directory));
    }

    std::env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join("Brief"))
}

/// `BRIEF_LOG_DIR`, otherwise `logs` inside the data directory.
pub fn log_directory() -> Option<PathBuf> {
    if let Some(directory) = std::env::var_os("BRIEF_LOG_DIR") {
        return Some(PathBuf::from(directory));
    }

    data_directory().map(|directory| directory.join("logs"))
}
