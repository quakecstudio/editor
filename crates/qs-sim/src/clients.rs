// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2016      Spike
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/net_main.c, MaxPlayers_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host.c, Host_FindMaxClients, SV_DropClient
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_ConnectClient, SV_CheckForNewClients
// Ported from Novum/vkQuake@27789d7333a46674474d871137bb71e056719628: Quake/pr_ext.c, PF_spawnclient, PF_dropclient, PF_clienttype
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_ConnectClient
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_Spawn_f

//! The server's client slots, `svs.clients` (NET-7): how many there are, which one a client
//! is, and what the server keeps for each, `client_t`.

use qc_builtins::userinfo::ClientSlot as InfoSlot;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};

pub(crate) use self::connection::{Connection, Driver, Link, NO_PING, Phase};
pub(crate) use self::info::{LOOPBACK_ADDRESS, Tell};
pub(crate) use self::parms::{ClientParms, NUM_SPAWN_PARMS, Stayed};
pub(crate) use self::slots::Watched;
pub(crate) use self::userinfo::NameChanges;
use crate::builtins::PARM0;
use crate::messages::hexen2::{ClientDatagram, EntityFrames, SentView};
use crate::messages::{FteClient, Message, NET_MAX_DATAGRAM, NET_MAX_MSGLEN, Overflow};
use crate::player::UserCmd;
use crate::pmove::MoveCmd;
use crate::protocol::{SVC_DISCONNECT, SVC_UPDATECOLORS, SVC_UPDATEFRAGS, SVC_UPDATENAME};
use crate::server::ServerCall;
use crate::user_commands::COLOR_MASK;

/// `MAX_SCOREBOARD` (`WinQuake/quakedef.h`), the most client slots a server has (NET-7.1).
pub const MAX_SCOREBOARD: usize = 16;
/// `Host_FindMaxClients`' slots for a `-listen` with no number, or one below 1 (NET-7.1).
pub const LISTEN_SLOTS: i32 = 8;
/// What `addbot` prints, before the server's slots, when no slot is free (BOT-1.1).
pub const ADDBOT_NO_ROOM: &str = "addbot: every client slot is taken";
/// The most local players the preview host plays, the first and three more, each in a window
/// of its own (ADR-0031, NET-7.13).
pub const MAX_LOCAL_PLAYERS: u8 = 4;
/// The name `SV_ConnectClient` gives a slot, which a client's `name` then replaces.
pub(crate) const UNCONNECTED: &[u8] = b"unconnected";
/// `NUM_PING_TIMES` (`WinQuake/server.h`): the pings `ping` averages.
const NUM_PING_TIMES: usize = 16;
/// `NUM_PING_TIMES` as the float `total /= NUM_PING_TIMES` divides by.
const PING_COUNT: f32 = 16.0;
/// Milliseconds in a second, as `ping` prints a ping time.
const MS_PER_SECOND: f32 = 1000.0;
/// The `old_frags` `SV_DropClient` leaves, so the next frag count is sent whatever it is.
pub(crate) const DROPPED_FRAGS: i32 = -999_999;

/// A client slot: 0 for the first, whose edict is 1 (EDICT-5.1, NET-7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(usize);

impl ClientId {
    /// The first slot, the host's own player.
    pub const FIRST: Self = Self(0);

    /// Slot `n`, from 0; `None` from [`MAX_SCOREBOARD`] up.
    #[must_use]
    pub const fn new(n: usize) -> Option<Self> {
        if n < MAX_SCOREBOARD {
            Some(Self(n))
        } else {
            None
        }
    }

    /// The slot client edict `n` is, `NUM_FOR_EDICT (ent) - 1`; `None` for the world and
    /// from edict [`MAX_SCOREBOARD`] + 1 up.
    #[must_use]
    pub const fn of_edict(n: usize) -> Option<Self> {
        match n.checked_sub(1) {
            Some(slot) => Self::new(slot),
            None => None,
        }
    }

    /// The slot's number, `host_client - svs.clients`, which the messages name it by.
    #[must_use]
    pub const fn slot(self) -> usize {
        self.0
    }

    /// The slot as the builtins' info strings and engine strings name it.
    #[must_use]
    pub(crate) const fn info_slot(self) -> InfoSlot {
        InfoSlot::new(self.0)
    }

    /// The slot's edict, `EDICT_NUM (clientnum + 1)`.
    #[must_use]
    pub const fn edict(self) -> usize {
        self.0.saturating_add(1)
    }

    /// The slot's number as the byte a message carries.
    pub(crate) fn byte(self) -> i32 {
        i32::try_from(self.0).unwrap_or(0)
    }
}

/// How many client slots the server has, `svs.maxclients` (NET-7.1): 1 to
/// [`MAX_SCOREBOARD`], 1 by default as `Host_FindMaxClients` starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaxPlayers(usize);

impl MaxPlayers {
    /// One slot: single player.
    pub const SINGLE: Self = Self(1);

