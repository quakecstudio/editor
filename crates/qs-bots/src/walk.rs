// SPDX-License-Identifier: GPL-3.0-or-later

//! A route walked place by place (BOT-4.27, BOT-4.8): the places come to, the stride toward the
//! next and whether the walker is stuck. A bot's mind walks its route with it, and an agent's
//! `goto` the player's (AGPLAY-4).
//!
//! Implements BOT-4.8, and BOT-4.27's check for a walker that has not moved.

use qc_progs::Progs;
use qs_map_gen::playable::{ABOARD, Doorway, Graph, LEAP, Place, QW_JUMP};
pub(crate) use qs_map_gen::playable::{REACHED_ACROSS, REACHED_HEIGHT};
use qs_sim::{
    Body, JUMP_SPEED, Motion, PLAYER_FEET, PLAYER_HALF_WIDTH, STEP_HEIGHT, World, WorldError,
};
use qs_units::{Axis, Vec3};

use crate::aim::angles_to;
use crate::mind::{FL_ONGROUND, RUN, apart, distance, has_flag, lift_comes, mover, standing};

/// How long a walker has to move [`STUCK_DISTANCE`] before it is stuck (BOT-4.27).
const STUCK_TIME: f64 = 2.0;
/// How far a walker moves in [`STUCK_TIME`] not to be stuck (BOT-4.27).
const STUCK_DISTANCE: f32 = 32.0;
/// The highest ledge a jump reaches, and how near across a walker jumps for one (BOT-4.8).
const JUMP_HEIGHT: f32 = 48.0;
const JUMP_NEAR: f32 = 64.0;
/// How far below the place a ledge is jumped from a walker may stand and still jump for it
/// (BOT-4.8): more than a floor's height is known to.
const JUMPED_BELOW: f32 = 1.0;
/// How far below that place it may stand, as beside it on a slope, where the ledge is no more than
/// [`QW_JUMP`] up from it, which a jump reaches in every game (BOT-4.8).
const SLOPED_BELOW: f32 = 4.0;
/// A move of the graph longer than a pace or two across is a leap across a gap (BOT-4.8).
const GAP: f32 = 40.0;
/// `waterlevel` 2, waist deep, from which a walker swims up (BOT-4.8).
const WAIST_DEEP: f32 = 2.0;
/// How fast a walker runs toward a gap's far side before it jumps it, and how far back from
/// the near side it goes to run up when slower (BOT-4.8): at least [`LEAP_SPEED`], and for a
/// longer gap its share of [`Motion::DECLARED`]'s top speed as the graph's [`LEAP`] is of the move across
/// it, less for a lower landing or a weaker gravity, which it is in the air for longer, and more for
/// a higher or a stronger, up to [`MOST_LEAP_SHARE`] of the speed it runs at, which it reaches in
/// less than a pace.
const LEAP_SPEED: f32 = 200.0;
const MOST_LEAP_SHARE: f32 = 0.9;
const RUN_UP: f32 = 64.0;
/// How far behind a walker going back to run up there has to be floor within a step of its feet
/// (BOT-4.8): more than it slides on as it turns round, and short of where its box, 16 each way,
/// would be off the floor.
const FLOOR_BEHIND: f32 = 24.0;
/// How far wide of a jump's line a walker in the air may come down before it steers across the
/// line (BOT-4.8): a third of the reach a place is come to in.
const WIDE: f32 = 8.0;
/// The most a run speeds a player up to in the air (PHYS-9.4): a walker in the air slower than that
/// toward the place, as against the face of a ledge, runs at it (BOT-4.8).
const AIR_SPEED: f32 = 30.0;
/// How long, in seconds, a walker in the air brakes for at a time, and goes on meanwhile: as long a
/// frame as a game runs at (BOT-4.8).
const BRAKE_TIME: f32 = 0.05;
/// Back along a jump's line, in degrees from it (BOT-4.8).
const HALF_TURN: f32 = 180.0;
/// Square across a jump's line, in degrees from it (BOT-4.8).
const QUARTER_TURN: f32 = 90.0;
/// How far ahead along the move from the place before a walker aims, from the point of the move
/// beside it, so it closes on the move's line as it goes (BOT-4.8).
const LOOK_AHEAD: f32 = 32.0;
/// A walker on the ground running slower than this for [`STALL_STRIDES`] strides in a row is
/// caught on a corner, and turns [`SIDESTEP`] degrees aside, to the left and the right in turn,
/// for as many strides (BOT-4.8).
const STALL_SPEED: f32 = 10.0;
const STALL_STRIDES: u8 = 4;
const SIDESTEP: f32 = 45.0;
/// How far below the place before, the plat's top, a walker under a plat it has called stands
/// at least (BOT-4.8): more than a floor's height is known to.
const UNDER_PLAT: f32 = 2.0;
/// How long a walker stands under a plat to call it, more than the tenth of a second
/// `plat2_center_touch` waits (`self.plat2GoTime = time + 0.1`), and how long past its way down
/// it waits clear of it (BOT-4.8).
const CALL_TIME: f64 = 0.3;
/// `func_new_plat`'s default speed (`self.speed = 150`).
const PLAT_SPEED: f32 = 150.0;
/// How far across from its place under a plat a walker waits for it to come down (BOT-4.8).
const CLEAR_OF_PLAT: f32 = 128.0;

/// How far ahead across along its route a walker looks for a plat on its way back down, and how
/// near across it comes to a place that plat bears (BOT-4.9): clear of its edge by more than half
/// the walker's width, as a place it bears is up to that much inside the edge.
const LIFT_AHEAD: f32 = 96.0;
const CLEAR_OF_LIFT: f32 = 40.0;

/// How far inside a plat's edge a walker's middle may be without its box touching the trigger that
/// holds the plat at its top (BOT-4.10): the trigger is 25 in (BOT-2.13) and a walker's box 16 to
/// a side, and it stands up to 4 off its place.
const CLEAR_OF_TRIGGER: f32 = 25.0 - PLAYER_HALF_WIDTH - ABOARD;

/// How far outside a plat's edge a walker's middle stays while it waits at the plat's foot
/// (BOT-4.22): far enough that its box, 16 to a side, is clear of the plat's column though it
/// stands up to 4 off its place. A box over the column blocks the plat on its way down, and the
/// plat's `blocked` sends it back up (`plat_crush`, `plats.qc`).
const CLEAR_OF_COLUMN: f32 = PLAYER_HALF_WIDTH + ABOARD;

/// How far past the far corner of a plat's column the place a walker steps out to from under it
/// may be (BOT-4.22): two places, 16 apart.
const OUT_FROM_UNDER: f32 = 32.0;

/// How many of the nearest clear places a way in from is sought, for a walker under a plat: enough
/// to look past those a wall beside the shaft cuts off.
const WAYS_IN_TRIED: usize = 64;

/// The most places of such a way, 16 apart: a longer one goes round a wall, which a walker making
/// straight for its end would run into.
const WAY_IN_PLACES: usize = 4;

/// How long a walker waits for a plat that stays at its top (BOT-4.10): the three seconds
/// `plat_hit_top` leaves it there (`self.nextthink = self.ltime + 3`) and one more.
const PLAT_REST: f64 = 4.0;

/// Where a walker may not stand while a plat under its next place is to go down (BOT-4.10).
#[derive(Clone, Copy, Debug)]
struct Hold {
    /// Its sides, west and east then south and north.
    sides: [[f32; 2]; 2],
    /// The plat's number.
    number: usize,
    /// Whether the plat is still on its way up.
    plat: HeldPlat,
    /// Where on its route the walker goes once the plat has gone, whom it waits for close by
    /// (BOT-4.10); `None` at the plat's foot.
    onto: Option<Vec3>,
}

/// A walker's wait for a plat that stays at its top (BOT-4.10).
#[derive(Clone, Copy, Debug)]
struct Wait {
    /// The plat's number.
    number: usize,
    /// When it began.
    since: f64,
}

/// What the plat a walker waits for does (BOT-4.10, BOT-4.22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeldPlat {
    Rising,
    AtTop,
    /// On its way down to the bottom, where the walker's next place is on it (BOT-4.22).
    Lowering,
}

impl Hold {
    /// Whether the point is at or past one of its sides.
    fn is_out(&self, at: Vec3) -> bool {
        let [x, y, _] = at.get();
        let [[west, east], [south, north]] = self.sides;
        x <= west || x >= east || y <= south || y >= north
    }

    /// Whether `me` at `at`, outside its sides, still stops short of them once it has run a little
    /// more toward `onto`.
    fn stays_out(&self, at: Vec3, onto: Vec3, me: &Body) -> bool {
        let Some([way_x, way_y]) = way_to(at, onto) else {
            return false;
        };
        let speed = me.velocity.x() * way_x + me.velocity.y() * way_y;
        let ahead = me.motion.slide(speed.max(0.0)) + ABOARD;
        self.is_out(at + Vec3::new(way_x * ahead, way_y * ahead, 0.0))
    }

