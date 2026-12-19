// SPDX-License-Identifier: GPL-3.0-or-later

//! The passage between two rooms: a run of convex pieces from one's doorway to the other's,
//! each taken out of the rock in turn. It runs straight, jogs aside at half a right angle and
//! back, or steps aside in an S of square bends, through the middle of a wall or on the
//! diagonal from a cut corner. It is square or under an arch whose corners are cut at half a
//! right angle, with stairs where the floors differ and a door at its higher end when it has
//! one. Every piece's corners are on whole units, a multiple of 8, and its faces level,
//! upright or at half a right angle, so the rock it leaves keeps its corners on the grid too
//! (`mass`).

use qs_units::{DBounds, DVec3};
use qs_map::{Brush, BrushError};

use crate::layout::{Climb, Doorway, Form, Heading, Link, Plan, Side, Span};
use crate::mass::{Coat, Mass};
use crate::rooms::STAND;
use crate::theme::Paints;

#[cfg(test)]
mod tests;

/// Half a passage's width: a large monster's box is 64 wide.
pub(crate) const HALF_WIDTH: f64 = 56.0;
/// Half a passage's width on the diagonal, in steps of its heading (`Heading::facing`), one
/// unit in x and one in y: 40 of them are 56.6 square to it, about [`HALF_WIDTH`].
pub(crate) const CORNER_HALF_WIDTH: f64 = 40.0;
/// A passage's height above its higher floor.
pub(crate) const HEIGHT: f64 = 128.0;
/// How much of an arch's upper corners is cut.
const ARCH_CUT: f64 = 32.0;
/// A step's height, which a walking player climbs (PHYS-8.3), and the depths a step may
/// have, the easiest first.
const STEP_RISE: f64 = 16.0;
const STEP_DEPTHS: [f64; 3] = [32.0, 24.0, 16.0];
/// The level floor a flight of stairs keeps at each end.
const LANDING: f64 = 32.0;
/// Where a door stands from the end of its passage, and how thick it is.
const DOOR_FROM_END: f64 = 8.0;
const DOOR_THICK: f64 = 16.0;
/// How far a canyon's opening keeps from its courtyards' corners.
const OPEN_MARGIN: f64 = 32.0;
/// The level floor a lift passage keeps at each end, before its shaft.
const LIFT_LANDING: f64 = 64.0;
/// How thick a lift is.
const LIFT_THICK: f64 = 16.0;
/// How bright a passage's light is, and how far under its ceiling it hangs.
const LIGHT: f64 = 120.0;
const LIGHT_DROP: f64 = 24.0;
/// How far apart a long corridor's lights are, and how near its ends the last may be.
const LIT_RUN: f64 = 192.0;
const LIT_END: f64 = 64.0;
/// The straight run a bent passage keeps at each end, which holds its door.
const BENT_END: f64 = 32.0;
const _: () = assert!(
    DOOR_FROM_END + DOOR_THICK <= BENT_END,
    "a bent passage's door stands in its straight end"
);
/// How far a jog steps aside, and half how wide it is across the passage while it does: 160
/// across, at half a right angle, is 113 square to it, about a corridor's width. The jog is
/// wider than the runs it joins, so each run's end opens whole into it.
const JOG_STEP: f64 = 96.0;
const JOG_HALF: f64 = 80.0;
/// How far an elbow steps aside: a corridor's width and a wall more, so the run beyond its
/// bend is out of sight of its doorway. And the least run between its two bends.
const ELBOW_STEP: f64 = 128.0;
const ELBOW_RUN: f64 = 32.0;

impl Form {
    /// Where across the passage its middle run is, between ends at `over`: a straight
    /// passage's at its first end's; a jog's a step aside from there, toward its lean; an
    /// elbow's a step aside the same way and back, or at its second end's when the ends are
    /// not opposite, so it steps aside once.
    pub(crate) fn aside(self, over: [f64; 2]) -> f64 {
        let [first, second] = over;
        match self {
            Self::Straight => first,
            Self::Jog(lean) => first + JOG_STEP * lean.sign(),
            Self::Elbow(_) if (second - first).abs() > 0.0 => second,
            Self::Elbow(lean) => first + ELBOW_STEP * lean.sign(),
        }
    }

    /// How far across from the middle of its rooms' walls a passage of this form between
    /// doorways at `over` reaches: to the far side of the farthest of its runs.
    pub(crate) fn reach_aside(self, over: [f64; 2]) -> f64 {
        let [first, second] = over;
        first.abs().max(second.abs()).max(self.aside(over).abs()) + HALF_WIDTH
    }

