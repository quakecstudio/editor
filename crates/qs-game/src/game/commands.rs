// SPDX-License-Identifier: GPL-3.0-or-later

//! The answers to the commands the IDE sends over the bridge (BRIDGE-4). A command arrives at
//! `Game::call`. Some are answered at once, and others once the frame they ask about has run.
//! The commands of the debugger, a reload, a map swap and an agent's play are in the files beside
//! this one.

use qc_edict::EdictNumber;
use qc_progs::Progs;
use qs_bridge::{Answer, Applied, Capabilities, ErrorCode, Host, HostInfo, Id, RpcError};
use qs_render::{Camera, Degrees};
use qs_sim::{EditError, MapPlace};
use qs_units::Vec3;
use serde_json::{Map, Value, json};

use super::debug::Step;
use super::{Game, Held, Placement, Reason, STEP_FRAME, Shot, State};
use crate::AXES;
use crate::values::{f64_to_f32, from_json, named_json, to_json};

/// A screen fraction's default, the middle.
const SCREEN_CENTRE: f32 = 0.5;
/// The commands the game accepts.
pub(super) const COMMANDS: [&str; 24] = [
    "reload",
    "breakpoint/set",
    "breakpoint/clear",
    "evaluate",
    "console",
    "pause",
    "resume",
    "step",
    "field/set",
    "entity/spawn",
    "entity/remove",
    "entity/edit",
    "player/spawn_at",
    "pick",
    "screenshot",
    "window/place",
    "map/swap",
    "input",
    "advance",
    "state",
    "checkpoint",
    "restore",
    "goto",
    "find_exit",
];
/// `player/spawn_at`'s `room` that looks for room for the player (BRIDGE-4.19).
const ROOM_FIND: &str = "find";
/// How far `pick`'s ray reaches, in map units.
const PICK_REACH: f32 = 8192.0;

impl Host for Game {
    fn info(&self) -> HostInfo {
        HostInfo {
            name: "quakec-engine".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            engine: "id".to_owned(),
        }
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::of(
            COMMANDS
                .into_iter()
                .filter(|command| self.screen.offers(command)),
        )
    }

    fn call(&mut self, id: &Id, method: &str, params: &Value) -> Answer {
        // These are answered later, once the frame they ask about has run.
        let asked = match method {
            "state" => self.ask_state(id, params),
            "checkpoint" => self.ask_checkpoint(id, params),
            "restore" => self.ask_restore(id, params),
            "goto" => self.ask_goto(id, params),
            "find_exit" => self.ask_find_exit(id, params),
            "advance" => self.ask_advance(id, params),
            "map/swap" if self.screen.draws() => return self.ask_swap(id, params),
            "screenshot" if self.screen.draws() => {
                self.ask_screenshot(id, params);
                Ok(())
            }
            // A reload replaces the progs every other command reads through.
            "reload" => return Answer::Now(self.reload(params)),
            "window/place" => return Answer::Now(self.window_place(params)),
            _ => {
                return Answer::Now(
                    self.with_progs(|game, progs| game.dispatch(progs, method, params))
                        .and_then(|outcome| outcome),
                );
            }
        };
        match asked {
            Ok(()) => Answer::Later,
            Err(error) => Answer::Now(Err(error)),
        }
    }

    fn shutdown(&mut self) {
        self.stopped = true;
    }
}

