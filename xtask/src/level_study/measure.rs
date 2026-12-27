// SPDX-License-Identifier: GPL-3.0-or-later

//! What the level study measures of one level (L-241): its walls by direction, the faces each
//! place a player may stand at sees, its rooms and passages as its floors (NAV-1) make them, and
//! its entities on each skill. Each measure is a number for the level, which the study reduces
//! over a pack's levels; nothing of the level itself is kept.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet, VecDeque};

use qs_bsp::{BSP_CONTENTS_SKY, BSP_CONTENTS_SOLID, Bsp};
use qs_map::{Entity, MapFile};
use qs_nav::{Areas, PlaceId};
use qs_sim::Motion;
use qs_sim::spawn::{Deathmatch, Hexen2Play, Inhibit, PlayerClass};
use qs_units::Vec3;

/// How far up or down a face's normal points before it is a floor or a ceiling and no wall:
/// within about 45 degrees of upright, as `scripts/measure-textures.py` counts.
const LEVEL: f64 = 0.7;
/// How near upright a floor's normal is before it counts as flat, not sloped.
const FLAT: f64 = 0.999;
/// How many degrees from a heading a wall may be and still face it.
const HEADING_SLACK: f64 = 1.0;
/// The heading of a diagonal wall, in degrees from the axes.
const DIAGONAL: f64 = 45.0;
/// A right angle, in degrees.
const RIGHT_ANGLE: f64 = 90.0;

/// The spacing of the points taken of the floors.
const PACE: f64 = 16.0;
/// How far the player's origin is above its feet, `PLAYER_FEET` negated (`-24` in client.qc's
/// `setsize`).
const ORIGIN_HEIGHT: f64 = 24.0;
/// How far a place's neighbour on the lattice may stand above or below it and still be the
/// same floor: a step, `STEPSIZE` 18.
const SAME_FLOOR: f64 = 18.0;
/// A place whose space is narrower than this is in a passage; wider, in a room. The
/// generator's passages are 112 wide and its rooms at least 384.
const NARROW: f64 = 192.0;
/// The fewest places a room has: 32 places of 16 by 16 units, about 90 units square.
const ROOM_PLACES: usize = 32;
/// The fewest places a passage has.
const RUN_PLACES: usize = 8;
/// How far along a passage's clearances its middle stands: near the most, past the places by
/// its walls.
const MIDDLE: f64 = 0.9;
/// How many times longer than wide a narrow space is before it is a passage and not a doorway
/// or a ledge's end.
const PASSAGE_LENGTHS: f64 = 2.0;
/// The most leaves of a room tried for what it sees and is seen from.
const ROOM_LEAVES: usize = 16;
/// A passage bends when its places stray across its line by more than this many widths.
const BEND_WIDTHS: f64 = 1.5;
/// The fewest room steps before a room that one seeing it ahead of time must stand.
const SEEN_AHEAD: usize = 2;

/// How far up a ceiling is looked for, and the step it is looked for in.
const CEILING_REACH: f64 = 1024.0;
const CEILING_STEP: f64 = 8.0;
/// Every how many places a ceiling is measured.
const CEILING_EVERY: usize = 16;
/// The height of a storey of the level's floors, and the share of its places a band of that
/// height needs to count as a storey.
const STOREY: f64 = 128.0;
const STOREY_SHARE: f64 = 0.03;

/// The most leaves whose view is counted in one level, spread evenly over those reached.
const SIGHT_LEAVES: usize = 400;
/// The leaves one byte of a PVS row holds (BSP-6).
const BYTE_BITS: usize = 8;

/// The `spawnflags` bit of a monster that waits until it sees the player (`SPAWNFLAG_AMBUSH`,
/// ai.qc and Hexen II's).
const AMBUSH: i64 = 1;
/// `SPAWN_CRUCIFIED`, the zombie's flag for one that hangs on a wall (zombie.qc).
const CRUCIFIED: i64 = 1;
/// A light's brightness when its `light` key is missing (light's `DEFAULTLIGHTLEVEL`).
const DEFAULT_LIGHT: f64 = 300.0;
/// The `light` brightness below which a light is dim.
const DIM_LIGHT: f64 = 200.0;

/// The game a level is played in, which reads its BSP and its skill flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Game {
    /// Quake: `NOT_IN_EASY`, `NOT_IN_NORMAL` and `NOT_IN_HARD` (EDICT-8.4).
    Quake,
    /// Hexen II: its own flags, played as the Paladin (H2-13.8).
    Hexen2,
}

impl Game {
    /// What its server frees before spawning, on `skill`, in a single player game.
    const fn inhibit(self, skill: i32) -> Inhibit {
        match self {
            Self::Quake => Inhibit::Quake {
                deathmatch: Deathmatch::Off,
                skill,
            },
            Self::Hexen2 => Inhibit::Hexen2 {
                play: Hexen2Play::Single(PlayerClass::PALADIN),
                skill,
            },
        }
    }

    /// Whether an entity of `class` with spawnflags `bits` is a crucified zombie: Quake's
    /// `monster_zombie` with `SPAWN_CRUCIFIED`, which calls `zombie_cruc1` and never
    /// `walkmonster_start`, so `total_monsters` never counts it (id-Software/quake-rerelease-qc
    /// at 634eefab09a77eb7b5f5ca7078ba3d8784a91142, `quakec/monsters/zombie.qc` and
    /// `quakec/monsters.qc`). Hexen II has no such entity.
    fn crucified(self, class: &str, bits: i64) -> bool {
        match self {
            Self::Quake => class == "monster_zombie" && bits & CRUCIFIED != 0,
            Self::Hexen2 => false,
        }
    }

    /// The format its maps are read as.
    pub(crate) const fn format(self) -> qs_bsp::BspFormat {
        match self {
            Self::Quake => qs_bsp::BspFormat::Quake,
            Self::Hexen2 => qs_bsp::BspFormat::Hexen2,
        }
    }
}

/// The area of a level's walls by the way they face, in map units squared.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Walls {
    /// Walls along the axes.
    pub(crate) axis: f64,
    /// Walls at 45 degrees to them.
    pub(crate) diagonal: f64,
    /// Walls at any other heading, curves among them.
    pub(crate) other: f64,
    /// Floors and ceilings that are flat.
    pub(crate) flat: f64,
    /// Floors and ceilings that slope.
    pub(crate) sloped: f64,
}

