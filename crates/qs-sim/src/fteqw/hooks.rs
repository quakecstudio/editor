// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PR_QCChat, PR_GameCodePausedTic, PR_ShouldTogglePause, PR_GameCodePacket, PR_KrimzonParseCommand, PR_UserCmd, PR_ConsoleCmd, PR_ClientUserInfoChanged, PR_LocalInfoChanged, PR_PreShutdown, SV_CheckRejectConnection
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_ExecuteUserCommand

//! The functions of a program under FTEQW that the engine calls when something happens which the
//! program may want to handle itself (FTEBI-38).

use qc_builtins::engine_state::EngineProfile;
use qc_builtins::fte::parse::Words;
use qc_builtins::tokenize::TokenIndex;
use qc_progs::Game;
use qc_types::{Slot, ofs_parm};
use qc_vm::RunError;
use qc_vm::convert::double_to_float;

use crate::clients::ClientId;
use crate::protocol::ProtocolVersion;
use crate::server::ServerCall;
use crate::spawn::ParseRules;
use crate::user_commands::{SayTo, tokenize};

/// `RESTRICT_LOCAL`: the level of what is typed at the console. Nothing below it runs commands
/// here.
const CONSOLE_LEVEL: f32 = 29.0;
/// The commands of the QuakeWorld mod KTPro that it lets anyone run.
const UNSAFE_COMMANDS: [&[u8]; 2] = [b"admin", b"judge"];
/// `MAX_PRECACHE_SOUNDS`, `MAX_PRECACHE_MODELS` and `MAX_EDICTS`.
const SOUNDS: &[u8] = b"4096";
const MODELS: &[u8] = b"16384";
const ENTITIES: &[u8] = b"4194303";
/// The extensions of FTEQW's protocol that every client of ours reads.
const SPOKEN: [&[u8]; 6] = [
    b"PEXT_LIGHTSTYLECOL",
    b"PEXT_CSQC",
    b"PEXT_FLOATCOORDS",
    b"PEXT_ENTITYDBL",
    b"PEXT_CUSTOMTEMPEFFECTS",
    b"PEXT2_REPLACEMENTDELTAS",
];

/// What a function that the engine calls is given.
#[derive(Clone, Copy, Debug)]
enum Parm<'a> {
    Number(f32),
    Text(&'a [u8]),
}

/// Whether the program's level goes on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Life {
    #[default]
    Runs,
    /// The program has been told that it ends.
    Over,
}

/// Who sent a client's command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sender {
    Client,
    /// The program, by `clientcommand`: its own functions are not asked about it.
    Program,
}

/// Who does what a client's command asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Handler {
    Engine,
    /// The program has done it, or no one does it.
    Nobody,
}

/// When the program is asked about a client's command, `ucmd_t.noqchandling`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// Never: it is a part of how a client connects.
    Never,
    Before,
    /// Once the engine has done it.
    After,
    /// No command of the engine's has the name.
    Unknown,
}

