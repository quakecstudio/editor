// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_client::{BigFont, Connection, HudItem, KeyDest, Menu, MenuSettings, ScreenSettings};
use qs_render::{Canvases, Look};
use qs_vfs::MissionPack;

use super::{FRAME, Overlay};
use crate::load::Rand;

/// The view oracle's frame.
const SCREEN: [i32; 2] = [320, 240];

/// The options menu's settings, each 0.
fn menu_settings() -> MenuSettings {
    MenuSettings::read(&|_| 0.0, &|_| None)
}

/// How far down the main menu's title is drawn in `overlay`'s next shot.
fn title(overlay: &mut Overlay) -> f32 {
    let hud = overlay.hud(
        SCREEN,
        (Look::QuakeSpasm, &Canvases::default()),
        menu_settings(),
        None,
        &mut Rand::new(),
    );
    hud.menu
        .iter()
        .find_map(|placed| match &placed.item {
            HudItem::Lowered { path, down, .. } if path == "gfx/menu/title0.lmp" => {
                Some(down.get())
            }
            _ => None,
        })
        .unwrap()
}

// spec VIEWDIFF-7.8: a run moves an open menu a frame at each of its frames, as uHexen2's
// `M_Draw` does each frame it draws, and a shot draws it where it is
#[test]
fn the_menu_moves_with_the_frames_and_not_the_shot() {
    let mut overlay = Overlay {
        menu: Menu::hexen2(MissionPack::Absent, BigFont::default()),
        ..Overlay::default()
    };
    overlay.dest = overlay.menu.toggle(KeyDest::Game);
    assert_eq!(overlay.dest, KeyDest::Menu);
    let frames = 18;
    let mut expected = 0.0_f64;
    for _ in 0..frames {
        overlay.frame(
            SCREEN,
            (
                (ScreenSettings::default(), menu_settings()),
                Connection::Connected,
            ),
            (Look::QuakeSpasm, &Canvases::default()),
            &mut Rand::new(),
        );
        expected += ((1.0 - expected) / 0.5 * FRAME).max(0.004);
    }
    let shown = title(&mut overlay);
    assert!(
        (f64::from(shown) - expected).abs() < 1e-4,
        "{shown} {expected}"
    );
    assert_eq!(title(&mut overlay), shown, "a shot moves nothing");
}

// spec VIEWDIFF-1.5: Escape outside the menus does as `togglemenu`, `M_ToggleMenu_f`: the
// console down goes up, and with nothing open the main menu opens
#[test]
fn escape_outside_the_menus_toggles_as_togglemenu_does() {
    let mut overlay = Overlay {
        dest: KeyDest::Console,
        ..Overlay::default()
    };
    overlay.toggle_menu(Connection::Connected);
    assert_eq!(overlay.dest, KeyDest::Game, "the console goes up");
    overlay.toggle_menu(Connection::Connected);
    assert_eq!(overlay.dest, KeyDest::Menu, "the main menu opens");
}

