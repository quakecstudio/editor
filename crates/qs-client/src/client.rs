// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cl_main.c, CL_ClearState, CL_ReadFromServer

//! The client: what one player's side of the game knows, and what one frame does with it
//! (`docs/spec/engine/client.md`).
//!
//! [`Client::frame`] is the way in. It reads the server's messages, moves the entities to where
//! they stand now, and moves the lights, beams and particles. [`Client::scene`] and
//! [`Client::hud`] then give the renderer what to draw.
//!
//! Each file under `client/` holds one part of that. The parts Quake and its two sister games
//! share are here, and a question whose answer depends on the game is a method of [`GameState`].
//!
//! Implements CLIENT-1 to CLIENT-7, with PART and VIEW through their modules.

mod clock;
mod counts;
mod demo;
mod drawn;
mod error;
mod event;
mod fteqw;
mod game_state;
mod heard;
mod hexen2;
mod hud;
mod intermission;
mod level;
mod lights;
mod limits;
mod mission_packs;
mod player;
mod quake;
mod quakeworld;
mod readings;
mod relink;
mod scene;
mod scoreboard;
mod screen;
mod settings;
mod stuffed_text;
mod temp_entities;
mod view;

pub use self::error::ParseError;
pub use self::event::{Event, SoundRef, SoundStart};
pub use self::fteqw::{
    EffectSettings, ExplosionSprite, FteqwSettings, GlowLight, LinkSettings, TrackSettings,
    UpdateError,
};
pub use self::game_state::{GameState, GameStateError, GameStateMut};
#[cfg(test)]
pub(crate) use self::heard::HeardLines;
pub use self::heard::{HEARD_KEPT, HeardLine, HeardSound, SOUNDS_KEPT, Shown};
pub use self::hexen2::{
    BE_ON, BarSettings, BarTexts, Chunks, ClientEffect, DynamicLightSettings, EffectEntity,
    EffectEntityId, EffectRun, ExtraLights, FlashWay, H2_MAX_MODELS, H2_MAX_SOUNDS,
    H2_MAX_STATIC_ENTITIES, Hexen2, Hexen2Entity, IntermissionScreen, Intro, LightColors, Looks,
    Stream, StreamKind, StreamOwner, StringLine,
};
pub use self::hud::{BarLayout, Hud, Scores};
pub use self::intermission::IntermissionKind;
pub use self::limits::{
    CLIENT_MAX_BEAMS, CLIENT_MAX_DLIGHTS, CLIENT_MAX_EDICTS, CLIENT_MAX_LIGHTSTYLES,
    CLIENT_MAX_MODELS, CLIENT_MAX_SCOREBOARD, CLIENT_MAX_SOUNDS, CLIENT_MAX_STATIC_ENTITIES,
    CLIENT_MAX_TEMP_ENTITIES, CLIENT_MAX_VISEDICTS, ClientLimits,
};
pub use self::mission_packs::{MissionPack, MissionPacks};
pub use self::player::{CLIENT_DEFAULT_VIEWHEIGHT, CLIENT_MAX_STATS, stat};
pub use self::quake::CLIENT_LERP_RESET_GAP;
pub use self::quakeworld::{
    PlayerNum, QW_MAX_EDICTS, QuakeWorld, QuakeWorldDemo, QuakeWorldSettings, Role, SKIN_HEIGHT,
    SKIN_WIDTH, SkinFault, SkinPic, Stage,
};
pub use self::readings::SentEntity;
pub use self::relink::{CLIENT_LERP_MAX_GAP, CLIENT_ROTATE_SPEED, CLIENT_TELEPORT_DISTANCE};
pub use self::scoreboard::{Score, Standing, Whose};
pub use self::temp_entities::{
    CLIENT_BEAM_MODELS, CLIENT_BEAM_STEP, CLIENT_BEAM_TIME, CLIENT_TENT_SOUNDS,
};
pub use demo::{
    DEMO_MAX_MESSAGE, DEMO_NO_ANGLES, DEMO_NO_TRACK, Demo, DemoError, DemoFrame, DemoFrameError,
    DemoMessage, DemoPace, DemoRecorder, DemoState, DemoTrack,
};