    /// `n` slots as `MaxPlayers_f` takes them: below 1 is 1, above [`MAX_SCOREBOARD`] is
    /// [`MAX_SCOREBOARD`] (NET-7.1).
    #[must_use]
    pub fn new(n: i32) -> Self {
        let n = usize::try_from(n).unwrap_or(0);
        Self(n.clamp(1, MAX_SCOREBOARD))
    }

    /// The number of slots.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }

    /// Whether the server has more than one slot, `svs.maxclients > 1`, which never pauses
    /// for the console (PHYS-11.9) and refuses a saved game (PHYS-10.5).
    #[must_use]
    pub const fn is_multiplayer(self) -> bool {
        self.0 > 1
    }

    /// Each slot, first to last.
    pub fn ids(self) -> impl Iterator<Item = ClientId> {
        (0..self.0).map(ClientId)
    }
}

impl Default for MaxPlayers {
    fn default() -> Self {
        Self::SINGLE
    }
}

/// What joins a client to its slot (NET-7.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlotKind {
    /// A client in this process, joined through the loopback connection: the host's own
    /// player and any other on the same machine.
    #[default]
    Local,
    /// A bot `spawnclient` made, with no connection (BUILTIN-18.45): nothing is sent to it,
    /// and its view angles are its edict's `v_angle`.
    Bot,
    /// A bot the host drives, `addbot` made (BOT-1.1): no connection, as a [`SlotKind::Bot`],
    /// but its moves are the host's, each read as a local client's is.
    HostBot,
}

/// A client slot, `client_t` (NET-1.6, NET-2, NET-7).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClientSlot {
    /// Whether a client is in the slot, as each game's server keeps it.
    lifecycle: Lifecycle,
    pub(crate) sendsignon: bool,
    pub(crate) kind: SlotKind,
    /// `host_client->name`, which `spawn` gives its `netname` (PHYS-10.1): empty for a slot
    /// never connected, as `svs.clients` starts zeroed.
    pub(crate) name: Vec<u8>,
    /// `host_client->colors`, `top * 16 + bottom`, whose bottom `spawn` gives its `team`
    /// (PHYS-10.1).
    pub(crate) colors: i32,
    pub(crate) old_frags: i32,
    /// Its reliable message, which may overflow (BUILTIN-13.4).
    pub(crate) message: Message,
    /// vkQuake's `client->datagram`: what `multicast` sent it alone this frame, "simply ignored
    /// on overflow" (BUILTIN-18.48).
    pub(crate) datagram: Message,
    /// The packets sent to it, oldest first, until the host takes them.
    pub(crate) outbox: Vec<Vec<u8>>,
    /// The last `svc_setangle` sent to it, as its client reads it (NET-4.3).
    pub(crate) set_angle: Option<[f32; 3]>,
    /// `host_client->cmd`: its move, which a frame thinks once it has spawned (PHYS-9.6).
    pub(crate) cmd: UserCmd,
    /// The string commands it sent since the last frame, which the frame reads first
    /// (PHYS-11.1).
    pub(crate) commands: Vec<Vec<u8>>,
    /// Whether it connects in the next frame, at `SV_CheckForNewClients` (PHYS-10.7).
    pub(crate) connecting: bool,
    /// `host_client->spawn_parms`, which `spawn` and `setspawnparms` copy to `parm1` to
    /// `parm16` (PHYS-10.1, BUILTIN-8.7).
    pub(crate) spawn_parms: ClientParms,
    /// `ping_times` and `num_pings`: each move's `sv.time` less the time of the last datagram
    /// its client had read, the last 16 kept (NET-7.6).
    pub(crate) ping_times: [f32; NUM_PING_TIMES],
    pub(crate) num_pings: usize,
    /// The `svc_time` of the last datagram sent to it, which its next move carries back as
    /// `cl.mtime[0]` over the loopback connection.
    pub(crate) last_time: f32,
    /// The text `stuffcmd` sent a bot the host drives since the last frame, which runs in the
    /// bot's own console as a client runs its `svc_stufftext` (BOT-1.8).
    pub(crate) stuffed: Vec<u8>,
    /// The last text `centerprint` sent a bot the host drives that its mind has not read
    /// (BOT-1.9).
    pub(crate) centre: Option<Vec<u8>>,
    /// `cls.challenge` of the world's own client for the slot, from the server's last
    /// `S2C_CHALLENGE` to it; `None` before one (QW-21.17).
    pub(crate) challenge: Option<i32>,
    /// What FTEQW's server keeps of it (FTEBI-25).
    pub(crate) fte: FteClient,
}

/// Whether a client is in a slot, and what the game's server keeps of it there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Lifecycle {
    /// Quake's `client_t`'s two flags (NET-7.2), which id's code sets apart: a drop clears
    /// `active` and leaves `spawned`, which `lightstyle` reads (`active || spawned`).
    Quake(QuakeFlags),
    /// QuakeWorld's `client_t`, whose `state` is a [`Connection`] (QW-12.1).
    QuakeWorld(Box<QuakeWorldClient>),
    /// Hexen II's `client_t`: Quake's two flags and what it adds (H2-13).
    Hexen2(Box<Hexen2Client>),
}

