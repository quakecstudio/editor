// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that may lead from one floor to another (NAV-2), proposed out over the edges of each
//! floor, as Quake III links its areas by the edges of their ground faces
//! (`AAS_Reachability_Step_Barrier_WaterJump_WalkOffLedge`, `AAS_Reachability_Jump`). A move
//! proposed is no more than a guess: the game says whether it can be made (NAV-3).
//!
//! Implements NAV-2.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use qs_sim::{JUMP_SPEED, Motion, STEP_HEIGHT};
use qs_units::{Axis, Bounds, DVec3, Vec3};

use crate::areas::{Areas, Floor, PlaceId};
use crate::movers::Ground;

/// How high a ledge a player jumps onto: what [`JUMP_SPEED`] under id's gravity rises, 45.6, less
/// what the game's frames take off it.
const JUMP_RISE: f32 = 45.0;
/// How far apart the points of an edge that a move is proposed from are.
const EDGE_STEP: f64 = 48.0;
/// The most points of one edge.
const EDGE_POINTS: u32 = 8;
/// The length of the parts of an edge of a thing that are looked at for whether a player fits there, and
/// the most of them.
const PART: f64 = 4.0;
const MOST_PARTS: u32 = 256;
/// How far back from an edge a move starts, the farthest first that is over the same floor.
const BACK: [f64; 3] = [12.0, 4.0, 1.0];
/// How far out over an edge a move goes, in the order tried.
const OUT: [f64; 4] = [2.0, 8.0, 16.0, 24.0];
/// How much further in a jump ends when the floor that it goes to goes on there.
const FURTHER: f64 = 8.0;
/// How far back from an edge a leap starts, to jump at the edge at a run.
const RUN: [f64; 4] = [40.0, 24.0, 10.0, 3.0];
/// How far below the height it was sought at a floor is taken for the one by an edge.
const BY_EDGE: f32 = 60.0;
/// How far down a player may fall: the height of a map.
const FALL: f32 = 8192.0;
/// How far over a player that swims beside a thing it may still climb out on to that: what a rim of the world
/// may be over one at the surface (NAV-2.6).
const OUT_OF_WATER: f32 = 64.0;
/// How far over a floor a point is, to be in the area over it.
pub(crate) const OVER: f32 = 0.05;
/// The middle of a part of an edge.
const HALF: f64 = 0.5;
/// The shortest edge that a move is proposed over.
const SHORTEST: f64 = 1.0;
/// The most moves of one kind one way between two floors.
const WAYS: usize = 3;
/// How far apart, at least, the starts of two of them are.
const APART: f32 = 16.0;
/// How wide a square of the index of the places a leap may land on is.
const SQUARE: f64 = 128.0;
/// How many squares off a leap may land.
const SQUARES: i32 = 3;
/// The shortest leap: a shorter one is a step or a fall.
const LEAP_LEAST: f64 = 24.0;
/// The most leaps proposed from one point of an edge, the shortest first.
const LEAPS: usize = 14;
/// How far to a side of straight out from an edge a leap may go: half its length.
const LEAP_ASIDE: f64 = 0.5;
/// The points of a leap's flight at which it is looked whether the player fits there.
const FLIGHT_POINTS: u16 = 10;
/// How far a corner of a floor is drawn in toward its middle, for a leap to land beside the corner.
const DRAWN_IN: f64 = 0.3;
/// How far in from an edge of a floor, toward its middle, a leap over that edge lands.
const LANDS_IN: f64 = 16.0;

/// How a player makes a move (NAV-2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Travel {
    /// It runs there, up or down a step at most.
    Walk,
    /// It jumps onto a ledge.
    Jump,
    /// It runs off an edge.
    Fall,
    /// It jumps across a gap at a run.
    Leap,
    /// It swims.
    Swim,
    /// It climbs out of a liquid over a rim.
    ClimbOut,
    /// It stands on a thing that takes it there.
    Ride,
}

impl Travel {
    /// How a player gets over an edge to a floor that is up by `rise`, `None` past a jump's reach
    /// (NAV-2.1).
    fn over_edge(rise: f32) -> Option<Self> {
        if rise > JUMP_RISE {
            None
        } else if rise > STEP_HEIGHT {
            Some(Self::Jump)
        } else if rise < -STEP_HEIGHT {
            Some(Self::Fall)
        } else {
            Some(Self::Walk)
        }
    }
}

/// Where a player that makes a move comes to rest (NAV-4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lands {
    /// At the move's end.
    AtEnd,
    /// Where something took it that it met on the way, a lift or a teleporter.
    Elsewhere,
}