use self::clock::Clock;
use self::counts::Counts;
use self::drawn::Drawn;
use self::heard::Heard;
use self::level::Level;
use self::lights::Lights;
use self::player::Player;
use self::screen::Screen;
use self::settings::Settings;
use self::temp_entities::Beam;
use qs_sim::protocol::Protocol;

use crate::entity::Entity;
use crate::models::{Models, Random};
use crate::particles::Particles;
use crate::view::ViewState;

/// `SIGNONS` (CLIENT-1.5).
pub const CLIENT_SIGNONS: i32 = 4;

/// A model's precache index, `cl.model_precache`'s (CLIENT-1.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelIndex(usize);

impl ModelIndex {
    /// No model: precache index 0.
    pub const NONE: Self = Self(0);

    /// Precache index `index`.
    #[must_use]
    pub const fn new(index: usize) -> Self {
        Self(index)
    }

    /// The precache index.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// The client's state, `client_state_t` and the arrays beside it (CLIENT-1 to CLIENT-7). A
/// clone is the client as an agent's checkpoint keeps it (AGPLAY-3.5).
#[derive(Clone, Debug)]
pub struct Client {
    game: MissionPacks,
    /// The limits it keeps to (CLIENT-8).
    limits: ClientLimits,
    /// `cl.protocol` and `cl.protocolflags`, from the serverinfo (CLIENT-9.1).
    protocol: Protocol,
    /// Its game's own state, fixed when it is made: QuakeWorld's (QW-14), Hexen II's (H2-18),
    /// or none for Quake's.
    state: GameState,
    /// What FTE's server tells besides its game's own messages, none for any other engine's.
    fteqw: Option<fteqw::Told>,
    /// `cls.signon`.
    signon: i32,
    /// A playing demo's view angles and pace (CLIENT-10.6), none while none plays.
    playback: Option<demo::Playback>,
    clock: Clock,
    settings: Settings,
    player: Player,
    level: Level,
    entities: Vec<Entity>,
    statics: Vec<Entity>,
    lights: Lights,
    beams: Vec<Beam>,
    particles: Particles,
    view: ViewState,
    drawn: Drawn,
    screen: Screen,
    heard: Heard,
    counts: Counts,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(MissionPacks::Standard)
    }
}

impl Client {
    /// A client with nothing connected, `CL_ClearState` (CLIENT-1.1).
    #[must_use]
    pub fn new(game: MissionPacks) -> Self {
        Self::with_limits(game, ClientLimits::default())
    }

    /// A client of `game` keeping to `limits` (CLIENT-8).
    #[must_use]
    pub fn with_limits(game: MissionPacks, limits: ClientLimits) -> Self {
        Self {
            game,
            limits,
            protocol: Protocol::NETQUAKE,
            state: GameState::Quake,
            fteqw: None,
            signon: 0,
            playback: None,
            clock: Clock::default(),
            settings: Settings::default(),
            player: Player::default(),
            level: Level::default(),
            entities: Vec::new(),
            statics: Vec::new(),
            lights: Lights::new(limits.dlights),
            beams: vec![Beam::default(); limits.beams],
            particles: Particles::default(),
            view: ViewState::default(),
            drawn: Drawn::default(),
            screen: Screen::default(),
            heard: Heard::default(),
            counts: Counts::default(),
        }
    }

