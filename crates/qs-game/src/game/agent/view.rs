// SPDX-License-Identifier: GPL-3.0-or-later

//! What the player sees (`docs/spec/agent-play.md`, AGPLAY-5): the places of the bots' graph in
//! sight, each visited or not, and the turbulent surfaces in sight, so an agent plays a level
//! by discovery.
//!
//! Implements AGPLAY-5.

use std::collections::{BTreeMap, BTreeSet};

use qc_builtins::math::anglemod;
use qc_progs::Progs;
use qs_bots::{Avoid, Graph, Mode, Place};
use qs_bridge::Look;
use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_client::Client;
use qs_sim::collision::Solid;
use qs_sim::{Body, CLIENT_EDICT, PLAYER_FEET, World, WorldError};
use qs_units::{Bounds, Vec3};
use serde_json::{Value, json};

use super::super::Game;
use super::digest::Listing;
use super::until::{box_distance, vector};

/// The side of a cube the level is cut into (AGPLAY-5.2, `AGPLAY_VIEW_CELL`).
pub(crate) const VIEW_CELL: f32 = 128.0;

/// The side of a cube in a close look (AGPLAY-5.9, `AGPLAY_CLOSE_CELL`).
pub(crate) const CLOSE_CELL: f32 = 32.0;

/// The side of the cubes `look` lists places by.
const fn side(look: Look) -> f32 {
    match look {
        Look::Wide => VIEW_CELL,
        Look::Close => CLOSE_CELL,
    }
}

/// How short of a surface's middle a line may stop and still see it (AGPLAY-5.4,
/// `AGPLAY_SURFACE_REACH`).
pub(crate) const SURFACE_REACH: f32 = 8.0;

/// How far a cube's middle is from its lowest corner along each axis, in cubes (AGPLAY-5.2).
const TO_MIDDLE: f32 = 0.5;

/// The first byte of a turbulent texture's name (AGPLAY-5.4).
const TURBULENT: u8 = b'*';

/// How far above the player's origin its weapons fire from (AGPLAY-5.6, `AGPLAY_GUN_HEIGHT`).
pub(crate) const GUN_HEIGHT: f32 = 16.0;

/// Degrees in a whole turn, which a yaw is given within (AGPLAY-5.7).
const FULL_TURN: f32 = 360.0;

/// Degrees in half a turn, the farthest two angles are apart (AGPLAY-5.7).
const HALF_TURN: f32 = 180.0;

/// How many whole degrees either side of an angle the turn that aims at it is looked for among
/// (AGPLAY-5.7, `AGPLAY_AIM_SEARCH`): two of a move's byte steps, `360/256` degrees each, and one
/// for the whole degree an angle is cut to first.
const AIM_SEARCH: i16 = 4;

/// An angle of the view a turn sets (AGPLAY-5.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    /// Up and down, which a move carries as it is set.
    Pitch,
    /// Round, which the client's `CL_AdjustAngles` keeps within a whole turn with `anglemod`
    /// before a move carries it (INPUT-2.3).
    Yaw,
}

impl Axis {
    /// Whole degrees `turn` on this axis as a turn is given: a yaw within a whole turn.
    fn given(self, turn: f32) -> f32 {
        match self {
            Self::Pitch => turn,
            Self::Yaw => turn.rem_euclid(FULL_TURN),
        }
    }

    /// The angle the client's move holds once a turn sets `turn` on this axis.
    fn held(self, turn: f32) -> f32 {
        match self {
            Self::Pitch => turn,
            Self::Yaw => anglemod(turn),
        }
    }
}

/// Whether a shot from the player's gun would reach a foe it sees (AGPLAY-5.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shot {
    /// The line from the gun meets the foe first, or nothing.
    Clear,
    /// The line from the gun meets something else first: a ledge, a wall or another body.
    Blocked,
}

impl Shot {
    /// The shot along the line `hit` traced to `foe`.
    pub(super) fn of(hit: &qs_sim::LineHit, foe: usize) -> Self {
        if hit.point.is_none() || hit.edict.map(|e| e.index()) == Some(foe) {
            Self::Clear
        } else {
            Self::Blocked
        }
    }

    /// The name the digest gives it.
    const fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Blocked => "blocked",
        }
    }
}

