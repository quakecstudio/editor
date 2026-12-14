// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's walk to a place (`docs/spec/agent-play.md`, AGPLAY-4): the player walks the
//! bots' route there as a bot walks it, holding its own buttons, so its moves go through its
//! client.
//!
//! Implements AGPLAY-4.1 to AGPLAY-4.5.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qs_bots::{Leap, Mode, Progress, Stride, Swim, Walk};
use qs_bridge::{ErrorCode, Id, MOST_ADVANCE_FRAMES, PlayerButton, RpcError, ViewTurn};
use qs_client::Client;
use qs_sim::Body;
use serde_json::{Value, json};

use super::super::{Game, GraphMaking, Reason, Server, State, f64_to_f32};
use super::until::box_distance;
use super::{Advance, AdvanceEnd, Waiting};

/// The player's edict, slot 0's.
const PLAYER_EDICT: usize = 1;

/// How far above the bottom of an edict's box a player's origin is when it stands there, and
/// what `SV_LinkEdict` took off that bottom (BOT-10.7, AGPLAY-4.2).
const STANDING: f32 = 24.0;
const LINK_MARGIN: f32 = 1.0;

/// How far from the place gone to the graph's place nearest it may be, `AGPLAY_PLACE_REACH`
/// (AGPLAY-4.2).
const PLACE_REACH: f32 = 64.0;

/// How a walk ended before its frames ran (AGPLAY-4.2, AGPLAY-4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WalkEnd {
    /// No route leads there.
    NoRoute,
    /// A level was loaded.
    LevelChange,
    /// The player's client read a `svc_damage`.
    Damage,
    /// A foe came into the player's sight.
    Foe,
    /// Every place of the route was come to.
    Arrived,
    /// The player moved less than 32 units in two seconds.
    Stuck,
}

impl WalkEnd {
    /// Its `end`, as `go_to` answers it (AGPLAY-4.5).
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::NoRoute => "no_route",
            Self::LevelChange => "level_change",
            Self::Damage => "damage",
            Self::Foe => "foe",
            Self::Arrived => "arrived",
            Self::Stuck => "stuck",
        }
    }
}

/// A `go_to` waiting for the bots' graph before its walk starts (AGPLAY-4.2): its request, the
/// place it goes to and the frames it asked for.
#[derive(Clone, Debug)]
pub(super) struct Routing {
    id: Id,
    to: [f32; 3],
    asked: u32,
}

/// `-32602` (invalid params) saying `why`.
fn refused(why: &str) -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, why)
}

/// Where `body` stands, its origin when its box sits on the floor (AGPLAY-4.2).
fn standing_place(body: &Body) -> [f32; 3] {
    let middle = |axis: usize| {
        let low = body.absmin.get(axis).copied().unwrap_or_default();
        let high = body.absmax.get(axis).copied().unwrap_or_default();
        (low + high) / 2.0
    };
    let [_, _, bottom] = body.absmin;
    [middle(0), middle(1), bottom + LINK_MARGIN + STANDING]
}