impl Walls {
    /// Adds a face whose normal is `normal` and whose area is `area`.
    fn add(&mut self, normal: [f64; 3], area: f64) {
        let [x, y, z] = normal;
        if z.abs() >= LEVEL {
            if z.abs() >= FLAT {
                self.flat += area;
            } else {
                self.sloped += area;
            }
            return;
        }
        let heading = y.atan2(x).to_degrees().rem_euclid(RIGHT_ANGLE);
        let off_axis = heading.min(RIGHT_ANGLE - heading);
        if off_axis <= HEADING_SLACK {
            self.axis += area;
        } else if (heading - DIAGONAL).abs() <= HEADING_SLACK {
            self.diagonal += area;
        } else {
            self.other += area;
        }
    }

    /// Adds the polygon `points`, by its normal and area.
    fn add_polygon(&mut self, points: &[[f64; 3]]) {
        let normal = polygon_normal(points);
        let length = normal.iter().map(|c| c * c).sum::<f64>().sqrt();
        if length > 0.0 {
            self.add(normal.map(|c| c / length), length / 2.0);
        }
    }

    /// The walls of the world model of `bsp`.
    pub(crate) fn of_bsp(bsp: &Bsp<'_>) -> Self {
        let mut walls = Self::default();
        let Some(world) = bsp.models.first() else {
            return walls;
        };
        let faces = bsp.faces.iter().skip(world.firstface).take(world.numfaces);
        for face in faces {
            let points: Vec<[f64; 3]> = bsp
                .face_vertices(face)
                .iter()
                .map(|p| p.map(f64::from))
                .collect();
            walls.add_polygon(&points);
        }
        walls
    }

    /// The faces of the brushes of `map`, but those of tool textures no face is drawn with.
    pub(crate) fn of_map(map: &MapFile) -> Self {
        const TOOLS: &[&[u8]] = &[
            b"trigger",
            b"clip",
            b"skip",
            b"hint",
            b"hintskip",
            b"origin",
        ];
        let mut walls = Self::default();
        for brush in map.entities.iter().flat_map(|entity| entity.brushes()) {
            let polygons = brush.polygons();
            let tools: Vec<bool> = brush
                .faces
                .iter()
                .map(|face| {
                    TOOLS
                        .iter()
                        .any(|tool| face.texture().eq_ignore_ascii_case(tool))
                })
                .collect();
            let drawn =
                |n: usize| polygons.len() != tools.len() || !tools.get(n).copied().unwrap_or(false);
            for (n, polygon) in polygons.iter().enumerate() {
                if drawn(n) {
                    let points: Vec<[f64; 3]> = polygon.iter().map(|p| p.get()).collect();
                    walls.add_polygon(&points);
                }
            }
        }
        walls
    }

    /// The walls' area in all.
    fn of_walls(&self) -> f64 {
        self.axis + self.diagonal + self.other
    }

    /// The share of the walls' area along the axes, at 45 degrees and at other headings, and
    /// the share of floors and ceilings that slope; `None` with no walls.
    pub(crate) fn shares(&self) -> Option<[f64; 4]> {
        let walls = self.of_walls();
        let level = self.flat + self.sloped;
        (walls > 0.0 && level > 0.0).then(|| {
            [
                self.axis / walls,
                self.diagonal / walls,
                self.other / walls,
                self.sloped / level,
            ]
        })
    }
}

/// Twice the area of `points` along its normal: Newell's method.
fn polygon_normal(points: &[[f64; 3]]) -> [f64; 3] {
    let mut normal = [0.0; 3];
    for (n, a) in points.iter().enumerate() {
        let Some(b) = points.get(n.saturating_add(1)).or_else(|| points.first()) else {
            continue;
        };
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    normal
}

/// How many faces a player may see from the leaves the player reaches: each leaf's own faces
/// and those of every leaf its PVS holds, an upper bound on what `r_speeds` counts there.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sight {
    /// The count of each leaf measured.
    pub(crate) faces: Vec<f64>,
}

impl Sight {
    /// The faces seen from each of `leaves` of `bsp`, at most [`SIGHT_LEAVES`] of them spread
    /// evenly; `None` for a map with no visibility.
    pub(crate) fn of(bsp: &Bsp<'_>, leaves: &[usize]) -> Option<Self> {
        if bsp.visibility.is_empty() || leaves.is_empty() {
            return None;
        }
        let every = leaves.len().div_ceil(SIGHT_LEAVES).max(1);
        let faces = (leaves.iter().step_by(every))
            .filter_map(|&leaf| bsp.faces_seen(leaf).ok())
            .map(|seen| u32::try_from(seen).map_or(f64::MAX, f64::from))
            .collect();
        Some(Self { faces })
    }
}

/// A room or a passage: places of one kind that touch.
#[derive(Clone, Debug, Default, PartialEq)]
struct Part {
    /// Its places, by index.
    places: Vec<usize>,
    /// Whether it is narrow: a passage.
    kind: Span,
}

/// Whether a place is in a passage or a room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Span {
    /// Narrower than [`NARROW`].
    Narrow,
    /// As wide or wider.
    #[default]
    Wide,
}

/// The rooms and passages of a level, as its floors make them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    /// How many rooms.
    pub(crate) rooms: f64,
    /// The rooms' median floor area, in map units squared.
    pub(crate) room_area: f64,
    /// How many passages.
    pub(crate) passages: f64,
    /// The passages' median width and length.
    pub(crate) passage_width: f64,
    pub(crate) passage_length: f64,
    /// The share of passages that bend.
    pub(crate) bends: f64,
    /// The cycle rank of the graph of rooms: how many loops it has.
    pub(crate) loops: f64,
    /// The share of rooms with one way in.
    pub(crate) dead_ends: f64,
    /// The share of rooms on the shortest way from the start to the exit; `None` with no exit.
    pub(crate) main_route: Option<f64>,
    /// The share of rooms seen from a room at least two room steps before them.
    pub(crate) seen_ahead: f64,
    /// The median height from floor to ceiling.
    pub(crate) ceiling: f64,
    /// How many storeys its floors fill.
    pub(crate) storeys: f64,
    /// The height from the lowest floor to the highest, from the 5th to the 95th centile.
    pub(crate) rise: f64,
}

