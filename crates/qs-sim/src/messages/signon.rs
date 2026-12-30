// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_CreateBaseline, SV_SendServerinfo
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_PreSpawn_f, Host_Spawn_f, Host_Begin_f
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SendServerinfo
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_Spawn_f

//! What a client is sent as it enters (NET-2): the lists of models and sounds, how each entity
//! looks before it moves (its baseline), and the player's own state. `world/signon.rs` calls these
//! in order.

use qc_builtins::EngineProfile;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int};

use super::{
    Inventory, MAX_LIGHTSTYLES, NET_GAME_COOP, NET_GAME_DEATHMATCH, NET_VERSION, Overflow, hexen2,
};
use crate::clients::{ClientId, Lifecycle};
use crate::protocol::hexen2::{SVC_MIDI_NAME, SVC_UPDATECLASS};
use crate::protocol::{
    B_ALPHA, B_LARGEFRAME, B_LARGEMODEL, B_SCALE, EntAlpha, EntScale, HIGH_BYTE, ProtocolVersion,
    STAT_MONSTERS, STAT_SECRETS, STAT_TOTALMONSTERS, STAT_TOTALSECRETS, SVC_CDTRACK,
    SVC_LIGHTSTYLE, SVC_PRINT, SVC_SERVERINFO, SVC_SETANGLE, SVC_SETVIEW, SVC_SIGNONNUM,
    SVC_SPAWNBASELINE, SVC_SPAWNBASELINE2, SVC_TIME, SVC_UPDATECOLORS, SVC_UPDATEFRAGS,
    SVC_UPDATENAME, SVC_UPDATESTAT,
};
use crate::server::ServerCall;
use crate::spawn::c_atof;

/// `svc_signonnum`'s last stage, sent with the spawn message (NET-2.4).
const SIGNON_BEGIN: i32 = 3;

/// An edict's `entity_state_t` baseline (NET-2.1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Baseline {
    pub(super) origin: [f32; 3],
    pub(super) angles: [f32; 3],
    pub(super) modelindex: i32,
    pub(super) frame: i32,
    pub(super) colormap: i32,
    pub(super) skin: i32,
    /// Never set by `SV_CreateBaseline`, so 0.
    pub(super) effects: i32,
    /// FitzQuake's `baseline.alpha` and `baseline.scale` (NET-6.4).
    pub(super) alpha: EntAlpha,
    pub(super) scale: EntScale,
    /// Hexen II's bytes beside them (H2-13.2).
    pub(super) hexen2: hexen2::Hexen2Look,
}