    /// Whether `at` is straight out from one of the column's sides, and not round a corner of it.
    fn is_beside(&self, at: Vec3) -> bool {
        let [[west, east], [south, north]] = self.sides;
        (west + CLEAR_OF_COLUMN..=east - CLEAR_OF_COLUMN).contains(&at.x())
            || (south + CLEAR_OF_COLUMN..=north - CLEAR_OF_COLUMN).contains(&at.y())
    }
}

/// Whether a stride jumps (BOT-4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leap {
    /// It runs.
    Run,
    /// It jumps: up a ledge or across a gap.
    Jump,
}

/// Whether a stride swims up (BOT-4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swim {
    /// It does not.
    Level,
    /// Waist deep with the next place above, it swims up.
    Up,
    /// Waist deep with the next place below, it swims down, as under a bridge (BOT-4.8).
    Down,
}

/// A walker's move toward the next place of its route (BOT-4.8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stride {
    /// On a lift going up, under the next place, it waits.
    Wait,
    /// It runs toward a point, jumping or swimming up as the way there asks.
    Run {
        /// The next place of the route.
        toward: Vec3,
        /// The yaw, in degrees, from the walker's origin to it, which a player faces to run
        /// at it straight ahead.
        yaw: f32,
        /// Whether it jumps.
        leap: Leap,
        /// Whether it swims up.
        swim: Swim,
    },
}

/// How a walker's moving went since it was last checked (BOT-4.27).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// It is not yet time to check, or it moved far enough.
    Moving,
    /// It moved less than [`STUCK_DISTANCE`] in [`STUCK_TIME`].
    Stuck,
}

/// What the walker's last stride held of the jump (BOT-4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// The jump is let go.
    Nothing,
    /// The jump is held for this place of the route, from the ground.
    JumpFor(usize),
    /// The jump is held for this place of the route, and the walker has left the ground.
    FlownFor(usize),
    /// The jump is held for a place of a route walked before.
    JumpBefore,
    /// The jump is let go, and the walker goes back from the gap before this place of the
    /// route, to run up to it (BOT-4.8).
    RunUp(usize),
    /// The walker has gone back once to run up to this place of the route, and runs at it: it goes
    /// back no second time, as where the way back slides it along a wall off the leap's line
    /// (BOT-4.8).
    RanUp(usize),
    /// The walker going back to run up to this place of the route was still, as against a wall
    /// behind it, or had no floor behind it, or it is on floor the leap there goes over, or it has
    /// run up once and is slow or off the line all the same: it runs up from where it stands
    /// (BOT-4.8).
    RunUpBlocked(usize),
    /// The walker running up from there has come to the end of its floor (BOT-4.8): it leaps
    /// however slow it is, and wherever it is along the move. Coming at the gap aslant, it may be
    /// short of the place before and leave the floor before its next stride.
    RunUpSpent(usize),
    /// The walker turning back for a run-up would have gone over the edge before it stopped
    /// (BOT-4.14): it runs on, and leaps at the gap's near side.
    RunUpGivenUp(usize),
}

/// Whether a walker's run moves it (BOT-4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stall {
    /// It moves, or has been still for this many strides.
    Still(u8),
    /// Caught on a corner, it runs aside for this many strides more, by [`SIDESTEP`] to `side`.
    Aside { strides: u8, side: Side },
}

/// The side a walker caught on a corner turns to (BOT-4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

impl Side {
    /// The turn to it, in degrees of yaw.
    const fn turn(self) -> f32 {
        match self {
            Self::Left => SIDESTEP,
            Self::Right => -SIDESTEP,
        }
    }

    /// The other side.
    const fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// A plat called down by a walker under it, to carry it up (BOT-4.8).
#[derive(Clone, Debug)]
struct Call {
    /// The place of the route the plat carries it to.
    to: Vec3,
    /// The places the walker goes back through, from under the plat to one clear of it.
    trail: Vec<Vec3>,
    stage: CallStage,
}

/// How far a [`Call`] is.
#[derive(Clone, Copy, Debug)]
enum CallStage {
    /// The walker has not called the plat on this route.
    Ready,
    /// The walker stands under the plat, since this time.
    Under(f64),
    /// It goes back to this place of the trail, and waits clear of the plat till `until`.
    Clear { back: usize, until: f64 },
    /// The plat has had time to come down: the walker steps onto it, and calls it no more.
    Down,
}

/// A route and the place of it walked to next, with where and when the walker was last checked
/// for moving (BOT-4.8, BOT-4.27), and what it holds of the jump (BOT-4.7).
#[derive(Clone, Debug)]
pub struct Walk {
    route: Vec<Vec3>,
    next: usize,
    /// When and where it was last checked; `None` before its first check, which only notes
    /// them.
    moved: Option<(f64, Vec3)>,
    held: Held,
    stall: Stall,
    /// The side it turns to when it is next caught on a corner.
    aside: Side,
    /// The plat it calls down, if any.
    call: Option<Call>,
    /// The time of its last check, `None` before its first.
    now: Option<f64>,
    /// The places of its route close ahead that a plat on its way back down will bear it at
    /// (BOT-4.9).
    coming: Vec<Vec3>,
    /// Where it comes to the teleporter that its next place is the far end of (BOT-4.12).
    entering: Option<Vec3>,
    /// Where it may not stand, for a plat that is up under its next place to go down (BOT-4.10).
    hold: Option<Hold>,
    /// The plat going down that it runs onto, or the moving one it stands on (BOT-4.10), by its
    /// number.
    boards: Option<usize>,
    /// Its wait for a plat at its top (BOT-4.10), kept over a route chosen afresh and ended when the
    /// plat moves.
    waiting: Option<Wait>,
    /// How the doors that no touch opens stand on its move to its next place, with the sum of the
    /// origins of those opening (BOT-4.20).
    door: Option<(Doorway, Vec3)>,
    /// Those origins as they were when they last moved, and when (BOT-4.20).
    door_moved: Option<(Vec3, f64)>,
}

impl Default for Walk {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Walk {
    /// A walk of `route` from its first place.
    #[must_use]
    pub const fn new(route: Vec<Vec3>) -> Self {
        Self {
            route,
            next: 0,
            moved: None,
            held: Held::Nothing,
            stall: Stall::Still(0),
            aside: Side::Left,
            call: None,
            now: None,
            coming: Vec::new(),
            entering: None,
            hold: None,
            boards: None,
            waiting: None,
            door: None,
            door_moved: None,
        }
    }

    /// A walk of `route` from its first place, started at `time` by a walker that walked `before`:
    /// a plat it called there and goes on to ride is still called (BOT-4.8).
    #[must_use]
    pub fn after(before: Self, route: Vec<Vec3>, time: f64) -> Self {
        let mut walk = Self::new(route);
        walk.call = before.call;
        walk.keep_call(time);
        walk
    }

    /// The route walked from its first place from `time` on, as a walk chosen afresh.
    pub fn follow(&mut self, route: Vec<Vec3>, time: f64) {
        self.route = route;
        self.next = 0;
        self.keep_call(time);
        self.held = match self.held {
            Held::Nothing
            | Held::RunUp(_)
            | Held::RanUp(_)
            | Held::RunUpBlocked(_)
            | Held::RunUpSpent(_)
            | Held::RunUpGivenUp(_) => Held::Nothing,
            Held::JumpFor(_) | Held::FlownFor(_) | Held::JumpBefore => Held::JumpBefore,
        };
    }

    /// Looks along its route for a plat on its way back down, as `graph` and `bodies` have it
    /// (BOT-4.9): the places within [`LIFT_AHEAD`] across that it will bear `me` at, none above
    /// a jump's reach nor more than a step below.
    pub fn watch_lifts(&mut self, graph: &Graph, bodies: &[Body], me: &Body) {
        let at = standing(me);
        self.coming.clear();
        for &place in self.route.iter().skip(self.next) {
            let (across, up) = apart(at, place);
            if across > LIFT_AHEAD {
                break;
            }
            if (-STEP_HEIGHT..=JUMP_HEIGHT).contains(&up) && lift_comes(graph, bodies, me, place) {
                self.coming.push(place);
            }
        }
        self.watch_teleporter(graph, at);
        self.door = self
            .move_made()
            .and_then(|(from, to)| graph.door_ahead(from, to, |model| mover(bodies, me, model)));
        self.pass_sunk_plat(bodies, me);
        self.watch_descent(bodies, me);
        self.back_out(graph, me);
    }