impl Game {
    /// `go_to` (AGPLAY-4.1): the walk asked for, started once the bots' graph is made.
    pub(in super::super) fn ask_go_to(&mut self, id: &Id, params: &Value) -> Result<(), RpcError> {
        self.require_between_frames()?;
        if self.server == Server::Inactive || self.loading.holds() {
            return Err(refused("no level runs"));
        }
        if self.agent.advance.is_some() || self.agent.routing.is_some() {
            return Err(refused("an advance or a walk is running"));
        }
        if self.agent.copying() {
            return Err(refused("a checkpoint or restore is waiting"));
        }
        let asked = match params.get("frames") {
            None | Some(Value::Null) => MOST_ADVANCE_FRAMES,
            Some(frames) => frames
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| (1..=MOST_ADVANCE_FRAMES).contains(n))
                .ok_or_else(|| {
                    refused(&format!(
                        "frames is a whole number from 1 to {MOST_ADVANCE_FRAMES}"
                    ))
                })?,
        };
        let to = self
            .with_progs(|game, progs| game.walk_target(progs, params))
            .and_then(|to| to)?;
        if self.bots.graph().is_none() && self.take_bot_graph() == GraphMaking::Idle {
            if self.map_bsp.is_empty() {
                return Err(RpcError::new(
                    ErrorCode::InternalError,
                    "the map is not kept",
                ));
            }
            self.make_bot_graph();
        }
        if self.state == State::Running {
            self.state = State::Paused;
            self.state_changed(Some(Reason::Pause), None);
        }
        // AGPLAY-1.10: the edits held while paused apply before the first frame.
        if let Err(error) = self.with_progs(Self::apply_held) {
            tracing::warn!(error = %error.message, "the held edits were not applied");
        }
        self.agent.routing = Some(Routing {
            id: id.clone(),
            to,
            asked,
        });
        Ok(())
    }

    /// The place `params` names (AGPLAY-4.1, AGPLAY-4.2): a finite `point`, or the standing
    /// place of an `edict` in use.
    fn walk_target(&self, progs: &Progs<'_>, params: &Value) -> Result<[f32; 3], RpcError> {
        match (params.get("point"), params.get("edict")) {
            (Some(point), None) => {
                let axes: Vec<f32> = point.as_array().map_or_else(Vec::new, |axes| {
                    axes.iter()
                        .filter_map(Value::as_f64)
                        .map(f64_to_f32)
                        .filter(|axis| axis.is_finite())
                        .collect()
                });
                <[f32; 3]>::try_from(axes).map_err(|_| refused("point is three finite numbers"))
            }
            (None, Some(edict)) => {
                let edict = edict
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| self.world.in_use(n))
                    .ok_or_else(|| refused("edict is the number of an edict in use"))?;
                self.world
                    .bodies(progs)
                    .iter()
                    .find(|body| body.number == edict)
                    .map(standing_place)
                    .ok_or_else(|| refused("edict is the number of an edict in use"))
            }
            (Some(_), Some(_)) | (None, None) => Err(refused("go_to takes a point or an edict")),
        }
    }

    /// The walk waiting for the bots' graph started once it is made (AGPLAY-4.2): along the
    /// route to its place, or answered with `no_route` when none leads there, or with an
    /// error when the map gives no graph.
    pub(super) fn start_walk(&mut self, client: &Client) {
        if self.agent.routing.is_none() {
            return;
        }
        let making = self.take_bot_graph();
        let Some(routing) = self.agent.routing.clone() else {
            return;
        };
        // A graph being made is of the map the level now runs, so the walk waits for it even
        // when one of the map before is kept.
        match (making, self.bots.graph().is_some()) {
            (GraphMaking::Busy, _) => return,
            (GraphMaking::Idle | GraphMaking::Failed, false) => {
                self.agent.routing = None;
                self.responses.push((
                    routing.id,
                    Err(RpcError::new(
                        ErrorCode::InternalError,
                        "the map gives no graph to walk",
                    )),
                ));
                return;
            }
            (GraphMaking::Idle | GraphMaking::Failed, true) => {}
        }
        self.agent.routing = None;
        let player = self
            .with_progs(|game, progs| game.world.bodies(progs))
            .unwrap_or_default()
            .into_iter()
            .find(|body| body.number == PLAYER_EDICT);
        let route = player
            .as_ref()
            .zip(self.bots.graph())
            .and_then(|(me, graph)| {
                let from = graph.nearest(standing_place(me))?;
                let to = graph.nearest(routing.to).filter(|&to| {
                    graph
                        .point(to)
                        .is_some_and(|point| box_distance(routing.to, point, point) <= PLACE_REACH)
                })?;
                graph.route(from, to)
            });
        let Some(route) = route else {
            let ended = json!({
                "frames": 0,
                "end": WalkEnd::NoRoute.name(),
                "time": self.world.time(),
            });
            self.agent.waiting.push(Waiting::Advance {
                id: routing.id,
                ended,
            });
            return;
        };
        self.agent.advance = Some(Advance {
            id: routing.id,
            asked: routing.asked,
            ran: 0,
            checked: 0,
            until: Vec::new(),
            walk: Some(Walk::new(route.points().to_vec())),
        });
        // AGPLAY-4.3: the first stride is made before the first frame.
        if let Err(error) = self.with_progs(|game, progs| game.walk_frame(progs, client, 0, 1)) {
            tracing::warn!(error = %error.message, "the walk's first stride was not made");
        }
    }

    /// After a frame of the walk the client has read (AGPLAY-4.3, AGPLAY-4.4): how it ended,
    /// or `None` with the next stride made, its buttons held and the view turned; `ran` of
    /// `asked` frames have run.
    pub(super) fn walk_frame(
        &mut self,
        progs: &Progs<'_>,
        client: &Client,
        ran: u32,
        asked: u32,
    ) -> Option<AdvanceEnd> {
        let ended = self.walk_ended(progs, client);
        let ended = match ended {
            Some(end) => Some(AdvanceEnd::Walked(end)),
            None if ran >= asked => Some(AdvanceEnd::Done),
            None => None,
        };
        if ended.is_none() {
            let held = self.stride(progs);
            self.hold(progs, &held);
        }
        ended
    }

    /// Which of AGPLAY-4.4's ends holds now, in its order.
    fn walk_ended(&mut self, progs: &Progs<'_>, client: &Client) -> Option<WalkEnd> {
        let seen = self.agent.seen;
        if self.agent.levels != seen.levels {
            return Some(WalkEnd::LevelChange);
        }
        if client.damage_read() != seen.damage {
            return Some(WalkEnd::Damage);
        }
        let bodies = self.world.bodies(progs);
        let me = bodies.iter().find(|body| body.number == PLAYER_EDICT)?;
        let mode = Mode::of(&self.world);
        match mode.foes_seen(&mut self.world, progs, me, &bodies) {
            Ok(seen) if !seen.is_empty() => return Some(WalkEnd::Foe),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "the player's sight was not traced"),
        }
        let time = self.world.time();
        let walk = self.agent.advance.as_mut()?.walk.as_mut()?;
        walk.advance(me);
        if walk.is_done() {
            return Some(WalkEnd::Arrived);
        }
        match walk.progress(time, me) {
            Progress::Stuck => Some(WalkEnd::Stuck),
            Progress::Moving => None,
        }
    }

    /// The buttons the walk holds for its next stride, the view turned to face its place
    /// (AGPLAY-4.3).
    fn stride(&mut self, progs: &Progs<'_>) -> BTreeSet<PlayerButton> {
        let mut held = BTreeSet::new();
        let bodies = self.world.bodies(progs);
        let Some(me) = bodies.iter().find(|body| body.number == PLAYER_EDICT) else {
            return held;
        };
        let Some(walk) = self.agent.advance.as_ref().and_then(|a| a.walk.as_ref()) else {
            return held;
        };
        match walk.stride(me) {
            None | Some(Stride::Wait) => {}
            Some(Stride::Run {
                toward: _,
                yaw,
                leap,
                swim,
            }) => {
                self.agent.turn = Some(ViewTurn::To([0.0, yaw]));
                held.insert(PlayerButton::Forward);
                held.insert(PlayerButton::Speed);
                match leap {
                    Leap::Jump => {
                        held.insert(PlayerButton::Jump);
                    }
                    Leap::Run => {}
                }
                match swim {
                    Swim::Up => {
                        held.insert(PlayerButton::MoveUp);
                    }
                    Swim::Level => {}
                }
            }
        }
        held
    }
}
