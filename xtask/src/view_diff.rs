// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask view-diff [--game hexen2] [--map <name>]... [-- <engine word>...]`: the view
//! differential (P3-28, L-124, VIEWDIFF). Each map's start plays through the view oracle, id's
//! whole engine headless, or uHexen2's for Hexen II, and through the preview host's
//! `--view-script`; their frames and sound are compared within the map's tolerances in
//! `docs/spec/engine/view-diff.md`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use qs_vfs::{LoadedFile, StdFs, Vfs};

use crate::oracles::{self, Game, Oracles};
use crate::release_host;

/// The spec whose table holds the tolerances (VIEWDIFF-5).
const TOLERANCES_DOC: &str = "docs/spec/engine/view-diff.md";
/// The markers around Quake's table.
const BEGIN: &str = "<!-- view-diff -->";
const END: &str = "<!-- /view-diff -->";
/// The markers around Hexen II's table (VIEWDIFF-7.3).
const HEXEN2_BEGIN: &str = "<!-- view-diff hexen2 -->";
const HEXEN2_END: &str = "<!-- /view-diff hexen2 -->";

/// id1's maps, the episodes', the start, the end and the deathmatch maps: the routes run with
/// no `--map`.
const ID1_MAPS: [&str; 38] = [
    "start", "e1m1", "e1m2", "e1m3", "e1m4", "e1m5", "e1m6", "e1m7", "e1m8", "e2m1", "e2m2",
    "e2m3", "e2m4", "e2m5", "e2m6", "e2m7", "e3m1", "e3m2", "e3m3", "e3m4", "e3m5", "e3m6", "e3m7",
    "e4m1", "e4m2", "e4m3", "e4m4", "e4m5", "e4m6", "e4m7", "e4m8", "end", "dm1", "dm2", "dm3",
    "dm4", "dm5", "dm6",
];

/// Hexen II's maps in `data1`'s paks, the demo's, the four episodes', the end's and the
/// deathmatch maps: the routes run with `--game hexen2` and no `--map` (VIEWDIFF-7.3). The
/// mission pack's are named with `--map` and `-portals`.
const HEXEN2_MAPS: [&str; 42] = [
    "demo1", "demo2", "demo3", "village1", "village2", "village3", "village4", "village5",
    "rider1a", "meso1", "meso2", "meso3", "meso4", "meso5", "meso6", "meso8", "meso9", "egypt1",
    "egypt2", "egypt3", "egypt4", "egypt5", "egypt6", "egypt7", "rider2c", "romeric1", "romeric2",
    "romeric3", "romeric4", "romeric5", "romeric6", "romeric7", "cath", "tower", "castle4",
    "castle5", "eidolon", "ravdm1", "ravdm2", "ravdm3", "ravdm4", "ravdm5",
];

/// The frames before the first shot: three seconds for the map to load and the client to
/// settle, so its first sounds, heard before the player's view is the listener's, are over
/// (VIEWDIFF-5.7).
const SETTLE_FRAMES: u32 = 216;
/// The frames after the shots, for the sound: three seconds (VIEWDIFF-5.7).
const SOUND_FRAMES: u32 = 216;
/// The frames after each place: a quarter of a second, so the eye's step smoothing, 12 units
/// behind at most and catching up at 80 a second, has settled (VIEWDIFF-2.4).
const PLACE_FRAMES: u32 = 18;

/// The width and height of a frame (VIEWDIFF-2.1).
const SIZE: (usize, usize) = (320, 240);
/// The side of a block of VIEWDIFF-3.1.
const BLOCK: usize = 4;

/// `cargo xtask view-diff`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The game: Quake's against id's engine, or Hexen II's against uHexen2's (L-124).
    #[arg(long, value_enum, default_value_t = ViewGame::Quake)]
    game: ViewGame,
    /// Play this map's start, or the route of this name (`demo1-paladin`, VIEWDIFF-7.6);
    /// repeated, each in turn. Without it, every route of the game's.
    #[arg(long = "map")]
    maps: Vec<String>,
    /// Another option for the preview host, repeated: `--host-arg=--look --host-arg=glquake`
    /// draws GLQuake's look, which the comparison should fail.
    #[arg(long = "host-arg", allow_hyphen_values = true)]
    host_args: Vec<String>,
    /// The engine's command line, after `--`: `-basedir <dir>`, `-game <dir>`.
    #[arg(last = true)]
    engine: Vec<String>,
}

/// A map's tolerances (VIEWDIFF-5.2).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tolerance {
    /// The most a frame's difference may be (VIEWDIFF-3.3).
    frame: f64,
    /// How far from 1 a frame's brightness may be (VIEWDIFF-3.3).
    brightness: f64,
    /// The most the sound's difference may be (VIEWDIFF-4.3).
    sound: f64,
}