/// The agent's play through the headless host's own loop (AGPLAY-1).
mod agent {
    #![expect(
        clippy::indexing_slicing,
        clippy::panic,
        clippy::arithmetic_side_effects,
        reason = "test code: a bad index, an overflow or a panic is a failed test"
    )]
    #![expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "test code: id's move is reckoned in doubles and kept in floats, as the server \
                  keeps it, and a frame count is small"
    )]
    #![expect(
        clippy::float_cmp,
        reason = "test code: whether the player moved at all is an exact comparison"
    )]

    use std::fmt::Write as _;
    use std::path::PathBuf;

    use qc_edict::system::SystemDefs;
    use qc_progs::{Definitions, Game as GameKind, ReadOptions};
    use qc_sema::{Db, FileId, ModuleInput};
    use qc_types::Etype;
    use qs_bridge::{Answer, Host as _, Id};
    use qs_client::{HudItem, KeyDest};
    use qs_sim::input::Button;
    use qs_vfs::testing::hexen2_demo_pak;
    use serde_json::{Value, json};

    use crate::args::{Args, engine_style};
    use crate::game::tests::floor_file;
    use crate::headless::{Headless, Pass};
    use crate::load::{ClientLink, Startup};
    use crate::screenshot::Drawer;

    /// The frames a demo's map takes to load before its messages are read.
    const DEMO_LOAD_FRAMES: u8 = 3;

    /// The floor's height: the player's hull stands on it 24 higher, at z = -6.
    const FLOOR: f32 = -30.0;

    /// The test progs' entry points: the player walks, as id's `PutClientInServer` sets
    /// `MOVETYPE_WALK` and `SOLID_SLIDEBOX` with the player's hull, then runs the host's
    /// `setup` ([`HostSpec::setup`]).
    const PLAYER: &str = "\
void(entity e, vector o) setorigin = #2;
void(entity e, vector min, vector max) setsize = #4;
void() setup;
void() PutClientInServer = {
    self.classname = \"player\";
    self.health = 100;
    self.solid = 3;
    self.movetype = 3;
    self.flags = 8;
    self.view_ofs = '0 0 22';
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, '0 0 0');
    setup();
};
";

    /// A `setup` that gives the player nothing more.
    const NO_SETUP: &str = "void() setup = {};\n";

    /// A test host: its game, its mission pack, and the QuakeC that sets the player up.
    #[derive(Clone, Copy, Debug)]
    pub(super) struct HostSpec {
        pub(super) game: GameKind,
        /// `-hipnotic` or `-rogue`, if either.
        pub(super) pack: Option<&'static str>,
        /// `-listen`'s client slots, when the game is one of several players.
        pub(super) listen: Option<&'static str>,
        /// The definition of `setup`, which `PutClientInServer` runs last, and any other
        /// definitions it needs; the names it defines get no empty entry point.
        pub(super) setup: &'static str,
    }

    impl Default for HostSpec {
        fn default() -> Self {
            Self {
                game: GameKind::Quake,
                pack: None,
                listen: None,
                setup: NO_SETUP,
            }
        }
    }

    /// `worldspawn`: the player's model precached, which Quake's and QuakeWorld's baselines
    /// name (NET-2.1) and the digest's `monster_thing` takes in every game, and the sound the
    /// agent's tests have monsters make (AGPLAY-2.16).
    const WORLDSPAWN: &str = "\
string(string s) precache_model = #20;
string(string s) precache_sound = #19;
void() worldspawn = {
    precache_model(\"progs/player.mdl\");
    precache_sound(\"ogre/ogwake.wav\");
};
";

    /// The progs of `definitions` with [`PLAYER`]'s functions and an empty one for every other
    /// entry point.
    fn progs(definitions: Definitions, setup: &str) -> Vec<u8> {
        let defs = SystemDefs::of(definitions);
        let mut bodies = PLAYER.to_owned();
        bodies.push_str(setup);
        bodies.push_str(WORLDSPAWN);
        for var in defs.globals() {
            if var.etype == Etype::Function
                && !["worldspawn", "PutClientInServer"].contains(&var.name)
                && !setup.contains(&format!(" {} =", var.name))
            {
                writeln!(bodies, "void() {} = {{}};", var.name).unwrap();
            }
        }
        // H2-3.3: Hexen II's calls pass their first two arguments in the CALL's operands.
        let target = match definitions.game() {
            GameKind::Hexen2 => "#pragma target hexen2\n",
            GameKind::Quake | GameKind::QuakeWorld => "",
        };
        let files = [
            ("defs.qc", format!("{target}{}", defs.defs_source())),
            ("bodies.qc", bodies),
        ];
        let names = files.each_ref().map(|(name, _)| (*name).to_owned());
        let mut db = Db::new();
        if definitions.game() == GameKind::Hexen2 {
            // The pragma is FTEQCC's.
            db.set_dialect(qc_sema::Dialect::Fteqcc);
        }
        let mut input = ModuleInput::default();
        for (i, (name, text)) in files.into_iter().enumerate() {
            db.set_file(FileId::new(i), PathBuf::from(name), text.into_bytes());
            input.compiled.push(FileId::new(i));
        }
        let compiled =
            qc_codegen::compile_module(&mut db, &input, |id| names[id.index()].clone()).unwrap();
        let mut bytes = qc_progs::write(&compiled.progs).unwrap();
        // PROGS-15.8, H2-1.1: the header's CRC names the definitions, which the compiler reckons
        // from progdefs.h's text and Raven's tools from their own.
        bytes[4..8].copy_from_slice(&definitions.header_crc().to_le_bytes());
        // RRE-4.1: the rerelease's compiler writes its own builtins as #0, which our compiler
        // refuses, so their first statements are set to 0 here.
        let read = qc_progs::Progs::read_with(&bytes, ReadOptions::of(definitions.game())).unwrap();
        let first = usize::try_from(read.header().ofs_functions).unwrap();
        let named: Vec<usize> = read
            .functions()
            .iter()
            .enumerate()
            .filter(|(_, f)| read.string(f.s_name).is_some_and(|n| n.starts_with(b"ex_")))
            .map(|(i, _)| first + 36 * i)
            .collect();
        for at in named {
            bytes[at..at + 4].copy_from_slice(&0_i32.to_le_bytes());
        }
        bytes
    }

    /// A model of one triangle, for the player's.
    fn player_model() -> Vec<u8> {
        use qs_mdl::mdl::make::{Pose, PoseEntry, Shape};
        use qs_mdl::mdl::write::ModelSkin;
        use qs_mdl::mdl::{StVert, Triangle};
        let corner = |s, t| StVert { onseam: 0, s, t };
        Shape {
            skin_width: 4,
            skin_height: 4,
            skins: vec![ModelSkin::Single(vec![0; 16])],
            stverts: vec![corner(0, 0), corner(3, 0), corner(0, 3)],
            triangles: vec![Triangle::id(1, [0, 1, 2])],
            poses: vec![PoseEntry::Single(Pose {
                name: b"stand".to_vec(),
                positions: vec![[0.0, 0.0, 0.0], [16.0, 0.0, 0.0], [0.0, 0.0, 32.0]],
            })],
            eye_position: [0.0, 0.0, 22.0],
            flags: 0,
            synctype: 0,
        }
        .build()
        .unwrap()
        .to_bytes()
        .unwrap()
    }

    /// SPR-1: a sprite of one frame of one pixel.
    fn sprite() -> Vec<u8> {
        let int = |v: i32| v.to_le_bytes();
        let float = |v: f32| v.to_le_bytes();
        [
            b"IDSP".as_slice(),
            &int(1),
            &int(0),
            &float(1.0),
            &int(1),
            &int(1),
            &int(1),
            &float(0.0),
            &int(0),
            &int(0),
            &int(0),
            &int(0),
            &int(1),
            &int(1),
            &[0],
        ]
        .concat()
    }

    /// An install of `game` with the floor as `maps/floor.bsp` and `maps/floor2.bsp` and the
    /// test progs, removed when dropped.
    struct Install(PathBuf);

    impl Install {
        fn new(spec: HostSpec) -> Self {
            let game = spec.game;
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            // The search path finds its folders by name from the root, so not through macOS's
            // `/var` link. Windows' canonical form is a verbatim `\\?\` path, in which `/` does
            // not separate, and the host joins the game directory and a demo's name with `/`
            // as id's `sprintf ("%s/%s", com_gamedir, name)` does: the prefix is taken off.
            let canonical = std::env::temp_dir().canonicalize().unwrap();
            let plain = canonical.to_str().unwrap();
            let root = PathBuf::from(plain.strip_prefix(r"\\?\").unwrap_or(plain))
                .join(format!("qs-game-agent-{}-{n}", std::process::id()));
            let _gone = std::fs::remove_dir_all(&root);
            let (folder, progs_name, definitions) = match game {
                GameKind::Quake => ("id1", "progs.dat", Definitions::Quake),
                GameKind::QuakeWorld => ("qw", "qwprogs.dat", Definitions::QuakeWorld),
                GameKind::Hexen2 => ("data1", "progs.dat", Definitions::Hexen2V111),
            };
            let write = |path: &str, bytes: &[u8]| {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            };
            let base = match game {
                GameKind::Hexen2 => "data1",
                GameKind::Quake | GameKind::QuakeWorld => "id1",
            };
            write(&format!("{base}/gfx/palette.lmp"), &[0; 768]);
            // FS-4.2: a registered game, which reads loose files in folders.
            let pop: Vec<u8> = qs_vfs::FS_POP_TABLE
                .iter()
                .flat_map(|v| v.to_be_bytes())
                .collect();
            write(&format!("id1/{}", qs_vfs::FS_POP_PATH), &pop);
            // AGPLAY-3.6: a second level, for a copy put back from another.
            for map in ["floor", "floor2"] {
                write(
                    &format!("{base}/maps/{map}.bsp"),
                    &floor_file(FLOOR, qs_bsp::BspFormat::from(game)),
                );
            }
            write(
                &format!("{folder}/{progs_name}"),
                &progs(definitions, spec.setup),
            );
            if let Some(pack) = spec.pack {
                write(&format!("{pack}/gfx/palette.lmp"), &[0; 768]);
            }
            // NET-2.1, QW-14.2, CLIENT-6.2: the models the server and the clients look for.
            let models = ["progs/player.mdl", "progs/eyes.mdl"];
            for name in models.iter().chain(&qs_client::CLIENT_BEAM_MODELS) {
                write(&format!("{base}/{name}"), &player_model());
            }
            write(&format!("{base}/progs/s_explod.spr"), &sprite());
            // WAD2-1: a WAD of no lumps, its directory right after the header.
            write(
                &format!("{base}/gfx.wad"),
                &[
                    b"WAD2".as_slice(),
                    &0_i32.to_le_bytes(),
                    &12_i32.to_le_bytes(),
                ]
                .concat(),
            );
            if game == GameKind::Hexen2 {
                write("data1/strings.txt", b"\n");
                // H2-27: the console's characters, 256 by 128 pixels with no header.
                write("data1/gfx/menu/conchars.lmp", &vec![0; 256 * 128]);
                // The console's background and the tile beside a small view: one pixel each.
                let pixel = [&1_i32.to_le_bytes()[..], &1_i32.to_le_bytes(), &[0]].concat();
                for name in ["conback", "backtile"] {
                    write(&format!("data1/gfx/menu/{name}.lmp"), &pixel);
                }
                // H2-8.5: the demo's pak0.pak, which makes the folder an install.
                write("data1/pak0.pak", &hexen2_demo_pak::<&[u8]>(&[]));
            }
            Self(root)
        }

        fn args(&self, spec: HostSpec) -> Args {
            let game = spec.game;
            let definition = match game {
                GameKind::Quake => "quake",
                GameKind::QuakeWorld => "quakeworld",
                GameKind::Hexen2 => "hexen2",
            };
            let base = self.0.to_str().unwrap().to_owned();
            let pack = spec.pack.map(|pack| format!("-{pack}"));
            let line = [
                "quakec-engine",
                "-basedir",
                &base,
                "--definition",
                definition,
                "--headless",
                "-bridge",
                "unused.sock",
            ]
            .into_iter()
            .chain(pack.as_deref())
            .chain(spec.listen.into_iter().flat_map(|slots| ["-listen", slots]))
            .chain(["floor"])
            .map(str::to_owned);
            <Args as clap::Parser>::try_parse_from(engine_style(line)).unwrap()
        }
    }

    impl Drop for Install {
        fn drop(&mut self) {
            let _gone = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The headless host of `game` on the floor, its client signed on, and its command line.
    pub(super) struct Host {
        _install: Install,
        args: Args,
        world: Headless,
        offscreen: Option<Drawer>,
        next_id: i64,
        /// The host's time, a frame of 1/72 of a second each.
        realtime: f64,
    }

    impl Host {
        pub(super) fn new(game: GameKind) -> Self {
            Self::of(HostSpec {
                game,
                ..HostSpec::default()
            })
        }

        pub(super) fn of(spec: HostSpec) -> Self {
            let install = Install::new(spec);
            let args = install.args(spec);
            let loaded = args.first_map(Startup::Bare).unwrap();
            let mut world = Headless::new(loaded, None);
            world.seat_players(Vec::new(), ClientLink::Connected);
            let mut host = Self {
                _install: install,
                args,
                world,
                offscreen: None,
                next_id: 0,
                realtime: 0.0,
            };
            let mut frames = 0;
            while !host.world.level.client.signed_on() {
                if frames == 719 {
                    let printed: Vec<String> = host
                        .world
                        .level
                        .game
                        .take_events()
                        .iter()
                        .filter(|e| e.0 == "console/line")
                        .map(|e| e.1["text"].to_string())
                        .collect();
                    panic!(
                        "not signed on: {:?} {printed:?}",
                        host.world.level.client.missing_model()
                    );
                }
                host.frame();
                frames += 1;
            }
            host
        }

        /// One host frame after the bridge, as the loop runs it.
        pub(super) fn frame(&mut self) {
            self.realtime += super::FRAME;
            let pass = self
                .args
                .host_frame(&mut self.world, &mut self.offscreen, self.realtime);
            assert_eq!(pass, Pass::Ran);
        }

        /// The bridge command `method` with `params`, answered now or after the frames it
        /// waits for, each frame's player origin kept.
        pub(super) fn call(&mut self, method: &str, params: &Value) -> (Value, Vec<[f32; 3]>) {
            self.next_id += 1;
            let id = Id::Number(self.next_id);
            match self.world.level.game.call(&id, method, params) {
                Answer::Now(outcome) => (outcome.unwrap(), Vec::new()),
                Answer::Later => {
                    let mut origins = Vec::new();
                    loop {
                        self.frame();
                        origins.push(self.origin());
                        let responses = self.world.level.game.take_responses();
                        if let Some((_, outcome)) = responses.into_iter().find(|(r, _)| *r == id) {
                            return (outcome.unwrap(), origins);
                        }
                        assert!(origins.len() < 2000, "{method} was never answered");
                    }
                }
            }
        }

        /// The player's origin on the server.
        pub(super) fn origin(&self) -> [f32; 3] {
            self.vector("origin")
        }

        /// The player's float field `name` on the server.
        pub(super) fn float(&self, name: &str) -> f32 {
            let game = &self.world.level.game;
            let progs = qc_progs::Progs::read_with(game.progs(), game.read_options()).unwrap();
            let fields = game.world().edict_fields(&progs, 1).unwrap();
            let field = fields.iter().find(|f| f.name == name).unwrap();
            match field.value {
                qs_sim::QcValue::Float(f) => f,
                ref other => panic!("{name} is {other:?}"),
            }
        }

        pub(super) fn vector(&self, name: &str) -> [f32; 3] {
            let game = &self.world.level.game;
            let progs = qc_progs::Progs::read_with(game.progs(), game.read_options()).unwrap();
            let fields = game.world().edict_fields(&progs, 1).unwrap();
            let field = fields.iter().find(|f| f.name == name).unwrap();
            match field.value {
                qs_sim::QcValue::Vector(v) => v,
                ref other => panic!("{name} is {other:?}"),
            }
        }
    }

    /// A frame of the host and of id's server, `Host_FilterTime`'s shortest.
    const FRAME: f64 = 1.0 / 72.0;
    /// `cl_forwardspeed`, `sv_accelerate`, `sv_friction` and `sv_stopspeed`'s defaults, the same
    /// in the three games.
    const FORWARD_SPEED: f32 = 200.0;
    const ACCELERATE: f32 = 10.0;
    const FRICTION: f32 = 4.0;
    const STOP_SPEED: f32 = 100.0;

    /// A player's speed along its view after a move of `seconds` wishing for `wishspeed` along
    /// it, from `speed`, on the ground: id's `SV_UserFriction` then `SV_Accelerate`
    /// (`WinQuake/sv_user.c`), and QuakeWorld's `PM_Friction` then `PM_Accelerate`
    /// (`QW/client/pmove.c`), which agree on a flat floor with no edge.
    fn ground_move(speed: f32, wishspeed: f32, seconds: f64) -> f32 {
        let mut speed = speed;
        if speed != 0.0 {
            let control = speed.max(STOP_SPEED);
            let newspeed =
                (f64::from(speed) - seconds * f64::from(control) * f64::from(FRICTION)) as f32;
            speed *= newspeed.max(0.0) / speed;
        }
        let addspeed = wishspeed - speed;
        if addspeed > 0.0 {
            let accelspeed =
                ((f64::from(ACCELERATE) * seconds * f64::from(wishspeed)) as f32).min(addspeed);
            speed += accelspeed;
        }
        speed
    }

    /// The host settled on the floor and paused, its player standing still.
    fn settled(game: GameKind) -> Host {
        let mut host = Host::new(game);
        let (result, _) = host.call("advance", &json!({ "frames": 72 }));
        assert_eq!(result["end"], "done");
        assert!(host.world.level.game.paused());
        host
    }

    // spec AGPLAY-1.2, AGPLAY-1.5, AGPLAY-1.7: a held forward button moves the player each frame
    // as id's CL_BaseMove makes the move, 0.5 of cl_forwardspeed in the frame it is pressed and
    // all of it after, and SV_ClientThink and the walk carry it, in Quake and Hexen II
    #[test]
    fn a_held_forward_button_walks_as_ids_server_moves_it() {
        for game in [GameKind::Quake, GameKind::Hexen2] {
            let mut host = settled(game);
            let start = host.origin();
            host.call("input", &json!({ "buttons": ["forward"] }));
            let (result, origins) = host.call("advance", &json!({ "frames": 36 }));
            assert_eq!(result["frames"], 36);
            assert_eq!(origins.len(), 36, "{game:?}");
            let (mut speed, mut x) = (0.0_f32, start[0]);
            for (frame, origin) in origins.iter().enumerate() {
                let held = if frame == 0 { 0.5 } else { 1.0 };
                speed = ground_move(speed, FORWARD_SPEED * held, FRAME);
                x += speed * FRAME as f32;
                assert!(
                    (origin[0] - x).abs() < 1e-3,
                    "{game:?} frame {frame}: {origin:?} for {x}"
                );
                assert_eq!(origin[1..], start[1..], "{game:?}: straight ahead");
            }
        }
    }

    // spec AGPLAY-1.2, AGPLAY-1.7: in QuakeWorld the move reaches the server only in the
    // client's own packets, each a move of the milliseconds since the last, as CL_SendCmd's
    // `cmd->msec`; the server moves the player as id's pmove does for each
    #[test]
    fn a_quake_world_move_is_read_off_the_clients_packets() {
        let mut host = settled(GameKind::QuakeWorld);
        let start = host.origin();
        host.call("input", &json!({ "buttons": ["forward"] }));
        let (_, origins) = host.call("advance", &json!({ "frames": 36 }));
        let mut moved = Vec::new();
        let mut last = (start, 0_usize);
        for (frame, origin) in origins.iter().enumerate() {
            if *origin != last.0 {
                moved.push((frame - last.1, origin[0] - last.0[0]));
                last = (*origin, frame);
            }
        }
        assert!(moved.len() >= 6, "the packets moved it: {moved:?}");
        let mut speed = 0.0_f32;
        // The first packet's move is from before the press; each later one's is the frames
        // since the last, in whole milliseconds.
        for (packet, (frames, distance)) in moved.iter().enumerate().skip(1) {
            let msec = (*frames as f64 * FRAME * 1000.0) as u8;
            let seconds = f64::from(msec) * 0.001;
            if packet == 1 {
                speed = distance / seconds as f32;
                continue;
            }
            speed = ground_move(speed, FORWARD_SPEED, seconds);
            let expected = speed * seconds as f32;
            assert!(
                (distance - expected).abs() < 1e-3,
                "packet {packet}: {distance} for {expected}"
            );
        }
        assert!(
            (speed - FORWARD_SPEED).abs() < 1e-3,
            "at full speed: {speed}"
        );
    }

    /// The origins a script of `input` and `advance` calls gives from the settled start.
    fn played(game: GameKind) -> Vec<[f32; 3]> {
        let mut host = settled(game);
        let script = [
            (
                json!({ "buttons": ["forward", "speed"], "turn": { "by": [0, 30] } }),
                20,
            ),
            (json!({ "buttons": ["forward", "jump"] }), 1),
            (
                json!({ "buttons": ["moveleft"], "turn": { "to": [10, -45] } }),
                30,
            ),
            (json!({ "buttons": [], "impulse": 1 }), 15),
        ];
        let mut origins = Vec::new();
        for (input, frames) in script {
            host.call("input", &input);
            let (_, moved) = host.call("advance", &json!({ "frames": frames }));
            origins.extend(moved);
        }
        origins
    }

    // spec AGPLAY-1.8, SCN-2.5: the same input and advance calls from the same start give the
    // same origins frame for frame, in each game
    #[test]
    fn the_same_calls_play_the_same_frames() {
        for game in [GameKind::Quake, GameKind::QuakeWorld, GameKind::Hexen2] {
            let first = played(game);
            assert_eq!(first.len(), 66);
            assert!(first.windows(2).any(|w| w[0] != w[1]), "{game:?} moved");
            assert_eq!(first, played(game), "{game:?}");
        }
    }

    // spec AGPLAY-1.3: a turn to a yaw sends the next move that way, and a turn by an angle
    // turns from where the view looks
    #[test]
    fn a_turn_sends_the_move_its_way() {
        let mut host = settled(GameKind::Quake);
        let start = host.origin();
        let input = json!({ "buttons": ["forward"], "turn": { "to": [0, 90] } });
        host.call("input", &input);
        host.call("advance", &json!({ "frames": 10 }));
        let north = host.origin();
        assert!((north[0] - start[0]).abs() < 1e-3, "{north:?}");
        assert!(north[1] > start[1] + 1.0, "{north:?}");
        host.call("input", &json!({ "turn": { "by": [0, 90] } }));
        host.call("advance", &json!({ "frames": 72 }));
        let west = host.origin();
        assert!(west[0] < north[0] - 1.0, "{west:?}");
        assert_eq!(host.world.level.client.viewangles()[1], 180.0);
    }

    // spec AGPLAY-1.5: the clock stays stopped after an advance: frames the loop runs then move
    // nothing
    #[test]
    fn the_clock_stays_stopped_after_an_advance() {
        let mut host = settled(GameKind::Quake);
        host.call("input", &json!({ "buttons": ["forward"] }));
        host.call("advance", &json!({ "frames": 5 }));
        let stopped = host.origin();
        let time = host.world.level.game.world().time();
        for _ in 0..10 {
            host.frame();
        }
        assert_eq!(host.origin(), stopped);
        assert_eq!(host.world.level.game.world().time(), time);
        assert!(host.world.level.game.paused());
    }

    // spec AGPLAY-1.2, AGPLAY-1.4: Hexen II's crouch is a button held as `+crouch` holds it, and
    // its inventory keys are `invleft`, `invright` and `invuse`
    #[test]
    fn hexen2_crouches_and_moves_through_its_inventory() {
        let mut host = settled(GameKind::Hexen2);
        let params = json!({ "buttons": ["crouch"], "inventory": "right" });
        let (result, _) = host.call("input", &params);
        assert!(result["time"].is_number());
        host.call("advance", &json!({ "frames": 1 }));
        assert!(host.world.level.input.held(Button::Crouch));
        host.call("input", &json!({ "buttons": [] }));
        host.call("advance", &json!({ "frames": 1 }));
        assert!(!host.world.level.input.held(Button::Crouch));
    }

    // spec AGPLAY-1.5: while a demo plays each host frame of an advance is the demo's, the
    // server standing still (CLIENT-10.6), and the advance is answered once they ran
    #[test]
    fn an_advance_runs_the_frames_of_a_demo_playing() {
        let mut host = settled(GameKind::Quake);
        host.call("console", &json!({ "command": "record agent" }));
        host.call("input", &json!({ "buttons": ["forward"] }));
        host.call("advance", &json!({ "frames": 72 }));
        host.call("console", &json!({ "command": "stop" }));
        // The demo's map loads once the game runs again.
        host.call("resume", &json!({}));
        host.call("console", &json!({ "command": "playdemo agent" }));
        for _ in 0..DEMO_LOAD_FRAMES {
            host.frame();
        }
        assert!(host.world.level.demos.playing(), "the demo plays");
        let (ran, _) = host.call("advance", &json!({ "frames": 3 }));
        assert_eq!(ran["frames"], 3);
        assert_eq!(ran["end"], "done");
    }

    /// A `setup` for the digest's tests: `$player` sets the player up; `ClientKill` takes its
    /// health; touching a `trigger_changelevel` sends `$intermission`, the game's intermission
    /// as its `execute_changelevel` writes it, and spawning a `trigger_finale` sends `$finale`;
    /// a `monster_thing` stands where it is put with 30 health and the player's model.
    macro_rules! digest_setup {
        ($player:expr, $intermission:literal, $finale:literal) => {
            concat!(
                "void(entity e, string m) setmodel = #3;
void(float to, float f) WriteByte = #52;
void(float to, float f) WriteCoord = #56;
void(float to, float f) WriteAngle = #57;
void(float to, string s) WriteString = #58;
void() setup = {",
                $player,
                "};
void() ClientKill = { self.health = 0; };
void() SUB_Null = {};
void() changelevel_touch = {
    if (other.classname != \"player\") return;
    ",
                $intermission,
                "
    self.touch = SUB_Null;
};
void() trigger_changelevel = {
    self.solid = 1;
    self.touch = changelevel_touch;
    setsize(self, '-64 -64 -64', '64 64 64');
    setorigin(self, self.origin);
};
void() trigger_finale = { ",
                $finale,
                " };
void() monster_thing = {
    self.solid = 2;
    self.health = 30;
    setmodel(self, \"progs/player.mdl\");
    setorigin(self, self.origin);
};
"
            )
        };
    }

    /// Quake's player: 80 health, 50 armour, the super shotgun active with 25 shells.
    macro_rules! quake_player {
        ($items:literal, $weapon:literal, $ammo:literal) => {
            concat!(
                "
    self.health = 80;
    self.armorvalue = 50;
    self.items = ",
                $items,
                ";
    self.weapon = ",
                $weapon,
                ";
    self.currentammo = ",
                $ammo,
                ";
    self.ammo_shells = 25;
    self.ammo_nails = 30;
    self.ammo_rockets = 5;
    self.ammo_cells = 15;
"
            )
        };
    }

    /// id's `svc_intermission` (30) and `svc_finale` (31) with its text.
    const QUAKE_SETUP: &str = digest_setup!(
        quake_player!("1 | 2 | 256 | 8192 | 131072", "2", "25"),
        "WriteByte(2, 30);",
        "WriteByte(2, 31); WriteString(2, \"the end\");"
    );

    /// The rerelease's progs: Quake's with a function `PR_PatchRereleaseBuiltins` gives a
    /// builtin (RRE-4.1), which [`progs`] makes the rerelease's builtin #0.
    const RERELEASE_SETUP: &str = concat!(
        digest_setup!(
            quake_player!("1 | 2 | 256 | 8192 | 131072", "2", "25"),
            "WriteByte(2, 30);",
            "WriteByte(2, 31); WriteString(2, \"the end\");"
        ),
        "float() ex_finaleFinished = #79;\n"
    );

    /// Hipnotic's laser cannon (`IT_LASER_CANNON`, bit 23) active with 15 cells.
    const HIPNOTIC_SETUP: &str = digest_setup!(
        quake_player!("1 | 2048 | 8388608", "8388608", "15"),
        "WriteByte(2, 30);",
        "WriteByte(2, 31); WriteString(2, \"the end\");"
    );

    /// Rogue's lava super nailgun (`RIT_LAVA_SUPER_NAILGUN`) active with 30 nails.
    const ROGUE_SETUP: &str = digest_setup!(
        quake_player!("1 | 8 | 8192", "8192", "30"),
        "WriteByte(2, 30);",
        "WriteByte(2, 31); WriteString(2, \"the end\");"
    );

    /// QuakeWorld's `svc_intermission` carries the view's place and angles.
    const QUAKEWORLD_SETUP: &str = digest_setup!(
        quake_player!("1 | 2 | 256 | 8192 | 131072", "2", "25"),
        "WriteByte(2, 30); WriteCoord(2, 0); WriteCoord(2, 0); WriteCoord(2, 0);
    WriteAngle(2, 0); WriteAngle(2, 0); WriteAngle(2, 0);",
        "WriteByte(2, 31); WriteString(2, \"the end\");"
    );

    /// Hexen II's player: 80 health, 30 blue and 40 green mana of 100, level 3 and an amulet; its
    /// `svc_intermission` names a screen, 1 a level's end and 6 the game's (H2-18.9).
    const HEXEN2_SETUP: &str = digest_setup!(
        "
    self.health = 80;
    self.max_mana = 100;
    self.bluemana = 30;
    self.puzzle_inv1 = \"keep1\";
    self.greenmana = 40;
    self.level = 3;
    self.armor_amulet = 10;
",
        "WriteByte(2, 30); WriteByte(2, 1);",
        "WriteByte(2, 30); WriteByte(2, 6);"
    );

    /// Every game the digest is tested in, with its name.
    const DIGEST_GAMES: [(&str, HostSpec); 6] = [
        (
            "quake",
            HostSpec {
                game: GameKind::Quake,
                pack: None,
                listen: None,
                setup: QUAKE_SETUP,
            },
        ),
        (
            "rerelease",
            HostSpec {
                game: GameKind::Quake,
                pack: None,
                listen: None,
                setup: RERELEASE_SETUP,
            },
        ),
        (
            "hipnotic",
            HostSpec {
                game: GameKind::Quake,
                pack: Some("hipnotic"),
                listen: None,
                setup: HIPNOTIC_SETUP,
            },
        ),
        (
            "rogue",
            HostSpec {
                game: GameKind::Quake,
                pack: Some("rogue"),
                listen: None,
                setup: ROGUE_SETUP,
            },
        ),
        (
            "quakeworld",
            HostSpec {
                game: GameKind::QuakeWorld,
                pack: None,
                listen: None,
                setup: QUAKEWORLD_SETUP,
            },
        ),
        (
            "hexen2",
            HostSpec {
                game: GameKind::Hexen2,
                pack: None,
                listen: None,
                setup: HEXEN2_SETUP,
            },
        ),
    ];

    /// The numbers the status bar draws in its big digits, `num_` and `anum_` pictures, left to
    /// right and top to bottom: each run of digits on one row, one number.
    fn drawn_numbers(host: &mut Host) -> Vec<i32> {
        let hud = host.world.level.client.hud([320, 200], KeyDest::Game);
        let mut digits: Vec<(i32, i32, char)> = hud
            .bar
            .iter()
            .filter_map(|placed| match &placed.item {
                HudItem::Pic { name, x, y } => {
                    let digit = name
                        .strip_prefix("num_")
                        .or_else(|| name.strip_prefix("anum_"))?;
                    let c = match digit {
                        "minus" => '-',
                        _ => digit.chars().next().filter(char::is_ascii_digit)?,
                    };
                    Some((*y, *x, c))
                }
                _ => None,
            })
            .collect();
        digits.sort_unstable();
        let mut numbers = Vec::new();
        let mut run = String::new();
        let mut last: Option<(i32, i32)> = None;
        for (y, x, c) in digits {
            if let Some((ly, lx)) = last
                && (ly != y || x - lx > 24)
            {
                numbers.push(run.parse().unwrap());
                run.clear();
            }
            run.push(c);
            last = Some((y, x));
        }
        if !run.is_empty() {
            numbers.push(run.parse().unwrap());
        }
        numbers
    }

    /// The digest `state` answers with.
    fn state(host: &mut Host) -> Value {
        host.call("state", &json!({})).0
    }

    // spec AGPLAY-2.4: the digest's health, armour, weapon and ammunition are the numbers and
    // the weapon the player's status bar draws, in Quake, the rerelease, each mission pack,
    // QuakeWorld and Hexen II
    #[test]
    fn the_digest_reads_what_the_status_bar_draws() {
        for (name, spec) in DIGEST_GAMES {
            let mut host = settled_as(spec);
            if name == "rerelease" {
                // RRE-4.1: the host took the progs for the rerelease's.
                let game = &host.world.level.game;
                let progs = qc_progs::Progs::read_with(game.progs(), game.read_options()).unwrap();
                let patched = progs
                    .functions()
                    .iter()
                    .find(|f| progs.string(f.s_name) == Some(b"ex_finaleFinished".as_slice()))
                    .unwrap();
                assert_eq!(patched.first_statement, -79);
            }
            let digest = state(&mut host);
            let bar = &digest["bar"];
            let drawn = drawn_numbers(&mut host);
            match spec.game {
                GameKind::Hexen2 => {
                    assert_eq!(bar["health"], 80, "{name}: {digest}");
                    assert_eq!(
                        drawn,
                        [
                            bar["health"].as_i64().unwrap() as i32,
                            bar["armor_class"].as_i64().unwrap() as i32
                        ],
                        "{name}: {digest}"
                    );
                    assert_eq!(bar["blue_mana"], 30, "{name}");
                    assert_eq!(bar["green_mana"], 40, "{name}");
                    assert_eq!(bar["level"], 3, "{name}");
                    assert_eq!(bar["pieces"], json!(["keep1"]), "{name}");
                }
                GameKind::Quake | GameKind::QuakeWorld => {
                    let number = |key: &str| bar[key].as_i64().unwrap() as i32;
                    assert_eq!(
                        drawn,
                        [number("armor"), number("health"), number("ammo")],
                        "{name}: {digest}"
                    );
                    assert_eq!(number("health"), 80, "{name}");
                    assert_eq!(number("armor"), 50, "{name}");
                    let weapon = bar["weapon"].as_str().unwrap();
                    let hud = host.world.level.client.hud([320, 200], KeyDest::Game);
                    let marked = hud.bar.iter().any(|placed| {
                        matches!(&placed.item,
                            HudItem::Pic { name, .. } | HudItem::SubPic { name, .. }
                            if *name == format!("inv2_{weapon}") || name == weapon)
                    });
                    assert!(marked, "{name}: the bar marks {weapon}: {:?}", hud.bar);
                }
            }
            assert_eq!(digest["player"], "alive", "{name}");
            assert_eq!(digest["level"]["map"], "floor", "{name}");
        }
    }

    /// Ash scores once it has joined: QuakeWorld's `SV_UpdateToReliableMessages` sends the frags
    /// of a joining client's first frame before its full update, which holds the count of before.
    const SCORES_LATER: &str = "\
void() setup = {};
void() PlayerPreThink = {
    if (self.netname == \"Ash\" && time > 5)
        self.frags = 3;
};
";

    // spec AGPLAY-2.18: the digest lists each player's frags, most first, the player's own
    // marked, and in a game of one none; nothing else of another player is told
    #[test]
    fn the_digest_lists_the_frags() {
        for game in [GameKind::Quake, GameKind::QuakeWorld, GameKind::Hexen2] {
            let mut host = settled_as(HostSpec {
                game,
                listen: Some("4"),
                setup: SCORES_LATER,
                ..HostSpec::default()
            });
            host.world.level.game.world_mut().console("addbot 1 Ash\n");
            host.call("advance", &json!({ "frames": 432 }));
            let scores = state(&mut host)["scores"].clone();
            let rows = scores.as_array().unwrap();
            assert_eq!(rows.len(), 2, "{game:?}: {scores}");
            assert_eq!(
                rows[0],
                json!({ "name": "Ash", "frags": 3, "you": false }),
                "{game:?}"
            );
            assert_eq!(rows[1]["frags"], 0, "{game:?}: {scores}");
            assert_eq!(rows[1]["you"], true, "{game:?}: {scores}");
        }
        let alone = state(&mut settled_as(HostSpec::default()))["scores"].clone();
        assert_eq!(alone, json!([]));
    }

    /// `spec`'s host settled on the floor and paused.
    fn settled_as(spec: HostSpec) -> Host {
        let mut host = Host::of(spec);
        let (result, _) = host.call("advance", &json!({ "frames": 72 }));
        assert_eq!(result["end"], "done");
        host
    }

    /// The digest an advance of `frames` frames ends with.
    fn advanced_state(host: &mut Host, frames: u32) -> Value {
        let (ended, _) = host.call("advance", &json!({ "frames": frames }));
        assert_eq!(ended["end"], "done");
        ended["state"].clone()
    }

    // spec AGPLAY-2.2, AGPLAY-2.3, AGPLAY-3.10: the digest an advance ends with says dead once
    // the player is killed, intermission once a trigger_changelevel sends the level's end, and
    // finale once the game's end is sent, the advance ending `death`, `level_end` and
    // `level_end`, in Quake, the rerelease, each mission pack, QuakeWorld and Hexen II
    #[test]
    fn the_digest_says_dead_intermission_and_finale() {
        for (name, spec) in DIGEST_GAMES {
            let mut host = settled_as(spec);
            host.call("console", &json!({ "command": "kill" }));
            // AGPLAY-3.10: the death ends the advance.
            let (ended, _) = host.call("advance", &json!({ "frames": 10 }));
            assert_eq!(ended["end"], "death", "{name}: {ended}");
            let dead = &ended["state"];
            assert_eq!(dead["player"], "dead", "{name}: {dead}");

            let mut host = settled_as(spec);
            host.call(
                "entity/spawn",
                &json!({ "classname": "trigger_changelevel" }),
            );
            // AGPLAY-3.10: the level's end ends the advance.
            let (ended, _) = host.call("advance", &json!({ "frames": 10 }));
            assert_eq!(ended["end"], "level_end", "{name}: {ended}");
            let ended = &ended["state"];
            assert_eq!(ended["player"], "intermission", "{name}: {ended}");

            let mut host = settled_as(spec);
            host.call("entity/spawn", &json!({ "classname": "trigger_finale" }));
            let (ended, _) = host.call("advance", &json!({ "frames": 10 }));
            assert_eq!(ended["end"], "level_end", "{name}: {ended}");
            let finale = &ended["state"];
            assert_eq!(finale["player"], "finale", "{name}: {finale}");
        }
    }

    // spec AGPLAY-2.5: the digest's origin and velocity are the player's on the server,
    // on_ground its FL_ONGROUND, water_level its waterlevel, and angles the client's view, in
    // each game
    #[test]
    fn the_digest_places_the_player() {
        for game in [GameKind::Quake, GameKind::QuakeWorld, GameKind::Hexen2] {
            let mut host = settled(game);
            let still = state(&mut host);
            assert_eq!(still["origin"], json!(host.origin()), "{game:?}");
            assert_eq!(still["velocity"], json!([0.0, 0.0, 0.0]), "{game:?}");
            assert_eq!(still["on_ground"], true, "{game:?}");
            assert_eq!(still["water_level"], 0.0, "{game:?}");
            // spec AGPLAY-2.8: out of a liquid, its liquid is null
            assert_eq!(still["liquid"], Value::Null, "{game:?}");
            let input = json!({ "buttons": ["forward"], "turn": { "to": [0, 90] } });
            host.call("input", &input);
            let moving = advanced_state(&mut host, 10);
            assert_eq!(moving["origin"], json!(host.origin()), "{game:?}");
            assert_eq!(
                moving["velocity"],
                json!(host.vector("velocity")),
                "{game:?}"
            );
            assert!(
                moving["velocity"][1].as_f64().unwrap() > 0.0,
                "{game:?}: {moving}"
            );
            assert_eq!(moving["angles"][1], 90.0, "{game:?}");
        }
    }

    // spec AGPLAY-2.3: an advance whose last frame loads a level is answered with the player
    // loading until the client has signed on to it, then alive, in each game
    #[test]
    fn the_digest_says_loading_until_the_client_signs_on() {
        for (name, spec) in DIGEST_GAMES {
            let mut host = settled_as(spec);
            // QW-22.1: QuakeWorld's level change is `map`, which its `changelevel` queues.
            host.call("console", &json!({ "command": "map floor" }));
            let loading = advanced_state(&mut host, 1);
            assert_eq!(loading["player"], "loading", "{name}: {loading}");
            assert_eq!(loading["level"]["map"], "floor", "{name}");
            assert!(loading.get("bar").is_none(), "{name}: nothing more");
            let signed_on = advanced_state(&mut host, 72);
            assert_eq!(signed_on["player"], "alive", "{name}: {signed_on}");
        }
    }

    // spec AGPLAY-2.10: each distance is to the entity's box, no farther than its origin
    // spec AGPLAY-2.6: the digest lists the entities the client was last sent within the
    // radius of the player, the player left out, each with its edict, the server's classname
    // and health, and the client's origin and model, nearest first
    #[test]
    fn the_digest_lists_the_entities_near_the_player() {
        for (name, spec) in DIGEST_GAMES {
            let mut host = settled_as(spec);
            for x in ["300", "100"] {
                let origin = json!([{ "key": "origin", "value": format!("{x} 0 -6") }]);
                let params = json!({ "classname": "monster_thing", "keyvalues": origin });
                host.call("entity/spawn", &params);
            }
            let near = advanced_state(&mut host, 5);
            let entities = near["entities"].as_array().unwrap();
            assert_eq!(entities.len(), 2, "{name}: {near}");
            let player = host.origin();
            for (entity, x) in entities.iter().zip([100.0, 300.0]) {
                assert_eq!(entity["classname"], "monster_thing", "{name}");
                assert_eq!(entity["health"], 30.0, "{name}");
                assert_eq!(entity["model"], "progs/player.mdl", "{name}");
                assert_eq!(entity["origin"], json!([x, 0.0, -6.0]), "{name}");
                // AGPLAY-2.10: the distance is to the monster's box, which each game's
                // `setmodel` sizes its own way, at most 32 units across from its origin.
                let away = f64::from(((x - player[0]).powi(2) + (-6.0 - player[2]).powi(2)).sqrt());
                let distance = entity["distance"].as_f64().unwrap();
                assert!(
                    distance <= away + 1e-3 && distance >= away - 32.0,
                    "{name}: {distance} from a box whose origin is {away} away"
                );
                assert_ne!(entity["edict"], 1, "{name}: the player is left out");
            }
            let close = host.call("state", &json!({ "radius": 200 })).0;
            assert_eq!(close["entities"].as_array().unwrap().len(), 1, "{name}");
        }
    }

    mod find_exit;
    mod goto;
    mod sound;
    mod until;
    mod view;
    mod weapon;
}
