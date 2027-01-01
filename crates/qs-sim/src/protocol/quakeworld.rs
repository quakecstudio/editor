// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/protocol.h, PROTOCOL_VERSION, svc_bad, svc_nop, svc_disconnect, svc_updatestat, svc_setview, svc_sound, svc_print, svc_stufftext, svc_setangle, svc_serverdata, svc_lightstyle, svc_updatefrags, svc_stopsound, svc_damage, svc_spawnstatic, svc_spawnbaseline, svc_temp_entity, svc_setpause, svc_centerprint, svc_killedmonster, svc_foundsecret, svc_spawnstaticsound, svc_intermission, svc_finale, svc_cdtrack, svc_sellscreen, svc_smallkick, svc_bigkick, svc_updateping, svc_updateentertime, svc_updatestatlong, svc_muzzleflash, svc_updateuserinfo, svc_download, svc_playerinfo, svc_nails, svc_chokecount, svc_modellist, svc_soundlist, svc_packetentities, svc_deltapacketentities, svc_maxspeed, svc_entgravity, svc_setinfo, svc_serverinfo, svc_updatepl, CM_ANGLE1, CM_ANGLE3, CM_FORWARD, CM_SIDE, CM_UP, CM_BUTTONS, CM_IMPULSE, CM_ANGLE2, clc_bad, clc_nop, clc_move, clc_stringcmd, clc_delta, clc_tmove, clc_upload, PF_MSEC, PF_COMMAND, PF_VELOCITY1, PF_VELOCITY2, PF_VELOCITY3, PF_MODEL, PF_SKINNUM, PF_EFFECTS, PF_WEAPONFRAME, PF_DEAD, PF_GIB, PF_NOGRAV, U_ORIGIN1, U_ORIGIN2, U_ORIGIN3, U_ANGLE2, U_FRAME, U_REMOVE, U_MOREBITS, U_ANGLE1, U_ANGLE3, U_MODEL, U_COLORMAP, U_SKIN, U_EFFECTS, U_SOLID, SND_VOLUME, SND_ATTENUATION, DEFAULT_SOUND_PACKET_VOLUME, DEFAULT_SOUND_PACKET_ATTENUATION, TE_SPIKE, TE_SUPERSPIKE, TE_GUNSHOT, TE_EXPLOSION, TE_TAREXPLOSION, TE_LIGHTNING1, TE_LIGHTNING2, TE_WIZSPIKE, TE_KNIGHTSPIKE, TE_LIGHTNING3, TE_LAVASPLASH, TE_TELEPORT, TE_BLOOD, TE_LIGHTNINGBLOOD, UPDATE_BACKUP, UPDATE_MASK, MAX_PACKET_ENTITIES, MAX_CLIENTS, S2C_CHALLENGE, S2C_CONNECTION, A2A_PING, A2A_ACK, A2A_NACK, A2C_PRINT, A2C_CLIENT_COMMAND
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/bothdefs.h, MAX_MSGLEN, STAT_HEALTH, STAT_WEAPON, STAT_AMMO, STAT_ARMOR, STAT_SHELLS, STAT_NAILS, STAT_ROCKETS, STAT_CELLS, STAT_ACTIVEWEAPON, STAT_TOTALSECRETS, STAT_TOTALMONSTERS, STAT_SECRETS, STAT_MONSTERS, STAT_ITEMS, MAX_CL_STATS

//! QuakeWorld's protocol 28 (`docs/spec/quakeworld.md`, QW-12.8): the numbers of the messages
//! its server and clients send and the bits of their updates, as `QW/client/protocol.h`
//! defines them for both.

use qc_builtins::engine_state::Precache;

use super::fteqw::{SVC_MODELLIST_SHORT, SVC_SOUNDLIST_SHORT};

/// `PROTOCOL_VERSION`.
pub const PROTOCOL_VERSION: i32 = 28;

/// The first word of an out-of-band packet, `-1`, the sequence no link has (QW-21.2).
pub const OUT_OF_BAND: [u8; 4] = [0xff; 4];
/// The out-of-band messages (QW-21), each the byte after the header.
pub const S2C_CHALLENGE: u8 = b'c';
pub const S2C_CONNECTION: u8 = b'j';
pub const A2A_PING: u8 = b'k';
pub const A2A_ACK: u8 = b'l';
pub const A2A_NACK: u8 = b'm';
pub const A2C_PRINT: u8 = b'n';
pub const A2C_CLIENT_COMMAND: u8 = b'B';

