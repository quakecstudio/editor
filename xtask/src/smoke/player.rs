// SPDX-License-Identifier: GPL-3.0-or-later

//! The discovery player: plays a level as a person who has never seen it, from what
//! `game.state` shows and never from the map (`docs/agents/play-testing.md`, AGPLAY-5). Each
//! step it does the first of these that applies:
//!
//! 1. It shoots the nearest foe it has a clear shot at, with the best weapon it holds.
//! 2. It walks to the nearest item, key, button, door, lift or train it has seen and not yet
//!    reached.
//! 3. It walks to the nearest slipgate it has seen: a teleport surface (AGPLAY-5.4), which is
//!    how a level shows its exit.
//! 4. It walks to the nearest place it has seen and not visited.
//!
//! Each rule below was found by a generated level the player could not finish without it (the
//! spike of L-254, 2026-12-21).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Value, json};

use super::surface::{CallError, Surface};

/// How far around the player a digest lists what it sees.
const RADIUS: f64 = 2048.0;
/// The most frames one walk runs (`game.goto`'s limit).
const WALK_FRAMES: u64 = 720;
/// The frames of one volley at a foe: a quarter of a second.
const VOLLEY_FRAMES: u64 = 18;
/// Volleys at one foe that take no health before the player leaves it: a zombie, or a foe
/// out of the weapon's reach.
const MAX_VOLLEYS: u32 = 6;
/// How near the player, the nearest point of its box, a foe that blocks is in the way of a walk
/// that ended `stuck`: within a stride of the player's own box, 16 units across.
const FOE_IN_THE_WAY: f64 = 48.0;

/// How a call that moved the player ended, for what it says of the foes about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Walked {
    /// It went on, or ended for another reason.
    On,
    /// A walk ended `stuck`.
    Stuck,
}
/// Frames waited at a door after reaching it, and before giving up for lack of targets: two
/// seconds, as long as a door of id's takes to open.
const LOOK_AGAIN_FRAMES: u64 = 144;
/// How many times the player waits and looks again before it gives up: a turn of
/// [`LOOK_TURN`] each time, so it has looked all round.
const LOOKS: u32 = 4;
/// The degrees the player turns each time it looks again: a foe is seen only within 90 degrees
/// of where the player looks (AGPLAY-5.5).
const LOOK_TURN: f64 = 90.0;
/// How far off the nearest slime or lava in sight must be for the player to walk about: past what
/// it runs in a look again, two seconds at 320 units a second.
const WALK_ABOUT_CLEAR: f64 = 768.0;
/// How many turns of [`LOOK_TURN`] go all the way round.
const QUARTERS: u32 = 4;
/// The frames the player runs at a foe it can reach only with its first weapon, before a volley:
/// two seconds.
const CLOSE_IN_FRAMES: u64 = 144;
/// Walks to one target that end short of it before the target is given up.
const TRIES: u32 = 2;
/// Teleport surface points this close together belong to one slipgate.
const GATE_SPAN: f64 = 96.0;
/// How far above the floor a standing player's origin is (AGPLAY-5.3).
const STAND: f64 = 24.0;
/// How far below a slipgate's middle each walk to it tries, in order. The digest gives a
/// teleport surface's point and not which way it faces. A gate in the floor, as the generator
/// lays one, is walked onto at its middle. One upright in a wall, as start's skill gates, has its
/// point halfway up its face, and its floor is lower.
const GATE_DROPS: [f64; 3] = [0.0, 2.0 * STAND, 4.0 * STAND];
/// An item this close to the player that the digest no longer lists was taken.
const TAKEN_WITHIN: f64 = 96.0;
/// Steps between checkpoints.
const CHECKPOINT_EVERY: u32 = 6;
/// The health the player keeps a checkpoint at, or more.
const CHECKPOINT_HEALTH: f64 = 60.0;
/// Deaths the reported run takes before it stops, and the falls into lava or slime that count as
/// deaths of the gating run, whose frames are its limit: Chthon knocks the player in time and again.
const MAX_DEATHS: u32 = 10;
const MAX_FALLS: u32 = 60;
/// Walks in a row that find no route from slime or lava before the player goes back: the nearest it
/// may climb out to come first.
const TRAPPED_AFTER: u32 = 4;
/// Walks in a row that run and leave the player within [`STILL`] units of where it stood before it
/// goes back: one that `god` keeps alive in a crusher holds it where it is, as in e2m2.
const WEDGED_AFTER: u32 = 6;
const STILL: f64 = 8.0;
/// The frames of one wait for a player in the air to land: a quarter of a second.
const LANDING_FRAMES: u64 = 18;
/// Waits for a player in the air to land before it plays on: five seconds, a fall of over 4,096
/// units at id's gravity of 800, or a jump on e1m8 at 100.
const LANDING_WAITS: u32 = 20;
/// The liquids that hurt a player, as the digest names them (AGPLAY-2.8).
const HURTING: [&str; 2] = ["slime", "lava"];
/// The name a run keeps its checkpoint under.
const CHECKPOINT: &str = "smoke";
/// How long one game command may take: a digest waits while a large map's graph is made.
const CALL_WAIT: Duration = Duration::from_secs(600);

/// The classnames, by prefix, of what the player walks to. Hexen II's spawn functions rename
/// their entities: `func_button` sets `classname` to "button" (`buttons.hc`), as `func_door`
/// does to "door" and `func_plat` to "plat".
const TARGETS: [&str; 15] = [
    "item_",
    "weapon_",
    "wp_",
    "art_",
    "puzzle_",
    "key_",
    "func_button",
    "button",
    "door",
    "func_door",
    "plat",
    "func_plat",
    "train",
    "func_train",
    "trigger_",
];
/// How many times the player, with nothing left to try, presses every button again and tries
/// every door again. A level's machinery may want its buttons in an order: e1m7's lightning
/// fires only once both electrodes have moved, and Chthon takes three bolts.
const PRESS_AGAIN: u32 = 12;
/// How far from the player the place it stands at may be: a cube of a wide look.
const SEARCHED_WITHIN: f64 = 128.0;
/// How many of those times come before it searches the level closely, which takes far more walks:
/// Chthon's three bolts.
const PRESS_BEFORE_SEARCH: u32 = 3;
/// How far the player must be from where a walk fell short for its target to be worth another try
/// from where it is.
const ELSEWHERE: f64 = 64.0;
/// How many times a target walks fell short of is tried again from elsewhere, so that places out
/// of reach from anywhere do not keep the player at them for ever.
const TRIES_ELSEWHERE: u32 = 3;
/// The classnames, by prefix, of plats. A walk to one ends where the player first touches it,
/// at its edge, where the plat would carry the player's box up over its edge into whatever
/// stands round its shaft (BOT-2.24); the player walks on to its middle.
const PLATS: [&str; 2] = ["plat", "func_plat"];
/// How near across the player comes to a plat's middle before it stops there.
const PLAT_MIDDLE: f64 = 32.0;
/// How long the player walks on into a slipgate its route ended before, or onto a plat: a second.
const STEP_INTO_FRAMES: u32 = 72;
/// How far from a doorway the places are that the player visits again to look through it.
const DOORWAY_REACH: f64 = 128.0;
/// How the player's walks wade, in the order tried (AGPLAY-4.29): first a route that keeps out of
/// slime and lava, then, when none leads there, one through them, as e1m4's lift is reached
/// across a slime floor.
const WADINGS: [&str; 2] = ["dry", "through"];
/// The classnames, by prefix, of what the player presses or shoots to open something: buttons,
/// and triggers, which the digest lists only when a shot sets them off (AGPLAY-2.19). Setting
/// one off sends the player back to the doors.
const BUTTONS: [&str; 3] = ["func_button", "button", "trigger_"];
/// The classnames, by prefix, of doors: tried again whenever the items held change.
const DOORS: [&str; 2] = ["door", "func_door"];
/// The classnames, by prefix, of what is taken by walking onto it: Quake's items and weapons,
/// and Hexen II's weapons, artifacts and puzzle pieces.
const TAKEN: [&str; 5] = ["item_", "weapon_", "wp_", "art_", "puzzle_"];

/// Quake's weapons, best first: the name `bar.weapons` gives each, its status bar picture's
/// (`inv_<name>`, HUD-1.4, in `IT_SHOTGUN` to `IT_LIGHTNING`'s order), the impulse that selects
/// it and the ammunition it uses.
const WEAPONS: [(&str, u8, &str); 7] = [
    ("lightng", 8, "cells"),
    ("srlaunch", 7, "rockets"),
    ("snailgun", 5, "nails"),
    ("sshotgun", 3, "shells"),
    ("nailgun", 4, "nails"),
    ("rlaunch", 6, "rockets"),
    ("shotgun", 2, "shells"),
];
/// Each Hexen II class, by the name `bar.class_name` gives, with the blue and the green mana its
/// fourth, third and second weapons fire with, without the Tome of Power (BOT-10.3).
const CLASS_MANA: [(&str, [[f64; 2]; 3]); 4] = [
    ("Paladin", [[2.0, 2.0], [0.0, 2.0], [0.0, 0.0]]),
    ("Crusader", [[2.0, 2.0], [0.0, 8.0], [1.0, 0.0]]),
    ("Necromancer", [[8.0, 8.0], [0.0, 1.0], [2.0, 0.0]]),
    ("Assassin", [[1.0, 1.0], [0.0, 3.0], [3.0, 0.0]]),
];
/// Hexen II's weapon impulses, best first, matching [`CLASS_MANA`]'s order (`W_ChangeWeapon`).
const CLASS_IMPULSES: [u8; 3] = [4, 3, 2];
/// The Hexen II pickups that give each weapon: the fourth's head and staff give it together
/// (BOT-10.4).
const WEAPON_PICKUPS: [(u8, &[&str]); 3] = [
    (4, &["wp_weapon4_head", "wp_weapon4_staff"]),
    (3, &["wp_weapon3"]),
    (2, &["wp_weapon2"]),
];

/// Whether the player is safe from slime and lava.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Footing {
    /// It has stood on ground since it was last in either, or was in neither.
    #[default]
    Safe,
    /// It is in one of them, or has come off the top of one and not stood on ground since: a
    /// swimmer's feet leave the liquid for a moment each time it bobs up.
    Hurting,
}

impl Footing {
    /// The footing after `digest`, from the footing before it.
    fn after(self, digest: &Value) -> Self {
        let liquid = digest.get("liquid").and_then(Value::as_str);
        if liquid.is_some_and(|liquid| HURTING.contains(&liquid)) {
            Self::Hurting
        } else if digest.get("on_ground").and_then(Value::as_bool) == Some(true) {
            Self::Safe
        } else {
            self
        }
    }
}

/// How the player plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// With `god`, passing foes on every walk: proves the level can be finished in the engine.
    /// Never `notarget`, because a monster that never moves blocks a doorway for good.
    Gating,
    /// With no cheat, stopping at foes: how well the player does.
    Reported,
}

impl Mode {
    /// What a walk does about foes (`game.goto`'s `foes`).
    const fn foes(self) -> &'static str {
        match self {
            Self::Gating => "pass",
            Self::Reported => "stop",
        }
    }

    /// The deaths its run takes before it stops.
    const fn deaths(self) -> u32 {
        match self {
            Self::Gating => MAX_FALLS,
            Self::Reported => MAX_DEATHS,
        }
    }
}

/// How a level's play ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The level's end showed: the player reached the exit.
    LevelEnd,
    /// The player died more often than the run allows, or with no checkpoint to go back to.
    Died,
    /// Nothing seen was left to try.
    NothingLeft,
    /// The frame budget ran out.
    Budget,
}

impl Outcome {
    /// The outcome's name in the report.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::LevelEnd => "level_end",
            Self::Died => "died",
            Self::NothingLeft => "nothing_left",
            Self::Budget => "budget",
        }
    }
}

/// A point in map units, as the digest gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point([f64; 3]);

impl Point {
    /// The point `value` holds, `[x, y, z]`.
    fn of(value: Option<&Value>) -> Option<Self> {
        let axes = value?.as_array()?;
        let mut point = [0.0; 3];
        for (axis, slot) in axes.iter().zip(point.iter_mut()) {
            *slot = axis.as_f64()?;
        }
        (axes.len() == point.len()).then_some(Self(point))
    }

