// SPDX-License-Identifier: GPL-3.0-or-later

//! The docks at the sides and the bottom: their sizes, and the layout kept between runs.

use std::path::PathBuf;

use eframe::egui::{self, Ui, accesskit};
use qs_layout::{
    Focus, Layout, Panel, RESIZE_PANEL, ResizePanelParams, TOGGLE_PANEL, TogglePanelParams, Zoom,
    ZoomParams,
};

use super::Shell;
use super::area::{Area, CentreTab, FocusNow, PointerHeld, ZoomStep, name_area};
use super::error::ShellError;
use crate::features::{Dock, FeatureAction, MapShown, panel_command};
use crate::strings::Text;
use crate::theme::Token;

/// How far a panel's size moves before it counts as changed, in points: egui lays a panel out on
/// whole pixels, so a smaller step is not a drag.
const SIZE_STEP: f32 = 0.5;

/// The size a drag of a panel's edge gave it: its size this frame, when the pointer is held
/// and the size has moved half a point or more since the last frame. A size that changes
/// without a drag, or the first frame's, is not one.
pub(crate) fn dragged_size(
    previous: Option<f32>,
    now: Option<f32>,
    pointer: PointerHeld,
) -> Option<f32> {
    let (previous, now) = (previous?, now?);
    (pointer == PointerHeld::Down && (now - previous).abs() >= SIZE_STEP).then_some(now)
}

/// Whether `layout`, a panel's size in the layout, was set by a command rather than by a drag of
/// the panel's edge, and so is drawn this frame: egui drew the panel at `drawn` last frame, the
/// two differ by half a point or more, and no pointer button is held, as one is during a drag.
pub(crate) fn commanded_size(drawn: Option<f32>, layout: f32, pointer: PointerHeld) -> bool {
    pointer == PointerHeld::Up && drawn.is_some_and(|drawn| (drawn - layout).abs() >= SIZE_STEP)
}

/// The most of the window's width a side panel takes when the interface is zoomed in.
const SIDE_PANEL_SHARE: f32 = 0.3;

/// The most of the window's height the bottom panel takes when the interface is zoomed in.
const BOTTOM_PANEL_SHARE: f32 = 0.45;

/// The layout as the window last drew it and wrote it to its file.
#[derive(Debug)]
pub(super) struct KeptLayout {
    /// Where the layout is kept between runs; `None` writes nothing.
    file: Option<PathBuf>,
    /// The layout last written to `file`.
    saved: Layout,
    /// The zoom factor the last frame drew at.
    zoom: f32,
    /// The count of focus commands the shell has applied (`Layout::focus_requests`): the
    /// layout's when the window opens, so the keyboard moves only when a focus command runs.
    focus_applied: u64,
}

impl KeptLayout {
    /// `layout` as it was read from `file`.
    pub(super) const fn new(layout: Layout, file: Option<PathBuf>) -> Self {
        Self {
            file,
            saved: layout,
            zoom: Zoom::ACTUAL.get(),
            focus_applied: layout.focus_requests,
        }
    }
}

/// How large a panel is drawn this frame.
#[derive(Clone, Copy, Debug)]
struct PanelSize {
    /// The size it opens at.
    target: f32,
    /// The most it may take of the window.
    limit: f32,
    /// Whether a command set the size since the last frame, so it is drawn at it: egui keeps
    /// the size it last drew and reads `default_size` only the first time.
    commanded: bool,
}

/// A panel's place in [`Shell::drawn`].
const fn slot(panel: Panel) -> usize {
    match panel {
        Panel::Left => 0,
        Panel::Right => 1,
        Panel::Bottom => 2,
    }
}

impl Shell {
    /// Zooms the interface one step `step`, through `view.zoom` (P7-12).
    pub fn zoom(&mut self, step: ZoomStep) {
        let zoom = self.layout().zoom;
        let zoom = match step {
            ZoomStep::In => zoom.zoomed_in(),
            ZoomStep::Out => zoom.zoomed_out(),
            ZoomStep::Actual => Zoom::ACTUAL,
        };
        let _: Option<Zoom> = self.run(qs_layout::ZOOM, &ZoomParams { zoom });
    }