/// The server's messages, `svc_*`.
pub const SVC_BAD: u8 = 0;
pub const SVC_NOP: u8 = 1;
pub const SVC_DISCONNECT: u8 = 2;
pub const SVC_UPDATESTAT: u8 = 3;
pub const SVC_SETVIEW: u8 = 5;
pub const SVC_SOUND: u8 = 6;
pub const SVC_PRINT: u8 = 8;
pub const SVC_STUFFTEXT: u8 = 9;
pub const SVC_SETANGLE: u8 = 10;
pub const SVC_SERVERDATA: u8 = 11;
pub const SVC_LIGHTSTYLE: u8 = 12;
pub const SVC_UPDATEFRAGS: u8 = 14;
pub const SVC_STOPSOUND: u8 = 16;
pub const SVC_DAMAGE: u8 = 19;
pub const SVC_SPAWNSTATIC: u8 = 20;
pub const SVC_SPAWNBASELINE: u8 = 22;
pub const SVC_TEMP_ENTITY: u8 = 23;
pub const SVC_SETPAUSE: u8 = 24;
pub const SVC_CENTERPRINT: u8 = 26;
pub const SVC_KILLEDMONSTER: u8 = 27;
pub const SVC_FOUNDSECRET: u8 = 28;
pub const SVC_SPAWNSTATICSOUND: u8 = 29;
pub const SVC_INTERMISSION: u8 = 30;
pub const SVC_FINALE: u8 = 31;
pub const SVC_CDTRACK: u8 = 32;
pub const SVC_SELLSCREEN: u8 = 33;
pub const SVC_SMALLKICK: u8 = 34;
pub const SVC_BIGKICK: u8 = 35;
pub const SVC_UPDATEPING: u8 = 36;
pub const SVC_UPDATEENTERTIME: u8 = 37;
pub const SVC_UPDATESTATLONG: u8 = 38;
pub const SVC_MUZZLEFLASH: u8 = 39;
pub const SVC_UPDATEUSERINFO: u8 = 40;
pub const SVC_DOWNLOAD: u8 = 41;
pub const SVC_PLAYERINFO: u8 = 42;
pub const SVC_NAILS: u8 = 43;
pub const SVC_CHOKECOUNT: u8 = 44;
pub const SVC_MODELLIST: u8 = 45;
pub const SVC_SOUNDLIST: u8 = 46;
pub const SVC_PACKETENTITIES: u8 = 47;
pub const SVC_DELTAPACKETENTITIES: u8 = 48;
pub const SVC_MAXSPEED: u8 = 49;
pub const SVC_ENTGRAVITY: u8 = 50;
pub const SVC_SETINFO: u8 = 51;
pub const SVC_SERVERINFO: u8 = 52;
pub const SVC_UPDATEPL: u8 = 53;

/// The bits of a command's delta, `CM_*` (QW-11.5).
/// `CM_ANGLE1`.
pub const CM_ANGLE1: u8 = 1 << 0;
/// `CM_ANGLE3`.
pub const CM_ANGLE3: u8 = 1 << 1;
/// `CM_FORWARD`.
pub const CM_FORWARD: u8 = 1 << 2;
/// `CM_SIDE`.
pub const CM_SIDE: u8 = 1 << 3;
/// `CM_UP`.
pub const CM_UP: u8 = 1 << 4;
/// `CM_BUTTONS`.
pub const CM_BUTTONS: u8 = 1 << 5;
/// `CM_IMPULSE`.
pub const CM_IMPULSE: u8 = 1 << 6;
/// `CM_ANGLE2`.
pub const CM_ANGLE2: u8 = 1 << 7;
/// The angle bits, `angles[0]` to `angles[2]`.
pub const CM_ANGLES: [u8; 3] = [CM_ANGLE1, CM_ANGLE2, CM_ANGLE3];
/// The move bits, `forwardmove`, `sidemove` and `upmove`.
pub const CM_MOVES: [u8; 3] = [CM_FORWARD, CM_SIDE, CM_UP];

/// The client's messages, `clc_*`.
pub const CLC_BAD: u8 = 0;
pub const CLC_NOP: u8 = 1;
pub const CLC_MOVE: u8 = 3;
pub const CLC_STRINGCMD: u8 = 4;
pub const CLC_DELTA: u8 = 5;
pub const CLC_TMOVE: u8 = 6;
pub const CLC_UPLOAD: u8 = 7;

/// `svc_playerinfo`'s flags, `PF_*`.
pub const PF_MSEC: i32 = 1 << 0;
pub const PF_COMMAND: i32 = 1 << 1;
pub const PF_VELOCITY1: i32 = 1 << 2;
pub const PF_VELOCITY2: i32 = 1 << 3;
pub const PF_VELOCITY3: i32 = 1 << 4;
pub const PF_MODEL: i32 = 1 << 5;
pub const PF_SKINNUM: i32 = 1 << 6;
pub const PF_EFFECTS: i32 = 1 << 7;
pub const PF_WEAPONFRAME: i32 = 1 << 8;
pub const PF_DEAD: i32 = 1 << 9;
pub const PF_GIB: i32 = 1 << 10;
pub const PF_NOGRAV: i32 = 1 << 11;

