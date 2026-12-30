// SPDX-License-Identifier: GPL-3.0-or-later

//! The level being played: its server, the player's client, and what they are drawn and heard
//! with. The window and the run with no window each hold one, and play it by the same methods:
//! the player's move, the console's commands, the settings, and what the server sent.

use std::sync::Arc;
use std::time::Duration;

use qc_edict::EdictNumber;
use qc_vm::convert::double_to_float;
use qs_bsp::Submodel;
use qs_client::{
    Client, DemoFrameError, Event, FteqwSettings, GameState, Hud, KeyDest, ModelIndex, QuakeWorld,
    Scene, Scores, SoundEntity,
};
use qs_render::{Camera, MapCallback, MapMesh, ModelFrame, Play, SurfaceSettings, View, map_scene};
use qs_sim::ClientCommand;
use qs_sim::client_program::{Drawing, DrawnAs, Playback};
use qs_sim::fteqw_network::SolidSize;
use qs_sim::input::{Input, MoveSettings};
use qs_units::{Bounds, Vec3};

use crate::args::Args;
use crate::audio::{Audio, Hearing};
use crate::client_program::ProgramDrawing;
use crate::contents::contents_at;
use crate::demos::{DemoHost, Demos, Started};
use crate::game::{Game, PendingSwap};
use crate::load::{ClientLink, GameFiles, WorldMesh};
use crate::map_bsp::MapBsp;
use crate::rand::Rand;
use crate::rsshot::RemoteShot;
use crate::seats::Loopback;
use crate::settings::HostSettings;
use crate::window::frametime_f32;

/// A level being played.
pub(crate) struct PlayedLevel {
    /// The map's name, `maps/<map>.bsp`'s.
    pub(crate) map: String,
    /// The server, with its bots, and what the IDE asks of it.
    pub(crate) game: Game,
    /// The first player's client.
    pub(crate) client: Client,
    /// What a frame is drawn from: the map's mesh, its renderer's assets and the BSP.
    pub(crate) mesh: MapMesh,
    pub(crate) play: Play,
    pub(crate) bsp: MapBsp,
    /// Where the player starts.
    pub(crate) camera: Camera,
    pub(crate) audio: Audio,
    pub(crate) files: GameFiles,
    pub(crate) rand: Rand,
    /// What the map's first client frame printed for the console: the server's version line,
    /// the divider and the level's name (CLIENT-1.7).
    pub(crate) printed: Vec<Vec<u8>>,
    /// Whether `client` is the level's own or the last level's, kept (QW-22.4).
    pub(crate) client_link: ClientLink,
    /// The demo being recorded and the one being played (CLIENT-10). The recorder of a host
    /// that starts on this map holds the messages of its connection, so `record` can start
    /// after it (CLIENT-10.2). A host that came here from another level keeps the demos it had.
    pub(crate) demos: Demos,
    /// The buttons and the impulse that the keys and the console hold (INPUT-2.1).
    pub(crate) input: Input,
    /// The texture mode in use and the setting's text it was read from (REND-13.16).
    pub(crate) surfaces: SurfaceSettings,
    /// A `snap` waiting for the next frame drawn (QW-18.7).
    pub(crate) remote_shot: RemoteShot,
}

/// From where a frame is seen.
#[derive(Clone, Copy, Debug)]
pub(crate) enum FrameEye {
    /// From where the player sees, or where the client's program looks from.
    Players,
    /// From where the scene says, though that is not the player's view.
    Turned,
    /// From the free camera, this long after the start.
    Free(Duration),
}

impl PlayedLevel {
    /// QW-22.4: a level that kept the clients is played by the host's client, `client`, which
    /// goes on sending the new map's `checksum2`; the client made for the level takes its
    /// place there, to be dropped with the level it leaves. A level's own client has read nothing
    /// that a digest of `game`, the level left, gave.
    pub(crate) fn keep_client(&mut self, game: &mut Game, client: &mut Client) {
        if self.client_link == ClientLink::Connected {
            game.client_made();
        }
        if self.client_link == ClientLink::Kept {
            core::mem::swap(&mut self.client, client);
            if let Some(check) = match client.game_state() {
                GameState::QuakeWorld(state) => Some(&**state),
                GameState::Quake | GameState::Hexen2(_) => None,
            }
            .map(QuakeWorld::map_check)
            {
                self.client.set_map_check(check);
            }
        }
    }