/// A cube of the level, by its place along each axis from the map's origin (AGPLAY-5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Cell([i32; 3]);

impl Cell {
    /// The cube, of those of `look`, that `point` is in.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "AGPLAY-5.2: a floored float saturates into i32, and a level's cubes fit"
    )]
    fn of(point: Vec3, look: Look) -> Self {
        Self(point.get().map(|axis| (axis / side(look)).floor() as i32))
    }

    /// Its middle, a cube of `look`.
    #[expect(
        clippy::cast_precision_loss,
        reason = "AGPLAY-5.2: a level's cubes are numbered far inside f32's whole numbers"
    )]
    fn middle(self, look: Look) -> Vec3 {
        Vec3::from(self.0.map(|n| (n as f32 + TO_MIDDLE) * side(look)))
    }
}

/// The kind of a turbulent surface, by its texture's name (AGPLAY-5.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SurfaceKind {
    Teleport,
    Lava,
    Slime,
    Water,
}

impl SurfaceKind {
    /// The kind of a texture named `name`, `None` when it is not turbulent.
    fn of(name: &[u8]) -> Option<Self> {
        let rest = name.strip_prefix(&[TURBULENT])?;
        let starts = |prefix: &[u8]| {
            rest.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        };
        Some(if starts(b"tele") {
            Self::Teleport
        } else if starts(b"lava") {
            Self::Lava
        } else if starts(b"slime") {
            Self::Slime
        } else {
            Self::Water
        })
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Teleport => "teleport",
            Self::Lava => "lava",
            Self::Slime => "slime",
            Self::Water => "water",
        }
    }
}

/// Whether a place hurts a player standing there (BOT-2.4); a cube is seen by a dry place in it
/// before one that hurts (AGPLAY-5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Footing {
    Dry,
    /// Dry, on a door, train, plat or button, which may be away.
    Borne,
    Hurts,
}

/// The point that stands for a cube, and what is there.
#[derive(Clone, Copy, Debug)]
struct Seen<K> {
    what: K,
    point: Vec3,
}

/// A place of the graph that stands for a cube.
#[derive(Clone, Copy, Debug)]
struct Stand {
    footing: Footing,
    place: Place,
}

/// The cubes of a level's graph and of its turbulent surfaces, each with the point that stands
/// for it (AGPLAY-5.2, AGPLAY-5.4), made once the graph is.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sights {
    /// In cube order, the places of a cube in the order they stand for it.
    wide: Vec<Seen<Stand>>,
    /// As `wide`, for the cubes of a close look.
    close: Vec<Seen<Stand>>,
    surfaces: Vec<Seen<SurfaceKind>>,
    /// The cube of a wide look that each flight ends in, with where the flights there start, one
    /// for each cube of a close look (AGPLAY-5.10); in cube order.
    flights: BTreeMap<Cell, Vec<Vec3>>,
}

impl Sights {
    /// The sights of `graph`, and of the world's faces in `bsp`, a map of `format`.
    pub(crate) fn of(graph: &Graph, bsp: &[u8], format: BspFormat) -> Self {
        Self {
            wide: Self::places(graph, Look::Wide),
            close: Self::places(graph, Look::Close),
            surfaces: Self::surfaces(bsp, format),
            flights: Self::flights(graph),
        }
    }

    /// Where the flights of `graph` start, by the cube of a wide look each ends in, a flight within
    /// one cube left out.
    fn flights(graph: &Graph) -> BTreeMap<Cell, Vec<Vec3>> {
        let mut feet: BTreeMap<(Cell, Cell), Vec3> = BTreeMap::new();
        for (from, to) in graph.flights() {
            let (Some(from), Some(to)) = (graph.point(from), graph.point(to)) else {
                continue;
            };
            let end = Cell::of(to, Look::Wide);
            if Cell::of(from, Look::Wide) == end {
                continue;
            }
            let start = Cell::of(from, Look::Close);
            let off = |at: Vec3| (at - start.middle(Look::Close)).length();
            feet.entry((end, start))
                .and_modify(|kept| {
                    let nearer = off(from).total_cmp(&off(*kept));
                    let order = nearer.then_with(|| from.z().total_cmp(&kept.z()));
                    if order.is_lt() {
                        *kept = from;
                    }
                })
                .or_insert(from);
        }
        let mut flights: BTreeMap<Cell, Vec<Vec3>> = BTreeMap::new();
        for ((end, _), from) in feet {
            flights.entry(end).or_default().push(from);
        }
        flights
    }

