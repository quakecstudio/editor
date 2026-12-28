// SPDX-License-Identifier: GPL-3.0-or-later

//! The bots (BOT-1, `docs/spec/bots.md`). To the server a bot is a client with no connection, so
//! the game's own player code runs it. This module adds and removes bots; `qs-bots` decides what
//! each one does, reads the level through [`World::bodies`], and sends its moves with
//! [`World::set_command`].

use qc_progs::{Game, Progs};

use super::{Signon, Skill, World, WorldError};
use crate::clients::{ADDBOT_NO_ROOM, ClientId, SlotKind};
use crate::collision::Collision;
use crate::user_commands::{ClientStage, Words, atoi};

/// The names `addbot` gives a bot that is not named, the first not taken (BOT-1.3).
pub const BOT_NAMES: [&str; 16] = [
    "Ash", "Birch", "Cedar", "Dune", "Ember", "Flint", "Gale", "Heron", "Iron", "Jade", "Kestrel",
    "Lumen", "Moss", "Nettle", "Onyx", "Pike",
];

/// The shirt and pants colours of each slot's bot, 0 to 13 as `color` takes them (BOT-1.3).
const BOT_COLOURS: [(i32, i32); 16] = [
    (4, 4),
    (13, 13),
    (12, 12),
    (3, 3),
    (6, 6),
    (10, 10),
    (2, 2),
    (11, 11),
    (9, 9),
    (5, 5),
    (7, 7),
    (8, 8),
    (1, 1),
    (0, 0),
    (4, 13),
    (12, 3),
];

/// The longest name a client has, `name`'s 15 bytes (PHYS-13.4).
const NAME_LENGTH: usize = 15;

/// A bot that came or went, for the host to give its mind to or take it from (BOT-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotChange {
    /// A bot entered the game in slot `id`, at `skill`.
    Joined {
        /// Its slot.
        id: ClientId,
        /// How well it plays.
        skill: Skill,
    },
    /// The bot of slot `id` was dropped.
    Left(ClientId),
}

