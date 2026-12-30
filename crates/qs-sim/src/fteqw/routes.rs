// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_move.c, WayNet_Begin, WayNet_FindNearestNode, Route_Calculate, Route_Calculated, PF_route_calculate, Route_Reload_f

//! The way from an entity to a place, which `route_calculate` finds for a program (FTEBI-42).

use std::rc::Rc;

use qc_builtins::engine_state::Precache;
use qc_builtins::fte::Function;
use qc_types::{Slot, ofs_parm};
use qc_vm::RunError;
use qs_units::{Bounds, Vec3};

use super::brushes::MoverShape;
use super::contents::Contents;
use super::map::MapCall;
use super::trace::{Movement, Place};
use super::waypoints::{Journey, Nearness, Network, RoutePlace, WaypointId};
use crate::builtins::PARM3;
use crate::server::ServerCall;
use crate::spawn::ParseRules;

/// The model number of the map.
const MAP_MODEL: usize = 1;

/// A way that has been found and that the program has still to be told of.
#[derive(Clone, Debug)]
struct Found {
    entity: i32,
    end: Vec3,
    places: Vec<RoutePlace>,
    /// The program's function that takes it.
    callback: i32,
}

/// What a server keeps to find ways.
#[derive(Clone, Debug, Default)]
pub(super) struct Routes {
    /// The waypoints of the map, once a program has asked for a way.
    network: Option<Rc<Network>>,
    found: Vec<Found>,
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that finds a way.
    pub(super) fn route(&mut self, function: Function) -> Option<Result<(), RunError>> {
        match function {
            Function::RouteCalculate => Some(self.route_calculate()),
            _ => None,
        }
    }

    /// `PF_route_calculate`.
    fn route_calculate(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let end = self.point(1)?;
        let denied = self.whole(2)?.cast_unsigned();
        let callback = self.whole(PARM3)?;
        let mut world = self.world();
        let journey = Journey {
            start: world.vector(n, "origin"),
            end,
            denied,
        };
        let network = world.waypoints();
        let first = world.nearest_waypoint(&network, journey.start)?;
        let last = world.nearest_waypoint(&network, end)?;
        if callback == 0 {
            return Ok(());
        }
        let way = first
            .zip(last)
            .and_then(|(first, last)| network.route(&journey, first, last));
        let found = Found {
            entity: world.value_of(n),
            end,
            places: way.unwrap_or_else(|| journey.without_way()),
            callback,
        };
        world.server.fteqw.routes.found.push(found);
        Ok(())
    }
}

impl ServerCall<'_, '_, '_> {
    /// `WayNet_Begin`: the map's waypoints, which are read once.
    fn waypoints(&mut self) -> Rc<Network> {
        if let Some(network) = &self.server.fteqw.routes.network {
            return Rc::clone(network);
        }
        let engine = self.server.builtins.engine();
        let world = engine.precache_names(Precache::Model).get(MAP_MODEL);
        let names = world.map(|world| Network::file_names(world));
        let system = engine.fte.host.system();
        let file = names
            .unwrap_or_default()
            .iter()
            .find_map(|name| system.read(name.as_bytes()));
        let rules = ParseRules::of(self.game());
        let network =
            Rc::new(file.map_or_else(Network::default, |file| Network::read(&file, rules)));
        self.server.fteqw.routes.network = Some(Rc::clone(&network));
        network
    }

    /// `WayNet_FindNearestNode`: the nearest waypoint that nothing of the map is in front of.
    fn nearest_waypoint(
        &self,
        network: &Network,
        point: Vec3,
    ) -> Result<Option<WaypointId>, RunError> {
        for (id, nearness) in network.by_distance(point) {
            if nearness == Nearness::Within {
                return Ok(Some(id));
            }
            let (Some(map), Some(end)) = (self.brushes(1.0), network.origin(id)) else {
                return Ok(None);
            };
            let line = Movement {
                start: point,
                end,
                size: Bounds::at(Vec3::ZERO),
                stops: Contents::WORLD_SOLID,
                hull: 0,
                shape: MoverShape::Box,
            };
            let impact = map
                .clip(Place::default(), &line)
                .map_err(|error| self.error(error))?;
            if impact.trace.fraction >= 1.0 {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// `Route_Calculated`: tells the program of the ways that were found since the last frame.
    pub(super) fn tell_routes(&mut self) -> Result<(), RunError> {
        for found in core::mem::take(&mut self.server.fteqw.routes.found) {
            let bytes: Vec<u8> = found
                .places
                .iter()
                .flat_map(|place| place.bytes())
                .collect();
            let machine = self.vm.machine();
            let address = u32::try_from(bytes.len())
                .ok()
                .and_then(|size| machine.allocate(size));
            let count = match address {
                Some(address) => {
                    // The block was made for these bytes.
                    let _written = machine.write_memory(address, &bytes);
                    i32::try_from(found.places.len()).unwrap_or(i32::MAX)
                }
                None => 0,
            };
            let [x, y, z] = found.end.get().map(Slot::from_f32);
            let parms = [
                (0, 0, Slot::from_i32(found.entity)),
                (1, 0, x),
                (1, 1, y),
                (1, 2, z),
                (2, 0, Slot::from_i32(count)),
                (PARM3, 0, Slot::from_bits(address.unwrap_or(0))),
            ];
            for (n, part, value) in parms {
                if let Some(place) = ofs_parm(n) {
                    let place = i32::from(place).saturating_add(part);
                    // The parameters are always globals.
                    let _written = machine.set_global(place, value);
                }
            }
            self.run(found.callback)?;
        }
        Ok(())
    }

    /// `Route_Reload_f`: the waypoints are read again when a program next asks for a way.
    pub(super) fn reload_routes(&mut self) {
        self.server.fteqw.routes.network = None;
    }
}