    /// Gives a walker over a plat that it is to stand clear of, with no place of its route behind
    /// it clear, the way over `graph` from where it stands to the nearest place that is, as places
    /// of its route behind it (BOT-4.22). So one standing on a plat at its top,
    /// or under it, steps off by the way the graph knows, not into the shaft's wall.
    fn back_out(&mut self, graph: &Graph, me: &Body) {
        let Some(hold) = self.hold else {
            return;
        };
        let at = standing(me);
        if hold.is_out(at) || self.off_trigger(&hold, at).is_some() {
            return;
        }
        let way = graph.nearest(at).and_then(|from| {
            graph
                .way_over(from, is_walked, |place| hold.is_out(place))
                .or_else(|| Self::way_in(graph, at, &hold))
        });
        for place in way.into_iter().flatten() {
            self.route.insert(0, place);
            self.next = self.next.saturating_add(1);
        }
    }

    /// The way walked in to the column of `hold` from a place near `at` that is clear of it, from
    /// the column back to there. The graph has a player on a plat's bottom carried up and never
    /// walking off it, but floors within a step of each other are walked both ways, and a plat's
    /// bottom is level, so a walker anywhere under the plat goes straight to its edge.
    fn way_in(graph: &Graph, at: Vec3, hold: &Hold) -> Option<Vec<Vec3>> {
        let [across, along] = hold.sides.map(|[least, most]| most - least);
        let reach = across.hypot(along) + OUT_FROM_UNDER;
        let near =
            |place: Vec3| (place.z() - at.z()).abs() <= STEP_HEIGHT && apart(place, at).0 <= reach;
        let clear = graph.nearest_kept(at, |place| near(place) && hold.is_out(place));
        // The first place of a way is not looked at for what hurts, as the later ones are.
        let dry = clear.into_iter().filter(|&place| !graph.hurts(place));
        // One round a corner of the column comes last: the way straight to it may cross the wall of
        // the shaft.
        let (beside, round_corners): (Vec<Place>, Vec<Place>) = dry
            .take(WAYS_IN_TRIED)
            .partition(|&place| graph.point(place).is_some_and(|at| hold.is_beside(at)));
        beside.into_iter().chain(round_corners).find_map(|from| {
            let walked = |a, b| is_walked(a, b) && near(b);
            let mut way = graph
                .way_over(from, walked, |place| !hold.is_out(place))
                .filter(|way| way.len() <= WAY_IN_PLACES)?;
            way.reverse();
            Some(way)
        })
    }

    /// Looks for the teleporter that makes the move to the next place, for a walker that stands at
    /// `at` (BOT-4.12). One nearer its far end than the teleporter was sent there, and has come to
    /// that place though it flies on past it.
    fn watch_teleporter(&mut self, graph: &Graph, at: Vec3) {
        self.entering = None;
        let Some((from, to)) = self.move_made() else {
            return;
        };
        let away = |place| {
            let (across, up) = apart(at, place);
            across.hypot(up)
        };
        match graph.sent(from, to) {
            Some(entry) if away(to) < away(entry) => self.next = self.next.saturating_add(1),
            entering => self.entering = entering,
        }
    }

    /// Passes the next place when it was on top of a plat that has since gone down with the walker
    /// (BOT-4.11). The place before it is level with it: one the plat carries the walker up to has
    /// the plat's bottom before it.
    fn pass_sunk_plat(&mut self, bodies: &[Body], me: &Body) {
        let before = self.next.checked_sub(1).and_then(|at| self.route.get(at));
        let (Some(&before), Some(place)) = (before, self.next_place()) else {
            return;
        };
        let sunk = |body: &Body| {
            let named = body.classname.as_slice();
            (named == b"plat" || named == b"func_plat")
                && body.velocity.z() <= 0.0
                && body.is_across(place, 0.0)
                && place.z() - PLAYER_FEET - body.top() > STEP_HEIGHT
        };
        if (before.z() - place.z()).abs() <= STEP_HEIGHT
            && place.z() - standing(me)[Axis::Z] > STEP_HEIGHT
            && bodies.iter().any(sunk)
        {
            self.next = self.next.saturating_add(1);
        }
    }

    /// Looks for a plat that is up under its next place, a drop down the plat's shaft (BOT-4.10).
    /// The walker stands clear of one that waits at its top or goes up. It steps onto one that goes
    /// down, and passes the place once it stands there.
    fn watch_descent(&mut self, bodies: &[Body], me: &Body) {
        let held = self.hold.take();
        let feet = standing(me).z() - PLAYER_FEET;
        self.boards = bodies
            .iter()
            .find(|body| {
                let named = body.classname.as_slice();
                (named == b"plat" || named == b"func_plat")
                    && body.velocity.z() != 0.0
                    && body.is_across(standing(me), 0.0)
                    && (feet - body.top()).abs() <= STEP_HEIGHT
            })
            .map(|body| body.number);
        self.waiting = self.waiting.filter(|wait| {
            bodies
                .iter()
                .any(|body| body.number == wait.number && body.velocity.z() == 0.0)
        });
        let at = standing(me);
        let Some(place) = self.next_place() else {
            return;
        };
        if at.z() - place.z() <= REACHED_HEIGHT {
            // A ride up starts at the plat's bottom, where a walker under the plat holds it up.
            let ride = self.move_made().filter(|&(from, to)| {
                to.z() - from.z() > JUMP_HEIGHT && apart(from, to).0 <= REACHED_ACROSS
            });
            let foot = ride.map_or(place, |(from, _)| from.with_z(from.z().max(at.z())));
            self.watch_foot(bodies, foot);
            if ride.is_some()
                && self.hold.is_none()
                && let Some(back) = held.and_then(|hold| self.off_trigger(&hold, at))
            {
                self.next = back.saturating_add(1);
            }
            return;
        }
        // One the plat carried back up from its bottom has its next place off the plat.
        let carried = self
            .move_made()
            .map(|(from, _)| from)
            .filter(|from| at.z() - from.z() > JUMP_HEIGHT);
        let Some(plat) = bodies
            .iter()
            .filter(|body| {
                let named = body.classname.as_slice();
                (named == b"plat" || named == b"func_plat")
                    && body.nextthink > 0.0
                    && (body.is_across(place, PLAYER_HALF_WIDTH)
                        || carried.is_some_and(|from| body.is_across(from, PLAYER_HALF_WIDTH)))
            })
            .find(|body| {
                at.z() - PLAYER_FEET - body.top() >= -STEP_HEIGHT
                    && body.top() + PLAYER_FEET - place.z() > STEP_HEIGHT
            })
        else {
            return;
        };
        if plat.velocity.z() < 0.0 {
            self.boards = Some(plat.number);
            if plat.is_across(at, 0.0) {
                self.leave_by(plat, at);
            } else if let Some(back) = held.and_then(|hold| self.off_trigger(&hold, at)) {
                self.next = back.saturating_add(1);
            }
            return;
        }
        // One carried up runs for the way off as long as the plat still rises.
        if plat.velocity.z() > 0.0 && !plat.is_across(place, PLAYER_HALF_WIDTH) {
            return;
        }
        let ([min_x, min_y, _], [max_x, max_y, _]) = (plat.abs.mins().get(), plat.abs.maxs().get());
        self.hold = Some(Hold {
            onto: Some(place),
            sides: [
                [min_x + CLEAR_OF_TRIGGER, max_x - CLEAR_OF_TRIGGER],
                [min_y + CLEAR_OF_TRIGGER, max_y - CLEAR_OF_TRIGGER],
            ],
            number: plat.number,
            plat: if plat.velocity.z() > 0.0 {
                HeldPlat::Rising
            } else {
                HeldPlat::AtTop
            },
        });
    }

    /// Passes the places of its route on `plat`, which goes down with the walker at `at`, up to the
    /// last before the way off, and that one too once it is come to across (BOT-4.10). The walker
    /// has only as long as the plat takes to go down: at the bottom it would be carried up again.
    fn leave_by(&mut self, plat: &Body, at: Vec3) {
        let on = |place: &Vec3| plat.is_across(*place, 0.0);
        let ahead = self.route.get(self.next..).unwrap_or_default();
        let aboard = ahead.iter().take_while(|place| on(place)).count();
        let Some(off) = self.next.checked_add(aboard).filter(|_| aboard > 0) else {
            return;
        };
        let last = off.saturating_sub(1);
        let come_to = self
            .route
            .get(last)
            .is_some_and(|&place| apart(at, place).0 <= REACHED_ACROSS);
        self.next = if come_to && off < self.route.len() {
            off
        } else {
            last
        };
    }