    /// Lends the client's program what it runs on, until [`Self::settle_program`].
    fn lend_program(&mut self) {
        let playback = if self.demos.playing() {
            Playback::Demo
        } else {
            Playback::Live
        };
        if let Some(program) = &mut self.files.program {
            program.begin(self.game.world(), &self.client, playback);
        }
    }

    /// Does what the client's program asked for since [`Self::lend_program`].
    fn settle_program(&mut self) {
        if let Some(program) = &mut self.files.program {
            program.end(&mut self.game);
        }
    }

    /// Has the client's program draw a frame, on a screen of `pixels`, while the keys go to `dest`.
    /// `None` without a program. The client's own scene comes before it.
    pub(crate) fn draw_program(
        &mut self,
        pixels: [u32; 2],
        dest: KeyDest,
    ) -> Option<ProgramDrawing> {
        let pixels = pixels.map(|size| double_to_float(f64::from(size)));
        self.lend_program();
        let drawing = self
            .files
            .program
            .as_mut()
            .and_then(|program| program.draw(&mut self.client, pixels, dest));
        self.settle_program();
        drawing
    }

    /// The frame of `scene` that `asked` asks for, with what `drawing` says that the client's
    /// program draws.
    pub(crate) fn frame(
        &mut self,
        mut scene: Scene,
        mut hud: Hud,
        drawing: Option<&ProgramDrawing>,
        (aspect, eye): (f32, FrameEye),
    ) -> MapCallback {
        if let Some(drawing) = drawing {
            drawing.take_from(&mut hud);
        }
        // The program's scenes are of the player's view: a camera that is elsewhere sees none.
        let drawings = match (&eye, drawing) {
            (FrameEye::Players, Some(drawing)) => &*drawing.asked.drawings,
            (FrameEye::Turned | FrameEye::Free(..), _) | (FrameEye::Players, None) => &[],
        };
        let programs = drawings.iter().filter_map(|drawing| match drawing {
            Drawing::Scene(scene) => Some(&**scene),
            Drawing::Polygons(_)
            | Drawing::Text(_)
            | Drawing::Clip(_)
            | Drawing::Image(..)
            | Drawing::Texture(_)
            | Drawing::Remap(..) => None,
        });
        let programs: Vec<_> = programs.collect();
        let parts = programs.iter();
        let parts: Vec<_> = parts
            .map(|program| self.client.parts_of(&scene, program))
            .collect();
        let shown = map_scene(drawings);
        let shown = shown.and_then(|shown| {
            let mut scenes = programs.iter().zip(&parts);
            scenes.find(|(program, _)| core::ptr::eq(**program, shown))
        });
        if let Some((program, parts)) = shown {
            self.client
                .show_program_scene(&mut scene, program, parts.clone());
            let contents = contents_at(self.bsp.bsp(), scene.view.origin);
            self.client.tint(&mut scene, contents);
        }
        let mut callback = self
            .play
            .frame(&scene, &hud, self.bsp.bsp(), &mut self.mesh, aspect);
        if let FrameEye::Free(time) = eye {
            let mut view = View::new(
                self.camera.clip_from_world(aspect),
                self.camera.origin,
                time.as_secs_f32(),
            );
            view.fog = callback.view.fog;
            view.screen = callback.view.screen;
            callback.view = view;
            callback.weapon = ModelFrame::default();
            scene.view.angles = [self.camera.pitch.get(), self.camera.yaw.get(), 0.0];
            scene
                .drawn
                .retain(|drawn| !drawn.drawn_as.has(DrawnAs::WEAPON));
        }
        if let Some(program) = &self.files.program {
            let drawing = drawing.filter(|_| matches!(eye, FrameEye::Players));
            let painted = program.paint(drawing, (&callback, &scene), &parts);
            callback.show(Arc::new(painted));
        }
        callback
    }

    /// Ends the program of `old`, the level that this one follows (CSM-33.6).
    pub(crate) fn end_program_of(&mut self, old: &mut Self) {
        if let Some(program) = &mut old.files.program {
            program.begin(self.game.world(), &old.client, Playback::Live);
            program.shut_down();
            program.end(&mut self.game);
        }
    }