    /// The least length of a passage of this form that climbs `climb`: its stairs, a
    /// landing at each end of them, and the runs and bends of its form. A bent passage's
    /// stairs are on the run between its bends.
    pub(crate) fn least_length(self, climb: f64, over: [f64; 2]) -> f64 {
        let climb = climb.abs();
        let flight = (climb / STEP_RISE) * STEP_RISE + LANDING + LANDING;
        let climbs = climb > 0.0;
        let [first, second] = over;
        let aside = self.aside(over);
        match self {
            Self::Straight => flight,
            Self::Jog(_) => {
                let run = if climbs { flight } else { 0.0 };
                BENT_END + (aside - first).abs() + run + (aside - second).abs() + BENT_END
            }
            Self::Elbow(_) => {
                let run = if climbs { flight } else { ELBOW_RUN };
                let bends = (HALF_WIDTH + HALF_WIDTH) * 2.0;
                BENT_END + bends + run + BENT_END
            }
        }
    }
}

/// Whether a piece of a passage runs down it or turns aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Down the passage, as wide all along: it takes an arch, and may hold stairs.
    Along,
    /// Aside, at half a right angle or square across: a jog's or an elbow's bend.
    Aside,
}

/// A convex piece of a passage's space, in the passage's own frame.
#[derive(Clone, Copy, Debug)]
struct Piece {
    /// From where to where down the passage.
    along: [f64; 2],
    /// Across the passage at its first end and at its second.
    over: [[f64; 2]; 2],
    /// How it runs.
    way: Way,
}

impl Piece {
    /// A piece down the passage from `along[0]` to `along[1]`, `over` across it all along.
    const fn run(along: [f64; 2], over: [f64; 2]) -> Self {
        Self {
            along,
            over: [over, over],
            way: Way::Along,
        }
    }

    /// How far across the passage it reaches at `at` down it.
    fn over_at(&self, at: f64) -> [f64; 2] {
        let [a0, a1] = self.along;
        let [[l0, h0], [l1, h1]] = self.over;
        let part = if a1 > a0 { (at - a0) / (a1 - a0) } else { 0.0 };
        [l0 + (l1 - l0) * part, h0 + (h1 - h0) * part]
    }
}

/// A flight of steps in a passage, measured up it from its lower end.
#[derive(Clone, Copy, Debug)]
struct Flight {
    /// A step's depth.
    depth: f64,
    /// How many steps there are.
    count: f64,
    /// How far the first step's edge is from the passage's lower end.
    edge: f64,
    /// How far the run that holds the steps reaches from the lower end: each step is a slab
    /// from its own edge to there.
    end: f64,
}

/// A passage being built.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Passage {
    /// Where it leaves its first room: the middle of that room's doorway, at height 0.
    start: [f64; 2],
    /// The way it leaves its first room.
    heading: Heading,
    /// How long it is, in steps of its heading (`Heading::facing`).
    length: f64,
    /// The floor at its start and at its end.
    floors: [f64; 2],
    /// What stands in it.
    doorway: Doorway,
    /// How it climbs.
    climb: Climb,
    /// Half its width.
    half_width: f64,
    /// Its height above its higher floor.
    height: f64,
    /// How wide it is: a corridor, or a canyon's opening under the sky.
    span: Span,
    /// The form it takes.
    form: Form,
    /// How far across from the middle of its line its doorway is, at its first end and at its
    /// second, measured to the left of its heading.
    over: [f64; 2],
}

/// What a passage adds to the level besides its space.
#[derive(Clone, Debug, Default)]
pub(crate) struct Passed {
    /// Solid brushes of the world: its steps.
    pub(crate) solids: Vec<Brush>,
    /// Its door, with whether it needs the key.
    pub(crate) door: Option<(Brush, Doorway)>,
    /// Its lights: at its bend, or a straight one's middle, then along a long straight one.
    pub(crate) lights: Vec<(DVec3, f64)>,
    /// Its lift, drawn at the top, and how far it moves down.
    pub(crate) lift: Option<(Brush, f64)>,
    /// Where a player stands at its bend, or a straight passage's middle, on its middle line.
    pub(crate) bend: DVec3,
    /// Where something may lie on its floor, under [`Passed::bend`]: `None` for a passage that
    /// climbs, whose middle may be a step or a lift.
    pub(crate) spot: Option<DVec3>,
}

