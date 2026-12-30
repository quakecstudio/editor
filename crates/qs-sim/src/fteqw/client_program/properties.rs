// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cs_project, PF_cs_unproject, PF_R_ClearScene, PF_R_GetViewFlag, PF_R_SetViewFlag, PF_R_RenderScene, PF_V_CalcRefdef

//! How a client's program sets up its view, asks about it and has it drawn (CSM-17).

use std::rc::Rc;

use qc_builtins::fte::Function;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Axis, Vec3};

use super::answers::WARNING;
use super::frame::{Screen, Seat};
use super::scene::{Drawing, DrawnLast, TextureFilter, TextureSize, TextureUse};
use super::side::{Access, Flavour};
use super::view::{
    BarSettings, Fov, FovMode, FovSettings, Lens, Projection, Rect, RoomPlace, SkyRoom,
    TextureSlot, View,
};
use crate::builtins::PARM3;
use crate::fteqw::map::MapCall;
use crate::server::ServerCall;

/// The settings that a view goes by.
const FOV: &str = "fov";
const WHOLE_SIZE: f32 = 100.0;
/// `STAT_VIEWZOOM`.
const VIEW_ZOOM: usize = 21;
/// `sizeof(r_refdef.userdata)`: 16 vectors of 4 numbers.
const USER_DATA: usize = 256;

/// `viewflags`: what a program may set or ask of its view. A part of a vector is an axis of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Property {
    Corner,
    CornerPart(Axis),
    Size,
    SizePart(Axis),
    Area,
    Fov,
    FovPart(Axis),
    Origin,
    OriginPart(Axis),
    Angles,
    AnglesPart(Axis),
    World,
    StatusBar,
    Crosshair,
    CartesianAngles,
    Nearest,
    Farthest,
    PlayersAngles,
    PlayersAnglesPart(Axis),
    Perspective,
    Seat,
    StandardFov,
    ScreenSize,
    ScreenPixels,
    ViewEntity,
    Texture(TextureSlot),
    UserData,
    SkyRoom,
    PixelsAnInch,
    Offset,
    RoomPlace,
    /// One of DarkPlaces' own that this engine does not follow.
    Ignored,
    /// The same, which is always 1.
    AlwaysOne,
}

/// The numbers of the properties.
const PROPERTIES: &[(i32, Property)] = &[
    (1, Property::Corner),
    (2, Property::CornerPart(Axis::X)),
    (3, Property::CornerPart(Axis::Y)),
    (4, Property::Size),
    (5, Property::SizePart(Axis::X)),
    (6, Property::SizePart(Axis::Y)),
    (7, Property::Area),
    (8, Property::Fov),
    (9, Property::FovPart(Axis::X)),
    (10, Property::FovPart(Axis::Y)),
    (11, Property::Origin),
    (12, Property::OriginPart(Axis::X)),
    (13, Property::OriginPart(Axis::Y)),
    (14, Property::OriginPart(Axis::Z)),
    (15, Property::Angles),
    (16, Property::AnglesPart(Axis::X)),
    (17, Property::AnglesPart(Axis::Y)),
    (18, Property::AnglesPart(Axis::Z)),
    (19, Property::World),
    (20, Property::StatusBar),
    (21, Property::Crosshair),
    (22, Property::CartesianAngles),
    (23, Property::Nearest),
    (24, Property::Farthest),
    (33, Property::PlayersAngles),
    (34, Property::PlayersAnglesPart(Axis::X)),
    (35, Property::PlayersAnglesPart(Axis::Y)),
    (36, Property::PlayersAnglesPart(Axis::Z)),
    (200, Property::Perspective),
    (202, Property::Seat),
    (203, Property::StandardFov),
    (204, Property::ScreenSize),
    (205, Property::ScreenPixels),
    (206, Property::ViewEntity),
    (209, Property::Texture(TextureSlot::Source)),
    (210, Property::Texture(TextureSlot::Depth)),
    (211, Property::Texture(TextureSlot::Ripple)),
    (212, Property::Texture(TextureSlot::Target(0))),
    (213, Property::Texture(TextureSlot::Target(1))),
    (214, Property::Texture(TextureSlot::Target(2))),
    (215, Property::Texture(TextureSlot::Target(3))),
    (216, Property::Texture(TextureSlot::Target(4))),
    (217, Property::Texture(TextureSlot::Target(5))),
    (218, Property::Texture(TextureSlot::Target(6))),
    (219, Property::Texture(TextureSlot::Target(7))),
    (220, Property::Texture(TextureSlot::Surroundings)),
    (221, Property::UserData),
    (222, Property::SkyRoom),
    (223, Property::PixelsAnInch),
    (224, Property::Offset),
    (225, Property::RoomPlace),
];

