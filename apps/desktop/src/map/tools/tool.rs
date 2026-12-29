// SPDX-License-Identifier: GPL-3.0-or-later

//! The tools of the map view's left button.

use crate::icons::Icon;
use crate::strings::Text;

/// The tool the map view's left button uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MapTool {
    /// Select, move and link entities.
    #[default]
    Select,
    /// Draw a box brush.
    Brush,
    /// Cut a brush by a plane.
    Clip,
    /// Move a brush's corners.
    Vertex,
    /// Move the selected brushes (P6-09).
    Move,
    /// Measure between two points (P6-09).
    Measure,
    /// Fill a box with a shape of brushes.
    Shape,
    /// Place points and make the convex brush around them (P7-08, TrenchBroom's complex
    /// shape tool).
    Hull,
}

impl MapTool {
    /// Every tool, in the toolbar's order.
    pub(super) const ALL: [Self; 8] = [
        Self::Select,
        Self::Brush,
        Self::Clip,
        Self::Vertex,
        Self::Move,
        Self::Measure,
        Self::Shape,
        Self::Hull,
    ];

    pub(super) const fn text(self) -> Text {
        match self {
            Self::Select => Text::MapToolSelect,
            Self::Brush => Text::MapToolBrush,
            Self::Clip => Text::MapToolClip,
            Self::Vertex => Text::MapToolVertex,
            Self::Move => Text::MapToolMove,
            Self::Measure => Text::MapToolMeasure,
            Self::Shape => Text::MapToolShape,
            Self::Hull => Text::MapToolHull,
        }
    }

    /// Its toolbar button's icon (P7-15).
    pub(super) const fn icon(self) -> Icon {
        match self {
            Self::Select => Icon::Select,
            Self::Brush => Icon::Brush,
            Self::Clip => Icon::Clip,
            Self::Vertex => Icon::Vertex,
            Self::Move => Icon::Move,
            Self::Measure => Icon::Measure,
            Self::Shape => Icon::Shape,
            Self::Hull => Icon::Hull,
        }
    }

    /// What the tool does, in its toolbar button's tooltip.
    pub(super) const fn tooltip(self) -> Text {
        match self {
            Self::Select => Text::MapSelectHint,
            Self::Brush => Text::MapBrushHint,
            Self::Clip => Text::MapClipHint,
            Self::Vertex => Text::MapVertexHint,
            Self::Move => Text::MapMoveHint,
            Self::Measure => Text::MapMeasureHint,
            Self::Shape => Text::MapShapeHint,
            Self::Hull => Text::MapHullHint,
        }
    }

    /// What to do with the tool, shown beside the toolbar.
    pub(super) const fn hint(self) -> Option<Text> {
        match self {
            Self::Select => None,
            Self::Brush => Some(Text::MapBrushHint),
            Self::Clip => Some(Text::MapClipHint),
            Self::Vertex => Some(Text::MapVertexHint),
            Self::Move => Some(Text::MapMoveHint),
            Self::Measure => Some(Text::MapMeasureHint),
            Self::Shape => Some(Text::MapShapeHint),
            Self::Hull => Some(Text::MapHullHint),
        }
    }
}