/// What Hexen II's `client_t` keeps beside Quake's (H2-13).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hexen2Client {
    pub(crate) flags: QuakeFlags,
    /// `float playerclass`, which the client's `playerclass` command sets (H2-13.6).
    pub(crate) playerclass: f32,
    /// What the client was sent of the edicts, and what it acknowledged (H2-13.10).
    pub(crate) entities: EntityFrames,
    /// What the client was sent of its own edict, `old_v`, `send_all_v` and the objectives
    /// (H2-13.14).
    pub(crate) view: SentView,
    /// `client->datagram`, which `SV_SendEffect` fills (H2-13.17).
    pub(crate) datagram: ClientDatagram,
}

/// Quake's `client_t` `active` and `spawned` (NET-7.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuakeFlags {
    pub(crate) active: bool,
    pub(crate) spawned: bool,
}

/// Whether a QuakeWorld client plays or watches, `client_t`'s `spectator`, fixed when it
/// connects (QW-9.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// A player.
    #[default]
    Player,
    /// A spectator, who connected with a `spectator` key in its userinfo.
    Spectator,
}

/// What QuakeWorld's `client_t` keeps (QW-9.5, QW-12).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct QuakeWorldClient {
    /// `state` and, for a slot in use, the link with its client (QW-12.1).
    pub(crate) connection: Connection,
    pub(crate) role: Role,
    /// `lastnametime` and `lastnamecount`, the name-change flood check.
    pub(crate) last_name_time: f64,
    pub(crate) last_name_count: i32,
    /// `messagelevel`, the least print level sent to it, the userinfo's `msg`.
    pub(crate) message_level: i32,
    /// `oldbuttons`, the buttons its last move left held (QW-10.7).
    pub(crate) oldbuttons: u8,
    /// `entgravity` and `maxspeed`, its move's gravity scale and top speed, from its edict's
    /// `gravity` and `maxspeed` (QW-11.4).
    pub(crate) entgravity: f32,
    pub(crate) maxspeed: f32,
    /// The oracle's client's `movemessages`, the moves it sent since it was sent the server's
    /// data, counted from its first `soundlist`; `None` before it (QW-11.1).
    pub(crate) movemessages: Option<u32>,
    /// `lastcmd`, its last move with no buttons, which the other clients are sent (QW-13.6).
    pub(crate) lastcmd: MoveCmd,
    /// `spec_track`, the client a spectator follows, `None` for 0 (QW-13.13).
    pub(crate) spec_track: Option<ClientId>,
    /// `download`, `downloadsize` and `downloadcount`: the file being sent to it (QW-13.12).
    pub(crate) download: Option<Download>,
    /// `uploadfn`, the file the operator's `snap` asked it to upload, `None` for none
    /// (QW-18.2).
    pub(crate) uploadfn: Option<String>,
    /// `upload`, the file being written from its upload, by its path, `None` before the first
    /// chunk (QW-18.3).
    pub(crate) upload: Option<String>,
    /// `lockedtill`, `whensaid` and `whensaidhead`, its chat's flood check (QW-13.11).
    pub(crate) flood: Flood,
    /// `userid`, the server's count of connects when it connected (QW-13.5).
    pub(crate) userid: i32,
    /// `connection_started`, the `realtime` it was sent the server's data or was dropped.
    pub(crate) connection_started: f64,
    /// `lossage`, the packet loss its last move reported, in percent (QW-11.5).
    pub(crate) lossage: u8,
}

/// A file `download` sends a client (QW-13.12): the file, its length `downloadsize`, and
/// `downloadcount`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Download {
    pub(crate) file: Vec<u8>,
    pub(crate) count: usize,
}

/// `whensaid`'s entries, `double whensaid[10];`.
pub(crate) const WHENSAID: usize = 10;

/// A client's chat flood check (QW-13.11).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Flood {
    /// `lockedtill`, the `realtime` it may talk again from.
    pub(crate) locked_till: f64,
    /// `whensaid`, the `realtime` of its last messages, 0 for none.
    pub(crate) when_said: [f64; WHENSAID],
    /// `whensaidhead`, the entry of its last message.
    pub(crate) head: usize,
}

impl Default for QuakeWorldClient {
    fn default() -> Self {
        Self {
            connection: Connection::Free,
            role: Role::Player,
            last_name_time: 0.0,
            last_name_count: 0,
            message_level: 0,
            oldbuttons: 0,
            entgravity: 0.0,
            maxspeed: 0.0,
            movemessages: None,
            lastcmd: MoveCmd::default(),
            spec_track: None,
            download: None,
            uploadfn: None,
            upload: None,
            flood: Flood::default(),
            userid: 0,
            connection_started: 0.0,
            lossage: 0,
        }
    }
}