/// Plays each map's start through both engines and compares them; returns whether every map
/// passed.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    if cfg!(windows) {
        // VIEWDIFF-2.6: id's Windows client needs its DirectX and MGL drivers.
        return Err("the view oracle is built on Linux and macOS only (VIEWDIFF-2.6)".into());
    }
    let engine = absolute(&args.engine)?;
    let doc = fs::read_to_string(root.join(TOLERANCES_DOC))
        .map_err(|e| format!("{TOLERANCES_DOC}: {e}"))?;
    let game = args.game;
    let tolerances = parse_tolerances(&doc, game.markers())?;
    let built = oracles::build(root)?;
    let host = release_host::build(root)?;
    let oracle_words = game.oracle_words(&built, &engine)?;
    let out = root.join("target/view-diff");
    fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let routes: Vec<Route> = if args.maps.is_empty() {
        game.routes()
    } else {
        // A new game is named as its route is (`demo1-paladin`), any other name a map's start.
        let all = game.routes();
        args.maps
            .iter()
            .map(|name| {
                all.iter()
                    .find(|route| route.name() == *name)
                    .cloned()
                    .unwrap_or_else(|| Route::Start(name.clone()))
            })
            .collect()
    };
    let mut passed = true;
    for route in &routes {
        let name = route.name();
        let map = route.map();
        let tolerance = tolerance_of(&tolerances, &name)?;
        let (start, monsters) = game.player_start(&engine, map)?;
        let dir = out.join(&name);
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let run = |side: Side| -> Result<(), String> {
            let script = dir.join(format!("{side}.view"));
            fs::write(&script, route.script(start, side))
                .map_err(|e| format!("{}: {e}", script.display()))?;
            let audio = dir.join(format!("{side}.raw"));
            let mut command = if side == Side::Id {
                let mut command = Command::new(game.oracle(&built));
                command.arg(&script).arg(&audio).args(&oracle_words);
                command
            } else {
                let mut command = Command::new(&host);
                let words = HostWords::split(&engine);
                command
                    .args(&words.options)
                    .args(game.host_words(&args.host_args))
                    .args(&args.host_args)
                    .arg("--view-script")
                    .arg(&script)
                    .arg(&audio)
                    .arg("--")
                    .args(&words.engine);
                command
            };
            let output = command
                .current_dir(&dir)
                .output()
                .map_err(|e| format!("{side}: {e}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "{side} on {map} stopped with {}: {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                ))
            }
        };
        run(Side::Id)?;
        run(Side::Host)?;
        let mut lines = Vec::new();
        let mut ok = true;
        for &shot in route.shots() {
            let read = |side: Side| {
                let path = dir.join(format!("{side}-{shot}.ppm"));
                fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
            };
            let frames = compare_frames(&read(Side::Id)?, &read(Side::Host)?);
            let (verdict, text) = match frames {
                Ok(frame) => {
                    let fits = frame.fits(game.shot_tolerance(shot, tolerance));
                    (
                        fits,
                        format!(
                            "{shot} difference {:.2}, brightness {:.3}",
                            frame.difference, frame.brightness
                        ),
                    )
                }
                Err(why) => (false, format!("{shot} {why}")),
            };
            ok &= verdict;
            lines.push(text);
        }
        let sound = |side: Side| {
            let path = dir.join(format!("{side}.raw"));
            fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let heard = compare_sound(&sound(Side::Id)?, &sound(Side::Host)?);
        let (verdict, text) = match heard {
            // VIEWDIFF-5.3: a monster in earshot idles at random, at other times in each.
            _ if monsters => (true, "sound not compared: a monster in earshot".to_owned()),
            Sound::Silent => (true, "both silent".to_owned()),
            Sound::OneSilent => (false, "one is silent".to_owned()),
            Sound::Short => (
                false,
                "a recording is shorter than three seconds".to_owned(),
            ),
            Sound::Difference(difference) => (
                difference <= tolerance.sound,
                format!("sound difference {difference:.3}"),
            ),
        };
        ok &= verdict;
        lines.push(text);
        println!(
            "{}  view-diff {name}: {}",
            if ok { "ok  " } else { "FAIL" },
            lines.join(", ")
        );
        passed &= ok;
    }
    Ok(passed)
}

/// The engine words with `-basedir`'s directory made absolute: both engines run in the map's
/// own directory under `target/view-diff`.
fn absolute(engine: &[String]) -> Result<Vec<String>, String> {
    let mut words = engine.to_vec();
    let mut iter = words.iter_mut();
    while let Some(word) = iter.next() {
        if word == "-basedir"
            && let Some(dir) = iter.next()
        {
            *dir = std::path::absolute(dir.as_str())
                .map_err(|e| format!("{dir}: {e}"))?
                .to_string_lossy()
                .into_owned();
        }
    }
    Ok(words)
}