impl Game {
    /// Answers the command `method`, one that is answered at once.
    fn dispatch(
        &mut self,
        progs: &Progs<'_>,
        method: &str,
        params: &Value,
    ) -> Result<Value, RpcError> {
        match method {
            "inspect" => self.inspect(progs, params),
            "pause" => {
                if self.state == State::Running {
                    self.state = State::Paused;
                    self.state_changed(Some(Reason::Pause), None);
                }
                Ok(self.time())
            }
            "resume" => {
                // WORLD-9.2: a stopped frame goes on first; it may stop again.
                if self.state == State::Paused && self.resume_from_stop(progs) {
                    self.apply_held(progs);
                    self.state = State::Running;
                    self.state_changed(None, None);
                }
                Ok(self.time())
            }
            "breakpoint/set" => self.breakpoint_set(progs, params),
            "breakpoint/clear" => self.breakpoint_clear(params),
            "evaluate" => self.evaluate(progs, params),
            "step" => self.step(progs, params),
            "field/set" => self.field_set(progs, params),
            "entity/spawn" => self.entity_spawn(progs, params),
            "entity/remove" => self.entity_remove(progs, params),
            "entity/edit" => self.entity_edit(progs, params),
            "player/spawn_at" => {
                self.require_between_frames()?;
                let origin = Vec3::from(vector_param(params, "origin"));
                let angles = vector_param(params, "angles");
                // BRIDGE-4.19: at the point as a teleporter puts it, or with `room` `find`
                // where the player's box is in nothing solid, at or near the point.
                let find = params.get("room").and_then(Value::as_str) == Some(ROOM_FIND);
                let placed = if find {
                    self.world.place_player(progs, origin, angles)
                } else {
                    self.world
                        .move_player(progs, origin, angles)
                        .map(|()| origin)
                }
                .map_err(|e| edit_error(&e))?;
                self.report_changes(progs);
                Ok(json!({ "edict": qs_sim::CLIENT_EDICT, "origin": placed }))
            }
            "console" => {
                self.require_between_frames()?;
                Ok(self.console(progs, params))
            }
            "pick" => self.pick(progs, params),
            "map/swap" => self.map_swap(progs, params),
            "input" => self.input(progs, params),
            _ => Err(RpcError::new(
                ErrorCode::MethodNotFound,
                format!("{method} is not a command"),
            )),
        }
    }

    fn inspect(&self, progs: &Progs<'_>, params: &Value) -> Result<Value, RpcError> {
        let time = self.world.time();
        match params.get("what").and_then(Value::as_str) {
            Some("edict") => {
                let edict = edict_param(params)?;
                let fields = self
                    .world
                    .edict_fields(progs, edict)
                    .ok_or_else(|| edit_error(&EditError::NoSuchEdict(edict)))?;
                Ok(json!({
                    "edict": edict,
                    "classname": self.world.classname(progs, edict),
                    "fields": named_json(&fields),
                    "time": time,
                }))
            }
            Some("globals") => Ok(json!({
                "globals": named_json(&self.world.named_globals(progs)),
                "time": time,
            })),
            // Paused between two frames no QuakeC is running and the stack is empty; at a stop
            // it is the stopped run's (WORLD-9.6).
            Some("stack") => {
                self.require_paused()?;
                Ok(json!({ "stack": self.stack_now(progs), "time": time }))
            }
            Some("entities") => {
                let entities: Vec<Value> = (0..self.world.num_edicts())
                    .filter(|&n| self.world.in_use(n))
                    .map(|n| self.entity_summary(progs, n))
                    .collect();
                Ok(json!({ "entities": entities, "time": time }))
            }
            _ => Err(RpcError::new(
                ErrorCode::InvalidParams,
                "nothing to inspect",
            )),
        }
    }

    /// An edict in use as `inspect` lists it: number, classname, model and origin.
    fn entity_summary(&self, progs: &Progs<'_>, n: usize) -> Value {
        let fields = self.world.edict_fields(progs, n).unwrap_or_default();
        let mut entity = Map::new();
        entity.insert("edict".to_owned(), json!(n));
        entity.insert(
            "classname".to_owned(),
            json!(self.world.classname(progs, n)),
        );
        for named in fields {
            if matches!(named.name.as_str(), "model" | "origin")
                && let Some(value) = to_json(&named.value).get("value")
            {
                entity.insert(named.name, value.clone());
            }
        }
        Value::Object(entity)
    }

    fn step(&mut self, progs: &Progs<'_>, params: &Value) -> Result<Value, RpcError> {
        self.require_paused()?;
        let step = params
            .get("kind")
            .and_then(Value::as_str)
            .and_then(Step::from_name)
            .ok_or_else(|| RpcError::new(ErrorCode::InvalidParams, "no such step"))?;
        self.debug_step(progs, step, STEP_FRAME);
        Ok(self.time())
    }

    fn field_set(&mut self, progs: &Progs<'_>, params: &Value) -> Result<Value, RpcError> {
        let edict = edict_param(params)?;
        let field = params
            .get("field")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let value = params
            .get("value")
            .and_then(from_json)
            .ok_or_else(|| RpcError::new(ErrorCode::BadValue, "the value does not read"))?;
        self.world
            .check_field_value(progs, edict, &field, &value)
            .map_err(|e| edit_error(&e))?;
        if self.state == State::Paused {
            self.held.push(Held::Field {
                edict,
                field,
                value,
            });
            return Ok(Applied::OnResume.to_json());
        }
        self.world
            .set_field_value(progs, edict, &field, &value)
            .map_err(|e| edit_error(&e))?;
        self.report_changes(progs);
        Ok(Applied::Now.to_json())
    }

