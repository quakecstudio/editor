// SPDX-License-Identifier: GPL-3.0-or-later

//! The local players (ADR-0031, L-86): each a client joined to its server slot through a
//! loopback connection in the host's process, as id's `net_loop.c` joins its one local client
//! (NET-7.3), so a network connection could later join a slot beside them with no change to
//! the server. The first player is the window's or the Game tab's; the game keeps each other
//! one, by its number and slot, from level to level (NET-7.13), and the window gives each a
//! seat: a client of its own that reads only what its slot was sent.

use qc_builtins::math::q_atof;
use qc_progs::Game as GameKind;
use qc_progs::Progs;
use qs_client::GameState;
use qs_client::{
    Client, Event, ModelInfo, Models, ParseError, QuakeWorld, QuakeWorldSettings, Random,
};
use qs_sim::collision::LeafTree;
use qs_sim::{ClientId, NetAdr, UserCmd, World, WorldError};

use crate::Error;
use crate::settings::HostSettings;

/// The out-of-band exchanges of `CL_BeginServerConnect`'s handshake: `getchallenge`
/// answered with the challenge, then `connect` with `S2C_CONNECTION` (QW-21.16).
const HANDSHAKE_STEPS: usize = 2;

/// A local client's connection to its server slot (NET-7.3): the moves it sends are its slot's
/// moves, and the messages it reads are the ones its slot was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Loopback(ClientId);

impl Loopback {
    /// The first local player's, slot 0, which the host connects as it loads a map.
    pub(crate) const FIRST: Self = Self(ClientId::FIRST);

    /// A new local client in the first free slot, every stage of its signon at once
    /// (NET-7.4); `None` when every slot is active.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when `ClientConnect` or `PutClientInServer` fails.
    pub(crate) fn join(world: &mut World, progs: &Progs<'_>) -> Result<Option<Self>, WorldError> {
        let joined = world.connect(progs)?.map(Self);
        if let Some(loopback) = joined {
            loopback.drive(world);
        }
        Ok(joined)
    }

    /// QW-14.9: a QuakeWorld slot's link is driven by the host's own client, which sends its
    /// packets and reads the server's as they are.
    pub(crate) fn drive(self, world: &mut World) {
        match world.game() {
            GameKind::QuakeWorld => world.drive_from_outside(self.0),
            GameKind::Quake | GameKind::Hexen2 => {}
        }
    }

    /// The local client of this slot again, on a new level (NET-7.13); `None` when the slot
    /// is taken.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when `ClientConnect` or `PutClientInServer` fails.
    pub(crate) fn rejoin(
        self,
        world: &mut World,
        progs: &Progs<'_>,
    ) -> Result<Option<Self>, WorldError> {
        let joined = world.connect_in(progs, self.0)?.then_some(self);
        if let Some(loopback) = joined {
            loopback.drive(world);
        }
        Ok(joined)
    }

    /// The slot it joins.
    pub(crate) const fn id(self) -> ClientId {
        self.0
    }

    /// The move for the slot's next frame (PHYS-9.6).
    pub(crate) fn send(self, world: &mut World, cmd: UserCmd) {
        world.set_command(self.0, cmd);
    }

    /// The settings of the slot's QuakeWorld client: the world's, and the `rate` of its
    /// userinfo.
    pub(crate) fn settings(self, world: &World) -> QuakeWorldSettings {
        let rate = q_atof(&String::from_utf8_lossy(
            &world.local_userinfo_value(self.0, b"rate"),
        ));
        QuakeWorldSettings::read(&|name| world.setting_of(self.0, name), rate)
    }

