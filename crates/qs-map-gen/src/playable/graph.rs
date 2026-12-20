// SPDX-License-Identifier: GPL-3.0-or-later

//! The ground as a graph a bot routes along (L-87, BOT-2): every place a player reaches from a
//! set of starts with the moves of [`Ground`], each place a cell of the search whatever the
//! player has opened, and each move between two places, weighted by how far it goes.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use qs_units::{Axis, Bounds, Vec3};

use super::{
    Bearer, CLIMB, Cell, FEET, Ground, HALF, HEAD, Mover, Open, PACE, Search, Stays, Through,
    Volume, Where, cell,
};

/// How many times a height apart counts against a distance across (BOT-2.2).
const HEIGHT_WEIGHT: f32 = 2.0;
/// How many times a move into a place that hurts the player counts against its length
/// (BOT-2.4): a route wades through slime or lava only when no way round is within 64 times
/// as far, as a person keeps out of it unless it is the only way.
const HURT_WEIGHT: f32 = 64.0;
/// How many times a move onto the brink of such a place, one with a move into it, or onto the
/// edge of a drop, counts against its length (BOT-2.4): a route keeps a place back from the edge
/// of a pool of slime or lava, or of a ledge, where it can, as a walker off its line by a little,
/// or carried on by its speed at a turn, falls in or off from the brink itself.
const BRINK_WEIGHT: f32 = 4.0;
/// How many times a leap counts against its length (BOT-2.4): it can miss, so a route walks where
/// the way on foot is less than that many times as long, as round the corner of a ledge.
const LEAP_WEIGHT: f32 = 2.0;
/// How many times a leap that scrapes by a corner counts against its length (BOT-2.4): one flown a
/// little off its line meets it and falls short, so a route leaps clear of it where it can.
const SCRAPE_WEIGHT: f32 = 4.0;
/// How wide a square of the index that finds the place nearest a point is, in map units.
const BUCKET: f32 = 64.0;

/// Whether a route may go through places that hurt a player standing there (BOT-2.4,
/// AGPLAY-4.11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wading {
    /// Through them, at their weight, as a bot goes.
    #[default]
    Through,
    /// Keeping out of them: no move into one.
    Dry,
}

/// How far from where the graph has it a door or a train still bears a player there (BOT-2.7).
const BEARS_WITHIN: f32 = 8.0;

/// How far a player's box reaches into a door that it does not walk through for a move to pass
/// through the door (BOT-2.21): a move along its face, or across its top, touches it and passes.
/// Across, a walker comes only within [`super::FIRED_ACROSS`] of a place where it sets a trigger
/// off, so a place no further into the door than that is short of it.
const THROUGH_DEPTH: f32 = 1.0;

/// How far before a door that it does not walk through a route may pass a trigger that opens the
/// door, so the door opens as the walker comes to it (BOT-2.21). One farther off is not counted on:
/// the door may close again first, and a walker finds it by exploring.
const FIRED_NEAR: f32 = 128.0;

/// How far across most moves of the graph go at most (BOT-2.21): a pace, or a leap, which clears
/// `LEAP` (240) edge to edge. The few longer ones, a ride or a long fall, are tested against every
/// door.
const MOVE_NEAR: f32 = 256.0;

/// How many sets of opened doors a search keeps at one place at most (BOT-2.21). A route keeps
/// only the doors near each place, and each set none of the others holds is kept; the most any of
/// 160 levels of Quake, its mission packs and its later episodes needs is 30. Past this, a state
/// that opens a new set there is dropped, so a search still ends on a level with more doors.
const MOST_LABELS: usize = 64;

/// How many doors that a player does not walk through a route opens on its way at most
/// (BOT-2.21), a bit each; the moves into any more stay kept out.
const MOST_SHUT: u32 = 64;

/// How many times its length a move to a place that a standing thing takes up counts (BOT-2.15), so a
/// route goes round the thing where it can.
const TAKEN_WEIGHT: f32 = 64.0;

/// What a route keeps out of (AGPLAY-4.21, BOT-2.7): moves, each a place and the place it moves
/// to, and places, which it makes no move to or from; and places it goes round (BOT-2.15).
#[derive(Clone, Debug, Default)]
pub struct Avoid {
    moves: HashSet<(Place, Place)>,
    places: HashSet<Place>,
    taken: HashSet<Place>,
    /// How many doors standing closed now that a player does not walk through a route opens on
    /// its way, a bit each (BOT-2.21).
    shut: u32,
    /// The moves into those doors, each with the bits of the doors it goes into, which a route
    /// makes only once it has opened them.
    gated: HashMap<(Place, Place), u64>,
    /// The places at which a route opens some of those doors, with their bits.
    fires_at: HashMap<u32, u64>,
    /// The moves on which a route opens some of those doors, with their bits.
    fires_on: HashMap<(u32, u32), u64>,
    /// The moves that come up against a trigger of some of those doors, with their bits: a
    /// route opens them as it starts the move, so the move may go into them.
    fires_into: HashMap<(u32, u32), u64>,
    /// The places at which a route keeps those doors opened, with their bits: within
    /// [`FIRED_NEAR`] of each.
    kept: HashMap<u32, u64>,
}

/// A door that a player does not walk through which stands closed now (BOT-2.21): the moves into
/// it, and the places and moves at which a trigger that still stands opens it.
#[derive(Clone, Debug, Default)]
struct ShutDoor {
    moves: HashSet<(Place, Place)>,
    fired_at: HashSet<u32>,
    fired_on: HashSet<(u32, u32)>,
    fired_into: HashSet<(u32, u32)>,
    kept: Vec<u32>,
}

/// The doors that a player does not walk through which stand closed now (BOT-2.21): what
/// [`Graph::shut`] gives.
#[derive(Clone, Debug, Default)]
pub struct Shut {
    doors: Vec<ShutDoor>,
}

/// How a running game's entity for a door that a player does not walk through is found
/// (BOT-2.21).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Linked {
    /// By the map's brush model it has (`*n`).
    Model(usize),
    /// By the box it is linked at: a trigger with `health`, whose `modelindex` `InitTrigger` sets
    /// to 0.
    Box(Bounds),
}

/// A door that a player does not walk through, as the graph has it (BOT-2.21).
#[derive(Clone, Debug)]
struct Gate {
    model: usize,
    /// Whether the game's entity for it is found by its model or by its box.
    found: Found,
    /// Its brush model's bounds, at origin 0.
    drawn: Bounds,
    /// Its origin where the map draws it: how far it is from where its brush model's coordinates
    /// put it.
    rest: Vec3,
    /// The moves that pass where it may stand.
    moves: Vec<(u32, u32)>,
    /// The triggers near it that open it.
    triggers: Vec<GateTrigger>,
    /// The places within [`FIRED_NEAR`] of where it may stand, at which a route that opened it keeps
    /// it opened.
    kept: Vec<u32>,
}

/// Which of the ways of making a move [`Graph::move_meets`] asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ways {
    /// Whether any of them meets the box.
    Any,
    /// Whether every one of them does.
    Every,
}

/// How the game's entity for a [`Gate`] is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Model,
    Box,
}

impl Gate {
    /// How the game's entity for it is found.
    fn linked(&self) -> Linked {
        match self.found {
            Found::Model => Linked::Model(self.model),
            Found::Box => Linked::Box(self.drawn.moved(self.rest)),
        }
    }
}

/// A trigger near a [`Gate`] that opens it (BOT-2.21).
#[derive(Clone, Debug)]
struct GateTrigger {
    /// Its box, which a trigger that still stands is linked at: `InitTrigger` sets its
    /// `modelindex` to 0, so its brush model does not name it.
    bounds: Bounds,
    /// The places inside it.
    at: HashSet<u32>,
    /// The moves on which a player's box passes through it.
    on: HashSet<(u32, u32)>,
    /// The moves from a place that walks up to it that come within the touch gap of it on their
    /// way: a walker making one comes up against it before it goes on.
    into: HashSet<(u32, u32)>,
    /// How many triggers of the map have its box. A running game tells them apart by nothing
    /// else, so it stands only while all of them do.
    twins: usize,
}

/// The points of the places that hurt (BOT-2.4) by the square of [`BUCKET`] they are over, as
/// the graph is made, so a leap over none is not followed down (BOT-2.22).
#[derive(Default)]
struct HurtIndex(HashMap<[i32; 2], Vec<Vec3>>);

impl HurtIndex {
    fn add(&mut self, at: Vec3) {
        self.0.entry(bucket(at)).or_default().push(at);
    }

    /// The points of those below the way from `a` to `b`, within a pace of its line across.
    fn under(&self, a: Vec3, b: Vec3) -> Vec<Vec3> {
        let below = a.z().min(b.z());
        let line = (b - a).with_z(0.0);
        let length = line.dot(line).max(f32::MIN_POSITIVE);
        let span = Bounds::between(a, b).grown(Vec3::new(PACE, PACE, 0.0));
        let ([x0, y0], [x1, y1]) = (bucket(span.mins()), bucket(span.maxs()));
        let mut under = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &p in self.0.get(&[x, y]).into_iter().flatten() {
                    let share = ((p - a).with_z(0.0).dot(line) / length).clamp(0.0, 1.0);
                    let nearest = a + line * share;
                    if p.z() < below && (p - nearest).with_z(0.0).length() <= PACE {
                        under.push(p);
                    }
                }
            }
        }
        under
    }
}

/// The moves of a graph as it is made that are leaps in some state (BOT-2.22): each with its ends
/// and what is open in each state it is leapt in. Whether a leap falls into a place that hurts is
/// judged once the whole graph is made, so every such place is known.
#[derive(Default)]
struct Leaps {
    leapt: HashMap<(u32, u32), Leapt>,
    /// The moves made on foot in some state.
    walked: HashSet<(u32, u32)>,
}

/// How a move of a graph is made in one state, as [`Leaps`] counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    /// Walked, stepped or fallen.
    OnFoot,
    /// Leapt.
    Leapt,
}

/// A leap's ends and what is open in each state it is leapt in, as [`Leaps`] keeps it.
type Leapt = ((Vec3, Vec3), Vec<super::Held>);

impl Leaps {
    /// The move `way` between the points `ends`, made with `held` open, as `made`.
    fn add(&mut self, way: (u32, u32), ends: (Vec3, Vec3), held: super::Held, made: Made) {
        match made {
            Made::OnFoot => {
                self.walked.insert(way);
                return;
            }
            Made::Leapt => {}
        }
        let (_, helds) = self.leapt.entry(way).or_insert((ends, Vec::new()));
        if !helds.contains(&held) {
            helds.push(held);
        }
    }