    /// `entity/spawn` (BRIDGE-4.9, BRIDGE-4.12); with `map_entity`, the edict goes in the list
    /// of the map's entities at that place, or none when the spawn is refused or fails, so the
    /// list keeps the editor's order (BRIDGE-4.13).
    fn entity_spawn(&mut self, progs: &Progs<'_>, params: &Value) -> Result<Value, RpcError> {
        let place = map_entity_param(params)?;
        let classname = params
            .get("classname")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let spawned = self.require_between_frames().and_then(|()| {
            let mut pairs = vec![("classname".to_owned(), classname.clone())];
            pairs.extend(keyvalues(params));
            self.world
                .spawn_entity(progs, &pairs)
                .map_err(|e| edit_error(&e))
        });
        if let Some(place) = place {
            let edict = spawned.as_ref().ok().copied().map(EdictNumber::new);
            self.world.insert_map_entity(place, &classname, edict);
        }
        let edict = spawned?;
        self.report_changes(progs);
        Ok(json!({ "edict": edict }))
    }

    /// `entity/remove` (BRIDGE-4.9); with `map_entity`, the entity leaves the list of the
    /// map's entities whether or not it is in the game, and its edict, when it is, is freed
    /// (BRIDGE-4.13).
    fn entity_remove(&mut self, progs: &Progs<'_>, params: &Value) -> Result<Value, RpcError> {
        let edict = match map_entity_param(params)? {
            Some(place) => match self.world.take_map_entity(progs, place) {
                Some(edict) => edict,
                None => return Ok(json!({})),
            },
            None => edict_param(params)?,
        };
        self.require_between_frames()?;
        self.world
            .remove_entity(progs, edict)
            .map_err(|e| edit_error(&e))?;
        self.report_changes(progs);
        Ok(json!({}))
    }

    fn entity_edit(&mut self, progs: &Progs<'_>, params: &Value) -> Result<Value, RpcError> {
        let edict = self.target_edict(progs, params)?;
        self.require_in_use(edict)?;
        let pairs = keyvalues(params);
        if self.state == State::Paused {
            self.held.push(Held::Keys { edict, pairs });
            return Ok(Applied::OnResume.to_json());
        }
        self.world
            .edit_entity(progs, edict, &pairs)
            .map_err(|e| edit_error(&e))?;
        self.report_changes(progs);
        Ok(Applied::Now.to_json())
    }

    /// The edict a request names: its `edict`, or the edict its `map_entity` is in the game
    /// (BRIDGE-4.13), which is answered with `-32004` when the entity is in none.
    fn target_edict(&self, progs: &Progs<'_>, params: &Value) -> Result<usize, RpcError> {
        let Some(place) = map_entity_param(params)? else {
            return edict_param(params);
        };
        self.world.map_entity(progs, place).ok_or_else(|| {
            RpcError::new(ErrorCode::NoSuchEdict, "the map entity is not in the game")
        })
    }

    fn require_in_use(&self, edict: usize) -> Result<(), RpcError> {
        if self.world.in_use(edict) {
            Ok(())
        } else {
            Err(edit_error(&EditError::NoSuchEdict(edict)))
        }
    }

    /// Applies the edits held while paused, in order (BRIDGE-4.4); one that no longer applies,
    /// its edict freed since, is dropped with a warning.
    pub(super) fn apply_held(&mut self, progs: &Progs<'_>) {
        for held in core::mem::take(&mut self.held) {
            let outcome = match &held {
                Held::Field {
                    edict,
                    field,
                    value,
                } => self.world.set_field_value(progs, *edict, field, value),
                Held::Keys { edict, pairs } => self.world.edit_entity(progs, *edict, pairs),
            };
            if let Err(error) = outcome {
                tracing::warn!(%error, ?held, "a held edit no longer applies");
            }
        }
        self.report_changes(progs);
    }

    /// `console` (BRIDGE-4.9, PHYS-13): the text goes in the console's buffer and runs now,
    /// each line printed coming back as `console/line`.
    fn console(&mut self, progs: &Progs<'_>, params: &Value) -> Value {
        let text = params
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default();
        self.world.console(text);
        self.world.console("\n");
        self.world.execute_console(progs);
        self.report_console();
        json!({})
    }

