//! Shared helpers for crate-level unit tests.

use std::fs;
use std::path::PathBuf;

pub(crate) fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "confidential-inference-settings-cache-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