    /// The leaps that `falls` says fall into a place that hurts in every state they are leapt in,
    /// and that are made on foot in none: a dry route keeps out of only those.
    fn over_hurt(
        self,
        mut falls: impl FnMut(super::Held, (Vec3, Vec3)) -> bool,
    ) -> HashSet<(u32, u32)> {
        let mut over = HashSet::new();
        for (way, (ends, helds)) in self.leapt {
            if !self.walked.contains(&way) && helds.iter().all(|&held| falls(held, ends)) {
                over.insert(way);
            }
        }
        over
    }
}

/// A place of a route's search and the doors it has opened on its way there (BOT-2.21), a bit
/// for each of [`Avoid`]'s shut doors.
type State = (u32, u64);

/// The best length found to each [`State`] of a search, and the state it is reached from: in a
/// list by place for those that open nothing, as most do, and by place for the rest, each with the
/// doors it has opened.
struct Labels {
    best: Vec<f32>,
    came: Vec<Option<State>>,
    opened: HashMap<u32, Vec<Label>>,
}

/// A [`State`] that has opened doors, as [`Labels`] keeps it: the doors' bits, the best length
/// found to it, and the state it is reached from.
#[derive(Clone, Copy)]
struct Label {
    opened: u64,
    best: f32,
    came: Option<State>,
}

impl Label {
    /// Whether `other` has opened every door it has, and more, and is reached as soon.
    fn covered_by(&self, other: &Self) -> bool {
        other.opened != self.opened
            && other.opened & self.opened == self.opened
            && other.best <= self.best
    }

    /// How many of `labels` and `added` no other of them covers.
    fn uncovered(labels: &[Self], added: &Self) -> usize {
        let all = || labels.iter().chain(core::iter::once(added));
        all()
            .filter(|label| !all().any(|other| label.covered_by(other)))
            .count()
    }
}

impl Labels {
    fn new(count: usize) -> Self {
        Self {
            best: vec![f32::INFINITY; count],
            came: vec![None; count],
            opened: HashMap::new(),
        }
    }

    /// The best length found to `state`, infinite before one is.
    fn best(&self, (n, opened): State) -> f32 {
        if opened == 0 {
            usize::try_from(n)
                .ok()
                .and_then(|n| self.best.get(n))
                .copied()
                .unwrap_or(f32::INFINITY)
        } else {
            self.label(n, opened)
                .map_or(f32::INFINITY, |label| label.best)
        }
    }

    /// The label of the state at place `n` that has opened `opened`, a door at least.
    fn label(&self, n: u32, opened: u64) -> Option<&Label> {
        self.opened
            .get(&n)?
            .iter()
            .find(|label| label.opened == opened)
    }

    /// Whether a state at place `n` that has opened more than `opened` is reached at `length` or
    /// less (BOT-2.21): having opened a door more leaves a route every move it had, so `(n,
    /// opened)` at `length` leads nowhere shorter.
    fn dominated(&self, (n, opened): State, length: f32) -> bool {
        let probe = Label {
            opened,
            best: length,
            came: None,
        };
        self.opened
            .get(&n)
            .into_iter()
            .flatten()
            .any(|label| probe.covered_by(label))
    }

    /// The state `state` is reached from on the best way found.
    fn came(&self, (n, opened): State) -> Option<State> {
        if opened == 0 {
            usize::try_from(n)
                .ok()
                .and_then(|n| self.came.get(n))
                .copied()
                .flatten()
        } else {
            self.label(n, opened).and_then(|label| label.came)
        }
    }

    /// `state` reached at `length` from `came`, when that is shorter than the best found so far
    /// and no state that has opened more is reached as soon: whether it was. A state passed over
    /// keeps its label, for a route found through it already goes back by it.
    fn improve(&mut self, state: State, length: f32, came: Option<State>) -> bool {
        if length >= self.best(state) || self.dominated(state, length) {
            return false;
        }
        let (n, opened) = state;
        if opened == 0 {
            let Ok(n) = usize::try_from(n) else {
                return false;
            };
            if let (Some(best), Some(back)) = (self.best.get_mut(n), self.came.get_mut(n)) {
                *best = length;
                *back = came;
            }
        } else {
            let labels = self.opened.entry(n).or_default();
            let label = Label {
                opened,
                best: length,
                came,
            };
            // Past `MOST_LABELS`, a set is kept only while no more than that many, it among them,
            // are covered by no other. A set another covers keeps its label, as a route found
            // through it goes back by it.
            let room =
                labels.len() < MOST_LABELS || Label::uncovered(labels, &label) <= MOST_LABELS;
            match labels.iter_mut().find(|label| label.opened == opened) {
                Some(found) => *found = label,
                None if room => labels.push(label),
                None => return false,
            }
        }
        true
    }
}

impl Avoid {
    /// It with the places `taken` gone round too, where there is a way round (BOT-2.15).
    #[must_use]
    pub fn and_taken(mut self, taken: impl IntoIterator<Item = Place>) -> Self {
        self.taken.extend(taken);
        self
    }

    /// It with `moves` kept out of too.
    #[must_use]
    pub fn and_moves(mut self, moves: impl IntoIterator<Item = (Place, Place)>) -> Self {
        self.moves.extend(moves);
        self
    }

    /// Whether a route makes no move to or from `place`.
    fn keeps_out(&self, place: Place) -> bool {
        self.places.contains(&place)
    }

    /// It with the moves into the doors of `shut` made only once the route has opened each
    /// (BOT-2.21); past [`MOST_SHUT`] of them, not made at all. A door that nothing standing opens
    /// is never made, and takes none of the [`MOST_SHUT`].
    #[must_use]
    pub fn and_shut(mut self, shut: Shut) -> Self {
        for door in shut.doors {
            let unfired =
                door.fired_at.is_empty() && door.fired_on.is_empty() && door.fired_into.is_empty();
            let bit = 1_u64
                .checked_shl(self.shut)
                .filter(|_| self.shut < MOST_SHUT);
            let Some(bit) = bit.filter(|_| !unfired) else {
                self.moves.extend(door.moves);
                continue;
            };
            self.shut = self.shut.saturating_add(1);
            for way in door.moves {
                *self.gated.entry(way).or_default() |= bit;
            }
            for at in door.fired_at {
                *self.fires_at.entry(at).or_default() |= bit;
            }
            for way in door.fired_on {
                *self.fires_on.entry(way).or_default() |= bit;
            }
            for way in door.fired_into {
                *self.fires_into.entry(way).or_default() |= bit;
            }
            for at in door.kept {
                *self.kept.entry(at).or_default() |= bit;
            }
        }
        self
    }

    /// The doors that a route at place `at`, come from `from`, has opened on its way, with
    /// `opened` those it had opened before (BOT-2.21): of those, the ones it is within
    /// [`FIRED_NEAR`] of. Farther off, the door may close again before the route comes back, so
    /// a search keeps only the doors near each place.
    fn opened(&self, from: Option<u32>, at: u32, opened: u64) -> u64 {
        if self.gated.is_empty() {
            return opened;
        }
        let on = from.map_or(0, |from| {
            self.fires_on.get(&(from, at)).copied().unwrap_or(0)
                | self.fires_into.get(&(from, at)).copied().unwrap_or(0)
        });
        let fired = opened | self.fires_at.get(&at).copied().unwrap_or(0) | on;
        fired & self.kept.get(&at).copied().unwrap_or(0)
    }

    /// Whether a route makes the move from `from` to `to`.
    fn allows(&self, from: Place, to: Place) -> bool {
        !self.keeps_out(from) && !self.keeps_out(to) && !self.moves.contains(&(from, to))
    }

    /// Whether a route that has opened the shut doors of `opened` on its way makes the move from
    /// `from` to `to` (BOT-2.21): none into a door it has not opened, or that the move does not
    /// open as it comes up against the door's trigger.
    fn opens_way(&self, from: Place, to: Place, opened: u64) -> bool {
        let into = self.fires_into.get(&(from.0, to.0)).copied().unwrap_or(0);
        self.gated
            .get(&(from, to))
            .is_none_or(|&doors| (opened | into) & doors == doors)
    }
}

/// A place of a [`Graph`], by its index in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place(u32);

impl Place {
    /// The place's index in its graph's places.
    fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// A way along a [`Graph`]: the places it passes, from where it starts to where it ends, and
/// how far it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    points: Vec<Vec3>,
    length: f32,
    /// The points at which it sets a trigger off on its way, each with the point before it.
    fires: Vec<Vec3>,
}

impl Route {
    /// The points it passes, each a player's origin, the first where it starts.
    #[must_use]
    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    /// How far it goes, the sum of its moves' lengths, in map units.
    #[must_use]
    pub const fn length(&self) -> f32 {
        self.length
    }

    /// The points of it at which it sets off a trigger that opens a door on its way, each with
    /// the point before it (BOT-2.21). A walker comes within [`super::FIRED_ACROSS`] of each, so
    /// it touches the trigger where the route counts it touched.
    #[must_use]
    pub fn fires(&self) -> &[Vec3] {
        &self.fires
    }
}

/// The places a player reaches and the moves between them (BOT-2.4).
#[derive(Clone, Debug, Default)]
pub struct Graph {
    /// Each place's point, a player's origin there.
    places: Vec<Vec3>,
    /// The moves from each place: where to, and how far.
    moves: Vec<Vec<(u32, f32)>>,
    /// The places by the square of [`BUCKET`] their point is over.
    buckets: HashMap<[i32; 2], Vec<u32>>,
    /// The places that hurt a player standing there (BOT-2.4).
    hurting: HashSet<u32>,
    /// The places only a door or a train bears a player at, with each that does (BOT-2.7).
    borne: HashMap<u32, Vec<Bearer>>,
    /// The moves a teleporter makes, each from one place to another, and where the player comes to
    /// it (BOT-4.12).
    sent: HashMap<(u32, u32), Vec3>,
    /// The legs of each move that does not go straight from one place to the other, every way of
    /// it: a leap's arc and fall, or a ride by the train's corners (BOT-2.21).
    legs: HashMap<(u32, u32), Vec<Vec<Vec3>>>,
    /// Each door a player does not walk through (BOT-2.21).
    gates: Vec<Gate>,
    /// The leaps that fall into a place that hurts when they fall short (BOT-2.22).
    over_hurt: HashSet<(u32, u32)>,
}

