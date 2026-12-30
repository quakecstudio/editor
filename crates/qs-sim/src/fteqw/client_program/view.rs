// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/view.c, CalcFov, V_CalcAFov, V_ApplyAFov, V_ApplyRefdef, V_ClearRefdef, V_CalcRefdef

//! Where a client's program looks from, and which part of the screen it draws the game on
//! (CSM-17).

use std::collections::BTreeMap;
use std::rc::Rc;

use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::Vec3;

use super::frame::{Screen, Seat};
use super::matrix::{HALF_ANGLE, Matrix, Slab, half_width};

/// `vrect_t`: a part of the screen, in the units that pictures are drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub corner: [f32; 2],
    pub size: [f32; 2],
}

/// Whether the engine draws a part of the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Hidden,
    Shown,
}

impl From<bool> for Visibility {
    fn from(is_shown: bool) -> Self {
        if is_shown { Self::Shown } else { Self::Hidden }
    }
}

impl Visibility {
    pub(super) const fn to_float(self) -> f32 {
        match self {
            Self::Hidden => 0.0,
            Self::Shown => 1.0,
        }
    }
}

/// `useperspective`: whether things that are farther away look smaller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lens {
    #[default]
    Perspective,
    Orthographic,
}

/// How many degrees a view shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fov {
    /// `afov`: the angle as the setting `fov` has it, 0 when the program gave its own.
    pub standard: f32,
    /// `fov_x` and `fov_y`: how much is shown each way, 0 until it is worked out.
    pub across: [f32; 2],
    /// `fovv_x` and `fovv_y`: the same for the weapon in the player's hand.
    pub weapon: [f32; 2],
}

/// `skyroom_pos` and `skyroom_spin`: a room of the map that is drawn in place of the sky.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkyRoom {
    pub place: Vec3,
    /// An axis, and by how many degrees the room is turned about it.
    pub spin: [f32; 4],
}

/// `base_origin` and `base_angles`: where the player's own room is in the map.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RoomPlace {
    pub origin: Vec3,
    pub angles: [f32; 3],
}

/// What a texture is to a view, which draws to some and reads others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextureSlot {
    /// `rt_destcolour`: drawn to in place of the screen, from 0 on.
    Target(u8),
    /// `rt_sourcecolour`: read by what is drawn on the screen.
    Source,
    /// `rt_depth`.
    Depth,
    /// `rt_ripplemap`.
    Ripple,
    /// `nearenvmap`: what shiny surfaces reflect.
    Surroundings,
}

/// `r_refdef`: a view of the game.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// The player whose view it is.
    pub seat: Option<usize>,
    /// `grect`: the part of the screen that the program chose.
    pub area: Rect,
    /// `vrect`: what the status bar leaves of it, as the last scene had it.
    pub laid_out: Rect,
    pub fov: Fov,
    pub origin: Vec3,
    pub angles: [f32; 3],
    /// `mindist` and `maxdist`: how far away the nearest and the farthest thing is that is drawn.
    /// 0 for the farthest is a view without an end.
    pub nearest: f32,
    pub farthest: f32,
    pub lens: Lens,
    /// `projectionoffset`: how far the middle of the view is from the middle of its area.
    pub offset: [f32; 2],
    pub world: Visibility,
    pub status_bar: Visibility,
    pub crosshair: Visibility,
    pub sky_room: Option<SkyRoom>,
    pub room: Option<RoomPlace>,
    /// The names of the textures that the view uses.
    pub textures: BTreeMap<TextureSlot, Vec<u8>>,
    /// `userdata`: numbers for the program's own shaders.
    pub user_data: Rc<[u8]>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            seat: None,
            area: Rect::default(),
            laid_out: Rect::default(),
            fov: Fov::default(),
            origin: Vec3::ZERO,
            angles: Vec3::ZERO.get(),
            nearest: 0.0,
            farthest: 0.0,
            lens: Lens::Perspective,
            offset: [0.0; 2],
            world: Visibility::Shown,
            status_bar: Visibility::Hidden,
            crosshair: Visibility::Hidden,
            sky_room: None,
            room: None,
            textures: BTreeMap::new(),
            user_data: Rc::default(),
        }
    }
}