/// A move from one floor to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    /// The floor it starts on.
    pub from: PlaceId,
    /// The floor it goes to.
    pub to: PlaceId,
    /// How it is made.
    pub travel: Travel,
    /// Where the player's origin is as it starts.
    pub start: Vec3,
    /// Where it is once the move is made.
    pub end: Vec3,
    /// How far along the way from the start a leap leaves the ground.
    pub edge: f32,
    /// Where the player comes to rest.
    pub lands: Lands,
}

impl Move {
    /// How far it goes across.
    #[must_use]
    pub fn across(&self) -> f32 {
        (self.end - self.start).with_z(0.0).length()
    }

    fn heading(&self) -> Heading {
        let way = self.end - self.start;
        match (
            way.x().abs() >= way.y().abs(),
            way.x() >= 0.0,
            way.y() >= 0.0,
        ) {
            (true, true, _) => Heading::East,
            (true, false, _) => Heading::West,
            (false, _, true) => Heading::North,
            (false, _, false) => Heading::South,
        }
    }

    /// Whether the player's middle goes through `bounds` on the way, when it walks or swims straight to the
    /// end (NAV-4.10). Its box may touch them at a place from which it goes away from them.
    pub(crate) fn is_through(&self, bounds: Bounds) -> bool {
        if !matches!(self.travel, Travel::Walk | Travel::Swim) {
            return false;
        }
        let low = (bounds.mins() - self.start).get();
        let high = (bounds.maxs() - self.start).get();
        let way = (self.end - self.start).get();
        // The part of the way in which it is between the sides along each axis.
        let mut part = [0.0_f32, 1.0];
        for ((low, high), way) in low.into_iter().zip(high).zip(way) {
            if way.abs() < f32::EPSILON {
                if low >= 0.0 || high <= 0.0 {
                    return false;
                }
                continue;
            }
            let [one, other] = [low / way, high / way];
            part = [part[0].max(one.min(other)), part[1].min(one.max(other))];
        }
        part[0] < part[1]
    }
}

/// A point of a floor's edge, and the way straight out over it.
pub(crate) struct Edge {
    pub(crate) at: DVec3,
    out: DVec3,
}

/// How many points of an edge `length` long moves are proposed from.
fn points_of(length: f64) -> u32 {
    (1..=EDGE_POINTS)
        .rev()
        .find(|&points| f64::from(points) * EDGE_STEP <= length)
        .unwrap_or(1)
}

/// How many parts no longer than `part` an edge `length` long has, at most [`MOST_PARTS`].
fn points_every(length: f64, part: f64) -> u32 {
    (1..MOST_PARTS)
        .find(|&parts| f64::from(parts) * part >= length)
        .unwrap_or(MOST_PARTS)
}

/// The way of the compass that a move leads, the nearest of four.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Heading {
    East,
    North,
    West,
    South,
}

/// The moves proposed so far: of each kind between two floors the shortest few each way, apart from one
/// another, as one may fail where another does not, and as one floor may lie on both sides of another
/// (NAV-2.5).
#[derive(Default)]
pub(crate) struct Proposed(BTreeMap<(PlaceId, PlaceId, Travel, Heading), Vec<Move>>);

impl Proposed {
    pub(crate) fn add(&mut self, proposed: Move) {
        let kind = (
            proposed.from,
            proposed.to,
            proposed.travel,
            proposed.heading(),
        );
        let kept = self.0.entry(kind).or_default();
        if let Some(near) = kept
            .iter_mut()
            .find(|kept| (kept.start - proposed.start).length() < APART)
        {
            if proposed.across() < near.across() {
                *near = proposed;
            }
            return;
        }
        kept.push(proposed);
        kept.sort_by(|a, b| a.across().total_cmp(&b.across()));
        kept.truncate(WAYS);
    }

    pub(crate) fn into_moves(self) -> Vec<Move> {
        self.0.into_values().flatten().collect()
    }
}

impl Floor {
    /// The points of its edges.
    pub(crate) fn edges(&self) -> Vec<Edge> {
        self.edges_along(|_, _| vec![(0.0, 1.0)])
    }