    /// The places of `graph` that stand for the cubes of `look`.
    fn places(graph: &Graph, look: Look) -> Vec<Seen<Stand>> {
        let mut places: Vec<InCube<(Cell, Footing), (Vec3, Place)>> = Vec::new();
        for place in (0..graph.len()).filter_map(|n| graph.place(n)) {
            if let Some(point) = graph.point(place) {
                let cell = Cell::of(point, look);
                let footing = if graph.hurts(place) {
                    Footing::Hurts
                } else if graph.is_borne(place) {
                    Footing::Borne
                } else {
                    Footing::Dry
                };
                let off = (point - cell.middle(look)).length();
                places.push(((cell, footing), off, (point, place)));
            }
        }
        // Of a cube's places, one on a floor and one that something that moves bears are both kept,
        // as the second may be away: first of them the one that stands for it when both are there.
        let mut places = nearest_middles(places);
        places.sort_by(|((a, on_a), (at_a, _)), ((b, on_b), (at_b, _))| {
            let hurts = |footing: &Footing| *footing == Footing::Hurts;
            let off = |cell: &Cell, at: &Vec3| (*at - cell.middle(look)).length();
            a.cmp(b)
                .then(hurts(on_a).cmp(&hurts(on_b)))
                .then(off(a, at_a).total_cmp(&off(b, at_b)))
        });
        places
            .into_iter()
            .map(|((_, footing), (point, place))| Seen {
                what: Stand { footing, place },
                point,
            })
            .collect()
    }

    /// The turbulent surfaces of the world's faces in `bsp`, a map of `format` (AGPLAY-5.4).
    fn surfaces(bsp: &[u8], format: BspFormat) -> Vec<Seen<SurfaceKind>> {
        let mut surfaces: Vec<((SurfaceKind, Cell), f32, Vec3)> = Vec::new();
        if let Ok(map) = Bsp::read_format(bsp, BspLoader::default(), format, &[]) {
            let world = map.models.first();
            let faces = world.map_or(0..0, |model| {
                model.firstface..model.firstface.saturating_add(model.numfaces)
            });
            for face in map.faces.get(faces).unwrap_or_default() {
                let kind = map
                    .texinfo
                    .get(face.texinfo)
                    .and_then(|info| info.texture)
                    .and_then(|n| map.textures.get(n))
                    .and_then(Option::as_ref)
                    .and_then(|texture| SurfaceKind::of(&texture.name));
                let corners: Vec<Vec3> = map
                    .face_vertices(face)
                    .into_iter()
                    .map(Vec3::from)
                    .collect();
                if let (Some(kind), Some(middle)) = (kind, mean(&corners)) {
                    let cell = Cell::of(middle, Look::Wide);
                    let off = (middle - cell.middle(Look::Wide)).length();
                    surfaces.push(((kind, cell), off, middle));
                }
            }
        }
        nearest_middles(surfaces)
            .into_iter()
            .map(|((what, _), point)| Seen { what, point })
            .collect()
    }

