// SPDX-License-Identifier: GPL-3.0-or-later

//! The IDE bridge protocol (`docs/spec/bridge-protocol.md`): messages framed as LSP frames
//! them (BRIDGE-1), JSON-RPC 2.0 requests, notifications and responses, the session's
//! `initialize` and capabilities (BRIDGE-2), the commands and events (BRIDGE-3, BRIDGE-4),
//! and the errors (BRIDGE-7), each checked against the schemas of `docs/spec/bridge-schema/`.
//! The preview host serves it; the IDE's client (`qs-engine`) speaks it.

mod base64;
mod framing;
mod input;
mod message;
mod number;
mod schemas;
mod session;

pub use base64::{base64, base64_decode};
pub use framing::{FrameError, read_frame, write_frame};
pub use input::{
    FieldValue, Foes, InventoryKey, Look, MOST_ADVANCE_FRAMES, MOST_CONDITIONS, Place,
    PlayerButton, PlayerInput, Until, UntilError, ViewTurn,
};
pub use message::{Applied, BreakpointId, ErrorCode, Id, Message, RpcError};
pub use number::{number_from_json, number_to_json};
pub use session::{
    Answer, BRIDGE_PROTOCOL_VERSION, Capabilities, Host, HostInfo, Reply, Session, check_schema,
    event, is_flagged,
};