/// Each route's shots: the start's view, the view behind it, the main menu over the start's
/// view and the console down over it (VIEWDIFF-5.7).
const SHOTS: [&str; 4] = ["ahead", "behind", "menu", "console"];

/// The frames both consoles take to come down to half the 240-line frame, so the shot compares
/// them at rest (VIEWDIFF-5.7): id's slides 120 lines at `scr_conspeed`'s 300 a second in
/// 0.4 s (CON-3.1), the host's at QuakeSpasm's 300 times 240/600, 120 a second, in 1 s
/// (REND-13.13); a second and a quarter.
const CONSOLE_FRAMES: u32 = 90;
/// The menu's shot's tolerances (VIEWDIFF-5.5): the host draws the menu in QuakeSpasm's look,
/// the view behind it faded by black at 0.5 (REND-13.8), where id's software engine fades it
/// darker; on LibreQuake's maps the shot measured differences of 20 to 28.5 and brightnesses of
/// 1.18 to 1.56 on Linux and macOS.
const MENU_TOLERANCE: Tolerance = Tolerance {
    frame: 32.0,
    brightness: 0.6,
    sound: 0.0,
};
/// The console's shot's tolerances (VIEWDIFF-5.5): the host draws the console in QuakeSpasm's
/// look, its background at `scr_conalpha` 0.5 and its text at the frame's size (CON-5,
/// REND-13.8), where id's engine draws it opaque; differences of 7.8 to 19.3 and brightnesses of
/// 0.75 to 1.05 were measured.
const CONSOLE_TOLERANCE: Tolerance = Tolerance {
    frame: 22.0,
    brightness: 0.3,
    sound: 0.0,
};
/// Hexen II's menu's shot's tolerances (VIEWDIFF-7.8): the host fades the view with the GL
/// build's gold (H2-27.13), the oracle with the software build's `tinttab2.lmp`; on the 42
/// maps of `data1` and keep1 the shot measured differences of 4.0 to 10.9 and brightnesses of
/// 0.90 to 1.09.
const HEXEN2_MENU_TOLERANCE: Tolerance = Tolerance {
    frame: 12.0,
    brightness: 0.15,
    sound: 0.0,
};
/// Hexen II's console's shot's tolerances (VIEWDIFF-7.8): the host draws the console as
/// uHexen2's GL build does (H2-28.5), the oracle opaque; differences of 5.9 to 17.2 and
/// brightnesses of 0.73 to 1.17 were measured.
const HEXEN2_CONSOLE_TOLERANCE: Tolerance = Tolerance {
    frame: 20.0,
    brightness: 0.35,
    sound: 0.0,
};

/// The frames after the menu and the console close and before the sound's frames, so that the
/// menu's sounds are over: a second (VIEWDIFF-5.7).
const QUIET_FRAMES: u32 = 72;

/// The engine a script is for: id's, through the view oracle, or the preview host. Its name
/// starts each of its files' names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// id's engine, the view oracle.
    Id,
    /// The preview host.
    Host,
}

impl Side {
    /// The name its files start with.
    const fn name(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Host => "qs",
        }
    }

    /// The line its script starts with after the map, to draw without the map's fog: the
    /// host's `fog 0`, and nothing for id's engine, which has no fog (VIEWDIFF-5.7).
    const fn fog_off(self) -> &'static str {
        match self {
            Self::Id => "",
            Self::Host => NO_FOG,
        }
    }
}

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The host's protocol in the differential, id's 15 (VIEWDIFF-6.1): 666 rounds the angle the
/// player is placed at where id's engine truncates it; a `--host-arg` naming `--protocol` is
/// used in its place.
const HOST_PROTOCOL: [&str; 2] = ["--protocol", "15"];

/// The protocol options the host is given before `host_args`: [`HOST_PROTOCOL`] unless one of
/// them names a protocol, which clap would refuse to read twice (VIEWDIFF-6.1).
fn host_protocol(host_args: &[String]) -> &'static [&'static str] {
    // `--protocol`, or QuakeSpasm's `-protocol`, which the host reads too.
    if host_args
        .iter()
        .any(|a| a.trim_start_matches('-').starts_with("protocol"))
    {
        &[]
    } else {
        &HOST_PROTOCOL
    }
}

/// A route through both engines: a map's start (VIEWDIFF-5.7), or Hexen II's new game in a
/// class, through its menus (VIEWDIFF-7.6).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Route {
    /// The start of the map named.
    Start(String),
    /// A new game from the main menu, in the class, on `demo1`.
    NewGame(Hexen2Class),
}

