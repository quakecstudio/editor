// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the brush tools: picking, dragging and what a drag ends in.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test code: a failed unwrap or a wrong variant is a failed test"
)]

use qs_layout::MapGrid;
use qs_map_edit::{BrushIndex, EntityIndex, KeepPart};
use qs_units::{Axis, DVec3, Vec3};

use super::{
    AlignFields, AlignPart, BrushAction, BrushTools, Drag, MapTool, Readout, Restrict,
    TextureChange, at_height, facing, meets, third_clip_point,
};
use crate::map::scene::{BrushShape, Scene};

// No spec statement: P7-08: Escape cancels as TrenchBroom's manual's table says: a drag
// first, then the Vertex tool's picked corners, then the tool, then the brushes chosen;
// with nothing left it is not the tools'
#[test]
fn escape_cancels_the_drag_then_the_corners_then_the_tool() {
    let mut tools = BrushTools {
        tool: MapTool::Vertex,
        drag: Some(Drag::Ground(Vec3::ZERO)),
        corners: vec![DVec3::splat(0.0)],
        chosen: vec![(EntityIndex::new(0), BrushIndex::new(0))],
        ..BrushTools::default()
    };
    assert!(tools.cancel());
    assert_eq!(tools.drag, None);
    assert_eq!(tools.corners.len(), 1);
    assert!(tools.cancel());
    assert!(tools.corners.is_empty());
    assert_eq!(tools.tool, MapTool::Vertex);
    assert!(tools.cancel());
    assert_eq!(tools.tool, MapTool::Select);
    assert_eq!(tools.chosen.len(), 1);
    assert!(tools.cancel());
    assert!(tools.chosen.is_empty());
    assert!(!tools.cancel(), "nothing of the tools' is left");
}

// No spec statement: P7-08: TrenchBroom's axis restriction on a Move drag: free it moves
// across its plane, with Shift along the axis it moved farthest, with Alt up and down across
// the upright plane facing the camera
#[test]
fn a_move_is_held_to_an_axis_by_the_keys() {
    let by = |ray: super::Ray, restrict: Restrict| match BrushTools::readout(
        Drag::Selection(Vec3::ZERO, Axis::Z),
        ray,
        MapGrid::DEFAULT,
        restrict,
    ) {
        Some(Readout::Move { by, .. }) => by,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        by(down_from(40.0, 10.0), Restrict::Free),
        DVec3::new(48.0, 16.0, 0.0)
    );
    assert_eq!(
        by(down_from(40.0, 10.0), Restrict::OneAxis),
        DVec3::new(48.0, 0.0, 0.0)
    );
    assert_eq!(
        by(down_from(5.0, -70.0), Restrict::OneAxis),
        DVec3::new(0.0, -64.0, 0.0)
    );
    // From the east, looking west and a little down: the upright plane across x.
    let length = (1.0_f32 + 0.04).sqrt();
    let slanted = (
        Vec3::new(100.0, 0.0, 50.0),
        Vec3::new(-1.0 / length, 0.0, -0.2 / length),
    );
    assert_eq!(by(slanted, Restrict::Vertical), DVec3::new(0.0, 0.0, 32.0));
}

fn down_from(x: f32, y: f32) -> super::Ray {
    (Vec3::new(x, y, 100.0), Vec3::new(0.0, 0.0, -1.0))
}

// No spec statement: P6-08: a ray meets the ground ahead of it, not behind or along it
#[test]
fn a_ray_meets_the_ground_ahead() {
    assert_eq!(
        at_height(down_from(3.0, 4.0), 0.0),
        Some(Vec3::new(3.0, 4.0, 0.0))
    );
    assert_eq!(
        at_height((Vec3::new(0.0, 0.0, 100.0), Vec3::new(0.0, 0.0, 1.0)), 0.0),
        None
    );
    assert_eq!(
        at_height((Vec3::new(0.0, 0.0, 100.0), Vec3::new(1.0, 0.0, 0.0)), 0.0),
        None
    );
}

