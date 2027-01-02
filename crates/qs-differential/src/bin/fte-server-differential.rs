// SPDX-License-Identifier: GPL-3.0-or-later

//! `fte-server-differential`: small programs in our server against FTEQW's own.
//!
//! ```text
//! fte-server-differential --server <fteqw-sv> --root <repository> --work <folder> [--record]
//! ```
//!
//! It runs every vector of `docs/spec/vectors/fte-server/` in FTE's dedicated server and compares
//! what it printed with the recording beside the vector, or writes it there with `--record`. Then
//! it compares our server with the recording. It exits 0 when they agree, 1 when they do not and
//! 2 when it cannot tell.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "fte-server-differential is a command-line tool; this is its binary"
)]

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use qs_diff::Op;
use qs_differential::fte_server::{Oracle, Room, Vector, ours};

/// The command line.
#[derive(clap::Parser, Debug)]
struct Args {
    /// FTE's dedicated server.
    #[arg(long, value_name = "fteqw-sv")]
    server: PathBuf,
    /// The repository, for the vectors.
    #[arg(long, value_name = "folder")]
    root: PathBuf,
    /// The folder for the games that the two servers run.
    #[arg(long, value_name = "folder")]
    work: PathBuf,
    /// Write what FTE printed beside the vectors.
    #[arg(long)]
    record: bool,
    /// Only the vectors whose names start with this.
    #[arg(long, value_name = "name", default_value = "")]
    only: String,
}

fn main() -> ExitCode {
    let args = <Args as clap::Parser>::parse();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("fte-server-differential: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &Args) -> Result<bool, Box<dyn Error>> {
    let room = Room::new(&args.root)?;
    let oracle = Oracle::new(&args.server, &args.work.join("ftes"), &room)?;
    let work = args.work.join("ours");
    let vectors = Vector::all(&args.root)?;
    let (mut lines, mut agreed) = (0_usize, true);
    let chosen = vectors.iter().filter(|v| v.name.starts_with(&args.only));
    for vector in chosen {
        let theirs = oracle.run(vector)?;
        let path = vector.recording(&args.root);
        if args.record {
            std::fs::write(&path, format!("{}\n", theirs.join("\n")))?;
        } else {
            let recorded: Vec<String> = std::fs::read_to_string(&path)?
                .lines()
                .map(str::to_owned)
                .collect();
            agreed &= same(&vector.name, ("recorded", &recorded), &theirs);
        }
        agreed &= same(
            &vector.name,
            ("ours", &ours(vector, &room, &work)?),
            &theirs,
        );
        lines = lines.saturating_add(theirs.len());
    }
    if lines == 0 {
        return Err(format!("no program's name starts with `{}`", args.only).into());
    }
    println!("{lines} lines of FTE's server compared");
    Ok(agreed)
}

/// Whether `lines` are what FTE printed; prints each that is not, and each of FTE's that is missing.
fn same(name: &str, (who, lines): (&str, &[String]), theirs: &[String]) -> bool {
    let mut agreed = true;
    let (mut left, mut right) = (theirs.iter(), lines.iter());
    for op in qs_diff::script(theirs, lines) {
        let (whose, line) = match op {
            Op::Equal => {
                left.next();
                right.next();
                continue;
            }
            Op::Delete => ("FTE", left.next()),
            Op::Insert => (who, right.next()),
        };
        agreed = false;
        println!("FAIL  {name}, {whose}: {}", line.map_or("", String::as_str));
    }
    agreed
}