impl Passage {
    /// The passage of `link` in `plan`; `None` for a link to a room that is not there.
    pub(crate) fn of(plan: &Plan, link: &Link) -> Option<Self> {
        let from = plan.room_of(link.from)?;
        let to = plan.room_of(link.to)?;
        let floors = [
            from.door_floor(link.heading),
            to.door_floor(link.heading.opposite()),
        ];
        // A canyon's opening is as wide as the narrower courtyard, less its corner's wall, and
        // as high as the lower one's sky.
        let (half_width, height) = match (link.heading, link.span) {
            (Heading::Wall(side), Span::Open) => {
                let across = side.across()[0];
                let narrower = from.reach(across).min(to.reach(across)) - OPEN_MARGIN;
                let lower = (from.floor + from.height).min(to.floor + to.height);
                (narrower, lower - floors[0].max(floors[1]))
            }
            (Heading::Wall(_), Span::Corridor) => (HALF_WIDTH, HEIGHT),
            (Heading::Corner(_), Span::Corridor | Span::Open) => (CORNER_HALF_WIDTH, HEIGHT),
        };
        Some(Self {
            start: from.door_at(link.heading),
            heading: link.heading,
            length: plan.length_of(link)?,
            floors,
            doorway: link.doorway,
            climb: link.climb,
            half_width,
            height,
            span: link.span,
            form: link.form,
            over: link.over,
        })
    }

    /// The straight passage from `start`, leaving by `side`, `length` long, between the
    /// floors `floors` at its two ends, with `doorway` in it.
    pub(crate) const fn new(
        start: [f64; 2],
        side: Side,
        length: f64,
        floors: [f64; 2],
        doorway: Doorway,
    ) -> Self {
        Self {
            start,
            heading: Heading::Wall(side),
            length,
            floors,
            doorway,
            climb: Climb::Stairs,
            half_width: HALF_WIDTH,
            height: HEIGHT,
            span: Span::Corridor,
            form: Form::Straight,
            over: [0.0, 0.0],
        }
    }

    /// The rock a passage alone is taken out of: the box around its space with `wall` around
    /// it, above it and below it, and none at its ends, which open onto what it joins; `None`
    /// for a passage of no length.
    pub(crate) fn shell(&self, wall: f64) -> Option<DBounds> {
        let [low, high] = self.low_high();
        let pieces = self.pieces();
        let lowest = pieces
            .iter()
            .flat_map(|piece| piece.over)
            .map(|[low, _]| low)
            .fold(0.0, f64::min);
        let highest = pieces
            .iter()
            .flat_map(|piece| piece.over)
            .map(|[_, high]| high)
            .fold(0.0, f64::max);
        let corners = self.quad(
            [0.0, self.length],
            [[lowest - wall, highest + wall]; 2],
            [low - wall, high + self.height + wall],
        );
        DBounds::around(&corners)
    }

    /// Its pieces, first end to second: one run when it is straight; a jog's runs and the
    /// pieces at half a right angle between them; an elbow's runs and the pieces square across
    /// between them. Each end's run is across from the middle line by that end's
    /// [`Passage::over`].
    fn pieces(&self) -> Vec<Piece> {
        let (w, length) = (self.half_width, self.length);
        let [first, second] = self.over;
        let aside = self.form.aside(self.over);
        let run = |along: [f64; 2], at: f64| Piece::run(along, [at - w, at + w]);
        let ends = |middle: Piece, bends: [Piece; 2]| {
            let [out, back] = bends;
            [
                run([0.0, BENT_END], first),
                out,
                middle,
                back,
                run([length - BENT_END, length], second),
            ]
            .into_iter()
            .filter(|piece| piece.along[1] > piece.along[0])
            .collect()
        };
        let middle = self.stair_run();
        let [out, back] = middle.along;
        match self.form {
            Form::Straight => vec![middle],
            Form::Jog(_) => {
                let leaning = |at: f64| [at - JOG_HALF, at + JOG_HALF];
                ends(
                    middle,
                    [
                        Piece {
                            along: [BENT_END, out],
                            over: [leaning(first), leaning(aside)],
                            way: Way::Aside,
                        },
                        Piece {
                            along: [back, length - BENT_END],
                            over: [leaning(aside), leaning(second)],
                            way: Way::Aside,
                        },
                    ],
                )
            }
            Form::Elbow(_) => {
                let across = |from: f64| {
                    let across = [from.min(aside) - w, from.max(aside) + w];
                    [across, across]
                };
                ends(
                    middle,
                    [
                        Piece {
                            along: [BENT_END, out],
                            over: across(first),
                            way: Way::Aside,
                        },
                        Piece {
                            along: [back, length - BENT_END],
                            over: across(second),
                            way: Way::Aside,
                        },
                    ],
                )
            }
        }
    }