/// The points of a level's floors, by where they stand on the lattice.
#[derive(Default)]
struct Lattice {
    /// Each place's point.
    points: Vec<[f64; 3]>,
    /// The floor that each place is on.
    floors: Vec<PlaceId>,
    /// The places over each square of the lattice.
    squares: HashMap<[i64; 2], Vec<usize>>,
}

impl Lattice {
    /// The lattice of the floors of `areas` that are joined to the one nearest `start`, by a player's moves
    /// or by a teleporter from the first point of a pair in `teleports` to the second.
    fn of(areas: &Areas, start: Vec3, teleports: &[(Vec3, Vec3)]) -> Self {
        let mut all = Self::default();
        for (floor, _) in areas.named_floors() {
            for point in areas.points_over(floor, single(PACE)) {
                all.add(floor, point.get().map(f64::from));
            }
        }
        let mut joined = Joined::new(all.points.len());
        for (from, to) in all.moves(areas) {
            joined.join(from, to);
        }
        for &(from, to) in teleports {
            if let Some((from, to)) = all.nearest(from).zip(all.nearest(to)) {
                joined.join(from, to);
            }
        }
        let root = all.nearest(start).map(|place| joined.root(place));
        let mut kept = Self::default();
        for (place, (&floor, &point)) in all.floors.iter().zip(&all.points).enumerate() {
            if Some(joined.root(place)) == root {
                kept.add(floor, point);
            }
        }
        kept
    }

    /// Adds the place at `point` on `floor`.
    fn add(&mut self, floor: PlaceId, point: [f64; 3]) {
        let places = self.squares.entry(Self::square(point)).or_default();
        places.push(self.points.len());
        self.points.push(point);
        self.floors.push(floor);
    }

    /// The place nearest `to`; `None` when there is none.
    fn nearest(&self, to: Vec3) -> Option<usize> {
        self.nearest_of(0..self.points.len(), to)
    }

    /// The one of `places` nearest `to`.
    fn nearest_of(&self, places: impl Iterator<Item = usize>, to: Vec3) -> Option<usize> {
        let to = to.get().map(f64::from);
        let far = |place: &usize| {
            let point = self.points.get(*place);
            point.map_or(f64::INFINITY, |point| {
                point.iter().zip(to).map(|(a, b)| (a - b).powi(2)).sum()
            })
        };
        places.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The moves of a player from place to place: a step to each side, and those of `areas` over ledges
    /// and drops and through water (NAV-2), each from the place nearest its start to the one nearest its
    /// end.
    fn moves(&self, areas: &Areas) -> Vec<(usize, usize)> {
        let mut on: HashMap<PlaceId, Vec<usize>> = HashMap::new();
        for (place, &floor) in self.floors.iter().enumerate() {
            on.entry(floor).or_default().push(place);
        }
        let nearest =
            |floor: PlaceId, at: Vec3| self.nearest_of(on.get(&floor)?.iter().copied(), at);
        let steps = (0..self.points.len()).flat_map(|from| {
            self.around(from)
                .filter_map(move |(_, to)| Some((from, to?)))
        });
        let made = areas.reachabilities(&Motion::DECLARED);
        let made = made.iter().filter_map(|made| {
            Some((nearest(made.from, made.start)?, nearest(made.to, made.end)?))
        });
        steps.chain(made).collect()
    }

    /// The square `point` stands over.
    fn square(point: [f64; 3]) -> [i64; 2] {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a map's coordinates over the pace are far inside i64's range"
        )]
        let at = |c: f64| (c / PACE).floor() as i64;
        [at(point[0]), at(point[1])]
    }

    /// The place on the square `steps` from `place` on the same floor, if one is there.
    fn beside(&self, place: usize, [dx, dy]: [i64; 2]) -> Option<usize> {
        let point = *self.points.get(place)?;
        let [x, y] = Self::square(point);
        let found = self
            .squares
            .get(&[x.saturating_add(dx), y.saturating_add(dy)])?;
        found.iter().copied().find(|&other| {
            self.points
                .get(other)
                .is_some_and(|p| (p[2] - point[2]).abs() <= SAME_FLOOR)
        })
    }

    /// The places on the eight squares around `place` on its floor, each with its step.
    fn around(&self, place: usize) -> impl Iterator<Item = ([i64; 2], Option<usize>)> + '_ {
        const STEPS: [[i64; 2]; 8] = [
            [1, 0],
            [1, 1],
            [0, 1],
            [-1, 1],
            [-1, 0],
            [-1, -1],
            [0, -1],
            [1, -1],
        ];
        STEPS
            .into_iter()
            .map(move |step| (step, self.beside(place, step)))
    }

    /// Each place's distance to the nearest of `sources`, a place and a point on the floor's
    /// plane each, spread over the floor from place to place; infinite for a place none
    /// reaches. Each place keeps the point it is nearest, so the distance is a straight line.
    fn spread(&self, sources: Vec<(usize, [f64; 2])>) -> Vec<f64> {
        /// A place to visit: its distance's bits, which order as the distance does since no
        /// distance is negative; the place; and the point it is nearest, as bits.
        type Visit = Reverse<(u64, usize, [u64; 2])>;
        let mut distance = vec![f64::INFINITY; self.points.len()];
        let mut queue: BinaryHeap<Visit> = BinaryHeap::new();
        let offer =
            |place: usize, from: [f64; 2], distance: &mut [f64], queue: &mut BinaryHeap<Visit>| {
                let Some(&point) = self.points.get(place) else {
                    return;
                };
                let d = (point[0] - from[0]).hypot(point[1] - from[1]);
                if let Some(best) = distance.get_mut(place)
                    && d < *best
                {
                    *best = d;
                    queue.push(Reverse((d.to_bits(), place, from.map(f64::to_bits))));
                }
            };
        for (place, from) in sources {
            offer(place, from, &mut distance, &mut queue);
        }
        while let Some(Reverse((bits, place, from))) = queue.pop() {
            if distance
                .get(place)
                .is_none_or(|&best| f64::from_bits(bits) > best)
            {
                continue;
            }
            for (_, next) in self.around(place) {
                if let Some(next) = next {
                    offer(next, from.map(f64::from_bits), &mut distance, &mut queue);
                }
            }
        }
        distance
    }

    /// Each place's clearance: its distance to the nearest wall, a square with no floor beside
    /// it. The squares with no floor that touch make one shape; a shape under [`NARROW`] across
    /// both ways, a pillar or a crate standing on the floor, is no wall, so a pillared room is
    /// still a room.
    fn clearances(&self) -> Vec<f64> {
        let mut edges: Vec<(usize, [f64; 2], [i64; 2], f64)> = Vec::new();
        for (place, point) in self.points.iter().enumerate() {
            let [x, y] = Self::square(*point);
            for (step, beside) in self.around(place) {
                if beside.is_none() {
                    let [sx, sy] = step.map(|s| f64::from(i32::try_from(s).unwrap_or(0)));
                    let square = [x.saturating_add(step[0]), y.saturating_add(step[1])];
                    let at = [point[0] + sx * PACE, point[1] + sy * PACE];
                    edges.push((place, at, square, point[2]));
                }
            }
        }
        let mut by_square: HashMap<[i64; 2], Vec<usize>> = HashMap::new();
        for (n, &(_, _, square, _)) in edges.iter().enumerate() {
            by_square.entry(square).or_default().push(n);
        }
        let mut shapes = Joined::new(edges.len());
        for (n, &(_, _, [x, y], z)) in edges.iter().enumerate() {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let near = [x.saturating_add(dx), y.saturating_add(dy)];
                    for &other in by_square.get(&near).into_iter().flatten() {
                        if edges
                            .get(other)
                            .is_some_and(|e| (e.3 - z).abs() <= SAME_FLOOR)
                        {
                            shapes.join(n, other);
                        }
                    }
                }
            }
        }
        let mut extents: HashMap<usize, [i64; 4]> = HashMap::new();
        for (n, &(_, _, [x, y], _)) in edges.iter().enumerate() {
            let extent = extents.entry(shapes.root(n)).or_insert([x, x, y, y]);
            *extent = [
                extent[0].min(x),
                extent[1].max(x),
                extent[2].min(y),
                extent[3].max(y),
            ];
        }
        let across = |low: i64, high: i64| {
            f64::from(i32::try_from(high.saturating_sub(low)).unwrap_or(i32::MAX)) * PACE
        };
        let walls = edges
            .iter()
            .enumerate()
            .filter(|&(n, _)| {
                extents
                    .get(&shapes.root(n))
                    .is_some_and(|&[lx, hx, ly, hy]| {
                        across(lx, hx) >= NARROW || across(ly, hy) >= NARROW
                    })
            })
            .map(|(_, &(place, at, _, _))| (place, at))
            .collect();
        self.spread(walls)
    }

    /// Whether each place is in a room or a passage: in a room when a disc [`NARROW`] across,
    /// standing wholly on the floor, covers it. The discs are centred on the places with that
    /// much clearance.
    fn spans(&self, clearance: &[f64]) -> Vec<Span> {
        let reach = NARROW / 2.0;
        let centres = clearance
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c >= reach)
            .filter_map(|(place, _)| self.points.get(place).map(|p| (place, [p[0], p[1]])))
            .collect();
        self.spread(centres)
            .into_iter()
            .map(|d| if d <= reach { Span::Wide } else { Span::Narrow })
            .collect()
    }
}

