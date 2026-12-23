// SPDX-License-Identifier: GPL-3.0-or-later

//! The ground as a graph a bot routes along (L-87, BOT-2): every place a player reaches from a
//! set of starts with the moves of [`Ground`], each place a cell of the search whatever the
//! player has opened, and each move between two places, weighted by how far it goes.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use qs_units::{Axis, Bounds, Vec3};

use super::{Bearer, CLIMB, Cell, Ground, Held, Mover, PACE, Search, Stays, Touch, cell};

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
/// AGPLAY-4.29).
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

/// How many times its length a move to a place that a standing thing takes up counts (BOT-2.15), so a
/// route goes round the thing where it can.
const TAKEN_WEIGHT: f32 = 64.0;

/// How far inside a shut door's box a player's box must come for a move to go into it
/// (BOT-2.23), so a move along its face, or a step onto its top, does not.
const THROUGH_DEPTH: f32 = 1.0;

/// How near the origin the map places a door at the game has it for the door to stand shut
/// (BOT-2.23).
const SHUT_WITHIN: f32 = 1.0;

/// What a route keeps out of (AGPLAY-4.28, BOT-2.7): moves, each a place and the place it moves
/// to, and places, which it makes no move to or from; and places it goes round (BOT-2.15).
#[derive(Clone, Debug, Default)]
pub struct Avoid {
    moves: HashSet<(Place, Place)>,
    /// The places whose door or train is away, with the brush models that bear a player there
    /// (BOT-2.7).
    places: HashMap<Place, Vec<usize>>,
    taken: HashSet<Place>,
    /// The moves into a door the game has shut, with the brush models of the doors each goes
    /// into (BOT-2.23).
    shut: HashMap<(Place, Place), Vec<usize>>,
}

/// How a door that no touch opens stands in a running game (BOT-2.23).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doorway {
    /// Where the map places it and still, or on its way back there: it blocks the way.
    Shut,
    /// On its way from where the map places it: a walker waits for it (BOT-4.20).
    Opening,
}

impl Avoid {
    /// It with the places `taken` gone round too, where there is a way round (BOT-2.15).
    #[must_use]
    pub fn and_taken(mut self, taken: impl IntoIterator<Item = Place>) -> Self {
        self.taken.extend(taken);
        self
    }

    /// It letting a route through what the game's movers keep it out of now (BOT-11.3): the
    /// doors the game has shut, and the places whose door or train is away.
    #[must_use]
    pub fn past_movers(mut self) -> Self {
        self.places.clear();
        self.shut.clear();
        self
    }

    /// The brush models that keep a route out of the moves and places of `route` (BOT-11.3),
    /// each once, in the order the route comes to them.
    #[must_use]
    pub fn in_the_way(&self, route: &Route) -> Vec<usize> {
        let mut models: Vec<usize> = Vec::new();
        for pair in route.places.windows(2) {
            let [from, to] = pair else { continue };
            let found = self.shut.get(&(*from, *to)).into_iter().flatten();
            for &model in found.chain(self.places.get(to).into_iter().flatten()) {
                if !models.contains(&model) {
                    models.push(model);
                }
            }
        }
        models
    }

    /// It with `moves` kept out of too.
    #[must_use]
    pub fn and_moves(mut self, moves: impl IntoIterator<Item = (Place, Place)>) -> Self {
        self.moves.extend(moves);
        self
    }

    /// Whether a route makes no move to or from `place`, as its door or train is away.
    #[must_use]
    pub fn keeps_out(&self, place: Place) -> bool {
        self.places.contains_key(&place)
    }

    /// Whether a route makes the move from `from` to `to`.
    fn allows(&self, from: Place, to: Place) -> bool {
        !self.keeps_out(from)
            && !self.keeps_out(to)
            && !self.moves.contains(&(from, to))
            && !self.shut.contains_key(&(from, to))
    }
}

/// When a search of several places ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Until {
    /// Once every place is reached, or it has reached all it can.
    Every,
    /// Once the first place is reached, as only the first reached is wanted, or it has reached
    /// all it can.
    First,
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
    places: Vec<Place>,
    length: f32,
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
    /// The moves a push makes, each from one place to another (BOT-2.32).
    flown: HashSet<(u32, u32)>,
    /// The leaps over a place that hurts, which a dry route does not make (BOT-2.22).
    over_hurt: HashSet<(u32, u32)>,
    /// The doors a player's touch does not open, with the moves into each where it stands shut
    /// (BOT-2.23).
    shut: Vec<ShutWays>,
}