    /// `pick`: the edict under the point `x`, `y` of the window, as fractions of its width
    /// and height from the top left, and where the ray from the eye stops (BRIDGE-4.9).
    pub(super) fn pick(&mut self, progs: &Progs<'_>, params: &Value) -> Result<Value, RpcError> {
        let eye = self
            .eye
            .ok_or_else(|| RpcError::new(ErrorCode::InternalError, "nothing is drawn yet"))?;
        let fraction = |name: &str| {
            params
                .get(name)
                .and_then(Value::as_f64)
                .map_or(SCREEN_CENTRE, f64_to_f32)
        };
        let camera = Camera {
            origin: eye.origin,
            pitch: Degrees::new(eye.angles[0]),
            yaw: Degrees::new(eye.angles[1]),
            fov_x: Degrees::new(eye.fov_x),
        };
        // Clip space runs from -1 at the left and bottom to 1 at the right and top.
        let at = [fraction("x") * 2.0 - 1.0, 1.0 - fraction("y") * 2.0];
        let (origin, direction) = camera.ray(eye.aspect, at);
        let end = origin + direction * PICK_REACH;
        let hit = self
            .world
            .trace_line(progs, origin, end)
            .map_err(|e| RpcError::new(ErrorCode::InternalError, e.to_string()))?;
        let mut result = Map::new();
        if let Some(edict) = hit.edict {
            result.insert("edict".to_owned(), json!(edict.index()));
        }
        if let Some(point) = hit.point {
            result.insert("point".to_owned(), json!(point));
        }
        Ok(Value::Object(result))
    }

    /// Asks for the window where `params` say (BRIDGE-4.10).
    fn window_place(&mut self, params: &Value) -> Result<Value, RpcError> {
        let placement = Placement::of(params).ok_or_else(|| {
            RpcError::new(
                ErrorCode::InvalidParams,
                "window/place takes x, y, width, height and above",
            )
        })?;
        self.placement = Some(placement);
        Ok(Value::Null)
    }

    /// Asks for a picture of the next frame drawn, of the size `params` say.
    fn ask_screenshot(&mut self, id: &Id, params: &Value) {
        let size = |name: &str| {
            params
                .get(name)
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        self.shots.push(Shot {
            id: id.clone(),
            size: size("width").zip(size("height")),
        });
    }
}

/// The error an edit answers with (BRIDGE-7.1).
fn edit_error(error: &EditError) -> RpcError {
    let code = match error {
        EditError::NoSuchEdict(_) => ErrorCode::NoSuchEdict,
        EditError::NoSuchField(_) | EditError::BadValue(_) => ErrorCode::BadValue,
        EditError::Kept(_)
        | EditError::Spawn(_)
        | EditError::NotPrecached(_)
        | EditError::NoRoom => ErrorCode::InvalidParams,
    };
    RpcError::new(code, error.to_string())
}

/// The `edict` parameter, which the schema has checked is a number (BRIDGE-4.2).
fn edict_param(params: &Value) -> Result<usize, RpcError> {
    params
        .get("edict")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| RpcError::new(ErrorCode::InvalidParams, "no edict"))
}

/// The `map_entity` parameter, the place of an entity in the map editor's list (BRIDGE-4.13):
/// `None` when there is none, `-32602` (invalid params) when it is not a place.
fn map_entity_param(params: &Value) -> Result<Option<MapPlace>, RpcError> {
    let Some(value) = params.get("map_entity") else {
        return Ok(None);
    };
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .map(|n| Some(MapPlace::new(n)))
        .ok_or_else(|| RpcError::new(ErrorCode::InvalidParams, "map_entity is not a place"))
}

/// The vector parameter `name`, zero when it is absent (BRIDGE-5.2).
fn vector_param(params: &Value, name: &str) -> [f32; AXES] {
    let given = params
        .get(name)
        .cloned()
        .unwrap_or_else(|| json!([0, 0, 0]));
    let value = json!({ "type": "vector", "value": given });
    match from_json(&value) {
        Some(qs_sim::QcValue::Vector(v)) => v,
        _ => [0.0; AXES],
    }
}

/// The `keyvalues` parameter as the pairs a map entity holds (BRIDGE-5.2).
fn keyvalues(params: &Value) -> Vec<(String, String)> {
    params
        .get("keyvalues")
        .and_then(Value::as_array)
        .map_or_default(|pairs| {
            pairs
                .iter()
                .filter_map(|pair| {
                    Some((
                        pair.get("key")?.as_str()?.to_owned(),
                        pair.get("value")?.as_str()?.to_owned(),
                    ))
                })
                .collect()
        })
}