/// The width of a passage whose places have the clearances `clearance`: twice the clearance
/// along its middle. The outer places stand a player's half width in from each wall and a
/// clearance counts to the square past them, so twice the middle's clearance is the width with
/// an odd count of places across and a pace short of it with an even one; half a pace splits
/// the difference.
fn passage_width(clearance: &mut [f64]) -> f64 {
    centile(clearance, MIDDLE).map_or(0.0, |c| 2.0 * c + PACE / 2.0)
}

/// A set of places joined, by the smallest of each set.
struct Joined(Vec<usize>);

impl Joined {
    /// `n` places, each alone.
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    /// The smallest place of the set `n` is in.
    fn root(&mut self, n: usize) -> usize {
        let mut at = n;
        while let Some(&up) = self.0.get(at) {
            if up == at {
                break;
            }
            at = up;
        }
        let mut walk = n;
        while let Some(up) = self.0.get_mut(walk) {
            let next = *up;
            *up = at;
            if next == walk {
                break;
            }
            walk = next;
        }
        at
    }

    /// Joins the sets of `a` and `b`.
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        let (low, high) = (a.min(b), a.max(b));
        if let Some(up) = self.0.get_mut(high) {
            *up = low;
        }
    }
}

/// The middle value of `values`, which it sorts; `None` with none.
pub(crate) fn median(values: &mut [f64]) -> Option<f64> {
    centile(values, 0.5)
}

/// The value `share` of the way through `values`, which it sorts; `None` with none.
pub(crate) fn centile(values: &mut [f64], share: f64) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let last = values.len().checked_sub(1)?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a share of a count of levels, rounded to a whole index within it"
    )]
    let at = ((last as f64) * share).round() as usize;
    values.get(at.min(last)).copied()
}

impl Layout {
    /// The layout of `bsp` from its floors, `areas`; with it, each leaf a place of them is in.
    pub(crate) fn of(bsp: &Bsp<'_>, start: Vec3, areas: &Areas) -> (Self, Vec<usize>) {
        let lattice = Lattice::of(areas, start, &teleports(bsp));
        let count = lattice.points.len();
        let clearance = lattice.clearances();
        let spans = lattice.spans(&clearance);
        let mut joined = Joined::new(count);
        let moves = lattice.moves(areas);
        for &(from, to) in &moves {
            if spans.get(from) == spans.get(to) {
                joined.join(from, to);
            }
        }
        let mut parts: HashMap<usize, Part> = HashMap::new();
        for n in 0..count {
            let root = joined.root(n);
            let part = parts.entry(root).or_default();
            part.places.push(n);
            part.kind = spans.get(n).copied().unwrap_or_default();
        }
        let layout = Self::of_parts(
            bsp,
            start,
            (&lattice, &clearance),
            &parts,
            &mut joined,
            &moves,
        );
        let mut leaves: Vec<usize> = lattice
            .points
            .iter()
            .filter_map(|p| bsp.point_in_leaf(p.map(single)))
            .collect::<HashSet<usize>>()
            .into_iter()
            .collect();
        leaves.sort_unstable();
        (layout, leaves)
    }