    /// The view from the player's eye in `world` of what `listing` asks for, with `visited`
    /// the cubes it has been in and `away` what the level's movers keep a route out of now
    /// (AGPLAY-5.2, AGPLAY-5.4, AGPLAY-5.9).
    pub(super) fn view(
        &self,
        world: &mut World,
        progs: &Progs<'_>,
        visited: &Visited,
        away: &Avoid,
        Listing { radius, look }: Listing,
    ) -> Value {
        let player = |world: &World, name: &str| {
            vector(world.edict_field(progs, CLIENT_EDICT, name).as_ref())
        };
        let (Some(origin), Some(view_ofs)) = (player(world, "origin"), player(world, "view_ofs"))
        else {
            return json!({ "places": [], "surfaces": [] });
        };
        let (origin, view_ofs) = (origin, view_ofs);
        let raised = |point: Vec3| point + view_ofs;
        let eye = raised(origin);
        let within = |point: Vec3| f64::from((origin - point).length()) <= radius;
        let mut things = world.bodies(progs);
        things.retain(qs_sim::Body::is_thing);
        let cubes = match look {
            Look::Wide => &self.wide,
            Look::Close => &self.close,
        };
        let in_sight = |world: &mut World, point: Vec3| {
            within(point)
                && world
                    .sight_line(progs, eye, raised(point))
                    .is_ok_and(|hit| hit.point.is_none())
        };
        // AGPLAY-5.10: a wind in sight shows where it leads.
        let led_to: BTreeSet<Cell> = self
            .flights
            .iter()
            .filter(|(_, feet)| feet.iter().any(|&foot| in_sight(world, foot)))
            .map(|(&end, _)| end)
            .collect();
        let is_led_to = |point: Vec3| led_to.contains(&Cell::of(point, Look::Wide));
        let mut free: Vec<_> = cubes
            .iter()
            .filter(|seen| within(seen.point) || is_led_to(seen.point))
            .filter(|seen| !away.keeps_out(seen.what.place))
            .collect();
        free.dedup_by_key(|seen| Cell::of(seen.point, look));
        // AGPLAY-5.2: a place a thing stands on is none to walk to.
        let is_free = |point: Vec3| {
            let feet = point.with_z(point.z() - PLAYER_FEET);
            !things
                .iter()
                .any(|thing| thing.blocks_at(world.collision(), feet, 0.0))
        };
        free.retain(|seen| is_free(seen.point));
        let mut places = Vec::new();
        for seen in free {
            if is_led_to(seen.point) || in_sight(world, seen.point) {
                let visited = visited.holds(seen.point, look);
                places.push((
                    (origin - seen.point).length(),
                    seen.point,
                    json!({ "visited": visited, "hurts": seen.what.footing == Footing::Hurts }),
                ));
            }
        }
        let mut surfaces = Vec::new();
        for seen in &self.surfaces {
            if within(seen.point)
                && world.sight_line(progs, eye, seen.point).is_ok_and(|hit| {
                    hit.point
                        .is_none_or(|stop| (stop - seen.point).length() <= SURFACE_REACH)
                })
            {
                surfaces.push((
                    (origin - seen.point).length(),
                    seen.point,
                    json!({ "kind": seen.what.name() }),
                ));
            }
        }
        json!({ "places": listed(places), "surfaces": listed(surfaces) })
    }
}

/// The cubes the player has been in on the level (AGPLAY-5.3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Visited {
    wide: BTreeSet<Cell>,
    close: BTreeSet<Cell>,
}

impl Visited {
    /// The player's origin was at `origin` after a frame's read.
    pub(crate) fn stood(&mut self, origin: Vec3) {
        self.wide.insert(Cell::of(origin, Look::Wide));
        self.close.insert(Cell::of(origin, Look::Close));
    }

    /// Whether the player was in the cube of `look` that `point` is in.
    fn holds(&self, point: Vec3, look: Look) -> bool {
        match look {
            Look::Wide => &self.wide,
            Look::Close => &self.close,
        }
        .contains(&Cell::of(point, look))
    }

    /// A level loaded: nothing of it is visited yet.
    pub(crate) fn forget(&mut self) {
        self.wide.clear();
        self.close.clear();
    }
}

/// A point in a cube: the cube and what else tells one group of points from another, how far the
/// point is from the cube's middle, and the point.
type InCube<K, P> = (K, f32, P);

/// For each cube, the point in it nearest its middle, ties to the first; in cube order.
fn nearest_middles<K: Ord + Copy, P>(mut points: Vec<InCube<K, P>>) -> Vec<(K, P)> {
    points.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut kept: Vec<(K, P)> = Vec::new();
    for (key, _, point) in points {
        if kept.last().is_none_or(|(last, _)| *last != key) {
            kept.push((key, point));
        }
    }
    kept
}