    fn distance(self, other: Self) -> f64 {
        self.0
            .iter()
            .zip(other.0)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// The point to the nearest unit, as a key that compares exactly.
    fn key(self) -> Key {
        Key(self.0.map(|axis| axis.round().to_bits()))
    }

    fn to_json(self) -> Value {
        json!(self.0)
    }
}

/// A point rounded to the unit, ordered so it can key a map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key([u64; 3]);

impl Key {
    fn point(self) -> Point {
        Point(self.0.map(f64::from_bits))
    }
}

/// What a step walks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    /// An edict the digest listed.
    Edict(u64),
    /// A slipgate's middle.
    Gate(Key),
    /// A place of the level's routes.
    Place(Key),
    /// A place the player had been to, to look closely from it. It is no `Place`: a search that
    /// fails says nothing of a walk there to go on through it.
    Search(Key),
}

/// One step's choice.
#[derive(Debug)]
enum Choice {
    /// Shoot the foe: its edict, the view angles that aim at it and its health.
    Shoot {
        edict: u64,
        aim: Value,
        health: Option<f64>,
    },
    /// Walk to the target.
    Walk(Target),
}

/// What looking again came to.
#[derive(Debug)]
enum Looked {
    Found(Choice),
    /// Nothing is left to choose.
    Nothing,
    /// The player walked out of the level as it looked.
    LevelEnd,
}

/// How closely the player looks at the places in sight (AGPLAY-5.9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Search {
    /// Widely, exploring.
    #[default]
    Wide,
    /// Closely as well, once a wide look left it nothing: for a way on beside where it walked, as
    /// the exit's doorway in the wall of a room it has crossed (Hexen II, seed 1797988966).
    Close,
}

/// Whether the player, with nothing else left, has tried the doors once more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DoorsAgain {
    #[default]
    NotYet,
    Tried,
}

/// Whether the player goes to the doors after each button it presses, or presses every button in a
/// row first. A door that a button opens may shut again in seconds. Machinery may want two buttons
/// pressed within seconds of each other, as e1m7's electrodes, which stay up for 20.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pressing {
    #[default]
    DoorsAfterEach,
    InARow,
}

/// How the player looks again with nothing left to choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Looking {
    Standing,
    Walking,
}

/// A walk to the nearest of `targets`, each with its distance.
fn nearest(targets: Vec<(f64, Target)>) -> Option<Choice> {
    targets
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, target)| Choice::Walk(target))
}

impl Choice {
    /// What it walks to, if it is a walk.
    const fn walk(&self) -> Option<Target> {
        match self {
            Self::Walk(target) => Some(*target),
            Self::Shoot { .. } => None,
        }
    }
}

/// What a play counted.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tally {
    /// Game frames run.
    pub(crate) frames: u64,
    /// Steps taken.
    pub(crate) steps: u32,
    /// Deaths.
    pub(crate) deaths: u32,
    /// How many walks ended each way (`game.goto`'s `end`).
    pub(crate) ends: BTreeMap<String, u32>,
    /// Places visited and places seen.
    pub(crate) places: (usize, usize),
    /// The doors reached, each counted once.
    pub(crate) doors: BTreeSet<u64>,
    /// Each walk, in order: where from, what to and how it ended. A failure keeps it, so the
    /// walk that broke can be found.
    pub(crate) walks: Vec<String>,
    /// The targets given up, as the play ended.
    pub(crate) given_up: Vec<String>,
}

impl Tally {
    /// The walks, then the targets given up, a line each.
    pub(crate) fn log(&self) -> String {
        let mut text = self.walks.join("\n");
        text.push_str("\n\ngiven up:\n");
        text.push_str(&self.given_up.join("\n"));
        text.push('\n');
        text
    }
}

/// What the player learned of the level. A checkpoint keeps a copy and a restore puts it back,
/// as the game forgets what it listed after the checkpoint (AGPLAY-4.13).
#[derive(Clone, Debug, Default)]
struct Memory {
    /// Every place seen, and whether it was visited.
    places: BTreeMap<Key, bool>,
    /// As `places`, of the close looks.
    close: BTreeMap<Key, bool>,
    /// The places of the wide looks that the player has looked closely from.
    searched: BTreeSet<Key>,
    /// Every edict seen that the player may walk to, as the digest last listed it.
    seen: BTreeMap<u64, Value>,
    /// The doors seen, each with its middle when first seen: where its doorway is, though the
    /// door moves away from it as it opens.
    doors: BTreeMap<u64, Point>,
    /// Edicts reached.
    reached: BTreeSet<u64>,
    /// Walks that ended short of each target.
    failed: BTreeMap<Target, u32>,
    /// Where the player stood as its last walk to each target found no route, or was stuck.
    short_from: BTreeMap<Target, Point>,
    /// How many times each target was tried again from elsewhere.
    tried_again: BTreeMap<Target, u32>,
    /// Every teleport surface point seen.
    gate_points: BTreeSet<Key>,
    /// Volleys at each foe that took no health, and its health after the last.
    volleys: BTreeMap<u64, (u32, Option<f64>)>,
    /// The items the bar showed last.
    items: Vec<String>,
    /// The classnames of the pickups taken: a Hexen II player's weapons are known by these, as its
    /// bar shows none.
    taken: BTreeSet<String>,
    /// The impulse last sent to change weapon.
    wielded: Option<u8>,
}

/// The player of one level.
pub(crate) struct Player<'s> {
    surface: &'s mut dyn Surface,
    mode: Mode,
    budget: u64,
    tally: Tally,
    memory: Memory,
    /// The memory kept with the game's checkpoint, when one is kept.
    saved: Option<Memory>,
    /// What the player has walked to since the checkpoint kept.
    walked_to: BTreeSet<Target>,
    /// What it walked to last, and the walks that ended in a death, which no checkpoint forgets.
    last_walk: Option<Target>,
    deadly: BTreeMap<Target, u32>,
    /// The walks in a row that found no route, and those that ran and did not move it.
    no_routes: u32,
    still: u32,
    /// How its last walk went.
    walked: Walked,
    pressing: Pressing,
    footing: Footing,
    /// The last digest.
    last: Value,
    /// How many times every button was made worth pressing again.
    pressed_again: u32,
    search: Search,
    doors_again: DoorsAgain,
}

impl<'s> Player<'s> {
    /// A player on the running game through `surface`, playing at most `budget` frames.
    pub(crate) fn new(surface: &'s mut dyn Surface, mode: Mode, budget: u64) -> Self {
        Self {
            surface,
            mode,
            budget,
            tally: Tally::default(),
            memory: Memory::default(),
            saved: None,
            walked_to: BTreeSet::new(),
            last_walk: None,
            deadly: BTreeMap::new(),
            no_routes: 0,
            still: 0,
            walked: Walked::On,
            pressing: Pressing::DoorsAfterEach,
            footing: Footing::default(),
            last: Value::Null,
            pressed_again: 0,
            search: Search::Wide,
            doors_again: DoorsAgain::NotYet,
        }
    }

    /// Plays the level until it ends, and says how, with what it counted.
    pub(crate) fn play(mut self) -> Result<(Outcome, Tally, Value), CallError> {
        let outcome = self.run()?;
        self.tally.places = (
            self.memory
                .places
                .values()
                .filter(|visited| **visited)
                .count(),
            self.memory.places.len(),
        );
        self.tally.given_up = self
            .memory
            .failed
            .iter()
            .filter(|(_, failed)| **failed >= TRIES)
            .map(|(target, _)| self.describe(*target))
            .collect();
        Ok((outcome, self.tally, self.last))
    }

    fn run(&mut self) -> Result<Outcome, CallError> {
        if self.mode == Mode::Gating {
            self.call("engine.console", json!({ "command": "god" }))?;
        }
        self.look()?;
        while self.tally.frames < self.budget {
            if self.finished() {
                return Ok(Outcome::LevelEnd);
            }
            if self.dead() {
                if !self.go_back()? {
                    return Ok(Outcome::Died);
                }
                continue;
            }
            if self.is_trapped() {
                if !self.go_back()? {
                    return Ok(Outcome::Died);
                }
                continue;
            }
            self.end_the_row();
            let choice = match self.choose_after_looking()? {
                Looked::Found(choice) => Some(choice),
                Looked::LevelEnd => return Ok(Outcome::LevelEnd),
                Looked::Nothing => None,
            };
            let Some(choice) = choice else {
                // `god` keeps alive a player that slime or lava would have killed, at the bottom
                // of what it cannot climb out of: a foe's shot still knocks it in, as id's
                // `T_Damage` adds to its velocity before it looks at FL_GODMODE. That counts as
                // the death it is without `god`. A player stuck anywhere else has nothing left.
                if self.footing == Footing::Hurting && self.saved.is_some() {
                    if !self.go_back()? {
                        return Ok(Outcome::Died);
                    }
                    continue;
                }
                if self.search == Search::Wide {
                    let presses = self.pressed_again < PRESS_BEFORE_SEARCH && self.press_again();
                    if !presses {
                        self.search = Search::Close;
                    }
                    continue;
                }
                if self.pressed_again < PRESS_AGAIN && self.press_again() {
                    continue;
                }
                // With no button to press, a door that something else opens is worth one more try. It
                // comes last: a door tried again leads the player out of the room it searches, which
                // is often the last it came to and so the one with the exit.
                if self.doors_again == DoorsAgain::Tried {
                    return Ok(Outcome::NothingLeft);
                }
                self.doors_again = DoorsAgain::Tried;
                self.retry_doors();
                continue;
            };
            self.tally.steps = self.tally.steps.saturating_add(1);
            let (walked_to, before) = (choice.walk(), self.tally.frames);
            let stood = Point::of(self.last.get("origin"));
            if self.step(choice)? || self.land()? {
                return Ok(Outcome::LevelEnd);
            }
            // A walk with no route ran no frame, so it led the player nowhere.
            if self.tally.frames > before {
                self.walked_to.extend(walked_to);
            }
            if let Some(target) = walked_to {
                self.note_walk(target, stood, before);
            }
            self.keep_checkpoint()?;
            self.look()?;
        }
        Ok(Outcome::Budget)
    }

    /// Whether the player is held where `god` alone keeps it alive, with a checkpoint to go back to:
    /// at the bottom of slime or lava it cannot climb out of, or in a crusher.
    const fn is_trapped(&self) -> bool {
        let drowned = matches!(self.footing, Footing::Hurting) && self.no_routes >= TRAPPED_AFTER;
        self.saved.is_some() && (drowned || self.still >= WEDGED_AFTER)
    }

    /// Counts a walk to `target` from `stood`, at frame `before`, among those that did not move the
    /// player, or notes it as the last that did.
    fn note_walk(&mut self, target: Target, stood: Option<Point>, before: u64) {
        let moved = Point::of(self.last.get("origin"))
            .zip(stood)
            .is_none_or(|(now, stood)| now.distance(stood) > STILL);
        if moved {
            self.last_walk = Some(target);
            self.no_routes = 0;
            self.still = 0;
        } else if self.tally.frames > before {
            self.still = match self.walked {
                Walked::Stuck => self.still.saturating_add(1),
                Walked::On => 0,
            };
        } else {
            self.no_routes = self.no_routes.saturating_add(1);
        }
    }