    /// The layout of the rooms and passages `parts` of the places of `lattice`, with their
    /// `clearance`, joined by `moves`.
    #[expect(
        clippy::too_many_lines,
        reason = "one pass from the parts to every measure of the rooms, which reads as one"
    )]
    fn of_parts(
        bsp: &Bsp<'_>,
        start: Vec3,
        (lattice, clearance): (&Lattice, &[f64]),
        parts: &HashMap<usize, Part>,
        joined: &mut Joined,
        moves: &[(usize, usize)],
    ) -> Self {
        let room_of: HashMap<usize, usize> = parts
            .iter()
            .filter(|(_, part)| part.kind == Span::Wide && part.places.len() >= ROOM_PLACES)
            .map(|(&root, _)| root)
            .enumerate()
            .map(|(room, root)| (root, room))
            .collect();
        let rooms = room_of.len();
        // The parts that are not rooms join the rooms they touch: a room reaches another
        // through passages and small spaces between.
        let mut touching: HashMap<usize, HashSet<usize>> = HashMap::new();
        for &(from, to) in moves {
            let (a, b) = (joined.root(from), joined.root(to));
            if a != b {
                touching.entry(a).or_default().insert(b);
                touching.entry(b).or_default().insert(a);
            }
        }
        let mut edges: HashSet<(usize, usize)> = HashSet::new();
        for (&root, &room) in &room_of {
            let mut seen: HashSet<usize> = HashSet::from([root]);
            let mut queue: VecDeque<usize> =
                touching.get(&root).into_iter().flatten().copied().collect();
            while let Some(part) = queue.pop_front() {
                if !seen.insert(part) {
                    continue;
                }
                if let Some(&other) = room_of.get(&part) {
                    if other != room {
                        edges.insert((room.min(other), room.max(other)));
                    }
                    continue;
                }
                queue.extend(touching.get(&part).into_iter().flatten().copied());
            }
        }
        let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); rooms];
        for &(a, b) in &edges {
            if let Some(list) = neighbours.get_mut(a) {
                list.push(b);
            }
            if let Some(list) = neighbours.get_mut(b) {
                list.push(a);
            }
        }
        let components = Self::components(&neighbours);
        let as_f64 = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
        let loops = as_f64(edges.len().saturating_add(components).saturating_sub(rooms));
        let dead = neighbours.iter().filter(|list| list.len() == 1).count();
        let share = |n: usize| {
            if rooms == 0 {
                0.0
            } else {
                as_f64(n) / as_f64(rooms)
            }
        };

        let mut next: Vec<Vec<usize>> = vec![Vec::new(); lattice.points.len()];
        for &(from, to) in moves {
            if let Some(list) = next.get_mut(from) {
                list.push(to);
            }
        }
        // The room of the place nearest `point`; from a passage or a small space, the first
        // room a player walking out of it comes to.
        let room_at = |point: Vec3, joined: &mut Joined| -> Option<usize> {
            let nearest = lattice
                .points
                .iter()
                .enumerate()
                .min_by(|a, b| {
                    let d = |p: &[f64; 3]| {
                        p.iter()
                            .zip(point.get())
                            .map(|(&a, b)| (a - f64::from(b)).powi(2))
                            .sum::<f64>()
                    };
                    d(a.1).total_cmp(&d(b.1))
                })
                .map(|(n, _)| n)?;
            let mut seen: HashSet<usize> = HashSet::from([nearest]);
            let mut queue = VecDeque::from([nearest]);
            while let Some(place) = queue.pop_front() {
                if let Some(&room) = room_of.get(&joined.root(place)) {
                    return Some(room);
                }
                for &to in next.get(place).into_iter().flatten() {
                    if seen.insert(to) {
                        queue.push_back(to);
                    }
                }
            }
            None
        };
        let start = room_at(start, joined);
        let distances = start.map(|start| Self::distances(&neighbours, start));
        let main_route = match (exit_point(bsp), &distances) {
            (Some(exit), Some(distances)) => room_at(exit, joined)
                .and_then(|exit| distances.get(exit).copied().flatten())
                .map(|steps| share(steps.saturating_add(1))),
            _ => None,
        };

        let room_leaves: HashMap<usize, Vec<usize>> = room_of
            .iter()
            .filter_map(|(&root, &room)| {
                let places = &parts.get(&root)?.places;
                let every = places.len().div_ceil(ROOM_LEAVES).max(1);
                let mut leaves: Vec<usize> = places
                    .iter()
                    .step_by(every)
                    .filter_map(|&n| lattice.points.get(n))
                    .filter_map(|p| bsp.point_in_leaf(p.map(single)))
                    .collect();
                leaves.sort_unstable();
                leaves.dedup();
                Some((room, leaves))
            })
            .collect();
        let mut rows: HashMap<usize, Vec<u8>> = HashMap::new();
        let mut sees = |from: usize, to: usize| -> bool {
            let Some(bit) = to.checked_sub(1) else {
                return false;
            };
            let row = rows
                .entry(from)
                .or_insert_with(|| bsp.leaf_pvs(from).unwrap_or_default());
            let (Some(byte), Some(shift)) =
                (bit.checked_div(BYTE_BITS), bit.checked_rem(BYTE_BITS))
            else {
                return false;
            };
            row.get(byte).is_some_and(|b| b & (1 << shift) != 0)
        };
        let seen_ahead = distances.as_ref().map_or(0, |distances| {
            (0..rooms)
                .filter(|&room| {
                    let (Some(Some(far)), Some(seen)) =
                        (distances.get(room), room_leaves.get(&room))
                    else {
                        return false;
                    };
                    (0..rooms).any(|other| {
                        let before = distances
                            .get(other)
                            .copied()
                            .flatten()
                            .is_some_and(|near| near.saturating_add(SEEN_AHEAD) <= *far);
                        before
                            && room_leaves.get(&other).is_some_and(|from| {
                                from.iter().any(|&f| seen.iter().any(|&t| sees(f, t)))
                            })
                    })
                })
                .count()
        });

        let mut areas: Vec<f64> = room_of
            .keys()
            .filter_map(|root| parts.get(root))
            .map(|part| as_f64(part.places.len()) * PACE * PACE)
            .collect();
        let runs: Vec<&Part> = parts
            .values()
            .filter(|part| part.kind == Span::Narrow && part.places.len() >= RUN_PLACES)
            .collect();
        let mut widths = Vec::new();
        let mut lengths = Vec::new();
        let mut bent = 0_usize;
        let mut passages = 0_usize;
        for run in &runs {
            let mut across: Vec<f64> = run
                .places
                .iter()
                .filter_map(|&n| clearance.get(n).copied())
                .collect();
            let width = passage_width(&mut across);
            let points: Vec<[f64; 2]> = run
                .places
                .iter()
                .filter_map(|&n| lattice.points.get(n).map(|p| [p[0], p[1]]))
                .collect();
            let (length, stray) = line_spread(&points);
            if length < width * PASSAGE_LENGTHS {
                continue;
            }
            passages = passages.saturating_add(1);
            widths.push(width);
            lengths.push(length);
            if stray > width * BEND_WIDTHS {
                bent = bent.saturating_add(1);
            }
        }
        let (ceiling, storeys, rise) = Self::heights(bsp, lattice);
        Self {
            rooms: as_f64(rooms),
            room_area: median(&mut areas).unwrap_or(0.0),
            passages: as_f64(passages),
            passage_width: median(&mut widths).unwrap_or(0.0),
            passage_length: median(&mut lengths).unwrap_or(0.0),
            bends: if passages == 0 {
                0.0
            } else {
                as_f64(bent) / as_f64(passages)
            },
            loops,
            dead_ends: share(dead),
            main_route,
            seen_ahead: share(seen_ahead),
            ceiling,
            storeys,
            rise,
        }
    }

    /// How many separate groups the rooms of `neighbours` make.
    fn components(neighbours: &[Vec<usize>]) -> usize {
        let mut joined = Joined::new(neighbours.len());
        for (a, list) in neighbours.iter().enumerate() {
            for &b in list {
                joined.join(a, b);
            }
        }
        (0..neighbours.len())
            .filter(|&n| joined.root(n) == n)
            .count()
    }

    /// The room steps from `start` to each room of `neighbours`, `None` for one not reached.
    fn distances(neighbours: &[Vec<usize>], start: usize) -> Vec<Option<usize>> {
        let mut distances = vec![None; neighbours.len()];
        let mut queue = VecDeque::from([(start, 0_usize)]);
        while let Some((room, steps)) = queue.pop_front() {
            let Some(slot) = distances.get_mut(room) else {
                continue;
            };
            if slot.is_some() {
                continue;
            }
            *slot = Some(steps);
            for &next in neighbours.get(room).into_iter().flatten() {
                queue.push_back((next, steps.saturating_add(1)));
            }
        }
        distances
    }

    /// The median height from floor to ceiling over every [`CEILING_EVERY`]th place, how many
    /// storeys of [`STOREY`] the floors fill, and the rise from the lowest floors to the
    /// highest.
    fn heights(bsp: &Bsp<'_>, lattice: &Lattice) -> (f64, f64, f64) {
        let mut ceilings: Vec<f64> = lattice
            .points
            .iter()
            .step_by(CEILING_EVERY)
            .filter_map(|&point| ceiling_above(bsp, point))
            .collect();
        let mut floors: Vec<f64> = lattice
            .points
            .iter()
            .map(|p| p[2] - ORIGIN_HEIGHT)
            .collect();
        let low = centile(&mut floors, 0.05).unwrap_or(0.0);
        let high = centile(&mut floors, 0.95).unwrap_or(0.0);
        let mut bands: HashMap<i64, usize> = HashMap::new();
        for floor in &floors {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a height over a storey is far inside i64's range"
            )]
            let band = (floor / STOREY).floor() as i64;
            let count = bands.entry(band).or_default();
            *count = count.saturating_add(1);
        }
        let total = floors.len();
        let storeys = bands
            .values()
            .filter(|&&n| {
                let share = f64::from(u32::try_from(n).unwrap_or(u32::MAX))
                    / f64::from(u32::try_from(total).unwrap_or(u32::MAX)).max(1.0);
                share >= STOREY_SHARE
            })
            .count();
        (
            median(&mut ceilings).unwrap_or(0.0),
            f64::from(u32::try_from(storeys).unwrap_or(u32::MAX)),
            high - low,
        )
    }
}

