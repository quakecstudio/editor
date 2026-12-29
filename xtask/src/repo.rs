// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the repository: the files git tracks and small file helpers.

use std::fs;
use std::path::Path;
use std::process::Command;

/// The variables that tell git which repository to use, `git rev-parse --local-env-vars`.
const REPOSITORY_VARIABLES: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// Git, to run in `folder`, a repository of its own or a folder to make one in.
///
/// Git sets `GIT_DIR` for a hook, and it wins over the folder git is run in. So a command that a
/// hook runs would change the repository being pushed.
pub(crate) fn git_in(folder: &Path) -> Command {
    let mut command = outside_hook("git");
    command.arg("-C").arg(folder);
    command
}

/// `program`, with none of the variables by which a hook's git names its own repository.
pub(crate) fn outside_hook(program: &str) -> Command {
    let mut command = Command::new(program);
    for variable in REPOSITORY_VARIABLES {
        command.env_remove(variable);
    }
    command
}

/// Every file git tracks, plus untracked files that are not ignored, so a new
/// file is checked before it is committed. Paths use `/` and are relative to
/// `root`; files deleted from the working tree are left out.
pub(crate) fn files(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .map_err(|error| format!("cannot run git ls-files: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let listing = String::from_utf8(output.stdout)
        .map_err(|error| format!("git ls-files printed a non-UTF-8 path: {error}"))?;
    let mut files: Vec<String> = listing
        .split('\0')
        .filter(|path| !path.is_empty() && root.join(path).is_file())
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

pub(crate) fn read(root: &Path, path: &str) -> Result<String, String> {
    fs::read_to_string(root.join(path)).map_err(|error| format!("{path}: {error}"))
}