/// A door a player's touch does not open, as a [`Graph`] keeps it (BOT-2.23): its brush model,
/// the origin it stands shut at, and the moves of the graph that go into it there.
#[derive(Clone, Debug)]
struct ShutWays {
    model: usize,
    rest: Vec3,
    moves: Vec<(u32, u32)>,
}

impl ShutWays {
    /// How it stands as `mover` has it now (BOT-2.23); `None` when it is open: still, away from
    /// where the map places it. One still there, or moving back there, is shut. One moving away,
    /// or starting to from there, is opening. A key door whose key the walker holds is open to it,
    /// as its touch opens it (BOT-2.27).
    fn now(&self, mover: Mover) -> Option<Doorway> {
        if mover.touch == Touch::Opens {
            return None;
        }
        let off = mover.origin - self.rest;
        let there = off.length() <= SHUT_WITHIN;
        let moving = mover.velocity.length() > 0.0;
        match (moving, there) {
            (false, true) => Some(Doorway::Shut),
            (false, false) => None,
            (true, _) if mover.velocity.dot(off) < 0.0 => Some(Doorway::Shut),
            (true, _) => Some(Doorway::Opening),
        }
    }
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

/// Whether a move from `a` to `b` meets the box `bounds`: across at the higher of its two
/// heights, then up or down at its lower end, as a step up and a fall go (BOT-2.23).
fn move_meets_box(a: Vec3, b: Vec3, bounds: Bounds) -> bool {
    let corner = if a.z() >= b.z() {
        b.with_z(a.z())
    } else {
        a.with_z(b.z())
    };
    line_enters_box(a, corner, bounds).is_some() || line_enters_box(corner, b, bounds).is_some()
}

/// Whether the move from `a`, in the box `bounds`, to `b` comes out of it (BOT-2.23): `b` is out of
/// it, and the move starts toward the face `a` is nearest, or along it, so it goes no deeper.
fn comes_out(a: Vec3, b: Vec3, bounds: Bounds) -> bool {
    if !bounds.holds(a) || bounds.holds(b) {
        return false;
    }
    let (min, max) = (bounds.mins(), bounds.maxs());
    let way = b - a;
    // Each face's distance from `a`, and how fast the move nears it.
    let faces: Vec<(f32, f32)> = Axis::ALL
        .iter()
        .flat_map(|&axis| {
            [
                (a[axis] - min[axis], way[axis]),
                (max[axis] - a[axis], -way[axis]),
            ]
        })
        .collect();
    let nearest = faces
        .iter()
        .map(|&(distance, _)| distance)
        .fold(f32::INFINITY, f32::min);
    faces
        .iter()
        .filter(|&&(distance, _)| distance - nearest <= FACE_TIE)
        .any(|&(_, deeper)| deeper <= 0.0)
}

/// How near in distance two faces of a box are taken as one for [`comes_out`].
const FACE_TIE: f32 = 0.5;

/// How far along the line from `a` to `b`, from 0 at `a` to 1 at `b`, it first meets the box
/// `bounds`, its faces included; `None` when it misses the box.
pub(super) fn line_enters_box(a: Vec3, b: Vec3, bounds: Bounds) -> Option<f32> {
    let (min, max) = (bounds.mins(), bounds.maxs());
    let (mut enter, mut leave) = (0.0_f32, 1.0_f32);
    for axis in Axis::ALL {
        let (from, to, low, high) = (a[axis], b[axis], min[axis], max[axis]);
        let along = to - from;
        if along == 0.0 {
            if from < low || from > high {
                return None;
            }
            continue;
        }
        let (near, far) = ((low - from) / along, (high - from) / along);
        enter = enter.max(near.min(far));
        leave = leave.min(near.max(far));
        if enter > leave {
            return None;
        }
    }
    Some(enter)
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
            Stays::Open | Stays::Toggles => false,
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

    /// The moves in which a push carries the player, as a wind tunnel does (BOT-2.32): where from
    /// and where to, in no order.
    pub fn flights(&self) -> impl Iterator<Item = (Place, Place)> + '_ {
        self.flown
            .iter()
            .map(|&(from, to)| (Place(from), Place(to)))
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

    /// The moves that go into the box `stands` of a door (BOT-2.23): the player's box comes
    /// [`THROUGH_DEPTH`] into it on the way, as the move goes across at the higher of its two
    /// heights and up or down at its lower end. A teleporter's move goes into nothing, and a move
    /// from a place whose player's box is in it already goes in only when it goes deeper: one that
    /// comes out of it, as from where a walker stood pressed to the door, does not.
    fn moves_into(&self, stands: Bounds) -> Vec<(u32, u32)> {
        let across = super::HALF - THROUGH_DEPTH;
        let reach = Bounds::new(
            stands.mins() - Vec3::new(across, across, super::HEAD - THROUGH_DEPTH),
            stands.maxs() + Vec3::new(across, across, super::FEET - THROUGH_DEPTH),
        );
        let mut into = Vec::new();
        for (from, out) in (0_u32..).zip(&self.moves) {
            let Some(&a) = self.places.get(usize::try_from(from).unwrap_or(usize::MAX)) else {
                continue;
            };
            for &(to, _) in out {
                let Some(&b) = self.places.get(usize::try_from(to).unwrap_or(usize::MAX)) else {
                    continue;
                };
                if !self.sent.contains_key(&(from, to))
                    && Bounds::between(a, b).touches(reach)
                    && move_meets_box(a, b, reach)
                    && !comes_out(a, b, reach)
                {
                    into.push((from, to));
                }
            }
        }
        into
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

    /// Whether something that moves bears a player at `place`, so it may be away (BOT-2.7).
    #[must_use]
    pub fn is_borne(&self, Place(n): Place) -> bool {
        self.borne.contains_key(&n)
    }

    /// The brush models of the doors and trains that bear a player somewhere (BOT-2.7), one as
    /// often as it does.
    pub fn bearers(&self) -> impl Iterator<Item = usize> {
        self.borne.values().flatten().map(|bearer| bearer.model)
    }

    /// What a route keeps out of in the game as `now` has its movers (BOT-2.7, BOT-2.23): the
    /// places whose door or train is away, none of those that bear a player there being where it
    /// does or on its way back there by itself; and the moves into each door a touch does not
    /// open while the game has it shut. `now` gives where the entity of a brush model is now,
    /// `None` when there is none. A door that is opening or open, or gone from the game, keeps
    /// out none.
    #[must_use]
    pub fn away(&self, now: impl Fn(usize) -> Option<Mover>) -> Avoid {
        let there = |bearer: &Bearer| {
            now(bearer.model).is_some_and(|mover| bearer.bears(mover) || bearer.comes(mover))
        };
        let mut shut: HashMap<(Place, Place), Vec<usize>> = HashMap::new();
        for door in self
            .shut
            .iter()
            .filter(|door| now(door.model).and_then(|mover| door.now(mover)) == Some(Doorway::Shut))
        {
            for &(a, b) in &door.moves {
                shut.entry((Place(a), Place(b)))
                    .or_default()
                    .push(door.model);
            }
        }
        Avoid {
            moves: HashSet::new(),
            shut,
            taken: HashSet::new(),
            places: self
                .borne
                .iter()
                .filter(|(_, bearers)| !bearers.iter().any(there))
                .map(|(&n, bearers)| (Place(n), bearers.iter().map(|b| b.model).collect()))
                .collect(),
        }
    }

    /// The places `keep` keeps by their points, in no order of nearness.
    pub fn places_where(&self, mut keep: impl FnMut(Vec3) -> bool) -> impl Iterator<Item = Place> {
        (0..)
            .zip(&self.places)
            .filter_map(move |(n, &point)| keep(point).then_some(Place(n)))
    }

    /// How the doors that no touch opens stand on the move from the place nearest `from` to the
    /// one nearest `to`, by `now` as [`Graph::away`] has it (BOT-2.23, BOT-4.20): shut when any
    /// of them is, opening when any is and none is shut, with the sum of the origins of those
    /// opening, which changes as any of them moves. `None` when the move goes into no such door,
    /// or each it goes into is open.
    #[must_use]
    pub fn door_ahead(
        &self,
        from: Vec3,
        to: Vec3,
        now: impl Fn(usize) -> Option<Mover>,
    ) -> Option<(Doorway, Vec3)> {
        let (Place(from), Place(to)) = (self.nearest(from)?, self.nearest(to)?);
        let mut ahead = None;
        for door in self
            .shut
            .iter()
            .filter(|door| door.moves.contains(&(from, to)))
        {
            let Some(mover) = now(door.model) else {
                continue;
            };
            match door.now(mover) {
                Some(Doorway::Shut) => return Some((Doorway::Shut, mover.origin)),
                Some(Doorway::Opening) => {
                    let at = ahead.map_or(Vec3::ZERO, |(_, at)| at);
                    ahead = Some((Doorway::Opening, at + mover.origin));
                }
                None => {}
            }
        }
        ahead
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
        self.search(from, to, avoid, Wading::Through, Until::Every)
    }

    /// The shortest route from `from` to the first place of `to` that one reaches, keeping out
    /// of `avoid` and wading as `wading` lets it (BOT-2.3, AGPLAY-4.31): one search, which ends
    /// once the first place is reached, or else has reached all it can. `None` when it reaches
    /// none of them.
    #[must_use]
    pub fn route_to_first(
        &self,
        from: Place,
        to: &[Place],
        avoid: &Avoid,
        wading: Wading,
    ) -> Option<Route> {
        self.search(from, to, avoid, wading, Until::First)
            .into_iter()
            .flatten()
            .next()
    }

    /// The shortest route from `from` to `to` that keeps out of `avoid` (BOT-2.3, AGPLAY-4.28),
    /// wading as `wading` lets it (AGPLAY-4.29).
    #[must_use]
    pub fn route_avoiding(
        &self,
        from: Place,
        to: Place,
        avoid: &Avoid,
        wading: Wading,
    ) -> Option<Route> {
        self.search(from, &[to], avoid, wading, Until::Every)
            .into_iter()
            .next()
            .flatten()
    }

    /// The first place of `route` that a player comes to by a move on which its box touches
    /// the box `bounds` (AGPLAY-4.30): where it has come into a trigger it rides through, as on a
    /// lift whose shaft the trigger stands in. `None` when no move of the route touches it.
    #[must_use]
    pub fn first_touching(&self, route: &Route, bounds: Bounds) -> Option<Place> {
        let reach = Bounds::new(
            bounds.mins() - Vec3::new(super::HALF, super::HALF, super::HEAD),
            bounds.maxs() + Vec3::new(super::HALF, super::HALF, super::FEET),
        );
        route.places.windows(2).find_map(|pair| {
            let [from, to] = pair else { return None };
            let a = self.point(*from)?;
            let b = self.point(*to)?;
            (Bounds::between(a, b).touches(reach) && move_meets_box(a, b, reach)).then_some(*to)
        })
    }

    /// The moves that pass through the box `bounds` heading the way of `heading`, a
    /// move whose direction makes less than a right angle with it (AGPLAY-4.28): every way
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
                if (b - a).dot(heading) > 0.0 && line_enters_box(a, b, bounds).is_some() {
                    through.push((Place(from), Place(to)));
                }
            }
        }
        through
    }

    /// The shortest routes from `from` to each of `to`, keeping out of `avoid`, wading as
    /// `wading` lets them, searched until `until` says.
    fn search(
        &self,
        from: Place,
        to: &[Place],
        avoid: &Avoid,
        wading: Wading,
        until: Until,
    ) -> Vec<Option<Route>> {
        let mut best = vec![f32::INFINITY; self.places.len()];
        let mut came: Vec<Option<u32>> = vec![None; self.places.len()];
        let mut reached = vec![false; to.len()];
        let mut left = to.len();
        let mut heap = BinaryHeap::new();
        if let Some(start) = best.get_mut(from.index()) {
            *start = 0.0;
            heap.push(Reverse((0.0_f32.to_bits(), from.0)));
        }
        while let Some(Reverse((bits, n))) = heap.pop() {
            let so_far = f32::from_bits(bits);
            if best.get(Place(n).index()).is_none_or(|&b| so_far > b) {
                continue;
            }
            for (slot, place) in reached.iter_mut().zip(to) {
                if place.0 == n && !*slot {
                    *slot = true;
                    left = left.saturating_sub(1);
                }
            }
            let first_reached = reached.first().copied().unwrap_or(true);
            match until {
                Until::First if first_reached => break,
                Until::First | Until::Every if left == 0 => break,
                Until::First | Until::Every => {}
            }
            for &(next, length) in self.moves.get(Place(n).index()).into_iter().flatten() {
                if !avoid.allows(Place(n), Place(next)) {
                    continue;
                }
                // AGPLAY-4.29: a dry route that starts in what hurts swims through it till it is
                // out, and goes back into none.
                match wading {
                    Wading::Dry
                        if (self.hurting.contains(&next) && !self.hurting.contains(&n))
                            || self.over_hurt.contains(&(n, next)) =>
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
                if let Some(slot) = best.get_mut(Place(next).index())
                    && further < *slot
                {
                    *slot = further;
                    if let Some(before) = came.get_mut(Place(next).index()) {
                        *before = Some(n);
                    }
                    // A non-negative float's bits order as it does.
                    heap.push(Reverse((further.to_bits(), next)));
                }
            }
        }
        to.iter()
            .zip(reached)
            .map(|(&end, reached)| {
                if !reached {
                    return None;
                }
                let mut length = 0.0;
                let mut places = Vec::new();
                let mut at = Some(end.0);
                while let Some(n) = at {
                    places.push(Place(n));
                    at = *came.get(Place(n).index())?;
                    // The move's own length, whatever `avoid` counted it as.
                    length += at.map_or(0.0, |before| self.move_length(before, n));
                }
                places.reverse();
                let points = places
                    .iter()
                    .map(|&place| self.point(place))
                    .collect::<Option<Vec<_>>>()?;
                Some(Route {
                    points,
                    places,
                    length,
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

    /// Whether the player's box, on the move from `a` to `b`, comes into the solid of brush
    /// model `model` standing at `rest` (BOT-2.23): its player hull, not its box, so a door
    /// across a passage on the diagonal keeps out only the moves through it, and not the floor
    /// on either side of it that its box takes in. The move goes across at the higher of its
    /// two heights and up or down at its lower end, as [`Graph::moves_into`] takes it. A leg
    /// that starts in the solid comes into it only when it stays in it. A hull that cannot be
    /// read is taken as met.
    fn move_meets_model(&self, model: usize, rest: Vec3, a: Vec3, b: Vec3) -> bool {
        let Some((hull, head)) = self.hull(super::PLAYER_HULL, model) else {
            return true;
        };
        let top = a.z().max(b.z());
        [
            (a, a.with_z(top)),
            (a.with_z(top), b.with_z(top)),
            (b.with_z(top), b),
        ]
        .into_iter()
        .any(|(from, to)| {
            let (from, to) = (from - rest, to - rest);
            let mut trace = super::Trace::new(to);
            super::recursive_hull_check(&hull, head, (from, to), &mut trace).is_err()
                || trace.allsolid
                || (trace.fraction < 1.0 && !trace.startsolid)
        })
    }

    /// Whether a player holding `held` that falls short of the leap from `a` to `b` lands where
    /// it hurts (BOT-2.22). It falls from the line between them, at the higher end's height, at
    /// each pace between the ends, and comes to rest in slime or lava. A point of that line in
    /// the world, as over a wall the leap jumps, is no fall.
    pub(super) fn falls_short_into_hurt(&self, held: Held, a: Vec3, b: Vec3) -> bool {
        let line = (b - a).with_z(0.0);
        let length = line.length();
        let top = a.z().max(b.z());
        let mut ahead = PACE;
        while ahead < length {
            let at = (a + line * (ahead / length)).with_z(top);
            if !self.blocked(held, at) && self.hurts(self.rest(held, at)) {
                return true;
            }
            ahead += PACE;
        }
        false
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
        for &start in starts {
            // A start a search already reached adds nothing: what it reaches was searched. The
            // places are a pace apart from the first start, so one within a pace across and a
            // step up or down of where another lands is where it stands.
            let held = self.open_now;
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
                if self.hurts(at) {
                    graph.hurting.insert(n);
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
                let leapt = explored.leapt.contains(&(to, from));
                let sent = explored.sent.get(&(to, from));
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
                let (Some(a), Some(b)) = (
                    graph.places.get(usize::try_from(from).ok()?),
                    graph.places.get(usize::try_from(to).ok()?),
                ) else {
                    continue;
                };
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
                if leapt {
                    if self.falls_short_into_hurt(held, *a, *b) {
                        graph.over_hurt.insert((from, to));
                    }
                    length *= if self.scrapes(held, *a, *b) {
                        SCRAPE_WEIGHT
                    } else {
                        LEAP_WEIGHT
                    };
                }
                out.push((to, length));
                if explored.flown.contains(&(to, from)) {
                    graph.flown.insert((from, to));
                }
                if let Some(&entry) = sent {
                    graph.sent.insert((from, to), entry);
                }
            }
        }
        graph.shut = self
            .shut
            .iter()
            .filter_map(|door| {
                let drawn = super::Volume::of_model(self.bsp, door.model)?;
                Some(ShutWays {
                    model: door.model,
                    rest: door.rest,
                    moves: graph
                        .moves_into(drawn.bounds.moved(door.rest))
                        .into_iter()
                        .filter(|&(from, to)| {
                            let at = |n: u32| graph.point(Place(n));
                            at(from).zip(at(to)).is_some_and(|(a, b)| {
                                self.move_meets_model(door.model, door.rest, a, b)
                            })
                        })
                        .collect(),
                })
            })
            .collect();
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
        Some(graph)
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

    use super::{
        Avoid, Bearer, Doorway, Graph, Mover, Place, ShutWays, Stays, Touch, Wading, bucket, nearer,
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

    // spec BOT-2.2, AGPLAY-4.31: the places kept, nearest first, a height counting twice, the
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
    // spec AGPLAY-4.31: a walk goes to the first place in line that has a route: one search
    // gives the route to the first place reached in that order, the same as a search of each
    // place in turn, and none when no place is reached
    #[test]
    fn one_search_finds_the_route_to_the_first_place_reached() {
        let g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(30.0, 0.0, 0.0),
                Vec3::new(0.0, 50.0, 0.0),
            ],
            &[(0, 1), (1, 2), (2, 3)],
        );
        let each = |to: &[Place]| {
            to.iter()
                .find_map(|&to| g.route_avoiding(Place(0), to, &Avoid::default(), Wading::Through))
        };
        for to in [
            vec![Place(3), Place(1)],
            vec![Place(4), Place(2), Place(1)],
            vec![Place(4)],
            vec![],
        ] {
            let found = g.route_to_first(Place(0), &to, &Avoid::default(), Wading::Through);
            assert_eq!(found, each(&to), "{to:?}");
        }
        let unreached = g.route_to_first(
            Place(0),
            &[Place(4), Place(2)],
            &Avoid::default().and_moves([(Place(1), Place(2))]),
            Wading::Through,
        );
        assert_eq!(unreached, None);
        assert_eq!(
            g.route_to_first(
                Place(0),
                &[Place(4), Place(3), Place(1)],
                &Avoid::default(),
                Wading::Through
            )
            .map(|route| route.points().last().copied()),
            Some(Some(Vec3::new(30.0, 0.0, 0.0))),
            "the first reached, not the nearest"
        );
    }

    // spec AGPLAY-4.28: a route makes none of the moves to avoid, going round where the graph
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
                    touch: Touch::Shut,
                    origin: Vec3::new(x, 0.0, 0.0),
                    nextthink: 1.0,
                    velocity: Vec3::default(),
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
                    touch: Touch::Shut,
                    origin: Vec3::new(0.0, 0.0, z),
                    nextthink,
                    velocity: Vec3::default(),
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
                    touch: Touch::Shut,
                    origin: Vec3::new(0.0, 0.0, z),
                    nextthink,
                    velocity: Vec3::default(),
                })
            })
        };
        assert_eq!(coming(10.0, 0.0, 2.5), Some(3));
        assert_eq!(coming(10.0, 0.0, 0.0), None, "not yet fired");
        assert_eq!(coming(10.0, -128.0, 1.0), None, "there, about to rise");
        assert_eq!(coming(0.0, 0.0, 2.5), None, "a place it does not bear");
    }

    // spec AGPLAY-4.29: a dry route makes no move into a place that hurts, going round where the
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

    // spec AGPLAY-4.29: a dry route from a place that hurts moves through what hurts till it is
    // out, and goes back into none
    #[test]
    fn a_dry_route_from_what_hurts_wades_out() {
        let mut g = graph(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(30.0, 0.0, 0.0),
                Vec3::new(40.0, 0.0, 0.0),
            ],
            &[(0, 1), (1, 2), (2, 3), (3, 4)],
        );
        g.hurting.extend([0, 1, 3]);
        let out = g
            .route_avoiding(Place(0), Place(2), &Avoid::default(), Wading::Dry)
            .unwrap();
        assert_eq!(out.points().len(), 3, "through the slime it stands in");
        assert!(
            g.route_avoiding(Place(0), Place(4), &Avoid::default(), Wading::Dry)
                .is_none(),
            "out, it goes back into none"
        );
    }

    // spec BOT-2.22: a dry route makes no leap that falls short into what hurts, and a route
    // through still makes it
    #[test]
    fn a_dry_route_makes_no_leap_over_what_hurts() {
        let (a, b) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(128.0, 0.0, 0.0));
        let mut g = graph(&[a, b], &[(0, 1)]);
        g.over_hurt.insert((0, 1));
        assert!(
            g.route_avoiding(Place(0), Place(1), &Avoid::default(), Wading::Dry)
                .is_none()
        );
        assert!(
            g.route_avoiding(Place(0), Place(1), &Avoid::default(), Wading::Through)
                .is_some()
        );
    }

    // spec BOT-2.23: the moves into a shut door's box are those whose player's box comes into it,
    // through it, ending in it or going deeper from in it; a move along its face, a step onto its
    // top, a teleporter's move and a move out of it are not. A walk keeps out of them while the door
    // is still at its origin or moving back there, and not while it moves away, stands open or is
    // gone
    #[test]
    fn a_shut_door_keeps_out_the_moves_into_it() {
        let mut g = graph(
            &[
                Vec3::new(0.0, 0.0, 24.0),
                Vec3::new(100.0, 0.0, 24.0),
                Vec3::new(0.0, 66.0, 24.0),
                Vec3::new(100.0, 66.0, 24.0),
                Vec3::new(20.0, 0.0, 24.0),
                Vec3::new(50.0, 0.0, 40.0),
                Vec3::new(50.0, 0.0, 24.0),
                Vec3::new(30.0, 0.0, 24.0),
                Vec3::new(46.0, 0.0, 24.0),
            ],
            &[(0, 1), (2, 3), (4, 5), (0, 6), (6, 1), (7, 8), (8, 0)],
        );
        g.sent.insert((0, 6), Vec3::default());
        let door = Bounds::new(Vec3::new(40.0, -50.0, 0.0), Vec3::new(60.0, 50.0, 16.0));
        let mut into = g.moves_into(door.moved(Vec3::new(0.0, 0.0, 0.0)));
        into.sort_unstable();
        assert_eq!(
            into,
            [(0, 1), (7, 8)],
            "through it and deeper in, not by it, onto it or out of it"
        );
        g.shut = vec![ShutWays {
            model: 7,
            rest: Vec3::new(0.0, 0.0, 0.0),
            moves: into,
        }];
        let mover = |z: f32, up: f32| Mover {
            touch: Touch::Shut,
            origin: Vec3::new(0.0, 0.0, z),
            nextthink: 0.0,
            velocity: Vec3::new(0.0, 0.0, up),
        };
        // Not by the teleporter into the door and out of it again.
        let goes = |now: Option<Mover>| {
            let away = g
                .away(|model| (model == 7).then_some(now).flatten())
                .and_moves([(Place(6), Place(1))]);
            g.route_avoiding(Place(0), Place(1), &away, Wading::Through)
                .is_some()
        };
        assert!(!goes(Some(mover(0.0, 0.0))), "shut");
        assert!(!goes(Some(mover(1.0, 0.0))), "within a unit of its origin");
        assert!(!goes(Some(mover(40.0, -100.0))), "on its way back");
        assert!(!goes(Some(mover(0.5, -100.0))), "a unit from shutting");
        assert!(goes(Some(mover(0.0, 100.0))), "starting to open");
        assert!(goes(Some(mover(40.0, 100.0))), "opening");
        assert!(goes(Some(mover(-2.0, 0.0))), "open");
        assert!(goes(None), "gone");
        let ahead = |now: Mover| {
            g.door_ahead(
                Vec3::new(0.0, 0.0, 24.0),
                Vec3::new(100.0, 0.0, 24.0),
                |_| Some(now),
            )
            .map(|(doorway, _)| doorway)
        };
        assert_eq!(ahead(mover(0.0, 0.0)), Some(Doorway::Shut));
        assert_eq!(ahead(mover(40.0, -100.0)), Some(Doorway::Shut));
        assert_eq!(ahead(mover(40.0, 100.0)), Some(Doorway::Opening));
        assert_eq!(ahead(mover(80.0, 0.0)), None, "open");
        assert_eq!(
            g.door_ahead(
                Vec3::new(0.0, 66.0, 24.0),
                Vec3::new(100.0, 66.0, 24.0),
                |_| Some(mover(0.0, 0.0))
            )
            .map(|(doorway, _)| doorway),
            None,
            "a move by it"
        );
    }

    // spec AGPLAY-4.30: the first place of a route whose move brings the player's box to a box is
    // the one the move into it ends at, as a ride up a shaft through a trigger; a route that does
    // not come to the box has none
    #[test]
    fn a_route_first_touches_a_box_where_its_move_meets_it() {
        let g = graph(
            &[
                Vec3::new(0.0, 0.0, -300.0),
                Vec3::new(100.0, 0.0, -300.0),
                Vec3::new(100.0, 0.0, 100.0),
                Vec3::new(200.0, 0.0, 100.0),
            ],
            &[(0, 1), (1, 2), (2, 3)],
        );
        let route = g
            .route_avoiding(Place(0), Place(3), &Avoid::default(), Wading::Through)
            .unwrap();
        let shaft = Bounds::new(Vec3::new(80.0, -20.0, -1.0), Vec3::new(120.0, 20.0, 17.0));
        assert_eq!(g.first_touching(&route, shaft), Some(Place(2)));
        let aside = Bounds::new(Vec3::new(80.0, 200.0, -1.0), Vec3::new(120.0, 240.0, 17.0));
        assert_eq!(g.first_touching(&route, aside), None);
    }

    // spec BOT-11.3: past the movers, a route goes through a shut door and over a place whose
    // bridge is away, and the movers in its way are those, each once, in the order it meets them
    #[test]
    fn a_route_past_the_movers_names_those_in_its_way() {
        let mut g = graph(
            &[
                Vec3::new(0.0, 0.0, 24.0),
                Vec3::new(100.0, 0.0, 24.0),
                Vec3::new(200.0, 0.0, 24.0),
            ],
            &[(0, 1), (1, 2)],
        );
        let door = Bounds::new(Vec3::new(40.0, -50.0, 0.0), Vec3::new(60.0, 50.0, 16.0));
        g.shut = vec![ShutWays {
            model: 7,
            rest: Vec3::default(),
            moves: g.moves_into(door),
        }];
        g.borne.insert(
            2,
            vec![Bearer {
                model: 9,
                moved: Vec3::default(),
                stays: Stays::Open,
            }],
        );
        let away = g.away(|model| {
            Some(Mover {
                touch: Touch::Shut,
                origin: Vec3::new(0.0, 0.0, if model == 9 { -500.0 } else { 0.0 }),
                nextthink: 0.0,
                velocity: Vec3::default(),
            })
        });
        let route =
            |avoid: &Avoid, to: u32| g.route_avoiding(Place(0), Place(to), avoid, Wading::Through);
        assert!(route(&away, 1).is_none(), "the door is shut");
        let past = away.clone().past_movers();
        let through = route(&past, 2).unwrap();
        assert_eq!(through.points().len(), 3);
        assert_eq!(
            away.in_the_way(&through),
            [7, 9],
            "the door, then the bridge"
        );
        assert!(
            past.in_the_way(&through).is_empty(),
            "past them, none is in the way"
        );
        assert!(
            away.in_the_way(&route(&past, 0).unwrap()).is_empty(),
            "a route that stays put meets none"
        );
    }

    // spec AGPLAY-4.28: the moves through a box stuck at are those whose line meets it the way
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
}