// No spec statement: P6-08: a box drawn on the ground snaps to the grid and is 64 tall
#[test]
fn a_drag_on_the_ground_draws_a_box() {
    let tools = BrushTools {
        tool: MapTool::Brush,
        ..BrushTools::default()
    };
    let made = tools.finish(
        Drag::Ground(Vec3::new(70.0, 3.0, 0.0)),
        down_from(-20.0, 60.0),
    );
    assert_eq!(
        made,
        Some(BrushAction::Create(
            DVec3::new(-16.0, 0.0, 0.0),
            DVec3::new(64.0, 64.0, 64.0)
        ))
    );
}

// No spec statement: P6-08: a cut line needs a selected brush and two grid points apart;
// the plane is vertical through it, with the side chosen
#[test]
fn a_cut_line_clips_the_selected_brush() {
    let brush = (EntityIndex::new(0), BrushIndex::new(1));
    let mut tools = BrushTools {
        tool: MapTool::Clip,
        keep: KeepPart::Both,
        ..BrushTools::default()
    };
    let line = |tools: &BrushTools, to| tools.finish(Drag::Ground(Vec3::new(0.0, 0.0, 0.0)), to);
    assert_eq!(line(&tools, down_from(64.0, 0.0)), None, "nothing selected");
    tools.chosen.push(brush);
    assert_eq!(
        line(&tools, down_from(3.0, 2.0)),
        None,
        "the same grid point"
    );
    let Some(BrushAction::Clip(_, _, points, keep)) = line(&tools, down_from(64.0, 0.0)) else {
        panic!("a clip");
    };
    assert_eq!(keep, KeepPart::Both);
    assert_eq!(
        points,
        [
            DVec3::ZERO,
            DVec3::new(64.0, 0.0, 0.0),
            DVec3::new(64.0, 0.0, 1.0)
        ]
    );
}

// No spec statement: P6-18: dragging one of several picked corners moves them all by its
// move, each at its height
#[test]
fn picked_corners_move_together() {
    let brush = (EntityIndex::new(0), BrushIndex::new(0));
    let tools = BrushTools {
        tool: MapTool::Vertex,
        corners: vec![DVec3::new(64.0, 64.0, 64.0), DVec3::new(0.0, 64.0, 32.0)],
        ..BrushTools::default()
    };
    assert_eq!(
        tools.finish(
            Drag::Corner(brush, DVec3::splat(64.0)),
            down_from(90.0, 70.0)
        ),
        Some(BrushAction::Vertices(
            brush.0,
            brush.1,
            vec![
                (DVec3::new(64.0, 64.0, 64.0), DVec3::new(96.0, 64.0, 64.0)),
                (DVec3::new(0.0, 64.0, 32.0), DVec3::new(32.0, 64.0, 32.0))
            ]
        ))
    );
    assert!(matches!(
        tools.finish(
            Drag::Corner(brush, DVec3::splat(0.0)),
            down_from(90.0, 70.0)
        ),
        Some(BrushAction::Vertex(..))
    ));
    assert_eq!(tools.corner_place(DVec3::new(0.0, 64.0, 32.0)), Some(1));
    assert_eq!(tools.corner_place(DVec3::new(1.0, 2.0, 3.0)), None);
}

// No spec statement: P6-08: a corner is dragged across the plane it lies in, to the grid
#[test]
fn a_corner_moves_at_its_height() {
    let brush = (EntityIndex::new(0), BrushIndex::new(0));
    let tools = BrushTools {
        tool: MapTool::Vertex,
        ..BrushTools::default()
    };
    let moved = tools
        .finish(
            Drag::Corner(brush, DVec3::new(64.0, 64.0, 64.0)),
            down_from(90.0, 70.0),
        )
        .unwrap();
    assert_eq!(
        moved,
        BrushAction::Vertex(
            brush.0,
            brush.1,
            DVec3::splat(64.0),
            DVec3::new(96.0, 64.0, 64.0)
        )
    );
    let off_grid = tools
        .finish(
            Drag::Corner(brush, DVec3::new(64.0, 64.0, 10.0)),
            down_from(90.0, 70.0),
        )
        .unwrap();
    assert_eq!(
        off_grid,
        BrushAction::Vertex(
            brush.0,
            brush.1,
            DVec3::new(64.0, 64.0, 10.0),
            DVec3::new(96.0, 64.0, 10.0)
        ),
        "a corner off the grid keeps its height"
    );
}