    /// The player's move for a frame of `seconds` (INPUT-2): the buttons held, the mouse's
    /// `motion` and the settings turn the view from `looking`, its pitch and yaw, and make the
    /// command for the next server frame, as `CL_AdjustAngles`, `CL_BaseMove` and `IN_MouseMove`
    /// do. The pitch and yaw the player looks at then.
    pub(crate) fn steer(&mut self, seconds: f32, looking: [f32; 2], motion: [f32; 2]) -> [f32; 2] {
        // AGPLAY-1.3: the bridge's `input` turns the view before the move.
        let turn = self.game.take_turn();
        let [pitch, yaw] = turn.map_or(looking, |turn| turn.applied(looking));
        let world = self.game.world();
        let settings = MoveSettings::read(&|name| world.setting(name).unwrap_or(0.0));
        let mut angles = [pitch, yaw, 0.0];
        let (cmd, drift) = self.input.frame(&settings, seconds, &mut angles, motion);
        let mut cmd = self.game.steered(cmd);
        // H2-17.6: the inventory slot the status bar chose rides with the move.
        self.client.select_into(&mut cmd);
        self.client.set_viewangles(angles);
        // AGPLAY-1.12: a turn stops the pitch drift, as a look key does.
        if drift.stop || turn.is_some() {
            self.client.stop_pitch_drift();
        }
        if drift.start {
            self.client.start_pitch_drift();
        }
        // QuakeWorld's client asks its program of each command as it sends it.
        match self.client.game_state() {
            GameState::QuakeWorld(_) => {}
            GameState::Quake | GameState::Hexen2(_) => {
                self.lend_program();
                if let Some(program) = &mut self.files.program {
                    program.change_input(&self.client, seconds, &mut cmd);
                }
                self.settle_program();
            }
        }
        self.client.set_move(cmd);
        Loopback::FIRST.send(self.game.world_mut(), cmd);
        let [pitch, yaw, _] = angles;
        [pitch, yaw]
    }

    /// Runs a demo command the console met (CLIENT-10).
    pub(crate) fn demo_command(&mut self, args: &Args, command: &ClientCommand) -> Started {
        let files = &self.files;
        let mut host = DemoHost {
            args,
            game: &mut self.game,
            client: &mut self.client,
            read: &|name| files.read(name),
        };
        self.demos.command(command, &mut host)
    }