    /// `CL_ClearState`: every slot, light, style, temporary entity and beam zeroed
    /// (CLIENT-1.1); the particles cleared as a new map does (PART-1.1).
    fn clear_state(&mut self) {
        *self = Self {
            // CLIENT-10.6: that a demo plays is the client's whole run's, `cls.demoplayback`; the
            // angles of its messages are the cleared state's, `cl.mviewangles`.
            playback: self.playback.map(|playback| demo::Playback {
                mviewangles: [demo::DEMO_NO_ANGLES; 2],
                pace: playback.pace,
                hold: playback.hold,
            }),
            clock: self.clock.cleared(),
            settings: self.settings,
            view: self.view.cleared(),
            screen: self.screen.cleared(),
            heard: core::mem::take(&mut self.heard).before_next_level(),
            counts: core::mem::take(&mut self.counts).cleared(),
            fteqw: self.fteqw.as_ref().map(|_| fteqw::Told::default()),
            ..Self::with_limits(self.game, self.limits)
        };
        self.particles.clear();
    }

    /// A new client of the server this one plays on, which has read nothing: of the same game,
    /// and a QuakeWorld client for the same map when this one is one (QW-14).
    #[must_use]
    pub fn for_same_server(&self) -> Self {
        let client = match &self.state {
            GameState::QuakeWorld(qw) => {
                let mut client = Self::quake_world(self.game, qw.map_check(), qw.qport());
                if let Some(new) = match &mut client.state {
                    GameState::QuakeWorld(state) => Some(&mut **state),
                    GameState::Quake | GameState::Hexen2(_) => None,
                } {
                    new.share_files(qw);
                }
                client
            }
            GameState::Hexen2(h2) => Self::hexen2(h2.edition(), h2.mission_pack()),
            GameState::Quake => Self::new(self.game),
        };
        match self.fteqw {
            Some(_) => client.on_fteqw_server(),
            None => client,
        }
    }

    /// The game it plays (CLIENT-3.4), which a client made for the same server takes.
    #[must_use]
    pub const fn game(&self) -> MissionPacks {
        self.game
    }

    /// `CL_ReadFromServer` and the frame's work after it: the clock advances by `frametime`,
    /// each of `packets` is read (CLIENT-1.4), the entities are relinked (CLIENT-5), the
    /// temporary entities built (CLIENT-6.4), the lights decayed (CLIENT-5.7), the
    /// particles moved (PART-3.1) and the view built (VIEW-3, VIEW-4). The events the
    /// messages raised are returned for the host.
    ///
    /// # Errors
    ///
    /// [`ParseError`] when a message cannot be read; the client's state is then as far as
    /// the message got, as id's `Host_Error` leaves it.
    pub fn frame(
        &mut self,
        frametime: f32,
        packets: &[Vec<u8>],
        models: &mut dyn Models,
        rand: &mut dyn Random,
    ) -> Result<Vec<Event>, ParseError> {
        match &self.state {
            GameState::QuakeWorld(_) => self.frame_quakeworld(frametime, packets, models, rand),
            GameState::Quake | GameState::Hexen2(_) => {
                self.frame_quake(frametime, packets, models, rand)
            }
        }
    }

    /// Quake's frame, which is Hexen II's too.
    fn frame_quake(
        &mut self,
        frametime: f32,
        packets: &[Vec<u8>],
        models: &mut dyn Models,
        rand: &mut dyn Random,
    ) -> Result<Vec<Event>, ParseError> {
        self.screen_error()?;
        self.advance(frametime);
        let mut events = Vec::new();
        for packet in packets {
            // VIEW-7.4: "`cl.last_received_message = realtime;`" for each message read.
            self.screen.state.received();
            self.read_message(packet, models, rand, &mut events)?;
        }
        self.finish_frame(rand, &mut events)?;
        Ok(events)
    }

    /// H2-24.5: a `Host_Error` the last screen raised, which stops the next frame, recorded or
    /// not.
    fn screen_error(&mut self) -> Result<(), ParseError> {
        self.state.take_screen_error().map_or(Ok(()), Err)
    }