    /// `Host_Frame` of the slot's QuakeWorld client for `time` seconds of the host's (QW-14.9):
    /// when its clock lets a frame run, the commands written for it go on its reliable
    /// message, it reads the packets its slot was sent and sends its own; the events the
    /// messages raised, none when no frame ran.
    ///
    /// # Errors
    ///
    /// A message the client could not read, or its prediction's `Sys_Error`.
    pub(crate) fn exchange(
        self,
        world: &mut World,
        client: &mut Client,
        time: f64,
        (models, rand): (&mut dyn Models, &mut dyn Random),
    ) -> Result<Vec<Event>, ParseError> {
        let Some(frametime) = client.quakeworld_frame_due(time, self.settings(world)) else {
            return Ok(Vec::new());
        };
        for text in world.take_client_text(self.0) {
            client.forward_to_server(&text);
        }
        let localid = world
            .setting_text_of(self.0, "localid")
            .unwrap_or_default()
            .to_owned();
        client.set_local_id(localid.as_bytes());
        // QW-25.2: `baseskin`, which the client reads as text.
        let baseskin = world
            .setting_text_of(self.0, "baseskin")
            .unwrap_or_default()
            .to_owned();
        client.set_base_skin(baseskin.as_bytes());
        // QW-21.14: what came out of band is read before the link's packets.
        let mut events = self.read_out_of_band(world, client);
        let packets = self.receive(world);
        events.extend(
            client
                .frame(frametime, &packets, models, rand)
                .inspect_err(|e| eprintln!("DBG ERR {e} {e:?} {packets:?}"))?,
        );
        if std::env::var_os("DBGD").is_some() {
            eprintln!(
                "DBG ex {frametime} packets {:?} {events:?} {}",
                packets.iter().map(Vec::len).collect::<Vec<_>>(),
                match client.game_state() {
                    qs_client::GameState::QuakeWorld(q) => format!("{:?}", q.stage()),
                    _ => String::new(),
                }
            );
        } // DBGTMP
        for packet in client.take_sent_packets() {
            world.send_packet(self.0, packet);
        }
        self.send_out_of_band(world, client);
        Ok(events)
    }

    /// The out-of-band packets sent to the slot's client, read by it (QW-21.10, QW-21.14).
    fn read_out_of_band(self, world: &mut World, client: &mut Client) -> Vec<Event> {
        let (address, _) = world.local_address(self.0);
        let mut events = Vec::new();
        for (from, packet) in world.take_connectionless(address) {
            events.extend(client.connectionless_packet(from, &packet));
        }
        events
    }

    /// The out-of-band packets the slot's client sent, carried from its address (QW-21.14).
    fn send_out_of_band(self, world: &mut World, client: &mut Client) {
        let (address, _) = world.local_address(self.0);
        for (to, packet) in client.take_sent_out_of_band() {
            world.send_datagram(address, to, packet);
        }
    }

    /// The slot's QuakeWorld client connects as id's does, `CL_BeginServerConnect`: it asks
    /// for a challenge, sends `connect` with it, and on `S2C_CONNECTION` writes `new` on its
    /// new link (QW-21.16). The server reads each
    /// packet as it is sent, as the level loads. What the client printed.
    ///
    /// # Errors
    ///
    /// [`Error::Load`] when the client is not QuakeWorld's, or when `ClientConnect` or another
    /// function the packets run fails.
    pub(crate) fn handshake(
        self,
        world: &mut World,
        progs: &Progs<'_>,
        client: &mut Client,
    ) -> Result<Vec<Event>, Error> {
        let load = |error: &dyn core::error::Error| Error::Load(error.to_string());
        let mut events = client
            .begin_server_connect(NetAdr::SERVER, world.local_userinfo(self.0))
            .map_err(|error| load(&error))?;
        // `getchallenge`, then `connect`.
        for _ in 0..HANDSHAKE_STEPS {
            self.send_out_of_band(world, client);
            world
                .read_out_of_band(progs)
                .map_err(|error| load(&error))?;
            events.extend(self.read_out_of_band(world, client));
        }
        Ok(events)
    }

    /// The packets the slot was sent since the last call, oldest first (NET-1.6).
    pub(crate) fn receive(self, world: &mut World) -> Vec<Vec<u8>> {
        world.take_messages(self.0).packets
    }

    /// Sends the string commands the client's messages asked for (QW-14.2): QuakeWorld's
    /// signon answers, on the slot's reliable message for the next frame; and adds the text the
    /// server stuffed into the client to the client's console, as id's Quake and QuakeWorld
    /// clients both do (CLIENT-1.8, QW-15.10).
    pub(crate) fn answer(self, world: &mut World, events: &[Event]) {
        // QW-14.10: a QuakeWorld client sends its answers itself.
        let answers_itself = match world.game() {
            GameKind::QuakeWorld => true,
            GameKind::Quake | GameKind::Hexen2 => false,
        };
        for event in events {
            match event {
                Event::ServerCommand(_) if answers_itself => {}
                Event::ServerCommand(text) => world.client_command(self.0, text),
                Event::StuffText(text) => world.stuff_text(self.0, text),
                _ => {}
            }
        }
    }

    /// Drops what every slot was sent since the last call: a frame stopped part way never
    /// reaches a client, since it replays from before it (WORLD-9.2).
    pub(crate) fn discard_all(world: &mut World) {
        for id in world.maxplayers().ids() {
            drop(world.take_messages(id));
        }
    }
}