    /// Runs a command of the client's that the console met, with the keys going to `dest`
    /// (CON-6.1). What it prints is in the events. The commands of the console on the screen, the
    /// menus, the bindings and the demos do nothing here: they are the host's.
    pub(crate) fn client_command(
        &mut self,
        args: &Args,
        command: ClientCommand,
        dest: KeyDest,
    ) -> Vec<Event> {
        match command {
            // H2-27.15: `CL_Disconnect_f`, every sound and the music stopped, the demos
            // `CL_Disconnect` stops, and the server shut down.
            ClientCommand::Disconnect => {
                let _started = self.demo_command(args, &command);
                self.audio.stop_everything();
                self.game.shut_down_server();
            }
            ClientCommand::Impulse(n) => self.input.set_impulse(n),
            // H2-23.8: Hexen II's status bar keys, their sounds and impulses.
            ClientCommand::Bar(command) => {
                let outcome = self.client.bar_command(command, dest);
                if let Some(sound) = outcome.sound {
                    self.audio.local(sound, &mut self.rand);
                }
                if let Some(impulse) = outcome.impulse {
                    self.input.set_impulse(impulse);
                }
            }
            // VIEW-2.1, VIEW-4.2, VIEW-4.9: the view's commands.
            ClientCommand::CenterView => self.client.start_pitch_drift(),
            ClientCommand::BonusFlash => self.client.bonus_flash(),
            ClientCommand::ColorShift(words) => self.client.color_shift(&words),
            // REND-10.6: QuakeSpasm's `fog`, which mods stuff to change the fog in play.
            ClientCommand::Fog(words) => {
                let now = self.client.time();
                if let Some(usage) = self.play.fog.command_words(&words, now) {
                    for line in usage.lines() {
                        self.game.console_line(line);
                    }
                }
            }
            // HUD-1.1, QW-16.8: `sbar.c`'s scoreboard keys.
            ClientCommand::ShowScores => self.client.set_showscores(Scores::Shown),
            ClientCommand::HideScores => self.client.set_showscores(Scores::Hidden),
            ClientCommand::ShowTeamScores => self.client.set_showteamscores(Scores::Shown),
            ClientCommand::HideTeamScores => self.client.set_showteamscores(Scores::Hidden),
            ClientCommand::Release(button, key) => {
                let lookspring = self.game.world().setting("lookspring").unwrap_or(0.0);
                if self.input.release(button, key, lookspring).start {
                    self.client.start_pitch_drift();
                }
            }
            // QW-18.1: the client's `snap`, `nextul` and `stopul`.
            ClientCommand::RemoteScreenshot => self.remote_shot.ask(),
            ClientCommand::NextUpload => return self.client.next_upload(),
            ClientCommand::StopUpload => self.client.stop_upload(),
            // QW-24.5, QW-25.4: the client's `skins`, `allskins` and `download`.
            ClientCommand::Skins => return self.client.skins_command(&mut self.files),
            ClientCommand::AllSkins(words) => {
                return self.client.allskins_command(&words, &mut self.files);
            }
            ClientCommand::Download(words) => return self.client.download_file(&words),
            // What a button pressed prints is for the console on the screen.
            ClientCommand::Press(..)
            | ClientCommand::Record(_)
            | ClientCommand::ReRecord(_)
            | ClientCommand::StopDemo
            | ClientCommand::PlayDemo(_)
            | ClientCommand::TimeDemo(_)
            | ClientCommand::StartDemos(_)
            | ClientCommand::DemoLoop
            | ClientCommand::StopPlayback
            | ClientCommand::ToggleConsole
            | ClientCommand::Clear
            | ClientCommand::ToggleMenu
            | ClientCommand::MenuMain
            | ClientCommand::MenuSinglePlayer
            | ClientCommand::MenuLoad
            | ClientCommand::MenuSave
            | ClientCommand::MenuOptions
            | ClientCommand::Help
            | ClientCommand::MenuQuit
            | ClientCommand::MenuKeys
            | ClientCommand::MenuClass
            | ClientCommand::Bind(_)
            | ClientCommand::Unbind(_)
            | ClientCommand::UnbindAll => {}
        }
        Vec::new()
    }

    /// The settings as the console and the menus left them (CON-7.4), read into the client, the
    /// view and the music's type. The volumes are the caller's to set.
    pub(crate) fn apply_settings(&mut self) -> HostSettings {
        let world = self.game.world();
        let read = HostSettings::read(|name| world.setting(name), self.mesh.look);
        // VIEW-6.1: what the view's bounds moved, set as `Cvar_Set` does.
        for (name, value) in self.client.set_view_settings(read.view) {
            self.game.set_setting(name, value);
        }
        if let Some(settings) = self.client.fteqw_settings() {
            *settings = FteqwSettings::of(self.game.world().settings());
        }
        self.client.set_teamplay(read.teamplay);
        self.client.set_screen_settings(read.screen);
        self.client.set_bar_settings(read.bar);
        self.client.set_layout(self.mesh.look.layout());
        read.apply(&mut self.play);
        self.audio.follow_settings(self.game.world());
        read
    }

    /// Textures and lights the map again when the surfaces' settings changed, as QuakeSpasm's
    /// callbacks reload its textures and lightmaps (REND-13.15 to REND-13.17); whether they did,
    /// and the map needs a new renderer.
    pub(crate) fn apply_surface_settings(&mut self) -> bool {
        let surfaces = self.game.surfaces(&mut self.surfaces, self.mesh.look);
        let changed = surfaces != self.mesh.surfaces;
        if changed {
            self.mesh.set_surfaces(surfaces);
        }
        changed
    }

    /// Puts `swap`, a new build of the map, in the place of the one that is drawn (BRIDGE-4.17):
    /// the mesh made from it, the brush entities placed by their new models, then the BSP the view
    /// reads. A build that does not draw is refused, and the old one stays drawn. Whether it was
    /// taken, and the map needs a new renderer.
    pub(crate) fn swap_map(&mut self, swap: PendingSwap) -> bool {
        let palette = self.play.palette().clone();
        let mesh = self.files.map_mesh(
            (&self.map, swap.bsp().bytes()),
            self.game.world(),
            (&palette, self.mesh.look),
        );
        let WorldMesh {
            mesh,
            instances,
            printed,
        } = match mesh {
            Ok(mesh) => mesh,
            Err(why) => {
                let _refused = self.game.finish_swap(swap, Err(why));
                return false;
            }
        };
        let Some(bsp) = self.game.finish_swap(swap, Ok(())) else {
            return false;
        };
        if let Some(line) = printed {
            self.game.console_print(line);
        }
        self.play.set_instances(instances);
        let surfaces = self.mesh.surfaces;
        self.mesh = mesh;
        self.mesh.set_surfaces(surfaces);
        self.bsp = bsp;
        true
    }