/// The new game's shots: the class and difficulty menus and the status bar with the weapon,
/// after the game starts (VIEWDIFF-7.6).
const NEW_GAME_SHOTS: [&str; 3] = ["class", "difficulty", "hud"];
/// The map Hexen II's new game starts on, "`Cbuf_AddText ("map demo1\n");`" (H2-27.6).
const NEW_GAME_MAP: &str = "demo1";

impl Route {
    /// Its name: the map's, or the new game's map and class (`demo1-paladin`), its row in the
    /// tolerances and its directory.
    fn name(&self) -> String {
        match self {
            Self::Start(map) => map.clone(),
            Self::NewGame(class) => format!("{NEW_GAME_MAP}-{}", class.name()),
        }
    }

    /// The map it plays.
    fn map(&self) -> &str {
        match self {
            Self::Start(map) => map,
            Self::NewGame(_) => NEW_GAME_MAP,
        }
    }

    /// The shots it takes.
    const fn shots(&self) -> &'static [&'static str] {
        match self {
            Self::Start(_) => &SHOTS,
            Self::NewGame(_) => &NEW_GAME_SHOTS,
        }
    }

    /// Its script for `side`, from the map's start (VIEWDIFF-5.7, VIEWDIFF-7.6).
    fn script(&self, start: ([f32; 3], f32), side: Side) -> String {
        match self {
            Self::Start(map) => route(map, start, side),
            Self::NewGame(class) => new_game(*class, start, side),
        }
    }
}

/// The four classes of `data1`, in the class menu's order (H2-27.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hexen2Class {
    Paladin,
    Crusader,
    Necromancer,
    Assassin,
}

impl Hexen2Class {
    /// Every class, in the menu's order.
    const ALL: [Self; 4] = [
        Self::Paladin,
        Self::Crusader,
        Self::Necromancer,
        Self::Assassin,
    ];

    /// Its name in a route's name.
    const fn name(self) -> &'static str {
        match self {
            Self::Paladin => "paladin",
            Self::Crusader => "crusader",
            Self::Necromancer => "necromancer",
            Self::Assassin => "assassin",
        }
    }

    /// Its row in the class menu, from the top, where the cursor starts.
    const fn row(self) -> usize {
        match self {
            Self::Paladin => 0,
            Self::Crusader => 1,
            Self::Necromancer => 2,
            Self::Assassin => 3,
        }
    }
}

/// The frames a menu's title takes to slide down and the plaque to settle: half a second
/// (H2-27.2).
const MENU_FRAMES: u32 = 36;

/// The script of a new game in `class` for `side` (VIEWDIFF-7.6): the start's map loaded and the
/// view placed, the main menu opened, Enter on "SINGLE PLAYER" and on "NEW GAME", `y` to the
/// prompt a running level asks, the class chosen and its menu shot, Enter and the difficulty
/// menu shot, Enter on the first difficulty, which starts `demo1`; then at its start the status
/// bar and the weapon shot, and the frames for the sound.
fn new_game(class: Hexen2Class, (origin, yaw): ([f32; 3], f32), side: Side) -> String {
    let fog = side.fog_off();
    let [x, y, z] = origin;
    let place = format!("place {x} {y} {z} 0 {yaw}\n");
    let down = "key downarrow\n".repeat(class.row());
    format!(
        "map {NEW_GAME_MAP}\n{fog}frames {SETTLE_FRAMES}\n{place}frames {PLACE_FRAMES}\n\
         togglemenu\nframes {MENU_FRAMES}\nkey enter\nframes {MENU_FRAMES}\n\
         key enter\nkey y\nframes {MENU_FRAMES}\n{down}frames {PLACE_FRAMES}\n\
         shot {side}-class.ppm\nkey enter\nframes {MENU_FRAMES}\nshot {side}-difficulty.ppm\n\
         key enter\nframes {SETTLE_FRAMES}\n{fog}{place}hud\nframes {PLACE_FRAMES}\n\
         shot {side}-hud.ppm\nframes {SOUND_FRAMES}\n"
    )
}

/// The host's line that turns off the fog a map's worldspawn sets, which id's engine does not
/// draw (VIEWDIFF-5.7, REND-10.5).
const NO_FOG: &str = "fog 0\n";