/// `scr_fov_mode`: which way of the view the setting `fov` is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FovMode {
    Longer,
    Shorter,
    Across,
    Down,
    /// Across a view of 4 to 3, whatever the shape of this one is.
    Classic,
}

impl FovMode {
    const SHORTER: i32 = 1;
    const ACROSS: i32 = 2;
    const DOWN: i32 = 3;
    const CLASSIC: i32 = 4;
    /// The most and the least that a view shows either way.
    const WIDEST: f32 = 170.0;
    const NARROWEST: f32 = 0.001;
    /// The shape of a classic screen.
    const CLASSIC_SHAPE: [f32; 2] = [4.0, 3.0];

    pub(super) const fn of(setting: i32) -> Self {
        match setting {
            Self::SHORTER => Self::Shorter,
            Self::ACROSS => Self::Across,
            Self::DOWN => Self::Down,
            Self::CLASSIC => Self::Classic,
            _ => Self::Longer,
        }
    }

    /// `V_CalcAFov`: how much a view of this size shows each way (CSM-17.8).
    fn across(self, standard: f32, [width, height]: [f32; 2]) -> [f32; 2] {
        let standard = standard.clamp(Self::NARROWEST, Self::WIDEST);
        let [classic_width, classic_height] = Self::CLASSIC_SHAPE;
        match self {
            Self::Longer if height > width => Self::Down.across(standard, [width, height]),
            Self::Shorter if height >= width => Self::Across.across(standard, [width, height]),
            Self::Shorter => Self::Down.across(standard, [width, height]),
            Self::Longer | Self::Across => {
                let down = other_way(standard, [width, height]);
                if down > Self::WIDEST {
                    [other_way(Self::WIDEST, [height, width]), Self::WIDEST]
                } else {
                    [standard, down]
                }
            }
            Self::Down => {
                let across = other_way(standard, [height, width]);
                if across > Self::WIDEST {
                    // FTEQW works out the height from the angle that it was given.
                    [Self::WIDEST, other_way(standard, [width, height])]
                } else {
                    [across, standard]
                }
            }
            Self::Classic if width / classic_width < height / classic_height => {
                Self::Down.across(standard, [width, height])
            }
            Self::Classic => {
                let shape = f64::from(classic_height) / f64::from(classic_width);
                let down = double_to_float(half_width(standard) * shape);
                let across = down * width / height;
                [across, down].map(|half| double_to_float(f64::from(half).atan() * HALF_ANGLE))
            }
        }
    }
}

/// `CalcFov`: how much a view shows the other way, when it shows `fov` degrees along the first of
/// its sizes.
fn other_way(fov: f32, [along, other]: [f32; 2]) -> f32 {
    let distance = along / double_to_float(half_width(fov));
    double_to_float(f64::from(other / distance).atan() * HALF_ANGLE)
}

/// What a view's angles are worked out from.
#[derive(Clone, Copy, Debug)]
pub(super) struct FovSettings {
    /// `fov`, `scr_fov_mode` and `r_viewmodel_fov`.
    pub(super) standard: f32,
    pub(super) mode: FovMode,
    pub(super) weapon: f32,
    /// `STAT_VIEWZOOM`: 255 is a view that is not zoomed.
    pub(super) zoom: f32,
    /// What is drawn on.
    pub(super) screen: Screen,
}

/// What the status bar leaves of the screen goes by these.
#[derive(Clone, Copy, Debug)]
pub(super) struct BarSettings {
    /// `viewsize`, in percent, and more for less of the bar.
    pub(super) size: f32,
    /// `cl_sbar`: 1 for a bar that nothing is drawn behind.
    pub(super) style: f32,
    /// `cl.intermissionmode`: not 0 between two levels.
    pub(super) intermission: i32,
}