/// The square of the index `at` is over.
fn bucket(at: Vec3) -> [i32; 2] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    let square = |c: f32| (c / BUCKET).floor() as i32;
    [square(at.x()), square(at.y())]
}

/// Whether the move from `a` to `b` takes a player's origin into the box `bounds` (BOT-2.21). A
/// move goes across at the higher of its two heights and up or down at the lower end, as a step
/// up and a fall do. So a step onto the top of a box from beside it, or off it, does not pass
/// into it.
fn move_meets_box(a: Vec3, b: Vec3, bounds: Bounds) -> bool {
    let corner = if a.z() >= b.z() {
        b.with_z(a.z())
    } else {
        a.with_z(b.z())
    };
    line_meets_box(a, corner, bounds) || line_meets_box(corner, b, bounds)
}

/// Whether the line from `a` to `b` meets the box `bounds`, its faces included.
pub(super) fn line_meets_box(a: Vec3, b: Vec3, bounds: Bounds) -> bool {
    let (min, max) = (bounds.mins(), bounds.maxs());
    let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
    for axis in Axis::ALL {
        let (from, to, low, high) = (a[axis], b[axis], min[axis], max[axis]);
        let along = to - from;
        if along == 0.0 {
            if from < low || from > high {
                return false;
            }
            continue;
        }
        let (near, far) = ((low - from) / along, (high - from) / along);
        enter = enter.max(near.min(far));
        leave = leave.min(near.max(far));
        if enter > leave {
            return false;
        }
    }
    true
}

impl Bearer {
    /// Whether it bears a player at its place as `mover` has it now.
    fn bears(&self, mover: Mover) -> bool {
        (mover.origin - self.moved).length() <= BEARS_WITHIN
    }

    /// Whether, as `mover` has it now, it comes back to its place by itself: a plat that does
    /// something next, which one not yet fired does not.
    fn comes(&self, mover: Mover) -> bool {
        match self.stays {
            Stays::Open => false,
            Stays::Returns => mover.nextthink > 0.0,
        }
    }
}