/// The script of `map`'s route for `side` (VIEWDIFF-5.7): the host's fog off,
/// settle, then a shot at the start's angle and one the other way, the main menu opened over
/// the start's view and shot, the console brought down over it and shot, both closed, a second
/// of quiet, then the frames for the sound. Each shot follows a `place`, after which alone the
/// oracle draws (VIEWDIFF-2.4).
fn route(map: &str, (origin, yaw): ([f32; 3], f32), side: Side) -> String {
    let fog = side.fog_off();
    let [x, y, z] = origin;
    let behind = (yaw + 180.0).rem_euclid(360.0);
    let ahead = format!("place {x} {y} {z} 0 {yaw}\nframes {PLACE_FRAMES}\n");
    format!(
        "map {map}\n{fog}frames {SETTLE_FRAMES}\n\
         {ahead}shot {side}-ahead.ppm\n\
         place {x} {y} {z} 0 {behind}\nframes {PLACE_FRAMES}\nshot {side}-behind.ppm\n\
         {ahead}togglemenu\nframes {PLACE_FRAMES}\nshot {side}-menu.ppm\ntogglemenu\n\
         {ahead}toggleconsole\nframes {CONSOLE_FRAMES}\nshot {side}-console.ppm\n\
         toggleconsole\nframes {QUIET_FRAMES}\n\
         frames {SOUND_FRAMES}\n"
    )
}

/// The game a run compares, and the engine it is held to (L-124).
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum ViewGame {
    /// Quake, against id's engine (`view-oracle`).
    Quake,
    /// Hexen II, against uHexen2's (`hexen2-view-oracle`, VIEWDIFF-7).
    #[value(name = "hexen2")]
    Hexen2,
}

impl ViewGame {
    /// The tolerances a shot is held to: the menu's and the console's own, by the game, the
    /// map's for the view (VIEWDIFF-5.2, VIEWDIFF-5.5, VIEWDIFF-7.8).
    fn shot_tolerance(self, shot: &str, map: Tolerance) -> Tolerance {
        match (shot, self) {
            ("menu", Self::Quake) => MENU_TOLERANCE,
            ("console", Self::Quake) => CONSOLE_TOLERANCE,
            ("menu", Self::Hexen2) => HEXEN2_MENU_TOLERANCE,
            ("console", Self::Hexen2) => HEXEN2_CONSOLE_TOLERANCE,
            _ => map,
        }
    }

    /// The oracle program that plays the game.
    fn oracle(self, oracles: &Oracles<'_>) -> PathBuf {
        match self {
            Self::Quake => oracles.view.clone(),
            Self::Hexen2 => oracles.hexen2_view.clone(),
        }
    }

    /// The routes run with no `--map`: each map's start, and Hexen II's new game in each class
    /// (VIEWDIFF-7.6).
    fn routes(self) -> Vec<Route> {
        let starts: &[&str] = match self {
            Self::Quake => &ID1_MAPS,
            Self::Hexen2 => &HEXEN2_MAPS,
        };
        let new_games: &[Hexen2Class] = match self {
            Self::Quake => &[],
            Self::Hexen2 => &Hexen2Class::ALL,
        };
        starts
            .iter()
            .map(|&map| Route::Start(map.to_owned()))
            .chain(new_games.iter().map(|&class| Route::NewGame(class)))
            .collect()
    }

    /// The markers around the game's table of tolerances.
    const fn markers(self) -> (&'static str, &'static str) {
        match self {
            Self::Quake => (BEGIN, END),
            Self::Hexen2 => (HEXEN2_BEGIN, HEXEN2_END),
        }
    }

    /// The oracle's engine words, from the run's: id's engine takes them as they are; uHexen2
    /// writes its configuration and level states into the game folder, so it reads a copy of
    /// the install's `data1` as its `-basedir`, the Hexen II server oracle's (VIEWDIFF-7.1).
    fn oracle_words(self, oracles: &Oracles<'_>, engine: &[String]) -> Result<Vec<String>, String> {
        match self {
            Self::Quake => Ok(engine.to_vec()),
            Self::Hexen2 => {
                let launch = Game::Hexen2.launch(oracles, engine, None)?;
                let mut words = launch.words;
                if let Some(dir) = launch.dir {
                    words.push(BASEDIR.to_owned());
                    words.push(dir.to_string_lossy().into_owned());
                }
                Ok(words)
            }
        }
    }

