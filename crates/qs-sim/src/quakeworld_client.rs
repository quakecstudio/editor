// SPDX-License-Identifier: GPL-3.0-or-later

//! What QuakeWorld's client shares with its server (`docs/spec/quakeworld.md`, QW-10, QW-11,
//! QW-12): the client's end of the connection, the command it sends with `CL_FinishMove` and
//! `CL_SendCmd`, and the player move it predicts its own and the other players' with, as id's
//! client links the same `pmove.c` and `net_chan.c` the server does.

pub use crate::clients::Role;
pub use crate::clients::connection::{NetAdr, Netchan, Show, Shown, Side};
pub use crate::collision::{BrushModel, Collision, CollisionError, Trace};
pub use crate::pmove::{
    Kind, MoveCmd, MoveRules, MoveSettings, MoveVars, PLAYER_MAXS, PLAYER_MINS, PhysEnt, PhysEnts,
    PlayerMove, PmoveGlobals, Shape,
};
pub use crate::world::quakeworld::move_message::MoveMessage;