impl BarSettings {
    /// A view as large as the screen.
    const WHOLE: f32 = 100.0;
    /// From here on the bar has no inventory, and from here on there is no bar.
    const NO_INVENTORY: f32 = 110.0;
    const NO_BAR: f32 = 120.0;
    /// The height of the bar's own line and of the whole bar, `sb_lines`.
    const LINE: f32 = 24.0;
    const WHOLE_BAR: f32 = 48.0;
    /// The least width of a view: "min for icons".
    const NARROWEST: f32 = 96.0;
}

impl View {
    /// `STAT_VIEWZOOM_SCALE`.
    const UNZOOMED: f32 = 255.0;
    /// `fov` when no setting says.
    pub(super) const STANDARD_FOV: f32 = 90.0;
    /// The least and the most that `gl_mindist` may say.
    const NEAREST: f32 = 0.1;
    const NEAREST_MOST: f32 = 4.0;
    /// A farthest thing that is nearer than this stands for a view without an end.
    const SHORTEST: f32 = 100.0;
    /// How far away the nearest thing is for `project`.
    const PROJECTED_FROM: f32 = 4.0;
    /// The farthest thing of an orthographic view that says none.
    const FAR: f32 = 9999.0;
    /// How far the eye is moved, so that it is never on the edge of a surface.
    const NUDGE: f32 = 1.0 / 16.0;

    /// `V_ClearRefdef`: a view of the whole of `screen` (CSM-17.2).
    pub(super) fn clear(&mut self, seat: Option<usize>, screen: &Screen, standard: f32) {
        self.seat = seat;
        self.area = Rect {
            corner: [0.0; 2],
            size: screen.size,
        };
        self.fov = Fov {
            standard,
            ..Fov::default()
        };
        self.offset = [0.0; 2];
        self.world = Visibility::Shown;
        self.status_bar = Visibility::Hidden;
        self.crosshair = Visibility::Hidden;
        self.sky_room = None;
    }

    /// `V_CalcRefdef`: looks from where the engine itself would have the eyes of `player`
    /// (CSM-17.2).
    pub(super) fn look_from(&mut self, player: &Seat, [nearest, farthest]: [f32; 2]) {
        self.lens = Lens::Perspective;
        self.nearest = nearest.clamp(Self::NEAREST, Self::NEAREST_MOST);
        self.farthest = farthest;
        self.origin = player.eye + Vec3::splat(Self::NUDGE);
        self.angles = player.eye_angles;
    }

    /// The rest of `V_ApplyRefdef`: what the status bar leaves of the view's area (CSM-17.7).
    pub(super) fn lay_out(&mut self, bar: BarSettings) {
        let [width, height] = self.area.size;
        let [left, top] = self.area.corner;
        let has_bar = bar.intermission == 0 && self.status_bar == Visibility::Shown;
        let lines = if !has_bar || bar.size >= BarSettings::NO_BAR {
            0.0
        } else if bar.size >= BarSettings::NO_INVENTORY {
            BarSettings::LINE
        } else {
            BarSettings::WHOLE_BAR
        };
        let is_full = !has_bar || bar.size >= BarSettings::WHOLE;
        let part = if is_full {
            1.0
        } else {
            bar.size / BarSettings::WHOLE
        };
        let is_behind = float_to_int(bar.style) != 1 && is_full;
        let above = if is_behind { height } else { height - lines };
        let shown = [
            (width * part).max(BarSettings::NARROWEST),
            (height * part).min(above).max(0.0),
        ];
        let [shown_width, shown_height] = shown;
        let down = if is_full {
            0.0
        } else {
            let above = int_to_float(float_to_int(above.max(0.0)));
            (above - shown_height) / 2.0
        };
        self.laid_out = Rect {
            corner: [left + (width - shown_width) / 2.0, top + down],
            size: shown,
        };
    }