impl Default for ClientSlot {
    fn default() -> Self {
        Self {
            lifecycle: Lifecycle::Quake(QuakeFlags::default()),
            sendsignon: false,
            kind: SlotKind::Local,
            name: Vec::new(),
            colors: 0,
            old_frags: 0,
            message: Message::new(NET_MAX_MSGLEN, Overflow::Allowed),
            datagram: Message::new(NET_MAX_DATAGRAM, Overflow::Allowed),
            outbox: Vec::new(),
            set_angle: None,
            cmd: UserCmd::default(),
            commands: Vec::new(),
            connecting: false,
            spawn_parms: ClientParms::default(),
            ping_times: [0.0; NUM_PING_TIMES],
            num_pings: 0,
            last_time: 0.0,
            stuffed: Vec::new(),
            centre: None,
            challenge: None,
            fte: FteClient::default(),
        }
    }
}

impl ClientSlot {
    /// An empty slot of `game`'s server.
    fn of(game: Game) -> Self {
        let lifecycle = match game {
            Game::Quake => Lifecycle::Quake(QuakeFlags::default()),
            Game::QuakeWorld => Lifecycle::QuakeWorld(Box::default()),
            Game::Hexen2 => Lifecycle::Hexen2(Box::default()),
        };
        Self {
            lifecycle,
            ..Self::default()
        }
    }

    /// Keeps `text` a `stuffcmd` sent the slot for its console when a bot the host drives is
    /// in it (BOT-1.8): no client reads what the slot is sent.
    pub(crate) fn stuff_bot(&mut self, text: &[u8]) {
        if self.kind == SlotKind::HostBot {
            self.stuffed.extend_from_slice(text);
        }
    }

    /// Keeps `text` a `centerprint` sent the slot for its mind when a bot the host drives is in
    /// it (BOT-1.9).
    pub(crate) fn show_bot(&mut self, text: &[u8]) {
        if self.kind == SlotKind::HostBot {
            self.centre = Some(text.to_vec());
        }
    }

    /// Quake's `active`; QuakeWorld's `state >= cs_connected`, connected or spawned.
    pub(crate) fn is_active(&self) -> bool {
        match &self.lifecycle {
            Lifecycle::Quake(flags) => flags.active,
            Lifecycle::Hexen2(client) => client.flags.active,
            Lifecycle::QuakeWorld(client) => client.connection.is_active(),
        }
    }

    /// Quake's `spawned`; QuakeWorld's `state == cs_spawned`.
    pub(crate) fn is_spawned(&self) -> bool {
        match &self.lifecycle {
            Lifecycle::Quake(flags) => flags.spawned,
            Lifecycle::Hexen2(client) => client.flags.spawned,
            Lifecycle::QuakeWorld(client) => client.connection.is_spawned(),
        }
    }

    /// Quake's `active`; QuakeWorld's `state != cs_free`, a zombie included.
    pub(crate) fn is_in_use(&self) -> bool {
        match &self.lifecycle {
            Lifecycle::Quake(flags) => flags.active,
            Lifecycle::Hexen2(client) => client.flags.active,
            Lifecycle::QuakeWorld(client) => client.connection.is_in_use(),
        }
    }