    /// The run that holds its stairs: the whole of a straight passage, the run between a
    /// bent one's bends.
    fn stair_run(&self) -> Piece {
        let w = self.half_width;
        let [first, second] = self.over;
        let aside = self.form.aside(self.over);
        let along = match self.form {
            Form::Straight => [0.0, self.length],
            Form::Jog(_) => [
                BENT_END + (aside - first).abs(),
                self.length - BENT_END - (aside - second).abs(),
            ],
            Form::Elbow(_) => [BENT_END + w + w, self.length - BENT_END - w - w],
        };
        Piece::run(along, [aside - w, aside + w])
    }

    /// How far down the passage, and across it, its bend is: a straight passage's middle,
    /// the end of a jog's first step aside, the middle of an elbow's first bend.
    fn bend(&self) -> [f64; 2] {
        let [first, _] = self.over;
        let aside = self.form.aside(self.over);
        match self.form {
            Form::Straight => [self.length / 2.0, first],
            Form::Jog(_) => [BENT_END + (aside - first).abs(), aside],
            Form::Elbow(_) => [BENT_END + self.half_width, (first + aside) / 2.0],
        }
    }

    /// A corridor's lights: one at `along` and `over`, under the `ceiling` there, and in a
    /// straight one longer than [`LIT_RUN`] one more each [`LIT_RUN`] along it each way, under
    /// its ceiling where each stands. So a long corridor is lit along it by small lights, as id's
    /// are, not by one in its middle (`docs/level-study.md`, "lights", "light of the darkest
    /// tenth of the faces").
    fn lights(&self, along: f64, over: f64, ceiling: f64) -> Vec<(DVec3, f64)> {
        let mut lights = vec![(self.point(along, over, ceiling - LIGHT_DROP), LIGHT)];
        if self.form != Form::Straight {
            return lights;
        }
        let mut step = LIT_RUN;
        while along - step > LIT_END {
            for at in [along - step, along + step] {
                let [_, top] = self.heights_at(at);
                lights.push((self.point(at, over, top - LIGHT_DROP), LIGHT));
            }
            step += LIT_RUN;
        }
        lights
    }

    /// The corners of the piece of space from `along[0]` to `along[1]` down the passage,
    /// `over[0]` across it at the first and `over[1]` at the second, between the heights `z`.
    fn quad(&self, along: [f64; 2], over: [[f64; 2]; 2], [z0, z1]: [f64; 2]) -> Vec<DVec3> {
        let mut corners = Vec::new();
        for (at, [o0, o1]) in along.into_iter().zip(over) {
            for across in [o0, o1] {
                for z in [z0, z1] {
                    corners.push(self.point(at, across, z));
                }
            }
        }
        corners
    }

    /// The point `along` down the passage and `over` across it, at height `z`.
    fn point(&self, along: f64, over: f64, z: f64) -> DVec3 {
        let [fx, fy] = self.heading.facing();
        let [sx, sy] = self.start;
        // Across is a quarter turn from along.
        DVec3::new(sx + fx * along - fy * over, sy + fy * along + fx * over, z)
    }

    /// The lower and the higher of its two floors.
    fn low_high(&self) -> [f64; 2] {
        let [a, b] = self.floors;
        [a.min(b), a.max(b)]
    }

    /// Whether it neither climbs nor falls.
    fn level(&self) -> bool {
        let [low, high] = self.low_high();
        high <= low
    }

    /// Whether its floor rises from its first end to its second.
    fn rises_along(&self) -> bool {
        let [first, second] = self.floors;
        first < second
    }

    /// Whether it climbs by a lift.
    fn lifted(&self) -> bool {
        let [low, high] = self.low_high();
        self.climb == Climb::Lift && high > low
    }

    /// `range` down the passage measured from its lower end instead, or back: the passage
    /// turned round when it falls.
    fn uphill(&self, range: [f64; 2]) -> [f64; 2] {
        let [a0, a1] = range;
        if self.rises_along() {
            range
        } else {
            [self.length - a1, self.length - a0]
        }
    }

