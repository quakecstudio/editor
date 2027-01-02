// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_bprint, PF_sprint, PF_isbackbuffered, PF_centerprint_Internal, PF_centerprint, PF_stuffcmd_Internal, PF_stuffcmd, PF_stuffcmdflags, PF_conprint, PF_centerprint_qex, PF_sprint_qex, PF_bprint_qex, SV_Prompt_Input, SV_Prompt_Resend, SV_Prompt_Clear, PF_prompt_qex, PF_promptchoice_qex
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_PrintToClient, SV_ClientPrintf, SV_BroadcastPrint, SV_BroadcastPrintf, SV_StuffcmdToClient, SV_StuffcmdToClient_Unreliable, SV_WriteCenterPrint

//! What a program tells its players, asks them, and has their consoles run (FTEBI-25).

use qc_builtins::fte::{FteError, Function};
use qc_builtins::info::InfoTable;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};

use super::Delivery;
use super::format::reformat;
use crate::builtins::{PARM0, PARM1, PARM2};
use crate::clients::{ClientId, ClientSlot, SlotKind};
use crate::messages::PRINT_HIGH;
use crate::protocol::{SVC_CENTERPRINT, SVC_PRINT, SVC_STUFFTEXT};
use crate::server::ServerCall;
use crate::user_commands::atoi;

/// The most bytes of a print, `sizeof(string)-2`.
const LONGEST_PRINT: usize = 1022;
/// `STUFFCMD_DEMOONLY`, `STUFFCMD_BROADCAST` and `STUFFCMD_UNRELIABLE`.
const DEMO_ONLY: i32 = 1 << 1;
const BROADCAST: i32 = 1 << 2;
const UNRELIABLE: i32 = 1 << 3;
/// A move at least this fast is a key of the prompt.
const PROMPT_KEY: f32 = 100.0;
/// How many choices of a prompt are shown.
const SHOWN: usize = 3;

/// What a spectator is told of what the player it follows is told: a bit of `sv_specprint`.
#[derive(Clone, Copy, Debug)]
enum Overheard {
    CentrePrint,
    Print,
    Command,
}

impl Overheard {
    const fn bit(self) -> i32 {
        match self {
            Self::CentrePrint => 1,
            Self::Print => 1 << 1,
            Self::Command => 1 << 2,
        }
    }
}

/// How the parameters of a builtin make one text.
#[derive(Clone, Copy, Debug)]
enum Wording {
    /// One after another.
    Joined,
    /// The rerelease's: a format, then what goes in it (FTEBI-25.8).
    Formatted,
}

/// One thing that a player may choose.
#[derive(Clone, Debug, PartialEq)]
struct Choice {
    text: Vec<u8>,
    impulse: i32,
}

/// `client->prompt`: a question on a player's screen.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Prompt {
    header: Vec<u8>,
    choices: Vec<Choice>,
    selected: usize,
    /// The time on the host's clock from which it is shown again.
    next_send: f64,
}

/// `prompt.oldmove`: how fast a player's last command asked it to go.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct LastMove {
    forward: f32,
    side: f32,
}

/// Whether a command of a player still moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveUse {
    Moves,
    /// It answers the question that the player is asked (FTEBI-25.12).
    Answers,
}