    /// The host's options before `host_args`: Quake's protocol (VIEWDIFF-6.1), or Hexen II's
    /// game definition, whose protocol is its own (H2-18).
    fn host_words(self, host_args: &[String]) -> &'static [&'static str] {
        match self {
            Self::Quake => host_protocol(host_args),
            Self::Hexen2 => &HEXEN2_DEFINITION,
        }
    }

    /// The origin and yaw of `map`'s first `info_player_start`, read through the game's search
    /// path for the engine words (VIEWDIFF-5.7, VIEWDIFF-7.2), and whether a monster stands in
    /// earshot of it (VIEWDIFF-5.3) or a rider rides the level (VIEWDIFF-7.5).
    fn player_start(self, engine: &[String], map: &str) -> Result<(([f32; 3], f32), bool), String> {
        let (vfs, format) = match self {
            Self::Quake => (Vfs::new(StdFs, engine, "."), qs_bsp::BspFormat::Quake),
            Self::Hexen2 => (Vfs::hexen2(StdFs, engine, "."), qs_bsp::BspFormat::Hexen2),
        };
        let vfs = vfs.map_err(|e| format!("{e:?}"))?;
        let name = format!("maps/{map}.bsp");
        let bytes = vfs
            .load(name.as_bytes())
            .map_err(|e| format!("{name}: {e:?}"))?
            .map(LoadedFile::into_bytes)
            .ok_or_else(|| format!("{name} is not on the game's search path"))?;
        let bsp = qs_bsp::Bsp::read_format(&bytes, qs_bsp::BspLoader::default(), format, &[])
            .map_err(|e| e.message(&name))?;
        let text = String::from_utf8_lossy(bsp.entities()).into_owned();
        let start = start_of(&text).ok_or_else(|| format!("{name} has no info_player_start"))?;
        Ok((start, monster_near(&text, start.0) || self.rider_in(&text)))
    }

    /// Whether a Hexen II rider is in the entity text `text`: each rides the level along its
    /// `rider_path`s, into earshot of any start (VIEWDIFF-7.5). Quake has none.
    fn rider_in(self, text: &str) -> bool {
        match self {
            Self::Quake => false,
            Self::Hexen2 => entities(text).any(|pairs| {
                pairs.chunks(2).any(|pair| {
                    pair.first() == Some(&"classname")
                        && pair
                            .get(1)
                            .is_some_and(|class| HEXEN2_RIDERS.contains(class))
                })
            }),
        }
    }
}

/// Hexen II's four riders, the bosses that ride the level (VIEWDIFF-7.5).
const HEXEN2_RIDERS: [&str; 4] = [
    "rider_famine",
    "rider_death",
    "rider_pestilence",
    "rider_war",
];

/// The engine word that names the base folder.
const BASEDIR: &str = "-basedir";
/// The engine words the host reads as its own options, each with a value, as the engines
/// write them (ADR-0008).
const HOST_VALUED_OPTIONS: [&str; 2] = [BASEDIR, "-game"];
/// The engine words the host reads as its own options with no value.
const HOST_FLAGS: [&str; 2] = ["-rogue", "-hipnotic"];

/// The run's engine words as the host takes them (VIEWDIFF-7.3): its own options first, the
/// rest, such as Hexen II's `-portals`, after `--`.
#[derive(Debug, Default, PartialEq, Eq)]
struct HostWords {
    /// `-basedir`, `-game` and their values, `-rogue` and `-hipnotic`.
    options: Vec<String>,
    /// Every other word, in its order.
    engine: Vec<String>,
}

impl HostWords {
    /// `engine` split into the host's options and the words after `--`.
    fn split(engine: &[String]) -> Self {
        let mut words = Self::default();
        let mut iter = engine.iter();
        while let Some(word) = iter.next() {
            if HOST_VALUED_OPTIONS.contains(&word.as_str()) {
                words.options.push(word.clone());
                words.options.extend(iter.next().cloned());
            } else if HOST_FLAGS.contains(&word.as_str()) {
                words.options.push(word.clone());
            } else {
                words.engine.push(word.clone());
            }
        }
        words
    }
}

/// The host's option that plays Hexen II (QW-1.2, H2-8).
const HEXEN2_DEFINITION: [&str; 2] = [
    qs_engine::LaunchSpec::DEFINITION,
    qc_progs::Game::Hexen2.name(),
];

/// How far a monster's idle sound carries: `SND_NOMINAL_CLIP_DIST` over an attenuation of 1,
/// the least an idle sound has (SND-3.2, VIEWDIFF-5.3).
const EARSHOT: f32 = 1000.0;

/// Whether an entity of the text `text` whose class starts `monster_` stands within
/// [`EARSHOT`] of `origin` (VIEWDIFF-5.3).
fn monster_near(text: &str, origin: [f32; 3]) -> bool {
    entities(text).any(|pairs| {
        let value = |key: &str| {
            pairs
                .chunks(2)
                .find(|pair| pair.first() == Some(&key))
                .and_then(|pair| pair.get(1).copied())
        };
        value("classname").is_some_and(|class| class.starts_with("monster_"))
            && value("origin").and_then(vector).is_some_and(|at| {
                let [dx, dy, dz] = [at[0] - origin[0], at[1] - origin[1], at[2] - origin[2]];
                (dx * dx + dy * dy + dz * dz).sqrt() < EARSHOT
            })
    })
}