/// A scene holding one brush of the world at each place, with these corners.
fn scene(corners: &[DVec3]) -> Scene {
    let mut scene = Scene::default();
    for (place, &corner) in corners.iter().enumerate() {
        scene.brushes.push(BrushShape {
            entity: EntityIndex::new(0),
            brush: BrushIndex::new(place),
            lines: Vec::new(),
            vertices: vec![corner],
            planes: Vec::new(),
            textures: Vec::new(),
            faces: Vec::new(),
        });
    }
    scene
}

// No spec statement: P6-08: a selected brush stays selected while its place holds it; an
// edit or undo that puts another brush there, or none, drops it, but the brush a clip or
// vertex move reshaped stays
#[test]
fn the_selection_follows_the_brushes() {
    let (a, b) = ([0.0; 3], [64.0; 3]);
    let second = (EntityIndex::new(0), BrushIndex::new(1));
    let mut tools = BrushTools {
        chosen: vec![second],
        ..BrushTools::default()
    };
    tools.seen.insert(second, vec![DVec3::from_array(b)]);
    tools.keep_found(&scene(&[DVec3::from_array(a), DVec3::from_array(b)]));
    assert_eq!(tools.chosen, vec![second], "unchanged");
    tools.keep_found(&scene(&[DVec3::from_array(b), DVec3::from_array(a)]));
    assert!(tools.chosen.is_empty(), "another brush is there");
    assert!(tools.seen.is_empty());
    tools.chosen = vec![second];
    tools.seen.insert(second, vec![DVec3::from_array(b)]);
    tools.reshaped = vec![second];
    tools.keep_found(&scene(&[DVec3::from_array(a), DVec3::splat(32.0)]));
    assert_eq!(tools.chosen, vec![second], "reshaped by the last edit");
    assert_eq!(tools.seen.get(&second), Some(&vec![DVec3::splat(32.0)]));
    assert!(tools.reshaped.is_empty());
    tools.keep_found(&scene(&[DVec3::from_array(a)]));
    assert!(tools.chosen.is_empty(), "gone");
}

// No spec statement: P6-09: a move or measure keeps the plane it started on, whatever way
// the ray turns after
#[test]
fn a_drag_keeps_its_plane() {
    assert_eq!(facing(down_from(0.0, 0.0)), Axis::Z);
    assert_eq!(facing((Vec3::ZERO, Vec3::new(0.2, -0.9, 0.1))), Axis::Y);
    assert_eq!(facing((Vec3::ZERO, Vec3::new(-0.9, 0.2, 0.1))), Axis::X);
    // Started looking down; the pointer now runs nearly level, but the ground is kept.
    let level = (Vec3::new(0.0, 0.0, 100.0), Vec3::new(0.9, 0.0, -0.1));
    let readout = BrushTools::readout(
        Drag::Selection(Vec3::ZERO, Axis::Z),
        level,
        MapGrid::DEFAULT,
        Restrict::Free,
    );
    assert_eq!(
        readout,
        Some(Readout::Move {
            by: DVec3::new(896.0, 0.0, 0.0),
            at: DVec3::new(896.0, 0.0, 0.0)
        })
    );
    assert_eq!(
        meets(
            Axis::Z,
            (Vec3::new(0.0, 0.0, 100.0), Vec3::new(0.0, 0.0, 1.0)),
            Vec3::ZERO
        ),
        None
    );
}

