// SPDX-License-Identifier: GPL-3.0-or-later

//! The smoke test's journeys, each a thing a person or an agent does end to end.

use std::path::Path;
use std::process::Command;

pub(crate) mod agent;
pub(crate) mod command_line;
pub(crate) mod generated;
pub(crate) mod id_levels;
pub(crate) mod map_edit;
pub(crate) mod modding;
pub(crate) mod real;
pub(crate) mod sweep;

/// Makes the project a git repository of its own, so the git commands never reach the one around
/// it. It has its own author and signs nothing, so a commit needs nothing of the machine's git
/// settings.
fn git_init(project: &Path) -> Result<(), String> {
    for args in [
        ["init", "--quiet"].as_slice(),
        &["config", "user.name", "Smoke test"],
        &["config", "user.email", "smoke@example.invalid"],
        &["config", "commit.gpgsign", "false"],
    ] {
        let made = Command::new("git").args(args).current_dir(project).status();
        if !made.is_ok_and(|status| status.success()) {
            return Err(format!(
                "git {} in {} failed",
                args.join(" "),
                project.display()
            ));
        }
    }
    Ok(())
}