    /// Waits for a player in the air to land, or to come into a liquid; true when the level ended.
    /// A walk starts from where the player lands (AGPLAY-4.15), so one that a foe's shot has thrown
    /// off a ledge finds no route back to what it could walk to before, and would give it all up.
    fn land(&mut self) -> Result<bool, CallError> {
        for _ in 0..LANDING_WAITS {
            let on_ground = self.last.get("on_ground").and_then(Value::as_bool);
            let dry = self.last.get("liquid").is_none_or(Value::is_null);
            if on_ground != Some(false) || !dry || self.dead() {
                break;
            }
            let wait = json!({ "buttons": [], "frames": LANDING_FRAMES });
            let answer = self.call("game.act", wait)?;
            self.count_frames(&answer);
            if ended(&answer) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// After a death, goes back to the checkpoint kept, with what the player knew then; false when
    /// none is kept, or the run has had its deaths. Each walk made since then counts as one that
    /// failed, so the player does not do the same each time: the one that led to its death may be
    /// some before the last, as one down onto a shelf with lava all round. The last walk counts as
    /// deadly besides, which no button pressed since makes worth trying again.
    fn go_back(&mut self) -> Result<bool, CallError> {
        self.tally.deaths = self.tally.deaths.saturating_add(1);
        let Some(saved) = self.saved.clone() else {
            return Ok(false);
        };
        if self.tally.deaths >= self.mode.deaths() {
            return Ok(false);
        }
        if let Some(target) = self.last_walk.take() {
            let deaths = self.deadly.entry(target).or_insert(0);
            *deaths = deaths.saturating_add(1);
        }
        self.no_routes = 0;
        self.still = 0;
        self.call("game.restore", json!({ "name": CHECKPOINT }))?;
        self.memory = saved;
        self.footing = Footing::Safe;
        for target in std::mem::take(&mut self.walked_to) {
            self.fail(target);
        }
        self.saved = Some(self.memory.clone());
        self.look()?;
        Ok(true)
    }

    fn call(&mut self, command: &str, params: Value) -> Result<Value, CallError> {
        self.surface.call(command, params, CALL_WAIT)
    }

    /// Reads a digest and takes in what it shows.
    fn look(&mut self) -> Result<(), CallError> {
        let digest = self.call("game.state", json!({ "radius": RADIUS }))?;
        self.take_in(digest, Search::Wide);
        Ok(())
    }

    /// Looks closely at the places in sight, after a wide look. Only the place the player stands at
    /// counts as searched: one near by may be in the next room, seen through its doorway.
    fn look_closely(&mut self) -> Result<(), CallError> {
        let origin = Point::of(self.last.get("origin"));
        let view = self.last.get("view").and_then(|view| view.get("places"));
        let here = list(view)
            .iter()
            .filter_map(|place| Point::of(place.get("point")))
            .filter_map(|point| Some((point.distance(origin?), point.key())))
            .filter(|(distance, _)| *distance <= SEARCHED_WITHIN)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        self.memory.searched.extend(here.map(|(_, key)| key));
        let asked = json!({ "radius": RADIUS, "look": "close" });
        let digest = self.call("game.state", asked)?;
        self.take_in(digest, Search::Close);
        Ok(())
    }

    fn take_in(&mut self, digest: Value, search: Search) {
        let view = digest.get("view");
        let places = match search {
            Search::Wide => &mut self.memory.places,
            Search::Close => &mut self.memory.close,
        };
        for place in list(view.and_then(|view| view.get("places"))) {
            let Some(point) = Point::of(place.get("point")) else {
                continue;
            };
            if place.get("hurts").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let visited = place.get("visited").and_then(Value::as_bool) == Some(true);
            let entry = places.entry(point.key()).or_insert(false);
            *entry = *entry || visited;
        }
        for surface in list(view.and_then(|view| view.get("surfaces"))) {
            if surface.get("kind").and_then(Value::as_str) == Some("teleport")
                && let Some(point) = Point::of(surface.get("point"))
            {
                self.memory.gate_points.insert(point.key());
            }
        }
        let listed: BTreeSet<u64> = list(digest.get("entities"))
            .iter()
            .filter_map(edict_of)
            .collect();
        for entity in list(digest.get("entities")) {
            let Some(edict) = edict_of(entity) else {
                continue;
            };
            if classname(entity).is_some_and(|name| starts_any(name, &DOORS))
                && let Some(middle) = Point::of(entity.get("middle"))
            {
                self.memory.doors.entry(edict).or_insert(middle);
            }
            self.memory.seen.insert(edict, entity.clone());
        }
        // An item the digest listed near the player, and lists no more, was taken.
        if let Some(origin) = Point::of(digest.get("origin")) {
            let taken = &mut self.memory.taken;
            self.memory.seen.retain(|edict, entity| {
                let name = classname(entity);
                let kept = listed.contains(edict)
                    || !name.is_some_and(|name| starts_any(name, &TAKEN))
                    || Point::of(entity.get("middle"))
                        .is_none_or(|middle| middle.distance(origin) >= TAKEN_WITHIN);
                if !kept && let Some(name) = name {
                    taken.insert(name.to_owned());
                }
                kept
            });
        }
        let items: Vec<String> = list(digest.get("bar").and_then(|bar| bar.get("items")))
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if items != self.memory.items {
            // A key taken or used.
            self.retry_doors();
            self.memory.items = items;
        }
        self.fight_again(&digest, Walked::On);
        self.footing = self.footing.after(&digest);
        self.last = digest;
    }

    /// Lets the player fight again, with a fresh count of volleys, each foe in `digest` that
    /// shows the volleys were not for nothing, or that is in its way. Either of these is enough:
    /// - The game has put it down (AGPLAY-5.8), though its health came back, as id's zombie's
    ///   does ("`self.health = 60;`", `zombie_pain`).
    /// - The walk ended `stuck` and it blocks within [`FOE_IN_THE_WAY`] of the player.
    fn fight_again(&mut self, digest: &Value, walked: Walked) {
        for foe in list(digest.get("view").and_then(|view| view.get("foes"))) {
            let Some(edict) = edict_of(foe) else {
                continue;
            };
            let blocks = foe.get("blocks").and_then(Value::as_bool) != Some(false);
            let in_the_way =
                walked == Walked::Stuck && blocks && number(foe, "distance") <= FOE_IN_THE_WAY;
            if !blocks || in_the_way {
                self.memory.volleys.remove(&edict);
            }
        }
    }

    /// Makes the doors reached and the edicts given up worth trying again, once something may
    /// have opened them: a key taken or used, or a button pressed. The places by each doorway are
    /// worth visiting again too, so the player looks through a door that opened while it was
    /// away, as one that rises into the ceiling is no longer walked to.
    fn retry_doors(&mut self) {
        let memory = &mut self.memory;
        for (door, doorway) in &memory.doors {
            memory.reached.remove(door);
            for (place, visited) in memory.places.iter_mut().chain(&mut memory.close) {
                if place.point().distance(*doorway) <= DOORWAY_REACH {
                    *visited = false;
                    // What it shows closely may have changed too.
                    memory.searched.remove(place);
                    memory.failed.remove(&Target::Place(*place));
                    memory.failed.remove(&Target::Search(*place));
                }
            }
        }
        self.memory
            .failed
            .retain(|target, _| !matches!(target, Target::Edict(_)));
    }

    /// The buttons seen and not pressed that are still worth a try.
    fn unpressed(&self) -> bool {
        self.memory.seen.iter().any(|(edict, entity)| {
            classname(entity).is_some_and(|name| starts_any(name, &BUTTONS))
                && !self.memory.reached.contains(edict)
                && self.tries(Target::Edict(*edict))
        })
    }

    /// Makes the doors worth trying again after a button, or with every button pressed in a row, once
    /// none is left ([`Pressing`]).
    fn pressed(&mut self) {
        match self.pressing {
            Pressing::DoorsAfterEach => self.retry_doors(),
            Pressing::InARow => self.end_the_row(),
        }
    }

    /// Goes back to the doors once every button of a row was pressed or given up.
    fn end_the_row(&mut self) {
        if self.pressing == Pressing::InARow && !self.unpressed() {
            self.pressing = Pressing::DoorsAfterEach;
            self.retry_doors();
        }
    }

    /// Makes every button seen worth pressing again, though one led to a death, in a row the first
    /// time and every other time after, and otherwise the doors worth trying again too; false when no
    /// button was pressed, so pressing again changes nothing.
    fn press_again(&mut self) -> bool {
        self.pressed_again = self.pressed_again.saturating_add(1);
        let buttons: Vec<u64> = self
            .memory
            .seen
            .iter()
            .filter(|(edict, entity)| {
                self.memory.reached.contains(edict)
                    && classname(entity).is_some_and(|name| starts_any(name, &BUTTONS))
            })
            .map(|(edict, _)| *edict)
            .collect();
        if buttons.is_empty() {
            return false;
        }
        for button in &buttons {
            self.memory.reached.remove(button);
            self.memory.failed.remove(&Target::Edict(*button));
            self.deadly.remove(&Target::Edict(*button));
        }
        if self.pressed_again.checked_rem(2) == Some(1) {
            self.pressing = Pressing::InARow;
        } else {
            self.pressing = Pressing::DoorsAfterEach;
            self.retry_doors();
        }
        true
    }

    fn finished(&self) -> bool {
        matches!(
            self.last.get("player").and_then(Value::as_str),
            Some("intermission" | "finale")
        )
    }

    fn dead(&self) -> bool {
        self.last.get("player").and_then(Value::as_str) == Some("dead")
    }

    /// The next choice; when there is none, waits and looks again a few times, since a door
    /// may still be opening. Standing still first, and then walking about, when walks fell short
    /// of something that a walk from elsewhere may reach.
    fn choose_after_looking(&mut self) -> Result<Looked, CallError> {
        if self.search == Search::Close && self.choose_seen().is_none() {
            self.look_closely()?;
        }
        for looking in [Looking::Standing, Looking::Walking] {
            for _ in 0..LOOKS {
                if let Some(choice) = self.choose() {
                    return Ok(Looked::Found(choice));
                }
                if self.try_from_here()
                    && let Some(choice) = self.choose()
                {
                    return Ok(Looked::Found(choice));
                }
                if looking == Looking::Walking && !self.may_walk_about() {
                    return Ok(Looked::Nothing);
                }
                if self.look_round(looking)? {
                    return Ok(Looked::LevelEnd);
                }
                self.look()?;
            }
        }
        Ok(self.choose().map_or(Looked::Nothing, Looked::Found))
    }

    /// Whether walking about may help and does no harm: walks fell short of something, and no
    /// slime or lava is in sight near enough to walk into without looking.
    fn may_walk_about(&self) -> bool {
        let surfaces = self.last.get("view").and_then(|view| view.get("surfaces"));
        !self.memory.short_from.is_empty()
            && !list(surfaces).iter().any(|surface| {
                let kind = surface.get("kind").and_then(Value::as_str);
                kind.is_some_and(|kind| HURTING.contains(&kind))
                    && number(surface, "distance") <= WALK_ABOUT_CLEAR
            })
    }

    /// Makes each target that walks from elsewhere fell short of worth trying from where the
    /// player is now: whether there is any. A walk finds none while a lift holds the player up by
    /// a door that has shut, as e1m1's lift to its secret does, and may once the lift has gone
    /// down again.
    fn try_from_here(&mut self) -> bool {
        let Some(origin) = Point::of(self.last.get("origin")) else {
            return false;
        };
        let memory = &mut self.memory;
        let again: Vec<Target> = memory
            .short_from
            .iter()
            .filter(|(target, from)| {
                from.distance(origin) > ELSEWHERE
                    && memory
                        .tried_again
                        .get(target)
                        .is_none_or(|tries| *tries < TRIES_ELSEWHERE)
            })
            .map(|(target, _)| *target)
            .collect();
        for target in &again {
            memory.short_from.remove(target);
            memory.failed.remove(target);
            let tries = memory.tried_again.entry(*target).or_insert(0);
            *tries = tries.saturating_add(1);
        }
        !again.is_empty()
    }

    /// Turns round a quarter at a time, up to the whole way, until a foe can be shot; true when the
    /// level ended. A walk may be stuck on foes the player does not face, which are listed only
    /// within 90 degrees of where it looks (AGPLAY-5.5): a crowd that follows it into a lift's
    /// shaft keeps the lift from ever arriving (Hexen II, seed 1797875722).
    fn face_a_foe(&mut self) -> Result<bool, CallError> {
        for _ in 0..QUARTERS {
            if matches!(self.choose(), Some(Choice::Shoot { .. })) {
                break;
            }
            let answer = self.call(
                "game.act",
                json!({ "buttons": [], "turn": { "by": [0.0, LOOK_TURN] }, "frames": 1 }),
            )?;
            self.count_frames(&answer);
            if ended(&answer) {
                return Ok(true);
            }
            self.look()?;
            // One given up for its volleys, seen only now that the player faces it, is in the way
            // of the walk too.
            let digest = self.last.clone();
            self.fight_again(&digest, Walked::Stuck);
        }
        Ok(false)
    }

    /// Turns a quarter and stands, or walks that way, for the frames of a look again; true when
    /// the level ended. A person with nowhere to go moves about to look, and so comes off a sill
    /// beside a lift's shaft that no route starts from (e1m1), or out from under a lift.
    fn look_round(&mut self, looking: Looking) -> Result<bool, CallError> {
        let buttons: &[&str] = match looking {
            Looking::Standing => &[],
            Looking::Walking => &["forward"],
        };
        let answer = self.call(
            "game.act",
            json!({
                "buttons": buttons,
                "turn": { "by": [0.0, LOOK_TURN] },
                "frames": LOOK_AGAIN_FRAMES,
            }),
        )?;
        self.count_frames(&answer);
        Ok(ended(&answer))
    }

    /// Runs the frames of a look again with every button let go; true when the level ended.
    fn wait(&mut self) -> Result<bool, CallError> {
        let answer = self.call(
            "game.act",
            json!({ "buttons": [], "frames": LOOK_AGAIN_FRAMES }),
        )?;
        self.count_frames(&answer);
        Ok(ended(&answer))
    }

    /// The next choice, among them a place to look closely from.
    fn choose(&self) -> Option<Choice> {
        self.choose_seen().or_else(|| self.nearest_unsearched())
    }

    fn choose_seen(&self) -> Option<Choice> {
        let origin = Point::of(self.last.get("origin"))?;
        // A foe the game has put down for a while does not block (AGPLAY-5.8): it is walked past.
        let in_shot = |entity: &&Value| {
            entity.get("shot").and_then(Value::as_str) == Some("clear")
                && entity.get("blocks").and_then(Value::as_bool) != Some(false)
                && edict_of(entity).is_none_or(|edict| {
                    self.memory
                        .volleys
                        .get(&edict)
                        .is_none_or(|(volleys, _)| *volleys < MAX_VOLLEYS)
                })
        };
        let nearest_shot = |listed: &[Value]| {
            listed
                .iter()
                .filter(in_shot)
                .min_by(|a, b| number(a, "distance").total_cmp(&number(b, "distance")))
                .and_then(|entity| {
                    Some(Choice::Shoot {
                        edict: edict_of(entity)?,
                        aim: entity.get("aim").cloned().unwrap_or(Value::Null),
                        health: entity.get("health").and_then(Value::as_f64),
                    })
                })
        };
        let foes = list(self.last.get("view").and_then(|view| view.get("foes")));
        if let Some(shoot) = nearest_shot(foes) {
            return Some(shoot);
        }
        // A button that takes damage is listed with `shot` and `aim` (AGPLAY-2.15): id's opens
        // when shot and has no touch ("`self.th_die = button_killed;`", `buttons.qc`).
        let buttons: Vec<Value> = list(self.last.get("entities"))
            .iter()
            .filter(|entity| {
                classname(entity).is_some_and(|name| starts_any(name, &BUTTONS))
                    && entity.get("aim").is_some_and(|aim| !aim.is_null())
            })
            .cloned()
            .collect();
        if let Some(shoot) = nearest_shot(&buttons) {
            return Some(shoot);
        }
        let things = self
            .memory
            .seen
            .iter()
            .filter(|(edict, entity)| {
                classname(entity).is_some_and(|name| starts_any(name, &TARGETS))
                    && !self.memory.reached.contains(edict)
                    && self.tries(Target::Edict(**edict))
            })
            .filter_map(|(edict, entity)| {
                let middle = Point::of(entity.get("middle"))?;
                Some((middle.distance(origin), Target::Edict(*edict)))
            })
            .collect();
        if let Some(choice) = nearest(things) {
            return Some(choice);
        }
        let gates = self
            .gate_middles()
            .into_iter()
            .map(|middle| Target::Gate(middle.key()))
            .filter(|target| self.tries(*target))
            .map(|target| match target {
                Target::Gate(key) => (key.point().distance(origin), target),
                Target::Edict(_) | Target::Place(_) | Target::Search(_) => (f64::INFINITY, target),
            })
            .collect();
        if let Some(choice) = nearest(gates) {
            return Some(choice);
        }
        // Those of the wide looks first: new ones are a part of the level just opened, and the close
        // looks find a place every few steps of a room the player has crossed.
        [&self.memory.places, &self.memory.close]
            .into_iter()
            .find_map(|places| {
                let left = places
                    .iter()
                    .filter(|(key, visited)| !**visited && self.tries(Target::Place(**key)))
                    .map(|(key, _)| (key.point().distance(origin), Target::Place(*key)))
                    .collect();
                nearest(left)
            })
    }

    /// The nearest of the places the player has been to and not looked closely from, once it
    /// searches: a room it searched none of may hold the way on.
    fn nearest_unsearched(&self) -> Option<Choice> {
        // One in slime or lava goes back to its checkpoint first.
        if self.search == Search::Wide || self.footing == Footing::Hurting {
            return None;
        }
        let origin = Point::of(self.last.get("origin"))?;
        let left = self
            .memory
            .places
            .iter()
            .filter(|(key, visited)| {
                **visited
                    && !self.memory.searched.contains(key)
                    && self.tries(Target::Search(**key))
            })
            .map(|(key, _)| (key.point().distance(origin), Target::Search(*key)))
            .collect();
        nearest(left)
    }

    /// A target in words: an edict's number, classname and middle, or a point.
    fn describe(&self, target: Target) -> String {
        match target {
            Target::Edict(edict) => {
                let entity = self.memory.seen.get(&edict);
                format!(
                    "edict {edict} {} at {}",
                    entity.and_then(classname).unwrap_or("?"),
                    entity
                        .and_then(|entity| entity.get("middle"))
                        .unwrap_or(&Value::Null)
                )
            }
            Target::Gate(key) => format!("slipgate at {}", key.point().to_json()),
            Target::Place(key) => format!("place at {}", key.point().to_json()),
            Target::Search(key) => format!("search from {}", key.point().to_json()),
        }
    }

    fn tries(&self, target: Target) -> bool {
        [&self.memory.failed, &self.deadly]
            .iter()
            .all(|ends| ends.get(&target).is_none_or(|ended| *ended < TRIES))
    }

    /// Each slipgate's middle: the teleport points within `GATE_SPAN` of one another,
    /// centred, at a standing player's height over the highest. A walk to a surface's own
    /// point finds no route, since no place stands on a face.
    fn gate_middles(&self) -> Vec<Point> {
        let mut groups: Vec<Vec<Point>> = Vec::new();
        for point in self.memory.gate_points.iter().map(|key| key.point()) {
            match groups
                .iter_mut()
                .find(|group| group.iter().any(|other| other.distance(point) <= GATE_SPAN))
            {
                Some(group) => group.push(point),
                None => groups.push(vec![point]),
            }
        }
        groups
            .iter()
            .filter_map(|group| {
                let count = f64::from(u32::try_from(group.len()).ok()?);
                let [x, y] = [0, 1].map(|axis| {
                    group
                        .iter()
                        .filter_map(|point| point.0.get(axis))
                        .sum::<f64>()
                        / count
                });
                let top = group
                    .iter()
                    .filter_map(|point| point.0.get(2).copied())
                    .fold(f64::NEG_INFINITY, f64::max);
                Some(Point([x.round(), y.round(), (top + STAND).round()]))
            })
            .collect()
    }

    /// Takes one step; true when the level ended.
    fn step(&mut self, choice: Choice) -> Result<bool, CallError> {
        match choice {
            Choice::Shoot { edict, aim, health } => self.shoot(edict, &aim, health),
            Choice::Walk(target) => self.walk(target),
        }
    }

    fn shoot(&mut self, edict: u64, aim: &Value, health: Option<f64>) -> Result<bool, CallError> {
        let (volleys, before) = self
            .memory
            .volleys
            .get(&edict)
            .copied()
            .unwrap_or((0, None));
        // A volley that took health starts the count again; one that took none adds to it.
        let hurt = matches!((before, health), (Some(before), Some(now)) if now < before);
        let volleys = if hurt { 0 } else { volleys.saturating_add(1) };
        self.memory.volleys.insert(edict, (volleys, health));
        let mut params = json!({
            "turn": { "to": aim },
            "buttons": ["attack"],
            "frames": VOLLEY_FRAMES,
        });
        let bar = self.last.get("bar").cloned().unwrap_or(Value::Null);
        if fights_close(&bar, &self.memory.taken) {
            let params = json!({ "edict": edict, "frames": CLOSE_IN_FRAMES, "foes": "pass" });
            let answer = self.call("game.goto", params)?;
            self.count_frames(&answer);
            if ended(&answer) {
                return Ok(true);
            }
        }
        let best = best_weapon(&bar, &self.memory.taken, self.memory.wielded);
        if let Some(impulse) = best
            && let Some(object) = params.as_object_mut()
        {
            object.insert("impulse".to_owned(), json!(impulse));
            self.memory.wielded = Some(impulse);
        }
        let answer = self.call("game.act", params)?;
        self.count_frames(&answer);
        let released = self.call("game.act", json!({ "buttons": [], "frames": 1 }))?;
        self.count_frames(&released);
        let button = self
            .memory
            .seen
            .get(&edict)
            .and_then(classname)
            .is_some_and(|name| starts_any(name, &BUTTONS));
        if button {
            self.pressed();
        }
        Ok(ended(&answer) || ended(&released))
    }

    fn walk(&mut self, target: Target) -> Result<bool, CallError> {
        let from = self.last.get("origin").cloned().unwrap_or(Value::Null);
        self.walked = Walked::On;
        let mut params = json!({
            "frames": WALK_FRAMES,
            "foes": self.mode.foes(),
        });
        let goals: Vec<(&str, Value)> = match target {
            Target::Edict(edict) => vec![("edict", json!(edict))],
            Target::Place(key) | Target::Search(key) => vec![("point", key.point().to_json())],
            Target::Gate(key) => GATE_DROPS
                .iter()
                .map(|drop| {
                    let mut point = key.point();
                    if let Some(z) = point.0.get_mut(2) {
                        *z -= drop;
                    }
                    ("point", point.to_json())
                })
                .collect(),
        };
        let mut answered = Ok(Value::Null);
        'wadings: for wading in WADINGS {
            for (name, goal) in &goals {
                if let Some(object) = params.as_object_mut() {
                    object.insert((*name).to_owned(), goal.clone());
                    object.insert("wading".to_owned(), json!(wading));
                }
                answered = self.call("game.goto", params.clone());
                let no_route = answered.as_ref().is_ok_and(|answer| {
                    answer.get("end").and_then(Value::as_str) == Some("no_route")
                });
                if !no_route {
                    break 'wadings;
                }
            }
        }
        let answer = match answered {
            Ok(answer) => answer,
            Err(CallError::Refused(why)) => {
                self.tally.walks.push(format!(
                    "from {from} to {}: refused: {why}",
                    self.describe(target)
                ));
                self.fail(target);
                return Ok(false);
            }
            Err(error) => return Err(error),
        };
        self.count_frames(&answer);
        let end = answer
            .get("end")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        self.tally.walks.push(format!(
            "from {from} to {}: {end} after {} frames, at {}",
            self.describe(target),
            answer.get("frames").unwrap_or(&Value::Null),
            self.last.get("origin").unwrap_or(&Value::Null)
        ));
        let count = self.tally.ends.entry(end.clone()).or_insert(0);
        *count = count.saturating_add(1);
        if ended(&answer) {
            return Ok(true);
        }
        if ["no_route", "stuck"].contains(&end.as_str())
            && let Some(short) = Point::of(self.last.get("origin"))
        {
            self.memory.short_from.insert(target, short);
        }
        if end == "arrived" {
            match target {
                Target::Edict(edict) => {
                    self.memory.reached.insert(edict);
                    let button = self
                        .memory
                        .seen
                        .get(&edict)
                        .and_then(classname)
                        .is_some_and(|name| starts_any(name, &BUTTONS));
                    if button {
                        self.pressed();
                    }
                    let plat = self.memory.seen.get(&edict).and_then(|entity| {
                        classname(entity)
                            .is_some_and(|name| starts_any(name, &PLATS))
                            .then(|| Point::of(entity.get("middle")))
                            .flatten()
                    });
                    if let Some(middle) = plat {
                        return self.step_into(middle, Some(PLAT_MIDDLE));
                    }
                    if self.memory.doors.contains_key(&edict) {
                        self.tally.doors.insert(edict);
                        // Stand at the door while it opens, then look through it.
                        return self.wait();
                    }
                }
                Target::Place(key) => {
                    // In each look that has it: a place may stand for a cube of both.
                    let memory = &mut self.memory;
                    for places in [&mut memory.places, &mut memory.close] {
                        places.entry(key).and_modify(|visited| *visited = true);
                    }
                }
                Target::Search(key) => {
                    self.memory.searched.insert(key);
                    self.look()?;
                    self.look_closely()?;
                }
                Target::Gate(key) => {
                    self.fail(target);
                    // The graph has no place inside a teleporter, as it sends the player on: the
                    // route ends before it, and the player walks on in.
                    return self.step_into(key.point(), None);
                }
            }
        } else {
            self.fail(target);
            if end == "stuck" {
                self.walked = Walked::Stuck;
                return self.face_a_foe();
            }
        }
        Ok(false)
    }

    /// Turns to `point` from where the player stands and walks toward it for
    /// [`STEP_INTO_FRAMES`]: into a slipgate there, or with `near`, until it is that near to
    /// `point` across, at its own height, as in a plat's middle; true when the level ended.
    fn step_into(&mut self, point: Point, near: Option<f64>) -> Result<bool, CallError> {
        let Some(origin) = Point::of(self.last.get("origin")) else {
            return Ok(false);
        };
        let [x, y, _] = point.0;
        let [from_x, from_y, from_z] = origin.0;
        let yaw = (y - from_y).atan2(x - from_x).to_degrees();
        let mut params = json!({
            "buttons": ["forward"],
            "turn": { "to": [0.0, yaw] },
            "frames": STEP_INTO_FRAMES,
        });
        if let Some(distance) = near
            && let Some(object) = params.as_object_mut()
        {
            object.insert(
                "until".to_owned(),
                json!([{ "on": "near", "point": [x, y, from_z], "distance": distance }]),
            );
        }
        let answer = self.call("game.act", params)?;
        self.count_frames(&answer);
        let released = self.call("game.act", json!({ "buttons": [], "frames": 1 }))?;
        self.count_frames(&released);
        Ok(ended(&answer) || ended(&released))
    }

    fn fail(&mut self, target: Target) {
        let failed = self.memory.failed.entry(target).or_insert(0);
        *failed = failed.saturating_add(1);
    }

    /// Keeps a checkpoint every few steps, while the player is healthy and stands on ground out of
    /// what hurts: one kept as it falls would only fall again.
    fn keep_checkpoint(&mut self) -> Result<(), CallError> {
        let healthy = self
            .last
            .get("bar")
            .and_then(|bar| bar.get("health"))
            .and_then(Value::as_f64)
            .is_some_and(|health| health >= CHECKPOINT_HEALTH);
        let stands = self.last.get("on_ground").and_then(Value::as_bool) == Some(true);
        if healthy
            && stands
            && self.walked == Walked::On
            && (self.still, self.no_routes) == (0, 0)
            && self.footing == Footing::Safe
            && self.tally.steps.checked_rem(CHECKPOINT_EVERY) == Some(0)
        {
            self.call("game.checkpoint", json!({ "name": CHECKPOINT }))?;
            self.saved = Some(self.memory.clone());
            self.walked_to.clear();
        }
        Ok(())
    }

    fn count_frames(&mut self, answer: &Value) {
        let frames = answer.get("frames").and_then(Value::as_u64).unwrap_or(0);
        self.tally.frames = self.tally.frames.saturating_add(frames);
        if let Some(state) = answer.get("state") {
            let walked = if answer.get("end").and_then(Value::as_str) == Some("stuck") {
                Walked::Stuck
            } else {
                Walked::On
            };
            self.fight_again(state, walked);
            self.footing = self.footing.after(state);
            self.last = state.clone();
        }
    }
}

/// Whether an answer of `game.act` or `game.goto` says the level's end showed.
/// Whether a game command's answer ended the level: at its intermission (`level_end`), or by
/// loading another level with none, as Hexen II's `trigger_changelevel` does in single player
/// (`level_change`, AGPLAY-4.10).
fn ended(answer: &Value) -> bool {
    matches!(
        answer.get("end").and_then(Value::as_str),
        Some("level_end" | "level_change")
    )
}

fn list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn edict_of(entity: &Value) -> Option<u64> {
    entity.get("edict").and_then(Value::as_u64)
}

fn classname(entity: &Value) -> Option<&str> {
    entity.get("classname").and_then(Value::as_str)
}

fn number(value: &Value, field: &str) -> f64 {
    value
        .get(field)
        .and_then(Value::as_f64)
        .unwrap_or(f64::INFINITY)
}

fn starts_any(name: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| name.starts_with(prefix))
}