impl World {
    /// `addbot`'s bot (BOT-1.2): the first slot not active connected as a bot the host drives,
    /// named `name` or the first of [`BOT_NAMES`] no active slot has (BOT-1.3), its colours its
    /// slot's, then brought in as a local client is: `name` and `color`, `prespawn`, `spawn`
    /// and `begin`, so the mod's `ClientConnect` and `PutClientInServer` make its player.
    /// Returns its slot, `None` when every slot is active.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn add_bot(
        &mut self,
        progs: &Progs<'_>,
        skill: Skill,
        name: Option<&[u8]>,
    ) -> Result<Option<ClientId>, WorldError> {
        let Some(id) = self.server.clients.free() else {
            return Ok(None);
        };
        self.bring_in_bot(progs, id, skill, name).map(|()| Some(id))
    }

    /// A bot the last level had in slot `id` brought into this level in that slot, so it
    /// carries what it carried (BOT-1.7): as [`World::add_bot`], `false` when the slot is
    /// active. A QuakeWorld bot is still in its slot, which the server kept, and signs on
    /// again (QW-22.8).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn rejoin_bot(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        skill: Skill,
        name: &[u8],
    ) -> Result<bool, WorldError> {
        let slot = self.server.clients.get(id);
        match self.game() {
            Game::QuakeWorld
                if slot.is_some_and(|slot| slot.is_active() && slot.kind == SlotKind::HostBot) =>
            {
                self.bot_reconnect_quakeworld(id);
                self.bot_changes.push(BotChange::Joined { id, skill });
                return Ok(true);
            }
            Game::QuakeWorld | Game::Quake | Game::Hexen2 => {}
        }
        if !slot.is_some_and(|slot| !slot.is_active()) {
            return Ok(false);
        }
        self.bring_in_bot(progs, id, skill, Some(name))
            .map(|()| true)
    }

    /// Slot `id`, not active, connected as a bot the host drives and brought in (BOT-1.2).
    fn bring_in_bot(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        skill: Skill,
        name: Option<&[u8]>,
    ) -> Result<(), WorldError> {
        let name = self.bot_name(name);
        let (top, bottom) = BOT_COLOURS.get(id.slot()).copied().unwrap_or_default();
        match self.game() {
            Game::QuakeWorld => {
                if self.bring_in_bot_quakeworld(progs, id, &name, (top, bottom))? {
                    self.bot_changes.push(BotChange::Joined { id, skill });
                }
                return Ok(());
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.signon_connect(progs, id, SlotKind::HostBot)?;
        let mut named = b"name \"".to_vec();
        named.extend_from_slice(&name);
        named.extend_from_slice(b"\"\n");
        let mut sent = vec![named];
        // BOT-10.1: a Hexen II bot sends its class between the two, as a client does.
        match self.game() {
            Game::Hexen2 => {
                let class = self.class_in_turn(id).number();
                sent.push(format!("playerclass {class}\n").into_bytes());
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        sent.push(format!("color {top} {bottom}\n").into_bytes());
        for text in sent {
            self.call(progs)
                .client_command(id.edict(), &text, ClientStage::Connecting)
                .map_err(WorldError::Frame)?;
        }
        for stage in [Signon::Prespawn, Signon::Spawn, Signon::Begin] {
            self.signon(progs, id, stage)?;
            // PHYS-10.8: the spawn stage's frame ends with `SV_UpdateToReliableMessages`.
            if stage == Signon::Spawn {
                self.call(progs).update_to_reliable_messages();
            }
        }
        self.bot_changes.push(BotChange::Joined { id, skill });
        Ok(())
    }

    /// `removebot`'s bot (BOT-1.2): the active bot the host drives named `name`, ASCII case
    /// apart, or with no name the one in the highest slot, dropped as `SV_DropClient` drops a
    /// client (NET-7.9). Returns its slot, `None` when there is no such bot.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when its `ClientDisconnect` fails.
    pub fn remove_bot(
        &mut self,
        progs: &Progs<'_>,
        name: Option<&[u8]>,
    ) -> Result<Option<ClientId>, WorldError> {
        let found = self
            .server
            .clients
            .iter()
            .filter(|(_, slot)| slot.is_active() && slot.kind == SlotKind::HostBot)
            .filter(|(_, slot)| name.is_none_or(|name| slot.name.eq_ignore_ascii_case(name)))
            .map(|(id, _)| id)
            .last();
        let Some(id) = found else {
            return Ok(None);
        };
        self.disconnect(progs, id)?;
        self.bot_changes.push(BotChange::Left(id));
        Ok(Some(id))
    }

    /// The bots that came and went since the last call, in order (BOT-1.5).
    pub fn take_bot_changes(&mut self) -> Vec<BotChange> {
        core::mem::take(&mut self.bot_changes)
    }

    /// Each active slot the host drives, first to last.
    #[must_use]
    pub fn host_bots(&self) -> Vec<ClientId> {
        self.server
            .clients
            .iter()
            .filter(|(_, slot)| slot.is_active() && slot.kind == SlotKind::HostBot)
            .map(|(id, _)| id)
            .collect()
    }

    /// The text `centerprint` last showed the bot in slot `id`, once: `None` when it has been
    /// shown none since this was last asked (BOT-1.9).
    pub fn take_centre_print(&mut self, id: ClientId) -> Option<Vec<u8>> {
        let slot = self.server.clients.get_mut(id)?;
        slot.centre.take()
    }

    /// Slot `id`'s name, `None` for a slot not active.
    #[must_use]
    pub fn client_name(&self, id: ClientId) -> Option<Vec<u8>> {
        self.server
            .clients
            .get(id)
            .filter(|slot| slot.is_active())
            .map(|slot| slot.name.clone())
    }

    /// What joins slot `id`, `None` for a slot not active.
    #[must_use]
    pub fn slot_kind(&self, id: ClientId) -> Option<SlotKind> {
        self.server
            .clients
            .get(id)
            .filter(|slot| slot.is_active())
            .map(|slot| slot.kind)
    }

    /// The shapes of the level's brush models and what is linked in it.
    #[must_use]
    pub const fn collision(&self) -> &Collision {
        &self.server.collision
    }

    /// The name a new bot is given (BOT-1.3): `name` with its quotes and control bytes left
    /// out, cut to 15 bytes; with none, or one that is left empty, the first of [`BOT_NAMES`]
    /// no active slot has, ASCII case apart, else `bot` and its slot's number from 1.
    fn bot_name(&self, name: Option<&[u8]>) -> Vec<u8> {
        let given: Vec<u8> = name
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|&c| c != b'"' && c >= b' ')
            .take(NAME_LENGTH)
            .collect();
        if !given.is_empty() {
            return given;
        }
        let clients = &self.server.clients;
        let taken = |name: &str| {
            clients.iter().any(|(_, slot)| {
                slot.is_active() && slot.name.eq_ignore_ascii_case(name.as_bytes())
            })
        };
        if let Some(free) = BOT_NAMES.iter().find(|name| !taken(name)) {
            return free.as_bytes().to_vec();
        }
        let next = clients.free().map_or(0, |id| id.slot().saturating_add(1));
        format!("bot{next}").into_bytes()
    }

    /// The console's `addbot [skill] [name]` (BOT-1.2): a first argument of digits alone is the
    /// skill, `atoi` of it kept to 0 to 3, and the next the name; any other first argument is
    /// the name. With no skill the bot plays at the `skill` setting.
    pub(crate) fn addbot_command(&mut self, progs: &Progs<'_>, words: &Words) {
        let first = words.argv.get(1);
        let skill_given = first.is_some_and(|w| !w.is_empty() && w.iter().all(u8::is_ascii_digit));
        let (skill, name) = if skill_given {
            let level = first.map_or(0, |w| atoi(w));
            (
                Skill::from_setting(f32::from(i16::try_from(level).unwrap_or(i16::MAX))),
                words.argv.get(2),
            )
        } else {
            let setting = self.setting("skill").unwrap_or(0.0);
            (Skill::from_setting(setting), first)
        };
        match self.add_bot(progs, skill, name.map(Vec::as_slice)) {
            Ok(Some(_)) => {}
            Ok(None) => {
                let max = self.maxplayers().get();
                self.print_line(format!("{ADDBOT_NO_ROOM} ({max} max)\n"));
            }
            Err(error) => self.print_line(format!("{error}\n")),
        }
    }

    /// The console's `removebot [name]` (BOT-1.2).
    pub(crate) fn removebot_command(&mut self, progs: &Progs<'_>, words: &Words) {
        let name = words.argv.get(1).map(Vec::as_slice);
        match self.remove_bot(progs, name) {
            Ok(Some(_)) => {}
            Ok(None) => match name {
                Some(name) => {
                    let mut line = b"removebot: no bot named ".to_vec();
                    line.extend_from_slice(name);
                    line.push(b'\n');
                    self.print_line(line);
                }
                None => self.print_line("removebot: no bots\n"),
            },
            Err(error) => self.print_line(format!("{error}\n")),
        }
    }

    /// `Con_Printf` of a line to the host's console.
    fn print_line(&mut self, text: impl AsRef<[u8]>) {
        self.server.console_out.extend_from_slice(text.as_ref());
    }
}