    /// The lowest level of the prints that it wants; `None` outside QuakeWorld, whose prints have no
    /// level.
    pub(crate) fn message_level(&self) -> Option<i32> {
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => Some(client.message_level),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }
    }

    /// Whether it plays or watches. Only QuakeWorld has spectators.
    pub(crate) fn role(&self) -> Role {
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => client.role,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => Role::Player,
        }
    }

    /// The client that it follows as a spectator.
    pub(crate) fn followed(&self) -> Option<ClientId> {
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => client.spec_track,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }
    }

    /// `userid`: the server's count of the clients when this one connected.
    pub(crate) fn userid(&self) -> i32 {
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => client.userid,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => self.fte.userid,
        }
    }

    /// What stays of it over a change of level under FTE.
    pub(crate) fn stayed(&self) -> Stayed {
        Stayed {
            userid: self.userid(),
            kind: self.kind,
        }
    }

    /// What it takes to the next level under FTE when the program changes nothing.
    pub(crate) fn staying_parms(&self) -> ClientParms {
        let mut parms = self.spawn_parms.clone();
        parms.stayed = Some(self.stayed());
        parms
    }

    /// The client is in the game from now on.
    fn enter_game(&mut self) {
        match &mut self.lifecycle {
            Lifecycle::Quake(flags) => flags.spawned = true,
            Lifecycle::Hexen2(client) => client.flags.spawned = true,
            Lifecycle::QuakeWorld(client) => client.connection.begin(),
        }
    }

    /// How many hundredths it has of the file that it downloads.
    pub(crate) fn percent_downloaded(&self) -> Option<usize> {
        const PERCENT: usize = 100;
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => {
                let download = client.download.as_ref()?;
                let done = download.count.saturating_mul(PERCENT);
                Some(done.checked_div(download.file.len()).unwrap_or(0))
            }
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }
    }

    /// The buttons that it holds.
    pub(crate) fn held_buttons(&self) -> u8 {
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => client.oldbuttons,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => self.cmd.buttons,
        }
    }

    /// `oldbuttons` or `jump_held`: the buttons that its last move left held, which its next one
    /// reads.
    pub(crate) fn oldbuttons(&self) -> u8 {
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => client.oldbuttons,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => self.fte.commands.oldbuttons,
        }
    }

    pub(crate) fn set_oldbuttons(&mut self, buttons: u8) {
        match &mut self.lifecycle {
            Lifecycle::QuakeWorld(client) => client.oldbuttons = buttons,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => self.fte.commands.oldbuttons = buttons,
        }
    }

    /// Whether it is a person's client that has connected, which FTE tells of every change.
    pub(crate) fn is_told(&self) -> bool {
        self.kind == SlotKind::Local && self.is_in_use()
    }

    /// Whether it has reliable messages that wait for room, `num_backbuf>0`. Only QuakeWorld keeps
    /// any back.
    pub(crate) fn is_backed_up(&self) -> bool {
        match &self.lifecycle {
            Lifecycle::QuakeWorld(client) => {
                client.connection.link().is_some_and(Link::is_backed_up)
            }
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => false,
        }
    }

    /// Quake's flags, which Hexen II's keeps too, to change; `None` for a QuakeWorld slot.
    pub(crate) fn quake_mut(&mut self) -> Option<&mut QuakeFlags> {
        match &mut self.lifecycle {
            Lifecycle::Quake(flags) => Some(flags),
            Lifecycle::Hexen2(client) => Some(&mut client.flags),
            Lifecycle::QuakeWorld(_) => None,
        }
    }

    /// Its game's own part of the slot, which a caller reads through a `match` naming every
    /// game (ADR-0033).
    pub(crate) const fn lifecycle(&self) -> &Lifecycle {
        &self.lifecycle
    }

    /// Its game's own part of the slot, to change.
    pub(crate) const fn lifecycle_mut(&mut self) -> &mut Lifecycle {
        &mut self.lifecycle
    }

    /// What Hexen II's server keeps; `None` for another game's slot.
    #[cfg(test)]
    pub(crate) fn hexen2(&self) -> Option<&Hexen2Client> {
        match &self.lifecycle {
            Lifecycle::Hexen2(client) => Some(client),
            Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
        }
    }

    /// What Hexen II's server keeps, to change; `None` for another game's slot.
    #[cfg(test)]
    pub(crate) fn hexen2_mut(&mut self) -> Option<&mut Hexen2Client> {
        match &mut self.lifecycle {
            Lifecycle::Hexen2(client) => Some(client),
            Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
        }
    }

    /// What QuakeWorld's server keeps; `None` for a Quake slot.
    #[cfg(test)]
    pub(crate) fn quake_world(&self) -> Option<&QuakeWorldClient> {
        match &self.lifecycle {
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            Lifecycle::QuakeWorld(client) => Some(client),
        }
    }

    /// What QuakeWorld's server keeps, to change; `None` for a Quake slot.
    #[cfg(test)]
    pub(crate) fn quake_world_mut(&mut self) -> Option<&mut QuakeWorldClient> {
        match &mut self.lifecycle {
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            Lifecycle::QuakeWorld(client) => Some(client),
        }
    }

    /// The link of a QuakeWorld slot in use, to change.
    pub(crate) fn link_mut(&mut self) -> Option<&mut Link> {
        match &mut self.lifecycle {
            Lifecycle::QuakeWorld(client) => client.connection.link_mut(),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }
    }

    /// `SV_SendClientMessages` sending its message (NET-1.6): a local client's becomes a
    /// packet, and a bot's is dropped, as it has no one to send it to (NET-7.3).
    pub(crate) fn send_message(&mut self) {
        let packet = self.message.take();
        if self.kind == SlotKind::Local {
            self.outbox.push(packet);
        }
    }

    /// `SV_ReadClientMove`'s ping (NET-7.6): `sv.time` now less the time its move carries
    /// back, `sv.time - MSG_ReadFloat ()` in double and stored as a float, into
    /// `ping_times[num_pings % 16]`.
    pub(crate) fn record_ping(&mut self, now: f64) {
        if let Some(ping) = self.ping_times.get_mut(self.num_pings % NUM_PING_TIMES) {
            *ping = double_to_float(now - f64::from(self.last_time));
        }
        self.num_pings = self.num_pings.wrapping_add(1);
    }

    /// `Host_Ping_f`'s figure (NET-7.6): the 16 ping times summed in order, divided by 16, in
    /// milliseconds, truncated as `(int)` truncates.
    pub(crate) fn mean_ping_ms(&self) -> i32 {
        float_to_int(self.average_ping() * MS_PER_SECOND)
    }

    /// The 16 ping times summed in order and divided by 16, in seconds (NET-7.6), which
    /// vkQuake's `infokey` gives as `ping` (BUILTIN-18.50).
    pub(crate) fn average_ping(&self) -> f32 {
        let mut total = 0.0_f32;
        for ping in self.ping_times {
            total += ping;
        }
        total / PING_COUNT
    }

    /// A packet of its own sent to it: a local client's datagram (NET-1.5).
    pub(crate) fn send_packet(&mut self, packet: Vec<u8>) {
        if self.kind == SlotKind::Local {
            self.outbox.push(packet);
        }
    }
}