/// A position in the game's single precision.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the game holds positions in single precision"
)]
const fn single(value: f64) -> f32 {
    value as f32
}

/// How far above the floor under `origin` the ceiling over it is: the first solid or sky
/// straight up, `None` past [`CEILING_REACH`].
fn ceiling_above(bsp: &Bsp<'_>, origin: [f64; 3]) -> Option<f64> {
    let mut up = 0.0;
    while up <= CEILING_REACH {
        let at = [origin[0], origin[1], origin[2] + up].map(single);
        let contents = bsp.leafs.get(bsp.point_in_leaf(at)?)?.contents;
        if contents == BSP_CONTENTS_SOLID || contents == BSP_CONTENTS_SKY {
            return Some(up + ORIGIN_HEIGHT);
        }
        up += CEILING_STEP;
    }
    None
}

/// The length of `points` along their main line, and how far they spread across it.
fn line_spread(points: &[[f64; 2]]) -> (f64, f64) {
    let n = f64::from(u32::try_from(points.len()).unwrap_or(u32::MAX));
    if n < 2.0 {
        return (0.0, 0.0);
    }
    let [mx, my] = points
        .iter()
        .fold([0.0, 0.0], |[x, y], p| [x + p[0] / n, y + p[1] / n]);
    let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
    for p in points {
        let (dx, dy) = (p[0] - mx, p[1] - my);
        xx += dx * dx;
        yy += dy * dy;
        xy += dx * dy;
    }
    let angle = 0.5 * (2.0 * xy).atan2(xx - yy);
    let (along, across) = ([angle.cos(), angle.sin()], [-angle.sin(), angle.cos()]);
    let spread = |axis: [f64; 2]| {
        let values = points
            .iter()
            .map(|p| (p[0] - mx) * axis[0] + (p[1] - my) * axis[1]);
        let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| {
            (l.min(v), h.max(v))
        });
        high - low
    };
    (spread(along) + PACE, spread(across))
}

