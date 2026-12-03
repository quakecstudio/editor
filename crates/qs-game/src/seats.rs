// SPDX-License-Identifier: GPL-3.0-or-later

//! The local players (ADR-0031, L-86): each a client joined to its server slot through a
//! loopback connection in the host's process, as id's `net_loop.c` joins its one local client
//! (NET-7.3), so a network connection could later join a slot beside them with no change to
//! the server. The first player is the window's or the Game tab's; the game keeps each other
//! one, by its number and slot, from level to level (NET-7.13), and the window gives each a
//! seat: a client of its own that reads only what its slot was sent.

use qc_progs::{Game, Progs};
use qs_client::{Client, Event, Models, Random};
use qs_sim::{ClientId, UserCmd, World, WorldError};

use crate::settings::HostSettings;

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
        Ok(world.connect(progs)?.map(Self))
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
        Ok(world.connect_in(progs, self.0)?.then_some(self))
    }

    /// The slot it joins.
    pub(crate) const fn id(self) -> ClientId {
        self.0
    }

    /// The move for the slot's next frame (PHYS-9.6).
    pub(crate) fn send(self, world: &mut World, cmd: UserCmd) {
        world.set_command(self.0, cmd);
    }

    /// The packets the slot was sent since the last call, oldest first (NET-1.6).
    pub(crate) fn receive(self, world: &mut World) -> Vec<Vec<u8>> {
        world.take_messages(self.0).packets
    }

    /// Sends the string commands the client's messages asked for (QW-14.2): QuakeWorld's
    /// signon answers, on the slot's reliable message for the next frame; and adds the text a
    /// QuakeWorld server stuffed into the client to the client's console (QW-15.10).
    pub(crate) fn answer(self, world: &mut World, events: &[Event]) {
        for event in events {
            match event {
                Event::ServerCommand(text) => world.client_command(self.0, text),
                Event::StuffText(text) if world.game() == Game::QuakeWorld => {
                    world.stuff_text(self.0, text);
                }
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

/// A local player after the first, and the client that reads its slot's messages: a new one on
/// each level, which reads the serverinfo and the signon its slot was sent first.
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

    /// The client's frame of `frametime` seconds: it reads what its slot was sent; the events
    /// the messages raised.
    ///
    /// # Errors
    ///
    /// A message the client could not read.
    pub(crate) fn read(
        &mut self,
        world: &mut World,
        frametime: f32,
        (models, rand): (&mut dyn Models, &mut dyn Random),
    ) -> Result<Vec<Event>, qs_client::ParseError> {
        let packets = self.player.loopback.receive(world);
        // RRE-5.2: a centre print among the messages is kept as `scr_usekfont` says now.
        self.client
            .set_center_wrap(HostSettings::center_wrap(|name| world.setting(name)));
        let events = self.client.frame(frametime, &packets, models, rand)?;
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
