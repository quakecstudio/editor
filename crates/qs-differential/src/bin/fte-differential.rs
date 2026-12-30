// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! `fte-differential`: FTE's opcodes in `qc-vm` against FTEQW's own virtual machine (FTEVM).
//!
//! It needs the FTE oracle, which `cargo xtask oracles` builds before it runs this:
//!
//! ```text
//! fte-differential --oracle <fte-oracle> --root <repository> --work <folder>
//! ```
//!
//! It runs every vector of `docs/spec/vectors/fte-vm/` and then random programs in both, and
//! compares what each statement changed. `--record` writes what FTE did into the vectors instead of
//! comparing them. It exits 0 when they agree, 1 when they do not and 2 when it cannot tell.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "fte-differential is a command-line tool; this is its binary"
)]

use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use qc_progs::Op;
use qc_trace::Record;
use qs_differential::fte::generate::{Style, generate};
use qs_differential::fte::oracle::{Oracle, OracleError};
use qs_differential::fte::vectors::{self, VECTORS};
use qs_differential::fte::{Outcome, Program};

/// The lines shown before the first that differs.
const CONTEXT: usize = 4;

/// The command line.
#[derive(clap::Parser, Debug)]
struct Args {
    /// The FTE oracle, which `cargo xtask oracles` builds.
    #[arg(long, value_name = "fte-oracle")]
    oracle: PathBuf,
    /// The repository, for the vectors.
    #[arg(long, value_name = "folder")]
    root: PathBuf,
    /// Where the programs and traces go.
    #[arg(long, value_name = "folder")]
    work: PathBuf,
    /// Write what FTE did into the vectors.
    #[arg(long)]
    record: bool,
    /// How many random programs of each style to run.
    #[arg(long, default_value_t = 500)]
    programs: u64,
    /// The seed of the first.
    #[arg(long, default_value_t = 0)]
    seed: u64,
}

fn main() -> ExitCode {
    let args = <Args as clap::Parser>::parse();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("fte-differential: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &Args) -> Result<bool, Box<dyn Error>> {
    std::fs::create_dir_all(&args.work)?;
    let oracle = Oracle::new(&args.oracle, &args.work)?;
    let vectors = check_vectors(&oracle, &args.root.join(VECTORS), args.record)?;
    let programs = check_programs(&oracle, args)?;
    Ok(vectors && programs)
}

/// Whether both runs did the same; prints where they part.
fn same(name: &str, ours: &[String], theirs: &[String]) -> bool {
    let Some(at) = (0..ours.len().max(theirs.len())).find(|at| ours.get(*at) != theirs.get(*at))
    else {
        return true;
    };
    println!("FAIL  {name}: line {at} differs");
    for line in theirs.iter().take(at).skip(at.saturating_sub(CONTEXT)) {
        println!("        {line}");
    }
    for (who, lines) in [("FTE", theirs), ("ours", ours)] {
        println!(
            "  {who:>4}: {}",
            lines.get(at).map_or("(ended)", String::as_str)
        );
    }
    false
}

/// Runs the vectors in every format, against what the files say or, to `record`, into them.
fn check_vectors(oracle: &Oracle, dir: &Path, record: bool) -> Result<bool, Box<dyn Error>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "txt"))
        .collect();
    files.sort();
    let (mut count, mut agreed) = (0_u32, true);
    for path in &files {
        let text = std::fs::read_to_string(path)?;
        let mut recorded = Vec::new();
        for vector in
            vectors::parse(&text).map_err(|error| format!("{}: {error}", path.display()))?
        {
            let name = &vector.name;
            let mut expect = vector.expect;
            for (index, program) in vector.programs.iter().enumerate() {
                let theirs = oracle
                    .run("vector", program)
                    .map_err(|error| format!("{name}: {error}"))?
                    .lines();
                if record && index == 0 {
                    expect.clone_from(&theirs);
                }
                agreed &= same(&format!("{name} (the file)"), &expect, &theirs);
                agreed &= same(name, &program.run()?.lines(), &theirs);
            }
            recorded.push(expect);
            count = count.saturating_add(1);
        }
        if record {
            std::fs::write(path, vectors::record(&text, &recorded))?;
        }
    }
    println!("fte-differential: {count} vectors");
    Ok(agreed && count > 0)
}

/// The opcodes a run executed.
fn executed(outcome: &Outcome) -> impl Iterator<Item = Op> {
    outcome
        .trace
        .records
        .iter()
        .filter_map(|record| match record {
            Record::Step(step) => Op::from_number(step.opcode.into()),
            Record::Run { .. }
            | Record::Exit { .. }
            | Record::Error { .. }
            | Record::String { .. }
            | Record::Frame { .. } => None,
        })
}

/// Runs the random programs. A wild one may crash FTE, which reads through pointers it does not
/// check (FTEVM-18); there is then nothing to compare with.
fn check_programs(oracle: &Oracle, args: &Args) -> Result<bool, Box<dyn Error>> {
    let (mut failed, mut crashed) = (0_u32, 0_u32);
    let mut seen = BTreeSet::new();
    for seed in args.seed..args.seed.saturating_add(args.programs) {
        for style in [Style::Sound, Style::Wild] {
            let program: Program = generate(seed, style);
            let name = format!("{style:?}-{seed}");
            let theirs = match (oracle.run(&name, &program), style) {
                (Ok(theirs), _) => theirs,
                (Err(OracleError::Failed(_)), Style::Wild) => {
                    crashed = crashed.saturating_add(1);
                    continue;
                }
                (Err(error), _) => return Err(format!("{name}: {error}").into()),
            };
            seen.extend(executed(&theirs));
            let ours = program.run()?;
            if let Some(difference) = ours.differs(&theirs) {
                println!("FAIL  {name}: {difference:?}");
                oracle.keep(&name, &ours, &theirs)?;
                failed = failed.saturating_add(1);
            } else {
                oracle.forget(&name)?;
            }
        }
    }
    println!(
        "fte-differential: {} random programs over {} opcodes, {failed} differ, FTE crashed on {crashed}",
        args.programs.saturating_mul(2),
        seen.len()
    );
    Ok(failed == 0)
}