/// Each entity of the text `text` as its quoted words, keys and values in turn.
fn entities(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.split('{').skip(1).filter_map(|entity| {
        let body = entity.split('}').next()?;
        Some(body.split('"').skip(1).step_by(2).collect())
    })
}

/// The three numbers of `text`, if it is three numbers.
fn vector(text: &str) -> Option<[f32; 3]> {
    let numbers: Vec<f32> = text
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    <[f32; 3]>::try_from(numbers).ok()
}

/// The first `info_player_start` of the entity text `text`: its `origin`, and its `angle`, 0
/// without one.
fn start_of(text: &str) -> Option<([f32; 3], f32)> {
    for pairs in entities(text) {
        let value = |key: &str| {
            pairs
                .chunks(2)
                .find(|pair| pair.first() == Some(&key))
                .and_then(|pair| pair.get(1).copied())
        };
        if value("classname") != Some("info_player_start") {
            continue;
        }
        let origin = vector(value("origin")?)?;
        let yaw = value("angle").and_then(|a| a.parse().ok()).unwrap_or(0.0);
        return Some((origin, yaw));
    }
    None
}

/// The tolerances table of `doc` (VIEWDIFF-5.2): map name or `*`, the three numbers, and why.
fn parse_tolerances(
    doc: &str,
    (begin, end): (&str, &str),
) -> Result<Vec<(String, Tolerance)>, String> {
    let start = doc
        .find(begin)
        .ok_or_else(|| format!("{TOLERANCES_DOC} has no {begin}"))?;
    let end = doc
        .find(end)
        .ok_or_else(|| format!("{TOLERANCES_DOC} has no {end}"))?;
    let table = doc.get(start..end).unwrap_or_default();
    let mut rows = Vec::new();
    for line in table.lines().filter(|line| line.starts_with('|')).skip(2) {
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let [map, frame, brightness, sound, _why] = <[&str; 5]>::try_from(cells)
            .map_err(|_| format!("{TOLERANCES_DOC}: a row has not five cells: {line}"))?;
        let number = |cell: &str| {
            cell.parse::<f64>()
                .map_err(|_| format!("{TOLERANCES_DOC}: not a number: {cell}"))
        };
        rows.push((
            map.trim_matches('`').to_owned(),
            Tolerance {
                frame: number(frame)?,
                brightness: number(brightness)?,
                sound: number(sound)?,
            },
        ));
    }
    Ok(rows)
}

/// The tolerance of `map`: its row, else the `*` row's (VIEWDIFF-5.2).
fn tolerance_of(rows: &[(String, Tolerance)], map: &str) -> Result<Tolerance, String> {
    rows.iter()
        .find(|(name, _)| name == map)
        .or_else(|| rows.iter().find(|(name, _)| name == "*"))
        .map(|(_, tolerance)| *tolerance)
        .ok_or_else(|| format!("{TOLERANCES_DOC} has no row for {map} and no `*` row"))
}

/// How two frames compare (VIEWDIFF-3.2).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frames {
    /// The mean absolute difference of the blocks' luma, 0 to 255.
    difference: f64,
    /// Our mean luma over the oracle's.
    brightness: f64,
}

impl Frames {
    /// Whether they are within `tolerance` (VIEWDIFF-3.3).
    fn fits(self, tolerance: Tolerance) -> bool {
        self.difference <= tolerance.frame && (self.brightness - 1.0).abs() <= tolerance.brightness
    }
}

/// The oracle's frame `id` against ours, `qs`, both binary PPMs (VIEWDIFF-3).
fn compare_frames(id: &[u8], qs: &[u8]) -> Result<Frames, String> {
    let id = blocks(id).ok_or("the oracle's frame is not a 320 by 240 binary PPM")?;
    let qs = blocks(qs).ok_or("our frame is not a 320 by 240 binary PPM")?;
    let count = count_f64(id.len());
    let difference = id.iter().zip(&qs).map(|(a, b)| (a - b).abs()).sum::<f64>() / count;
    let id_mean = id.iter().sum::<f64>() / count;
    let qs_mean = qs.iter().sum::<f64>() / count;
    let brightness = if id_mean > 0.0 {
        qs_mean / id_mean
    } else if qs_mean > 0.0 {
        f64::INFINITY
    } else {
        1.0
    };
    Ok(Frames {
        difference,
        brightness,
    })
}

/// The header both engines write before a frame's pixels (VIEWDIFF-1.4, VIEWDIFF-2.1).
const PPM_HEADER: &[u8] = b"P6\n320 240\n255\n";
/// The blocks across and down a frame: 320 and 240 over [`BLOCK`] (VIEWDIFF-3.1).
const COLUMNS: usize = 80;
const ROWS: usize = 60;
/// The bytes of one row of pixels.
const ROW_BYTES: usize = 320 * 3;