    /// `V_ApplyAFov`: works out how much the view shows each way, unless the program has said
    /// (CSM-17.8).
    pub(super) fn settle_fov(&mut self, settings: &FovSettings) {
        let screen = &settings.screen;
        let mut sizes = self.laid_out.size.into_iter().zip(screen.pixels);
        let mut sides = screen.size.into_iter();
        let shape = core::array::from_fn(|_| match (sizes.next(), sides.next()) {
            (Some((size, pixels)), Some(side)) => size * pixels / side,
            _ => 0.0,
        });
        let is_unknown = |across: [f32; 2]| across.contains(&0.0);
        if is_unknown(self.fov.across) {
            let standard = if self.fov.standard != 0.0 {
                self.fov.standard
            } else if settings.zoom != 0.0 {
                settings.standard * (settings.zoom / Self::UNZOOMED)
            } else {
                settings.standard
            };
            self.fov.across = settings.mode.across(standard, shape);
        }
        if is_unknown(self.fov.weapon) {
            self.fov.weapon = if settings.weapon == 0.0 {
                self.fov.across
            } else {
                settings.mode.across(settings.weapon, shape)
            };
        }
        match self.lens {
            Lens::Perspective => {
                self.nearest = self.nearest.max(1.0);
                if self.farthest < Self::SHORTEST {
                    self.farthest = 0.0;
                }
            }
            Lens::Orthographic => {}
        }
    }

    /// `cs_buildmatricies`: what `project` and `unproject` go by (CSM-17.9).
    pub(super) fn projection(&mut self, settings: &FovSettings) -> Projection {
        let given = self.fov;
        self.settle_fov(settings);
        let across = core::mem::replace(&mut self.fov, given).across;
        let view = Matrix::view(self.angles, self.origin);
        let lens = match self.lens {
            Lens::Perspective => Matrix::perspective(across, Self::PROJECTED_FROM),
            Lens::Orthographic => Matrix::orthographic(&Slab {
                size: across,
                nearest: self.nearest,
                farthest: if self.farthest >= 1.0 {
                    self.farthest
                } else {
                    Self::FAR
                },
            }),
        };
        Projection {
            view,
            whole: lens.times(&view),
            half: across.map(|across| double_to_float(half_width(across))),
            area: self.laid_out,
            screen: settings.screen.size,
        }
    }
}

/// From the map to the screen, and back.
#[derive(Clone, Copy, Debug)]
pub(super) struct Projection {
    /// From the map to the eye, and to the screen.
    view: Matrix,
    whole: Matrix,
    /// `csqc_proj_frustum`.
    half: [f32; 2],
    area: Rect,
    screen: [f32; 2],
}

/// Not 1, because the farthest thing of a view without an end is at an infinite distance.
const FARTHEST: f32 = 0.999_999;

impl Projection {
    /// `PF_cs_project`: where on the screen `point` is, and how far away.
    pub(super) fn project(&self, point: Vec3) -> Vec3 {
        let [x, y, z] = point.get();
        let [x, y, z, w] = self.whole.transform([x, y, z, 1.0]);
        let ([left, top], [width, height]) = (self.area.corner, self.area.size);
        let depth = z / w;
        Vec3::new(
            (1.0 + x / w) / 2.0 * width + left,
            (1.0 - (1.0 + y / w) / 2.0) * height + top,
            if w < 0.0 { -depth } else { depth },
        )
    }

    /// `PF_cs_unproject`: where in the map a point of the screen is.
    pub(super) fn unproject(&self, point: Vec3) -> Option<Vec3> {
        let [x, y, depth] = point.get();
        let ([left, top], [width, height]) = (self.area.corner, self.area.size);
        let depth = depth * 2.0 - 1.0;
        let seen = [
            (x - left) / width * 2.0 - 1.0,
            (1.0 - (y - top) / height) * 2.0 - 1.0,
            if depth >= 1.0 { FARTHEST } else { depth },
            1.0,
        ];
        let [x, y, z, w] = self.whole.inverse()?.transform(seen);
        Some(Vec3::new(x / w, y / w, z / w))
    }