/// Where the first `info_player_start` of `bsp` stands: the single player start.
fn start_point(bsp: &Bsp<'_>) -> Option<Vec3> {
    let map = MapFile::parse(bsp.entities()).ok()?;
    let mut entities = map.entities.iter();
    origin(entities.find(|entity| entity.classname() == Some(b"info_player_start"))?)
}

/// The point that the `origin` of `entity` names.
fn origin(entity: &Entity) -> Option<Vec3> {
    let text = std::str::from_utf8(entity.value(b"origin")?).ok()?;
    let mut parts = text.split_whitespace().map(|part| part.parse::<f32>().ok());
    Some(Vec3::new(parts.next()??, parts.next()??, parts.next()??))
}

/// The middle of the brush model of `entity` in `bsp`.
fn middle(bsp: &Bsp<'_>, entity: &Entity) -> Option<Vec3> {
    let model = entity.value(b"model")?.strip_prefix(b"*")?;
    let index: usize = std::str::from_utf8(model).ok()?.parse().ok()?;
    let found = bsp.models.get(index)?;
    Some(Vec3::from(found.mins).midpoint(Vec3::from(found.maxs)))
}

/// The middle of the first `trigger_changelevel`'s model in `bsp`.
fn exit_point(bsp: &Bsp<'_>) -> Option<Vec3> {
    let map = MapFile::parse(bsp.entities()).ok()?;
    let mut entities = map.entities.iter();
    middle(
        bsp,
        entities.find(|entity| entity.classname() == Some(b"trigger_changelevel"))?,
    )
}

/// The middle of each `trigger_teleport` in `bsp`, with the point it sends a player to.
fn teleports(bsp: &Bsp<'_>) -> Vec<(Vec3, Vec3)> {
    let Ok(map) = MapFile::parse(bsp.entities()) else {
        return Vec::new();
    };
    let leads = |entity: &Entity| {
        let target = entity.value(b"target")?;
        let mut entities = map.entities.iter();
        let to = entities.find(|to| to.value(b"targetname") == Some(target))?;
        Some((middle(bsp, entity)?, origin(to)?))
    };
    map.entities
        .iter()
        .filter(|entity| entity.classname() == Some(b"trigger_teleport"))
        .filter_map(leads)
        .collect()
}

/// A count on easy, normal and hard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BySkill {
    /// On easy, skill 0.
    pub(crate) easy: f64,
    /// On normal, skill 1.
    pub(crate) normal: f64,
    /// On hard, skill 2.
    pub(crate) hard: f64,
}

impl BySkill {
    /// The count on `skill`.
    const fn on(&mut self, skill: Skill) -> &mut f64 {
        match skill {
            Skill::Easy => &mut self.easy,
            Skill::Normal => &mut self.normal,
            Skill::Hard => &mut self.hard,
        }
    }
}

/// A skill a level is counted on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Skill {
    /// 0.
    Easy,
    /// 1.
    Normal,
    /// 2.
    Hard,
}

impl Skill {
    /// The three.
    const ALL: [Self; 3] = [Self::Easy, Self::Normal, Self::Hard];

    /// The `skill` setting.
    const fn level(self) -> i32 {
        match self {
            Self::Easy => 0,
            Self::Normal => 1,
            Self::Hard => 2,
        }
    }
}

/// What a level holds on each skill.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Entities {
    /// The monsters on each skill.
    pub(crate) monsters: BySkill,
    /// The share of normal's monsters that wait in ambush.
    pub(crate) ambush: f64,
    /// Items and weapons on normal, for each monster.
    pub(crate) items_per_monster: f64,
    /// Secrets, keys, doors, plats and buttons on normal.
    pub(crate) secrets: f64,
    pub(crate) keys: f64,
    pub(crate) doors: f64,
    pub(crate) plats: f64,
    pub(crate) buttons: f64,
    /// Lights, the share that are dim, and the share with a style (flicker, pulse and the
    /// like).
    pub(crate) lights: f64,
    pub(crate) dim: f64,
    pub(crate) styled: f64,
    /// How many monsters of each class on normal.
    pub(crate) kinds: BTreeMap<String, f64>,
}

impl Entities {
    /// The entities of the lump `lump` in `game`; `None` for a lump that does not parse.
    pub(crate) fn of(lump: &[u8], game: Game) -> Option<Self> {
        let map = MapFile::parse(lump).ok()?;
        let read = |entity: &qs_map::Entity, key: &[u8]| -> Option<f64> {
            std::str::from_utf8(entity.value(key)?)
                .ok()?
                .trim()
                .parse()
                .ok()
        };
        let mut found = Self::default();
        let mut normal_monsters = 0.0;
        let mut ambushed = 0.0;
        let mut items = 0.0;
        let mut light_count = 0.0;
        let mut dim = 0.0;
        let mut styled = 0.0;
        for entity in &map.entities {
            let Some(class) = entity.classname() else {
                continue;
            };
            let class = String::from_utf8_lossy(class).to_lowercase();
            let flags = read(entity, b"spawnflags").unwrap_or(0.0);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "spawnflags are read as the engine truncates them"
            )]
            let bits = flags as i64;
            if class.starts_with("light") {
                light_count += 1.0;
                if read(entity, b"light").unwrap_or(DEFAULT_LIGHT) < DIM_LIGHT {
                    dim += 1.0;
                }
                if read(entity, b"style").is_some_and(|style| style > 0.0) {
                    styled += 1.0;
                }
            }
            // The engine spawns a crucified zombie, but it hangs on a wall and is no monster.
            if game.crucified(&class, bits) {
                continue;
            }
            for skill in Skill::ALL {
                if game.inhibit(skill.level()).inhibits(single(flags)) {
                    continue;
                }
                let normal = skill == Skill::Normal;
                if class.starts_with("monster_") {
                    *found.monsters.on(skill) += 1.0;
                    if normal {
                        normal_monsters += 1.0;
                        *found.kinds.entry(class.clone()).or_default() += 1.0;
                        if bits & AMBUSH != 0 {
                            ambushed += 1.0;
                        }
                    }
                }
                if !normal {
                    continue;
                }
                let is = |prefixes: &[&str]| prefixes.iter().any(|p| class.starts_with(p));
                if is(&["item_", "weapon_", "art_", "wp_"]) && !class.contains("key") {
                    items += 1.0;
                }
                if class.contains("key") && is(&["item_"]) {
                    found.keys += 1.0;
                }
                if class == "trigger_secret" {
                    found.secrets += 1.0;
                }
                if class.starts_with("func_door") {
                    found.doors += 1.0;
                }
                if class == "func_plat" {
                    found.plats += 1.0;
                }
                if class == "func_button" {
                    found.buttons += 1.0;
                }
            }
        }
        let per = |a: f64, b: f64| if b > 0.0 { a / b } else { 0.0 };
        found.ambush = per(ambushed, normal_monsters);
        found.items_per_monster = per(items, normal_monsters);
        found.lights = light_count;
        found.dim = per(dim, light_count);
        found.styled = per(styled, light_count);
        Some(found)
    }
}