    /// Looks for a plat that is not down where the walker's next place, at the walker's own
    /// height, or the place its ride up starts from, is on its top at the bottom (BOT-4.22): one at its top, on its way up or on its
    /// way down, that will move by itself. The walker stands with its box clear of the plat's
    /// column, so clear of its trigger too: one that touches the trigger holds the plat at its
    /// top, and one under any of it as it comes down turns it back up.
    fn watch_foot(&mut self, bodies: &[Body], place: Vec3) {
        let up = |body: &&Body| {
            let named = body.classname.as_slice();
            (named == b"plat" || named == b"func_plat")
                && body.nextthink > 0.0
                && body.is_across(place, PLAYER_HALF_WIDTH)
                && body.top() + PLAYER_FEET - place.z() > STEP_HEIGHT
        };
        let Some(plat) = bodies.iter().find(up) else {
            return;
        };
        let ([min_x, min_y, _], [max_x, max_y, _]) = (plat.abs.mins().get(), plat.abs.maxs().get());
        let vertical = plat.velocity.z();
        self.hold = Some(Hold {
            onto: None,
            sides: [
                [min_x - CLEAR_OF_COLUMN, max_x + CLEAR_OF_COLUMN],
                [min_y - CLEAR_OF_COLUMN, max_y + CLEAR_OF_COLUMN],
            ],
            number: plat.number,
            plat: if vertical > 0.0 {
                HeldPlat::Rising
            } else if vertical < 0.0 {
                HeldPlat::Lowering
            } else {
                HeldPlat::AtTop
            },
        });
    }

    /// The last place of its route before the next that is out of `hold` (BOT-4.10), on the walker's
    /// own floor: one carried back up has places at the plat's foot behind it on its route too.
    fn off_trigger(&self, hold: &Hold, at: Vec3) -> Option<usize> {
        let walked = self.route.get(..self.next)?;
        walked
            .iter()
            .rposition(|&place| hold.is_out(place) && apart(at, place).1.abs() <= JUMP_HEIGHT)
    }

    /// The stride of a walker that waits for a plat to go down under its next place (BOT-4.10): to
    /// the last place of its route before it that is clear of the plat's trigger, then a wait as
    /// near the plat as it stops short of the trigger; `None` when it waits for none, or no place is.
    fn stand_off(&self, me: &Body) -> Option<Stride> {
        let hold = self.hold.as_ref()?;
        let at = standing(me);
        let toward = if hold.is_out(at) {
            let near = hold.onto.filter(|&onto| hold.stays_out(at, onto, me));
            let Some(onto) = near else {
                return Some(Stride::Wait);
            };
            onto
        } else {
            // It lets go in time to stop close by, not a run's slide away.
            let slid = me.velocity.with_z(0.0).map(|speed| me.motion.slide(speed));
            if hold.onto.is_some() && hold.is_out(at + slid) {
                return Some(Stride::Wait);
            }
            *self.route.get(self.off_trigger(hold, at)?)?
        };
        let [_, yaw] = angles_to(me.origin, toward);
        Some(Stride::Run {
            toward,
            yaw,
            leap: Leap::Run,
            swim: Swim::Level,
        })
    }

    /// The stride of a walker clear of the plat on its way back down (BOT-4.9): back to the last
    /// place of its route before it that is clear, then a wait; `None` when none comes, or when
    /// no place of the route is clear of it.
    fn stand_clear(&self, me: &Body) -> Option<Stride> {
        let clear = |at: Vec3| {
            self.coming
                .iter()
                .all(|&place| apart(at, place).0 >= CLEAR_OF_LIFT)
        };
        if self.coming.is_empty() {
            return None;
        }
        if clear(standing(me)) {
            return Some(Stride::Wait);
        }
        let walked = self.route.iter().take(self.next);
        let back = walked.copied().rev().find(|&place| clear(place))?;
        let [_, yaw] = angles_to(me.origin, back);
        Some(Stride::Run {
            toward: back,
            yaw,
            leap: Leap::Run,
            swim: Swim::Level,
        })
    }

    /// Drops the plat it called, as the level it was called on is gone (BOT-4.8).
    pub fn forget_call(&mut self) {
        self.call = None;
    }

    /// Gives a route that rides a plat before it leads [`CLEAR_OF_PLAT`] from it, as one that
    /// starts under the plat, the way there from a place of `graph` that is clear of it (BOT-4.8):
    /// the walker, at the route's own first place, goes back along it once it has called the plat.
    pub fn start_clear(&mut self, graph: &Graph) {
        let ridden = self.route.windows(2).position(|pair| {
            let [top, to] = pair else { return false };
            to.z() - top.z() > JUMP_HEIGHT && apart(*top, *to).0 <= REACHED_ACROSS
        });
        let (Some(ridden), Some(&first)) = (ridden, self.route.first()) else {
            return;
        };
        let Some(&top) = self.route.get(ridden) else {
            return;
        };
        let clear = |at: Vec3| apart(at, top).0 >= CLEAR_OF_PLAT;
        if self.route.iter().take(ridden).any(|&place| clear(place)) {
            return;
        }
        let way = graph
            .nearest(first)
            .and_then(|from| graph.way_over(from, is_walked, clear));
        let back = way.into_iter().flatten().skip(1);
        for place in back {
            self.route.insert(0, place);
            self.next = self.next.saturating_add(1);
        }
    }

    /// Keeps the plat called on the route before while this one rides it too (BOT-4.8), to be
    /// called again if it already had time to come down by `time`, or was stood under long enough
    /// before to have been called.
    fn keep_call(&mut self, time: f64) {
        self.now = Some(time);
        self.call = self
            .call
            .take()
            .filter(|call| self.route.contains(&call.to))
            .map(|call| Call {
                stage: match call.stage {
                    CallStage::Under(since) if time - since <= CALL_TIME => call.stage,
                    CallStage::Clear { until, .. } if time < until => call.stage,
                    CallStage::Ready
                    | CallStage::Under(_)
                    | CallStage::Clear { .. }
                    | CallStage::Down => CallStage::Ready,
                },
                ..call
            });
    }

    /// The route, every place of it.
    #[must_use]
    pub fn route(&self) -> &[Vec3] {
        &self.route
    }

    /// The place walked to next, `None` once every place was come to.
    #[must_use]
    pub fn next_place(&self) -> Option<Vec3> {
        self.route.get(self.next).copied()
    }

    /// The move of the route being made: the place come to last and the place walked to next;
    /// `None` before the first place is come to and after the last.
    #[must_use]
    pub fn move_made(&self) -> Option<(Vec3, Vec3)> {
        let before = self.route.get(self.next.checked_sub(1)?)?;
        Some((*before, self.next_place()?))
    }

    /// How the doors that no touch opens stand on its move to its next place, as its last look
    /// found them (BOT-4.20).
    #[must_use]
    pub fn door_ahead(&self) -> Option<Doorway> {
        self.door.map(|(doorway, _)| doorway)
    }

    /// Whether every place of the route was come to, or it has none.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.next >= self.route.len()
    }

    /// Takes the places of the route `me` has come to (BOT-4.8): within [`REACHED_ACROSS`]
    /// across, and no more than a step above where it stands nor [`REACHED_HEIGHT`] below, or
    /// a step below waist deep, where a swimmer dives to a place under it. Out of the water and
    /// off the ground, not a ledge, a place whose move from the place before climbs more than a
    /// step: a jump for one comes to it only once it lands, and not beside it at its height; nor
    /// the place of a leap while its speed carries it over the floor there. On
    /// the ground past the far side of a leap, the leap's place is come to wherever the walker
    /// is past it along the leap within [`REACHED_ACROSS`] of its line, as a leap carries a
    /// walker on past where it lands. So is each place its route walks straight on to from there that
    /// it has flown past (BOT-4.17). A place a ledge is jumped from is not come to from too
    /// far below to make the jump, and is walked to again by a walker that is, or that stands
    /// below the ledge out of reach of that place, as where a jump that fell short came down.
    /// The route's last place is come to only by a walker that is not going down (BOT-4.19).
    pub fn advance(&mut self, me: &Body) {
        let below = if me.waterlevel >= WAIST_DEEP {
            STEP_HEIGHT
        } else {
            REACHED_HEIGHT
        };
        let dry = me.waterlevel <= 0.0;
        let aloft = !has_flag(me, FL_ONGROUND) && dry;
        let at = standing(me);
        if dry
            && !aloft
            && self
                .move_made()
                .is_some_and(|(from, to)| too_low_to_jump(from, to, at) || strayed(from, to, at))
        {
            self.next = self.next.saturating_sub(1);
        }
        let mut landed = None;
        while let Some(point) = self.next_place() {
            let before = self
                .next
                .checked_sub(1)
                .and_then(|before| self.route.get(before))
                .copied();
            let ledge = before.is_some_and(|from| point.z() - from.z() > STEP_HEIGHT);
            let over = before.is_some_and(|from| {
                apart(from, point).0 > GAP
                    && Fall::of(from, point, self.floor_past(from, point), me)
                        .is_some_and(|fall| fall.over > 0.0)
            });
            let leap = before.filter(|&from| !aloft && past_a_leap(from, point, at));
            if let Some(from) = leap {
                landed = Some((from, point));
            }
            let flown_past = landed.zip(before).is_some_and(|((from, to), before)| {
                is_walked(before, point)
                    && straight_on(from, to, point)
                        .zip(straight_on(from, to, at))
                        .is_some_and(|(place, me)| me >= place)
            });
            let past = leap.is_some() || flown_past;
            let too_low = dry && self.below_its_jump(at);
            let (across, up) = apart(at, point);
            // BOT-4.19: the walk ends where the walker lands, not where it falls past in the air.
            // One that stands on a monster or a player has no `FL_ONGROUND`, as `SV_FlyMove` sets
            // it only on a brush, but `ClipVelocity` has stopped its fall: it is not going down.
            let last = self.next.saturating_add(1) >= self.route.len();
            let falling = aloft && me.velocity.z() < 0.0;
            if (across <= REACHED_ACROSS || past)
                && !too_low
                && (-below..=STEP_HEIGHT).contains(&up)
                && !(aloft && (ledge || over))
                && !(falling && last)
            {
                self.next = self.next.saturating_add(1);
            } else {
                break;
            }
        }
    }