    /// The same as [`Self::project`] for a program for DarkPlaces: the depth is a distance, and
    /// the place is one of the whole screen (CSM-17.10).
    pub(super) fn project_darkplaces(&self, point: Vec3) -> Vec3 {
        let [x, y, z] = point.get();
        let [x, y, z, _] = self.view.transform([x, y, z, 1.0]);
        let ([half_x, half_y], [width, height]) = (self.half, self.screen);
        Vec3::new(
            (1.0 + -x / z / half_x) / 2.0 * width,
            (1.0 + y / z / half_y) / 2.0 * height,
            -z,
        )
    }

    pub(super) fn unproject_darkplaces(&self, point: Vec3) -> Option<Vec3> {
        let [x, y, depth] = point.get();
        let ([half_x, half_y], [width, height]) = (self.half, self.screen);
        let z = -depth;
        let seen = [
            -(x / width * 2.0 - 1.0) * z * half_x,
            (y / height * 2.0 - 1.0) * z * half_y,
            z,
            1.0,
        ];
        let [x, y, z, w] = self.view.inverse()?.transform(seen);
        Some(Vec3::new(x / w, y / w, z / w))
    }
}

#[cfg(test)]
mod tests {
    use qs_units::Vec3;

    use super::{BarSettings, FovMode, FovSettings, Rect, View, Visibility};
    use crate::fteqw::client_program::frame::Screen;

    fn is_near(found: [f32; 2], expected: [f32; 2]) -> bool {
        let mut pairs = found.into_iter().zip(expected);
        pairs.all(|(found, expected)| (found - expected).abs() < 0.01)
    }

    // spec CSM-17.8: which way the setting `fov` is for goes by `scr_fov_mode` and the shape
    #[test]
    fn the_mode_says_which_way_the_angle_is_for() {
        // Half of 90 degrees has the tangent 1, so the other way has the one of the shape.
        let (wide, tall) = ([200.0, 100.0], [100.0, 200.0]);
        let half = 53.13;
        let twice = 126.87;
        let longer = FovMode::of(0);
        assert!(is_near(longer.across(90.0, wide), [90.0, half]));
        assert!(is_near(longer.across(90.0, tall), [half, 90.0]));
        let shorter = FovMode::of(1);
        assert!(is_near(shorter.across(90.0, wide), [twice, 90.0]));
        assert!(is_near(shorter.across(90.0, tall), [90.0, twice]));
        assert!(is_near(FovMode::of(2).across(90.0, tall), [90.0, twice]));
        assert!(is_near(FovMode::of(3).across(90.0, wide), [twice, 90.0]));
        // At 4 to 3 the classic angle is the one across, and a wider view shows more.
        let classic = FovMode::of(4);
        let three_quarters = 73.74;
        assert!(is_near(
            classic.across(90.0, [400.0, 300.0]),
            [90.0, three_quarters]
        ));
        assert!(is_near(
            classic.across(90.0, [600.0, 300.0]),
            [112.62, three_quarters]
        ));
        assert!(is_near(classic.across(90.0, tall), [half, 90.0]));
    }

    // spec CSM-17.8: a view shows no more than 170 degrees either way
    #[test]
    fn no_view_is_wider_than_170_degrees() {
        let [across, down] = FovMode::Across.across(179.0, [100.0, 400.0]);
        assert!(across < 170.0);
        assert!(is_near([down, 0.0], [170.0, 0.0]));
        let [across, _] = FovMode::Down.across(170.0, [400.0, 100.0]);
        assert!(is_near([across, 0.0], [170.0, 0.0]));
    }

    fn laid_out(size: f32, style: f32, intermission: i32, status_bar: Visibility) -> Rect {
        let mut view = View {
            area: Rect {
                corner: [10.0, 20.0],
                size: [320.0, 200.0],
            },
            status_bar,
            ..View::default()
        };
        view.lay_out(BarSettings {
            size,
            style,
            intermission,
        });
        view.laid_out
    }