    /// The points of its edges, spread along the parts of each that `parts` gives for the edge from one
    /// corner to another, as shares of its length.
    fn edges_along(&self, parts: impl Fn(DVec3, DVec3) -> Vec<(f64, f64)>) -> Vec<Edge> {
        let middle = self.middle();
        let mut edges = Vec::new();
        for (&a, &b) in self.corners.iter().zip(self.corners.iter().cycle().skip(1)) {
            let along = (b - a).with(Axis::Z, 0.0);
            let (way, length) = along.normalize();
            if length < SHORTEST {
                continue;
            }
            let side = DVec3::new(way.y(), -way.x(), 0.0);
            let out = if side.dot(middle - a) > 0.0 {
                -side
            } else {
                side
            };
            for (from, to) in parts(a, b) {
                let points = points_of(length * (to - from));
                for n in 0..points {
                    let share = from + (to - from) * (f64::from(n) + HALF) / f64::from(points);
                    edges.push(Edge {
                        at: a + (b - a) * share,
                        out,
                    });
                }
            }
        }
        edges
    }

    /// The points of it that a leap may land on: those by its edges, for the nearest edge of a long floor
    /// may be in reach where its middle and its corners are not, and its [`Floor::insides`].
    pub(crate) fn landings(&self) -> Vec<DVec3> {
        let middle = self.middle();
        let by_edges = self.edges().into_iter().map(|edge| {
            let (way, length) = (middle - edge.at).normalize();
            edge.at + way * length.min(LANDS_IN)
        });
        by_edges.chain(self.insides()).collect()
    }

    /// Points well inside it: one beside each corner and the middle.
    fn insides(&self) -> Vec<DVec3> {
        let middle = self.middle();
        let corners = self.corners.iter();
        corners
            .map(|&corner| corner + (middle - corner) * DRAWN_IN)
            .chain([middle])
            .collect()
    }

    /// The mean of its corners.
    pub(crate) fn middle(&self) -> DVec3 {
        let mut sum = DVec3::splat(0.0);
        let mut count = 0.0;
        for &corner in &self.corners {
            sum += corner;
            count += 1.0;
        }
        if count > 0.0 {
            sum * (1.0 / count)
        } else {
            sum
        }
    }
}

impl Areas {
    /// The points of the edges of `floor`, the top of a thing, along the parts where a player fits: a
    /// thing may be in an opening narrower than itself (NAV-5.4).
    pub(crate) fn edges_of(&self, floor: &Floor) -> Vec<Edge> {
        let middle = floor.middle();
        floor.edges_along(|a, b| {
            let (_, length) = (b - a).normalize();
            let count = points_every(length, PART);
            let share = |n: u32| f64::from(n) / f64::from(count);
            let mut parts: Vec<(f64, f64)> = Vec::new();
            for n in 0..count {
                let (from, to) = (share(n), share(n.saturating_add(1)));
                let edge = a + (b - a) * from.midpoint(to);
                let (inward, _) = (middle - edge).with(Axis::Z, 0.0).normalize();
                let over = edge + inward + DVec3::new(0.0, 0.0, 1.0);
                if self.at(over.to_f32()).is_none() {
                    continue;
                }
                match parts.last_mut() {
                    Some(last) if last.1 >= from => last.1 = to,
                    Some(_) | None => parts.push((from, to)),
                }
            }
            parts
        })
    }

    /// The point of `floor`, the top of a thing, nearest its middle where a player fits, `None` when it
    /// fits nowhere on it (NAV-5.2).
    pub(crate) fn stands_on(&self, floor: &Floor) -> Option<DVec3> {
        let middle = floor.middle();
        let edges = self.edges_of(floor).into_iter();
        let by_edges = edges.flat_map(|edge| BACK.map(|back| edge.at - edge.out * back));
        floor
            .insides()
            .into_iter()
            .chain(by_edges)
            .filter(|point| {
                self.at((*point + DVec3::new(0.0, 0.0, 1.0)).to_f32())
                    .is_some()
            })
            .min_by(|a, b| (*a - middle).length().total_cmp(&(*b - middle).length()))
    }

    /// The moves that may lead from each floor to another, for a player that the level moves by
    /// `motion` (NAV-2), in the order of the places they start from.
    #[must_use]
    pub fn moves(&self, motion: &Motion) -> Vec<Move> {
        let mut found = Proposed::default();
        let ground = Ground::new(self, Vec::new());
        for (id, floor) in self.named_floors() {
            for edge in floor.edges() {
                ground.step_out(id, &edge, &mut found);
                self.landings()
                    .leaps(&ground, id, &edge, motion, &mut found);
            }
        }
        self.swim_out(&mut found);
        found.into_moves()
    }
}