/// Where a connecting client's spawn parms come from (PHYS-10.4, PHYS-10.5).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConnectParms {
    /// `SetNewParms`': a new game, or a client new to it.
    New,
    /// What the client carries from the level it left.
    Carried(ClientParms),
    /// What the slot holds, a saved game's (`sv.loadgame`).
    Saved,
}

/// `CLIENTTYPE_BOT`, `clienttype`'s answer for a client with no connection (BUILTIN-18.20).
const CLIENTTYPE_BOT: f32 = 2.0;

/// Every client slot, `svs.clients` (NET-7.2).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clients {
    slots: Vec<ClientSlot>,
}

impl Default for Clients {
    fn default() -> Self {
        Self::new(MaxPlayers::SINGLE, Game::Quake)
    }
}

impl Clients {
    /// `max` empty slots of `game`'s server.
    pub(crate) fn new(max: MaxPlayers, game: Game) -> Self {
        Self {
            slots: vec![ClientSlot::of(game); max.get()],
        }
    }

    /// Every slot as it stands, which `svs` keeps over a level change (QW-22.4).
    pub(crate) fn kept(&self) -> Vec<ClientSlot> {
        self.slots.clone()
    }

    /// The slots the last level kept, in place of these (QW-22.4): `SV_SpawnServer` gives each
    /// its edict again, the one of its number, and `old_frags = 0`; the rest goes on. A slot
    /// past this server's last is not kept. FTE's sets `viewent = 0` too.
    pub(crate) fn keep(&mut self, kept: Vec<ClientSlot>) {
        for (slot, kept) in self.slots.iter_mut().zip(kept) {
            *slot = ClientSlot {
                old_frags: 0,
                fte: kept.fte.on_next_level(),
                ..kept
            };
        }
    }

    /// How many slots there are, `svs.maxclients`.
    pub(crate) fn max(&self) -> MaxPlayers {
        MaxPlayers(self.slots.len())
    }

    /// Slot `id`, `None` past the last.
    pub(crate) fn get(&self, id: ClientId) -> Option<&ClientSlot> {
        self.slots.get(id.slot())
    }

    /// Slot `id` to change, `None` past the last.
    pub(crate) fn get_mut(&mut self, id: ClientId) -> Option<&mut ClientSlot> {
        self.slots.get_mut(id.slot())
    }

    /// The slot of client edict `n`, `None` for an edict that is no client slot.
    pub(crate) fn of_edict_mut(&mut self, n: usize) -> Option<&mut ClientSlot> {
        ClientId::of_edict(n).and_then(|id| self.get_mut(id))
    }

    /// Each slot with its id, first to last.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (ClientId, &ClientSlot)> {
        self.slots.iter().enumerate().map(|(i, s)| (ClientId(i), s))
    }

    /// Each slot to change, first to last.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut ClientSlot> {
        self.slots.iter_mut()
    }

    /// Whether slot `id` is active.
    pub(crate) fn is_active(&self, id: ClientId) -> bool {
        self.get(id).is_some_and(ClientSlot::is_active)
    }

    /// Each slot's `active`, as `qc-builtins` keeps them (`clients_active`).
    pub(crate) fn active(&self) -> Vec<bool> {
        self.slots.iter().map(ClientSlot::is_active).collect()
    }

    /// How many slots are active, `net_activeconnections`.
    pub(crate) fn active_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.is_active()).count()
    }

    /// `SV_CheckForNewClients`' choice (NET-7.4): the first slot not active, `None` when
    /// every one is.
    pub(crate) fn free(&self) -> Option<ClientId> {
        self.slots
            .iter()
            .position(|slot| !slot.is_active())
            .map(ClientId)
    }

    /// `PF_spawnclient`'s choice (BUILTIN-18.45): the last slot not active.
    pub(crate) fn free_from_last(&self) -> Option<ClientId> {
        self.slots
            .iter()
            .rposition(|slot| !slot.is_active())
            .map(ClientId)
    }
}