    /// The flight of steps between its floors, on its stair run: how many, how deep each is,
    /// and where it starts and ends from the passage's lower end; `None` for a level passage
    /// and for one with a lift.
    fn flight(&self) -> Option<Flight> {
        let [low, high] = self.low_high();
        let climb = high - low;
        if climb <= 0.0 || self.lifted() {
            return None;
        }
        let count = climb / STEP_RISE;
        let [r0, r1] = self.uphill(self.stair_run().along);
        let room = r1 - r0 - LANDING - LANDING;
        let depth = STEP_DEPTHS
            .into_iter()
            .find(|depth| depth * count <= room)
            .unwrap_or(STEP_RISE);
        Some(Flight {
            depth,
            count,
            edge: r0 + (r1 - r0 - depth * count) / 2.0,
            end: r1,
        })
    }

    /// The floor and the ceiling on the passage's middle line at `along` down it.
    fn heights_at(&self, along: f64) -> [f64; 2] {
        let [low, high] = self.low_high();
        let top = high + self.height;
        let [up, _] = self.uphill([along, along]);
        if self.lifted() {
            // The lower landing is at the lower floor; past it the lift, drawn up, and the
            // solid upper landing are at the higher.
            let floor = if up < LIFT_LANDING { low } else { high };
            return [floor, top];
        }
        let Some(flight) = self.flight() else {
            return [low, top];
        };
        if up <= flight.edge {
            return [low, low + self.height];
        }
        if up >= flight.end {
            return [high, top];
        }
        let climbed = (((up - flight.edge) / flight.depth).floor() + 1.0).min(flight.count);
        [low + climbed * STEP_RISE, top]
    }

    /// The space of `piece` from `along[0]` to `along[1]` down the passage, between the heights
    /// `z`: under an arch, its upper corners cut, when the passage is arched and the piece is a
    /// run through a wall, and with the faces it has otherwise. An arch at half a right angle
    /// would have faces at other angles.
    fn space(
        &self,
        paints: &Paints,
        piece: &Piece,
        along: [f64; 2],
        [floor, top]: [f64; 2],
    ) -> Result<Brush, BrushError> {
        let ceiling = match self.span {
            Span::Corridor => &paints.ceiling,
            Span::Open => paints.sky.as_ref().unwrap_or(&paints.ceiling),
        };
        let space = Coat::space(&paints.floor, ceiling, &paints.wall);
        let over = along.map(|at| piece.over_at(at));
        let arched = self.doorway == Doorway::Arch
            && piece.way == Way::Along
            && matches!(self.heading, Heading::Wall(_));
        if !arched {
            return space.hull(&self.quad(along, over, [floor, top]));
        }
        let mut corners = Vec::new();
        for (at, [left, right]) in along.into_iter().zip(over) {
            for (across, z) in [
                (left, floor),
                (right, floor),
                (right, top - ARCH_CUT),
                (right - ARCH_CUT, top),
                (left + ARCH_CUT, top),
                (left, top - ARCH_CUT),
            ] {
                corners.push(self.point(at, across, z));
            }
        }
        space.hull(&corners)
    }