/// The 4 by 4 blocks' mean luma of a 320 by 240 binary PPM, rows top first (VIEWDIFF-3.1);
/// `None` for any other file.
fn blocks(ppm: &[u8]) -> Option<Vec<f64>> {
    let pixels = ppm.strip_prefix(PPM_HEADER)?;
    let (width, height) = SIZE;
    if pixels.len() != ROW_BYTES.checked_mul(height)? || width.checked_mul(3)? != ROW_BYTES {
        return None;
    }
    let mut sums = vec![0.0; COLUMNS.checked_mul(ROWS)?];
    for (y, row) in pixels.as_chunks::<ROW_BYTES>().0.iter().enumerate() {
        let (rgb, _) = row.as_chunks::<3>();
        for (x, &[r, g, b]) in rgb.iter().enumerate() {
            let luma = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
            let at = y
                .checked_div(BLOCK)?
                .checked_mul(COLUMNS)?
                .checked_add(x.checked_div(BLOCK)?)?;
            *sums.get_mut(at)? += luma;
        }
    }
    let per = count_f64(BLOCK.checked_mul(BLOCK)?);
    Some(sums.into_iter().map(|sum| sum / per).collect())
}

/// How two recordings compare (VIEWDIFF-4).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sound {
    /// Neither has a sound (VIEWDIFF-4.2).
    Silent,
    /// One has none and the other has (VIEWDIFF-4.2).
    OneSilent,
    /// One recording is shorter than the windows compared (VIEWDIFF-4.1).
    Short,
    /// The mean of the windows' absolute differences over the oracle's mean (VIEWDIFF-4.3).
    Difference(f64),
}

/// The oracle's recording `id` against ours, `qs`, 16-bit little-endian stereo (VIEWDIFF-4).
fn compare_sound(id: &[u8], qs: &[u8]) -> Sound {
    let id = envelope(id);
    let qs = envelope(qs);
    if id.len() < LISTENED || qs.len() < LISTENED {
        return Sound::Short;
    }
    let silent = |levels: &[f64]| levels.iter().all(|&level| level == 0.0);
    let (id, qs) = (id.as_slice(), qs.as_slice());
    let (id, qs) = (
        if silent(id) { &[][..] } else { id },
        if silent(qs) { &[][..] } else { qs },
    );
    match (id.is_empty(), qs.is_empty()) {
        (true, true) => Sound::Silent,
        (true, false) | (false, true) => Sound::OneSilent,
        (false, false) => {
            // VIEWDIFF-4.3: the least difference over the shifts of up to two windows either
            // way, ours against theirs.
            let mut least = f64::INFINITY;
            let ours = (0..=MOST_SHIFT).map(|n| (id, qs.get(n..).unwrap_or_default()));
            let theirs = (1..=MOST_SHIFT).map(|n| (id.get(n..).unwrap_or_default(), qs));
            for (id, qs) in ours.chain(theirs) {
                let both = id.len().min(qs.len());
                let difference: f64 = id.iter().zip(qs).map(|(a, b)| (a - b).abs()).sum();
                let level: f64 = id.iter().take(both).sum();
                let relative = if level > 0.0 { difference / level } else { 0.0 };
                least = least.min(relative);
            }
            Sound::Difference(least)
        }
    }
}

/// The samples of a quarter of a second, both channels: 2756 frames of 11025 a second
/// (VIEWDIFF-4.1).
const WINDOW: usize = 2756 * 2;

/// The windows compared: the route's last three seconds, its sound frames (VIEWDIFF-4.1).
const LISTENED: usize = 12;
/// The most windows one recording is shifted against the other (VIEWDIFF-4.3).
const MOST_SHIFT: usize = 2;

/// The root mean square of each quarter of a second of `raw`, both channels, over its last
/// [`LISTENED`] windows (VIEWDIFF-4.1).
fn envelope(raw: &[u8]) -> Vec<f64> {
    let (pairs, _) = raw.as_chunks::<2>();
    let samples: Vec<f64> = pairs
        .iter()
        .map(|&pair| f64::from(i16::from_le_bytes(pair)))
        .collect();
    let levels: Vec<f64> = samples
        .as_chunks::<WINDOW>()
        .0
        .iter()
        .map(|w| (w.iter().map(|s| s * s).sum::<f64>() / count_f64(WINDOW)).sqrt())
        .collect();
    let skip = levels.len().saturating_sub(LISTENED);
    levels.into_iter().skip(skip).collect()
}

/// A count as a float: the counts here are far below 2^53.
#[expect(
    clippy::cast_precision_loss,
    reason = "a pixel or sample count, far below f64's exact range"
)]
fn count_f64(n: usize) -> f64 {
    n as f64
}

#[cfg(test)]
mod tests;