impl Prompt {
    /// The question and the choices about the one that is chosen (FTEBI-25.11), each text given by
    /// `translated`.
    fn shown<'t>(&'t self, translated: impl Fn(&'t [u8]) -> &'t [u8]) -> Vec<u8> {
        if self.choices.is_empty() {
            return self.header.clone();
        }
        let near = |n: usize| {
            let choice = self.selected.saturating_add(n).checked_sub(1);
            let choice = choice.and_then(|choice| self.choices.get(choice));
            choice.map_or(b" ".as_slice(), |choice| translated(&choice.text))
        };
        let [before, chosen, after]: [&[u8]; SHOWN] = core::array::from_fn(near);
        [
            translated(&self.header),
            b"\n",
            before,
            b"\n^a[[ ",
            chosen,
            b" ]]^a\n",
            after,
        ]
        .concat()
    }
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one that tells the players something.
    pub(super) fn text_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Bprint => self.fte_bprint(Wording::Joined),
            Function::BprintQex => self.fte_bprint(Wording::Formatted),
            Function::Sprint => self.fte_sprint(Wording::Joined),
            Function::SprintQex => self.fte_sprint(Wording::Formatted),
            Function::Centerprint => self.fte_centerprint(Wording::Joined),
            Function::CenterprintQex => self.fte_centerprint(Wording::Formatted),
            Function::Isbackbuffered => self.isbackbuffered(),
            Function::Stuffcmd => self.fte_stuffcmd(),
            Function::Stuffcmdflags => self.stuffcmdflags(),
            Function::Conprint => self.conprint(),
            Function::PromptQex => self.prompt(),
            Function::PromptchoiceQex => self.promptchoice(),
            _ => return None,
        })
    }

    /// The text that the parameters from `first` on make.
    fn worded(&mut self, wording: Wording, first: u16) -> Result<Vec<u8>, RunError> {
        match wording {
            Wording::Joined => self.parm_texts(first),
            Wording::Formatted => {
                let argc = u16::try_from(self.argc()).unwrap_or(u16::MAX);
                let texts: Vec<Vec<u8>> = (first..argc).map(|n| self.parm_text(n)).collect();
                let localization = &self.server.builtins.engine().localization;
                Ok(reformat(localization, &texts))
            }
        }
    }

    /// The level that parameter `n` is in a QuakeWorld program, and the first parameter of the text.
    /// No other program gives a level (FTEBI-25.1).
    fn level_at(&self, n: u16) -> (i32, u16) {
        match self.game() {
            Game::QuakeWorld => (float_to_int(self.vm.parm_float(n)), n.saturating_add(1)),
            Game::Quake | Game::Hexen2 => (PRINT_HIGH, n),
        }
    }

    /// `PF_bprint`, `PF_bprint_qex` and `SV_BroadcastPrintf` (FTEBI-25.2).
    fn fte_bprint(&mut self, wording: Wording) -> Result<(), RunError> {
        let (level, first) = self.level_at(PARM0);
        let mut text = self.worded(wording, first)?;
        text.truncate(LONGEST_PRINT);
        self.print_to_all(level, &text)
    }

    /// `SV_BroadcastPrintf`.
    pub(crate) fn print_to_all(&mut self, level: i32, text: &[u8]) -> Result<(), RunError> {
        match self.game() {
            Game::QuakeWorld => self.server.console_out.extend_from_slice(text),
            // The player's own console prints its copy (BRIDGE-3.7).
            Game::Quake | Game::Hexen2 => {}
        }
        for id in self.server.clients.max().ids() {
            let slot = self.server.clients.get(id);
            if slot.is_some_and(ClientSlot::is_in_use) && self.server.fte.connecting != Some(id) {
                self.print_to(id, level, text)?;
            }
        }
        Ok(())
    }

    /// `PF_sprint` and `PF_sprint_qex` (FTEBI-25.3): to a client, and to the spectators that follow
    /// it.
    fn fte_sprint(&mut self, wording: Wording) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let (level, first) = self.level_at(PARM1);
        let text = self.worded(wording, first)?;
        let Some(id) = self.client_of(n) else {
            return self.con_printf(b"tried to sprint to a non-client\n");
        };
        let cut = text.get(..LONGEST_PRINT).unwrap_or(&text);
        self.print_to(id, level, cut)?;
        for follower in self.overhearing(id, Overheard::Print) {
            self.print_to(follower, level, &text)?;
        }
        Ok(())
    }

    /// `SV_PrintToClient`, for a print that is not below the level that client `id` wants. A bot is
    /// sent nothing.
    pub(crate) fn print_to(
        &mut self,
        id: ClientId,
        level: i32,
        text: &[u8],
    ) -> Result<(), RunError> {
        let slot = self.server.clients.get(id);
        let reads = |slot: &ClientSlot| {
            slot.kind == SlotKind::Local && slot.message_level().is_none_or(|least| level >= least)
        };
        if !slot.is_some_and(reads) {
            return Ok(());
        }
        let game = self.game();
        let message = self.message_of(|message| {
            message.write_byte(SVC_PRINT);
            match game {
                Game::QuakeWorld => message.write_byte(level),
                Game::Quake | Game::Hexen2 => {}
            }
            message.write_string(text);
        });
        self.send(id, Delivery::Reliable, &message)
    }

    /// The spectators that follow client `id` and are told what it is told (FTEBI-25.4).
    fn overhearing(&self, id: ClientId, what: Overheard) -> Vec<ClientId> {
        let engine = self.server.builtins.engine();
        let allowed = float_to_int(engine.cvars.value("sv_specprint").unwrap_or(0.0));
        if allowed & what.bit() == 0 {
            return Vec::new();
        }
        let hears = |other: &ClientId| {
            let slot = self.server.clients.get(*other);
            let own = self.info_text(InfoTable::User(other.info_slot()), b"sp");
            slot.and_then(ClientSlot::followed) == Some(id)
                && self.is_playing(*other)
                && (own.is_empty() || atoi(&own) & what.bit() != 0)
        };
        self.server.clients.max().ids().filter(hears).collect()
    }

    /// `PF_centerprint_Internal` (FTEBI-25.5): the text waits for the end of the frame.
    fn fte_centerprint(&mut self, wording: Wording) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let text = self.worded(wording, PARM1)?;
        let Some(id) = self.client_of(n) else {
            return self.con_printf(b"tried to centerprint to a non-client\n");
        };
        for follower in self.overhearing(id, Overheard::CentrePrint) {
            if let Some(slot) = self.server.clients.get_mut(follower) {
                slot.fte.centerprint = Some(text.clone());
            }
        }
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.show_bot(&text);
            slot.fte.centerprint = Some(text);
        }
        Ok(())
    }

    /// Sends each client the text for the middle of its screen. One that does not play yet, or that
    /// has messages waiting for room, is sent it in a later frame (FTEBI-25.5).
    pub(in crate::messages) fn tell_centres(&mut self) -> Result<(), RunError> {
        self.show_prompts();
        for id in self.server.clients.max().ids() {
            if !self.is_playing(id) || self.is_backed_up(id) {
                continue;
            }
            let slot = self.server.clients.get_mut(id);
            let Some(text) = slot.and_then(|slot| slot.fte.centerprint.take()) else {
                continue;
            };
            let message = self.message_of(|message| {
                message.write_byte(SVC_CENTERPRINT);
                message.write_string(&text);
            });
            self.send(id, Delivery::Reliable, &message)?;
        }
        Ok(())
    }

    /// `PF_isbackbuffered` (FTEBI-25.7).
    fn isbackbuffered(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let Some(id) = self.client_of(n) else {
            return self.con_printf(b"PF_isbackbuffered: Not a client\n");
        };
        self.set_return(if self.is_backed_up(id) { 1.0 } else { 0.0 })
    }

    /// `PF_stuffcmd` (FTEBI-25.6).
    fn fte_stuffcmd(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let text = self.parm_texts(PARM1)?;
        self.stuff_command(n, &text, 0)
    }

    /// `PF_stuffcmdflags` (FTEBI-25.6).
    fn stuffcmdflags(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let flags = float_to_int(self.vm.parm_float(PARM1));
        let text = self.parm_texts(PARM2)?;
        self.stuff_command(n, &text, flags)
    }

    /// `PF_stuffcmd_Internal`.
    fn stuff_command(&mut self, n: usize, text: &[u8], flags: i32) -> Result<(), RunError> {
        if flags & DEMO_ONLY != 0 {
            return Ok(());
        }
        let delivery = if flags & UNRELIABLE == 0 {
            Delivery::Reliable
        } else {
            Delivery::Datagram
        };
        if flags & BROADCAST != 0 {
            for id in self.server.clients.max().ids() {
                if self.is_playing(id) {
                    self.stuff(id, delivery, text)?;
                }
            }
            return Ok(());
        }
        let Some(id) = self.client_of(n) else {
            return Ok(());
        };
        if text == b"disconnect\n" {
            // Every client that is not a bot is in this process, and FTE does not drop one so.
            return Ok(());
        }
        self.stuff(id, delivery, text)?;
        for follower in self.overhearing(id, Overheard::Command) {
            self.stuff(follower, delivery, text)?;
        }
        Ok(())
    }

    /// `SV_StuffcmdToClient`, and `SV_StuffcmdToClient_Unreliable` for a command that may be lost.
    fn stuff(&mut self, id: ClientId, delivery: Delivery, text: &[u8]) -> Result<(), RunError> {
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        if slot.kind != SlotKind::Local {
            slot.stuff_bot(text);
            return Ok(());
        }
        let message = self.message_of(|message| {
            message.write_byte(SVC_STUFFTEXT);
            message.write_string(text);
        });
        self.send(id, delivery, &message)
    }

    /// `PF_conprint` (FTEBI-25.9): on the server's own console, whatever a client's command
    /// redirects.
    fn conprint(&mut self) -> Result<(), RunError> {
        let text = self.parm_texts(PARM0)?;
        self.server.console_out.extend_from_slice(&text);
        Ok(())
    }

    /// The client that the first parameter of a prompt's builtin is.
    fn asked(&mut self) -> Result<Option<ClientId>, RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let id = self.client_of(n);
        if id.is_none() {
            self.refuse(FteError::Refused("PF_clearprompt_qex: not a player\n"))?;
        }
        Ok(id)
    }

    /// `PF_prompt_qex` (FTEBI-25.11), and `ex_clearprompt`, which gives no text.
    fn prompt(&mut self) -> Result<(), RunError> {
        let Some(id) = self.asked()? else {
            return Ok(());
        };
        let has_text = self.argc() > usize::from(PARM1);
        let header = has_text.then(|| self.parm_text(PARM1));
        let next_send = self.server.builtins.engine().fte.realtime;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        if header.is_none() {
            // What was asked is taken off the screen.
            slot.fte.centerprint = Some(Vec::new());
        }
        slot.fte.prompt = header.map(|header| Prompt {
            header,
            choices: Vec::new(),
            selected: 0,
            next_send,
        });
        Ok(())
    }

    /// `PF_promptchoice_qex` (FTEBI-25.11).
    fn promptchoice(&mut self) -> Result<(), RunError> {
        let Some(id) = self.asked()? else {
            return Ok(());
        };
        let choice = Choice {
            text: self.parm_text(PARM1),
            impulse: float_to_int(self.vm.parm_float(PARM2)),
        };
        let slot = self.server.clients.get_mut(id);
        match slot.and_then(|slot| slot.fte.prompt.as_mut()) {
            Some(prompt) => {
                prompt.choices.push(choice);
                Ok(())
            }
            None => self.refuse(FteError::Refused("PF_clearprompt_qex: too many options\n")),
        }
    }

    /// `SV_Prompt_Input`: a player that is asked something chooses with a command that asks it to go
    /// `forward` and to the `side` so fast (FTEBI-25.12).
    pub(crate) fn answer_prompt(&mut self, id: ClientId, forward: f32, side: f32) -> MoveUse {
        let realtime = self.server.builtins.engine().fte.realtime;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return MoveUse::Moves;
        };
        let last = core::mem::replace(&mut slot.fte.last_move, LastMove { forward, side });
        let Some(prompt) = &mut slot.fte.prompt else {
            return MoveUse::Moves;
        };
        let end = prompt.choices.len().saturating_sub(1);
        if forward >= PROMPT_KEY && last.forward < PROMPT_KEY {
            prompt.selected = prompt.selected.checked_sub(1).unwrap_or(end);
            prompt.next_send = realtime;
        } else if forward <= -PROMPT_KEY && last.forward > -PROMPT_KEY {
            prompt.selected = if prompt.selected < end {
                prompt.selected.saturating_add(1)
            } else {
                0
            };
            prompt.next_send = realtime;
        } else if side >= PROMPT_KEY
            && last.side < PROMPT_KEY
            && let Some(choice) = prompt.choices.get(prompt.selected)
        {
            let impulse = int_to_float(choice.impulse);
            self.set_float(id.edict(), "impulse", impulse);
        }
        MoveUse::Answers
    }

    /// `SV_Prompt_Resend`: what each player is asked is shown again, once a second or when it has
    /// changed, and no other text over it.
    fn show_prompts(&mut self) {
        let engine = self.server.builtins.engine();
        let realtime = engine.fte.realtime;
        for slot in self.server.clients.iter_mut() {
            let Some(prompt) = &mut slot.fte.prompt else {
                continue;
            };
            slot.fte.centerprint = None;
            if prompt.next_send <= realtime {
                prompt.next_send = realtime + 1.0;
                let localization = &engine.localization;
                slot.fte.centerprint = Some(prompt.shown(|text| localization.loc_get_string(text)));
            }
        }
    }
}
