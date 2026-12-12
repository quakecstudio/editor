// SPDX-License-Identifier: GPL-3.0-or-later

//! The running map's BSP file, owned with the BSP read from it, so a new level or a swap frees
//! the last one instead of leaking it (BRIDGE-4.17).

#![expect(
    clippy::mem_forget,
    reason = "self_cell's macro forgets the owner it moved into the cell; the cell drops it"
)]

use qs_bsp::{Bsp, BspError, BspFormat, BspLoader, VisFile};
use qs_client::GameState;
use qs_client::{Client, Scene};
use qs_render::{LightStyles, StyleLerp};

/// A map's BSP file and the external `.vis` file read with it (BSP-26.5).
pub(crate) struct MapFiles {
    /// The BSP file.
    bsp: Vec<u8>,
    /// The `.vis` file whose entry gives the map's visibility and leaves.
    vis: Option<VisFile>,
}

self_cell::self_cell!(
    /// A map's BSP file and the [`Bsp`] read from it, which borrows the file's bytes.
    pub(crate) struct MapBsp {
        owner: MapFiles,
        #[covariant]
        dependent: Bsp,
    }
);

impl MapBsp {
    /// The BSP of `bytes`, read as the engine loads a map of `format` (H2-10.1), with the
    /// visibility and leaves of `vis`'s entry when it is given (BSP-26.5).
    ///
    /// # Errors
    ///
    /// The [`BspError`] the file does not read with.
    pub(crate) fn read(
        bytes: Vec<u8>,
        vis: Option<VisFile>,
        format: BspFormat,
    ) -> Result<Self, BspError> {
        Self::try_new(MapFiles { bsp: bytes, vis }, |files| {
            let bsp = Bsp::read_format(&files.bsp, BspLoader::default(), format, &[])?;
            match files.vis.as_ref().and_then(|vis| vis.read().vis) {
                Some(vis) => bsp.with_external_vis(vis, BspLoader::default()),
                None => Ok(bsp),
            }
        })
    }

    /// The file's bytes.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.borrow_owner().bsp
    }

    /// The BSP.
    pub(crate) fn bsp(&self) -> &Bsp<'_> {
        self.borrow_dependent()
    }

    /// Hexen II's `cl.light_level` for `client`'s next move, measured in this map at the view
    /// model `scene` placed (H2-17.8), under the light styles as uHexen2's `R_AnimateLight`
    /// sets them at the scene's time (H2-4.18); nothing for another game's client.
    pub(crate) fn measure_light_level(&self, client: &mut Client, scene: &Scene) {
        if match client.game_state() {
            GameState::Hexen2(_) => false,
            GameState::Quake | GameState::QuakeWorld(_) => true,
        } {
            return;
        }
        let styles = LightStyles::of_scene(scene, StyleLerp::Off);
        client.measure_light_level(self.bsp(), &|style| styles.value(style).cast_unsigned());
    }
}
