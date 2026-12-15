// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask agent-play <game root> <codebase> [<option>...]`: the play test's script
//! (`qs-play-test`, L-203) plays a level by discovery, as an agent does over MCP, to its exit
//! with the player alive. It builds `qs-play-test`'s `agent_play` example optimised, as the app
//! ships the game (the bots' routes of a real level take minutes to make unoptimised), and runs
//! it with the words given, playing from `target/agent-play`. The Test Assets job plays
//! LibreQuake's first level, `lq_e0m1`, on LibreQuake's QuakeC; a play test round plays others
//! with the same command (`--map`, `--game`, `--dialect`, `--src`; `--help` lists them).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The folder under the workspace the codebase is copied into and played from.
const RUN_DIR: &str = "target/agent-play";

/// `cargo xtask agent-play`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The example's words: `<game root> <codebase>` and its options.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
    words: Vec<OsString>,
}

/// Builds the example, runs it and reports whether the level was finished.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(&cargo)
        .args([
            "build",
            "--locked",
            "--release",
            "--package",
            "qs-play-test",
            "--example",
            "agent_play",
        ])
        .current_dir(root)
        .status()
        .map_err(|error| format!("cannot build the play test: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build of the play test failed: {status}"));
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| root.join("target"), |dir| root.join(PathBuf::from(dir)));
    let example = target
        .join("release")
        .join("examples")
        .join(format!("agent_play{}", std::env::consts::EXE_SUFFIX));
    let status = Command::new(&example)
        .args(&args.words)
        .arg("--project")
        .arg(root.join(RUN_DIR))
        .current_dir(root)
        .status()
        .map_err(|error| format!("{}: {error}", example.display()))?;
    Ok(status.success())
}