impl Graph {
    /// How many places it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.places.len()
    }

    /// Whether it has no places.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// The place of index `n`, from 0, `None` past the last.
    #[must_use]
    pub fn place(&self, n: usize) -> Option<Place> {
        if n < self.places.len() {
            u32::try_from(n).ok().map(Place)
        } else {
            None
        }
    }

    /// The point of `place`.
    #[must_use]
    pub fn point(&self, place: Place) -> Option<Vec3> {
        self.places.get(place.index()).copied()
    }

    /// Whether the player's origin on the move from the place at `from` to the one at `to` meets
    /// the box `reach` (BOT-2.21) on `ways` of the ways of it: along each way's legs, for a leap or
    /// a ride, else straight across and then up or down. A teleporter's move goes through no space
    /// between its places.
    fn move_meets(&self, from: u32, to: u32, reach: Bounds, ways: Ways) -> bool {
        if let Some(each) = self.legs.get(&(from, to)) {
            let meets = |legs: &Vec<Vec3>| {
                legs.windows(2).any(|leg| match leg {
                    [a, b] => line_meets_box(*a, *b, reach),
                    _ => false,
                })
            };
            return match ways {
                Ways::Any => each.iter().any(meets),
                Ways::Every => each.iter().all(meets),
            };
        }
        if self.sent.contains_key(&(from, to)) {
            return false;
        }
        self.point(Place(from))
            .zip(self.point(Place(to)))
            .is_some_and(|(a, b)| move_meets_box(a, b, reach))
    }

    /// The places a player moves to from `place` in one move, in the order the search found
    /// them; none for a place past the last.
    pub fn moves_from(&self, place: Place) -> impl Iterator<Item = Place> + '_ {
        self.moves
            .get(place.index())
            .into_iter()
            .flatten()
            .map(|&(to, _)| Place(to))
    }

    /// Where a player that goes from the place at `from` to the one at `to` comes to the
    /// teleporter that sends it there; `None` when it goes there itself (BOT-4.12).
    #[must_use]
    pub fn sent(&self, from: Vec3, to: Vec3) -> Option<Vec3> {
        let (Place(from), Place(to)) = (self.nearest(from)?, self.nearest(to)?);
        self.sent.get(&(from, to)).copied()
    }

    /// Whether `place` hurts a player standing there: its feet in slime or lava (BOT-2.4).
    #[must_use]
    pub fn hurts(&self, place: Place) -> bool {
        self.hurting.contains(&place.0)
    }

    /// The place nearest `at` (BOT-2.2): among those over the squares around it, else among
    /// all; a height apart counts twice, so a floor above or below is farther than one beside.
    #[must_use]
    pub fn nearest(&self, at: Vec3) -> Option<Place> {
        self.nearest_not_in(at, &Avoid::default())
    }

    /// The nearest place `avoid` does not keep routes out of, as [`Graph::nearest`] weighs them
    /// (BOT-2.7).
    #[must_use]
    pub fn nearest_not_in(&self, at: Vec3, avoid: &Avoid) -> Option<Place> {
        self.nearest_where(at, |place| !avoid.keeps_out(place))
    }

    /// As [`Graph::nearest_not_in`], and none that a thing takes up (BOT-2.15).
    #[must_use]
    pub fn nearest_free(&self, at: Vec3, avoid: &Avoid) -> Option<Place> {
        self.nearest_where(at, |place| {
            !avoid.keeps_out(place) && !avoid.taken.contains(&place)
        })
    }

    /// The nearest place `keep` keeps, as [`Graph::nearest`] weighs them.
    fn nearest_where(&self, at: Vec3, keep: impl Fn(Place) -> bool) -> Option<Place> {
        let weighed = |n: u32| {
            if !keep(Place(n)) {
                return None;
            }
            let point = self.places.get(usize::try_from(n).ok()?)?;
            Some((weighed_distance(*point, at), n))
        };
        let [x, y] = bucket(at);
        let mut best: Option<(f32, u32)> = None;
        for bx in x.saturating_sub(1)..=x.saturating_add(1) {
            for by in y.saturating_sub(1)..=y.saturating_add(1) {
                for &n in self.buckets.get(&[bx, by]).into_iter().flatten() {
                    best = nearer(best, weighed(n));
                }
            }
        }
        if best.is_none() {
            for n in 0..u32::try_from(self.places.len()).unwrap_or(u32::MAX) {
                best = nearer(best, weighed(n));
            }
        }
        best.map(|(_, n)| Place(n))
    }

    /// The length of the move from place `from` to place `to`, 0 when there is none.
    fn move_length(&self, from: u32, to: u32) -> f32 {
        self.moves
            .get(Place(from).index())
            .into_iter()
            .flatten()
            .find(|&&(next, _)| next == to)
            .map_or(0.0, |&(_, length)| length)
    }

    /// The places whose points `keep` keeps, nearest `at` first as [`Graph::nearest`] weighs
    /// them (BOT-2.2), then by index.
    #[must_use]
    pub fn nearest_kept(&self, at: Vec3, mut keep: impl FnMut(Vec3) -> bool) -> Vec<Place> {
        let mut kept: Vec<(f32, u32)> = (0..u32::try_from(self.places.len()).unwrap_or(u32::MAX))
            .filter_map(|n| {
                let point = *self.places.get(usize::try_from(n).ok()?)?;
                keep(point).then(|| (weighed_distance(point, at), n))
            })
            .collect();
        kept.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        kept.into_iter().map(|(_, n)| Place(n)).collect()
    }

    /// The brush models of the doors and trains that bear a player somewhere (BOT-2.7), one as
    /// often as it does.
    pub fn bearers(&self) -> impl Iterator<Item = usize> {
        self.borne.values().flatten().map(|bearer| bearer.model)
    }

    /// The places whose door or train is away (BOT-2.7): none of those that bear a player there
    /// is where it does, or on its way back there by itself, by `now`, which gives where the
    /// entity of a brush model is now, `None` when there is none.
    #[must_use]
    pub fn away(&self, now: impl Fn(usize) -> Option<Mover>) -> Avoid {
        let there = |bearer: &Bearer| {
            now(bearer.model).is_some_and(|mover| bearer.bears(mover) || bearer.comes(mover))
        };
        Avoid {
            places: self
                .borne
                .iter()
                .filter(|(_, bearers)| !bearers.iter().any(there))
                .map(|(&n, _)| Place(n))
                .collect(),
            ..Avoid::default()
        }
    }

    /// The doors a player does not walk through, where `now` has each (BOT-2.21), each with the
    /// moves that take the player's box more than [`THROUGH_DEPTH`] into its box, and where the
    /// triggers that `stands` keeps open it. `now` gives where the entity of a door's brush model
    /// is and how it moves, by the model and the box it has where it rests, `None` when it is gone
    /// or not solid; one that clears the way keeps no move out ([`Mover::clears`]). A shootable
    /// trigger has `modelindex` 0 (`InitTrigger`), so only its box names it: [`Linked::Box`], where
    /// it rests. `stands` says how many triggers linked at a box are there and set off when
    /// touched: a trigger stands while as many do as the map has at its box.
    /// The doors come nearest `near` first, so the [`MOST_SHUT`] that a route opens are those
    /// nearest the walker.
    #[must_use]
    pub fn shut(
        &self,
        now: impl Fn(Linked) -> Option<Mover>,
        stands: impl Fn(Bounds) -> usize,
        near: Vec3,
    ) -> Shut {
        let mut doors: Vec<(f32, ShutDoor)> = Vec::new();
        for gate in &self.gates {
            let Some(mover) = now(gate.linked()) else {
                continue;
            };
            if mover.clears(gate.rest) {
                continue;
            }
            let drawn = gate.drawn.moved(mover.origin);
            let through = Vec3::new(super::FIRED_ACROSS, super::FIRED_ACROSS, THROUGH_DEPTH);
            let reach = Bounds::new(
                drawn.mins() - Vec3::new(HALF, HALF, HEAD) + through,
                drawn.maxs() + Vec3::new(HALF, HALF, FEET) - through,
            );
            let moves: HashSet<(Place, Place)> = gate
                .moves
                .iter()
                .filter(|&&(from, to)| self.move_meets(from, to, reach, Ways::Any))
                .map(|&(from, to)| (Place(from), Place(to)))
                .collect();
            if moves.is_empty() {
                continue;
            }
            let mut door = ShutDoor {
                moves,
                kept: gate.kept.clone(),
                ..ShutDoor::default()
            };
            for trigger in gate.triggers.iter().filter(|t| stands(t.bounds) >= t.twins) {
                door.fired_at.extend(&trigger.at);
                door.fired_on.extend(&trigger.on);
                door.fired_into.extend(&trigger.into);
            }
            doors.push(((drawn.centre() - near).length(), door));
        }
        doors.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        Shut {
            doors: doors.into_iter().map(|(_, door)| door).collect(),
        }
    }

    /// The places whose points are over the squares of [`BUCKET`] that `bounds` spans across, at
    /// any height.
    fn places_over(&self, bounds: Bounds) -> impl Iterator<Item = u32> + '_ {
        let ([x0, y0], [x1, y1]) = (bucket(bounds.mins()), bucket(bounds.maxs()));
        (x0..=x1)
            .flat_map(move |x| (y0..=y1).map(move |y| [x, y]))
            .filter_map(|square| self.buckets.get(&square))
            .flatten()
            .copied()
    }

    /// The places `keep` keeps by their points, in no order of nearness.
    pub fn places_where(&self, mut keep: impl FnMut(Vec3) -> bool) -> impl Iterator<Item = Place> {
        (0..)
            .zip(&self.places)
            .filter_map(move |(n, &point)| keep(point).then_some(Place(n)))
    }

    /// The brush model of the plat on its way back to the place nearest `at`, when none that
    /// bears a player there is where it does (BOT-4.9), by `now` as [`Graph::away`] has it.
    #[must_use]
    pub fn coming(&self, at: Vec3, now: impl Fn(usize) -> Option<Mover>) -> Option<usize> {
        let Place(place) = self.nearest(at)?;
        let mut comes = None;
        for bearer in self.borne.get(&place)? {
            let Some(mover) = now(bearer.model) else {
                continue;
            };
            if bearer.bears(mover) {
                return None;
            }
            if bearer.comes(mover) {
                comes = Some(bearer.model);
            }
        }
        comes
    }

    /// The shortest route from `from` to each of `to` (BOT-2.3) that keeps out of `avoid`, `None`
    /// for one not reached: one search, which ends once every place of `to` is reached.
    #[must_use]
    pub fn routes(&self, from: Place, to: &[Place], avoid: &Avoid) -> Vec<Option<Route>> {
        self.search(from, to, avoid, Wading::Through)
    }

    /// The shortest route from `from` to `to` that keeps out of `avoid` (BOT-2.3, AGPLAY-4.21),
    /// wading as `wading` lets it (AGPLAY-4.11).
    #[must_use]
    pub fn route_avoiding(
        &self,
        from: Place,
        to: Place,
        avoid: &Avoid,
        wading: Wading,
    ) -> Option<Route> {
        self.search(from, &[to], avoid, wading)
            .into_iter()
            .next()
            .flatten()
    }

    /// The moves that pass through the box `bounds` heading the way of `heading`, a
    /// move whose direction makes less than a right angle with it (AGPLAY-4.21): every way
    /// through where a walk was stuck going that way, and none back from it.
    #[must_use]
    pub fn moves_through(&self, bounds: Bounds, heading: Vec3) -> Vec<(Place, Place)> {
        let mut through = Vec::new();
        for (from, (&a, moves)) in self.places.iter().zip(&self.moves).enumerate() {
            let Ok(from) = u32::try_from(from) else {
                continue;
            };
            for &(to, _) in moves {
                let Some(&b) = self.places.get(usize::try_from(to).unwrap_or(usize::MAX)) else {
                    continue;
                };
                if (b - a).dot(heading) > 0.0 && line_meets_box(a, b, bounds) {
                    through.push((Place(from), Place(to)));
                }
            }
        }
        through
    }

    /// The shortest routes from `from` to each of `to`, keeping out of `avoid`, wading as
    /// `wading` lets them.
    fn search(
        &self,
        from: Place,
        to: &[Place],
        avoid: &Avoid,
        wading: Wading,
    ) -> Vec<Option<Route>> {
        if to.is_empty() {
            return Vec::new();
        }
        let mut labels = Labels::new(self.places.len());
        let mut left: Vec<Place> = to.to_vec();
        let mut reached: HashMap<u32, State> = HashMap::new();
        let mut heap = BinaryHeap::new();
        let start = (from.0, avoid.opened(None, from.0, 0));
        if labels.improve(start, 0.0, None) {
            heap.push(Reverse((0.0_f32.to_bits(), start)));
        }
        while let Some(Reverse((bits, state))) = heap.pop() {
            let so_far = f32::from_bits(bits);
            if so_far > labels.best(state) || labels.dominated(state, so_far) {
                continue;
            }
            let (n, opened) = state;
            if left.iter().any(|place| place.0 == n) {
                reached.entry(n).or_insert(state);
                left.retain(|place| place.0 != n);
                if left.is_empty() {
                    break;
                }
            }
            let here = usize::try_from(n).unwrap_or(usize::MAX);
            for &(next, length) in self.moves.get(here).into_iter().flatten() {
                if !avoid.allows(Place(n), Place(next))
                    || !avoid.opens_way(Place(n), Place(next), opened)
                {
                    continue;
                }
                match wading {
                    Wading::Dry
                        if self.hurting.contains(&next) || self.over_hurt.contains(&(n, next)) =>
                    {
                        continue;
                    }
                    Wading::Dry | Wading::Through => {}
                }
                let weight = if avoid.taken.contains(&Place(next)) {
                    TAKEN_WEIGHT
                } else {
                    1.0
                };
                let further = so_far + length * weight;
                let there = (next, avoid.opened(Some(n), next, opened));
                if labels.improve(there, further, Some(state)) {
                    // A non-negative float's bits order as it does.
                    heap.push(Reverse((further.to_bits(), there)));
                }
            }
        }
        to.iter()
            .map(|&place| {
                let mut state = *reached.get(&place.0)?;
                let mut length = 0.0;
                let mut points = vec![*self.places.get(place.index())?];
                let mut fires = Vec::new();
                // The doors the moves after, back to the end, go into.
                let mut needed = 0;
                while let Some(before) = labels.came(state) {
                    let at = *points.last()?;
                    points.push(*self.places.get(usize::try_from(before.0).ok()?)?);
                    needed |= avoid
                        .gated
                        .get(&(Place(before.0), Place(state.0)))
                        .copied()
                        .unwrap_or(0);
                    // The move opened a door that the route goes into later.
                    if state.1 & !before.1 & needed != 0 {
                        fires.push(at);
                        fires.extend(points.last());
                    }
                    // The move's own length, whatever `avoid` counted it as.
                    length += self.move_length(before.0, state.0);
                    state = before;
                }
                // The start opened doors of its own: the walker comes right to it too.
                if state.1 & needed != 0 {
                    fires.extend(points.last());
                }
                points.reverse();
                Some(Route {
                    points,
                    length,
                    fires,
                })
            })
            .collect()
    }

    /// The points from `from` to the first place `there` takes, over the fewest moves that `keep`
    /// keeps, each from one point to another, and none to a place that hurts (BOT-4.8); `None`
    /// when they lead to none.
    #[must_use]
    pub fn way_over(
        &self,
        from: Place,
        keep: impl Fn(Vec3, Vec3) -> bool,
        there: impl Fn(Vec3) -> bool,
    ) -> Option<Vec<Vec3>> {
        let mut came: HashMap<Place, Place> = HashMap::new();
        let mut open = VecDeque::from([from]);
        while let Some(place) = open.pop_front() {
            let at = self.point(place)?;
            if there(at) {
                let mut points = vec![at];
                let mut here = place;
                while here != from {
                    here = *came.get(&here)?;
                    points.push(self.point(here)?);
                }
                points.reverse();
                return Some(points);
            }
            for &(next, _) in self.moves.get(place.index()).into_iter().flatten() {
                let next = Place(next);
                if next != from
                    && !came.contains_key(&next)
                    && !self.hurts(next)
                    && self.point(next).is_some_and(|to| keep(at, to))
                {
                    came.insert(next, place);
                    open.push_back(next);
                }
            }
        }
        None
    }

    /// The shortest route from `from` to `to` (BOT-2.3).
    #[must_use]
    pub fn route(&self, from: Place, to: Place) -> Option<Route> {
        self.route_avoiding(from, to, &Avoid::default(), Wading::Through)
    }

    /// The place of `at`'s cell, added when it has none.
    fn place_of(&mut self, cells: &mut HashMap<Cell, u32>, at: Vec3) -> Option<u32> {
        if let Some(&n) = cells.get(&cell(at)) {
            return Some(n);
        }
        let n = u32::try_from(self.places.len()).ok()?;
        cells.insert(cell(at), n);
        self.places.push(at);
        self.moves.push(Vec::new());
        self.buckets.entry(bucket(at)).or_default().push(n);
        Some(n)
    }
}

/// The square of how far `point` is from `at`, a height apart counting `HEIGHT_WEIGHT` times
/// (BOT-2.2).
fn weighed_distance(point: Vec3, at: Vec3) -> f32 {
    let [dx, dy, dz] = [
        point.x() - at.x(),
        point.y() - at.y(),
        (point.z() - at.z()) * HEIGHT_WEIGHT,
    ];
    dx * dx + dy * dy + dz * dz
}

/// The nearer of two weighed places.
fn nearer(best: Option<(f32, u32)>, next: Option<(f32, u32)>) -> Option<(f32, u32)> {
    match (best, next) {
        (Some(b), Some(n)) if n.0 < b.0 => Some(n),
        (None, next) => next,
        (best, _) => best,
    }
}

