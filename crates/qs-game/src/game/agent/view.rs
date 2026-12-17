// SPDX-License-Identifier: GPL-3.0-or-later

//! What the player sees (`docs/spec/agent-play.md`, AGPLAY-5): the places of the bots' graph in
//! sight, each visited or not, and the turbulent surfaces in sight, so an agent plays a level
//! by discovery.
//!
//! Implements AGPLAY-5.

use std::collections::BTreeSet;

use qc_builtins::math::anglemod;
use qc_progs::Progs;
use qs_bots::{Graph, Mode};
use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_client::Client;
use qs_sim::{Body, CLIENT_EDICT, World, WorldError};
use serde_json::{Value, json};

use super::super::Game;
use super::until::{box_distance, vector};

/// The side of a cube the level is cut into (AGPLAY-5.2, `AGPLAY_VIEW_CELL`).
pub(crate) const VIEW_CELL: f32 = 128.0;

/// How far a player's feet are below a place of the graph (BOT-2.4).
const FEET_BELOW: f32 = 24.0;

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
enum Shot {
    /// The line from the gun meets the foe first, or nothing.
    Clear,
    /// The line from the gun meets something else first: a ledge, a wall or another body.
    Blocked,
}

impl Shot {
    /// The shot along the line `hit` traced to `foe`.
    fn of(hit: &qs_sim::LineHit, foe: usize) -> Self {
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
    /// The cube `point` is in.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "AGPLAY-5.2: a floored float saturates into i32, and a level's cubes fit"
    )]
    fn of(point: [f32; 3]) -> Self {
        Self(point.map(|axis| (axis / VIEW_CELL).floor() as i32))
    }

    /// Its middle.
    #[expect(
        clippy::cast_precision_loss,
        reason = "AGPLAY-5.2: a level's cubes are numbered far inside f32's whole numbers"
    )]
    fn middle(self) -> [f32; 3] {
        self.0.map(|n| (n as f32 + TO_MIDDLE) * VIEW_CELL)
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
    Hurts,
}

/// A cube's point that stands for it: a place of the graph, or a surface's middle.
#[derive(Clone, Copy, Debug)]
struct Seen<K> {
    what: K,
    point: [f32; 3],
}

/// The cubes of a level's graph and of its turbulent surfaces, each with the point that stands
/// for it (AGPLAY-5.2, AGPLAY-5.4), made once the graph is.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sights {
    places: Vec<Seen<Footing>>,
    surfaces: Vec<Seen<SurfaceKind>>,
}