/// The numbers that DarkPlaces has for something else: whether to clear the screen, the fog, and
/// two that are always 1.
const DARKPLACES_IGNORED: core::ops::RangeInclusive<i32> = 201..=211;
const DARKPLACES_ONES: core::ops::RangeInclusive<i32> = 400..=401;

impl Property {
    fn of(number: i32, flavour: Flavour) -> Option<Self> {
        match flavour {
            Flavour::DarkPlaces if DARKPLACES_IGNORED.contains(&number) => {
                return Some(Self::Ignored);
            }
            Flavour::DarkPlaces if DARKPLACES_ONES.contains(&number) => {
                return Some(Self::AlwaysOne);
            }
            Flavour::DarkPlaces | Flavour::Fte => {}
        }
        let known = PROPERTIES.iter().find(|(known, _)| *known == number);
        known.map(|(_, property)| *property)
    }

    /// Whether a program that may not see the game may not ask for it.
    const fn is_of_game(self) -> bool {
        matches!(
            self,
            Self::Origin
                | Self::OriginPart(_)
                | Self::Angles
                | Self::AnglesPart(_)
                | Self::RoomPlace
                | Self::PlayersAngles
                | Self::PlayersAnglesPart(_)
                | Self::CartesianAngles
        )
    }
}

/// What a property is set to: up to three more parameters of `setproperty`.
struct Given {
    first: Vec3,
    /// `None` for each that the call does not have.
    second: Option<Vec3>,
    third: Option<Vec3>,
}

const fn flat([x, y]: [f32; 2]) -> Vec3 {
    Vec3::new(x, y, 0.0)
}

const fn plane([x, y, _]: [f32; 3]) -> [f32; 2] {
    [x, y]
}