impl Asked {
    /// The row of `ucmds` or `nqucmds` that is `name`.
    fn about(name: &[u8], game: Game) -> Self {
        const CONNECTING: [&[u8]; 8] = [
            b"new",
            b"pext",
            b"modellist",
            b"soundlist",
            b"prespawn",
            b"spawn",
            b"begin",
            b"nextdl",
        ];
        const QUAKEWORLD: [&[u8]; 43] = [
            b"drop",
            b"disconnect",
            b"pings",
            b"rate",
            b"kill",
            b"pause",
            b"msg",
            b"efpslist",
            b"vote",
            b"sayone",
            b"say",
            b"say_team",
            b"status",
            b"setinfo",
            b"serverinfo",
            b"demolist",
            b"dlist",
            b"demoinfo",
            b"dl",
            b"stopdownload",
            b"stopdl",
            b"dlsize",
            b"download",
            b"addseat",
            b"join",
            b"observe",
            b"ptrack",
            b"snap",
            b"god",
            b"give",
            b"noclip",
            b"spiderpig",
            b"6dof",
            b"fly",
            b"notarget",
            b"setpos",
            b"name",
            b"voicetarg",
            b"vignore",
            b"muteall",
            b"unmuteall",
            b"topten",
            b"playerclass",
        ];
        const NETQUAKE: [&[u8]; 42] = [
            b"status",
            b"god",
            b"give",
            b"notarget",
            b"fly",
            b"noclip",
            b"setpos",
            b"say",
            b"say_team",
            b"tell",
            b"efpslist",
            b"pings",
            b"ping",
            b"kill",
            b"pause",
            b"kick",
            b"ban",
            b"vote",
            b"dlsize",
            b"download",
            b"sv_startdownload",
            b"stopdownload",
            b"serverinfo",
            b"setinfo",
            b"name",
            b"color",
            b"playermodel",
            b"playerskin",
            b"rate",
            b"rate_burstsize",
            b"topten",
            b"challengeconnect",
            b"join",
            b"observe",
            b"ptrack",
            b"voicetarg",
            b"vignore",
            b"muteall",
            b"unmuteall",
            b"playerexflags",
            // Hexen II's client sends its class with a command, which FTEQW's own does not.
            b"playerclass",
            b"protocols",
        ];
        let (connecting, others): (&[&[u8]], &[&[u8]]) = match game {
            Game::QuakeWorld => (&CONNECTING, &QUAKEWORLD),
            Game::Quake | Game::Hexen2 => (
                &[b"new", b"spawn", b"begin", b"prespawn", b"pext"],
                &NETQUAKE,
            ),
        };
        if connecting.contains(&name) {
            return Self::Never;
        }
        match name {
            b"enablecsqc" | b"disablecsqc" => Self::After,
            _ if others.contains(&name) => Self::Before,
            _ => Self::Unknown,
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// The program's function `name`, when the program is one of FTEQW's and has it.
    fn hook(&self, name: &str) -> Option<i32> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => return None,
            EngineProfile::Fteqw => {}
        }
        let function = self.function_named(name.as_bytes());
        (function != 0).then_some(function)
    }