impl ServerCall<'_, '_, '_> {
    /// `SV_ConnectClient` (PHYS-10.7, NET-7.4): slot `id` starts over as a client of `kind`,
    /// active and not spawned, the serverinfo written to it, and its spawn parms `carried`
    /// when it brings some from the last level (PHYS-10.4), the saved ones in a loaded game
    /// (PHYS-10.5), else `SetNewParms`'.
    pub(crate) fn connect_client(
        &mut self,
        id: ClientId,
        kind: SlotKind,
        parms: ConnectParms,
    ) -> Result<(), RunError> {
        if let Some(active) = self
            .server
            .builtins
            .engine_mut()
            .clients_active
            .get_mut(id.slot())
        {
            *active = true;
        }
        let message = self.server.messages.new_client_message();
        let datagram = self.server.messages.new_client_datagram();
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        // `memset (client, 0, sizeof(*client))` and `strcpy (client->name, "unconnected")`:
        // the commands the new connection brought stay.
        let commands = core::mem::take(&mut slot.commands);
        let saved = core::mem::take(&mut slot.spawn_parms);
        let flags = QuakeFlags {
            active: true,
            spawned: false,
        };
        let lifecycle = match slot.lifecycle {
            Lifecycle::Hexen2(_) => Lifecycle::Hexen2(Box::new(Hexen2Client {
                flags,
                ..Hexen2Client::default()
            })),
            Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => Lifecycle::Quake(flags),
        };
        *slot = ClientSlot {
            lifecycle,
            kind,
            commands,
            message,
            datagram,
            name: UNCONNECTED.to_vec(),
            ..ClientSlot::default()
        };
        if self.is_ftes() {
            self.connect_fte_client(id, &parms)?;
        }
        // NET-2.2: the serverinfo, sent at the end of the frame the stage ran in.
        self.send_serverinfo(id);
        self.flush_signon(id);
        let parms = match parms {
            ConnectParms::Saved => saved,
            ConnectParms::Carried(carried) => carried,
            ConnectParms::New => self.new_parms()?,
        };
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.spawn_parms = parms;
        }
        Ok(())
    }

    /// `spawnclient()`, vkQuake's `PF_spawnclient` (BUILTIN-18.45): from the last slot down,
    /// the first not active is connected as a bot with no connection, marked spawned, and its
    /// edict cleared as `Host_Spawn_f` clears one, then returned; with every slot active, the
    /// world.
    pub(crate) fn spawn_client(&mut self) -> Result<(), RunError> {
        let Some(id) = self.server.clients.free_from_last() else {
            return self.set_return_entity(0);
        };
        // `SV_ConnectClient`'s `if (sv.loadgame)`.
        let parms = if self.server.loaded {
            ConnectParms::Saved
        } else {
            ConnectParms::New
        };
        self.connect_client(id, SlotKind::Bot, parms)?;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return self.set_return_entity(0);
        };
        if let Some(flags) = slot.quake_mut() {
            flags.spawned = true;
        }
        let (name, colors) = (slot.name.clone(), slot.colors);
        let name = self.server.builtins.engine_mut().strings.make(name);
        self.clear_client_edict(id, name, colors);
        self.set_return_entity(id.edict())
    }

    /// `dropclient(e)`, vkQuake's `PF_dropclient` (BUILTIN-18.46): an active client slot's
    /// edict dropped as `SV_DropClient (false)` drops it; anything else is passed over.
    pub(crate) fn drop_client_builtin(&mut self) -> Result<(), RunError> {
        let n = self.edict_of(self.vm.parm_raw(PARM0));
        match ClientId::of_edict(n) {
            Some(id) => self.drop_client(id),
            None => Ok(()),
        }
    }

    /// `clienttype(e)`'s answer for a bot, once `qc-builtins` has answered (BUILTIN-18.20): 2,
    /// `CLIENTTYPE_BOT`, for an active slot with no connection, a bot `spawnclient` or the host
    /// made (BOT-1.1), where `qc-builtins` takes every client for a real one.
    pub(crate) fn mark_bot_type(&mut self) -> Result<(), RunError> {
        let n = self.edict_of(self.vm.parm_raw(PARM0));
        let bot = ClientId::of_edict(n)
            .and_then(|id| self.server.clients.get(id))
            .is_some_and(|slot| slot.is_active() && slot.kind != SlotKind::Local);
        if bot {
            return self.set_return(CLIENTTYPE_BOT);
        }
        Ok(())
    }

    /// `setspawnparms(e)` once `qc-builtins` has checked `e` is a client slot (BUILTIN-8.7,
    /// FTEBI-33.7): the slot's spawn parms copied to `parm1` and on.
    pub(crate) fn set_spawn_parms(&mut self) {
        let n = self.edict_of(self.vm.parm_raw(PARM0));
        let Some(parms) = ClientId::of_edict(n)
            .and_then(|id| self.server.clients.get(id))
            .map(|slot| slot.spawn_parms.clone())
        else {
            return;
        };
        self.give_parms(&parms);
    }

    /// `SV_DropClient (false)` (NET-7.9): `svc_disconnect` sent to the client with what its
    /// message holds; `ClientDisconnect` run with `self` its edict when it has spawned, `self`
    /// put back after; the slot no longer active, its name empty and its `old_frags`
    /// -999999, its edict left in the world; and every active client sent the slot's empty
    /// name, 0 frags and colours 0. A slot not active is left as it is.
    pub(crate) fn drop_client(&mut self, id: ClientId) -> Result<(), RunError> {
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        if !slot.is_active() {
            return Ok(());
        }
        slot.message.write_byte(SVC_DISCONNECT);
        slot.send_message();
        if slot.is_spawned() {
            let saved = self.global("self");
            let value = self.value_of(id.edict());
            self.set_global("self", Slot::from_i32(value));
            let disconnect = self.global("ClientDisconnect").as_i32();
            if self.is_ftes() {
                self.run_if_there(disconnect)?;
            } else {
                self.run(disconnect)?;
            }
            self.set_global("self", saved);
        }
        let mut name = Vec::new();
        if let Some(slot) = self.server.clients.get_mut(id) {
            if let Some(flags) = slot.quake_mut() {
                flags.active = false;
            }
            name = core::mem::take(&mut slot.name);
            slot.old_frags = DROPPED_FRAGS;
            // `NET_Close`: what the connection sent and the server has not read goes with it.
            slot.commands.clear();
        }
        let is_cleared = if self.is_ftes() {
            self.con_printf(&Role::Player.removed(&name))?;
            self.set_float(id.edict(), "frags", 0.0);
            let info = self.server.builtins.engine_mut().cvars.info_mut();
            info.clear_user(id.info_slot());
            // `if (progstype == PROG_NQ) ED_Clear(svprogfuncs, cl->edict);`
            match self.game() {
                Game::Quake => true,
                Game::Hexen2 | Game::QuakeWorld => false,
            }
        } else {
            // H2-5.4: Hexen II's `ED_ClearEdict(host_client->edict);`.
            match self.game() {
                Game::Hexen2 => true,
                Game::Quake | Game::QuakeWorld => false,
            }
        };
        if is_cleared {
            let edicts = self.vm.machine().edicts_mut();
            edicts.clear_edict(EdictNumber::new(id.edict()));
        }
        if let Some(active) = self
            .server
            .builtins
            .engine_mut()
            .clients_active
            .get_mut(id.slot())
        {
            *active = false;
        }
        for client in self.server.clients.iter_mut() {
            if !client.is_active() {
                continue;
            }
            client.message.write_byte(SVC_UPDATENAME);
            client.message.write_byte(id.byte());
            client.message.write_string(b"");
            client.message.write_byte(SVC_UPDATEFRAGS);
            client.message.write_byte(id.byte());
            client.message.write_short(0);
            client.message.write_byte(SVC_UPDATECOLORS);
            client.message.write_byte(id.byte());
            client.message.write_byte(0);
        }
        Ok(())
    }

    /// `Host_Spawn_f`'s and `PF_spawnclient`'s edict (PHYS-10.1, BUILTIN-18.45): every field
    /// of client `id`'s edict 0, then `colormap` its number, `team` its bottom colour + 1 and
    /// `netname` its name, `name` the string value made of it.
    pub(crate) fn clear_client_edict(&mut self, id: ClientId, name: i32, colors: i32) {
        self.empty_client_entity(id);
        self.name_client_edict(id, name, colors);
    }

    /// Sets every field of client `id`'s edict to 0, and starts it as any other.
    fn empty_client_entity(&mut self, id: ClientId) {
        let fields = self.vm.machine_view().edicts().layout().entityfields();
        for slot in 0..fields {
            // A slot past the edict's fields is not written.
            let _written = self.vm.machine().edicts_mut().set_field(
                EdictNumber::new(id.edict()),
                slot,
                Slot::from_i32(0),
            );
        }
        self.start_client_entity(id);
    }

    /// FTEBI-15.2: `SV_SetUpClientEdict` starts a player's entity as it does any other.
    fn start_client_entity(&mut self, id: ClientId) {
        let engine = self.server.builtins.engine();
        if engine.profile.runs_fte_vm() {
            let (machine, progs) = self.vm.program();
            let versions = &engine.fte.versions;
            versions.start(EdictNumber::new(id.edict()), machine, progs);
        }
    }

    /// What `Host_Spawn_f` sets on client `id`'s edict after clearing it (PHYS-10.1), and
    /// Hexen II's `RestoreClients` sets without (H2-16.5): the colormap, `team` from
    /// `colors`, `netname` the string `name`, and Hexen II's `playerclass`.
    pub(crate) fn name_client_edict(&mut self, id: ClientId, name: i32, colors: i32) {
        let ent = id.edict();
        // `ent->v.colormap = NUM_FOR_EDICT(ent);`, which Hexen II's comments out (H2-13.3).
        match self.game() {
            Game::Quake | Game::QuakeWorld => {
                let colormap = i32::try_from(ent).map_or(0.0, int_to_float);
                self.set_float(ent, "colormap", colormap);
            }
            Game::Hexen2 => {}
        }
        // PHYS-10.1: "`ent->v.team = (host_client->colors & 15) + 1;`"; QW-8.2: QuakeWorld's
        // `ent->v.team = 0;	// FIXME`.
        let team = match self.game() {
            Game::Quake | Game::Hexen2 => (colors & COLOR_MASK).wrapping_add(1),
            Game::QuakeWorld => 0,
        };
        self.set_float(ent, "team", int_to_float(team));
        self.set_entity_raw(ent, "netname", name);
        // H2-13.6: `ent->v.playerclass = host_client->playerclass;`.
        let playerclass = self
            .server
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::Hexen2(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
            })
            .map(|client| client.playerclass);
        if let Some(playerclass) = playerclass {
            self.set_float(ent, "playerclass", playerclass);
        }
    }
}

mod commands;
pub(crate) mod connection;
mod entering;
mod info;
mod parms;
mod slots;
#[cfg(test)]
mod tests;
mod userinfo;