impl Sights {
    /// The sights of `graph`, and of the world's faces in `bsp`, a map of `format`.
    pub(crate) fn of(graph: &Graph, bsp: &[u8], format: BspFormat) -> Self {
        let mut places: Vec<((Cell, Footing), f32, [f32; 3])> = Vec::new();
        for place in (0..graph.len()).filter_map(|n| graph.place(n)) {
            if let Some(point) = graph.point(place) {
                let cell = Cell::of(point);
                let footing = if graph.hurts(place) {
                    Footing::Hurts
                } else {
                    Footing::Dry
                };
                places.push(((cell, footing), distance(point, cell.middle()), point));
            }
        }
        let mut places = nearest_middles(places);
        places.dedup_by_key(|((cell, _), _)| *cell);
        let mut surfaces: Vec<((SurfaceKind, Cell), f32, [f32; 3])> = Vec::new();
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
                let corners = map.face_vertices(face);
                if let (Some(kind), Some(middle)) = (kind, mean(&corners)) {
                    let cell = Cell::of(middle);
                    surfaces.push(((kind, cell), distance(middle, cell.middle()), middle));
                }
            }
        }
        Self {
            places: places
                .into_iter()
                .map(|((_, what), point)| Seen { what, point })
                .collect(),
            surfaces: nearest_middles(surfaces)
                .into_iter()
                .map(|((what, _), point)| Seen { what, point })
                .collect(),
        }
    }

    /// The view from the player's eye in `world` within `radius` of its origin, with `visited`
    /// the cubes it has been in (AGPLAY-5.2, AGPLAY-5.4).
    pub(crate) fn view(
        &self,
        world: &mut World,
        progs: &Progs<'_>,
        visited: &Visited,
        radius: f64,
    ) -> Value {
        let player = |world: &World, name: &str| {
            vector(world.edict_field(progs, CLIENT_EDICT, name).as_ref())
        };
        let (Some(origin), Some(view_ofs)) = (player(world, "origin"), player(world, "view_ofs"))
        else {
            return json!({ "places": [], "surfaces": [] });
        };
        let raised = |point: [f32; 3]| {
            [
                point[0] + view_ofs[0],
                point[1] + view_ofs[1],
                point[2] + view_ofs[2],
            ]
        };
        let eye = raised(origin);
        let within = |point: [f32; 3]| f64::from(distance(origin, point)) <= radius;
        let mut things = world.bodies(progs);
        things.retain(qs_sim::Body::is_thing);
        // AGPLAY-5.2: a place a thing stands on is none to walk to.
        let is_free = |[x, y, z]: [f32; 3]| {
            let feet = [x, y, z - FEET_BELOW];
            !things
                .iter()
                .any(|thing| thing.blocks_at(world.collision(), feet, 0.0))
        };
        let free: Vec<_> = self
            .places
            .iter()
            .filter(|seen| within(seen.point) && is_free(seen.point))
            .collect();
        let mut places = Vec::new();
        for seen in free {
            if world
                .sight_line(progs, eye, raised(seen.point))
                .is_ok_and(|hit| hit.point.is_none())
            {
                let visited = visited.cells.contains(&Cell::of(seen.point));
                places.push((
                    distance(origin, seen.point),
                    seen.point,
                    json!({ "visited": visited, "hurts": seen.what == Footing::Hurts }),
                ));
            }
        }
        let mut surfaces = Vec::new();
        for seen in &self.surfaces {
            if within(seen.point)
                && world.sight_line(progs, eye, seen.point).is_ok_and(|hit| {
                    hit.point
                        .is_none_or(|stop| distance(stop, seen.point) <= SURFACE_REACH)
                })
            {
                surfaces.push((
                    distance(origin, seen.point),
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
    cells: BTreeSet<Cell>,
}

impl Visited {
    /// The player's origin was at `origin` after a frame's read.
    pub(crate) fn stood(&mut self, origin: [f32; 3]) {
        self.cells.insert(Cell::of(origin));
    }

    /// A level loaded: nothing of it is visited yet.
    pub(crate) fn forget(&mut self) {
        self.cells.clear();
    }
}

/// For each cube, the point in it nearest its middle, ties to the first; in cube order.
fn nearest_middles<K: Ord + Copy>(mut points: Vec<(K, f32, [f32; 3])>) -> Vec<(K, [f32; 3])> {
    points.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut kept: Vec<(K, [f32; 3])> = Vec::new();
    for (key, _, point) in points {
        if kept.last().is_none_or(|(last, _)| *last != key) {
            kept.push((key, point));
        }
    }
    kept
}

/// `found`, each with its distance and point, nearest first then by point, as the digest
/// lists them: its own fields with `point` and `distance`.
fn listed(mut found: Vec<(f32, [f32; 3], Value)>) -> Vec<Value> {
    found.sort_by(|a, b| {
        a.0.total_cmp(&b.0).then_with(|| {
            a.1.iter()
                .zip(&b.1)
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

/// The straight distance from `a` to `b`.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let [x, y, z] = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (x * x + y * y + z * z).sqrt()
}

/// The mean of `points`, `None` when there are none.
#[expect(
    clippy::cast_precision_loss,
    reason = "AGPLAY-5.4: a face has a handful of corners"
)]
fn mean(points: &[[f32; 3]]) -> Option<[f32; 3]> {
    if points.is_empty() {
        return None;
    }
    let count = points.len() as f32;
    let sum = points.iter().fold([0.0_f32, 0.0, 0.0], |sum, point| {
        [sum[0] + point[0], sum[1] + point[1], sum[2] + point[2]]
    });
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
        let [x, y, z] = me.origin;
        let [a, b, c] = me.view_ofs;
        let eye = [x + a, y + b, z + c];
        Ok(seen
            .into_iter()
            .filter(|&foe| self.player_sees(progs, client, eye, foe))
            .collect())
    }

    /// How the player's gun, edict `me` firing from `gun`, is laid on edict `target`, the
    /// middle of whose box is `middle`: whether a shot reaches it (AGPLAY-5.6), and the pitch and
    /// yaw a `turn` `to` sets that point the gun nearest its middle once a move carries them
    /// (AGPLAY-5.7).
    pub(super) fn gun_on(
        &mut self,
        progs: &Progs<'_>,
        (me, gun): (usize, [f32; 3]),
        target: usize,
        middle: [f32; 3],
    ) -> (Option<&'static str>, [f32; 2]) {
        let shot = match self.world.trace_line_past(progs, gun, middle, me) {
            Ok(hit) => Some(Shot::of(&hit, target).name()),
            Err(error) => {
                tracing::warn!(%error, "the player's shot was not traced");
                None
            }
        };
        let [x, y, z] = [middle[0] - gun[0], middle[1] - gun[1], middle[2] - gun[2]];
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

    /// The view of the digest within `radius` (AGPLAY-5.1): `null` while the graph is made or
    /// when the map gives none, the sights made of the graph the first time they are asked for,
    /// and the foes in sight (AGPLAY-5.5).
    pub(super) fn view(&mut self, progs: &Progs<'_>, client: &Client, radius: f64) -> Value {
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
        let mut view = sights.view(&mut self.world, progs, &self.agent.visited, radius);
        let bodies = self.world.bodies(progs);
        let mut foes: Vec<Value> = Vec::new();
        if let Some(me) = bodies.iter().find(|body| body.number == CLIENT_EDICT) {
            let seen = self
                .foes_in_sight(progs, client, me, &bodies)
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "the player's sight was not traced");
                    Vec::new()
                });
            let gun = [me.origin[0], me.origin[1], me.origin[2] + GUN_HEIGHT];
            for foe in seen
                .into_iter()
                .filter_map(|number| bodies.iter().find(|body| body.number == number))
            {
                let ([low_x, low_y, low_z], [high_x, high_y, high_z]) = (foe.absmin, foe.absmax);
                let middle = [
                    (low_x + high_x) / 2.0,
                    (low_y + high_y) / 2.0,
                    (low_z + high_z) / 2.0,
                ];
                let (shot, aim) = self.gun_on(progs, (me.number, gun), foe.number, middle);
                // AGPLAY-4.13.
                self.agent.listed.insert(foe.number);
                foes.push(json!({
                    "edict": foe.number,
                    "classname": String::from_utf8_lossy(&foe.classname),
                    "health": foe.health,
                    "middle": middle,
                    "distance": box_distance(me.origin, foe.absmin, foe.absmax),
                    "shot": shot,
                    "aim": aim,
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
    use super::{Cell, distance, mean};

    // spec AGPLAY-5.2: a cube's middle is half a cube past its corner on each axis, on either
    // side of the origin
    #[test]
    fn a_cube_has_its_middle_half_a_cube_in() {
        assert_eq!(Cell::of([130.0, 0.0, -1.0]).middle(), [192.0, 64.0, -64.0]);
        assert_eq!(
            Cell::of([-256.0, 255.0, 128.0]).middle(),
            [-192.0, 192.0, 192.0]
        );
    }

    // spec AGPLAY-5.2: places are ordered by their straight distance from the player
    #[test]
    fn distance_is_straight_along_every_axis() {
        assert_eq!(distance([1.0, 2.0, 3.0], [4.0, 6.0, 3.0]), 5.0);
        assert_eq!(distance([0.0, 3.0, 4.0], [0.0, 0.0, 0.0]), 5.0);
        assert_eq!(distance([2.0, 0.0, 1.0], [-1.0, 0.0, 5.0]), 5.0);
    }

    // spec AGPLAY-5.4: a surface's point is the middle of its face's corners, and a face with
    // none has no point
    #[test]
    fn a_face_has_the_mean_of_its_corners() {
        assert_eq!(
            mean(&[[0.0, 0.0, 0.0], [2.0, 4.0, 6.0]]),
            Some([1.0, 2.0, 3.0])
        );
        assert_eq!(mean(&[]), None);
    }
}
