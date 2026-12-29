// SPDX-License-Identifier: GPL-3.0-or-later

//! The parts of the window by name: the id egui knows each by, the tabs of the centre, and whether
//! a part takes the keyboard.

use eframe::egui::{Ui, accesskit};
use qs_layout::{Focus, Panel};

use crate::strings::Text;

/// The areas of the window, each egui's id for it. One enum, so no two share an id: a
/// field-less enum hashes only its variant's place, so two enums' first variants would.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Area {
    Toolbar,
    /// The window a game popped out of the Game tab is drawn in (L-73).
    PoppedGame,
    /// The notice below the toolbar while a reload waits (P3-10).
    ResetNotice,
    StatusBar,
    /// The command line above the status bar, and its field (UI-23).
    CommandLine,
    CommandLineField,
    Panel(Panel),
    Palette,
    Finder,
    Editor,
    Section(Text),
    /// The go to symbol picker and the tab switcher (P4-32).
    Picker,
    /// The outline panel beside the editor.
    Outline,
    /// The editor's second pane.
    SecondPane,
    /// The Map tab, when it scrolls (P7-12).
    MapTab,
}

/// Where the app's menu is (P3-44).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MenuPlace {
    /// The system's menu bar: macOS's, and the window's tests, which draw no menu.
    #[default]
    Native,
    /// The toolbar, on the systems with no menu bar of their own: Windows and Linux.
    InWindow,
}

/// The tab shown in the centre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CentreTab {
    /// The code editor.
    #[default]
    Editor,
    /// The game.
    Game,
    /// The map view.
    Map,
    /// The multibuffer: the project search, a name's references or the problems (P4-33).
    Search,
}

/// Which way a zoom item moves the interface's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomStep {
    /// One step larger.
    In,
    /// One step smaller.
    Out,
    /// Back to 100 percent.
    Actual,
}

/// Whether a pointer button is held, as one is during a drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointerHeld {
    /// A button is down.
    Down,
    /// None is.
    Up,
}

impl PointerHeld {
    /// Whether one is held in this frame.
    pub(crate) fn now(ui: &Ui) -> Self {
        if ui.input(|input| input.pointer.any_down()) {
            Self::Down
        } else {
            Self::Up
        }
    }
}

/// Whether an area takes the keyboard focus this frame, as a focus request asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusNow {
    /// It takes it.
    Take,
    /// It leaves it where it is.
    Leave,
}

impl FocusNow {
    /// `area`'s, for the focus request `pending`.
    pub(super) fn of(pending: Option<Focus>, area: Focus) -> Self {
        if pending == Some(area) {
            Self::Take
        } else {
            Self::Leave
        }
    }
}

/// The editor's area, whose egui id is the editor view's.
pub(crate) const EDITOR_AREA: Area = Area::Editor;

/// Names the area `ui` draws for a screen reader (QA-9): its node, egui's generic container,
/// gets `role` and `name`.
pub(crate) fn name_area(ui: &Ui, role: accesskit::Role, name: Text) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(role);
        node.set_label(name.get());
    });
}