/// The impulse of the best weapon held that has the ammunition or mana to fire, when it is not
/// the one in hand: under Quake by the bar's weapons and ammunition; under Hexen II, whose bar
/// names the class, by the class's mana and the weapon pickups `taken`, the weapon in hand being
/// the one last `wielded`. `None` when the best is in hand, or none is held.
fn best_weapon(bar: &Value, taken: &BTreeSet<String>, wielded: Option<u8>) -> Option<u8> {
    let count = |field: &str| bar.get(field).and_then(Value::as_f64).unwrap_or(0.0);
    if let Some(class) = bar.get("class_name").and_then(Value::as_str) {
        let (_, mana) = CLASS_MANA.iter().find(|(name, _)| *name == class)?;
        let mana_left = [count("blue_mana"), count("green_mana")];
        let holds = |weapon: u8| {
            WEAPON_PICKUPS
                .iter()
                .find(|(number, _)| *number == weapon)
                .is_some_and(|(_, pickups)| pickups.iter().all(|pickup| taken.contains(*pickup)))
        };
        let best = CLASS_IMPULSES
            .iter()
            .zip(mana)
            .find(|&(&impulse, need)| {
                holds(impulse) && mana_left.iter().zip(need).all(|(left, need)| left >= need)
            })
            .map_or(1, |(&impulse, _)| impulse);
        return (wielded.unwrap_or(1) != best).then_some(best);
    }
    let held = list(bar.get("weapons"));
    let in_hand = bar.get("weapon").and_then(Value::as_str);
    WEAPONS
        .iter()
        .find(|(name, _, ammo)| {
            held.iter().any(|weapon| weapon.as_str() == Some(name)) && count(ammo) > 0.0
        })
        .filter(|(name, _, _)| in_hand != Some(name))
        .map(|(_, impulse, _)| *impulse)
}

