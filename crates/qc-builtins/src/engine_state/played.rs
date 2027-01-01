// SPDX-License-Identifier: GPL-3.0-or-later

//! What a played server gives vkQuake's builtins in place of the test engine's fixed answers.

use super::EngineState;

/// The server a program is played on (BUILTIN-18.47). [`EngineState::played`] has none for a
/// program run on its own, whose builtins answer as BUILTIN-18's other statements say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayedServer {
    /// The bytes that the unreliable and the reliable datagram each hold.
    pub datagram: usize,
    /// The bytes that the server's one signon buffer holds.
    pub signon: usize,
    /// The protocol it speaks.
    pub protocol: PlayedProtocol,
    /// The game folders added after `id1`, in the order added: vkQuake's `com_gamenames`.
    pub game_names: Vec<String>,
}

/// The protocol a played server speaks, vkQuake's `sv.protocol`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayedProtocol {
    /// `PROTOCOL_NETQUAKE`, 15.
    NetQuake,
    /// `PROTOCOL_FITZQUAKE`, 666.
    FitzQuake,
    /// `PROTOCOL_RMQ`, 999.
    Rmq,
}

impl PlayedProtocol {
    /// `infokey`'s `protocol` for a client of it (BUILTIN-18.50).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NetQuake => "quake",
            Self::FitzQuake => "fitz666",
            Self::Rmq => "rmq999",
        }
    }
}

/// vkQuake's extensions that a played server does everything of, whatever protocol it speaks
/// (BUILTIN-18.55).
const PLAYED_EXTENSIONS: [&str; 16] = [
    "DP_QC_CVAR_STRING",
    "DP_QC_MINMAXBOUND",
    "DP_QC_MULTIPLETEMPSTRINGS",
    "DP_QC_SPRINTF",
    "DP_QC_STRING_CASE_FUNCTIONS",
    "DP_QC_TOKENIZEBYSEPARATOR",
    "DP_QC_TRACEBOX",
    "DP_QC_URI_ESCAPE",
    "DP_QC_WHICHPACK",
    "DP_REGISTERCVAR",
    "DP_SV_BOTCLIENT",
    "DP_SV_DROPCLIENT",
    "FTE_FORCEINFOKEY",
    "FTE_QC_INFOKEY",
    "FTE_QC_MULTICAST",
    "FRIK_FILE",
];

impl PlayedServer {
    /// `COM_GetGameNames (true)`: `id1`, and the other game folders after it.
    #[must_use]
    pub fn game(&self) -> String {
        core::iter::once("id1")
            .chain(self.game_names.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// Whether the server does everything of vkQuake's extension `name` (BUILTIN-18.55).
    #[must_use]
    pub fn has_extension(&self, name: &str) -> bool {
        match name {
            // `PR_Can_Ent_Alpha` and `PR_Can_Ent_Scale`.
            "DP_ENT_ALPHA" => self.protocol != PlayedProtocol::NetQuake,
            "DP_ENT_SCALE" => self.protocol == PlayedProtocol::Rmq,
            _ => PLAYED_EXTENSIONS.contains(&name),
        }
    }
}

/// vkQuake's `multicast_t`, who `multicast` sends the multicast buffer to (BUILTIN-18.48).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Multicast {
    /// `MULTICAST_ALL_U` to `MULTICAST_ONE_R`: some of the clients.
    Clients(Receivers, Delivery),
    /// `MULTICAST_INIT`: the clients that connect later, and once the map has loaded those
    /// connected too.
    Init,
}

/// Which clients a multicast is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receivers {
    /// Every client. The PHS kinds are for every client too: "we don't support phs".
    All,
    /// Those whose leaf the origin's leaf can see.
    Pvs,
    /// The client `msg_entity` names.
    One,
}

/// Which of a client's messages a multicast goes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The datagram, which the network may lose.
    Datagram,
    /// The reliable message.
    Reliable,
}

/// The first eight values of `multicast_t`, in its order.
const MULTICAST_CLIENTS: [(Receivers, Delivery); 8] = [
    (Receivers::All, Delivery::Datagram),
    (Receivers::All, Delivery::Datagram),
    (Receivers::Pvs, Delivery::Datagram),
    (Receivers::All, Delivery::Reliable),
    (Receivers::All, Delivery::Reliable),
    (Receivers::Pvs, Delivery::Reliable),
    (Receivers::One, Delivery::Datagram),
    (Receivers::One, Delivery::Reliable),
];

impl Multicast {
    /// The kind `to` names; `None` for a number that is none, which sends nothing.
    #[must_use]
    pub fn from_number(to: i32) -> Option<Self> {
        let to = usize::try_from(to).ok()?;
        if to == MULTICAST_CLIENTS.len() {
            return Some(Self::Init);
        }
        let &(receivers, delivery) = MULTICAST_CLIENTS.get(to)?;
        Some(Self::Clients(receivers, delivery))
    }

    /// Which connected clients are sent the buffer and how; [`Self::Init`]'s only once the map
    /// has loaded.
    #[must_use]
    pub const fn delivery(self) -> (Receivers, Delivery) {
        match self {
            Self::Clients(receivers, delivery) => (receivers, delivery),
            Self::Init => (Receivers::All, Delivery::Reliable),
        }
    }
}

impl EngineState {
    /// The bytes that each datagram holds: the engine's, or the played server's when it has
    /// room for fewer (BUILTIN-18.47).
    #[must_use]
    pub fn datagram_size(&self) -> usize {
        let engines = self.profile.max_datagram();
        self.played
            .as_ref()
            .map_or(engines, |server| server.datagram.min(engines))
    }

    /// The bytes that a signon buffer holds, by the rule of [`Self::datagram_size`].
    #[must_use]
    pub fn signon_size(&self) -> usize {
        let engines = self.profile.signon_size();
        self.played
            .as_ref()
            .map_or(engines, |server| server.signon.min(engines))
    }
}