/// What `size` of the program's units is, where `to` of them are `from` of the engine's.
fn scaled(size: [f32; 2], from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let ([x, y], [from_x, from_y], [to_x, to_y]) = (size, from, to);
    [x * from_x / to_x, y * from_y / to_y]
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about the view; `None` when it is another's.
    pub(super) fn client_view(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::RClearScene => self.clearscene(),
            Function::RRenderScene => {
                self.world().render_scene();
                Ok(())
            }
            Function::RGetViewFlag => self.getproperty(),
            Function::RSetViewFlag => self.setproperty(),
            Function::VCalcRefdef => self.v_calcrefdef(),
            Function::CsProject => self.project(),
            Function::CsUnproject => self.unproject(),
            _ => return None,
        })
    }

    fn clearscene(&mut self) -> Result<(), RunError> {
        let seat = self.optional(0)?.map(float_to_int);
        let mut world = self.world();
        if let Some(seat) = seat {
            world.choose_seat(usize::try_from(seat).ok());
        }
        world.clear_scene();
        Ok(())
    }

    /// `PF_V_CalcRefdef` (CSM-17.6).
    fn v_calcrefdef(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let mut world = self.world();
        let origin = world.vector(n, "origin");
        world.clear_view();
        let player = world.side().player().cloned().unwrap_or_default();
        world.look_from(&Seat {
            eye: player.eye - player.origin + origin,
            ..player
        });
        Ok(())
    }

    fn project(&mut self) -> Result<(), RunError> {
        let point = self.point(0)?;
        let mut world = self.world();
        let flavour = world.side().flavour;
        let projection = world.projection();
        let place = match flavour {
            Flavour::Fte => projection.project(point),
            Flavour::DarkPlaces => projection.project_darkplaces(point),
        };
        self.give_point(place)
    }

    fn unproject(&mut self) -> Result<(), RunError> {
        let point = self.point(0)?;
        let mut world = self.world();
        let flavour = world.side().flavour;
        let projection = world.projection();
        let place = match flavour {
            Flavour::Fte => projection.unproject(point),
            Flavour::DarkPlaces => projection.unproject_darkplaces(point),
        };
        self.give_point(place.unwrap_or(Vec3::ZERO))
    }

    pub(super) fn give_point(&mut self, point: Vec3) -> Result<(), RunError> {
        self.read(|call| call.call().return_vector(point.get()))
    }

    fn getproperty(&mut self) -> Result<(), RunError> {
        let number = self.int_of(0)?;
        let value = self.world().property(number)?;
        self.give_point(value)
    }

    fn setproperty(&mut self) -> Result<(), RunError> {
        if self.call().argc() < 2 {
            self.world()
                .deprecate("PF_R_SetViewFlag called with wrong argument count\n");
            return self.getproperty();
        }
        let number = self.int_of(0)?;
        let mut world = self.world();
        world.end_polygons();
        let flavour = world.side().flavour;
        let Some(property) = Property::of(number, flavour) else {
            world.con_dprintf(format!("SetViewFlag: {number} not recognised\n").as_bytes())?;
            return self.give(0.0);
        };
        match property {
            Property::Texture(slot) => self.set_texture(slot)?,
            Property::UserData => self.set_user_data()?,
            Property::ScreenSize | Property::ScreenPixels | Property::PixelsAnInch => {
                let text = format!("SetViewFlag: {number} not recognised\n");
                world.con_dprintf(text.as_bytes())?;
                return self.give(0.0);
            }
            Property::CartesianAngles => world.warn_of_cartesian()?,
            other => {
                let given = Given {
                    first: self.point(1)?,
                    second: self.further_point(2)?,
                    third: self.further_point(PARM3)?,
                };
                self.world().set_property(other, &given);
            }
        }
        self.give(1.0)
    }

    fn further_point(&mut self, n: u16) -> Result<Option<Vec3>, RunError> {
        if self.call().argc() > n {
            self.point(n).map(Some)
        } else {
            Ok(None)
        }
    }

    /// One of the textures that the view uses, which the call may also make (CSM-17.5).
    fn set_texture(&mut self, slot: TextureSlot) -> Result<(), RunError> {
        let name = self.text(1)?;
        let has_size = match slot {
            TextureSlot::Surroundings => false,
            TextureSlot::Target(_)
            | TextureSlot::Source
            | TextureSlot::Depth
            | TextureSlot::Ripple => self.call().argc() > PARM3,
        };
        let made = if has_size && !name.is_empty() {
            let format = self.int_of(2)?;
            let [width, height, _] = self.point(PARM3)?.get().map(float_to_int);
            Some(TextureSize {
                format: format.saturating_abs(),
                size: [width, height],
                filter: if format < 0 {
                    TextureFilter::Nearest
                } else {
                    TextureFilter::Linear
                },
            })
        } else {
            None
        };
        self.world().use_texture(TextureUse { slot, name, made });
        Ok(())
    }

    fn set_user_data(&mut self) -> Result<(), RunError> {
        let address = self.whole(1)?;
        let size = if self.call().argc() > 2 {
            self.whole(2)?
        } else {
            0
        };
        let bytes = u32::try_from(address).ok().and_then(|address| {
            let size = usize::try_from(size).ok()?.min(USER_DATA);
            self.world().vm.machine_view().read_memory(address, size)
        });
        let Some(bytes) = bytes else {
            return self.refuse("PF_R_SetViewFlag: invalid pointer\n");
        };
        let mut world = self.world();
        let view = &mut world.side().view;
        let mut data = view.user_data.to_vec();
        data.resize(USER_DATA, 0);
        for (kept, byte) in data.iter_mut().zip(bytes) {
            *kept = byte;
        }
        view.user_data = Rc::from(data);
        Ok(())
    }
}