    // spec CSM-17.7: the status bar takes its lines only when it is shown and nothing is drawn
    // behind it, and a smaller view is in the middle of what is left
    #[test]
    fn the_status_bar_leaves_the_rest() {
        let rect = |corner, size| Rect { corner, size };
        let whole = rect([10.0, 20.0], [320.0, 200.0]);
        let bar = Visibility::Shown;
        assert_eq!(laid_out(50.0, 1.0, 0, Visibility::Hidden), whole);
        assert_eq!(laid_out(50.0, 1.0, 1, bar), whole);
        assert_eq!(laid_out(100.0, 0.0, 0, bar), whole);
        assert_eq!(laid_out(120.0, 1.0, 0, bar), whole);
        let above = |height| rect([10.0, 20.0], [320.0, height]);
        assert_eq!(laid_out(100.0, 1.0, 0, bar), above(152.0));
        assert_eq!(laid_out(110.0, 1.0, 0, bar), above(176.0));
        // Half of 200 lines, in the middle of the 152 above the bar.
        assert_eq!(
            laid_out(50.0, 0.0, 0, bar),
            rect([90.0, 46.0], [160.0, 100.0])
        );
        let narrowest = laid_out(10.0, 0.0, 0, bar);
        assert!(is_near(narrowest.size, [96.0, 20.0]));
    }

    fn settings(zoom: f32, weapon: f32) -> FovSettings {
        FovSettings {
            standard: 90.0,
            mode: FovMode::Across,
            weapon,
            zoom,
            screen: Screen {
                size: [100.0, 100.0],
                pixels: [200.0, 200.0],
                ..Screen::default()
            },
        }
    }

    fn square() -> View {
        View {
            laid_out: Rect {
                corner: [0.0; 2],
                size: [100.0, 100.0],
            },
            ..View::default()
        }
    }

    // spec CSM-17.8: the zoom of the server counts only when neither the program nor the view
    // says an angle, and the weapon may have its own
    #[test]
    fn the_zoom_is_for_the_players_own_angle() {
        let mut zoomed = square();
        zoomed.settle_fov(&settings(127.5, 0.0));
        assert!(is_near(zoomed.fov.across, [45.0, 45.0]));
        assert!(is_near(zoomed.fov.weapon, [45.0, 45.0]));

        let mut chosen = square();
        chosen.fov.standard = 60.0;
        chosen.settle_fov(&settings(127.5, 70.0));
        assert!(is_near(chosen.fov.across, [60.0, 60.0]));
        assert!(is_near(chosen.fov.weapon, [70.0, 70.0]));

        let mut explicit = square();
        explicit.fov.across = [30.0, 20.0];
        explicit.settle_fov(&settings(127.5, 0.0));
        assert!(is_near(explicit.fov.across, [30.0, 20.0]));
    }

    // spec CSM-17.8: a view that shows depth starts at 1, and has no end before 100
    #[test]
    fn the_nearest_and_farthest_things_are_held() {
        let mut view = square();
        (view.nearest, view.farthest) = (0.5, 99.0);
        view.settle_fov(&settings(0.0, 0.0));
        assert!(is_near([view.nearest, view.farthest], [1.0, 0.0]));
        (view.nearest, view.farthest) = (2.0, 100.0);
        view.settle_fov(&settings(0.0, 0.0));
        assert!(is_near([view.nearest, view.farthest], [2.0, 100.0]));
    }

    // spec CSM-17.9: a point before the eye is in the middle of the view, one to the right of it
    // is further right
    #[test]
    fn a_place_before_the_eye_is_projected() {
        let mut view = square();
        view.laid_out.corner = [10.0, 0.0];
        let projection = view.projection(&settings(0.0, 0.0));
        let middle = projection.project(Vec3::new(64.0, 0.0, 0.0)).get();
        assert!(is_near([middle[0], middle[1]], [60.0, 50.0]), "{middle:?}");
        // At 90 degrees the edge is as far to the side as the point is away.
        let edge = projection.project(Vec3::new(64.0, -64.0, 64.0)).get();
        assert!(is_near([edge[0], edge[1]], [110.0, 0.0]), "{edge:?}");
        // The program's own angle is still not known.
        assert_eq!(view.fov.across, [0.0; 2]);
    }
}