    /// Reads the models the client precached into the play, as a QuakeWorld client's list
    /// arrives over the signon's frames (QW-14.2). The models read before one that does not are
    /// drawn, and it is warned of. The map needs a new renderer after it.
    pub(crate) fn load_models(&mut self) {
        if let Err(error) = self
            .files
            .load_models(&mut self.play, &mut self.client, self.bsp.bsp())
        {
            tracing::warn!(%error, "models");
        }
    }

    /// Mixes the sound of a frame of `frametime` seconds, heard from `origin` by one who looks along
    /// `angles`.
    pub(crate) fn mix(&mut self, origin: Vec3, angles: [f32; 3], frametime: f64) {
        let bsp = self.bsp.bsp();
        let client = &self.client;
        let entities = client.fteqw_entities().unwrap_or_default();
        let place = |entity: SoundEntity| {
            let number = usize::try_from(entity.get()).ok().map(EdictNumber::new)?;
            let entity = entities.iter().find(|sent| sent.entity == number)?;
            let origin = entity.shifted.origin;
            if entity.solid != SolidSize::MODEL {
                return Some(origin);
            }
            // The place of a brush model is often 0 0 0, so its middle is where it is heard.
            let name = client.model_name(ModelIndex::new(usize::from(entity.model)));
            let model = name
                .and_then(Submodel::parse)
                .and_then(|model| bsp.models.get(model.get()));
            Some(model.map_or(origin, |model| {
                let bounds = Bounds::new(Vec3::from(model.mins), Vec3::from(model.maxs));
                origin + bounds.centre()
            }))
        };
        let viewer = i32::try_from(client.viewentity()).unwrap_or(0);
        self.audio.update(
            bsp,
            (origin, angles),
            frametime,
            &Hearing {
                viewer: SoundEntity::new(viewer),
                velocity: client.own_velocity(),
                places: &place,
            },
        );
    }

    /// The client's frame, `realtime` seconds after the host started: it reads what the server
    /// wrote in its frame of `frametime` and answers it. A QuakeWorld client runs its own frames
    /// (QW-14.9), its clock moved by `client_seconds`. The events for the host to act on; `None`
    /// when the client could not read them, which is warned of.
    pub(crate) fn read_server(
        &mut self,
        frametime: f64,
        client_seconds: f64,
        realtime: f64,
    ) -> Option<Vec<Event>> {
        self.lend_program();
        let read = match self.client.game_state() {
            // QW-26: a demo being recorded by the client, or one played in its server's place.
            GameState::QuakeWorld(_) => self
                .demos
                .frame_quakeworld(
                    &mut self.client,
                    (client_seconds, realtime),
                    (&mut self.files, &mut self.rand),
                    &mut self.game,
                )
                .map_err(DemoFrameError::Parse),
            GameState::Quake | GameState::Hexen2(_) => {
                let packets = Loopback::FIRST.receive(self.game.world_mut());
                // CLIENT-10.2, CLIENT-10.6: a demo being recorded takes each packet, and one being
                // played is read in their place.
                self.demos.frame(
                    &mut self.client,
                    (frametime_f32(frametime), realtime, &packets),
                    (&mut self.files, &mut self.rand),
                    &mut self.game,
                )
            }
        };
        if let (Some(program), Ok(events)) = (&mut self.files.program, &read) {
            program.learn(events);
        }
        self.settle_program();
        match read {
            Ok(events) => {
                Loopback::FIRST.answer(self.game.world_mut(), &events);
                self.game.bridge_prints(&events);
                // QW-18.1: the server's `cmd snap`.
                self.remote_shot.ask_for(&events);
                Some(events)
            }
            Err(error) => {
                tracing::warn!(%error, "client");
                None
            }
        }
    }
}