    /// Draws at the layout's zoom: one set by a command is applied, and one egui's keys set
    /// (Cmd+Plus, Cmd+Minus, Cmd+0) is held to the range and kept through `view.zoom`.
    pub(super) fn follow_zoom(&mut self, ctx: &egui::Context) {
        let drawn = ctx.zoom_factor();
        let asked = self.layout().zoom;
        if (drawn - self.kept.zoom).abs() > f32::EPSILON {
            let zoom = Zoom::new(drawn);
            let _: Option<Zoom> = self.run(qs_layout::ZOOM, &ZoomParams { zoom });
            ctx.set_zoom_factor(zoom.get());
            self.kept.zoom = zoom.get();
        } else if (asked.get() - drawn).abs() > f32::EPSILON {
            ctx.set_zoom_factor(asked.get());
            self.kept.zoom = asked.get();
        }
    }

    /// Shows or hides `panel`, through its command.
    ///
    /// # Errors
    ///
    /// [`ShellError`] when the command fails.
    pub fn toggle(&mut self, panel: Panel) -> Result<(), ShellError> {
        let params = serde_json::to_value(TogglePanelParams { panel })?;
        self.session.execute(TOGGLE_PANEL, params)?;
        Ok(())
    }

    /// Sets `panel`'s size, through its command, when it differs by half a point or more.
    ///
    /// # Errors
    ///
    /// [`ShellError`] when the command refuses the size.
    pub fn resize(&mut self, panel: Panel, size: f32) -> Result<(), ShellError> {
        if (self.layout().panel(panel).size - size).abs() < SIZE_STEP {
            return Ok(());
        }
        let params = serde_json::to_value(ResizePanelParams { panel, size })?;
        self.session.execute(RESIZE_PANEL, params)?;
        Ok(())
    }

    /// Writes the layout when it has changed since it was last written, and no drag is under
    /// way.
    pub(crate) fn save_if_changed(&mut self, pointer: PointerHeld) {
        let layout = self.layout().as_written();
        if pointer == PointerHeld::Down || layout == self.kept.saved {
            return;
        }
        self.kept.saved = layout;
        if let Some(path) = &self.kept.file
            && let Err(error) = layout.write(path)
        {
            tracing::warn!(%error, "layout not saved");
        }
    }

    /// The area a focus command named since the last frame, if one ran (QA-9): the command
    /// is counted, not compared, so naming the panel the keyboard left by a click still
    /// moves the keyboard back.
    pub(super) fn pending_focus(&mut self) -> Option<Focus> {
        let layout = *self.layout();
        if self.kept.focus_applied == layout.focus_requests {
            return None;
        }
        self.kept.focus_applied = layout.focus_requests;
        Some(layout.focus)
    }

    /// Draws `panel`, giving it the keyboard when `focus`: its first heading, or the bottom
    /// panel's selected tab, takes it.
    pub(super) fn panel(&mut self, ui: &mut Ui, panel: Panel, focus: FocusNow) {
        let visible = self.layout().panel(panel).visible;
        let size = self.panel_size(ui, panel);
        let theme = &self.theme;
        let builder = match panel {
            Panel::Left => egui::Panel::left(Area::Panel(panel)),
            Panel::Right => egui::Panel::right(Area::Panel(panel)),
            Panel::Bottom => egui::Panel::bottom(Area::Panel(panel)),
        };
        // `exact_size` pins the size range to one point, so it comes after `min_size`, which
        // would widen it again.
        let builder = builder
            .resizable(true)
            .min_size(qs_layout::MIN_PANEL_SIZE)
            .max_size(size.limit);
        let builder = if size.commanded {
            builder.exact_size(size.target)
        } else {
            builder.default_size(size.target)
        };
        let frame = egui::Frame::NONE
            .fill(theme.color(Token::SurfacePanel))
            .inner_margin(theme.space(1))
            .stroke(egui::Stroke::new(1.0, theme.color(Token::Border)));
        let mut actions = Vec::new();
        let mut expanded = visible;
        let shown = builder
            .frame(frame)
            .show_collapsible(ui, &mut expanded, |ui| {
                actions = self.panel_contents(ui, panel, focus);
            });
        let drawn = shown.filter(|_| expanded).map(|shown| {
            let drawn = shown.response.rect.size();
            match panel {
                Panel::Left | Panel::Right => drawn.x,
                Panel::Bottom => drawn.y,
            }
        });
        for action in actions {
            self.apply(action, ui.ctx());
        }
        // A panel dragged shut is hidden through its command too.
        if expanded != visible
            && let Err(error) = self.toggle(panel)
        {
            tracing::warn!(%error, "panel toggle failed");
        }
        self.follow_drag(ui, panel, drawn);
    }