    /// Whether a walker at `at` stands too low at the next place to jump from it for the ledge
    /// after it (BOT-4.8).
    fn below_its_jump(&self, at: Vec3) -> bool {
        let ledge = self.route.get(self.next.saturating_add(1));
        self.next_place()
            .zip(ledge)
            .is_some_and(|(point, &ledge)| too_low_to_jump(point, ledge, at))
    }

    /// Whether `me` stands clear of a plat that is to go down (BOT-4.10): one on its way up, or
    /// one at its top for [`PLAT_REST`] at most.
    fn waits_at_top(&mut self, time: f64, me: &Body) -> bool {
        let Some(hold) = self.hold.filter(|hold| hold.is_out(standing(me))) else {
            return false;
        };
        match hold.plat {
            HeldPlat::Rising | HeldPlat::Lowering => true,
            HeldPlat::AtTop => {
                let began = Wait {
                    number: hold.number,
                    since: time,
                };
                let wait = self
                    .waiting
                    .filter(|wait| wait.number == hold.number)
                    .unwrap_or(began);
                self.waiting = Some(wait);
                time - wait.since < PLAT_REST
            }
        }
    }

    /// Whether `me` is stuck at `time` (BOT-4.27): checked every [`STUCK_TIME`], it moved less
    /// than [`STUCK_DISTANCE`] since the last check, with a route to walk. The first check only
    /// notes where it stands, so a walker is never measured from a place it never was. One that
    /// waits for a plat it called (BOT-4.8), for one on its way back (BOT-4.9), for one to go
    /// down (BOT-4.10), or for a door on its next move to open (BOT-4.20), is not stuck, and is
    /// measured from when the wait ends. One in the air is
    /// measured once it lands, a standing jump's time later at most (BOT-4.18).
    pub fn progress(&mut self, time: f64, me: &Body) -> Progress {
        self.now = Some(time);
        if !self.coming.is_empty() || self.door_opens(time) || self.waits_at_top(time, me) {
            self.moved = Some((time, me.origin));
            return Progress::Moving;
        }
        match self.call.as_ref().map(|call| call.stage) {
            Some(CallStage::Under(_) | CallStage::Clear { .. }) => {
                self.moved = Some((time, me.origin));
                return Progress::Moving;
            }
            Some(CallStage::Ready | CallStage::Down) | None => {}
        }
        let since = self.moved.map_or(0.0, |(when, _)| when);
        let aloft = !has_flag(me, FL_ONGROUND) && me.waterlevel <= 0.0;
        let flight = if aloft { me.motion.jump_time() } else { 0.0 };
        if time - since < STUCK_TIME + f64::from(flight) {
            return Progress::Moving;
        }
        let Some((_, at)) = self.moved else {
            // The first check only notes where it starts from.
            self.moved = Some((time, me.origin));
            return Progress::Moving;
        };
        let stuck = distance(at, me.origin) < STUCK_DISTANCE && !self.route.is_empty();
        self.moved = Some((time, me.origin));
        if stuck {
            Progress::Stuck
        } else {
            Progress::Moving
        }
    }

    /// Whether a door on its next move is opening at `time` (BOT-4.20): moving away from where
    /// the map places it, and seen to move within [`STUCK_TIME`]. A door held back as it opens,
    /// by something in its way, stops moving and is waited for no longer.
    fn door_opens(&mut self, time: f64) -> bool {
        let Some((Doorway::Opening, at)) = self.door else {
            self.door_moved = None;
            return false;
        };
        let since = match self.door_moved {
            Some((seen, since)) if distance(seen, at) <= 0.0 => since,
            Some(_) | None => {
                self.door_moved = Some((at, time));
                time
            }
        };
        time - since < STUCK_TIME
    }

    /// The stride `me` makes toward the next place (BOT-4.8), `None` once every place
    /// was come to: it waits under the place on a lift going up; it jumps for a ledge above a
    /// step within a jump's height and reach, or across a gap the graph leapt, letting the
    /// jump held for another place go first (BOT-4.7); waist deep it swims up to a place above.
    #[must_use]
    pub fn stride(&mut self, me: &Body) -> Option<Stride> {
        if let Some(stride) = self.stand_clear(me) {
            return Some(stride);
        }
        if let Some(stride) = self.stand_off(me) {
            return Some(stride);
        }
        if let Some(stride) = self.call_plat(me) {
            return Some(stride);
        }
        let point = self.entering.or_else(|| self.next_place())?;
        let (across, up) = apart(standing(me), point);
        let swimming = me.waterlevel >= WAIST_DEEP;
        if up > JUMP_HEIGHT && across <= REACHED_ACROSS && !swimming {
            // Beside a lift's place it may not touch the trigger that sends the lift up.
            if across <= ABOARD || !has_flag(me, FL_ONGROUND) {
                return Some(Stride::Wait);
            }
            let [_, yaw] = angles_to(me.origin, point);
            return Some(Stride::Run {
                toward: point,
                yaw,
                leap: Leap::Run,
                swim: Swim::Level,
            });
        }
        let before = self
            .next
            .checked_sub(1)
            .and_then(|before| self.route.get(before))
            .copied();
        // A ledge is a move of the graph that climbs more than a step: up a slope, where each
        // move climbs less, a place ahead is more than a step above the walker and no ledge.
        // One caught still below a place no step reaches jumps for it all the same (BOT-4.24): the
        // floor may have moved since the graph was made.
        let caught = matches!(self.stall, Stall::Aside { .. });
        let ledge = (caught || before.is_none_or(|from| point.z() - from.z() > STEP_HEIGHT))
            && up > STEP_HEIGHT
            && up <= JUMP_HEIGHT
            && across <= JUMP_NEAR;
        // A gap the graph leapt is jumped from its near side, at a run, unless its far side is
        // so far below that running off the edge carries the walker across it (BOT-4.8).
        let gap = before
            // Nor is a plat going down leapt onto, as it would be at its bottom before the walker
            // lands, nor a run-up taken on one that moves.
            .filter(|&from| {
                self.boards.is_none() && apart(from, point).0 > GAP && !run_off(from, point, me)
            })
            .map(|from| Gap::of(from, point, me));
        if let Some(gap) = &gap
            && let Some(back) = self.run_up(me, gap)
        {
            let [_, yaw] = angles_to(me.origin, back);
            return Some(Stride::Run {
                toward: back,
                yaw,
                leap: Leap::Run,
                swim: Swim::Level,
            });
        }
        // One that could not go back, or is on floor farther over, runs across it before it leaps.
        let running_up = self.held == Held::RunUpBlocked(self.next);
        let leaps = gap.as_ref().is_some_and(|gap| {
            self.held == Held::RunUpSpent(self.next)
                || gap.along >= 0.0 && (!running_up || (gap.along <= GAP && gap.speed >= gap.needs))
        });
        // A walker on floor farther over, as at the ledge's foot, jumps for it as for any ledge.
        let near_a_ledge = ledge && gap.as_ref().is_none_or(|gap| gap.along > GAP);
        // A jump pressed for this place stays held until it lands short or the place changes
        // (BOT-4.7): a game that reads the buttons less often than the walker strides has not
        // jumped yet.
        let held_for_it =
            matches!(self.held, Held::JumpFor(place) | Held::FlownFor(place) if place == self.next);
        let leap = if leaps || near_a_ledge || held_for_it {
            self.press_jump(me)
        } else {
            self.held = match self.held {
                Held::RanUp(place)
                | Held::RunUpBlocked(place)
                | Held::RunUpSpent(place)
                | Held::RunUpGivenUp(place)
                    if place == self.next =>
                {
                    self.held
                }
                Held::Nothing
                | Held::JumpFor(_)
                | Held::FlownFor(_)
                | Held::JumpBefore
                | Held::RunUp(_)
                | Held::RanUp(_)
                | Held::RunUpBlocked(_)
                | Held::RunUpSpent(_)
                | Held::RunUpGivenUp(_) => Held::Nothing,
            };
            Leap::Run
        };
        let swim = match (swimming, up) {
            (true, up) if up > 0.0 => Swim::Up,
            (true, up) if up < 0.0 => Swim::Down,
            _ => Swim::Level,
        };
        // A place all but overhead is faced along the move to it from the place before, as a
        // swimmer faces the rim it climbs out over (`CheckWaterJump` looks ahead of the view).
        // Farther off, a walk keeps to the move's line, as along a beam: it aims a little ahead
        // of the point of the move beside it.
        let [_, yaw] = match before.filter(|&from| apart(from, point).0 > 0.0) {
            // One past a place below it, as on a lip over it, turns back to it.
            // Beside the place a ledge is jumped from, below it, it goes to the place itself.
            Some(_) if across <= REACHED_ACROSS && self.below_its_jump(standing(me)) => {
                angles_to(me.origin, point)
            }
            Some(from) if across <= REACHED_ACROSS && !(up < 0.0 && is_past(from, point, me)) => {
                angles_to(from, point)
            }
            Some(from) if !leaps => angles_to(me.origin, on_line(from, point, me.origin)),
            Some(_) | None => angles_to(me.origin, point),
        };
        let across_the_line = before
            .filter(|&from| {
                !swimming && (apart(from, point).0 > GAP || point.z() - from.z() > STEP_HEIGHT)
            })
            .and_then(|from| {
                Fall::of(from, point, self.floor_past(from, point), me)
                    .and_then(|fall| fall.braked())
                    .or_else(|| steered_across(from, point, me))
            });
        Some(Stride::Run {
            toward: point,
            yaw: across_the_line.unwrap_or(yaw) + self.aside(me),
            leap,
            swim,
        })
    }