impl ServerCall<'_, '_, '_> {
    /// `SV_CreateBaseline` (NET-2.1): every edict in use that is a client slot or has a
    /// model, into the signon buffer.
    pub(crate) fn create_baselines(&mut self) -> Result<(), RunError> {
        let count = self.vm.machine_view().edicts().num_edicts();
        let mut baselines = vec![Baseline::default(); count];
        for n in 0..count {
            if self.vm.machine_view().edicts().is_free(EdictNumber::new(n)) != Some(false) {
                continue;
            }
            // NET-2.1, QW-7.3: the slots kept for clients, `svs.maxclients` or `MAX_CLIENTS`.
            let client = self
                .vm
                .machine_view()
                .edicts()
                .is_client(EdictNumber::new(n));
            if !client && n != 0 && self.float(n, "modelindex") == 0.0 {
                continue;
            }
            match self.game() {
                Game::Hexen2 => {
                    let baseline = self.hexen2_baseline(n)?;
                    if let Some(slot) = baselines.get_mut(n) {
                        *slot = baseline;
                    }
                    continue;
                }
                Game::Quake | Game::QuakeWorld => {}
            }
            let (colormap, modelindex) = if client {
                (
                    i32::try_from(n).unwrap_or(0),
                    self.model_index(b"progs/player.mdl")?,
                )
            } else {
                let model = self.string_text(self.entity_raw(n, "model"));
                (0, self.model_index(&model)?)
            };
            let protocol = self.server.messages.protocol;
            // NET-6.4: a client's alpha and scale are the defaults, another's its own.
            let (alpha, scale) = if client {
                (EntAlpha::DEFAULT, EntScale::DEFAULT)
            } else {
                let scale = match protocol.version() {
                    ProtocolVersion::Rmq => self.scale_of(n),
                    ProtocolVersion::NetQuake
                    | ProtocolVersion::FitzQuake
                    | ProtocolVersion::Hexen2 => EntScale::DEFAULT,
                };
                (self.server.messages.alpha(n), scale)
            };
            let mut baseline = Baseline {
                origin: self.vector(n, "origin").get(),
                angles: self.angles(n, "angles"),
                modelindex,
                frame: float_to_int(self.float(n, "frame")),
                colormap,
                skin: float_to_int(self.float(n, "skin")),
                effects: 0,
                alpha,
                scale,
                hexen2: hexen2::Hexen2Look::default(),
            };
            // QW-3.10: QuakeWorld's baseline has no protocol to fit and no high bytes to drop.
            match self.game() {
                Game::QuakeWorld => {
                    self.quake_world_baseline_signon(n, &baseline)?;
                    if let Some(slot) = baselines.get_mut(n) {
                        *slot = baseline;
                    }
                    continue;
                }
                Game::Quake | Game::Hexen2 => {}
            }
            let mut bits = 0;
            if protocol.is_netquake() {
                // "still want to send baseline in PROTOCOL_NETQUAKE, so reset these values"
                if baseline.modelindex & HIGH_BYTE != 0 {
                    baseline.modelindex = 0;
                }
                if baseline.frame & HIGH_BYTE != 0 {
                    baseline.frame = 0;
                }
                baseline.alpha = EntAlpha::DEFAULT;
                baseline.scale = EntScale::DEFAULT;
            } else {
                if baseline.modelindex & HIGH_BYTE != 0 {
                    bits |= B_LARGEMODEL;
                }
                if baseline.frame & HIGH_BYTE != 0 {
                    bits |= B_LARGEFRAME;
                }
                if baseline.alpha != EntAlpha::DEFAULT {
                    bits |= B_ALPHA;
                }
                if baseline.scale != EntScale::DEFAULT {
                    bits |= B_SCALE;
                }
            }
            if let Some(slot) = baselines.get_mut(n) {
                *slot = baseline;
            }
            let signon = &mut self.server.messages.signon;
            if bits == 0 {
                signon.write_byte(SVC_SPAWNBASELINE);
                signon.write_short(i32::try_from(n).unwrap_or(0));
            } else {
                signon.write_byte(SVC_SPAWNBASELINE2);
                signon.write_short(i32::try_from(n).unwrap_or(0));
                signon.write_byte(bits);
            }
            signon.write_sized((bits, B_LARGEMODEL), baseline.modelindex);
            signon.write_sized((bits, B_LARGEFRAME), baseline.frame);
            signon.write_byte(baseline.colormap);
            signon.write_byte(baseline.skin);
            for (o, a) in baseline.origin.into_iter().zip(baseline.angles) {
                signon.write_coord(o);
                signon.write_angle(a);
            }
            if bits & B_ALPHA != 0 {
                signon.write_byte(i32::from(baseline.alpha.byte()));
            }
            if bits & B_SCALE != 0 {
                signon.write_byte(i32::from(baseline.scale.byte()));
            }
        }
        self.server.messages.baselines = baselines;
        Ok(())
    }

    /// `SV_SendServerinfo` (NET-2.2), to client `client`.
    pub(crate) fn send_serverinfo(&mut self, client: ClientId) {
        let engine = self.server.builtins.engine();
        let cvar = |name: &str| {
            engine
                .cvars
                .text(name)
                .map_or(0.0, |t| c_atof(t.as_bytes()))
        };
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        // H2-13.5: Hexen II tests `coop.integer` and `deathmatch.integer`, the values truncated.
        let deathmatch = if hexen2 {
            float_to_int(cvar("coop")) == 0 && float_to_int(cvar("deathmatch")) != 0
        } else {
            cvar("coop") == 0.0 && cvar("deathmatch") != 0.0
        };
        let game = if deathmatch {
            NET_GAME_DEATHMATCH
        } else {
            NET_GAME_COOP
        };
        let maxclients = i32::try_from(self.maxclients()).unwrap_or(0);
        let protocol = self.server.messages.protocol;
        // NET-6.1: "only send the first 256 model and sound precaches if protocol is 15".
        let sent = if protocol.is_netquake() {
            usize::from(u8::MAX)
        } else {
            usize::MAX
        };
        let models: Vec<Vec<u8>> = engine
            .model_precache
            .iter()
            .skip(1)
            .take_while(|m| !m.is_empty())
            .take(sent)
            .map(|m| m.as_bytes().to_vec())
            .collect();
        let sounds: Vec<Vec<u8>> = engine
            .sound_precache
            .iter()
            .skip(1)
            .take_while(|s| !s.is_empty())
            .take(sent)
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let crc = self.server.messages.crc.file;
        // H2-13.5: Hexen II's level name, CD track and MIDI name.
        let (version, message_text, track, midi) = if hexen2 {
            let music = &self.server.messages.hexen2.music;
            (
                hexen2::H2_ENGINE_VERSION,
                self.hexen2_level_name(),
                i32::from(music.cd_track()),
                Some(music.midi_name().to_vec()),
            )
        } else {
            (
                NET_VERSION,
                self.string_text(self.entity_raw(0, "message")),
                float_to_int(self.float(0, "sounds")),
                None,
            )
        };
        let Some(slot) = self.server.clients.get_mut(client) else {
            return;
        };
        let message = &mut slot.message;
        message.write_byte(SVC_PRINT);
        message.write_string(format!("\x02\nVERSION {version} SERVER ({crc} CRC)").as_bytes());
        message.write_byte(SVC_SERVERINFO);
        message.write_long(protocol.version().number());
        match protocol.version() {
            ProtocolVersion::Rmq => {
                message.write_long(i32::from_le_bytes(protocol.flags().bits().to_le_bytes()));
            }
            ProtocolVersion::NetQuake | ProtocolVersion::FitzQuake | ProtocolVersion::Hexen2 => {}
        }
        message.write_byte(maxclients);
        message.write_byte(game);
        // H2-13.5: `if (sv_protocol > PROTOCOL_RAVEN_111)`, so always at 19.
        if hexen2 && game == NET_GAME_DEATHMATCH {
            message.write_short(hexen2::H2_KING_OF_HILL);
        }
        message.write_string(&message_text);
        for model in &models {
            message.write_string(model);
        }
        message.write_byte(0);
        for sound in &sounds {
            message.write_string(sound);
        }
        message.write_byte(0);
        message.write_byte(SVC_CDTRACK);
        message.write_byte(track);
        message.write_byte(track);
        if let Some(midi) = midi {
            message.write_byte(SVC_MIDI_NAME);
            message.write_string(&midi);
        }
        message.write_byte(SVC_SETVIEW);
        message.write_short(i32::try_from(client.edict()).unwrap_or(0));
        message.write_byte(SVC_SIGNONNUM);
        message.write_byte(1);
        slot.sendsignon = true;
        if let Some(flags) = slot.quake_mut() {
            flags.spawned = false;
        }
    }

    /// `Host_PreSpawn_f` (NET-2.3).
    pub(crate) fn prespawn(&mut self, client: ClientId) {
        let signon = self.server.messages.signon.bytes().to_vec();
        let Some(slot) = self.server.clients.get_mut(client) else {
            return;
        };
        slot.message.write_bytes(&signon);
        slot.message.write_byte(SVC_SIGNONNUM);
        slot.message.write_byte(2);
        slot.sendsignon = true;
    }

    /// A signon stage's message sent, as `SV_SendClientMessages` sends it at the end of the
    /// stage's frame when `sendsignon` is set (NET-1.6).
    pub(crate) fn flush_signon(&mut self, client: ClientId) {
        let Some(slot) = self.server.clients.get_mut(client) else {
            return;
        };
        if slot.sendsignon && !slot.message.is_empty() {
            slot.send_message();
        }
        slot.sendsignon = false;
    }

    /// `SZ_Clear (&host_client->message)`, where Hexen II's `Host_Spawn_f` makes it, before the
    /// entrance script (H2-29.4).
    pub(crate) fn clear_client_message(&mut self, client: ClientId) {
        if let Some(slot) = self.server.clients.get_mut(client) {
            slot.message.clear();
        }
    }

    /// Whether what the program wrote to the client as it entered is kept, and where the client
    /// looks first. FTEQW's `SV_SendFixAngle` reads one of two fields (FTEBI-21.58).
    fn entrance(&mut self, n: usize) -> (bool, [f32; 3]) {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {
                let [pitch, yaw, _] = self.angles(n, "angles");
                let keeps_message = match self.game() {
                    Game::Hexen2 => true,
                    Game::Quake | Game::QuakeWorld => false,
                };
                (keeps_message, [pitch, yaw, 0.0])
            }
            EngineProfile::Fteqw => {
                let field = if self.float(n, "fixangle") == 0.0 {
                    "v_angle"
                } else {
                    "angles"
                };
                let angles = self.angles(n, field);
                self.set_float(n, "fixangle", 0.0);
                (true, angles)
            }
        }
    }

    /// `svc_lightstyle` for each of id's styles.
    fn standard_styles(&self) -> Vec<Vec<u8>> {
        let styles = &self.server.builtins.engine().lightstyles;
        let style_message = |number| {
            let text = styles.get(number).and_then(Option::as_ref);
            let mut message = self.server.messages.message(usize::MAX, Overflow::Allowed);
            message.write_byte(SVC_LIGHTSTYLE);
            message.write_byte(i32::try_from(number).unwrap_or(0));
            message.write_string(text.map_or_default(String::as_bytes));
            message.take()
        };
        (0..MAX_LIGHTSTYLES).map(style_message).collect()
    }

    /// `Host_Spawn_f`'s message, after the client has entered (NET-2.4).
    pub(crate) fn spawn_message(&mut self, client: ClientId) -> Result<(), RunError> {
        let time = double_to_float(self.clock());
        let styles = match self.profile() {
            EngineProfile::Fteqw => self.style_messages(),
            EngineProfile::Id | EngineProfile::VkQuake => self.standard_styles(),
        };
        let stats = [
            (STAT_TOTALSECRETS, "total_secrets"),
            (STAT_TOTALMONSTERS, "total_monsters"),
            (STAT_SECRETS, "found_secrets"),
            (STAT_MONSTERS, "killed_monsters"),
        ]
        .map(|(stat, name)| (stat, float_to_int(self.global(name).as_f32())));
        let (keeps_message, angles) = self.entrance(client.edict());
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        // H2-13.17: Hexen II's `SV_UpdateEffects`, after the stats.
        let effects = if hexen2 {
            self.hexen2_update_effects()?
        } else {
            Vec::new()
        };
        // NET-7.5: every slot's name, frags and colours, the slot's own among them.
        // H2-13.6: and Hexen II's class, after the name.
        let scores: Vec<(Vec<u8>, Option<f32>, i32, i32)> = self
            .server
            .clients
            .iter()
            .map(|(_, slot)| {
                let class = match slot.lifecycle() {
                    Lifecycle::Hexen2(client) => Some(&**client),
                    Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                }
                .map(|client| client.playerclass);
                (slot.name.clone(), class, slot.old_frags, slot.colors)
            })
            .collect();
        {
            let Some(slot) = self.server.clients.get_mut(client) else {
                return Ok(());
            };
            let message = &mut slot.message;
            // "send all current names, colors, and frag counts": `SZ_Clear` first, so what
            // `ClientConnect` and `PutClientInServer` wrote to the client is dropped; Hexen II
            // cleared it before them (H2-29.4), and so does FTEQW (FTEBI-21.58).
            if !keeps_message {
                message.clear();
            }
            message.write_byte(SVC_TIME);
            message.write_float(time);
            for (i, (name, class, old_frags, colors)) in scores.iter().enumerate() {
                let i = i32::try_from(i).unwrap_or(0);
                message.write_byte(SVC_UPDATENAME);
                message.write_byte(i);
                message.write_string(name);
                if let Some(class) = class {
                    message.write_byte(SVC_UPDATECLASS);
                    message.write_byte(i);
                    message.write_byte(float_to_int(*class));
                }
                message.write_byte(SVC_UPDATEFRAGS);
                message.write_byte(i);
                message.write_short(*old_frags);
                message.write_byte(SVC_UPDATECOLORS);
                message.write_byte(i);
                message.write_byte(*colors);
            }
            for style in &styles {
                message.write_bytes(style);
            }
            for (stat, value) in stats {
                message.write_byte(SVC_UPDATESTAT);
                message.write_byte(stat);
                message.write_long(value);
            }
            message.write_bytes(&effects);
            message.write_byte(SVC_SETANGLE);
            for angle in angles {
                message.write_angle(angle);
            }
        }
        let msglen = self.server.messages.sizes().msglen;
        let mut data = self.server.messages.message(msglen, Overflow::Allowed);
        self.write_clientdata(client.edict(), &mut data, Inventory::InMessage)?;
        let Some(slot) = self.server.clients.get_mut(client) else {
            return Ok(());
        };
        slot.message.write_bytes(data.bytes());
        slot.message.write_byte(SVC_SIGNONNUM);
        slot.message.write_byte(SIGNON_BEGIN);
        slot.sendsignon = true;
        Ok(())
    }

    /// `Host_Begin_f` (NET-2.5), and the signon messages sent as one reliable packet: the
    /// local client answered each stage at once, so the datagrams start with the next
    /// frame.
    pub(crate) fn begin(&mut self, client: ClientId) {
        let Some(slot) = self.server.clients.get_mut(client) else {
            return;
        };
        if let Some(flags) = slot.quake_mut() {
            flags.spawned = true;
        }
        slot.sendsignon = false;
        if !slot.message.is_empty() {
            slot.send_message();
        }
    }

    // ---- each frame (NET-1, NET-3, NET-4) ----
}