    /// The start of a frame: the clock advances by `frametime`.
    fn advance(&mut self, frametime: f32) {
        self.clock.old_time = self.clock.time;
        self.clock.time += frametime;
        self.clock.frametime = frametime;
        self.screen.state.advance(frametime);
        self.tick_fteqw(frametime);
    }

    /// The frame's work once its messages are read: the relink, the temporary entities, the
    /// lights, the particles, Hexen II's client effects, the palette and the centre print,
    /// for the `events` they raised.
    ///
    /// # Errors
    ///
    /// What Hexen II's client effects return.
    fn finish_frame(
        &mut self,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        self.relink_entities(rand);
        let mut tempents = self.update_temp_entities(rand);
        // H2-21.7: `CL_UpdateTEnts`, Hexen II's streams.
        tempents = tempents.saturating_add(self.update_streams_hexen2(rand));
        if self.state.counts_devstats() {
            self.count_frame(tempents);
        }
        self.finish_quakeworld();
        self.show_staying_effects(rand);
        self.draw_model_effects();
        self.lights.decay(&self.clock);
        self.update_particles(rand)?;
        self.update_palette();
        self.note(events);
        // `SCR_CheckDrawCenterString`: "`scr_centertime_off -= host_frametime;`" (HUD-3.2).
        self.screen.center.advance(self.clock.frametime);
        // VIEW-7.13: `Con_DWarning`, "`if (!developer.value) return;`".
        let warnings = core::mem::take(&mut self.counts.warnings);
        if self.settings.screen.developer != 0.0 {
            events.extend(warnings.into_iter().map(Event::Print));
        }
        Ok(())
    }

    /// The particles moved (PART-3.1), and Hexen II's client effects after its own.
    fn update_particles(&mut self, rand: &mut dyn Random) -> Result<(), ParseError> {
        let frametime = self.clock.time - self.clock.old_time;
        let step = (self.clock.time, frametime, self.settings.gravity);
        match &mut self.state {
            GameState::Hexen2(h2) => {
                let level = &self.level;
                h2.particles.update(rand, step, &|p| level.leaf_contents(p));
                // The ones of FTE's effects are Quake's.
                let (time, frametime, gravity) = step;
                self.particles.update(time, frametime, gravity);
                // H2-21.4: `CL_UpdateEffects` after `R_UpdateParticles`.
                self.update_effects_hexen2(rand)
            }
            GameState::Quake | GameState::QuakeWorld(_) => {
                let (time, frametime, gravity) = step;
                self.particles.update(time, frametime, gravity);
                Ok(())
            }
        }
    }

    /// Keeps what `events` showed the player and played to them.
    fn note(&mut self, events: &[Event]) {
        for event in events {
            match event {
                Event::CenterPrint(text) => {
                    self.screen
                        .center
                        .set(text, self.clock.time, self.settings.screen.centertime);
                    self.heard.lines.read(Shown::Centre, text);
                }
                Event::Print(text) => self.heard.lines.read(Shown::Console, text),
                Event::NewMap { sounds, .. } => self.heard.sounds.names.clone_from(sounds),
                Event::PrecacheSound { index, name } => self.heard.sounds.add_name(*index, name),
                Event::Sound(start) => self.heard.sounds.start(self.level.viewentity, start),
                _ => {}
            }
        }
    }

    /// `CL_ParseServerMessage`: one packet's commands, by Hexen II's reader for its client
    /// (H2-18.1), else by Quake's (CLIENT-1.4); a live frame, a recorded one and a demo's read
    /// alike.
    fn read_message(
        &mut self,
        bytes: &[u8],
        models: &mut dyn Models,
        rand: &mut dyn Random,
        events: &mut Vec<Event>,
    ) -> Result<(), ParseError> {
        match &self.state {
            GameState::Hexen2(_) => self.read_message_hexen2(bytes, models, rand, events),
            GameState::Quake | GameState::QuakeWorld(_) => {
                self.read_message_quake(bytes, models, rand, events)
            }
        }
    }
}