    /// How far past the next place, `to`, its route walks on along the line of the move there from
    /// `from` (BOT-4.8): floor a leap may come down on.
    fn floor_past(&self, from: Vec3, to: Vec3) -> f32 {
        let (mut before, mut past) = (to, 0.0_f32);
        for &place in self.route.iter().skip(self.next.saturating_add(1)) {
            let Some(along) = straight_on(from, to, place).filter(|_| is_walked(before, place))
            else {
                break;
            };
            past = past.max(along);
            before = place;
        }
        past
    }

    /// Looks for the floor a walker runs up to a gap on (BOT-4.8), as the world is now: with none
    /// [`FLOOR_BEHIND`] it on its way back, it runs up from where it stands, and with none under
    /// its middle or half its width ahead of it then, it leaps. With none where it would stop as it
    /// turns back, it goes back no farther and leaps (BOT-4.14). Called before each stride.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when the trace stops the engine.
    pub fn watch_floor(
        &mut self,
        world: &mut World,
        progs: &Progs<'_>,
        me: &Body,
    ) -> Result<(), WorldError> {
        let Some((from, to)) = self.move_made() else {
            return Ok(());
        };
        let to = self.entering.unwrap_or(to);
        let mut floor_at = |along: f32| -> Result<bool, WorldError> {
            let Some([above, below]) = under(from, to, me, along) else {
                return Ok(true);
            };
            let floor = world.trace_line_past(progs, above, below, me.number)?;
            Ok(floor.point.is_some())
        };
        match self.held {
            Held::RunUp(place) => {
                if !floor_at(-FLOOR_BEHIND)? {
                    self.held = Held::RunUpBlocked(place);
                } else if let Some(stop) = stops_at(from, to, me)
                    && !floor_at(stop - PLAYER_HALF_WIDTH)?
                {
                    self.held = Held::RunUpGivenUp(place);
                }
            }
            Held::RunUpBlocked(place) => {
                if !floor_at(0.0)? && !floor_at(PLAYER_HALF_WIDTH)? {
                    self.held = Held::RunUpSpent(place);
                }
            }
            Held::Nothing
            | Held::JumpFor(_)
            | Held::FlownFor(_)
            | Held::JumpBefore
            | Held::RanUp(_)
            | Held::RunUpSpent(_)
            | Held::RunUpGivenUp(_) => {}
        }
        Ok(())
    }

    /// The stride of a walker that calls a plat down to ride it up to the next place (BOT-4.8),
    /// `None` when it calls none: under the plat, below the place before, its lowered top, it
    /// waits [`CALL_TIME`]; then it goes back along the route to a place [`CLEAR_OF_PLAT`]
    /// across and waits there for the plat to come down, before it walks on to step onto it.
    fn call_plat(&mut self, me: &Body) -> Option<Stride> {
        let now = self.now?;
        let stage = self.call.as_ref().map(|call| call.stage);
        match stage {
            Some(CallStage::Clear { back, until }) => self.step_clear(me, back, until),
            Some(CallStage::Down)
                if self.call.as_ref().map(|call| call.to) == self.next_place() =>
            {
                None
            }
            Some(CallStage::Ready | CallStage::Under(_) | CallStage::Down) | None => {
                let Some((under, top, to)) = self.under_plat(me) else {
                    if let Some(call) = &mut self.call {
                        call.stage = match call.stage {
                            CallStage::Under(_) => CallStage::Ready,
                            stage => stage,
                        };
                    }
                    return None;
                };
                let stage = match stage {
                    Some(CallStage::Under(since)) if now - since < CALL_TIME => {
                        return Some(Stride::Wait);
                    }
                    Some(CallStage::Under(_)) => {
                        let down = f64::from((to.z() - top.z()) / PLAT_SPEED);
                        CallStage::Clear {
                            back: 0,
                            until: now + down + CALL_TIME,
                        }
                    }
                    Some(CallStage::Ready | CallStage::Clear { .. } | CallStage::Down) | None => {
                        CallStage::Under(now)
                    }
                };
                let trail = self.trail(under, top, to);
                self.call = Some(Call { to, trail, stage });
                Some(Stride::Wait)
            }
        }
    }

    /// The stride back to the place `back` of the trail from under a called plat and on to its
    /// last, where the walker waits till `until`; then the route is walked from there.
    fn step_clear(&mut self, me: &Body, back: usize, until: f64) -> Option<Stride> {
        let early = self.now? < until;
        let call = self.call.as_mut()?;
        let to = call.trail.get(back).copied();
        if !early {
            call.stage = CallStage::Down;
            if let Some(from) = self.route.iter().position(|&place| Some(place) == to) {
                self.next = from;
            }
            return None;
        }
        let to = to?;
        if apart(standing(me), to).0 > REACHED_ACROSS {
            let [_, yaw] = angles_to(me.origin, to);
            return Some(Stride::Run {
                toward: to,
                yaw,
                leap: Leap::Run,
                swim: Swim::Level,
            });
        }
        let next = back.saturating_add(1);
        if next < call.trail.len()
            && let CallStage::Clear { back, .. } = &mut call.stage
        {
            *back = next;
        }
        Some(Stride::Wait)
    }

    /// The place of the route under the plat `me` stands under, to be carried up to the next
    /// place, with the plat's lowered top and that next place (BOT-4.8).
    fn under_plat(&self, me: &Body) -> Option<(usize, Vec3, Vec3)> {
        let at = standing(me);
        let to = self.next_place()?;
        let under = self.next.checked_sub(1)?;
        let top = *self.route.get(under)?;
        let carried = to.z() - top.z() > JUMP_HEIGHT;
        let overhead = apart(at, to).0 <= REACHED_ACROSS;
        let below = top.z() - at.z() > UNDER_PLAT && apart(top, to).0 <= REACHED_ACROSS;
        (carried && overhead && below && has_flag(me, FL_ONGROUND)).then_some((under, top, to))
    }

    /// The places back along the route from `under`, to the first [`CLEAR_OF_PLAT`] across from
    /// `top`; those of the plat's last call when the route starts nearer, as one chosen under it.
    fn trail(&self, under: usize, top: Vec3, to: Vec3) -> Vec<Vec3> {
        let mut trail = Vec::new();
        for &place in self.route.iter().take(under).rev() {
            trail.push(place);
            if apart(place, top).0 >= CLEAR_OF_PLAT {
                return trail;
            }
        }
        match &self.call {
            // The same place of the graph: its coordinates are copied, not computed, so they
            // compare exactly.
            Some(call) if call.to == to && !call.trail.is_empty() => call.trail.clone(),
            Some(_) | None => trail,
        }
    }