/// `found`, each with its distance and point, nearest first then by point, as the digest
/// lists them: its own fields with `point` and `distance`.
fn listed(mut found: Vec<(f32, Vec3, Value)>) -> Vec<Value> {
    found.sort_by(|a, b| {
        a.0.total_cmp(&b.0).then_with(|| {
            a.1.get()
                .iter()
                .zip(&b.1.get())
                .map(|(x, y)| x.total_cmp(y))
                .find(|order| order.is_ne())
                .unwrap_or(core::cmp::Ordering::Equal)
        })
    });
    found
        .into_iter()
        .map(|(away, point, mut fields)| {
            if let Some(object) = fields.as_object_mut() {
                object.insert("point".to_owned(), json!(point));
                object.insert("distance".to_owned(), json!(away));
            }
            fields
        })
        .collect()
}

/// The mean of `points`, `None` when there are none.
#[expect(
    clippy::cast_precision_loss,
    reason = "AGPLAY-5.4: a face has a handful of corners"
)]
fn mean(points: &[Vec3]) -> Option<Vec3> {
    if points.is_empty() {
        return None;
    }
    let count = points.len() as f32;
    let sum = points.iter().fold(Vec3::ZERO, |sum, &point| sum + point);
    Some(sum.map(|axis| axis / count))
}

impl Game {
    /// The foes the player sees (AGPLAY-5.5): those a bot in its place would see (BOT-3.2) that
    /// the player also sees by looking round (AGPLAY-2.9), so `foes` lists none `entities` does
    /// not, and a walk ends on no foe the player cannot see.
    pub(super) fn foes_in_sight(
        &mut self,
        progs: &Progs<'_>,
        client: &Client,
        me: &Body,
        bodies: &[Body],
    ) -> Result<Vec<usize>, WorldError> {
        let seen = Mode::of(&self.world).foes_seen(&mut self.world, progs, me, bodies)?;
        let [x, y, z] = me.origin.get();
        let [a, b, c] = me.view_ofs.get();
        let eye = [x + a, y + b, z + c];
        Ok(seen
            .into_iter()
            .filter(|&foe| self.player_sees(progs, client, Vec3::from(eye), foe))
            .collect())
    }

    /// How the player's gun, edict `me` firing from `gun`, is laid on edict `target`, the
    /// middle of whose box is `middle`: whether a shot reaches it (AGPLAY-5.6), and the pitch and
    /// yaw a `turn` `to` sets that point the gun nearest its middle once a move carries them
    /// (AGPLAY-5.7).
    pub(super) fn gun_on(
        &mut self,
        progs: &Progs<'_>,
        (me, gun): (usize, Vec3),
        target: usize,
        middle: Vec3,
    ) -> (Option<&'static str>, [f32; 2]) {
        let shot = match self.world.trace_line_past(progs, gun, middle, me) {
            Ok(hit) => Some(Shot::of(&hit, target).name()),
            Err(error) => {
                tracing::warn!(%error, "the player's shot was not traced");
                None
            }
        };
        let [x, y, z] = (middle - gun).get();
        let pitch = -z.atan2(x.hypot(y)).to_degrees();
        let yaw = y.atan2(x).to_degrees();
        let aim = [
            self.turn_toward(pitch, Axis::Pitch),
            self.turn_toward(yaw, Axis::Yaw),
        ];
        (shot, aim)
    }

    /// The whole degrees a `turn` `to` sets on `axis` that a move carries nearest `angle`
    /// (AGPLAY-5.7): the server reads a move's angles in steps (`SV_ReadClientMove`), so the
    /// angle a turn asks for is not always the one the gun points along.
    fn turn_toward(&self, angle: f32, axis: Axis) -> f32 {
        let off = |turn: f32| {
            let [carried, _, _] = self.world.move_angles([axis.held(turn), 0.0, 0.0]);
            ((carried - angle + HALF_TURN).rem_euclid(FULL_TURN) - HALF_TURN).abs()
        };
        let whole = angle.round();
        (-AIM_SEARCH..=AIM_SEARCH)
            .map(|step| axis.given(whole + f32::from(step)))
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            .unwrap_or(whole)
    }

