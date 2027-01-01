// SPDX-License-Identifier: GPL-3.0-or-later

//! Test folders of files.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use core::sync::atomic::{AtomicU32, Ordering};
use std::path::{Path, PathBuf};

/// A folder of files that is removed when the test ends.
pub(crate) struct Folder(PathBuf);

impl Folder {
    /// A folder with `files`, each a path in it and its text.
    pub(crate) fn new(name: &str, files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("qs-sim-{name}-{}-{n}", std::process::id()));
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Self(root)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _gone = std::fs::remove_dir_all(&self.0);
    }
}