impl Ground<'_> {
    /// Where a player falling from `over` to a floor at `height` first swims.
    fn wet_above(&self, over: Vec3, height: f32) -> Option<Vec3> {
        let mut at = over;
        while at.z() > height {
            if self.areas.swims(at) {
                return Some(at);
            }
            at = at.with_z(at.z() - STEP_HEIGHT);
        }
        None
    }

    /// Where a player on `floor` stands, `back` from the point of its edge (NAV-2.2).
    fn stands_by(&self, floor: PlaceId, edge: &Edge, back: f64, way: DVec3) -> Option<Vec3> {
        let point = (edge.at - way * back).to_f32();
        // The floor may rise from its edge, and the opening over it may be hardly higher than a player.
        let height = [STEP_HEIGHT / 2.0, 1.0]
            .iter()
            .find_map(|up| self.floor_under(point.with_z(point.z() + up), BY_EDGE))?;
        let start = point.with_z(height + OVER);
        (self.place_at(start) == Some(floor)).then_some(start)
    }

    /// How high a player that jumps from `at` goes at most, under the ceiling there (NAV-2.4).
    fn room_over(&self, at: DVec3, motion: &Motion) -> f64 {
        let peak = JUMP_SPEED * JUMP_SPEED / (2.0 * motion.gravity.max(1.0));
        let stands = at.to_f32().with_z(at.to_f32().z() + OVER);
        let heights = std::iter::successors(Some(0.0_f32), |up| Some(up + ROOM_STEP));
        let mut free = heights
            .take_while(|&up| up < peak)
            .take_while(|&up| self.fits(stands.with_z(stands.z() + up)));
        let last = free.by_ref().last().unwrap_or(0.0);
        let is_clear = self.fits(stands.with_z(stands.z() + peak)) && last + ROOM_STEP >= peak;
        f64::from(if is_clear { peak } else { last })
    }

    /// Proposes the step, the jump or the fall out over `edge` (NAV-2.3).
    pub(crate) fn step_out(&self, floor: PlaceId, edge: &Edge, found: &mut Proposed) {
        let Some(start) = BACK
            .iter()
            .find_map(|&back| self.stands_by(floor, edge, back, edge.out))
        else {
            return;
        };
        for out in OUT {
            let point = (edge.at + edge.out * out).to_f32();
            // As high as it stands, up a step or up a jump: the lowest at which the player fits.
            let Some(over) = [1.0, STEP_HEIGHT, JUMP_RISE]
                .map(|up| point.with_z(point.z() + up))
                .into_iter()
                .find(|&over| self.fits(over))
            else {
                continue;
            };
            let Some(height) = self.floor_under(over, FALL) else {
                continue;
            };
            // One that falls into a liquid swims where it comes to it.
            let wet = self.wet_above(over, height);
            let end = wet.unwrap_or_else(|| over.with_z(height + OVER));
            let Some(to) = self.place_at(end).filter(|&to| to != floor) else {
                continue;
            };
            // On the very edge of a ledge a player that has struck its side slips off again.
            let further = end + (edge.out * FURTHER).to_f32();
            let jumps = Travel::over_edge(end.z() - start.z()) == Some(Travel::Jump);
            let goes_on = wet.is_none() && jumps && self.place_at(further) == Some(to);
            let end = if goes_on { further } else { end };
            let over = [(floor, to, start, end), (to, floor, end, start)];
            for (from, to, start, end) in over {
                if let Some(travel) = Travel::over_edge(end.z() - start.z()) {
                    found.add(Move {
                        from,
                        to,
                        travel,
                        start,
                        end,
                        edge: 0.0,
                        lands: Lands::AtEnd,
                    });
                }
                // Nobody steps back out of a liquid as onto a floor (NAV-2.6).
                if self.areas.swims(end) {
                    if self.areas.floor(floor).is_none() && start.z() - end.z() <= OUT_OF_WATER {
                        found.add(Move {
                            from: to,
                            to: floor,
                            travel: Travel::ClimbOut,
                            start: end,
                            end: start,
                            edge: 0.0,
                            lands: Lands::AtEnd,
                        });
                    }
                    break;
                }
            }
        }
    }
}

/// How far apart, in units, the heights are that the room over a jump is looked for at.
const ROOM_STEP: f32 = 8.0;

/// The places a leap may land on, by the square of the level they are in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Landings {
    squares: HashMap<[i32; 2], Vec<(PlaceId, DVec3)>>,
}

impl Landings {
    /// The points of each floor that a leap may land on, but those under water, where a
    /// player swims and does not land.
    pub(crate) fn of<'f>(
        areas: &Areas,
        floors: impl Iterator<Item = (PlaceId, &'f Floor)>,
    ) -> Self {
        let mut squares: HashMap<[i32; 2], Vec<(PlaceId, DVec3)>> = HashMap::new();
        for (id, floor) in floors {
            for point in floor.landings() {
                if areas.swims(point.to_f32()) {
                    continue;
                }
                let square = squares.entry(square(point)).or_default();
                square.push((id, point));
            }
        }
        Self { squares }
    }