    /// Takes the passage out of `mass` and builds its steps and its door. Its space is a
    /// doorway's height above the floor at each end: up to its first step it is that high
    /// above its lower floor, and from there on that high above its higher one, so each end
    /// is the doorway of the room it meets and no higher. The pieces past its stair run, at
    /// its higher end, are taken out from the higher floor up, the rock below them their
    /// floor.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a brush that could not be made.
    pub(crate) fn build(&self, mass: &mut Mass, paints: &Paints) -> Result<Passed, BrushError> {
        let [low, high] = self.low_high();
        let top = high + self.height;
        let below = [low, low + self.height];
        for piece in self.pieces() {
            let Some(flight) = self.flight() else {
                // A level passage, or one whose lift stays up under a player at its top
                // (`plat_center_touch`): the way down is off its lower end, a drop to the lower
                // landing, which a landing a doorway high would close with rock at the lift's
                // own height. So the whole passage is open up to the higher doorway's top.
                mass.carve(&self.space(paints, &piece, piece.along, [low, top])?)?;
                continue;
            };
            let [u0, u1] = self.uphill(piece.along);
            if u1 <= flight.edge {
                mass.carve(&self.space(paints, &piece, piece.along, below)?)?;
            } else if u0 >= flight.end {
                mass.carve(&self.space(paints, &piece, piece.along, [high, top])?)?;
            } else {
                // The stair run: its landing before the first step, and the rest.
                if u0 < flight.edge {
                    let landing = self.uphill([u0, flight.edge]);
                    mass.carve(&self.space(paints, &piece, landing, below)?)?;
                }
                let rest = self.uphill([flight.edge.max(u0), u1]);
                mass.carve(&self.space(paints, &piece, rest, [low, top])?)?;
            }
        }
        let [along, over] = self.bend();
        let [floor, ceiling] = self.heights_at(along);
        let mut passed = Passed {
            // A canyon's opening is lit by its courtyards and the sky; a corridor has a light,
            // at its bend.
            lights: match self.span {
                Span::Corridor => self.lights(along, over, ceiling),
                Span::Open => Vec::new(),
            },
            bend: self.point(along, over, floor + STAND),
            spot: self.level().then(|| self.point(along, over, floor)),
            ..Passed::default()
        };
        if self.lifted() {
            self.lift(paints, &mut passed)?;
        } else {
            self.steps(paints, &mut passed.solids)?;
        }
        // The door stands at the higher end, where the passage is no taller than it; a secret
        // door at the first end, flush with the wall of the room it is hidden in.
        let [first, second] = self.over;
        let (door_at, middle) = if self.doorway == Doorway::Secret {
            ([0.0, DOOR_THICK], first)
        } else if self.rises_along() {
            (
                [
                    self.length - DOOR_FROM_END - DOOR_THICK,
                    self.length - DOOR_FROM_END,
                ],
                second,
            )
        } else {
            ([DOOR_FROM_END, DOOR_FROM_END + DOOR_THICK], first)
        };
        let across = [[middle - self.half_width, middle + self.half_width]; 2];
        match self.doorway {
            Doorway::Open | Doorway::Arch => {}
            Doorway::Door | Doorway::Locked(_) | Doorway::Remote(_) => {
                let door =
                    Coat::all(&paints.door).hull(&self.quad(door_at, across, [high, top]))?;
                passed.door = Some((door, self.doorway));
            }
            Doorway::Secret => {
                // Painted as the wall it stands in, from the first end's floor.
                let [first, _] = self.floors;
                let door = Coat::all(&paints.wall).hull(&self.quad(
                    door_at,
                    across,
                    [first, first + self.height],
                ))?;
                passed.door = Some((door, self.doorway));
            }
        }
        Ok(passed)
    }

    /// The lift from its lower floor to its higher: a `func_plat` over the shaft between the
    /// landings, drawn at the top as id's plats are ("Plats are always drawn in the extended
    /// position", `plats.qc`) and moving down by the climb, and a solid upper landing.
    fn lift(&self, paints: &Paints, passed: &mut Passed) -> Result<(), BrushError> {
        let [low, high] = self.low_high();
        let [first, _] = self.over;
        let across = [[first - self.half_width, first + self.half_width]; 2];
        // Landings a player and more long: off the lift's lower end a player clears it before
        // their box meets the rock over the doorway beyond, which a landing as long as the box
        // is wide would not let them.
        let shaft = [LIFT_LANDING, self.length - LIFT_LANDING];
        let upper = self.uphill([self.length - LIFT_LANDING, self.length]);
        let deck = Coat::all(&paints.floor);
        passed
            .solids
            .push(deck.hull(&self.quad(upper, across, [low, high]))?);
        let plat = deck.hull(&self.quad(shaft, across, [high - LIFT_THICK, high]))?;
        passed.lift = Some((plat, high - low));
        Ok(())
    }

    /// The steps from its lower floor to its higher, each a slab from its own edge to the
    /// higher end of its stair run.
    fn steps(&self, paints: &Paints, solids: &mut Vec<Brush>) -> Result<(), BrushError> {
        let Some(flight) = self.flight() else {
            return Ok(());
        };
        let [low, high] = self.low_high();
        let [over, _] = self.stair_run().over;
        let step = Coat::all(&paints.floor);
        let mut edge = flight.edge;
        let mut foot = low;
        while foot < high {
            solids.push(step.hull(&self.quad(
                self.uphill([edge, flight.end]),
                [over, over],
                [foot, foot + STEP_RISE],
            ))?);
            edge += flight.depth;
            foot += STEP_RISE;
        }
        Ok(())
    }
}