    /// How large `panel` is drawn: the layout's size. With the interface zoomed past 100%
    /// (P7-12) a panel takes no more than its share of the window, so the centre keeps its
    /// room; the layout keeps the size asked for, drawn again at 100%, where nothing caps it.
    fn panel_size(&self, ui: &Ui, panel: Panel) -> PanelSize {
        let window = ui.ctx().content_rect().size();
        let limit = if ui.ctx().zoom_factor() > Zoom::ACTUAL.get() {
            match panel {
                Panel::Left | Panel::Right => window.x * SIDE_PANEL_SHARE,
                Panel::Bottom => window.y * BOTTOM_PANEL_SHARE,
            }
            .max(qs_layout::MIN_PANEL_SIZE)
        } else {
            f32::INFINITY
        };
        let target = self.layout().panel(panel).size.min(limit);
        let drawn = self.drawn.get(slot(panel)).copied().flatten();
        PanelSize {
            target,
            limit,
            commanded: commanded_size(drawn, target, PointerHeld::now(ui)),
        }
    }

    /// Draws what `panel` shows inside its frame; what a click in it asked for.
    fn panel_contents(&mut self, ui: &mut Ui, panel: Panel, focus: FocusNow) -> Vec<FeatureAction> {
        let name = match panel {
            Panel::Left => Text::LeftPanel,
            Panel::Right => Text::RightPanel,
            Panel::Bottom => Text::BottomPanel,
        };
        name_area(ui, accesskit::Role::Pane, name);
        let unmet = self
            .layout()
            .docks
            .shown(panel)
            .and_then(panel_command)
            .and_then(|id| self.unmet_precondition(id));
        let dock = Dock {
            workspace: self.session.context(),
            scope: &mut self.symbol_scope,
            map_shown: if self.centre_tab == CentreTab::Map {
                MapShown::Shown
            } else {
                MapShown::Hidden
            },
            unmet,
        };
        let (features, theme) = (&mut self.features, &self.theme);
        match panel {
            // The right panel's sections run as long and as wide as their contents, so it
            // scrolls when they pass its edges, as they do with large text (P7-12), rather
            // than pushing past the panel. The left panel's lists scroll in their own shares
            // of it.
            Panel::Right => {
                egui::ScrollArea::both()
                    .id_salt(Area::Panel(panel))
                    .auto_shrink([false, false])
                    .show(ui, |ui| features.region_ui(ui, theme, panel, dock, focus))
                    .inner
            }
            // Contents wider or taller than the panel, a long name in the outline, are cut at
            // its edge: laid out in a child of exactly the panel's room, so egui never stores
            // them as the panel's size, which grew the panel on one frame and set it back on
            // the next.
            Panel::Left | Panel::Bottom => {
                let room = ui.available_rect_before_wrap();
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(room));
                inside.shrink_clip_rect(room);
                let asked = features.region_ui(&mut inside, theme, panel, dock, focus);
                ui.advance_cursor_after_rect(room);
                asked
            }
        }
    }

    /// Gives the layout the size a drag of the edge of `panel` gave it. A size that changes
    /// while the pointer is held is such a drag; one that follows the panel's contents is not.
    /// `drawn` is the panel's outer size as drawn this frame, which follows a drag as it
    /// happens; a hidden panel has none and keeps the size it was last drawn at.
    fn follow_drag(&mut self, ui: &Ui, panel: Panel, drawn: Option<f32>) {
        let mut before = None;
        if let Some(kept) = self.drawn.get_mut(slot(panel)) {
            before = *kept;
            *kept = drawn.or(before);
        }
        if let Some(size) = dragged_size(before, drawn, PointerHeld::now(ui))
            && let Err(error) = self.resize(panel, size)
        {
            tracing::debug!(%error, "panel resize refused");
        }
    }
}