    /// How far aside a run turns (BOT-4.8): 0 while the walker moves; once it has been still on
    /// the ground out of the water for [`STALL_STRIDES`] strides, [`SIDESTEP`] to one side for as
    /// many.
    fn aside(&mut self, me: &Body) -> f32 {
        let still = Self::still(me);
        let (stall, turn) = match self.stall {
            Stall::Aside { strides, side } => {
                let stall = match strides.checked_sub(1) {
                    Some(more @ 1..) => Stall::Aside {
                        strides: more,
                        side,
                    },
                    Some(0) | None => Stall::Still(0),
                };
                (stall, side.turn())
            }
            Stall::Still(strides) if still && strides.saturating_add(1) >= STALL_STRIDES => {
                let side = self.aside;
                self.aside = side.other();
                (
                    Stall::Aside {
                        strides: STALL_STRIDES,
                        side,
                    },
                    0.0,
                )
            }
            Stall::Still(strides) if still => (Stall::Still(strides.saturating_add(1)), 0.0),
            Stall::Still(_) => (Stall::Still(0), 0.0),
        };
        self.stall = stall;
        turn
    }

    /// Whether a walker runs slower than [`STALL_SPEED`] on the ground out of the water
    /// (BOT-4.8).
    fn still(me: &Body) -> bool {
        has_flag(me, FL_ONGROUND)
            && me.waterlevel < WAIST_DEEP
            && me.velocity.x().hypot(me.velocity.y()) < STALL_SPEED
    }

    /// Where a walker short of speed at `gap` goes back to, to run up to it (BOT-4.8): on its
    /// near side, within a step of its height, on the ground with nothing held, it goes back
    /// [`RUN_UP`], then runs at it; once for each gap, so one slow or off its line again leaps from
    /// where it stands. Still for [`STALL_STRIDES`] strides on the way back, as
    /// against a wall behind it, it gives the run-up up and leaps from where it stands.
    fn run_up(&mut self, me: &Body, gap: &Gap) -> Option<Vec3> {
        match self.held {
            Held::RunUp(place)
                if place == self.next && gap.along > -RUN_UP && gap.rise.abs() <= STEP_HEIGHT =>
            {
                let strides = match self.stall {
                    Stall::Still(strides) if Self::still(me) => strides.saturating_add(1),
                    Stall::Still(_) | Stall::Aside { .. } => 0,
                };
                if strides >= STALL_STRIDES {
                    self.stall = Stall::Still(0);
                    self.held = Held::RunUpBlocked(place);
                    gap.onto_line()
                } else {
                    self.stall = Stall::Still(strides);
                    Some(gap.back)
                }
            }
            Held::RunUpBlocked(place) if place == self.next => gap.onto_line(),
            Held::RunUpSpent(place) | Held::RunUpGivenUp(place) if place == self.next => None,
            Held::RunUp(place) if place == self.next => {
                self.held = Held::RanUp(place);
                None
            }
            Held::RunUp(_)
            | Held::RunUpBlocked(_)
            | Held::RunUpSpent(_)
            | Held::RunUpGivenUp(_) => {
                self.held = Held::Nothing;
                None
            }
            Held::RanUp(place) if place != self.next => {
                self.held = Held::Nothing;
                None
            }
            // On floor the leap goes over, as where it came down on it, it runs on. Lower, as in
            // a trench, it jumps again.
            Held::Nothing | Held::RanUp(_)
                if has_flag(me, FL_ONGROUND)
                    && gap.along > GAP
                    && gap.rise.abs() <= STEP_HEIGHT =>
            {
                self.held = Held::RunUpBlocked(self.next);
                None
            }
            Held::Nothing | Held::RanUp(_)
                if has_flag(me, FL_ONGROUND)
                    && gap.rise.abs() <= STEP_HEIGHT
                    && gap.along >= -REACHED_ACROSS
                    && (gap.speed < gap.needs || gap.aside > WIDE) =>
            {
                if self.held == Held::RanUp(self.next) {
                    self.held = Held::RunUpBlocked(self.next);
                    return gap.onto_line();
                }
                self.held = Held::RunUp(self.next);
                Some(gap.back)
            }
            Held::Nothing
            | Held::RanUp(_)
            | Held::JumpFor(_)
            | Held::FlownFor(_)
            | Held::JumpBefore => None,
        }
    }

    /// The jump toward the next place (BOT-4.7): pressed on the ground when nothing is held,
    /// and held for that place in the air; let go when it is held for another place, or when
    /// the walker lands again short of the place, so a later stride presses it anew.
    fn press_jump(&mut self, me: &Body) -> Leap {
        let grounded = has_flag(me, FL_ONGROUND);
        match self.held {
            Held::JumpFor(place) if place == self.next => {
                if !grounded {
                    self.held = Held::FlownFor(place);
                }
                Leap::Jump
            }
            Held::FlownFor(place) if place == self.next && !grounded => Leap::Jump,
            Held::Nothing if grounded => {
                self.held = Held::JumpFor(self.next);
                Leap::Jump
            }
            Held::RanUp(place)
            | Held::RunUpBlocked(place)
            | Held::RunUpSpent(place)
            | Held::RunUpGivenUp(place)
                if place == self.next && grounded =>
            {
                self.held = Held::JumpFor(place);
                Leap::Jump
            }
            Held::Nothing => Leap::Run,
            Held::JumpFor(_)
            | Held::FlownFor(_)
            | Held::JumpBefore
            | Held::RunUp(_)
            | Held::RanUp(_)
            | Held::RunUpBlocked(_)
            | Held::RunUpSpent(_)
            | Held::RunUpGivenUp(_) => {
                self.held = Held::Nothing;
                Leap::Run
            }
        }
    }
}

/// Whether the move from `from` to `to` is walked: no leap across a gap, and no ledge or drop
/// higher than a step (BOT-4.8).
pub(crate) fn is_walked(from: Vec3, to: Vec3) -> bool {
    let (across, up) = apart(from, to);
    across <= GAP && up.abs() <= STEP_HEIGHT
}

/// Whether a walker at `at` stands too low to jump for the ledge `to` as the graph jumps it
/// from `from` (BOT-4.8): below `from`, where the ledge may be out of a jump's reach, but for a
/// little below it, as beside it on a slope, where it is not.
fn too_low_to_jump(from: Vec3, to: Vec3, at: Vec3) -> bool {
    let climb = to.z() - from.z();
    let below = from.z() - at.z();
    let reached = below <= SLOPED_BELOW && to.z() - at.z() <= QW_JUMP;
    climb > STEP_HEIGHT && climb <= JUMP_HEIGHT && below > JUMPED_BELOW && !reached
}

/// Whether a walker on the ground at `at`, still below the ledge `to`, is out of reach of the
/// place `from` the graph jumps it from (BOT-4.8): a ledge's edge may be higher there.
fn strayed(from: Vec3, to: Vec3, at: Vec3) -> bool {
    let (across, climb) = apart(from, to);
    across <= GAP
        && climb > STEP_HEIGHT
        && climb <= JUMP_HEIGHT
        && to.z() - at.z() > STEP_HEIGHT
        && apart(from, at).0 > REACHED_ACROSS
}

/// The way across from `from` to `to`, a unit long; `None` straight up or down.
fn way_to(from: Vec3, to: Vec3) -> Option<[f32; 2]> {
    let (length, _) = apart(from, to);
    let way = [(to.x() - from.x()) / length, (to.y() - from.y()) / length];
    way.iter().all(|part| part.is_finite()).then_some(way)
}

/// How far past `to` along the move there from `from` the point `at` is, `None` when it is more than
/// [`WIDE`] off the move's line.
fn straight_on(from: Vec3, to: Vec3, at: Vec3) -> Option<f32> {
    let [way_x, way_y] = way_to(from, to)?;
    let (x, y) = (at.x() - to.x(), at.y() - to.y());
    ((x * way_y - y * way_x).abs() <= WIDE).then_some(x * way_x + y * way_y)
}

/// The line down `along` from `me` the way of a move from `from` to `to`, behind it when below 0,
/// in which there is floor to run on: from its origin's height to a step under its feet
/// (BOT-4.8).
pub(crate) fn under(from: Vec3, to: Vec3, me: &Body, along: f32) -> Option<[Vec3; 2]> {
    let [way_x, way_y] = way_to(from, to)?;
    let [x, y, z] = me.origin.get();
    let (x, y) = (x + way_x * along, y + way_y * along);
    Some([
        Vec3::new(x, y, z),
        Vec3::new(x, y, me.abs.mins().z() - STEP_HEIGHT),
    ])
}

/// How far along the move from `from` to `to` a walker that turns back comes before it stops
/// (BOT-4.14), `None` when it does not run toward `to`: running back takes
/// [`Motion::braking`] a second off its speed, and friction its share of the speed, which halves on
/// average.
fn stops_at(from: Vec3, to: Vec3, me: &Body) -> Option<f32> {
    let [way_x, way_y] = way_to(from, to)?;
    let speed = me.velocity.x() * way_x + me.velocity.y() * way_y;
    (speed > 0.0)
        .then(|| speed * speed / (2.0 * me.motion.braking(RUN) + me.motion.friction * speed))
}

/// Where a walker in the air on its way along a move comes down (BOT-4.8).
struct Fall {
    /// In how many seconds it falls to the height of the place the move goes to.
    time: f32,
    /// How far past the floor there its speed carries it by then: below 0 when not over it.
    over: f32,
    /// The yaw of the move.
    line: f32,
    /// What running back takes off its speed in [`BRAKE_TIME`]: no more than leaves it going back at
    /// [`AIR_SPEED`].
    brake: f32,
}

impl Fall {
    /// The fall of `me` on its way from `from` to `to`, whose floor goes on `floor` past it;
    /// `None` on the ground, when it does not come up to the place, or on a move straight up or
    /// down.
    fn of(from: Vec3, to: Vec3, floor: f32, me: &Body) -> Option<Self> {
        let [way_x, way_y] = way_to(from, to)?;
        let at = standing(me);
        let [speed_x, speed_y, rising] = me.velocity.get();
        let gravity = me.motion.gravity;
        let time =
            (rising + (rising * rising + 2.0 * gravity * (at.z() - to.z())).sqrt()) / gravity;
        if has_flag(me, FL_ONGROUND) || !time.is_finite() {
            return None;
        }
        let past = (at.x() - to.x()) * way_x + (at.y() - to.y()) * way_y;
        let speed = speed_x * way_x + speed_y * way_y;
        Some(Self {
            time,
            over: past + speed * time - floor,
            line: way_y.atan2(way_x).to_degrees(),
            brake: (me.motion.braking(RUN) * BRAKE_TIME).min((speed + AIR_SPEED).max(0.0)),
        })
    }

