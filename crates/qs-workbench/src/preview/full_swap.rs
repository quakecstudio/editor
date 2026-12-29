// SPDX-License-Identifier: GPL-3.0-or-later

//! The full compile after Play from here: started, waited for, and swapped into the game.

use std::path::PathBuf;

use qs_engine::{ClientError, ErrorCode};
use qs_map_light::Sidecars;

use super::Preview;
use crate::map::full_build::{FullBuild, Start};

/// What a full compile's swap refused while the game is stopped at a statement says, so it is
/// tried again (BRIDGE-4.14).
const RETRY: &str = "stopped in a frame";

impl Preview {
    /// Starts the full compile of the map `map` the game plays from `target`, `bsp` the fast
    /// compile's BSP before its light, `portals` its portal file, `sidecars` what the compile
    /// tells light and `palette` the game's, to be swapped in when it is
    /// done (P7-02); one asked for while another runs waits for it, the other's result dropped.
    pub(crate) fn start_full_build(
        &mut self,
        map: String,
        target: PathBuf,
        (bsp, portals, sidecars, palette, maps): (
            Vec<u8>,
            Vec<u8>,
            Sidecars,
            Option<Vec<u8>>,
            qs_bsp::BspFormat,
        ),
    ) {
        let edits = self.live.as_ref().map_or(0, |live| live.edits);
        let start = Start {
            map,
            target,
            bsp,
            portals,
            sidecars,
            palette,
            maps,
            edits,
        };
        if self.full_build.is_some() {
            self.queued = Some(start);
        } else {
            self.full_build = Some(FullBuild::start(start));
        }
    }

    /// The full compile, once it is done: a queued one started in its place, or this one swapped
    /// in ([`Preview::swap_full_build`]).
    pub(super) fn finish_full_build(&mut self) {
        let Some(build) = self.full_build.as_mut() else {
            return;
        };
        if build.ready.is_none() {
            let Some(built) = build.take() else {
                return;
            };
            if let Some(next) = self.queued.take() {
                if let Ok(ready) = &built {
                    drop(std::fs::remove_file(&ready.bsp));
                }
                self.full_build = Some(FullBuild::start(next));
                return;
            }
            match built {
                Ok(ready) => build.ready = Some(ready),
                Err(error) => {
                    self.full_build = None;
                    self.note(&format!("The full compile was not swapped in: {error}"));
                    return;
                }
            }
        }
        self.swap_full_build();
    }

    /// The full compile that is ready swapped into the game in place of the fast one
    /// (BRIDGE-4.14), the player where they stand, then put where the played BSP is; said in the
    /// console. It is dropped when the game has left its map, when the map's entities were edited
    /// in the game since it started, which moves their places, or when another compile was
    /// written over the played BSP. While the game is stopped at a statement, which the host
    /// refuses a swap in (BRIDGE-4.14), it waits, and is tried once the game goes on.
    fn swap_full_build(&mut self) {
        let Some(build) = self.full_build.as_ref() else {
            return;
        };
        if self.debugger.stopped().is_some() {
            return;
        }
        let live = self.live.as_ref();
        let on_map = live
            .and_then(|live| live.map.as_deref())
            .is_some_and(|map| map.eq_ignore_ascii_case(&build.map));
        let edited = live.is_some_and(|live| live.edits != build.edits);
        let stale = !build.current();
        let Some(ready) = build.ready.as_ref() else {
            return;
        };
        if !on_map || edited || stale {
            drop(std::fs::remove_file(&ready.bsp));
            self.full_build = None;
            if edited {
                self.note("The full compile was not swapped in: the map's entities changed in the game while it ran; it comes with the next Play from here");
            }
            return;
        }
        // The `.lit` beside the played BSP is the one the host draws the swapped one with; the
        // fast one's is put back if the swap is refused.
        let colour = build.target.with_extension("lit");
        let before = std::fs::read(&colour).ok();
        let put = |bytes: Option<&Vec<u8>>| match bytes {
            Some(bytes) => std::fs::write(&colour, bytes),
            None if colour.exists() => std::fs::remove_file(&colour),
            None => Ok(()),
        };
        let (side, models, target) = (
            ready.bsp.clone(),
            ready.models.clone(),
            build.target.clone(),
        );
        let swapped = put(ready.lit.as_ref())
            .map_err(|error| format!("{}: {error}", colour.display()))
            .and_then(|()| {
                let client = self.client().ok_or("the game stopped")?;
                client
                    .swap_map(&side.to_string_lossy(), &models)
                    .map_err(|error| match error {
                        ClientError::Rpc {
                            code: ErrorCode::StoppedInFrame,
                            ..
                        } => RETRY.to_owned(),
                        other => other.to_string(),
                    })
            });
        match swapped {
            Ok(_) => {
                self.full_build = None;
                match std::fs::rename(&side, &target) {
                    Ok(()) => self.push_line("The full compile is in: full vis and light", "print"),
                    Err(error) => self.note(&format!(
                        "The full compile is in, but {} was not written: {error}",
                        target.display()
                    )),
                }
            }
            Err(why) => {
                if let Err(error) = put(before.as_ref()) {
                    tracing::warn!(%error, "the fast compile's .lit was not put back");
                }
                if why != RETRY {
                    drop(std::fs::remove_file(&side));
                    self.full_build = None;
                    self.note(&format!("The full compile was not swapped in: {why}"));
                }
            }
        }
    }

    /// Waits for the full compile and swaps it in. For tests.
    #[cfg(test)]
    pub(crate) fn wait_for_full_build(&mut self) {
        // As the poll does: one queued behind it starts in its place, its result dropped.
        while let Some(next) = self.queued.take() {
            if let Some(Ok(ready)) = self.full_build.as_ref().map(FullBuild::wait) {
                drop(std::fs::remove_file(&ready.bsp));
            }
            self.full_build = Some(FullBuild::start(next));
        }
        let built = self.full_build.as_ref().map(FullBuild::wait);
        match built {
            Some(Ok(ready)) => {
                if let Some(build) = self.full_build.as_mut() {
                    build.ready = Some(ready);
                }
                self.swap_full_build();
            }
            Some(Err(error)) => {
                self.full_build = None;
                self.note(&format!("The full compile was not swapped in: {error}"));
            }
            None => {}
        }
    }
}
