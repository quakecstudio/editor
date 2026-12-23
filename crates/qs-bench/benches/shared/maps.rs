// SPDX-License-Identifier: GPL-3.0-or-later

//! LibreQuake's lq-e1m1, the id1-sized map the benchmarks compile.

use std::fs;

use qs_map_light::{Light, Sampling, Sidecars};

/// The variable naming LibreQuake's `lq-e1m1.map`, which `cargo xtask bench` fetches into the
/// asset cache and sets.
pub(crate) const MAP_FILE: &str = "QS_BENCH_MAP";

/// lq-e1m1's source, from the file [`MAP_FILE`] names.
pub(crate) fn e1m1_map() -> Vec<u8> {
    let path = std::env::var_os(MAP_FILE).unwrap_or_else(|| {
        panic!("{MAP_FILE} is not set: run the benchmarks through cargo xtask bench")
    });
    fs::read(path).expect("lq-e1m1.map reads")
}

/// The variable naming a WAD with a texture of each name lq-e1m1 has, which
/// `cargo xtask bench` writes and sets: the map is compiled with it as the workbench compiles
/// a map with its WADs, since a BSP with no textures has no sky and no surface lights to light.
pub(crate) const WAD_FILE: &str = "QS_BENCH_WAD";

/// lq-e1m1's textures, from the file [`WAD_FILE`] names.
pub(crate) fn e1m1_wad() -> Vec<u8> {
    let path = std::env::var_os(WAD_FILE).unwrap_or_else(|| {
        panic!("{WAD_FILE} is not set: run the benchmarks through cargo xtask bench")
    });
    fs::read(path).expect("lq-e1m1's WAD reads")
}

/// A full compile of `map` with the textures of `wad` (MAP-18): the extended qbsp, then full vis
/// and full light, as the background full compile runs them; its lit BSP.
pub(crate) fn full_compile(map: &[u8], wad: &[u8]) -> Vec<u8> {
    let compiled = qs_map_bsp::Compiler::default()
        .with_dialect(qs_map_bsp::Dialect::Extended)
        .compile(map, Some(wad))
        .expect("lq-e1m1 compiles");
    let portals = compiled.portal_file.expect("lq-e1m1 is sealed");
    let seen = qs_map_vis::Vis::new(qs_map_vis::Mode::default())
        .flowing_as(qs_map_vis::Tool::EricwTools)
        .run(&compiled.bsp, &String::from_utf8_lossy(&portals))
        .expect("lq-e1m1 vises");
    Light::new(Sampling::Extra)
        .run_with(
            &seen,
            Sidecars::new(compiled.surfaces, compiled.leaves).extras(),
        )
        .expect("lq-e1m1 lights")
        .bsp
}