/// A local player after the first: its place among the local players, the first being 1, and
/// its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LocalPlayer {
    /// Its number: player 2 is the first after the first.
    pub(crate) number: u8,
    /// Its connection to its slot.
    pub(crate) loopback: Loopback,
}

impl LocalPlayer {
    /// `name "player<n>"`, the name it sends as it joins (NET-7.13).
    pub(crate) fn name_line(self) -> String {
        format!("name \"player{}\"\n", self.number)
    }
}

/// Why a local player did not join.
#[derive(Debug)]
pub(crate) enum SeatError {
    /// The progs did not read.
    Progs(String),
    /// Its `ClientConnect` or `PutClientInServer` stopped with a run error.
    Spawn(WorldError),
}

impl core::fmt::Display for SeatError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Progs(why) => write!(f, "the progs did not read: {why}"),
            Self::Spawn(error) => write!(f, "{error}"),
        }
    }
}

/// The models of a local player after the first, whose client has no program.
struct SeatModels<'m>(&'m mut dyn Models);

impl Models for SeatModels<'_> {
    fn describe(&mut self, name: &str) -> Option<ModelInfo> {
        self.0.describe(name)
    }

    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.load(name)
    }

    fn leafs(&mut self, world: &str) -> Option<LeafTree> {
        self.0.leafs(world)
    }
}

/// A local player after the first, and the client that reads its slot's messages: a new one on
/// each level, which reads the serverinfo and the signon its slot was sent first.
#[derive(Clone)]
pub(crate) struct Seat {
    player: LocalPlayer,
    client: Client,
}

impl Seat {
    /// A client for `player` of the server `first` plays on, which has read nothing yet.
    pub(crate) fn new(player: LocalPlayer, first: &Client) -> Self {
        Self {
            player,
            client: first.for_same_server(),
        }
    }

    /// The seat on a level that kept its client (QW-22.4): the same client, which signs on
    /// again, sending the new map's `checksum2`, which `first`, the level's first client, has.
    pub(crate) fn keep(&mut self, first: &Client) {
        if let Some(check) = match first.game_state() {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .map(QuakeWorld::map_check)
        {
            self.client.set_map_check(check);
        }
    }

    /// The client's frame of `frametime` seconds: it reads what its slot was sent; the events
    /// the messages raised.
    ///
    /// # Errors
    ///
    /// A message the client could not read.
    pub(crate) fn read(
        &mut self,
        world: &mut World,
        (frametime, seconds): (f32, f64),
        (models, rand): (&mut dyn Models, &mut dyn Random),
    ) -> Result<Vec<Event>, qs_client::ParseError> {
        // CSM-33.7: the program is the first player's.
        let models: &mut dyn Models = &mut SeatModels(models);
        // RRE-5.2: a centre print among the messages is kept as `scr_usekfont` says now.
        let id = self.player.loopback.id();
        self.client
            .set_center_wrap(HostSettings::center_wrap(|name| world.setting_of(id, name)));
        let events = if match self.client.game_state() {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        } {
            self.player
                .loopback
                .exchange(world, &mut self.client, seconds, (models, rand))?
        } else {
            // VIEW-7.11: `Host_ServerFrame` takes its counts before `CL_ReadFromServer`.
            self.client.record_server(world.server_counts());
            let packets = self.player.loopback.receive(world);
            self.client.frame(frametime, &packets, models, rand)?
        };
        self.player.loopback.answer(world, &events);
        Ok(events)
    }

    /// Its player.
    pub(crate) const fn player(&self) -> LocalPlayer {
        self.player
    }

    /// Its client.
    #[cfg(test)]
    pub(crate) const fn client(&self) -> &Client {
        &self.client
    }

    /// Its client, to steer and to draw.
    pub(crate) const fn client_mut(&mut self) -> &mut Client {
        &mut self.client
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use qs_client::Event;

    use super::Loopback;
    use crate::game::tests::game_with;

    /// The host's frame, a 72nd of a second.
    const FRAME: f64 = 1.0 / 72.0;

    // spec NET-7.3: what the client sends goes to its slot byte for byte, a name's high bytes
    // included
    #[test]
    fn a_command_reaches_the_server_byte_for_byte() {
        let (mut game, _session) = game_with("");
        let name = b"A\xe4sh".to_vec();
        let mut command = b"name ".to_vec();
        command.extend_from_slice(&name);
        Loopback::FIRST.answer(game.world_mut(), &[Event::ServerCommand(command)]);
        game.frame(FRAME);
        let named = game.world().client_name(Loopback::FIRST.0).unwrap();
        assert_eq!(named, name);
    }
}
