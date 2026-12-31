// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask oracles fte-server`: our server against FTEQW's own dedicated server.
//!
//! [`compile`] builds FTE's server, unchanged, from the files that `sv-rel` of its Makefile names.
//! The comparison is the `fte-server-differential` binary of `qs-differential`, which nothing may
//! depend on (`layers.toml`), so [`check`] runs it with `cargo run`.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::compile::{Code, Compiler, Unit};
use super::{FTE_UPSTREAM, Oracles};

/// The files of FTE's server: `COMMON_OBJS`, `SERVER_OBJS`, `PROGS_OBJS` and `SERVERONLY_OBJS` of
/// its Makefile.
pub(super) const FILES: [&str; 87] = [
    "engine/client/m_download.c",
    "engine/client/net_master.c",
    "engine/client/pr_skelobj.c",
    "engine/client/r_d3.c",
    "engine/common/cmd.c",
    "engine/common/com_bih.c",
    "engine/common/com_mesh.c",
    "engine/common/common.c",
    "engine/common/crc.c",
    "engine/common/cvar.c",
    "engine/common/fs_dzip.c",
    "engine/common/fs_pak.c",
    "engine/common/fs_stdio.c",
    "engine/common/fs_xz.c",
    "engine/common/fs_zip.c",
    "engine/common/fs.c",
    "engine/common/gl_q2bsp.c",
    "engine/common/huff.c",
    "engine/common/json.c",
    "engine/common/log.c",
    "engine/common/mathlib.c",
    "engine/common/md4.c",
    "engine/common/md5.c",
    "engine/common/net_chan.c",
    "engine/common/net_ice.c",
    "engine/common/net_ssl_gnutls.c",
    "engine/common/net_wins.c",
    "engine/common/plugin.c",
    "engine/common/pmove.c",
    "engine/common/pmovetst.c",
    "engine/common/pr_bgcmd.c",
    "engine/common/q1bsp.c",
    "engine/common/q2pmove.c",
    "engine/common/qvm.c",
    "engine/common/sha1.c",
    "engine/common/sha2.c",
    "engine/common/sys_linux_threads.c",
    "engine/common/translate.c",
    "engine/common/zone.c",
    "engine/gl/gl_alias.c",
    "engine/gl/gl_heightmap.c",
    "engine/gl/gl_hlmdl.c",
    "engine/gl/gl_model.c",
    "engine/gl/glmod_doom.c",
    "engine/http/ftpserver.c",
    "engine/http/httpclient.c",
    "engine/http/httpserver.c",
    "engine/http/iwebiface.c",
    "engine/http/webgen.c",
    "engine/qclib/comprout.c",
    "engine/qclib/hash.c",
    "engine/qclib/initlib.c",
    "engine/qclib/pr_edict.c",
    "engine/qclib/pr_exec.c",
    "engine/qclib/pr_multi.c",
    "engine/qclib/pr_x86.c",
    "engine/qclib/qcc_cmdlib.c",
    "engine/qclib/qcc_pr_comp.c",
    "engine/qclib/qcc_pr_lex.c",
    "engine/qclib/qccmain.c",
    "engine/qclib/qcd_main.c",
    "engine/qclib/qcdecomp.c",
    "engine/server/net_preparse.c",
    "engine/server/pr_cmds.c",
    "engine/server/pr_lua.c",
    "engine/server/pr_q1qvm.c",
    "engine/server/savegame.c",
    "engine/server/sv_ccmds.c",
    "engine/server/sv_chat.c",
    "engine/server/sv_cluster.c",
    "engine/server/sv_demo.c",
    "engine/server/sv_ents.c",
    "engine/server/sv_init.c",
    "engine/server/sv_main.c",
    "engine/server/sv_master.c",
    "engine/server/sv_move.c",
    "engine/server/sv_mvd.c",
    "engine/server/sv_nchan.c",
    "engine/server/sv_phys.c",
    "engine/server/sv_rankin.c",
    "engine/server/sv_send.c",
    "engine/server/sv_sql.c",
    "engine/server/sv_sys_unix.c",
    "engine/server/sv_user.c",
    "engine/server/svq2_ents.c",
    "engine/server/svq2_game.c",
    "engine/server/world.c",
];

/// The folders that its Makefile looks for headers in. `plugin.c` names a file from `engine`.
const INCLUDES: [&str; 7] = [
    "engine/common",
    "engine/server",
    "engine/qclib",
    "engine/gl",
    "engine/client",
    "engine/http",
    "engine",
];

/// `SERVERONLY` is the Makefile's for the dedicated server. The others leave out what needs a
/// library: compressed files and encrypted connections.
const DEFINES: [&str; 3] = ["SERVERONLY", "NO_ZLIB", "NO_GNUTLS"];

/// `cargo xtask oracles fte-server [--record] [--only <name>]`.
#[derive(clap::Args, Debug, Default)]
pub(crate) struct Args {
    /// Write what FTE's server printed beside the programs.
    #[arg(long)]
    record: bool,
    /// Only the programs whose names start with this.
    #[arg(long, value_name = "name")]
    only: Option<String>,
}

/// The objects of FTE's server, from the fetched files in `cache`.
pub(super) fn compile(
    cache: &Path,
    objects: &Path,
    compiler: &Compiler<'_>,
) -> Result<Vec<PathBuf>, String> {
    let fteqw = cache.join(FTE_UPSTREAM);
    let includes = INCLUDES.map(|dir| fteqw.join(dir));
    let objects = FILES.iter().map(|file| {
        let object = objects.join(format!("fte_server_{}.o", super::stem(Path::new(file))));
        compiler.object(
            &Unit {
                source: &fteqw.join(file),
                code: Code::Upstream,
                includes: &includes,
                defines: &DEFINES,
                forced_include: None,
            },
            &object,
        )?;
        Ok(object)
    });
    objects.collect()
}

/// Runs the differential.
pub(crate) fn check(root: &Path, oracles: &Oracles<'_>, args: &Args) -> Result<bool, String> {
    if cfg!(windows) {
        println!("oracles: FTE's server is not built on Windows");
        return Ok(true);
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        .args(["run", "--release", "--locked", "-p", "qs-differential"])
        .args(["--bin", "fte-server-differential", "--", "--server"])
        .arg(&oracles.fte_server)
        .arg("--root")
        .arg(root)
        .arg("--work")
        .arg(oracles.work.join("fte-server"));
    if args.record {
        command.arg("--record");
    }
    if let Some(only) = &args.only {
        command.args(["--only", only]);
    }
    let output = oracles
        .exec
        .output(&mut command)
        .map_err(|e| format!("cannot run the FTE server differential: {e}"))?;
    print!("{}", String::from_utf8_lossy(&output.stdout));
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
    Ok(output.status.success())
}