    /// The yaw back along the move when the walker comes down over the floor by more than braking
    /// for [`BRAKE_TIME`] takes off that once it is done, so it comes down on it, nor short of the
    /// place.
    fn braked(&self) -> Option<f32> {
        let left = (self.time - BRAKE_TIME).max(0.0);
        (self.over > self.brake * left).then_some(self.line + HALF_TURN)
    }
}

/// The yaw a walker in the air on a jump from `from` to `to` turns to (BOT-4.8). In the air a
/// player gains speed only up to 30 the way it runs (PHYS-9.4), so running at the place, as fast
/// as it flies there already, takes no drift off. It turns one of these ways, the first that
/// holds:
///
/// - Square across the jump's line, when its drift carries it more than [`WIDE`] of the line by the
///   time it comes down to the height of `to`, or in a standing jump's time while it is under it.
/// - Along the line of a leap, once it is past the far side, so it does not turn back over the gap.
/// - Square across its own course, when that passes the place of a leap more than [`WIDE`] to one
///   side, as while it slides along the side of a ledge it struck (BOT-4.15).
///
/// `None` on the ground or near enough the line.
fn steered_across(from: Vec3, to: Vec3, me: &Body) -> Option<f32> {
    let [way_x, way_y] = way_to(from, to)?;
    if has_flag(me, FL_ONGROUND) {
        return None;
    }
    let at = standing(me);
    let (x, y) = (at.x() - from.x(), at.y() - from.y());
    let [speed_x, speed_y, _] = me.velocity.get();
    let (length, _) = apart(from, to);
    let leapt = length > GAP;
    let ahead = length - (x * way_x + y * way_y);
    let fast = speed_x * way_x + speed_y * way_y > AIR_SPEED;
    let flies = Fall::of(from, to, 0.0, me).map_or_else(|| me.motion.jump_time(), |fall| fall.time);
    // To the left of the line, and the speed that way.
    let left = y * way_x - x * way_y;
    let drift = speed_y * way_x - speed_x * way_y;
    let wide = left + drift * flies;
    let line = way_y.atan2(way_x).to_degrees();
    if fast && wide.abs() > WIDE {
        return Some(line - QUARTER_TURN.copysign(wide));
    }
    if ahead < 0.0 {
        return (fast && leapt).then_some(line);
    }
    // How far to the left of the place its course goes by, as it comes nearer the place.
    let (to_x, to_y) = (to.x() - at.x(), to.y() - at.y());
    let speed = speed_x.hypot(speed_y);
    let nearer = speed > AIR_SPEED && speed_x * to_x + speed_y * to_y > 0.0;
    let passes = (speed_y * to_x - speed_x * to_y) / speed;
    let course = speed_y.atan2(speed_x).to_degrees();
    (leapt && nearer && passes.abs() > WIDE).then(|| course - QUARTER_TURN.copysign(passes))
}

/// The point [`LOOK_AHEAD`] along the move from `from` to `to` past the point of it beside
/// `at`, across, and no farther than `to` (BOT-4.8).
fn on_line(from: Vec3, to: Vec3, at: Vec3) -> Vec3 {
    let (length, _) = apart(from, to);
    let way = [(to.x() - from.x()) / length, (to.y() - from.y()) / length];
    let beside = (at.x() - from.x()) * way[0] + (at.y() - from.y()) * way[1];
    let along = (beside + LOOK_AHEAD).clamp(0.0, length);
    Vec3::new(from.x() + way[0] * along, from.y() + way[1] * along, to.z())
}

/// Whether `me` is past `to` along the move there from `from`, across (BOT-4.8).
fn is_past(from: Vec3, to: Vec3, me: &Body) -> bool {
    let [x, y, _] = me.origin.get();
    way_to(from, to).is_some_and(|[way_x, way_y]| (x - to.x()) * way_x + (y - to.y()) * way_y > 0.0)
}

/// Whether `me` running off the edge at `from` at [`LEAP_SPEED`], or as fast as it runs, comes across to `to`'s place in the
/// time it falls to `to`'s height (BOT-4.8): a drop, not a gap to jump.
fn run_off(from: Vec3, to: Vec3, me: &Body) -> bool {
    let (across, up) = apart(from, to);
    let fall = (-up).max(0.0);
    across <= LEAP_SPEED.min(me.motion.run_speed(RUN)) * (fall * 2.0 / me.motion.gravity).sqrt()
}

/// Whether `at` is past `to` along a leap from `from` across a gap, more than [`GAP`] long, and
/// within [`REACHED_ACROSS`] of the leap's line (BOT-4.8).
fn past_a_leap(from: Vec3, to: Vec3, at: Vec3) -> bool {
    let (length, _) = apart(from, to);
    if length <= GAP {
        return false;
    }
    let way = [(to.x() - from.x()) / length, (to.y() - from.y()) / length];
    let [dx, dy] = [at.x() - from.x(), at.y() - from.y()];
    let along = dx * way[0] + dy * way[1];
    let aside = (dx * way[1] - dy * way[0]).abs();
    along >= length && aside <= REACHED_ACROSS
}

/// A walker before a gap the graph leapt from `from` to the next place (BOT-4.8).
struct Gap {
    /// How far past `from` the walker is toward the place, across: below 0 short of it.
    along: f32,
    /// How far it is to either side of the leap's line.
    aside: f32,
    /// How fast it runs toward the place, across, and how fast it has to to leap the gap.
    speed: f32,
    needs: f32,
    /// How far above the walker's feet the near side is: about 0 while it stands on that side.
    rise: f32,
    /// The place it is leapt from.
    near: Vec3,
    /// Where it runs up from: [`RUN_UP`] back from `from`.
    back: Vec3,
}

impl Gap {
    /// Where a walker that cannot go back to run up comes on to the leap's line (BOT-4.8): the
    /// place it is leapt from, while it is farther than [`WIDE`] off the line on that side.
    fn onto_line(&self) -> Option<Vec3> {
        (self.aside > WIDE && self.along <= GAP).then_some(self.near)
    }

    fn of(from: Vec3, point: Vec3, me: &Body) -> Self {
        let (across, up) = apart(from, point);
        let way = [
            (point.x() - from.x()) / across,
            (point.y() - from.y()) / across,
        ];
        let at = standing(me);
        let gravity = me.motion.gravity;
        // How many times as long as over a level gap it flies, landing lower or higher.
        let flies = 1.0_f32.midpoint(
            (1.0 - 2.0 * gravity * up / (JUMP_SPEED * JUMP_SPEED))
                .max(0.0)
                .sqrt(),
        );
        Self {
            rise: from.z() - at.z(),
            along: (at.x() - from.x()) * way[0] + (at.y() - from.y()) * way[1],
            aside: ((at.y() - from.y()) * way[0] - (at.x() - from.x()) * way[1]).abs(),
            speed: me.velocity.x() * way[0] + me.velocity.y() * way[1],
            needs: (across / LEAP * Motion::DECLARED.max_speed / flies * gravity
                / Motion::DECLARED.gravity)
                .max(LEAP_SPEED)
                .min(MOST_LEAP_SHARE * me.motion.run_speed(RUN)),
            near: from,
            back: Vec3::new(
                from.x() - way[0] * RUN_UP,
                from.y() - way[1] * RUN_UP,
                from.z(),
            ),
        }
    }
}