    /// The view of the digest, of what `listing` asks for (AGPLAY-5.1): `null` while the graph is made or
    /// when the map gives none, the sights made of the graph the first time they are asked for,
    /// and the foes in sight (AGPLAY-5.5).
    pub(super) fn view(&mut self, progs: &Progs<'_>, client: &Client, listing: Listing) -> Value {
        if self.bot_graph.is_some() {
            return Value::Null;
        }
        let Some(graph) = self.bots.graph() else {
            return Value::Null;
        };
        let format = self.world.bsp_format();
        let sights = self
            .agent
            .sights
            .get_or_insert_with(|| Sights::of(graph, &self.map_bsp, format));
        let bodies = self.world.bodies(progs);
        let away = bodies
            .iter()
            .find(|body| body.number == CLIENT_EDICT)
            .map_or_default(|me| qs_bots::movers_away(graph, &bodies, me));
        let visited = &self.agent.visited;
        let mut view = sights.view(&mut self.world, progs, visited, &away, listing);
        let mut foes: Vec<Value> = Vec::new();
        if let Some(me) = bodies.iter().find(|body| body.number == CLIENT_EDICT) {
            let seen = self
                .foes_in_sight(progs, client, me, &bodies)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "the player's sight was not traced");
                    Vec::new()
                });
            let gun = me.origin.with_z(me.origin.z() + GUN_HEIGHT);
            for foe in seen
                .into_iter()
                .filter_map(|number| bodies.iter().find(|body| body.number == number))
            {
                let middle = foe.abs.mins().midpoint(foe.abs.maxs());
                let (shot, aim) = self.gun_on(progs, (me.number, gun), foe.number, middle);
                // AGPLAY-4.13.
                self.agent.listed.insert(foe.number);
                foes.push(json!({
                    "edict": foe.number,
                    "classname": String::from_utf8_lossy(&foe.classname),
                    "health": foe.health,
                    "middle": middle,
                    "distance": box_distance(me.origin, Bounds::new(foe.abs.mins(), foe.abs.maxs())),
                    "shot": shot,
                    "aim": aim,
                    // AGPLAY-5.8.
                    "blocks": Solid::from_float(foe.solid).clips(),
                }));
            }
        }
        if let Some(object) = view.as_object_mut() {
            object.insert("foes".to_owned(), json!(foes));
        }
        view
    }

    /// The cube the player stands in after a frame's read, visited once the graph is made
    /// (AGPLAY-5.3).
    pub(super) fn mark_visited(&mut self) {
        if self.bot_graph.is_some() || self.bots.graph().is_none() {
            return;
        }
        if let Ok(Some(place)) = self.with_progs(|game, progs| game.player_place(progs)) {
            self.agent.visited.stood(place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, mean};
    use qs_bridge::Look;
    use qs_units::Vec3;

    // spec AGPLAY-5.2, AGPLAY-5.9: a cube's middle is half a cube past its corner on each axis, on either
    // side of the origin
    #[test]
    fn a_cube_has_its_middle_half_a_cube_in() {
        assert_eq!(
            Cell::of(Vec3::new(130.0, 0.0, -1.0), Look::Wide).middle(Look::Wide),
            Vec3::new(192.0, 64.0, -64.0)
        );
        assert_eq!(
            Cell::of(Vec3::new(130.0, 0.0, -1.0), Look::Close).middle(Look::Close),
            Vec3::new(144.0, 16.0, -16.0)
        );
        assert_eq!(
            Cell::of(Vec3::new(-256.0, 255.0, 128.0), Look::Wide).middle(Look::Wide),
            Vec3::new(-192.0, 192.0, 192.0)
        );
    }

    // spec AGPLAY-5.2: places are ordered by their straight distance from the player
    #[test]
    fn distance_is_straight_along_every_axis() {
        assert_eq!(
            (Vec3::new(1.0, 2.0, 3.0) - Vec3::new(4.0, 6.0, 3.0)).length(),
            5.0
        );
        assert_eq!(
            (Vec3::new(0.0, 3.0, 4.0) - Vec3::new(0.0, 0.0, 0.0)).length(),
            5.0
        );
        assert_eq!(
            (Vec3::new(2.0, 0.0, 1.0) - Vec3::new(-1.0, 0.0, 5.0)).length(),
            5.0
        );
    }

    // spec AGPLAY-5.4: a surface's point is the middle of its face's corners, and a face with
    // none has no point
    #[test]
    fn a_face_has_the_mean_of_its_corners() {
        assert_eq!(
            mean(&[Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 4.0, 6.0)]),
            Some(Vec3::new(1.0, 2.0, 3.0))
        );
        assert_eq!(mean(&[]), None);
    }
}