/// Whether the player fights with its first weapon, which reaches only a foe beside it: under
/// Quake when it holds no weapon with ammunition, the axe; under Hexen II when its class's other
/// weapons are not held or lack the mana.
fn fights_close(bar: &Value, taken: &BTreeSet<String>) -> bool {
    if bar.get("class_name").is_some() {
        return best_weapon(bar, taken, Some(0)) == Some(1);
    }
    let count = |field: &str| bar.get(field).and_then(Value::as_f64).unwrap_or(0.0);
    let held = list(bar.get("weapons"));
    !WEAPONS.iter().any(|(name, _, ammo)| {
        held.iter().any(|weapon| weapon.as_str() == Some(name)) && count(ammo) > 0.0
    })
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::panic_in_result_fn,
        reason = "test code: a failed unwrap, index or assertion is a failed test"
    )]

    use super::*;

    /// A surface whose walks find a route only to a point at or below `floor`, and which keeps
    /// the points walked to.
    struct Gate {
        floor: f64,
        tried: Vec<Value>,
        acted: Vec<Value>,
    }

    impl Surface for Gate {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            if command == "game.act" {
                self.acted.push(params);
                return Ok(json!({ "end": "done", "frames": 1, "state": {} }));
            }
            assert_eq!(command, "game.goto");
            let point = params["point"].clone();
            let end = match point[2].as_f64() {
                Some(z) if z > self.floor => "no_route",
                _ => "arrived",
            };
            self.tried.push(point);
            Ok(json!({ "end": end, "frames": 0, "state": { "origin": [544.0, 1333.0, -7.0] } }))
        }
    }

    /// A surface on which every walk arrives.
    struct Arrives;

    impl Surface for Arrives {
        fn call(&mut self, command: &str, _: Value, _: Duration) -> Result<Value, CallError> {
            assert_eq!(command, "game.goto");
            Ok(json!({ "end": "arrived", "frames": 1, "state": {} }))
        }
    }

    /// Ends a walk with no route unless it may wade through what hurts.
    struct DryWay;

    impl Surface for DryWay {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            assert_eq!(command, "game.goto");
            let end = if params["wading"] == "through" {
                "arrived"
            } else {
                "no_route"
            };
            Ok(json!({ "end": end, "frames": 1, "state": {} }))
        }
    }

    // No spec statement: L-254, a swimmer that bobs up out of lava is not out of it until it stands
    // on ground, so no checkpoint is kept over the lava (e1m7)
    #[test]
    fn a_player_is_out_of_lava_once_it_stands_on_ground() {
        let digest = |liquid: Option<&str>, on_ground: bool| json!({ "liquid": liquid, "on_ground": on_ground });
        let bobbing = Footing::Safe
            .after(&digest(Some("lava"), false))
            .after(&digest(None, false));
        assert_eq!(bobbing, Footing::Hurting);
        assert_eq!(bobbing.after(&digest(None, true)), Footing::Safe);
        assert_eq!(
            Footing::Safe.after(&digest(None, false)),
            Footing::Safe,
            "a jump"
        );
    }

    /// A ledge with one place in sight, a walk to which ends in lava with nothing left to do.
    struct LavaLedge {
        liquid: Option<&'static str>,
        /// What the walk ends in.
        below: &'static str,
    }

    impl Surface for LavaLedge {
        fn call(&mut self, command: &str, _: Value, _: Duration) -> Result<Value, CallError> {
            match command {
                "game.goto" => self.liquid = Some(self.below),
                "game.restore" => self.liquid = None,
                _ => {}
            }
            let places = if self.liquid.is_none() {
                json!([{ "point": [64.0, 0.0, 24.0], "visited": false }])
            } else {
                json!([])
            };
            let state = json!({
                "player": "alive", "origin": [0.0, 0.0, 24.0], "liquid": self.liquid,
                "on_ground": self.liquid.is_none(),
                "bar": { "health": 100.0 }, "view": { "places": places },
            });
            if command == "game.state" {
                return Ok(state);
            }
            Ok(json!({ "end": "arrived", "frames": 1, "state": state }))
        }
    }

    /// A player in the air until it has waited `left` more times.
    struct Falling {
        left: u32,
        waits: u32,
    }

    impl Surface for Falling {
        fn call(&mut self, command: &str, _: Value, _: Duration) -> Result<Value, CallError> {
            assert_eq!(command, "game.act");
            self.waits = self.waits.saturating_add(1);
            self.left = self.left.saturating_sub(1);
            let state = json!({ "liquid": null, "on_ground": self.left == 0 });
            Ok(json!({ "end": "done", "frames": LANDING_FRAMES, "state": state }))
        }
    }

    // No spec statement: L-254, a player thrown into the air plays on once it has landed, or is in
    // a liquid, and waits no longer than LANDING_WAITS (e1m7)
    #[test]
    fn a_player_in_the_air_waits_to_land() {
        for (liquid, on_ground, left, waits) in [
            (None, false, 3, 3),
            (None, true, 3, 0),
            (Some("water"), false, 3, 0),
            (None, false, u32::MAX, LANDING_WAITS),
        ] {
            let mut surface = Falling { left, waits: 0 };
            let mut player = Player::new(&mut surface, Mode::Gating, 1);
            player.last = json!({ "liquid": liquid, "on_ground": on_ground });
            assert!(!player.land().unwrap());
            assert_eq!(surface.waits, waits, "{liquid:?} {on_ground} {left}");
        }
    }

    // No spec statement: L-254, a checkpoint is kept only of a player standing on ground, out of
    // slime and lava: one kept in a fall into lava goes back into the fall (e1m7)
    #[test]
    fn a_checkpoint_is_kept_only_on_ground_out_of_lava() {
        for (liquid, on_ground, kept) in [
            (None, true, true),
            (None, false, false),
            (Some("lava"), true, false),
            (Some("water"), true, true),
        ] {
            let mut surface = LavaLedge {
                liquid: None,
                below: "lava",
            };
            let mut player = Player::new(&mut surface, Mode::Gating, 1);
            player.last = json!({
                "liquid": liquid, "on_ground": on_ground, "bar": { "health": 100.0 },
            });
            player.footing = Footing::Safe.after(&player.last);
            player.keep_checkpoint().unwrap();
            assert_eq!(player.saved.is_some(), kept, "{liquid:?} {on_ground}");
        }
    }

    // No spec statement: L-254, a player that `god` keeps alive in slime or lava goes back to its
    // checkpoint, as a death there does, and gives up the place it fell in for after TRIES falls;
    // one stuck in water has nothing left, with no death
    #[test]
    fn a_player_stuck_in_lava_goes_back_as_after_a_death() {
        for (below, deaths) in [("lava", TRIES), ("slime", TRIES), ("water", 0)] {
            let mut surface = LavaLedge {
                liquid: None,
                below,
            };
            let mut player = Player::new(&mut surface, Mode::Gating, 1_000_000);
            player.saved = Some(Memory::default());
            let (outcome, tally, _) = player.play().unwrap();
            assert_eq!(outcome, Outcome::NothingLeft, "{below}");
            assert_eq!(tally.deaths, deaths, "{below}");
        }
    }

    /// A place no walk gets to for a foe that stands behind the player, seen once it has turned
    /// half round, until it is shot.
    struct Behind {
        turned: u32,
        foe: Option<&'static str>,
        shots: u32,
    }

    impl Surface for Behind {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            if params["turn"]["by"].is_array() {
                self.turned = self.turned.saturating_add(1);
            }
            if command == "game.act" && params["buttons"] == json!(["attack"]) {
                self.shots = self.shots.saturating_add(1);
                self.foe = None;
            }
            let foes = match self.foe {
                Some(classname) if self.turned >= 2 => json!([{
                    "edict": 9, "classname": classname, "distance": 40.0, "health": 100.0,
                    "aim": [0.0, 180.0], "shot": "clear", "blocks": true,
                }]),
                _ => json!([]),
            };
            let state = json!({
                "player": "alive", "origin": [0.0, 0.0, 24.0], "liquid": null,
                "on_ground": true, "bar": { "health": 100.0, "weapon": "shotgun" },
                "view": {
                    "places": [{ "point": [300.0, 0.0, 24.0], "visited": false }], "foes": foes,
                },
            });
            if command == "game.state" {
                return Ok(state);
            }
            let end = match (command, self.foe) {
                ("game.goto", Some(_)) => "stuck",
                ("game.goto", None) => "level_end",
                _ => "done",
            };
            Ok(json!({ "end": end, "frames": 1, "state": state }))
        }
    }

    // No spec statement: L-260, a player stuck on a foe behind it turns round and shoots it
    #[test]
    fn a_player_stuck_on_a_foe_behind_it_turns_and_shoots() {
        let mut surface = Behind {
            turned: 0,
            foe: Some("monster_imp_ice"),
            shots: 0,
        };
        // One walk stuck, and no more before the foe is shot.
        let (outcome, tally, _) = Player::new(&mut surface, Mode::Gating, 1_000_000)
            .play()
            .unwrap();
        assert_eq!(outcome, Outcome::LevelEnd);
        assert_eq!(tally.ends.get("stuck"), Some(&1));
        assert_eq!(surface.shots, 1);
    }

    /// A room with nothing left to choose but one place that no walk gets to, a way out that the
    /// player comes to when it walks about, and `surface` in sight.
    struct Hall {
        surface: Option<&'static str>,
        walked: u32,
    }

    impl Surface for Hall {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            let walks = command == "game.act" && params["buttons"] == json!(["forward"]);
            self.walked = self.walked.saturating_add(u32::from(walks));
            let surfaces: Vec<Value> = self
                .surface
                .iter()
                .map(|kind| json!({ "kind": kind, "point": [0.0, 200.0, 0.0], "distance": 200.0 }))
                .collect();
            let state = json!({
                "player": "alive", "origin": [0.0, 0.0, 24.0], "liquid": null,
                "on_ground": true, "bar": { "health": 100.0 },
                "view": {
                    "places": [{ "point": [300.0, 0.0, 24.0], "visited": false }],
                    "surfaces": surfaces,
                },
            });
            if command == "game.state" {
                return Ok(state);
            }
            let end = match command {
                "game.goto" => "no_route",
                _ if walks => "level_change",
                _ => "done",
            };
            Ok(json!({ "end": end, "frames": 1, "state": state }))
        }
    }

    // No spec statement: L-254, a player with nothing left to choose walks about, and a level it
    // walks out of so has ended; beside slime or lava it does not walk without looking
    #[test]
    fn a_level_walked_out_of_while_looking_has_ended() {
        for (surface, outcome, walked) in [
            (None, Outcome::LevelEnd, 1),
            (Some("water"), Outcome::LevelEnd, 1),
            (Some("lava"), Outcome::NothingLeft, 0),
            (Some("slime"), Outcome::NothingLeft, 0),
        ] {
            let mut hall = Hall { surface, walked: 0 };
            let player = Player::new(&mut hall, Mode::Gating, 1_000_000);
            let (found, _, _) = player.play().unwrap();
            assert_eq!(found, outcome, "{surface:?}");
            assert_eq!(hall.walked, walked, "{surface:?}");
        }
    }

    // No spec statement: L-260, a foe given up on, that then blocks a walk from behind, is fought
    // again once the player has turned to it
    #[test]
    fn a_foe_given_up_on_is_fought_when_it_blocks_from_behind() {
        let mut surface = Behind {
            turned: 0,
            foe: Some("monster_imp_ice"),
            shots: 0,
        };
        let mut player = Player::new(&mut surface, Mode::Gating, 1_000_000);
        player.memory.volleys.insert(9, (MAX_VOLLEYS, Some(100.0)));
        let (outcome, tally, _) = player.play().unwrap();
        assert_eq!(outcome, Outcome::LevelEnd);
        assert_eq!(tally.ends.get("stuck"), Some(&1));
        assert_eq!(surface.shots, 1);
    }

    /// A lift that holds the player at its top for `waits` waits, from which no route leads to the
    /// one place in sight, and from whose foot one does.
    struct Lifted {
        waits: u32,
    }

    impl Surface for Lifted {
        fn call(&mut self, command: &str, _: Value, _: Duration) -> Result<Value, CallError> {
            if command == "game.act" {
                self.waits = self.waits.saturating_sub(1);
            }
            let up = self.waits > 0;
            let state = json!({
                "player": "alive", "origin": [0.0, 0.0, if up { 400.0 } else { 0.0 }],
                "liquid": null, "on_ground": true, "bar": { "health": 100.0 },
                "view": { "places": [{ "point": [300.0, 0.0, 0.0], "visited": false }] },
            });
            if command == "game.state" {
                return Ok(state);
            }
            let end = if up { "no_route" } else { "level_end" };
            Ok(json!({
                "end": if command == "game.goto" { end } else { "done" },
                "frames": 1, "state": state,
            }))
        }
    }

    // No spec statement: L-254, a place no route led to from a lift's top is tried again once the
    // lift has gone down, and not for ever from a lift that never does (e1m1)
    #[test]
    fn a_place_with_no_route_is_tried_again_from_elsewhere() {
        for (waits, outcome) in [(3, Outcome::LevelEnd), (u32::MAX, Outcome::NothingLeft)] {
            let mut surface = Lifted { waits };
            let player = Player::new(&mut surface, Mode::Gating, 1_000_000);
            let (found, _, _) = player.play().unwrap();
            assert_eq!(found, outcome, "{waits}");
        }
    }

    /// A room whose one place in a wide look was visited. The first close look lists a corner and
    /// the doorway out behind it; the later ones list the corner no more, as when a thing has
    /// come to stand there.
    struct Alcove {
        close: u32,
    }

    impl Surface for Alcove {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            let close = params["look"] == json!("close");
            self.close = self.close.saturating_add(u32::from(close));
            let mut places = vec![json!({ "point": [64.0, 64.0, 24.0], "visited": true })];
            if close && self.close == 1 {
                places.push(json!({ "point": [100.0, 0.0, 24.0], "visited": false }));
            }
            if close {
                places.push(json!({ "point": [176.0, 48.0, 24.0], "visited": false }));
            }
            let state = json!({
                "player": "alive", "origin": [0.0, 0.0, 24.0], "liquid": null,
                "on_ground": true, "bar": { "health": 100.0 }, "view": { "places": places },
            });
            if command == "game.state" {
                return Ok(state);
            }
            let out = command == "game.goto" && params["point"][0] == json!(176.0);
            let end = match command {
                _ if out => "level_change",
                "game.goto" => "arrived",
                _ => "done",
            };
            Ok(json!({ "end": end, "frames": 1, "state": state }))
        }
    }

    // No spec statement: L-254, with nothing left to go to by a wide look, the player looks
    // closely, goes to each place once, and so finds the doorway out of a room it has crossed
    // (Hexen II, seed 1797988966)
    #[test]
    fn a_doorway_a_wide_look_passes_over_is_found_by_a_close_one() {
        let mut surface = Alcove { close: 0 };
        let player = Player::new(&mut surface, Mode::Gating, 10_000);
        let (outcome, tally, _) = player.play().unwrap();
        assert_eq!(outcome, Outcome::LevelEnd);
        assert_eq!(
            tally.ends.get("arrived"),
            Some(&1),
            "the corner is gone to once"
        );
    }

    /// Two rooms, each one place of a wide look that was visited. A close look lists the doorway out of
    /// the second from there alone.
    struct TwoRooms {
        x: f64,
    }

    impl Surface for TwoRooms {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            if command == "game.goto" {
                self.x = params["point"][0].as_f64().unwrap_or_default();
            }
            let mut places = vec![
                json!({ "point": [0.0, 0.0, 24.0], "visited": true }),
                json!({ "point": [900.0, 0.0, 24.0], "visited": true }),
            ];
            if params["look"] == json!("close") && self.x > 500.0 {
                places.push(json!({ "point": [990.0, 0.0, 24.0], "visited": false }));
            }
            let state = json!({
                "player": "alive", "origin": [self.x, 0.0, 24.0], "liquid": null,
                "on_ground": true, "bar": { "health": 100.0 }, "view": { "places": places },
            });
            if command == "game.state" {
                return Ok(state);
            }
            let end = match command {
                "game.goto" if self.x > 950.0 => "level_change",
                "game.goto" => "arrived",
                _ => "done",
            };
            Ok(json!({ "end": end, "frames": 1, "state": state }))
        }
    }

    // No spec statement: L-254, before the player gives up it looks closely from every place it has
    // been to, as the way on may be in a room it searches from no other (Hexen II, seed 1798012236)
    #[test]
    fn every_room_is_searched_closely_before_the_player_gives_up() {
        let mut surface = TwoRooms { x: 0.0 };
        let player = Player::new(&mut surface, Mode::Gating, 10_000);
        let (outcome, _, _) = player.play().unwrap();
        assert_eq!(outcome, Outcome::LevelEnd);
    }

    /// Two rooms with a door between them that was reached, and no button. The player stands in the
    /// second, from which a close look lists its doorway out. A trip back to the door is one it never
    /// comes back from.
    struct LastRoom {
        went_back: bool,
    }

    impl Surface for LastRoom {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            let out = json!([990.0, 0.0, 24.0]);
            let mut places = vec![
                json!({ "point": [0.0, 0.0, 24.0], "visited": true }),
                json!({ "point": [900.0, 0.0, 24.0], "visited": true }),
            ];
            if params["look"] == json!("close") {
                places.push(json!({ "point": out, "visited": false }));
            }
            let state = json!({
                "player": "alive", "origin": [900.0, 0.0, 24.0], "liquid": null,
                "on_ground": true, "bar": { "health": 100.0 }, "view": { "places": places },
            });
            if command == "game.state" {
                return Ok(state);
            }
            self.went_back |= command == "game.goto" && params["point"] != out;
            let end = match command {
                "game.goto" if params["point"] == out => "level_change",
                "game.goto" => "arrived",
                _ => "done",
            };
            Ok(json!({ "end": end, "frames": 1, "state": state }))
        }
    }

    // No spec statement: L-254, the player searches the room it is in closely before it tries a door
    // again, which would lead it away (Hexen II, seed 1798012236)
    #[test]
    fn the_last_room_is_searched_before_a_door_is_tried_again() {
        let mut surface = LastRoom { went_back: false };
        let mut player = Player::new(&mut surface, Mode::Gating, 10_000);
        player.memory.doors.insert(5, Point([0.0, 0.0, 64.0]));
        let (outcome, _, _) = player.play().unwrap();
        assert_eq!(outcome, Outcome::LevelEnd);
        assert!(!surface.went_back, "the room it is in comes first");
    }

    // No spec statement: L-254, a place counts as searched when it is near and in sight; a door opened
    // makes those by it worth searching again; and a player in lava searches nothing
    #[test]
    fn what_is_searched_is_near_and_in_sight() {
        let mut surface = TwoRooms { x: 0.0 };
        let mut player = Player::new(&mut surface, Mode::Gating, 1_000);
        player.search = Search::Close;
        let behind_a_wall = Point([0.0, 60.0, 24.0]).key();
        player.memory.places.insert(behind_a_wall, true);
        player.look().unwrap();
        player.look_closely().unwrap();
        let here = Point([0.0, 0.0, 24.0]).key();
        assert!(player.memory.searched.contains(&here));
        assert!(!player.memory.searched.contains(&behind_a_wall));
        let next =
            |player: &Player<'_>| player.nearest_unsearched().and_then(|choice| choice.walk());
        let first = Target::Search(behind_a_wall);
        assert_eq!(next(&player), Some(first));
        player.memory.failed.insert(first, TRIES);
        let other = Target::Search(Point([900.0, 0.0, 24.0]).key());
        assert_eq!(next(&player), Some(other), "after TRIES walks to the first");
        player.memory.doors.insert(5, Point([0.0, 0.0, 24.0]));
        player.retry_doors();
        assert!(player.memory.searched.is_empty() && player.memory.failed.is_empty());
        player.footing = Footing::Hurting;
        assert!(player.nearest_unsearched().is_none());
    }

    // No spec statement: L-254, only the place the player stands at counts as searched, as another in
    // sight near by may be in the next room
    #[test]
    fn a_place_seen_through_a_doorway_is_not_searched() {
        let mut surface = TwoRooms { x: 0.0 };
        let mut player = Player::new(&mut surface, Mode::Gating, 1_000);
        let (here, next_room) = ([0.0, 0.0, 24.0], [90.0, 0.0, 24.0]);
        player.last = json!({
            "origin": [10.0, 0.0, 24.0],
            "view": { "places": [{ "point": next_room }, { "point": here }] },
        });
        player.look_closely().unwrap();
        let searched: Vec<Key> = player.memory.searched.iter().copied().collect();
        assert_eq!(searched, [Point(here).key()]);
    }

    // No spec statement: L-254, a place a wide look found is gone to before a nearer one that only a
    // close look lists
    #[test]
    fn a_part_of_the_level_just_opened_comes_before_the_close_places() {
        let mut surface = Arrives;
        let mut player = Player::new(&mut surface, Mode::Gating, 1);
        player.last = json!({ "origin": [0.0, 0.0, 24.0] });
        let (near, opened) = (
            Point([32.0, 0.0, 24.0]).key(),
            Point([900.0, 0.0, 24.0]).key(),
        );
        player.memory.close.insert(near, false);
        player.memory.places.insert(opened, false);
        let next = |player: &Player<'_>| player.choose_seen().and_then(|choice| choice.walk());
        assert_eq!(next(&player), Some(Target::Place(opened)));
        player.memory.places.insert(opened, true);
        assert_eq!(next(&player), Some(Target::Place(near)));
    }

    // No spec statement: L-254, a search that led to a death counts as one that failed once the
    // checkpoint is back, and a search that finds no route from here is tried again from elsewhere
    #[test]
    fn a_search_that_fails_is_given_up_and_tried_from_elsewhere() {
        let mut surface = TwoRooms { x: 0.0 };
        let mut player = Player::new(&mut surface, Mode::Gating, 1_000);
        player.search = Search::Close;
        let key = Point([900.0, 0.0, 24.0]).key();
        let search = Target::Search(key);
        player.last = json!({ "origin": [0.0, 0.0, 24.0] });
        player.memory.places.insert(key, true);
        player.saved = Some(player.memory.clone());
        for _ in 0..TRIES {
            player.walked_to.insert(search);
            assert!(player.go_back().unwrap());
        }
        assert!(!player.tries(search));
        assert!(player.tries(Target::Place(key)), "to go on through it");
        player
            .memory
            .short_from
            .insert(search, Point([0.0, 0.0, 24.0]));
        player.last = json!({ "origin": [0.0, 0.0, 400.0] });
        assert!(player.try_from_here());
        assert!(player.tries(search));
    }

    /// A level where a walk from x 0 is stuck at x 400.
    struct Snag {
        x: f64,
    }

    impl Surface for Snag {
        fn call(&mut self, command: &str, _: Value, _: Duration) -> Result<Value, CallError> {
            if command == "game.goto" {
                self.x = 400.0;
            }
            let state = json!({
                "player": "alive", "origin": [self.x, 0.0, 24.0], "liquid": null,
                "on_ground": true, "bar": { "health": 100.0 }, "view": {},
            });
            if command == "game.state" {
                return Ok(state);
            }
            let end = if command == "game.goto" {
                "stuck"
            } else {
                "done"
            };
            Ok(json!({ "end": end, "frames": 1, "state": state }))
        }
    }

    // No spec statement: L-254, where a walk was stuck is not elsewhere, so the walk is not tried
    // again from there, and is from where it set out
    #[test]
    fn a_stuck_walk_is_not_tried_again_from_where_it_was_stuck() {
        let mut surface = Snag { x: 0.0 };
        let mut player = Player::new(&mut surface, Mode::Gating, 1_000_000);
        player.last = json!({ "origin": [0.0, 0.0, 24.0] });
        player.walk(Target::Edict(7)).unwrap();
        assert!(!player.try_from_here());
        player.last = json!({ "origin": [0.0, 0.0, 24.0] });
        assert!(player.try_from_here());
    }

    // No spec statement: L-254, a player that walk after walk leaves where it is, as one `god` keeps
    // alive in e2m2's crusher, goes back to its checkpoint, and keeps none while it is stuck
    #[test]
    fn a_player_wedged_where_it_is_goes_back() {
        let mut surface = Snag { x: 400.0 };
        let mut player = Player::new(&mut surface, Mode::Gating, 1_000_000);
        player.saved = Some(Memory::default());
        player.look().unwrap();
        let stood = Point::of(player.last.get("origin"));
        for walk in 0..WEDGED_AFTER {
            assert!(!player.is_trapped(), "after {walk} walks");
            let before = player.tally.frames;
            player.walk(Target::Edict(7)).unwrap();
            player.note_walk(Target::Edict(7), stood, before);
            player.saved = None;
            player.keep_checkpoint().unwrap();
            assert!(player.saved.is_none(), "stuck, it keeps none");
            player.walked = Walked::On;
            player.no_routes = 1;
            player.keep_checkpoint().unwrap();
            assert!(player.saved.is_none(), "nor with no route from there");
            player.no_routes = 0;
            player.saved = Some(Memory::default());
        }
        assert!(player.is_trapped());
        player.note_walk(Target::Edict(7), Some(Point([0.0; 3])), player.tally.frames);
        assert!(!player.is_trapped(), "once a walk moves it");
        assert_eq!(player.last_walk, Some(Target::Edict(7)));
    }

    // No spec statement: L-254, a walk with no dry route goes through slime or lava instead
    #[test]
    fn a_walk_with_no_dry_route_wades_through() {
        let mut surface = DryWay;
        let mut player = Player::new(&mut surface, Mode::Gating, 1);
        player.walk(Target::Edict(7)).unwrap();
        assert!(player.memory.reached.contains(&7));
    }

    // No spec statement: L-254, a button pressed sends the player back to the doors it reached,
    // as a door the button opens was reached shut; reaching anything else does not
    #[test]
    fn a_button_pressed_sends_the_player_back_to_the_doors() {
        for (classname, again) in [
            ("func_button", true),
            ("button", true),
            ("trigger_once", true),
            ("item_health", false),
        ] {
            let mut surface = Arrives;
            let mut player = Player::new(&mut surface, Mode::Gating, 1);
            player.memory.doors.insert(5, Point([0.0; 3]));
            player.memory.reached.insert(5);
            player
                .memory
                .seen
                .insert(7, json!({ "edict": 7, "classname": classname }));
            player.walk(Target::Edict(7)).unwrap();
            assert_eq!(!player.memory.reached.contains(&5), again, "{classname}");
        }
    }

    // No spec statement: L-254, a door retried makes the places by its doorway worth visiting
    // again, so the player looks through a door that rose out of reach while it was away (a
    // Hexen II generated level's gate); places farther off stay visited
    #[test]
    fn a_door_retried_sends_the_player_back_to_its_doorway() {
        let mut surface = Arrives;
        let mut player = Player::new(&mut surface, Mode::Gating, 1);
        player.memory.doors.insert(5, Point([100.0, 0.0, 64.0]));
        for x in [0.0, 300.0] {
            player
                .memory
                .places
                .insert(Point([x, 0.0, 24.0]).key(), true);
        }
        player.retry_doors();
        let visited: Vec<bool> = player.memory.places.values().copied().collect();
        assert_eq!(visited, [false, true]);
    }

    // No spec statement: L-254, with nothing left the player presses every button it pressed
    // again and tries the doors again, as e1m7's lightning wants its buttons in an order; items
    // taken stay taken, and with no button pressed there is nothing to press again
    #[test]
    fn with_nothing_left_every_button_is_pressed_again() {
        let mut surface = Arrives;
        let mut player = Player::new(&mut surface, Mode::Gating, 1);
        player.memory.doors.insert(5, Point([0.0; 3]));
        player.memory.places.insert(Point([0.0; 3]).key(), true);
        assert!(!player.press_again());
        let kept = player.memory.places.values().all(|visited| *visited);
        assert!(kept, "with no button to press, nothing changes");
        for (edict, classname) in [(5, "func_door"), (6, "func_button"), (7, "item_health")] {
            player
                .memory
                .seen
                .insert(edict, json!({ "edict": edict, "classname": classname }));
            player.memory.reached.insert(edict);
        }
        player.memory.doors.insert(5, Point([0.0; 3]));
        assert!(player.press_again());
        assert_eq!(player.memory.reached, BTreeSet::from([7]));
        assert_eq!(player.pressed_again, 2);
    }

    // No spec statement: L-254, pressing every button again, the player presses them in a row before
    // it goes back to a door, as two that raise e1m7's electrodes have to be pressed within 20
    // seconds, and the next time goes to the door after each, as one a button opens may shut soon
    #[test]
    fn buttons_are_pressed_in_a_row_every_other_time() {
        for (round, in_a_row) in [(1, true), (2, false), (3, true)] {
            let mut surface = Arrives;
            let mut player = Player::new(&mut surface, Mode::Gating, 1);
            player.memory.doors.insert(5, Point([0.0; 3]));
            for edict in [5, 6, 7] {
                let classname = if edict == 5 {
                    "func_door"
                } else {
                    "func_button"
                };
                let entity = json!({ "edict": edict, "classname": classname });
                player.memory.seen.insert(edict, entity);
                player.memory.reached.insert(edict);
            }
            player.pressed_again = round - 1;
            assert!(player.press_again());
            let door = |player: &Player<'_>| player.memory.reached.contains(&5);
            player.walk(Target::Edict(6)).unwrap();
            assert_eq!(door(&player), in_a_row, "round {round}");
            player.walk(Target::Edict(7)).unwrap();
            assert!(!door(&player), "round {round}, every button pressed");
        }
    }

    // No spec statement: L-254, a walk that ended in a death twice stays given up though a button is
    // pressed, as to e1m7's floor beside the lava, and a button is pressed again all the same
    #[test]
    fn a_deadly_walk_stays_given_up_when_a_button_is_pressed() {
        let mut surface = TwoRooms { x: 0.0 };
        let mut player = Player::new(&mut surface, Mode::Gating, 1);
        player.saved = Some(Memory::default());
        let (door, button) = (Target::Edict(5), Target::Edict(6));
        for target in [door, button] {
            for _ in 0..TRIES {
                player.last_walk = Some(target);
                assert!(player.go_back().unwrap());
            }
            assert!(!player.tries(target));
        }
        let entity = json!({ "edict": 6, "classname": "func_button" });
        player.memory.seen.insert(6, entity);
        player.memory.reached.insert(6);
        assert!(player.press_again());
        assert!(player.tries(button) && !player.tries(door));
    }

    // No spec statement: L-254, a level ends at its intermission, or where a level is loaded
    // with none, as Hexen II's exits load one
    #[test]
    fn a_level_ends_at_its_intermission_or_a_level_loaded() {
        for (end, over) in [
            ("level_end", true),
            ("level_change", true),
            ("arrived", false),
            ("no_route", false),
        ] {
            assert_eq!(ended(&json!({ "end": end })), over, "{end}");
        }
    }

    // No spec statement: L-254, a walk to a slipgate whose middle no route reaches tries lower,
    // as start's skill gates stand upright with their point halfway up the face, and a gate in
    // the floor is walked onto at its middle
    #[test]
    fn a_walk_to_a_slipgate_tries_lower_where_no_route_reaches() {
        let gate = Point([544.0, 1384.0, 72.0]).key();
        let mut upright = Gate {
            floor: 24.0,
            tried: Vec::new(),
            acted: Vec::new(),
        };
        Player::new(&mut upright, Mode::Gating, 1)
            .walk(Target::Gate(gate))
            .unwrap();
        assert_eq!(
            upright.tried,
            [json!([544.0, 1384.0, 72.0]), json!([544.0, 1384.0, 24.0])]
        );
        let mut flat = Gate {
            floor: 72.0,
            tried: Vec::new(),
            acted: Vec::new(),
        };
        Player::new(&mut flat, Mode::Gating, 1)
            .walk(Target::Gate(gate))
            .unwrap();
        assert_eq!(flat.tried, [json!([544.0, 1384.0, 72.0])]);
    }

    // No spec statement: L-254, a walk to a slipgate ends before it, as the graph has no place in
    // a teleporter, so the player turns to the gate and walks on into it (start's skill gates)
    #[test]
    fn a_walk_to_a_slipgate_walks_on_into_it() {
        let mut gate = Gate {
            floor: 72.0,
            tried: Vec::new(),
            acted: Vec::new(),
        };
        Player::new(&mut gate, Mode::Gating, 1)
            .walk(Target::Gate(Point([544.0, 1384.0, 72.0]).key()))
            .unwrap();
        assert_eq!(
            gate.acted.first(),
            Some(&json!({ "buttons": ["forward"], "turn": { "to": [0.0, 90.0] }, "frames": 72 }))
        );
    }

    // No spec statement: L-254, a walk to a plat ends at its edge, as the graph boards it there;
    // the player then walks on to its middle, at its own height, so it stands clear of the
    // shaft's edge as the plat rises (BOT-2.24); any other edict is not stepped onto
    #[test]
    fn a_walk_to_a_plat_walks_on_to_its_middle() {
        for (classname, steps) in [("func_plat", true), ("plat", true), ("func_door", false)] {
            let mut gate = Gate {
                floor: 72.0,
                tried: Vec::new(),
                acted: Vec::new(),
            };
            let mut player = Player::new(&mut gate, Mode::Gating, 1);
            player.memory.seen.insert(
                7,
                json!({ "edict": 7, "classname": classname, "middle": [544.0, 1433.0, 40.0] }),
            );
            player.walk(Target::Edict(7)).unwrap();
            let expected = json!({
                "buttons": ["forward"],
                "turn": { "to": [0.0, 90.0] },
                "frames": 72,
                "until": [{ "on": "near", "point": [544.0, 1433.0, -7.0], "distance": 32.0 }],
            });
            assert_eq!(
                gate.acted.first() == Some(&expected),
                steps,
                "{classname}: {:?}",
                gate.acted
            );
        }
    }

    // spec AGPLAY-2.15: a button that takes damage is listed with `shot` and `aim`; the player
    // shoots one in a clear shot, as id's opens when shot and has no touch (e1m3's stairs, L-254),
    // and leaves a pressed button, one with no aim and one out of shot to be walked to
    #[test]
    fn the_player_shoots_a_button_listed_with_a_clear_shot() {
        let button = |edict: u64, aim: Value, shot: &str| {
            json!({
                "edict": edict, "classname": "func_button", "distance": 120.0,
                "middle": [0.0, 0.0, 100.0], "aim": aim, "shot": shot, "health": 1.0,
            })
        };
        for (entity, shoots) in [
            (button(9, json!([10.0, 90.0]), "clear"), true),
            (button(9, Value::Null, "clear"), false),
            (button(9, json!([10.0, 90.0]), "blocked"), false),
        ] {
            let mut surface = Arrives;
            let mut player = Player::new(&mut surface, Mode::Gating, 1);
            player.last = json!({ "origin": [0.0, 0.0, 24.0], "entities": [entity] });
            let chosen = player.choose();
            assert_eq!(
                matches!(chosen, Some(Choice::Shoot { edict: 9, ref aim, .. }) if *aim == json!([10.0, 90.0])),
                shoots,
                "{entity}: {chosen:?}"
            );
        }
    }

    // spec AGPLAY-5.8: a foe in shot is shot while it blocks, and not once it is down, as a zombie
    // two hits knocked over, so the player walks past it
    #[test]
    fn the_player_shoots_a_foe_only_while_it_blocks() {
        let foe = |blocks: bool| {
            json!({
                "edict": 7, "classname": "monster_zombie", "distance": 40.0, "health": 60.0,
                "middle": [40.0, 0.0, 24.0], "aim": [0.0, 0.0], "shot": "clear", "blocks": blocks,
            })
        };
        for (blocks, shoots) in [(true, true), (false, false)] {
            let mut surface = Arrives;
            let mut player = Player::new(&mut surface, Mode::Gating, 1);
            player.last = json!({
                "origin": [0.0, 0.0, 24.0],
                "view": { "foes": [foe(blocks)] },
            });
            let chosen = player.choose();
            assert_eq!(
                matches!(chosen, Some(Choice::Shoot { edict: 7, .. })),
                shoots,
                "blocks {blocks}: {chosen:?}"
            );
        }
    }

    // spec AGPLAY-5.8: a foe given up on is fought again once a digest shows it down, or once a
    // walk ends stuck with it blocking beside the player, and not for one farther off
    #[test]
    fn a_foe_given_up_on_is_fought_again_when_down_or_in_the_way() {
        let digest = |blocks: bool, distance: f64| json!({ "view": { "foes": [{ "edict": 7, "blocks": blocks, "distance": distance }] } });
        for (blocks, distance, walked, again) in [
            (false, 200.0, Walked::On, true),
            (true, 20.0, Walked::Stuck, true),
            (true, 200.0, Walked::Stuck, false),
            (true, 20.0, Walked::On, false),
        ] {
            let mut surface = Arrives;
            let mut player = Player::new(&mut surface, Mode::Gating, 1);
            player.memory.volleys.insert(7, (MAX_VOLLEYS, Some(60.0)));
            player.fight_again(&digest(blocks, distance), walked);
            assert_eq!(
                !player.memory.volleys.contains_key(&7),
                again,
                "blocks {blocks}, {distance} away, {walked:?}"
            );
        }
    }

    fn taken(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn quake_takes_its_best_weapon_with_ammunition_by_the_bars_names() {
        let bar = json!({
            "weapon": null, "weapons": ["shotgun", "sshotgun", "nailgun", "rlaunch", "srlaunch"],
            "shells": 0, "nails": 0, "rockets": 58, "cells": 10,
        });
        assert_eq!(
            best_weapon(&bar, &taken(&[]), None),
            Some(7),
            "the rocket launcher"
        );
        let bar = json!({ "weapon": "srlaunch", "weapons": ["srlaunch"], "rockets": 5 });
        assert_eq!(
            best_weapon(&bar, &taken(&[]), None),
            None,
            "in hand already"
        );
        let bar = json!({ "weapon": "axe", "weapons": ["shotgun"], "shells": 0 });
        assert_eq!(best_weapon(&bar, &taken(&[]), None), None, "no ammunition");
    }

    #[test]
    fn the_player_fights_close_with_nothing_else_to_fire() {
        let quake =
            json!({ "weapons": ["shotgun", "nailgun"], "shells": 0, "nails": 0, "rockets": 30 });
        assert!(fights_close(&quake, &taken(&[])), "rockets but no launcher");
        let quake = json!({ "weapons": ["shotgun"], "shells": 5 });
        assert!(!fights_close(&quake, &taken(&[])), "shells for the shotgun");
        let empty = json!({ "class_name": "Crusader", "blue_mana": 0, "green_mana": 0 });
        assert!(fights_close(&empty, &taken(&["wp_weapon2"])), "no mana");
        let full = json!({ "class_name": "Crusader", "blue_mana": 50, "green_mana": 50 });
        assert!(
            !fights_close(&full, &taken(&["wp_weapon2"])),
            "the second weapon"
        );
        assert!(fights_close(&full, &taken(&[])), "only the first held");
    }

    // No spec statement: L-260, under Hexen II the player takes the best weapon its class holds
    // with the mana that weapon uses, so it fights through with each class's weapons
    #[test]
    fn hexen2_takes_each_class_best_weapon_held_with_its_mana() {
        let all = taken(&[
            "wp_weapon2",
            "wp_weapon3",
            "wp_weapon4_head",
            "wp_weapon4_staff",
        ]);
        for class in ["Paladin", "Crusader", "Necromancer", "Assassin"] {
            let bar = json!({ "class_name": class, "blue_mana": 100, "green_mana": 100 });
            assert_eq!(
                best_weapon(&bar, &all, None),
                Some(4),
                "{class}: the fourth"
            );
            assert_eq!(best_weapon(&bar, &all, Some(4)), None, "{class}: in hand");
            let half = taken(&["wp_weapon2", "wp_weapon3", "wp_weapon4_head"]);
            assert_eq!(
                best_weapon(&bar, &half, None),
                Some(3),
                "{class}: half the fourth"
            );
            let bar = json!({ "class_name": class, "blue_mana": 0, "green_mana": 0 });
            let empty = if class == "Paladin" { 2 } else { 1 };
            assert_eq!(
                best_weapon(&bar, &all, Some(4)),
                Some(empty),
                "{class}: no mana"
            );
            assert_eq!(
                best_weapon(&bar, &all, Some(empty)),
                None,
                "{class}: in hand, no mana"
            );
        }
        let crusader = json!({ "class_name": "Crusader", "blue_mana": 5, "green_mana": 7 });
        assert_eq!(
            best_weapon(&crusader, &taken(&["wp_weapon2", "wp_weapon3"]), None),
            Some(2),
            "the third needs 8 green"
        );
        let paladin = json!({ "class_name": "Paladin", "blue_mana": 0, "green_mana": 0 });
        assert_eq!(
            best_weapon(&paladin, &taken(&["wp_weapon2"]), None),
            Some(2),
            "the Paladin's second needs none"
        );
    }
}
