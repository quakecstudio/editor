// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_bprint, PF_sprint, PF_isbackbuffered, PF_centerprint_Internal, PF_centerprint, PF_stuffcmd_Internal, PF_stuffcmd, PF_stuffcmdflags, PF_conprint, PF_centerprint_qex, PF_sprint_qex, PF_bprint_qex, SV_Prompt_Input, SV_Prompt_Resend, SV_Prompt_Clear, PF_prompt_qex, PF_promptchoice_qex
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_PrintToClient, SV_ClientPrintf, SV_BroadcastPrint, SV_BroadcastPrintf, SV_StuffcmdToClient, SV_StuffcmdToClient_Unreliable

//! FTEQW's builtins that tell the players something, or make a client run a command (FTEBI-25).

use qc_builtins::BuiltinError;
use qc_builtins::fte::{Fault, FteError, Function};
use qc_builtins::userinfo::atoi;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};

use super::map::MapCall;
use super::sending::Delivery;
use super::translating::reformat;
use crate::clients::{ClientId, ClientSlot, SlotKind};
use crate::messages::PRINT_HIGH;
use crate::player::UserCmd;
use crate::protocol::{SVC_PRINT, SVC_STUFFTEXT};
use crate::server::ServerCall;

/// `PRINT_CHAT`.
const PRINT_CHAT: i32 = 3;
/// `sizeof(string)` where a print is made.
const PRINT: usize = 1024;
/// `STUFFCMD_DEMOONLY`, `STUFFCMD_BROADCAST` and `STUFFCMD_UNRELIABLE`.
const DEMO_ONLY: i32 = 1 << 1;
const BROADCAST: i32 = 1 << 2;
const UNRELIABLE: i32 = 1 << 3;
/// A move at least this fast is a key of the prompt.
const PROMPT_KEY: f32 = 100.0;
/// How many choices of a prompt are shown.
const SHOWN: usize = 3;
/// `sv_specprint`, where it is not set.
const SPECTATORS_SEE: f32 = 3.0;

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

/// One thing that a player may choose.
#[derive(Clone, Debug)]
struct Choice {
    text: Vec<u8>,
    impulse: i32,
}

/// `client->prompt`: a question on a player's screen.
#[derive(Clone, Debug)]
pub(super) struct Prompt {
    header: Vec<u8>,
    choices: Vec<Choice>,
    selected: usize,
    next_send: f64,
}

/// The last move of a player, `prompt.oldmove`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PromptMove {
    forward: f32,
    side: f32,
}

impl Prompt {
    /// The question and the choices about the one that is chosen (FTEBI-25.11).
    fn shown(&self) -> Vec<u8> {
        if self.choices.is_empty() {
            return self.header.clone();
        }
        let near = |n: usize| {
            let choice = self.selected.saturating_add(n).checked_sub(1);
            let choice = choice.and_then(|choice| self.choices.get(choice));
            choice.map_or(b" ".as_slice(), |choice| choice.text.as_slice())
        };
        let [before, chosen, after]: [&[u8]; SHOWN] = core::array::from_fn(near);
        [
            &self.header,
            b"\n".as_slice(),
            before,
            b"\n^a[[ ",
            chosen,
            b" ]]^a\n",
            after,
        ]
        .concat()
    }
}

/// C's text up to its end.
fn cut(text: &[u8], most: usize) -> &[u8] {
    let end = text
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(text.len());
    text.get(..end.min(most)).unwrap_or_default()
}

