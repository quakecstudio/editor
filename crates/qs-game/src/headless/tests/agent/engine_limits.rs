// SPDX-License-Identifier: GPL-3.0-or-later

//! The same program played by the host as two engines, whose limits differ.

use qc_progs::Engine;

use super::{Host, HostSpec, Install};
use crate::load::Startup;

/// The player set up by a loop of more statements than id's engine runs, and fewer than vkQuake.
const SETUP: &str = "\
.float turns;
void() setup = {
    local float i;
    i = 0;
    while (i < 60000)
        i = i + 1;
    self.turns = i;
};
";

fn spec(engine: Engine) -> HostSpec {
    HostSpec {
        setup: SETUP,
        engine: Some(engine),
        ..HostSpec::QUAKE
    }
}

// spec LIMIT-4.3: the host plays a long loop to its end as vkQuake, whose runaway count is higher
#[test]
fn a_long_loop_ends_as_vkquake() {
    let host = Host::of(spec(Engine::VkQuake));
    assert_eq!(host.float("turns"), 60_000.0);
}

// spec LIMIT-4.3: the host stops the same loop as id's engine
#[test]
fn a_long_loop_is_a_runaway_as_ids_engine() {
    let spec = spec(Engine::Vanilla);
    let install = Install::new(spec);
    let refused = install.args(spec).first_map(Startup::Bare).map(drop);
    let error = refused.unwrap_err().to_string();
    assert!(error.contains("runaway loop error"), "{error}");
}