// No spec statement: P6-09: dragging a corner shows its move so far and where it is
#[test]
fn a_corner_drag_shows_its_move() {
    let brush = (EntityIndex::new(0), BrushIndex::new(0));
    let readout = BrushTools::readout(
        Drag::Corner(brush, DVec3::splat(64.0)),
        down_from(90.0, 70.0),
        MapGrid::DEFAULT,
        Restrict::Free,
    );
    assert_eq!(
        readout,
        Some(Readout::Move {
            by: DVec3::new(32.0, 0.0, 0.0),
            at: DVec3::new(96.0, 64.0, 64.0)
        })
    );
    assert_eq!(
        BrushTools::readout(
            Drag::Ground(Vec3::ZERO),
            down_from(1.0, 1.0),
            MapGrid::DEFAULT,
            Restrict::Free
        ),
        None
    );
}

// No spec statement: P6-09, MAP-12.1: Align sets only the parts edited since the last one
#[test]
fn align_sets_only_what_was_edited() {
    let mut fields = AlignFields {
        rotate: 90.0,
        ..AlignFields::default()
    };
    assert_eq!(fields.change(), TextureChange::default());
    fields.edited.insert(AlignPart::Rotate);
    assert_eq!(
        fields.change(),
        TextureChange {
            rotate: Some(90.0),
            ..TextureChange::default()
        }
    );
    fields.edited.extend([AlignPart::Shift, AlignPart::Scale]);
    let all = fields.change();
    assert_eq!(
        (all.shift, all.scale, all.texture),
        (Some([0.0; 2]), Some([1.0; 2]), None)
    );
}

// No spec statement: P7-08: two clip points make a plane with a third along the view's
// axis, or up in 3D, as TrenchBroom's two-point clip; two points along that axis take the
// next axis instead, so the plane is never degenerate
#[test]
fn two_clip_points_never_make_a_degenerate_plane() {
    let flat = [[0.0, 0.0, 0.0], [64.0, 0.0, 0.0]];
    assert_eq!(
        third_clip_point(
            DVec3::from_array(flat[0]),
            DVec3::from_array(flat[1]),
            Axis::Z
        ),
        DVec3::new(64.0, 0.0, 1.0)
    );
    assert_eq!(
        third_clip_point(
            DVec3::from_array(flat[0]),
            DVec3::from_array(flat[1]),
            Axis::Y
        ),
        DVec3::new(64.0, 1.0, 0.0)
    );
    let stacked = [[0.0, 0.0, 0.0], [0.0, 0.0, 64.0]];
    assert_eq!(
        third_clip_point(
            DVec3::from_array(stacked[0]),
            DVec3::from_array(stacked[1]),
            Axis::Z
        ),
        DVec3::new(1.0, 0.0, 64.0),
        "x, the first axis they do not lie along"
    );
    let along_x = [[0.0, 0.0, 0.0], [64.0, 0.0, 0.0]];
    assert_eq!(
        third_clip_point(
            DVec3::from_array(along_x[0]),
            DVec3::from_array(along_x[1]),
            Axis::X
        ),
        DVec3::new(64.0, 1.0, 0.0)
    );
    let same = [[8.0; 3], [8.0; 3]];
    assert_eq!(
        third_clip_point(
            DVec3::from_array(same[0]),
            DVec3::from_array(same[1]),
            Axis::Z
        ),
        DVec3::new(8.0, 8.0, 9.0)
    );
}

// No spec statement: P7-08: choosing other brushes drops the clip points placed on the
// last, so Return never clips a brush by points on another
#[test]
fn a_new_choice_drops_the_clip_points() {
    let mut tools = BrushTools {
        clip_points: vec![DVec3::splat(0.0), DVec3::new(64.0, 0.0, 0.0)],
        ..BrushTools::default()
    };
    tools.choose(Vec::new(), &Scene::default());
    assert!(tools.clip_points.is_empty());
}