    /// Proposes the leaps from `edge`, when there is a drop past it (NAV-2.4).
    pub(crate) fn leaps(
        &self,
        ground: &Ground<'_>,
        floor: PlaceId,
        edge: &Edge,
        motion: &Motion,
        found: &mut Proposed,
    ) {
        let past = (edge.at + edge.out * OUT.last().copied().unwrap_or(0.0)).to_f32();
        let over = past.with_z(past.z() + 1.0);
        let drops = ground.fits(over) && ground.floor_under(over, STEP_HEIGHT + 1.0).is_none();
        if !drops {
            return;
        }
        let room = ground.room_over(edge.at, motion);
        let mut leaps: Vec<(f64, PlaceId, Flight)> = Vec::new();
        let [x, y] = square(edge.at);
        for east in -SQUARES..=SQUARES {
            for north in -SQUARES..=SQUARES {
                let near = [x.saturating_add(east), y.saturating_add(north)];
                for &(landing, point) in self.squares.get(&near).into_iter().flatten() {
                    let way = (point - edge.at).with(Axis::Z, 0.0);
                    let length = way.length();
                    if landing == floor
                        || length < LEAP_LEAST
                        || way.dot(edge.out) < length * LEAP_ASIDE
                    {
                        continue;
                    }
                    if let Some(flight) = Flight::of(edge.at, point, room, motion) {
                        leaps.push((length, landing, flight));
                    }
                }
            }
        }
        leaps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut reached = BTreeSet::new();
        leaps.retain(|&(_, landing, _)| reached.insert(landing));
        for (length, to, flight) in leaps.into_iter().take(LEAPS) {
            if !flight.is_clear(ground) {
                continue;
            }
            let way = (flight.to - edge.at).with(Axis::Z, 0.0) * (1.0 / length);
            let run = RUN
                .iter()
                .find_map(|&run| Some((run, ground.stands_by(floor, edge, run, way)?)));
            let Some((run, start)) = run else { continue };
            found.add(Move {
                from: floor,
                to,
                travel: Travel::Leap,
                start,
                end: flight.to.to_f32(),
                edge: DVec3::splat(run).to_f32().x(),
                lands: Lands::AtEnd,
            });
        }
    }
}

fn square(point: DVec3) -> [i32; 2] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    let square = |part: f64| (part / SQUARE).floor() as i32;
    [square(point.x()), square(point.y())]
}

/// The flight of a running jump from one point to another.
struct Flight {
    from: DVec3,
    to: DVec3,
    /// How long it is in the air, in seconds.
    time: f64,
    gravity: f64,
    /// How high over the start it goes, and when it is there.
    highest: f64,
    turns: f64,
}

impl Flight {
    /// The flight with `room` over the start, `None` when a player at its top speed does not get there.
    fn of(from: DVec3, to: DVec3, room: f64, motion: &Motion) -> Option<Self> {
        let gravity = f64::from(motion.gravity);
        let up = f64::from(JUMP_SPEED);
        if gravity <= 0.0 {
            return None;
        }
        // A player that strikes the ceiling falls from there.
        let highest = (up * up / (2.0 * gravity)).min(room);
        let rise = to.z() - from.z();
        if highest < rise {
            return None;
        }
        let turns = (up - (up * up - 2.0 * gravity * highest).max(0.0).sqrt()) / gravity;
        let time = turns + (2.0 * (highest - rise) / gravity).sqrt();
        let across = (to - from).with(Axis::Z, 0.0).length();
        (across <= f64::from(motion.max_speed) * time).then_some(Self {
            from,
            to,
            time,
            gravity,
            highest,
            turns,
        })
    }

    /// How high it is over the start after `time`.
    fn height(&self, time: f64) -> f64 {
        if time < self.turns {
            f64::from(JUMP_SPEED) * time - self.gravity * time * time / 2.0
        } else {
            let falls = time - self.turns;
            self.highest - self.gravity * falls * falls / 2.0
        }
    }

    /// Whether the player fits all the way along it.
    fn is_clear(&self, ground: &Ground<'_>) -> bool {
        (1..FLIGHT_POINTS).all(|n| {
            let share = f64::from(n) / f64::from(FLIGHT_POINTS);
            let up = self.height(self.time * share);
            let along = self.from + (self.to - self.from) * share;
            let at = along.with(Axis::Z, self.from.z() + up + f64::from(OVER));
            ground.fits(at.to_f32())
        })
    }
}