/// The texture names no face is drawn with, and those of the sky and of liquids, which are not
/// a room's walls and take no light (`SURF_DRAWSKY`, `SURF_DRAWTURB`).
const UNLIT_TEXTURES: &[&[u8]] = &[b"trigger", b"clip", b"skip", b"hint", b"sky"];
const LIQUID_MARK: u8 = b'*';
/// Where among a level's lit faces, by their samples, its dark faces end and its bright faces
/// start.
const DARK_SHARE: f64 = 0.1;
const BRIGHT_SHARE: f64 = 0.9;

/// What a level's surfaces are painted with and how brightly they are lit.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Surfaces {
    /// The textures its world's faces are drawn with.
    pub(crate) textures: f64,
    /// The share of its walls' area painted with the texture most of them are painted with.
    pub(crate) top_wall: f64,
    /// The mean of its world's light samples of the first style, 0 to 255.
    pub(crate) light: f64,
    /// The light of its faces at the 10th centile of their samples: how dark its darkest tenth
    /// is.
    pub(crate) dark: f64,
    /// The light of its faces at the 90th centile of their samples: how bright its brightest
    /// tenth is.
    pub(crate) bright: f64,
}

impl Surfaces {
    /// The surfaces of the world model of `bsp`; `None` with no lit face.
    pub(crate) fn of(bsp: &Bsp<'_>) -> Option<Self> {
        let world = bsp.models.first()?;
        let mut names: HashSet<Vec<u8>> = HashSet::new();
        let mut walls: HashMap<Vec<u8>, f64> = HashMap::new();
        let mut lit: Vec<(f64, f64)> = Vec::new();
        for face in bsp.faces.iter().skip(world.firstface).take(world.numfaces) {
            let Some(name) = bsp
                .texinfo
                .get(face.texinfo)
                .and_then(|info| info.texture)
                .and_then(|n| bsp.textures.get(n))
                .and_then(Option::as_ref)
                .map(|texture| texture.name.to_ascii_lowercase())
            else {
                continue;
            };
            if name.first() == Some(&LIQUID_MARK)
                || UNLIT_TEXTURES.iter().any(|tool| name.starts_with(tool))
            {
                continue;
            }
            let points: Vec<[f64; 3]> = bsp
                .face_vertices(face)
                .iter()
                .map(|p| p.map(f64::from))
                .collect();
            let normal = polygon_normal(&points);
            let length = normal.iter().map(|c| c * c).sum::<f64>().sqrt();
            if length > 0.0 && (normal[2] / length).abs() < LEVEL {
                *walls.entry(name.clone()).or_default() += length / 2.0;
            }
            names.insert(name);
            let [width, height] = face.lightmap_size;
            let first = width.saturating_mul(height);
            if face.styles.first() == Some(&0)
                && first > 0
                && let Some(samples) = bsp.face_samples(face).and_then(|s| s.get(..first))
            {
                let count = f64::from(u32::try_from(first).ok()?);
                let sum: f64 = samples.iter().map(|&b| f64::from(b)).sum();
                lit.push((sum / count, count));
            }
        }
        let all_walls: f64 = walls.values().sum();
        let top_wall = walls.values().copied().fold(0.0, f64::max);
        let samples: f64 = lit.iter().map(|&(_, n)| n).sum();
        if samples <= 0.0 || all_walls <= 0.0 {
            return None;
        }
        let light = lit.iter().map(|&(mean, n)| mean * n).sum::<f64>() / samples;
        lit.sort_by(|a, b| a.0.total_cmp(&b.0));
        let at = |share: f64| {
            let mut seen = 0.0;
            let mut light = 0.0;
            for &(mean, n) in &lit {
                seen += n;
                light = mean;
                if seen >= samples * share {
                    break;
                }
            }
            light
        };
        let (dark, bright) = (at(DARK_SHARE), at(BRIGHT_SHARE));
        Some(Self {
            textures: f64::from(u32::try_from(names.len()).ok()?),
            top_wall: top_wall / all_walls,
            light,
            dark,
            bright,
        })
    }
}

/// Everything measured of one level.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Level {
    /// Its walls.
    pub(crate) walls: Walls,
    /// What may be seen from where a player goes; `None` with no visibility.
    pub(crate) sight: Option<Sight>,
    /// Its rooms and passages; `None` with no player start.
    pub(crate) layout: Option<Layout>,
    /// Its entities; `None` when its lump does not parse.
    pub(crate) entities: Option<Entities>,
    /// Its surfaces' textures and light; `None` with no lit face.
    pub(crate) surfaces: Option<Surfaces>,
}

impl Level {
    /// Whether it is a single player level: one with a monster on hard.
    pub(crate) fn single_player(&self) -> bool {
        self.entities
            .as_ref()
            .is_some_and(|e| e.monsters.hard > 0.0)
    }

    /// Measures `bsp`, a level of `game`.
    pub(crate) fn of(bsp: &Bsp<'_>, game: Game) -> Self {
        let walls = Walls::of_bsp(bsp);
        let entities = Entities::of(bsp.entities(), game);
        // What a player sees is measured only of a level that a player starts in.
        let (layout, sight) = match (start_point(bsp), Areas::of(bsp)) {
            (Some(start), Ok(areas)) if !areas.floors().is_empty() => {
                let (layout, leaves) = Layout::of(bsp, start, &areas);
                (Some(layout), Sight::of(bsp, &leaves))
            }
            _ => (None, None),
        };
        Self {
            walls,
            sight,
            layout,
            entities,
            surfaces: Surfaces::of(bsp),
        }
    }
}

#[cfg(test)]
mod tests;
