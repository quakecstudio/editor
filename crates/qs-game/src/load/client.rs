// SPDX-License-Identifier: GPL-3.0-or-later

//! Making the first player's client, and reading what the server sent as the client connected.

use std::rc::Rc;

use qs_client::{Client, DemoRecorder, Event, GameState, MissionPacks};
use qs_sim::client_program::Playback;
use qs_sim::{ClientId, World};
use qs_vfs::{StdFs, Vfs};

use super::files::GameFiles;
use super::server::StartedServer;
use crate::Error;
use crate::args::Args;
use crate::rand::Rand;
use crate::rsshot::DiskFiles;
use crate::seats::Loopback;
use crate::settings::HostSettings;

/// Whose client plays a level: a new one, connected as the level loaded, or the last level's,
/// which a QuakeWorld server kept connected and which signs on again itself (QW-22.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClientLink {
    /// The level's own client, connected as it loaded.
    Connected,
    /// The last level's clients, the first player's and each seat's, go on.
    Kept,
}

impl ClientLink {
    /// Whose client plays the level of `world`, just made: the last level's when it is still in
    /// its slot (QW-22.4).
    pub(super) fn of(world: &World) -> Self {
        match world.game() {
            qc_progs::Game::QuakeWorld if world.is_client_active(ClientId::FIRST) => Self::Kept,
            qc_progs::Game::Quake | qc_progs::Game::QuakeWorld | qc_progs::Game::Hexen2 => {
                Self::Connected
            }
        }
    }
}

impl Args {
    /// The first player's client, for the edition of the game `search_path` holds.
    /// `map_checksum2` is what a QuakeWorld client sends to show that its map is the server's
    /// (QW-13.8).
    pub(super) fn new_client(&self, search_path: &Vfs<StdFs>, map_checksum2: u32) -> Client {
        let packs = MissionPacks::for_game_dirs(search_path.game_names());
        match self.definition {
            qc_progs::Game::QuakeWorld => {
                // QW-21.1: the first local client's qport, as the world connected it.
                let mut client =
                    Client::quake_world(packs, map_checksum2, qs_sim::NetAdr::local_client(0).1);
                // QW-24.6: its downloads, on the disk under `com_basedir`.
                client.set_files(
                    qs_sim::Files::new(Rc::new(DiskFiles)),
                    &self.base_dir_name(),
                );
                client
            }
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => match search_path.edition() {
                // H2-18: Hexen II's client, reading protocol 19 with its edition's intermissions.
                qs_vfs::GameEdition::Hexen2 {
                    edition,
                    mission_pack,
                } => Client::hexen2(edition, mission_pack),
                qs_vfs::GameEdition::Quake(_) => Client::new(packs),
            },
        }
    }
}

impl StartedServer {
    /// Connects `client` to this server and reads the first messages it sent: its version line, the
    /// level's name, the models and the sounds. `recorder` keeps them for a demo (CLIENT-10.2).
    /// Answers with what the messages ask to be printed and played.
    pub(super) fn connect(
        &mut self,
        client: &mut Client,
        recorder: Option<&mut DemoRecorder>,
        (files, rand): (&mut GameFiles, &mut Rand),
    ) -> Result<Vec<Event>, Error> {
        let link = self.client_link;
        // RRE-5.2: a centre print among the first messages is kept as `scr_usekfont` says.
        client.set_center_wrap(HostSettings::center_wrap(|name| {
            self.game.world().setting(name)
        }));
        let is_quake_world = match client.game_state() {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        };
        // QW-21.16: a QuakeWorld client made for this level connects by id's handshake.
        let mut events = Vec::new();
        if is_quake_world && self.is_entered && link == ClientLink::Connected {
            events = self
                .game
                .with_progs(|game, progs| {
                    Loopback::FIRST.handshake(game.world_mut(), progs, client)
                })
                .map_err(|e| Error::Load(e.message))??;
        }
        if let Some(program) = &mut files.program {
            program.begin(self.game.world(), client, Playback::Live);
        }
        let world = self.game.world_mut();
        let first = read_first_messages(client, link, world, recorder, (files, rand))?;
        if let Some(program) = &mut files.program {
            program.end(&mut self.game);
        }
        events.extend(first);
        Loopback::FIRST.answer(self.game.world_mut(), &events);
        Ok(events)
    }
}

/// What `events` print on the console.
pub(super) fn printed_text(events: &[Event]) -> Vec<Vec<u8>> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Print(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// Reads the first messages the server sent. A client kept from the last level reads none here
/// (QW-22.4).
fn read_first_messages(
    client: &mut Client,
    link: ClientLink,
    world: &mut World,
    recorder: Option<&mut DemoRecorder>,
    (files, rand): (&mut GameFiles, &mut Rand),
) -> Result<Vec<Event>, Error> {
    let is_quake_world = match client.game_state() {
        GameState::QuakeWorld(_) => true,
        GameState::Quake | GameState::Hexen2(_) => false,
    };
    match recorder {
        // QW-22.4: the kept client reads its slot's packets, and this one none.
        _ if link == ClientLink::Kept => Ok(Vec::new()),
        _ if is_quake_world => Loopback::FIRST.exchange(world, client, 0.0, (files, rand)),
        Some(recorder) => {
            let packets = Loopback::FIRST.receive(world);
            // The messages kept for a recording started later are this connection's.
            recorder.clear_signons();
            client.frame_recorded(0.0, &packets, recorder, files, rand)
        }
        None => {
            let packets = Loopback::FIRST.receive(world);
            client.frame(0.0, &packets, files, rand)
        }
    }
    .map_err(|e| Error::Load(format!("client: {e}")))
}