impl Ground<'_> {
    /// Where a player spawns: each `info_player_start`, `info_player_coop` and
    /// `info_player_deathmatch` the game keeps, in the lump's order.
    #[must_use]
    pub fn spawns(&self) -> &[Vec3] {
        &self.spawns
    }

    /// The graph of every place reached from each of `starts` (BOT-2.4), a place a cell
    /// whatever has been opened there, and a move from one to another wherever a player makes
    /// it in some state, a place searched with all that any way to it opened; `None` when a
    /// search passes `super::MOST_PLACES`.
    #[must_use]
    pub fn graph(&self, starts: &[Vec3]) -> Option<Graph> {
        let mut graph = Graph::default();
        let mut cells: HashMap<Cell, u32> = HashMap::new();
        let mut drops: HashSet<u32> = HashSet::new();
        let mut floored: HashSet<u32> = HashSet::new();
        let mut crossed = super::Crossings::default();
        let mut paths = super::Paths::default();
        // The states each place is reached in, which say what stands in the way of a walk up to
        // a trigger there.
        let mut states: HashMap<u32, Vec<super::Held>> = HashMap::new();
        let mut hurt = HurtIndex::default();
        let mut fell: HashMap<(super::Held, [u32; 3]), bool> = HashMap::new();
        let mut leaps = Leaps::default();
        for &start in starts {
            // A start a search already reached adds nothing: what it reaches was searched. The
            // places are a pace apart from the first start, so one within a pace across and a
            // step up or down of where another lands is where it stands.
            let held = super::Held::default();
            let landed = self.fall(held, self.on_lattice(held, start)).at;
            let reached = graph.nearest(landed).and_then(|place| graph.point(place));
            if reached.is_some_and(|point| {
                let [x, y, z] = (point - landed).get();
                x.abs() <= PACE && y.abs() <= PACE && z.abs() <= CLIMB
            }) {
                continue;
            }
            let explored = self.explore(start, Search::Merged)?;
            let mut ids = Vec::with_capacity(explored.nodes.len());
            for &((_, held), at) in &explored.nodes {
                let n = graph.place_of(&mut cells, at)?;
                let held_here = states.entry(n).or_default();
                if !held_here.contains(&held) {
                    held_here.push(held);
                }
                if self.hurts(at) && graph.hurting.insert(n) {
                    hurt.add(at);
                }
                match self.bearers(held, at) {
                    None => {
                        floored.insert(n);
                    }
                    Some(bearers) if bearers.is_empty() => {}
                    Some(bearers) => {
                        let borne = graph.borne.entry(n).or_default();
                        for bearer in bearers {
                            if !borne.contains(&bearer) {
                                borne.push(bearer);
                            }
                        }
                    }
                }
                if self.at_a_drop(held, at) {
                    drops.insert(n);
                }
                ids.push(n);
            }
            for &(to, from) in &explored.moves {
                let (to_node, from_node) = (to, from);
                let leapt = explored.leapt.contains(&(to, from));
                let walked = explored.walked.contains(&(to, from));
                let sent = explored.sent.get(&(to, from));
                let passed = explored
                    .crossed
                    .get((to, from))
                    .cloned()
                    .unwrap_or_default();
                let held = usize::try_from(from)
                    .ok()
                    .and_then(|from| explored.nodes.get(from))
                    .map_or(held, |&((_, held), _)| held);
                let (Some(&to), Some(&from)) = (
                    ids.get(usize::try_from(to).ok()?),
                    ids.get(usize::try_from(from).ok()?),
                ) else {
                    continue;
                };
                if to == from {
                    continue;
                }
                crossed.add((from, to), &passed);
                match explored.paths.get((to_node, from_node)) {
                    Some(ways) => {
                        for legs in ways {
                            paths.add((from, to), legs.clone());
                        }
                    }
                    None => paths.add((from, to), Vec::new()),
                }
                let (Some(a), Some(b)) = (
                    graph.places.get(usize::try_from(from).ok()?),
                    graph.places.get(usize::try_from(to).ok()?),
                ) else {
                    continue;
                };
                // A move some landing makes on foot is walked whatever another leaps.
                let made = if walked { Made::OnFoot } else { Made::Leapt };
                leaps.add((from, to), (*a, *b), held, made);
                let Some(out) = graph.moves.get_mut(usize::try_from(from).ok()?) else {
                    continue;
                };
                if out.iter().any(|&(next, _)| next == to) {
                    continue;
                }
                let mut length = (*a - *b).length();
                if graph.hurting.contains(&to) {
                    length *= HURT_WEIGHT;
                }
                if leapt && !walked {
                    length *= if self.scrapes(held, *a, *b) {
                        SCRAPE_WEIGHT
                    } else {
                        LEAP_WEIGHT
                    };
                }
                out.push((to, length));
                if let Some(&entry) = sent {
                    graph.sent.insert((from, to), entry);
                }
            }
        }
        graph.over_hurt = leaps.over_hurt(|held, ends| {
            self.leaps_over_hurt(held, ends, &hurt.under(ends.0, ends.1), &mut fell)
        });
        graph.borne.retain(|n, _| !floored.contains(n));
        let brinks: HashSet<u32> = (0..u32::try_from(graph.moves.len()).ok()?)
            .zip(&graph.moves)
            .filter(|(n, out)| {
                !graph.hurting.contains(n)
                    && out.iter().any(|(next, _)| graph.hurting.contains(next))
            })
            .map(|(n, _)| n)
            .chain(drops)
            .collect();
        for out in &mut graph.moves {
            for (next, length) in out.iter_mut() {
                if brinks.contains(next) {
                    *length *= BRINK_WEIGHT;
                }
            }
        }
        graph.legs = paths.every;
        graph.gates = self.gates(&graph, &crossed, &states);
        Some(graph)
    }

    /// How many triggers stand in for the one with the box `bounds` (BOT-2.21): a running game
    /// finds a trigger within `TRIGGER_SLACK` of its box, so each that near is one.
    pub(super) fn twins(&self, bounds: Bounds) -> usize {
        let near = |a: Vec3, b: Vec3| {
            (a - b)
                .get()
                .iter()
                .all(|side| side.abs() <= qs_sim::Body::TRIGGER_SLACK)
        };
        self.trigger_boxes
            .iter()
            .filter(|b| near(b.mins(), bounds.mins()) && near(b.maxs(), bounds.maxs()))
            .count()
    }

    /// The doors of `graph` that a player does not walk through (BOT-2.21), with the moves that
    /// pass where each may stand, where it is drawn and where it opens to, and the places and
    /// moves near it, `crossed` among them, at which a player opens it.
    fn gates(
        &self,
        graph: &Graph,
        crossed: &super::Crossings,
        states: &HashMap<u32, Vec<super::Held>>,
    ) -> Vec<Gate> {
        let across = |a: Vec3, b: Vec3| (b - a).with_z(0.0).length();
        let point = |n: u32| graph.point(Place(n));
        // A teleporter's move goes through no space between its places.
        let line = |from: u32, to: u32| {
            point(from)
                .zip(point(to))
                .filter(|_| !graph.sent.contains_key(&(from, to)))
        };
        // How far across the box of the move goes from its start.
        let spread = |from: u32, to: u32| match graph.legs.get(&(from, to)) {
            Some(ways) => ways
                .iter()
                .flatten()
                .filter_map(|&b| Some(across(point(from)?, b)))
                .fold(0.0_f32, f32::max),
            None => line(from, to).map_or(0.0, |(a, b)| across(a, b)),
        };
        let mut long = Vec::new();
        for (from, moves) in (0..).zip(&graph.moves) {
            for &(to, _) in moves {
                if spread(from, to) > MOVE_NEAR {
                    long.push((from, to));
                }
            }
        }
        let mut gates: Vec<Gate> = Vec::new();
        for door in self
            .doors
            .iter()
            .filter(|door| door.through == Through::Shut)
        {
            // The box in the model's own coordinates, which the door's origin moves: where it
            // rests, its `origin` key and how far it starts from there.
            let Some(drawn) = Volume::of_model(self.bsp, door.model) else {
                continue;
            };
            let rest = self.placed(door.model) + door.from;
            let at = drawn.bounds.moved(rest);
            let stands = match door.open {
                Open::By(by) => at.joined(at.moved(by)),
                Open::Gone => at,
                // Where it stands does not show whether it is open.
                Open::Turns => continue,
            };
            let reach = Bounds::new(
                stands.mins() - Vec3::new(HALF, HALF, HEAD),
                stands.maxs() + Vec3::new(HALF, HALF, FEET),
            );
            let n = match gates.iter().position(|gate| gate.model == door.model) {
                Some(n) => n,
                None => {
                    gates.push(Gate {
                        model: door.model,
                        found: if self.boxed.contains(&door.model) {
                            Found::Box
                        } else {
                            Found::Model
                        },
                        drawn: drawn.bounds,
                        rest,
                        moves: Vec::new(),
                        triggers: Vec::new(),
                        kept: Vec::new(),
                    });
                    gates.len().saturating_sub(1)
                }
            };
            let Some(gate) = gates.get_mut(n) else {
                continue;
            };
            let short = graph.places_over(reach.grown(Vec3::new(MOVE_NEAR, MOVE_NEAR, 0.0)));
            let moves_near = short.flat_map(|from| {
                graph
                    .moves
                    .get(usize::try_from(from).unwrap_or(usize::MAX))
                    .into_iter()
                    .flatten()
                    .map(move |&(to, _)| (from, to))
            });
            for (from, to) in moves_near.chain(long.iter().copied()) {
                if graph.move_meets(from, to, reach, Ways::Any) {
                    gate.moves.push((from, to));
                }
            }
            let near = reach.grown(Vec3::splat(FIRED_NEAR));
            gate.kept.extend(
                graph
                    .places_over(near)
                    .filter(|&at| point(at).is_some_and(|p| near.holds(p))),
            );
            let Some(opener) = door.opener else {
                continue;
            };
            for (n, firing) in self.firings.iter().enumerate() {
                let Where::Inside(volume) = firing.at else {
                    continue;
                };
                // A route cannot tell which way a walker faces as it comes through a trigger
                // that only one way sets off.
                if firing.touch == super::Touch::Facing {
                    continue;
                }
                if !firing.now.has(opener) || !volume.bounds.touches(near) {
                    continue;
                }
                // A door entered twice adds to the triggers the first entry found.
                let index = match gate.triggers.iter().position(|t| t.bounds == volume.bounds) {
                    Some(index) => index,
                    None => {
                        let twins = self.twins(volume.bounds);
                        gate.triggers.push(GateTrigger {
                            bounds: volume.bounds,
                            at: HashSet::new(),
                            on: HashSet::new(),
                            into: HashSet::new(),
                            twins: twins.max(1),
                        });
                        gate.triggers.len().saturating_sub(1)
                    }
                };
                let Some(trigger) = gate.triggers.get_mut(index) else {
                    continue;
                };
                self.touches_into(graph, volume, near, states, trigger);
                // A walker comes within FIRED_ACROSS of the places of a move that sets a trigger
                // off, so its box surely passes only so far into the trigger.
                let slack = HALF - super::FIRED_ACROSS;
                let sure = Bounds::new(
                    volume.bounds.mins() - Vec3::new(slack, slack, HEAD),
                    volume.bounds.maxs() + Vec3::new(slack, slack, FEET),
                );
                for (&(from, to), passed) in &crossed.every {
                    let close = [from, to]
                        .into_iter()
                        .any(|n| point(n).is_some_and(|p| near.holds(p)));
                    if close && passed.passes(n) && graph.move_meets(from, to, sure, Ways::Every) {
                        trigger.on.insert((from, to));
                    }
                }
            }
        }
        for gate in &mut gates {
            gate.moves.sort_unstable();
            gate.moves.dedup();
            gate.kept.sort_unstable();
            gate.kept.dedup();
        }
        gates
    }

    /// The places near a door, within `near`, where a player touches the trigger of `volume`,
    /// added to `trigger` (BOT-2.21). A place counts the trigger only where its box touches it. A
    /// place that walks up to it, in any state it is reached in, counts it on its moves that come
    /// within the touch gap of it on their way, as a walker making one comes up against it. One
    /// that goes alongside or away never touches it.
    fn touches_into(
        &self,
        graph: &Graph,
        volume: Volume,
        near: Bounds,
        states: &HashMap<u32, Vec<super::Held>>,
        trigger: &mut GateTrigger,
    ) {
        let around = graph.places_over(volume.walked_up_from());
        // A walk-up's move counts the trigger when a walker that comes within FIRED_ACROSS of its
        // places comes within the touch gap of it.
        let across = super::TOUCH_GAP - super::FIRED_ACROSS;
        let gap = Vec3::new(across, across, super::TOUCH_GAP);
        for at in around {
            let Some(p) = graph.point(Place(at)).filter(|&p| near.holds(p)) else {
                continue;
            };
            let approach = states
                .get(&at)
                .into_iter()
                .flatten()
                .filter_map(|&held| self.approach(held, volume, p))
                .min();
            // A walker comes within FIRED_ACROSS of a place where its route sets a trigger off.
            // So the place counts the trigger as touched only where every point so near does.
            let sure = volume.reaches_across(p, HALF - super::FIRED_ACROSS);
            match approach {
                None => {}
                Some(super::Approach::Inside) if sure => {
                    trigger.at.insert(at);
                }
                Some(edge @ (super::Approach::Inside | super::Approach::WalkUp)) => {
                    let moves = graph.moves.get(Place(at).index());
                    for &(to, _) in moves.into_iter().flatten() {
                        // A teleporter's move goes through no space between its places.
                        let comes = !graph.sent.contains_key(&(at, to))
                            && graph.point(Place(to)).is_some_and(|b| match edge {
                                // At the trigger's edge, a walker may stop short of touching
                                // it: the place counts it on the moves to a place that does.
                                super::Approach::Inside => {
                                    volume.touched(b, 0.0)
                                        && volume.reaches_across(b, HALF - super::FIRED_ACROSS)
                                }
                                super::Approach::WalkUp => volume.swept(p, b, gap),
                            });
                        if comes {
                            trigger.into.insert((at, to));
                        }
                    }
                }
            }
        }
    }

    /// The shortest way a player at `from` goes to `to` (BOT-2.3): the route along the graph
    /// reached from `from` to its place nearest `to`; `None` when none leads there.
    #[must_use]
    pub fn path(&self, from: Vec3, to: Vec3) -> Option<Route> {
        let graph = self.graph(&[from])?;
        let start = graph.nearest(from)?;
        let end = graph.nearest(to)?;
        graph.route(start, end)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap or index is a failed test"
    )]

    use std::collections::HashSet;

    use super::super::Held;
    use super::{
        Avoid, Bearer, Found, Gate, GateTrigger, Graph, Labels, Leaps, MOST_LABELS, MOST_SHUT,
        Made, Mover, Place, Shut, ShutDoor, Stays, Wading, Ways, bucket, nearer,
    };
    use qs_units::{Bounds, Vec3};

    /// A graph of `points` and one way `moves`, each its length.
    fn graph(points: &[Vec3], moves: &[(u32, u32)]) -> Graph {
        let mut graph = Graph::default();
        for (n, &at) in points.iter().enumerate() {
            graph.places.push(at);
            graph.moves.push(Vec::new());
            graph
                .buckets
                .entry(bucket(at))
                .or_default()
                .push(u32::try_from(n).unwrap());
        }
        for &(from, to) in moves {
            let length = (graph.places[usize::try_from(from).unwrap()]
                - graph.places[usize::try_from(to).unwrap()])
            .length();
            graph.moves[usize::try_from(from).unwrap()].push((to, length));
        }
        graph
    }

    // spec BOT-2.15, BOT-2.3: a thing in the way weighs on which route is taken, not on its length
    #[test]
    fn a_thing_in_the_way_adds_nothing_to_a_routes_length() {
        let points = [
            Vec3::ZERO,
            Vec3::new(16.0, 0.0, 0.0),
            Vec3::new(32.0, 0.0, 0.0),
        ];
        let graph = graph(&points, &[(0, 1), (1, 2)]);
        let avoid = Avoid::default().and_taken([Place(1)]);
        let route = graph
            .route_avoiding(Place(0), Place(2), &avoid, Wading::Through)
            .unwrap();
        assert_eq!(route.length(), 32.0);
    }

    // spec BOT-2.4: the moves from a place are the places a player goes to from it in one move,
    // one way only
    #[test]
    fn the_moves_from_a_place_are_its_one_way_moves() {
        let points = [
            Vec3::ZERO,
            Vec3::new(16.0, 0.0, 0.0),
            Vec3::new(32.0, 0.0, 0.0),
        ];
        let graph = graph(&points, &[(0, 1), (0, 2), (1, 2)]);
        assert_eq!(
            graph.moves_from(Place(0)).collect::<Vec<_>>(),
            [Place(1), Place(2)]
        );
        assert_eq!(graph.moves_from(Place(1)).collect::<Vec<_>>(), [Place(2)]);
        assert_eq!(graph.moves_from(Place(2)).count(), 0);
        assert_eq!(graph.moves_from(Place(9)).count(), 0);
    }

    // spec BOT-2.4: a move's length is the straight distance; a point's square is 64 across
    #[test]
    fn lengths_and_squares() {
        assert_eq!(
            (Vec3::new(1.0, 2.0, 3.0) - Vec3::new(4.0, 6.0, 15.0)).length(),
            13.0
        );
        assert_eq!(bucket(Vec3::new(0.0, 63.9, 0.0)), [0, 0]);
        assert_eq!(bucket(Vec3::new(64.0, -0.1, 0.0)), [1, -1]);
        assert_eq!(bucket(Vec3::new(-130.0, 200.0, 0.0)), [-3, 3]);
    }

    // spec BOT-2.2, AGPLAY-4.9: the places kept, nearest first, a height counting twice, the
    // first of two as near first
    #[test]
    fn the_places_kept_nearest_first() {
        let g = graph(
            &[
                Vec3::new(30.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 20.0),
                Vec3::new(-30.0, 0.0, 0.0),
                Vec3::new(500.0, 0.0, 0.0),
            ],
            &[],
        );
        let kept = g.nearest_kept(Vec3::new(0.0, 0.0, 0.0), |point| point.x() < 100.0);
        assert_eq!(kept, [Place(0), Place(2), Place(1)]);
        assert!(g.nearest_kept(Vec3::ZERO, |_| false).is_empty());
    }

    // spec BOT-2.2: the nearest place among the squares around a point, a height counting
    // twice; else the nearest of all; the first of two as near
    #[test]
    fn the_nearest_place() {
        let g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(40.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 30.0),
                Vec3::new(1000.0, 0.0, 0.0),
            ],
            &[],
        );
        assert_eq!(g.nearest(Vec3::new(25.0, 0.0, 0.0)), Some(Place(1)));
        // 30 away along the floor beats 20 up, which counts as 40.
        let floors = graph(&[Vec3::new(30.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 20.0)], &[]);
        assert_eq!(floors.nearest(Vec3::new(0.0, 0.0, 0.0)), Some(Place(0)));
        assert_eq!(g.nearest(Vec3::new(0.0, 0.0, 26.0)), Some(Place(2)));
        assert_eq!(
            g.nearest(Vec3::new(900.0, 0.0, 0.0)),
            Some(Place(3)),
            "the square around it"
        );
        assert_eq!(
            g.nearest(Vec3::new(600.0, 0.0, 0.0)),
            Some(Place(3)),
            "no square near: of all"
        );
        assert_eq!(
            g.nearest(Vec3::new(20.0, 0.0, 0.0)),
            Some(Place(0)),
            "as near: the first"
        );
        assert_eq!(nearer(Some((1.0, 0)), Some((1.0, 1))), Some((1.0, 0)));
        assert_eq!(nearer(None, Some((1.0, 1))), Some((1.0, 1)));
        assert_eq!(nearer(Some((1.0, 0)), None), Some((1.0, 0)));
        assert_eq!(Graph::default().nearest(Vec3::ZERO), None);
        assert!(Graph::default().is_empty());
        assert!(!g.is_empty());
        assert_eq!(g.len(), 4);
        assert_eq!(g.place(3), Some(Place(3)));
        assert_eq!(g.place(4), None);
        assert_eq!(g.point(Place(1)), Some(Vec3::new(40.0, 0.0, 0.0)));
    }

    // spec BOT-2.3: the shortest route by length, not by moves; none against a move's way; one
    // search answers every place sought; of two as short, the one found first
    // spec AGPLAY-4.21: a route makes none of the moves to avoid, going round where the graph
    // allows, and is none where it does not
    #[test]
    fn a_route_goes_round_the_moves_avoided() {
        let g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 100.0),
            ],
            &[(0, 1), (1, 2), (0, 3), (3, 2)],
        );
        let round = g
            .route_avoiding(
                Place(0),
                Place(2),
                &Avoid::default().and_moves([(Place(1), Place(2))]),
                Wading::Through,
            )
            .unwrap();
        assert_eq!(
            round.points(),
            [
                Vec3::ZERO,
                Vec3::new(10.0, 0.0, 100.0),
                Vec3::new(20.0, 0.0, 0.0)
            ]
        );
        assert_eq!(
            g.route_avoiding(
                Place(0),
                Place(2),
                &Avoid::default().and_moves([(Place(2), Place(1))]),
                Wading::Through
            ),
            g.route(Place(0), Place(2)),
            "a move is avoided only in its own direction"
        );
        assert!(
            g.route_avoiding(
                Place(0),
                Place(2),
                &Avoid::default().and_moves([(Place(1), Place(2)), (Place(3), Place(2))]),
                Wading::Through
            )
            .is_none()
        );
    }

    // spec BOT-2.7: a place borne by a door or a train is gone to only while one that bears a
    // player there is within 8 of where it does, and is not left while none is
    #[test]
    fn a_place_whose_bridge_is_away_is_kept_out_of() {
        let mut g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
            ],
            &[(0, 1), (1, 2)],
        );
        let bearer = |model: usize, x: f32| Bearer {
            model,
            moved: Vec3::new(x, 0.0, 0.0),
            stays: Stays::Open,
        };
        g.borne.insert(1, vec![bearer(3, 0.0), bearer(4, 100.0)]);
        let goes = |from: u32, third: Option<f32>, fourth: Option<f32>| {
            let away = g.away(|model| {
                let x = if model == 3 { third } else { fourth };
                // What stays where it goes is away while it moves.
                x.map(|x| Mover {
                    origin: Vec3::new(x, 0.0, 0.0),
                    nextthink: 1.0,
                    velocity: Vec3::ZERO,
                })
            });
            g.route_avoiding(Place(from), Place(2), &away, Wading::Through)
                .is_some()
        };
        assert!(goes(0, Some(0.0), None));
        assert!(goes(0, Some(8.0), None));
        assert!(!goes(0, Some(8.5), None));
        assert!(goes(0, None, Some(100.0)), "the other bears it");
        assert!(!goes(0, None, None), "both gone");
        assert!(!goes(1, Some(50.0), Some(50.0)), "on it, on its way");
        assert!(goes(1, Some(0.0), Some(50.0)));
    }

    // spec BOT-2.7, BOT-4.9: a plat not at its bottom is away while it has no nextthink, as one not
    // yet fired, and not while it has one, for it comes back down by itself
    #[test]
    fn a_plat_on_its_way_back_is_not_away() {
        let mut g = graph(&[Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)], &[(0, 1)]);
        let bearer = Bearer {
            model: 3,
            moved: Vec3::new(0.0, 0.0, -128.0),
            stays: Stays::Returns,
        };
        g.borne.insert(1, vec![bearer]);
        let goes = |z: f32, nextthink: f32| {
            let away = g.away(|_| {
                Some(Mover {
                    origin: Vec3::new(0.0, 0.0, z),
                    nextthink,
                    velocity: Vec3::ZERO,
                })
            });
            g.route_avoiding(Place(0), Place(1), &away, Wading::Through)
                .is_some()
        };
        assert!(!goes(0.0, 0.0), "not yet fired");
        assert!(goes(0.0, 2.5), "waiting at its top");
        assert!(goes(-128.0, 0.0), "at its bottom");
        let coming = |x: f32, z: f32, nextthink: f32| {
            g.coming(Vec3::new(x, 0.0, 0.0), |_| {
                Some(Mover {
                    origin: Vec3::new(0.0, 0.0, z),
                    nextthink,
                    velocity: Vec3::ZERO,
                })
            })
        };
        assert_eq!(coming(10.0, 0.0, 2.5), Some(3));
        assert_eq!(coming(10.0, 0.0, 0.0), None, "not yet fired");
        assert_eq!(coming(10.0, -128.0, 1.0), None, "there, about to rise");
        assert_eq!(coming(0.0, 0.0, 2.5), None, "a place it does not bear");
    }

    // spec AGPLAY-4.11: a dry route makes no move into a place that hurts, going round where the
    // graph allows and none where it does not; one wading goes through it, the shorter way
    #[test]
    fn a_dry_route_keeps_out_of_what_hurts() {
        let mut g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 100.0),
            ],
            &[(0, 1), (1, 2), (0, 3), (3, 2)],
        );
        g.hurting.insert(1);
        let dry = g
            .route_avoiding(Place(0), Place(2), &Avoid::default(), Wading::Dry)
            .unwrap();
        assert_eq!(
            dry.points(),
            [
                Vec3::ZERO,
                Vec3::new(10.0, 0.0, 100.0),
                Vec3::new(20.0, 0.0, 0.0)
            ]
        );
        let wading = g
            .route_avoiding(Place(0), Place(2), &Avoid::default(), Wading::Through)
            .unwrap();
        assert_eq!(wading.points()[1], Vec3::new(10.0, 0.0, 0.0));
        g.hurting.insert(3);
        assert!(
            g.route_avoiding(Place(0), Place(2), &Avoid::default(), Wading::Dry)
                .is_none()
        );
        assert!(
            g.route_avoiding(Place(0), Place(1), &Avoid::default(), Wading::Dry)
                .is_none(),
            "a place that hurts is not gone to dry"
        );
    }

    // spec AGPLAY-4.21: the moves through a box stuck at are those whose line meets it the way
    // the walk was going, through it or ending in it, and none going back or passing by
    #[test]
    fn the_moves_through_a_box_go_its_way() {
        let g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(100.0, 0.0, 0.0),
                Vec3::new(0.0, 20.0, 0.0),
                Vec3::new(100.0, 20.0, 0.0),
                Vec3::new(0.0, 200.0, 0.0),
                Vec3::new(100.0, 200.0, 0.0),
                Vec3::new(0.0, 30.0, 0.0),
            ],
            &[(0, 1), (1, 0), (2, 3), (4, 5), (0, 6)],
        );
        let wall = ([40.0, -30.0, -10.0], [60.0, 30.0, 10.0]);
        let mut through = g.moves_through(
            Bounds::new(Vec3::from(wall.0), Vec3::from(wall.1)),
            Vec3::new(1.0, 0.0, 0.0),
        );
        through.sort();
        assert_eq!(through, [(Place(0), Place(1)), (Place(2), Place(3))]);
        let mut back = g.moves_through(
            Bounds::new(Vec3::from(wall.0), Vec3::from(wall.1)),
            Vec3::new(-1.0, 0.0, 0.0),
        );
        back.sort();
        assert_eq!(back, [(Place(1), Place(0))]);
        assert_eq!(
            g.moves_through(
                Bounds::new(Vec3::new(90.0, -5.0, -5.0), Vec3::new(120.0, 5.0, 5.0)),
                Vec3::new(1.0, 0.0, 0.0)
            ),
            [(Place(0), Place(1))],
            "a move ending in the box"
        );
        assert!(
            g.moves_through(
                Bounds::new(Vec3::new(110.0, -5.0, -5.0), Vec3::new(120.0, 5.0, 5.0)),
                Vec3::new(1.0, 0.0, 0.0)
            )
            .is_empty(),
            "the box past a move's end"
        );
        assert!(
            g.moves_through(
                Bounds::new(Vec3::from(wall.0), Vec3::from(wall.1)),
                Vec3::new(0.0, 0.0, 0.0)
            )
            .is_empty()
        );
    }

    #[test]
    fn the_shortest_routes() {
        // 0 -> 1 -> 2 is 20; 0 -> 2 straight is 30 but goes up a long way round (3).
        let g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 100.0),
            ],
            &[(0, 1), (1, 2), (0, 3), (3, 2)],
        );
        let route = g.route(Place(0), Place(2)).unwrap();
        assert_eq!(
            route.points(),
            [
                Vec3::ZERO,
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0)
            ]
        );
        assert_eq!(route.length(), 20.0);
        assert!(
            g.route(Place(1), Place(3)).is_none(),
            "nothing leads to 3 but from 0"
        );
        assert!(g.route(Place(2), Place(0)).is_none(), "one way");
        let both = g.routes(Place(0), &[Place(3), Place(1)], &Avoid::default());
        assert_eq!(
            both[0].as_ref().unwrap().length(),
            (Vec3::ZERO - Vec3::new(10.0, 0.0, 100.0)).length()
        );
        assert_eq!(both[1].as_ref().unwrap().length(), 10.0);
        let tie = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
                Vec3::new(10.0, -10.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
            ],
            &[(0, 1), (0, 2), (1, 3), (2, 3)],
        );
        let first = tie.route(Place(0), Place(3)).unwrap();
        assert_eq!(
            first.points()[1],
            Vec3::new(10.0, 10.0, 0.0),
            "through the first found"
        );
    }

    // spec BOT-2.22: a dry route keeps out of a leap only when it falls into a place that hurts in
    // every state it is leapt in, and it is made on foot in none
    #[test]
    fn a_leap_is_kept_out_of_only_when_it_always_falls_in() {
        let ends = (Vec3::ZERO, Vec3::new(200.0, 0.0, 0.0));
        let (shut, open) = (Held::default(), Held::door(1));
        let mut leaps = Leaps::default();
        leaps.add((0, 1), ends, shut, Made::Leapt);
        leaps.add((0, 1), ends, open, Made::Leapt);
        leaps.add((2, 3), ends, shut, Made::Leapt);
        leaps.add((2, 3), ends, open, Made::Leapt);
        leaps.add((4, 5), ends, shut, Made::Leapt);
        leaps.add((4, 5), ends, open, Made::OnFoot);
        let over = leaps.over_hurt(|held, _| held == shut);
        assert_eq!(over, HashSet::new(), "the open state lands");
        let mut leaps = Leaps::default();
        leaps.add((0, 1), ends, shut, Made::Leapt);
        leaps.add((0, 1), ends, open, Made::Leapt);
        leaps.add((4, 5), ends, shut, Made::Leapt);
        leaps.add((4, 5), ends, open, Made::OnFoot);
        let over = leaps.over_hurt(|_, _| true);
        assert_eq!(over, HashSet::from([(0, 1)]), "4 to 5 is walked when open");
    }

    // spec BOT-2.21: a search keeps at most MOST_LABELS sets of opened doors at a place, and still
    // improves one it keeps
    #[test]
    fn a_place_keeps_a_bounded_number_of_door_sets() {
        let mut labels = Labels::new(1);
        // Sets of two doors each, none holding another.
        let sets: Vec<u64> = (0..64_u64)
            .flat_map(|a| (a + 1..64).map(move |b| (1 << a) | (1 << b)))
            .take(MOST_LABELS + 1)
            .collect();
        for &opened in &sets[..MOST_LABELS] {
            assert!(labels.improve((0, opened), 10.0, None));
        }
        assert!(
            !labels.improve((0, sets[MOST_LABELS]), 10.0, None),
            "past the most"
        );
        assert!(labels.improve((0, sets[0]), 5.0, None), "one it keeps");
        assert!((labels.best((0, sets[0])) - 5.0).abs() < f32::EPSILON);
    }

    // spec BOT-2.21: the sets a place keeps count against MOST_LABELS only while no other set kept
    // there covers them: past the most, a set none covers is still kept once newer sets cover old
    #[test]
    fn a_place_counts_only_the_door_sets_none_covers() {
        let mut labels = Labels::new(1);
        // Sets of two of doors 0 to 60, none holding another.
        let sets: Vec<u64> = (0..61_u64)
            .flat_map(|a| (a + 1..61).map(move |b| (1 << a) | (1 << b)))
            .take(MOST_LABELS)
            .collect();
        for &opened in &sets {
            assert!(labels.improve((0, opened), 10.0, None));
        }
        let fresh = (1 << 61) | (1 << 62);
        assert!(!labels.improve((0, fresh), 10.0, None), "past the most");
        // Eight newer sets, each one of those with door 63 too, reached sooner, cover eight.
        for &opened in &sets[..8] {
            assert!(labels.improve((0, opened | (1 << 63)), 9.0, None));
        }
        // 64 sets none covers: still no room.
        assert!(!labels.improve((0, fresh), 10.0, None), "64 uncovered");
        // A ninth newer set covers two of the old ones at once, leaving room for one more.
        assert!(labels.improve((0, sets[8] | sets[9] | (1 << 63)), 9.0, None));
        assert!(labels.improve((0, fresh), 10.0, None), "room once covered");
        // The covered sets keep their labels.
        assert!((labels.best((0, sets[0])) - 10.0).abs() < f32::EPSILON);
    }

    // spec BOT-2.21: a route keeps a door opened only while it stays within FIRED_NEAR of it: one
    // that goes farther off between the trigger and the door does not pass the door
    #[test]
    fn a_route_keeps_a_door_opened_only_near_it() {
        let points = [
            Vec3::ZERO,
            Vec3::new(0.0, 64.0, 0.0),
            Vec3::new(64.0, 0.0, 0.0),
            Vec3::new(128.0, 0.0, 0.0),
            Vec3::new(0.0, 1024.0, 0.0),
        ];
        let g = graph(&points, &[(0, 1), (1, 4), (4, 2), (2, 3)]);
        let routed = |kept: Vec<u32>| {
            let door = ShutDoor {
                moves: HashSet::from([(Place(2), Place(3))]),
                fired_at: HashSet::from([1]),
                fired_on: HashSet::new(),
                fired_into: HashSet::new(),
                kept,
            };
            let avoid = Avoid::default().and_shut(Shut { doors: vec![door] });
            g.route_avoiding(Place(0), Place(3), &avoid, Wading::Through)
                .is_some()
        };
        assert!(routed(vec![0, 1, 2, 3, 4]), "near it all the way");
        assert!(!routed(vec![0, 1, 2, 3]), "farther off between");
    }

    // spec BOT-2.21: a move made by leaps or rides along several ways meets a door when any of
    // those ways goes into it, and one way of which goes straight there is judged by that way
    #[test]
    fn a_move_meets_a_door_along_any_way_of_it() {
        let points = [Vec3::ZERO, Vec3::new(128.0, 0.0, 0.0)];
        let mut g = graph(&points, &[(0, 1)]);
        let door = Bounds::new(Vec3::new(56.0, -8.0, -8.0), Vec3::new(72.0, 8.0, 40.0));
        let over = vec![points[0], Vec3::new(64.0, 0.0, 64.0), points[1]];
        let through = vec![points[0], Vec3::new(64.0, 0.0, 0.0), points[1]];
        let mut paths = super::super::Paths::default();
        paths.add((0, 1), over.clone());
        paths.add((0, 1), through);
        paths.add((0, 1), over.clone());
        assert_eq!(paths.get((0, 1)).map(<[Vec<Vec3>]>::len), Some(2));
        g.legs = paths.every;
        assert!(g.move_meets(0, 1, door, Ways::Any), "one way goes through");
        assert!(!g.move_meets(0, 1, door, Ways::Every), "one way goes over");
        g.legs.insert((0, 1), vec![over.clone()]);
        assert!(!g.move_meets(0, 1, door, Ways::Any), "every way goes over");
        let mut walked = super::super::Paths::default();
        walked.add((0, 1), over.clone());
        walked.add((0, 1), Vec::new());
        walked.add((0, 1), over);
        assert!(walked.get((0, 1)).is_none(), "walked straight there");
    }

    // spec BOT-2.21: the MOST_SHUT doors a route opens are the ones nearest the walker: a door
    // beside it, listed after MOST_SHUT far-off doors that their triggers open too, is still opened
    // by the trigger beside it
    #[test]
    fn a_route_opens_the_doors_nearest_the_walker() {
        let far = Vec3::new(8192.0, 0.0, 0.0);
        let points = [
            Vec3::ZERO,
            Vec3::new(0.0, 64.0, 0.0),
            Vec3::new(64.0, 0.0, 0.0),
            Vec3::new(128.0, 0.0, 0.0),
            far,
            far + Vec3::new(64.0, 0.0, 0.0),
        ];
        let mut g = graph(&points, &[(0, 1), (1, 0), (0, 2), (2, 3), (4, 5)]);
        let gate = |across: Bounds, way: (u32, u32), fired: u32, kept: Vec<u32>| Gate {
            model: 1,
            found: Found::Model,
            drawn: across,
            rest: Vec3::ZERO,
            moves: vec![way],
            triggers: vec![GateTrigger {
                bounds: Bounds::at(Vec3::ZERO),
                at: HashSet::from([fired]),
                on: HashSet::new(),
                into: HashSet::new(),
                twins: 1,
            }],
            kept,
        };
        let between = |a: Vec3, b: Vec3| {
            let middle = (a + b) * 0.5;
            Bounds::new(
                middle - Vec3::new(4.0, 32.0, 32.0),
                middle + Vec3::new(4.0, 32.0, 32.0),
            )
        };
        g.gates = (0..MOST_SHUT)
            .map(|_| gate(between(points[4], points[5]), (4, 5), 4, vec![4, 5]))
            .collect();
        g.gates.push(gate(
            between(points[2], points[3]),
            (2, 3),
            1,
            vec![0, 1, 2, 3],
        ));
        let still = Mover {
            origin: Vec3::ZERO,
            nextthink: 0.0,
            velocity: Vec3::ZERO,
        };
        let shut = g.shut(|_| Some(still), |_| 1, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        assert!(
            g.route_avoiding(Place(0), Place(3), &avoid, Wading::Through)
                .is_some()
        );
    }

    // spec BOT-2.21: a route goes to a trigger and back to pass a door only the trigger opens, and
    // marks where it sets the trigger off; a way that has opened more doors at no greater length
    // passes over one that has opened fewer;
    // doors that no trigger opens count for none of the MOST_SHUT a route opens
    #[test]
    fn a_route_fetches_the_trigger_before_the_door() {
        let points = [
            Vec3::ZERO,
            Vec3::new(0.0, 64.0, 0.0),
            Vec3::new(64.0, 0.0, 0.0),
            Vec3::new(128.0, 0.0, 0.0),
        ];
        let g = graph(&points, &[(0, 1), (1, 0), (0, 2), (2, 3)]);
        let door = ShutDoor {
            moves: HashSet::from([(Place(2), Place(3))]),
            fired_at: HashSet::from([1]),
            fired_on: HashSet::new(),
            fired_into: HashSet::new(),
            kept: vec![0, 1, 2, 3],
        };
        let avoid = Avoid::default().and_shut(Shut { doors: vec![door] });
        let route = g
            .route_avoiding(Place(0), Place(3), &avoid, Wading::Through)
            .unwrap();
        assert_eq!(route.points().len(), 5, "{route:?}");
        assert_eq!(
            route.fires(),
            [points[1], points[0]],
            "the trigger and the place before"
        );
        let inside = g
            .route_avoiding(Place(1), Place(3), &avoid, Wading::Through)
            .unwrap();
        assert_eq!(inside.fires(), [points[1]], "a start inside the trigger");
        let elsewhere = g
            .route_avoiding(Place(1), Place(2), &avoid, Wading::Through)
            .unwrap();
        assert_eq!(
            elsewhere.fires(),
            [],
            "a start that does not go through the door"
        );
        let passed = g
            .route_avoiding(Place(0), Place(1), &avoid, Wading::Through)
            .unwrap();
        assert_eq!(passed.fires(), [], "a trigger passed on the way elsewhere");
        let unfired = ShutDoor {
            moves: HashSet::from([(Place(2), Place(3))]),
            ..ShutDoor::default()
        };
        let avoid = Avoid::default().and_shut(Shut {
            doors: vec![unfired],
        });
        assert!(
            g.route_avoiding(Place(0), Place(3), &avoid, Wading::Through)
                .is_none()
        );
        let crowded = (0..MOST_SHUT).map(|_| ShutDoor {
            moves: HashSet::from([(Place(0), Place(1))]),
            ..ShutDoor::default()
        });
        let fired = ShutDoor {
            moves: HashSet::from([(Place(2), Place(3))]),
            fired_at: HashSet::from([1]),
            fired_on: HashSet::new(),
            fired_into: HashSet::new(),
            kept: vec![0, 1, 2, 3],
        };
        let avoid = Avoid::default().and_shut(Shut {
            doors: crowded.chain([fired]).collect(),
        });
        let fetched = g.route_avoiding(Place(1), Place(3), &avoid, Wading::Through);
        assert!(fetched.is_some(), "doors nothing opens take no bit");
        let mut labels = Labels::new(points.len());
        assert!(labels.improve((2, 0b11), 10.0, None));
        assert!(!labels.improve((2, 0b01), 10.0, None), "fewer opened");
        assert!(!labels.improve((2, 0), 12.0, None), "none opened");
        assert!(labels.improve((2, 0b01), 9.0, None), "shorter");
        assert!(labels.dominated((2, 0b01), 11.0));
        assert!(!labels.dominated((2, 0b11), 10.0), "itself");
    }
}
