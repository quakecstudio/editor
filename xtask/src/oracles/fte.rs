// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask oracles fte`: FTE's opcodes in our VM against FTEQW's own virtual machine (FTEVM).
//!
//! The comparison is the `fte-differential` binary of `qs-differential`, which nothing may depend
//! on (`layers.toml`), so this runs it with `cargo run`. It runs every vector of
//! `docs/spec/vectors/fte-vm/` and random programs in both virtual machines.

use std::path::Path;
use std::process::Command;

use super::Oracles;

/// The random programs of each style a run makes, when it is not told.
const PROGRAMS: u32 = 500;

/// `cargo xtask oracles fte [--record] [--programs <n>] [--seed <n>]`.
#[derive(clap::Args, Debug)]
pub(crate) struct Args {
    /// Write what FTE's virtual machine did into the vectors.
    #[arg(long)]
    record: bool,
    /// How many random programs of each style to run.
    #[arg(long, default_value_t = PROGRAMS)]
    programs: u32,
    /// The seed of the first random program.
    #[arg(long, default_value_t = 0)]
    seed: u64,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            record: false,
            programs: PROGRAMS,
            seed: 0,
        }
    }
}

/// Runs the differential.
pub(crate) fn check(root: &Path, oracles: &Oracles<'_>, args: &Args) -> Result<bool, String> {
    if cfg!(windows) {
        println!("oracles: the FTE oracle is not built on Windows");
        return Ok(true);
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        .args(["run", "--release", "--locked", "-p", "qs-differential"])
        .args(["--bin", "fte-differential", "--", "--oracle"])
        .arg(&oracles.fte)
        .arg("--root")
        .arg(root)
        .arg("--work")
        .arg(oracles.work.join("fte"))
        .args(["--programs", &args.programs.to_string()])
        .args(["--seed", &args.seed.to_string()]);
    if args.record {
        command.arg("--record");
    }
    let output = oracles
        .exec
        .output(&mut command)
        .map_err(|e| format!("cannot run the FTE differential: {e}"))?;
    print!("{}", String::from_utf8_lossy(&output.stdout));
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    Ok(output.status.success())
}