impl ServerCall<'_, '_, '_> {
    /// The slot that entity `n` is.
    pub(super) fn client_of(&self, n: usize) -> Option<ClientId> {
        ClientId::of_edict(n).filter(|id| self.server.clients.get(*id).is_some())
    }

    /// The lowest level of the prints that client `id` wants.
    fn level_of(&self, id: ClientId) -> i32 {
        let slot = self.server.clients.get(id);
        slot.map_or(0, ClientSlot::message_level)
    }

    /// `SV_PrintToClient`.
    pub(super) fn print_to(
        &mut self,
        id: ClientId,
        level: i32,
        text: &[u8],
    ) -> Result<(), RunError> {
        let is_quakeworld = match self.game() {
            Game::QuakeWorld => true,
            Game::Quake | Game::Hexen2 => false,
        };
        if self.is_bot(id) {
            return Ok(());
        }
        let message = self.message_of(|message| {
            message.write_byte(SVC_PRINT);
            if is_quakeworld {
                message.write_byte(level);
            } else if level == PRINT_CHAT {
                message.write_byte(1);
            }
            message.write_string(text);
        });
        self.send(id, Delivery::Reliable, &message)
    }

    fn is_bot(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_none_or(|slot| slot.kind != SlotKind::Local)
    }

    /// The spectators that follow client `id` and are told what it is told.
    fn overhearing(&self, id: ClientId, what: Overheard) -> Vec<ClientId> {
        let allowed = float_to_int(self.setting_named("sv_specprint", SPECTATORS_SEE));
        if allowed & what.bit() == 0 {
            return Vec::new();
        }
        let wants = |other: &ClientId| {
            let own = self.userinfo(other.info_slot()).value_for_key(b"sp");
            own.is_empty() || atoi(&own) & what.bit() != 0
        };
        let ids = self.server.clients.max().ids();
        ids.filter(|other| *other != id && self.is_playing(*other) && self.follows(*other, id))
            .filter(wants)
            .collect()
    }

    /// `SV_BroadcastPrintf`.
    pub(super) fn print_to_all(&mut self, level: i32, text: &[u8]) -> Result<(), RunError> {
        let text = cut(text, PRINT.saturating_sub(2));
        self.server.console_out.extend_from_slice(text);
        for id in self.server.clients.max().ids() {
            let slot = self.server.clients.get(id);
            let is_there = slot.is_some_and(|slot| slot.is_in_use());
            if is_there
                && level >= self.level_of(id)
                && self.server.fteqw.outbox.entering != Some(id)
            {
                self.print_to(id, level, text)?;
            }
        }
        Ok(())
    }

    /// A print to the client that entity `n` is, and to the spectators that follow it.
    fn print_to_one(&mut self, n: usize, level: i32, text: &[u8]) -> Result<(), RunError> {
        let Some(id) = self.client_of(n) else {
            return self.con_printf(b"tried to sprint to a non-client\n");
        };
        if level >= self.level_of(id) {
            self.print_to(id, level, cut(text, PRINT.saturating_sub(2)))?;
        }
        for follower in self.overhearing(id, Overheard::Print) {
            if level >= self.level_of(follower) {
                self.print_to(follower, level, text)?;
            }
        }
        Ok(())
    }

    /// `PF_centerprint_Internal`: a text for the middle of the screen of the client that entity `n`
    /// is.
    pub(super) fn print_centre(&mut self, n: usize, text: Vec<u8>) -> Result<(), RunError> {
        let Some(id) = self.client_of(n) else {
            return self.con_printf(b"tried to centerprint to a non-client\n");
        };
        for follower in self.overhearing(id, Overheard::CentrePrint) {
            self.server
                .fteqw
                .outbox
                .centres
                .insert(follower, text.clone());
        }
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.show_bot(&text);
        }
        self.server.fteqw.outbox.centres.insert(id, text);
        Ok(())
    }

    /// `SV_StuffcmdToClient`, and the one that may be lost.
    pub(super) fn stuff(
        &mut self,
        id: ClientId,
        delivery: Delivery,
        text: &[u8],
    ) -> Result<(), RunError> {
        if self.is_bot(id) {
            if let Some(slot) = self.server.clients.get_mut(id) {
                slot.stuff_bot(text);
            }
            return Ok(());
        }
        let message = self.message_of(|message| {
            message.write_byte(SVC_STUFFTEXT);
            message.write_string(text);
        });
        self.send(id, delivery, &message)
    }

    /// `PF_stuffcmd_Internal` (FTEBI-25.6).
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
            // Every client that is not a bot is in this process, and FTEQW does not drop one so.
            return Ok(());
        }
        self.stuff(id, delivery, text)?;
        for follower in self.overhearing(id, Overheard::Command) {
            self.stuff(follower, delivery, text)?;
        }
        Ok(())
    }

    /// `SV_Prompt_Input`: a player that is asked something chooses with its moves (FTEBI-25.12).
    pub(super) fn answer_prompt(&mut self, id: ClientId, cmd: &mut UserCmd) {
        let realtime = self.server.builtins.engine().fte.realtime;
        let outbox = &mut self.server.fteqw.outbox;
        let last = outbox.moves.insert(
            id,
            PromptMove {
                forward: cmd.forward,
                side: cmd.side,
            },
        );
        let last = last.unwrap_or_default();
        let Some(prompt) = outbox.prompts.get_mut(&id) else {
            return;
        };
        let end = prompt.choices.len().saturating_sub(1);
        let mut chosen = None;
        if cmd.forward >= PROMPT_KEY && last.forward < PROMPT_KEY {
            prompt.selected = prompt.selected.checked_sub(1).unwrap_or(end);
            prompt.next_send = realtime;
        } else if cmd.forward <= -PROMPT_KEY && last.forward > -PROMPT_KEY {
            prompt.selected = if prompt.selected < end {
                prompt.selected.saturating_add(1)
            } else {
                0
            };
            prompt.next_send = realtime;
        } else if cmd.side >= PROMPT_KEY && last.side < PROMPT_KEY {
            chosen = prompt
                .choices
                .get(prompt.selected)
                .map(|choice| choice.impulse);
        }
        cmd.forward = 0.0;
        cmd.side = 0.0;
        if let Some(impulse) = chosen {
            self.set_float(id.edict(), "impulse", int_to_float(impulse));
        }
    }

    /// `SV_Prompt_Resend`: what each player is asked is shown again, once a second or when it has
    /// changed.
    pub(super) fn show_prompts(&mut self) {
        let realtime = self.server.builtins.engine().fte.realtime;
        let localization = &self.server.builtins.engine().localization;
        let outbox = &mut self.server.fteqw.outbox;
        for (id, prompt) in &mut outbox.prompts {
            // No other text is shown over it.
            outbox.centres.remove(id);
            if prompt.next_send > realtime {
                continue;
            }
            prompt.next_send = realtime + 1.0;
            let translated = |text: &[u8]| localization.loc_get_string(text).to_vec();
            let mut shown = prompt.clone();
            shown.header = translated(&prompt.header);
            for choice in &mut shown.choices {
                choice.text = translated(&choice.text);
            }
            outbox.centres.insert(*id, shown.shown());
        }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that tells the players something.
    pub(super) fn tell(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Bprint => self.bprint(),
            Function::BprintQex => self.bprint_qex(),
            Function::Sprint => self.sprint(),
            Function::SprintQex => self.sprint_qex(),
            Function::Isbackbuffered => self.isbackbuffered(),
            Function::Centerprint => self.centerprint(),
            Function::CenterprintQex => self.centerprint_qex(),
            Function::Stuffcmd => self.stuffcmd(None),
            Function::Stuffcmdflags => self.stuffcmd(Some(1)),
            Function::Conprint => self.conprint(),
            Function::PromptQex => self.prompt(),
            Function::PromptchoiceQex => self.promptchoice(),
            _ => return None,
        })
    }

    fn is_quakeworld(&mut self) -> bool {
        match self.world().game() {
            Game::QuakeWorld => true,
            Game::Quake | Game::Hexen2 => false,
        }
    }

    pub(super) fn text_from(&mut self, first: u16) -> Result<Vec<u8>, RunError> {
        self.read(|call| call.call().var_string(first))
    }

    pub(super) fn text(&mut self, n: u16) -> Result<Vec<u8>, RunError> {
        self.read(|call| call.call().string(n))
    }

    /// The parameters from `first` on as a format and what goes in it.
    fn formatted(&mut self, first: u16) -> Result<Vec<u8>, RunError> {
        let argc = self.call().argc();
        let texts = (first..argc)
            .map(|n| self.text(n))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(reformat(
            &self.server.builtins.engine().localization,
            &texts,
        ))
    }

    /// The level that parameter `n` is in a QuakeWorld program, and the first parameter of the
    /// text. No other program gives a level.
    fn level_at(&mut self, n: u16) -> Result<(i32, u16), RunError> {
        if self.is_quakeworld() {
            Ok((float_to_int(self.number_of(n)?), n.saturating_add(1)))
        } else {
            Ok((PRINT_HIGH, n))
        }
    }

    fn bprint(&mut self) -> Result<(), RunError> {
        let (level, first) = self.level_at(0)?;
        let text = self.text_from(first)?;
        self.world().print_to_all(level, &text)
    }

    fn bprint_qex(&mut self) -> Result<(), RunError> {
        let (level, first) = self.level_at(0)?;
        let text = self.formatted(first)?;
        self.world().print_to_all(level, &text)
    }

    fn sprint(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let (level, first) = self.level_at(1)?;
        let text = self.text_from(first)?;
        self.world().print_to_one(n, level, &text)
    }

    fn sprint_qex(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let (level, first) = self.level_at(1)?;
        let text = self.formatted(first)?;
        self.world().print_to_one(n, level, &text)
    }

    fn isbackbuffered(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        let Some(id) = world.client_of(n) else {
            return world.con_printf(b"PF_isbackbuffered: Not a client\n");
        };
        let is_behind = world.is_backed_up(id);
        self.answer(is_behind.into())
    }

    fn centerprint(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let text = self.text_from(1)?;
        self.world().print_centre(n, text)
    }

    fn centerprint_qex(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let text = self.formatted(1)?;
        self.world().print_centre(n, text)
    }

    /// `PF_stuffcmd`, and `PF_stuffcmdflags` with its flags in parameter `flags`.
    fn stuffcmd(&mut self, flags: Option<u16>) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let first = flags.map_or(1, |flags| flags.saturating_add(1));
        let text = self.text_from(first)?;
        let flags = match flags {
            Some(flags) => float_to_int(self.number_of(flags)?),
            None => 0,
        };
        self.world().stuff_command(n, &text, flags)
    }

    /// `PF_conprint`: on the server's own console, whatever a client's command redirects.
    fn conprint(&mut self) -> Result<(), RunError> {
        let text = self.text_from(0)?;
        self.server.console_out.extend_from_slice(&text);
        Ok(())
    }

    /// The client that the first parameter of a prompt's builtin is.
    fn asked(&mut self) -> Result<Option<ClientId>, RunError> {
        let n = self.entity(0)?;
        let id = self.world().client_of(n);
        if id.is_none() {
            self.refuse("PF_clearprompt_qex: not a player\n")?;
        }
        Ok(id)
    }

    /// `PR_BIError` with a message of FTEQW's.
    pub(super) fn refuse(&mut self, message: &'static str) -> Result<(), RunError> {
        self.read(|call| call.call().fault(FteError::Refused(message)))
    }

    /// `PR_BIError` with a message that names something.
    pub(super) fn refuse_with(&mut self, error: FteError) -> Result<(), RunError> {
        self.read(|call| call.call().fault(error))
    }

    /// `PR_RunError`: the program's run ends.
    pub(super) fn run_failure(&mut self, message: &'static str) -> RunError {
        self.run_failure_with(FteError::Refused(message))
    }

    /// `PR_RunError` with a message that names something.
    pub(super) fn run_failure_with(&mut self, error: FteError) -> RunError {
        let fault = Fault::Run(error);
        self.call().run_error(BuiltinError::Fte(fault))
    }

    /// `PF_prompt_qex` (FTEBI-25.11), and `ex_clearprompt`, which gives no text.
    fn prompt(&mut self) -> Result<(), RunError> {
        let Some(id) = self.asked()? else {
            return Ok(());
        };
        let text = if self.call().argc() > 1 {
            Some(self.text(1)?)
        } else {
            None
        };
        let next_send = self.server.builtins.engine().fte.realtime;
        let outbox = &mut self.server.fteqw.outbox;
        match text {
            Some(header) => {
                let prompt = Prompt {
                    header,
                    choices: Vec::new(),
                    selected: 0,
                    next_send,
                };
                outbox.prompts.insert(id, prompt);
            }
            None => {
                outbox.prompts.remove(&id);
                outbox.centres.insert(id, Vec::new());
            }
        }
        Ok(())
    }

    fn promptchoice(&mut self) -> Result<(), RunError> {
        let Some(id) = self.asked()? else {
            return Ok(());
        };
        let choice = Choice {
            text: self.text(1)?,
            impulse: float_to_int(self.number_of(2)?),
        };
        match self.server.fteqw.outbox.prompts.get_mut(&id) {
            Some(prompt) => {
                prompt.choices.push(choice);
                Ok(())
            }
            None => self.refuse("PF_clearprompt_qex: too many options\n"),
        }
    }
}