impl ServerCall<'_, '_, '_> {
    /// What the view is drawn on: the screen, or the texture that takes its place.
    fn surface(&mut self) -> Screen {
        let side = self.side();
        let screen = side.frame.screen;
        let target = side.view.textures.get(&TextureSlot::Target(0));
        match target.and_then(|name| side.texture_sizes.get(name)) {
            Some(size) => Screen {
                size: size.map(int_to_float),
                pixels: size.map(int_to_float),
                ..screen
            },
            None => screen,
        }
    }

    fn fov_settings(&mut self) -> FovSettings {
        const CLASSIC: f32 = 4.0;
        let screen = self.surface();
        let zoom = self
            .side()
            .player()
            .map(|seat| seat.stats.number(VIEW_ZOOM));
        FovSettings {
            standard: self.setting_named(FOV, View::STANDARD_FOV),
            mode: FovMode::of(float_to_int(self.setting_named("scr_fov_mode", CLASSIC))),
            weapon: self.setting_named("r_viewmodel_fov", 0.0),
            zoom: zoom.unwrap_or(0.0),
            screen,
        }
    }

    fn projection(&mut self) -> Projection {
        let settings = self.fov_settings();
        self.side().view.projection(&settings)
    }

    /// `V_ClearRefdef`, as a program has it: without a status bar.
    pub(super) fn clear_view(&mut self) {
        self.decay_lights();
        let screen = self.surface();
        let standard = self.setting_named(FOV, View::STANDARD_FOV);
        let side = self.side();
        side.view.clear(side.seat, &screen, standard);
        if side.view.laid_out == Rect::default() {
            side.view.laid_out = side.view.area;
        }
    }

    /// `V_CalcRefdef`.
    pub(super) fn look_from(&mut self, player: &Seat) {
        let nearest = self.setting_named("gl_mindist", 1.0);
        let farthest = self.setting_named("gl_maxdist", 0.0);
        let side = self.side();
        side.view.look_from(player, [nearest, farthest]);
        side.view.sky_room = side.frame.sky_room;
    }

    /// `PF_R_ClearScene` (CSM-17.1).
    pub(super) fn clear_scene(&mut self) {
        self.end_polygons();
        let side = self.side();
        side.drawn_last = DrawnLast::Scene;
        side.scene.clear();
        self.clear_view();
        let player = self.side().player().cloned().unwrap_or_default();
        self.look_from(&player);
    }

    /// `PF_R_RenderScene` (CSM-17.7).
    pub(super) fn render_scene(&mut self) {
        self.end_polygons();
        let bar = BarSettings {
            size: self.setting_named("viewsize", WHOLE_SIZE),
            style: self.setting_named("cl_sbar", 0.0),
            intermission: self.side().frame.intermission,
        };
        self.side().view.lay_out(bar);
        let settings = self.fov_settings();
        let side = self.side();
        side.view.settle_fov(&settings);
        let scene = side.scene.seen_from(&side.view, &side.lights);
        side.asked.drawings.push(Drawing::Scene(Box::new(scene)));
    }

    /// `PF_R_GetViewFlag` (CSM-17.3).
    fn property(&mut self, number: i32) -> Result<Vec3, RunError> {
        let surface = self.surface();
        let is_menu = self.is_menu();
        let side = self.side();
        let flavour = side.flavour;
        let Some(property) = Property::of(number, flavour) else {
            self.con_dprintf(format!("GetViewFlag: {number} not recognised\n").as_bytes())?;
            return Ok(Vec3::ZERO);
        };
        match side.access {
            Access::HudOnly if property.is_of_game() => {
                self.deprecate("PF_R_GetViewFlag: game access is blocked");
                return Ok(Vec3::ZERO);
            }
            Access::HudOnly | Access::Game => {}
        }
        let view = &side.view;
        let one = |value: f32| Vec3::new(value, 0.0, 0.0);
        let part = |of: Vec3, axis: Axis| one(of[axis]);
        let size = flat(match flavour {
            Flavour::Fte => view.area.size,
            Flavour::DarkPlaces => scaled(view.area.size, surface.pixels, surface.size),
        });
        let players = side
            .player()
            .map_or(Vec3::ZERO, |seat| seat.view_angles.into());
        let screen = &side.frame.screen;
        Ok(match property {
            Property::Corner => flat(view.area.corner),
            Property::CornerPart(axis) => part(flat(view.area.corner), axis),
            Property::Area | Property::Size => size,
            Property::SizePart(axis) => part(size, axis),
            Property::Fov => flat(view.fov.across),
            Property::FovPart(axis) => part(flat(view.fov.across), axis),
            Property::StandardFov => one(view.fov.standard),
            Property::Origin => view.origin,
            Property::OriginPart(axis) => part(view.origin, axis),
            Property::Angles => view.angles.into(),
            Property::AnglesPart(axis) => part(view.angles.into(), axis),
            Property::PlayersAngles => players,
            Property::PlayersAnglesPart(axis) => part(players, axis),
            Property::RoomPlace => view.room.unwrap_or_default().angles.into(),
            Property::SkyRoom => view.sky_room.map_or(Vec3::ZERO, |room| room.place),
            Property::World => one(view.world.to_float()),
            Property::StatusBar => one(view.status_bar.to_float()),
            Property::Crosshair => one(view.crosshair.to_float()),
            Property::Nearest => one(view.nearest),
            Property::Farthest => one(view.farthest),
            Property::Perspective => one(match view.lens {
                Lens::Perspective => 1.0,
                Lens::Orthographic => 0.0,
            }),
            Property::Offset => flat(view.offset),
            Property::Seat if is_menu => Vec3::ZERO,
            Property::Seat => {
                let seat = side.seat.and_then(|seat| i32::try_from(seat).ok());
                one(seat.map_or(-1.0, int_to_float))
            }
            Property::ScreenSize => flat(screen.size),
            Property::ScreenPixels => flat(screen.pixels),
            Property::PixelsAnInch => {
                let [across, down] = screen.density;
                Vec3::new(across, down, down / across)
            }
            Property::AlwaysOne => one(1.0),
            Property::Ignored => Vec3::ZERO,
            Property::CartesianAngles => {
                self.warn_of_cartesian()?;
                Vec3::ZERO
            }
            Property::ViewEntity | Property::Texture(_) | Property::UserData => {
                self.con_dprintf(format!("GetViewFlag: {number} not recognised\n").as_bytes())?;
                Vec3::ZERO
            }
        })
    }

    fn warn_of_cartesian(&mut self) -> Result<(), RunError> {
        let text = format!("{WARNING}WARNING: CARTESIAN ANGLES ARE NOT YET SUPPORTED!\n");
        self.con_printf(text.as_bytes())
    }

    /// `PF_R_SetViewFlag` of a property that is a number or a vector (CSM-17.4).
    fn set_property(&mut self, property: Property, given: &Given) {
        let surface = self.surface();
        let is_menu = self.is_menu();
        let first = given.first;
        let side = self.side();
        let flavour = side.flavour;
        let size_of = |size: [f32; 2]| match flavour {
            Flavour::Fte => size,
            Flavour::DarkPlaces => scaled(size, surface.size, surface.pixels),
        };
        let number = first.x();
        let is_set = number != 0.0;
        let set_part = |of: &mut [f32; 2], axis: Axis, value: f32| {
            if let Some(part) = of.get_mut(axis.index()) {
                *part = value;
            }
        };
        let view = &mut side.view;
        match property {
            Property::Corner => view.area.corner = plane(first.get()),
            Property::CornerPart(axis) => set_part(&mut view.area.corner, axis, number),
            Property::Size => view.area.size = size_of(plane(first.get())),
            Property::SizePart(axis) => {
                // Both ways are scaled, and the one that is asked for is taken.
                let size = size_of([number; 2]);
                set_part(&mut view.area.size, axis, flat(size)[axis]);
            }
            Property::Area => {
                view.area.corner = size_of(plane(first.get()));
                view.area.size = size_of(plane(given.second.unwrap_or(Vec3::ZERO).get()));
            }
            Property::Fov => {
                view.fov = Fov {
                    across: plane(first.get()),
                    ..Default::default()
                };
            }
            Property::FovPart(axis) => {
                let mut across = view.fov.across;
                set_part(&mut across, axis, number);
                view.fov = Fov {
                    across,
                    ..Default::default()
                };
            }
            Property::StandardFov => {
                view.fov = Fov {
                    standard: number,
                    ..Default::default()
                };
            }
            Property::Origin => view.origin = first,
            Property::OriginPart(axis) => view.origin[axis] = number,
            Property::Angles => view.angles = first.get(),
            Property::AnglesPart(axis) => {
                let mut angles = Vec3::from(view.angles);
                angles[axis] = number;
                view.angles = angles.get();
            }
            Property::RoomPlace => {
                view.room = Some(RoomPlace {
                    origin: given.second.unwrap_or(Vec3::ZERO),
                    angles: first.get(),
                });
            }
            Property::SkyRoom => {
                let spin = given.second.zip(given.third).map(|(axis, turn)| {
                    let [x, y, z] = axis.get();
                    [x, y, z, turn.x()]
                });
                view.sky_room = Some(SkyRoom {
                    place: first,
                    spin: spin.unwrap_or_default(),
                });
            }
            Property::World => view.world = is_set.into(),
            Property::StatusBar => view.status_bar = is_set.into(),
            // FTEQW keeps these two as whole numbers.
            Property::Crosshair => view.crosshair = (float_to_int(number) != 0).into(),
            Property::Perspective => {
                view.lens = if float_to_int(number) != 0 {
                    Lens::Perspective
                } else {
                    Lens::Orthographic
                };
            }
            Property::Nearest => view.nearest = number,
            Property::Farthest => view.farthest = number,
            Property::Offset => view.offset = plane(first.get()),
            Property::PlayersAngles | Property::PlayersAnglesPart(_) => {
                let place = side.seat;
                let seat = place.and_then(|seat| side.frame.seats.get_mut(seat));
                if let Some(seat) = seat {
                    let mut angles = Vec3::from(seat.view_angles);
                    match property {
                        Property::PlayersAnglesPart(axis) => angles[axis] = number,
                        _ => angles = first,
                    }
                    seat.view_angles = angles.get();
                }
            }
            Property::ViewEntity => side.scene.see_as(float_to_int(number)),
            // A menu is at no player's view.
            Property::Seat if is_menu => {}
            Property::Seat => {
                let seat = usize::try_from(float_to_int(number)).ok();
                if seat != side.seat {
                    self.choose_seat(seat);
                    if given.second.is_none_or(|moves| moves.x() != 0.0) {
                        let player = self.side().player().cloned().unwrap_or_default();
                        self.look_from(&player);
                    }
                }
            }
            Property::Ignored
            | Property::AlwaysOne
            | Property::CartesianAngles
            | Property::ScreenSize
            | Property::ScreenPixels
            | Property::PixelsAnInch
            | Property::Texture(_)
            | Property::UserData => {}
        }
    }

    /// Has the view use a texture from now on.
    pub(super) fn use_texture(&mut self, asked: TextureUse) {
        let side = self.side();
        if let Some(made) = &asked.made {
            side.texture_sizes.insert(asked.name.clone(), made.size);
        }
        if asked.name.is_empty() {
            side.view.textures.remove(&asked.slot);
        } else {
            side.view.textures.insert(asked.slot, asked.name.clone());
        }
        side.asked.drawings.push(Drawing::Texture(asked));
    }

    /// What `CSQC_DrawView` does as it ends: whatever comes next is drawn on the screen again.
    pub(super) fn end_view(&mut self) {
        self.end_polygons();
        let target = TextureSlot::Target(0);
        if self.side().view.textures.contains_key(&target) {
            self.use_texture(TextureUse {
                slot: target,
                name: Vec::new(),
                made: None,
            });
        }
    }
}
