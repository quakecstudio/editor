// SPDX-License-Identifier: GPL-3.0-or-later

//! The IDE's client for the preview host, the only engine it runs (ADR-0005, P3-06): the run
//! roots ADR-0008 launches every engine in, finding and starting the host, and the bridge
//! protocol (`docs/spec/bridge-protocol.md`) spoken to it.

mod client;
mod launch;
mod run_root;

pub use client::{
    BridgeEvent, Client, ClientError, EntityTarget, InspectWhat, StepKind, WindowPlacement,
};
pub use launch::{EmbeddedHost, LaunchError, LaunchSpec, Running, locate_host};
pub use qs_bridge::{
    Applied, BreakpointId, ErrorCode, FieldValue, Foes, InventoryKey, Look, MOST_ADVANCE_FRAMES,
    MOST_CONDITIONS, Place, PlayerButton, PlayerInput, Until, ViewTurn, Wading, base64_decode,
};
pub use run_root::{
    Buildable, BuiltOn, Flavour, MISSION_PACK_OPTION, RunRoot, RunRootError, prepare_run_root,
};

#[cfg(test)]
mod tests;