    /// Runs `function` with `parms`, and gives the number that it returned.
    fn ask(&mut self, function: i32, parms: &[Parm<'_>]) -> Result<f32, RunError> {
        for (n, parm) in (0..).zip(parms) {
            let value = match parm {
                Parm::Number(number) => Slot::from_f32(*number),
                Parm::Text(text) => {
                    let strings = &mut self.server.builtins.engine_mut().strings;
                    Slot::from_i32(strings.set_temp(text.to_vec()))
                }
            };
            if let Some(place) = ofs_parm(n) {
                // The parameters are always globals.
                let _written = self.vm.machine().set_global(place.into(), value);
            }
        }
        self.run(function)?;
        Ok(self.returned_vector().x())
    }

    /// The function is about entity `n`, now.
    fn about(&mut self, n: usize) {
        self.set_time(self.clock());
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
    }

    /// `PR_QCChat`: whether the program has said for a client what it said (FTEBI-38.4).
    pub(crate) fn program_chats(&mut self, text: &[u8], to: SayTo) -> Result<bool, RunError> {
        let Some(function) = self.hook("ChatMessage") else {
            return Ok(false);
        };
        let text = text
            .strip_prefix(b"\"")
            .map_or(text, |quoted| quoted.strip_suffix(b"\"").unwrap_or(quoted));
        if self.setting_named("pr_imitatemvdsv", 0.0) >= 0.0 {
            return Ok(false);
        }
        let to = match to {
            SayTo::All => 0.0,
            SayTo::Team => 1.0,
        };
        let said = self.ask(function, &[Parm::Text(text), Parm::Number(to)])?;
        Ok(said != 0.0)
    }

    /// `PR_GameCodePausedTic`: what a program under FTEQW does in a frame in which the game stands
    /// still (FTEBI-35.6).
    pub(crate) fn stand_still(&mut self, frametime: f64) -> Result<(), RunError> {
        self.server.fteqw.paused_for += frametime;
        let Some(function) = self.hook("SV_PausedTic") else {
            return Ok(());
        };
        let paused_for = double_to_float(self.server.fteqw.paused_for);
        self.ask(function, &[Parm::Number(paused_for)]).map(|_| ())
    }

    /// `PR_ShouldTogglePause`: whether a program under FTEQW lets `by` pause the game, or go on
    /// with it; no client is the server itself (FTEBI-35.6).
    pub(crate) fn may_pause(&mut self, by: Option<ClientId>) -> Result<bool, RunError> {
        let Some(function) = self.hook("SV_ShouldPause") else {
            self.server.fteqw.paused_for = 0.0;
            return Ok(true);
        };
        let value = by.map_or(0, |id| self.value_of(id.edict()));
        self.set_global("self", Slot::from_i32(value));
        let paused = f32::from(u8::from(!self.server.paused));
        let is_allowed = self.ask(function, &[Parm::Number(paused)])? != 0.0;
        if is_allowed {
            self.server.fteqw.paused_for = 0.0;
        }
        Ok(is_allowed)
    }

    /// `PR_GameCodePacket`: whether the program has read a packet that is no client's
    /// (FTEBI-38.7).
    pub(crate) fn program_reads_packet(
        &mut self,
        from: &str,
        sender: Option<ClientId>,
        text: &[u8],
    ) -> Result<bool, RunError> {
        let Some(function) = self.hook("SV_ParseConnectionlessPacket") else {
            return Ok(false);
        };
        self.about(sender.map_or(0, ClientId::edict));
        let read = self.ask(function, &[Parm::Text(from.as_bytes()), Parm::Text(text)])?;
        Ok(read != 0.0)
    }

    /// Who does the command `text` of client `id` (FTEBI-38.1).
    pub(crate) fn handler_of(
        &mut self,
        id: ClientId,
        text: &[u8],
        sender: Sender,
    ) -> Result<Handler, RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => return Ok(Handler::Engine),
            EngineProfile::Fteqw => {}
        }
        let words = tokenize(text, ParseRules::of(self.game()));
        let Some(name) = words.argv.first() else {
            return Ok(Handler::Nobody);
        };
        let asked = Asked::about(name, self.game());
        match name.to_ascii_lowercase().as_slice() {
            b"enablecsqc" => self.viewing(id).program.listen(),
            b"disablecsqc" => self.viewing(id).program.ignore(),
            _ => {}
        }
        let is_done = match (asked, sender) {
            (Asked::Never, _) | (Asked::Before, Sender::Program) => false,
            (Asked::Before, Sender::Client) => self.program_parses(id, text)?,
            (Asked::After, Sender::Program) => true,
            (Asked::After, Sender::Client) => {
                let slot = self.server.clients.get(id);
                if slot.is_some_and(|slot| slot.is_spawned()) {
                    self.program_parses(id, text)?;
                }
                true
            }
            (Asked::Unknown, _) => {
                if sender == Sender::Program || !self.program_commands(id, text, &words.args)? {
                    let line = [b"Bad user command: ", name.as_slice(), b"\n"].concat();
                    self.con_printf(&line)?;
                }
                true
            }
        };
        Ok(if is_done {
            Handler::Nobody
        } else {
            Handler::Engine
        })
    }

    /// `PR_KrimzonParseCommand` (FTEBI-38.2).
    fn program_parses(&mut self, id: ClientId, text: &[u8]) -> Result<bool, RunError> {
        if self.is_on("pr_no_parsecommand") {
            return Ok(false);
        }
        let Some(function) = self.hook("SV_ParseClientCommand") else {
            return Ok(false);
        };
        self.about(id.edict());
        self.ask(function, &[Parm::Text(text)])?;
        Ok(true)
    }

    /// `PR_UserCmd`: whether the program knows a command that the engine does not (FTEBI-38.3).
    fn program_commands(
        &mut self,
        id: ClientId,
        text: &[u8],
        args: &[u8],
    ) -> Result<bool, RunError> {
        if let Some(function) = self.hook("GE_ClientCommand") {
            self.first_word(text);
            let words = tokenize(text, ParseRules::of(self.game()));
            let name = words.argv.into_iter().next().unwrap_or_default();
            self.about(id.edict());
            let done = self.ask(function, &[Parm::Text(&name), Parm::Text(args)])?;
            return Ok(done != 0.0);
        }
        if let Some(function) = self.hook("SV_ParseClientCommand") {
            self.about(id.edict());
            self.ask(function, &[Parm::Text(text)])?;
            return Ok(true);
        }
        let function = match self.game() {
            Game::QuakeWorld => self.hook("UserCmd"),
            Game::Quake | Game::Hexen2 => None,
        };
        let Some(function) = function else {
            return Ok(false);
        };
        let name = self.first_word(text).unwrap_or_default();
        if UNSAFE_COMMANDS.contains(&name.as_slice()) {
            let line = [b"Blocking potentially unsafe ktpro command: ", text, b"\n"].concat();
            self.con_printf(&line)?;
            return Ok(true);
        }
        self.about(id.edict());
        Ok(self.ask(function, &[Parm::Text(text)])? != 0.0)
    }

    /// Cuts `text` into the words that `argv` gives, and returns the first.
    fn first_word(&mut self, text: &[u8]) -> Option<Vec<u8>> {
        let engine = self.server.builtins.engine_mut();
        engine.keep_words(text, Words::Program);
        engine.tokens.text(TokenIndex::new(0)).map(<[u8]>::to_vec)
    }

    /// `PR_ConsoleCmd`: whether the program knows a command that the console does not
    /// (FTEBI-38.5).
    pub(crate) fn program_runs(&mut self, line: &[u8]) -> Result<bool, RunError> {
        let Some(function) = self.hook("ConsoleCmd") else {
            return Ok(false);
        };
        if self.setting_named("cmd_gamecodelevel", CONSOLE_LEVEL) > CONSOLE_LEVEL {
            return Ok(false);
        }
        let was = self.global("self");
        let reader = self.server.fteqw.reader;
        self.about(reader.map_or(0, ClientId::edict));
        let done = self.ask(function, &[Parm::Text(line)])?;
        self.set_global("self", was);
        Ok(done != 0.0)
    }

    /// `PR_ClientUserInfoChanged`, or `PR_LocalInfoChanged` when no client's info string has
    /// changed (FTEBI-38.6).
    pub(crate) fn program_hears(
        &mut self,
        client: Option<ClientId>,
        key: &[u8],
        old: &[u8],
        new: &[u8],
    ) -> Result<(), RunError> {
        let name = match client {
            Some(_) => "UserInfo_Changed",
            None => "localinfoChanged",
        };
        let Some(function) = self.hook(name) else {
            return Ok(());
        };
        if self.setting_named("pr_imitatemvdsv", 0.0) < 0.0 {
            return Ok(());
        }
        self.about(client.map_or(0, ClientId::edict));
        self.ask(function, &[key, old, new].map(Parm::Text))
            .map(|_| ())
    }

    /// `SV_CheckRejectConnection`: why the program does not let a client in that says `userinfo`
    /// of itself (FTEBI-38.8).
    pub(crate) fn program_refuses(
        &mut self,
        from: &str,
        userinfo: &[u8],
        protocol: Option<ProtocolVersion>,
    ) -> Result<Option<Vec<u8>>, RunError> {
        let Some(function) = self.hook("SV_CheckRejectConnection") else {
            return Ok(None);
        };
        let features = self.features(protocol);
        let world = self.value_of(0);
        self.set_global("self", Slot::from_i32(world));
        self.ask(
            function,
            &[from.as_bytes(), userinfo, &features].map(Parm::Text),
        )?;
        let first = i32::from(qc_types::PROGS_OFS_RETURN);
        let returned = self.vm.machine_view().global(first).map(Slot::as_i32);
        let reason = self.string_text(returned.unwrap_or(0));
        Ok((!reason.is_empty()).then_some(reason))
    }

    /// `clfeatures`: what the server can tell a client by `protocol`.
    fn features(&self, protocol: Option<ProtocolVersion>) -> Vec<u8> {
        let name: &[u8] = match (self.game(), protocol) {
            (Game::QuakeWorld, _) => b"qw",
            (Game::Quake, Some(ProtocolVersion::FitzQuake | ProtocolVersion::Rmq)) => b"fitz666",
            (Game::Quake | Game::Hexen2, _) => b"nq",
        };
        let mut pairs: Vec<(&[u8], &[u8])> = vec![
            (b"basicprotocol", name),
            (b"maxsounds", SOUNDS),
            (b"maxmodels", MODELS),
            (b"maxentities", ENTITIES),
            (b"maxvisentities", ENTITIES),
        ];
        pairs.extend(SPOKEN.map(|name| (name, b"1".as_slice())));
        let part = |(key, value): (&[u8], &[u8])| [b"\\", key, b"\\", value].concat();
        pairs.into_iter().flat_map(part).collect()
    }

    /// `PR_PreShutdown`: the program is told once that its level ends (FTEBI-38.9).
    pub(crate) fn program_ends(&mut self) -> Result<(), RunError> {
        match core::mem::replace(&mut self.server.fteqw.life, Life::Over) {
            Life::Runs => {}
            Life::Over => return Ok(()),
        }
        let Some(function) = self.hook("SV_Shutdown") else {
            return Ok(());
        };
        self.about(0);
        let nowhere = [Parm::Number(0.0), Parm::Number(0.0), Parm::Number(0.0)];
        self.ask(function, &nowhere).map(|_| ())
    }
}