/// A packet entity's bits, `U_*`: the first nine bits of the short are the entity's number.
pub const U_ORIGIN1: i32 = 1 << 9;
pub const U_ORIGIN2: i32 = 1 << 10;
pub const U_ORIGIN3: i32 = 1 << 11;
pub const U_ANGLE2: i32 = 1 << 12;
pub const U_FRAME: i32 = 1 << 13;
pub const U_REMOVE: i32 = 1 << 14;
pub const U_MOREBITS: i32 = 1 << 15;
/// The bits of the byte after the short, when `U_MOREBITS` is set.
pub const U_ANGLE1: i32 = 1 << 0;
pub const U_ANGLE3: i32 = 1 << 1;
pub const U_MODEL: i32 = 1 << 2;
pub const U_COLORMAP: i32 = 1 << 3;
pub const U_SKIN: i32 = 1 << 4;
pub const U_EFFECTS: i32 = 1 << 5;
pub const U_SOLID: i32 = 1 << 6;
/// The number's bits of the short, `511`: `SV_WriteDelta`'s `to->number | (bits&~511)` and
/// `CL_ParsePacketEntities`' `newnum = word&511;`.
pub const U_NUMBER_MASK: i32 = 511;

/// `svc_sound`'s channel bits, `SND_*`.
pub const SND_VOLUME: i32 = 1 << 15;
pub const SND_ATTENUATION: i32 = 1 << 14;
/// `DEFAULT_SOUND_PACKET_VOLUME`.
pub const DEFAULT_SOUND_PACKET_VOLUME: i32 = 255;
/// `DEFAULT_SOUND_PACKET_ATTENUATION`.
pub const DEFAULT_SOUND_PACKET_ATTENUATION: f32 = 1.0;

/// `svc_temp_entity`'s kinds, `TE_*`.
pub const TE_SPIKE: u8 = 0;
pub const TE_SUPERSPIKE: u8 = 1;
pub const TE_GUNSHOT: u8 = 2;
pub const TE_EXPLOSION: u8 = 3;
pub const TE_TAREXPLOSION: u8 = 4;
pub const TE_LIGHTNING1: u8 = 5;
pub const TE_LIGHTNING2: u8 = 6;
pub const TE_WIZSPIKE: u8 = 7;
pub const TE_KNIGHTSPIKE: u8 = 8;
pub const TE_LIGHTNING3: u8 = 9;
pub const TE_LAVASPLASH: u8 = 10;
pub const TE_TELEPORT: u8 = 11;
pub const TE_BLOOD: u8 = 12;
pub const TE_LIGHTNINGBLOOD: u8 = 13;

/// `UPDATE_BACKUP`, the frames each side keeps, indexed by sequence `& UPDATE_MASK`.
pub const UPDATE_BACKUP: usize = 64;
/// `UPDATE_MASK`.
pub const UPDATE_MASK: u32 = 63;
/// `MAX_PACKET_ENTITIES`, the entities of a packet besides the nails.
pub const MAX_PACKET_ENTITIES: usize = 64;
/// `MAX_CLIENTS`.
pub const MAX_CLIENTS: usize = 32;
/// `MAX_MSGLEN`, a message's bytes.
pub const MAX_MSGLEN: usize = 1450;

/// The names that `SV_Soundlist_f` or `SV_Modellist_f` sends, a part at a time (QW-13.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrecacheList {
    Sounds,
    Models,
}

impl PrecacheList {
    /// The bytes that begin a part which follows `names` names. Past 255 names they are FTE's
    /// message, which has a short for the number (FTEBI-30.10).
    #[must_use]
    pub fn start(self, names: usize) -> Vec<u8> {
        let (list, long_list) = match self {
            Self::Sounds => (SVC_SOUNDLIST, SVC_SOUNDLIST_SHORT),
            Self::Models => (SVC_MODELLIST, SVC_MODELLIST_SHORT),
        };
        match (u8::try_from(names), u16::try_from(names)) {
            (Ok(names), _) => vec![list, names],
            (Err(_), Ok(names)) => {
                let [low, high] = names.to_le_bytes();
                vec![long_list, low, high]
            }
            // No list is as long: a client asked for a part that there is not.
            (Err(_), Err(_)) => vec![list, 0],
        }
    }

    /// The byte that ends a part with another after it, `names` names having been sent: the low
    /// byte of their number, and 255 for one of 0, which would end the list (FTEBI-30.10).
    #[must_use]
    pub fn next(names: usize) -> u8 {
        let [low, ..] = names.to_le_bytes();
        if low == 0 { u8::MAX } else { low }
    }

    /// The server's list of these names.
    pub(crate) const fn precache(self) -> Precache {
        match self {
            Self::Sounds => Precache::Sound,
            Self::Models => Precache::Model,
        }
    }
}

/// The stats, `STAT_*`.
pub const STAT_HEALTH: usize = 0;
pub const STAT_WEAPON: usize = 2;
pub const STAT_AMMO: usize = 3;
pub const STAT_ARMOR: usize = 4;
pub const STAT_SHELLS: usize = 6;
pub const STAT_NAILS: usize = 7;
pub const STAT_ROCKETS: usize = 8;
pub const STAT_CELLS: usize = 9;
pub const STAT_ACTIVEWEAPON: usize = 10;
pub const STAT_TOTALSECRETS: usize = 11;
pub const STAT_TOTALMONSTERS: usize = 12;
pub const STAT_SECRETS: usize = 13;
pub const STAT_MONSTERS: usize = 14;
pub const STAT_ITEMS: usize = 15;
/// `MAX_CL_STATS`.
pub const MAX_CL_STATS: usize = 32;
