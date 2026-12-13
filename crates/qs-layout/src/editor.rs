// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's layout and navigation commands (P4-32, UI-16): split panes, soft wrap and the
//! outline panel, which the layout keeps, and folding, go to line, go to symbol and the tab
//! switcher, which a window carries out once each is asked for; and the project search over
//! the multibuffer (P4-33, UI-17), `project_search::ToggleFocus` in Zed's keymap.
//!
//! The model is Zed's (`docs/configuring-zed.md` and the default keymap at
//! zed-industries/zed@415d310): `pane::SplitRight` and `pane::SplitDown`, `editor::Fold`,
//! `editor::UnfoldLines`, `editor::FoldAll`, `editor::UnfoldAll`, `editor::ToggleSoftWrap`,
//! `go_to_line::Toggle`, `outline::Toggle`, `outline_panel::ToggleFocus` and
//! `tab_switcher::Toggle`, each a command the palette lists and a key runs.

use qs_commands::{Command, NoParams, Outcome, Precondition, RegisterError, Registry};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::HasLayout;

/// The id of the command that folds the innermost region at the caret.
pub const FOLD: &str = "editor.fold";
/// The id of the command that unfolds the innermost folded region at the caret.
pub const UNFOLD: &str = "editor.unfold";
/// The id of the command that folds every region.
pub const FOLD_ALL: &str = "editor.fold_all";
/// The id of the command that unfolds every region.
pub const UNFOLD_ALL: &str = "editor.unfold_all";
/// The id of the command that turns soft wrap on or off.
pub const TOGGLE_SOFT_WRAP: &str = "editor.toggle_soft_wrap";
/// The id of the command that moves the caret to a line.
pub const GO_TO_LINE: &str = "editor.go_to_line";
/// The id of the command that opens the picker of the file's symbols.
pub const GO_TO_SYMBOL: &str = "editor.go_to_symbol";
/// The id of the command that shows or hides the outline panel.
pub const TOGGLE_OUTLINE: &str = "view.toggle_outline";

/// The id of the command that shows the game in the window's Game tab or in a window of its own.
pub const TOGGLE_EMBEDDED_GAME: &str = "view.toggle_embedded_game";
/// The id of the command that pops the game out of the Game tab into a window of its own.
pub const POP_OUT_GAME: &str = "view.pop_out_game";
/// The id of the command that puts a popped-out game back in the Game tab.
pub const POP_IN_GAME: &str = "view.pop_in_game";
/// The id of the command that makes the popped-out game's window full screen, or a window again.
pub const TOGGLE_GAME_FULL_SCREEN: &str = "view.toggle_game_full_screen";
/// The id of the command that opens the tab switcher.
pub const TAB_SWITCHER: &str = "view.tab_switcher";
/// The id of the command that opens the project search over the multibuffer (P4-33).
pub const PROJECT_SEARCH_VIEW: &str = "view.project_search";
/// The id of the command that opens the About window (P7-17).
pub const ABOUT: &str = "help.about";
/// The id of the command that opens the user guide in the browser (P7-17).
pub const USER_GUIDE: &str = "help.user_guide";
/// The id of the command that opens the page where an issue is reported (P7-17).
pub const REPORT_ISSUE: &str = "help.report_issue";
/// The id of the command that looks for a later release of the app (P4-19).
pub const CHECK_FOR_UPDATES: &str = "help.check_for_updates";
/// The id of the command that opens the user's settings file in the editor (P7-17).
pub const OPEN_SETTINGS: &str = "settings.open";
/// The id of the command that splits the editor into two panes side by side.
pub const SPLIT_RIGHT: &str = "view.split_right";
/// The id of the command that splits the editor into two panes, one above the other.
pub const SPLIT_DOWN: &str = "view.split_down";
/// The id of the command that closes the second pane.
pub const CLOSE_SPLIT: &str = "view.close_split";

/// How the editor area is split.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Split {
    /// One pane.
    #[default]
    None,
    /// Two panes side by side.
    Right,
    /// Two panes, one above the other.
    Down,
}

/// Whether long lines wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SoftWrap {
    /// Each line is one row.
    #[default]
    Off,
    /// Long lines wrap at the editor's width.
    Width,
}

/// Where the running game is shown (ENG-9, ENG-10, ADR-0028). The Game tab is the default, as
/// Unity, Roblox Studio and Godot play inside the editor (Justin, 2026-11-22).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GamePlace {
    /// In the preview host's own window, docked beside this one, in a process of its own.
    Window,
    /// In this window's Game tab, run in this process.
    #[default]
    Tab,
    /// Popped out of the Game tab into a window of its own, still run in this process (L-73),
    /// full screen when [`GameScreen`] says so.
    Popped,
}

impl GamePlace {
    /// Whether the game runs in this process: in the Game tab or popped out of it.
    #[must_use]
    pub const fn in_process(self) -> bool {
        match self {
            Self::Tab | Self::Popped => true,
            Self::Window => false,
        }
    }
}

/// How a popped-out game's window is shown (L-73).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GameScreen {
    /// A window of its own.
    #[default]
    Windowed,
    /// The whole screen.
    Full,
}

/// Whether the outline panel is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Outline {
    /// Hidden.
    #[default]
    Hidden,
    /// Shown at the editor's right.
    Shown,
}

/// A one-off action on the editor, carried out by the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditorRequest {
    /// Fold the innermost region at the caret.
    Fold,
    /// Unfold the innermost folded region at the caret.
    Unfold,
    /// Fold every region.
    FoldAll,
    /// Unfold every region.
    UnfoldAll,
    /// Move the caret to this line, from 1.
    GoToLine(u32),
    /// Ask for the line to go to.
    AskLine,
    /// Open the picker of the file's symbols.
    GoToSymbol,
    /// Open the tab switcher.
    TabSwitcher,
    /// Open the project search over the multibuffer (P4-33).
    ProjectSearch,
    /// Open the About window (P7-17).
    About,
    /// Open the user guide in the browser.
    UserGuide,
    /// Open the page where an issue is reported, in the browser.
    ReportIssue,
    /// Open the user's settings file in the editor.
    Settings,
    /// Look for a later release of the app, and say what was found (P4-19).
    CheckForUpdates,
}

/// Asks the window for `request`.
fn ask<C: HasLayout>(context: &mut C, request: EditorRequest) {
    let layout = context.layout_mut();
    layout.editor_request = Some(request);
    layout.editor_requests = layout.editor_requests.wrapping_add(1);
}

/// A command that asks the window for one editor action and takes no parameters.
trait Ask: Send + Sync + 'static {
    const ID: &'static str;
    const SUMMARY: &'static str;
    const REQUEST: EditorRequest;
    /// What the request needs, as the command it leads to: the project search waits for a
    /// project as `project.search` does (L-116).
    const PRECONDITIONS: &'static [Precondition] = &[];
}

/// The command of an [`Ask`].
struct Asking<A>(std::marker::PhantomData<A>);

impl<A: Ask, C: HasLayout + 'static> Command<C> for Asking<A> {
    const ID: &'static str = A::ID;
    const SUMMARY: &'static str = A::SUMMARY;
    const PRECONDITIONS: &'static [Precondition] = A::PRECONDITIONS;
    type Params = NoParams;
    type Output = ();
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<(), C>, !> {
        ask(context, A::REQUEST);
        Ok(Outcome::outside_history(()))
    }
}

/// Declares an [`Ask`] command.
macro_rules! asking {
    ($name:ident, $id:expr, $request:expr, $summary:expr $(, needs $needs:expr)?) => {
        #[doc = concat!("`", stringify!($name), "`.")]
        struct $name;

        impl Ask for $name {
            const ID: &'static str = $id;
            const SUMMARY: &'static str = $summary;
            const REQUEST: EditorRequest = $request;
            $(const PRECONDITIONS: &'static [Precondition] = $needs;)?
        }
    };
}

asking!(
    FoldCommand,
    FOLD,
    EditorRequest::Fold,
    "Folds the innermost block or block comment at the caret."
);
asking!(
    UnfoldCommand,
    UNFOLD,
    EditorRequest::Unfold,
    "Unfolds the innermost folded block or comment at the caret."
);
asking!(
    FoldAllCommand,
    FOLD_ALL,
    EditorRequest::FoldAll,
    "Folds every block and block comment of the open file, each down to its first and last \
     lines."
);
asking!(
    UnfoldAllCommand,
    UNFOLD_ALL,
    EditorRequest::UnfoldAll,
    "Unfolds every folded block and block comment of the open file, showing all of its \
     lines."
);
asking!(
    GoToSymbolCommand,
    GO_TO_SYMBOL,
    EditorRequest::GoToSymbol,
    "Opens a picker of the open file's symbols, to move the caret to one."
);
asking!(
    TabSwitcherCommand,
    TAB_SWITCHER,
    EditorRequest::TabSwitcher,
    "Opens the tab switcher: the open files, the one used most recently first."
);

asking!(
    ProjectSearchCommand,
    PROJECT_SEARCH_VIEW,
    EditorRequest::ProjectSearch,
    "Opens the project search: every match in the project's files as a multibuffer of \
     editable excerpts, to edit or replace in place.",
    needs & [Precondition::Project]
);

asking!(
    AboutCommand,
    ABOUT,
    EditorRequest::About,
    "Opens the About window: the app's name, version, copyright and license, and links to \
     its site and its source."
);
asking!(
    UserGuideCommand,
    USER_GUIDE,
    EditorRequest::UserGuide,
    "Opens the user guide on the website, in the browser."
);
asking!(
    ReportIssueCommand,
    REPORT_ISSUE,
    EditorRequest::ReportIssue,
    "Opens the page where an issue with the app is reported, in the browser."
);
asking!(
    CheckForUpdatesCommand,
    CHECK_FOR_UPDATES,
    EditorRequest::CheckForUpdates,
    "Looks for a later release of the app, with one request for the release feed, and says \
     what it found: the version, and how to update with what installed this one. Nothing is \
     downloaded or installed."
);
asking!(
    SettingsCommand,
    OPEN_SETTINGS,
    EditorRequest::Settings,
    "Opens the user's settings file in the editor, made with nothing set when there is none."
);

/// The parameters of `editor.go_to_line`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GoToLineParams {
    /// The line, from 1; the window asks for one when absent.
    #[serde(default)]
    pub line: Option<u32>,
}

/// `editor.go_to_line`.
struct GoToLine;

impl<C: HasLayout + 'static> Command<C> for GoToLine {
    const ID: &'static str = GO_TO_LINE;
    const SUMMARY: &'static str = "Moves the caret to a line of the open file, from 1; \
        without a line it asks for one.";
    type Params = GoToLineParams;
    type Output = ();
    type Error = !;

    fn run(&self, context: &mut C, params: GoToLineParams) -> Result<Outcome<(), C>, !> {
        let request = params
            .line
            .map_or(EditorRequest::AskLine, EditorRequest::GoToLine);
        ask(context, request);
        Ok(Outcome::outside_history(()))
    }
}

/// `editor.toggle_soft_wrap`.
struct ToggleSoftWrap;

impl<C: HasLayout + 'static> Command<C> for ToggleSoftWrap {
    const ID: &'static str = TOGGLE_SOFT_WRAP;
    const SUMMARY: &'static str =
        "Turns soft wrap on or off: long lines wrap at the editor's width.";
    type Params = NoParams;
    type Output = SoftWrap;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<SoftWrap, C>, !> {
        let layout = context.layout_mut();
        layout.soft_wrap = match layout.soft_wrap {
            SoftWrap::Off => SoftWrap::Width,
            SoftWrap::Width => SoftWrap::Off,
        };
        Ok(Outcome::outside_history(layout.soft_wrap))
    }
}

/// `view.toggle_outline`.
struct ToggleOutline;

impl<C: HasLayout + 'static> Command<C> for ToggleOutline {
    const ID: &'static str = TOGGLE_OUTLINE;
    const SUMMARY: &'static str = "Shows or hides the outline panel beside the editor: the \
        open file's symbols, the one the caret is in marked.";
    type Params = NoParams;
    type Output = Outline;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<Outline, C>, !> {
        let layout = context.layout_mut();
        layout.outline = match layout.outline {
            Outline::Hidden => Outline::Shown,
            Outline::Shown => Outline::Hidden,
        };
        Ok(Outcome::outside_history(layout.outline))
    }
}

/// `view.toggle_embedded_game`.
struct ToggleEmbeddedGame;

impl<C: HasLayout + 'static> Command<C> for ToggleEmbeddedGame {
    const ID: &'static str = TOGGLE_EMBEDDED_GAME;
    const SUMMARY: &'static str = "Shows the running game in the window's Game tab, run in the \
        editor's own process, or in the preview host's window beside it; a game that runs is \
        stopped, and the next Play starts it in the place chosen.";
    type Params = NoParams;
    type Output = GamePlace;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<GamePlace, C>, !> {
        let layout = context.layout_mut();
        layout.game_place = match layout.game_place {
            GamePlace::Window => GamePlace::Tab,
            GamePlace::Tab | GamePlace::Popped => GamePlace::Window,
        };
        layout.game_screen = GameScreen::Windowed;
        Ok(Outcome::outside_history(layout.game_place))
    }
}

/// `view.pop_out_game` (L-73).
struct PopOutGame;

impl<C: HasLayout + 'static> Command<C> for PopOutGame {
    const ID: &'static str = POP_OUT_GAME;
    const SUMMARY: &'static str = "Pops the game out of the Game tab into a window of its own, \
        still run in the editor's process, so it keeps running; closing the window puts it back. \
        A game in the preview host's own window stays there.";
    type Params = NoParams;
    type Output = GamePlace;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<GamePlace, C>, !> {
        let layout = context.layout_mut();
        // The docked host's game is not this process's to pop out; it is left running. One the
        // layout docks there, but which plays in the Game tab, pops out (L-167).
        if layout.game_place_played() == GamePlace::Tab {
            layout.pop_out_game();
        }
        Ok(Outcome::outside_history(layout.game_place))
    }
}

/// `view.pop_in_game` (L-73).
struct PopInGame;

impl<C: HasLayout + 'static> Command<C> for PopInGame {
    const ID: &'static str = POP_IN_GAME;
    const SUMMARY: &'static str =
        "Puts a popped-out game back in the Game tab, where it keeps running.";
    type Params = NoParams;
    type Output = GamePlace;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<GamePlace, C>, !> {
        let layout = context.layout_mut();
        layout.pop_in_game();
        layout.game_screen = GameScreen::Windowed;
        Ok(Outcome::outside_history(layout.game_place))
    }
}

/// `view.toggle_game_full_screen` (L-73).
struct ToggleGameFullScreen;

impl<C: HasLayout + 'static> Command<C> for ToggleGameFullScreen {
    const ID: &'static str = TOGGLE_GAME_FULL_SCREEN;
    const SUMMARY: &'static str = "Shows the game full screen, popping it out of the Game tab \
        first, or its popped-out window as a window again. A game in the preview host's own \
        window is left as it is.";
    type Params = NoParams;
    type Output = GameScreen;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<GameScreen, C>, !> {
        let layout = context.layout_mut();
        match (layout.game_place_played(), layout.game_screen) {
            // The docked host's game is not this process's to show; it is left running.
            (GamePlace::Window, _) => {}
            (GamePlace::Popped, GameScreen::Full) => layout.game_screen = GameScreen::Windowed,
            (GamePlace::Tab | GamePlace::Popped, GameScreen::Windowed) => {
                layout.pop_out_game();
                layout.game_screen = GameScreen::Full;
            }
            (GamePlace::Tab, GameScreen::Full) => layout.pop_out_game(),
        }
        Ok(Outcome::outside_history(layout.game_screen))
    }
}

/// A command that sets how the editor area is split.
trait SplitTo: Send + Sync + 'static {
    const ID: &'static str;
    const SUMMARY: &'static str;
    const SPLIT: Split;
}

/// The command of a [`SplitTo`].
struct Splitting<S>(std::marker::PhantomData<S>);

impl<S: SplitTo, C: HasLayout + 'static> Command<C> for Splitting<S> {
    const ID: &'static str = S::ID;
    const SUMMARY: &'static str = S::SUMMARY;
    type Params = NoParams;
    type Output = Split;
    type Error = !;

    fn run(&self, context: &mut C, _: NoParams) -> Result<Outcome<Split, C>, !> {
        context.layout_mut().split = S::SPLIT;
        Ok(Outcome::outside_history(S::SPLIT))
    }
}

/// `view.split_right`.
struct Right;

impl SplitTo for Right {
    const ID: &'static str = SPLIT_RIGHT;
    const SUMMARY: &'static str =
        "Splits the editor into two panes side by side, the second showing the open file.";
    const SPLIT: Split = Split::Right;
}

/// `view.split_down`.
struct Down;

impl SplitTo for Down {
    const ID: &'static str = SPLIT_DOWN;
    const SUMMARY: &'static str =
        "Splits the editor into two panes, one above the other, the second showing the open file.";
    const SPLIT: Split = Split::Down;
}

/// `view.close_split`.
struct Close;

impl SplitTo for Close {
    const ID: &'static str = CLOSE_SPLIT;
    const SUMMARY: &'static str = "Closes the editor's second pane.";
    const SPLIT: Split = Split::None;
}

/// Registers the editor's layout and navigation commands.
pub(crate) fn register<C: HasLayout + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(Asking::<FoldCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<UnfoldCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<FoldAllCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<UnfoldAllCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<GoToSymbolCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<TabSwitcherCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<ProjectSearchCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<AboutCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<UserGuideCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<ReportIssueCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<CheckForUpdatesCommand>(std::marker::PhantomData))?;
    registry.register(Asking::<SettingsCommand>(std::marker::PhantomData))?;
    registry.register(GoToLine)?;
    registry.register(ToggleSoftWrap)?;
    registry.register(ToggleOutline)?;
    registry.register(ToggleEmbeddedGame)?;
    registry.register(PopOutGame)?;
    registry.register(PopInGame)?;
    registry.register(ToggleGameFullScreen)?;
    registry.register(Splitting::<Right>(std::marker::PhantomData))?;
    registry.register(Splitting::<Down>(std::marker::PhantomData))?;
    registry.register(Splitting::<Close>(std::marker::PhantomData))
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use qs_commands::{Registry, Session};
    use serde_json::json;

    use super::{EditorRequest, Outline, SoftWrap, Split};
    use crate::{Layout, register};

    fn session() -> Session<Layout> {
        Session::new(Layout::default(), registry())
    }

    fn registry() -> Registry<Layout> {
        let mut registry = Registry::new();
        register(&mut registry).unwrap();
        registry
    }

    // No spec statement: P4-32: each one-off editor command asks the window once, the count
    // telling two asks for the same action apart
    #[test]
    fn the_editor_commands_ask_the_window() {
        let mut s = session();
        for (id, request) in [
            (super::FOLD, EditorRequest::Fold),
            (super::UNFOLD, EditorRequest::Unfold),
            (super::FOLD_ALL, EditorRequest::FoldAll),
            (super::UNFOLD_ALL, EditorRequest::UnfoldAll),
            (super::GO_TO_SYMBOL, EditorRequest::GoToSymbol),
            (super::TAB_SWITCHER, EditorRequest::TabSwitcher),
            (super::ABOUT, EditorRequest::About),
            (super::USER_GUIDE, EditorRequest::UserGuide),
            (super::REPORT_ISSUE, EditorRequest::ReportIssue),
            (super::CHECK_FOR_UPDATES, EditorRequest::CheckForUpdates),
            (super::OPEN_SETTINGS, EditorRequest::Settings),
        ] {
            let before = s.context().editor_requests;
            s.execute(id, json!({})).unwrap();
            assert_eq!(s.context().editor_request, Some(request), "{id}");
            assert_eq!(s.context().editor_requests, before.wrapping_add(1));
        }
        // L-116: the project search waits for a project, as `project.search` does; the
        // layout alone never has one, so the window is not asked.
        let before = s.context().editor_request;
        assert!(matches!(
            s.execute(super::PROJECT_SEARCH_VIEW, json!({})),
            Err(qs_commands::CommandError::PreconditionUnmet {
                precondition: qs_commands::Precondition::Project,
                ..
            })
        ));
        assert_eq!(s.context().editor_request, before);
        s.execute(super::GO_TO_LINE, json!({ "line": 12 })).unwrap();
        assert_eq!(
            s.context().editor_request,
            Some(EditorRequest::GoToLine(12))
        );
        s.execute(super::GO_TO_LINE, json!({})).unwrap();
        assert_eq!(s.context().editor_request, Some(EditorRequest::AskLine));
        assert!(s.execute(super::GO_TO_LINE, json!({ "line": -1 })).is_err());
        assert_eq!(s.undo_depth(), 0, "none is an edit");
    }

    // No spec statement: P4-32: soft wrap, the outline and the split are layout state, written
    // to the layout file; the asks are not
    #[test]
    fn wrap_outline_and_split_are_kept_in_the_layout() {
        let mut s = session();
        assert_eq!(
            s.execute(super::TOGGLE_SOFT_WRAP, json!({})).unwrap(),
            json!("width")
        );
        assert_eq!(s.context().soft_wrap, SoftWrap::Width);
        s.execute(super::TOGGLE_OUTLINE, json!({})).unwrap();
        assert_eq!(s.context().outline, Outline::Shown);
        s.execute(super::SPLIT_DOWN, json!({})).unwrap();
        assert_eq!(s.context().split, Split::Down);
        s.execute(super::SPLIT_RIGHT, json!({})).unwrap();
        assert_eq!(s.context().split, Split::Right);
        s.execute(super::FOLD, json!({})).unwrap();
        let written = s.context().as_written();
        assert_eq!(written.editor_request, None);
        let text = toml::to_string(&written).unwrap();
        let back: Layout = toml::from_str(&text).unwrap();
        assert_eq!(back, written);
        assert!(text.contains("split = \"right\""), "{text}");
        s.execute(super::CLOSE_SPLIT, json!({})).unwrap();
        assert_eq!(s.context().split, Split::None);
        s.execute(super::TOGGLE_SOFT_WRAP, json!({})).unwrap();
        s.execute(super::TOGGLE_OUTLINE, json!({})).unwrap();
        assert_eq!(s.context().soft_wrap, SoftWrap::Off);
        assert_eq!(s.context().outline, Outline::Hidden);
    }

    // No spec statement: ENG-10, ADR-0028: where the game is shown is layout state, the Game
    // tab at first (Justin, 2026-11-22), written to the layout file
    #[test]
    fn the_game_is_shown_in_the_tab_until_its_window_is_chosen() {
        let mut s = session();
        assert_eq!(s.context().game_place, super::GamePlace::Tab);
        assert_eq!(
            s.execute(super::TOGGLE_EMBEDDED_GAME, json!({})).unwrap(),
            json!("window")
        );
        assert_eq!(s.context().game_place, super::GamePlace::Window);
        let text = toml::to_string(&s.context().as_written()).unwrap();
        assert!(text.contains("game_place = \"window\""), "{text}");
        let back: Layout = toml::from_str(&text).unwrap();
        assert_eq!(back.game_place, super::GamePlace::Window);
        assert_eq!(
            s.execute(super::TOGGLE_EMBEDDED_GAME, json!({})).unwrap(),
            json!("tab")
        );
        assert_eq!(s.undo_depth(), 0, "none is an edit");
    }

    // No spec statement: L-73: the game pops out of the Game tab into a window of its own and
    // back, and goes full screen, popping out first; each changes where the layout shows the
    // game and nothing else, and is kept with the layout; a game in the preview host's own
    // window is left there
    #[test]
    fn the_game_pops_out_goes_full_screen_and_comes_back() {
        use super::{GamePlace, GameScreen};
        let mut s = session();
        let before = *s.context();
        let mut step = |id: &str, place: GamePlace, screen: GameScreen| {
            s.execute(id, json!({})).unwrap();
            let after = *s.context();
            assert_eq!(
                (after.game_place, after.game_screen),
                (place, screen),
                "{id}"
            );
            assert_eq!(
                Layout {
                    game_place: before.game_place,
                    game_screen: before.game_screen,
                    ..after
                },
                before,
                "{id} changed nothing else"
            );
            after
        };
        step(super::POP_OUT_GAME, GamePlace::Popped, GameScreen::Windowed);
        step(
            super::TOGGLE_GAME_FULL_SCREEN,
            GamePlace::Popped,
            GameScreen::Full,
        );
        let full = step(
            super::TOGGLE_GAME_FULL_SCREEN,
            GamePlace::Popped,
            GameScreen::Windowed,
        );
        let text = toml::to_string(&full.as_written()).unwrap();
        assert!(text.contains("game_place = \"popped\""), "{text}");
        step(
            super::TOGGLE_GAME_FULL_SCREEN,
            GamePlace::Popped,
            GameScreen::Full,
        );
        step(super::POP_IN_GAME, GamePlace::Tab, GameScreen::Windowed);
        // Full screen from the tab pops the game out first.
        step(
            super::TOGGLE_GAME_FULL_SCREEN,
            GamePlace::Popped,
            GameScreen::Full,
        );
        step(
            super::TOGGLE_EMBEDDED_GAME,
            GamePlace::Window,
            GameScreen::Windowed,
        );
        // The docked host's game stays where it is.
        step(super::POP_OUT_GAME, GamePlace::Window, GameScreen::Windowed);
        step(
            super::TOGGLE_GAME_FULL_SCREEN,
            GamePlace::Window,
            GameScreen::Windowed,
        );
        step(super::POP_IN_GAME, GamePlace::Window, GameScreen::Windowed);
        assert_eq!(s.undo_depth(), 0, "none is an edit");
    }

    // No spec statement: L-167, L-144: with Stage Manager on, a game the layout docks in the
    // preview host's window plays in the Game tab, so Pop Out and full screen act on it there,
    // and Pop In puts it back in the host's window the layout keeps
    #[test]
    fn with_stage_manager_the_game_in_the_tab_pops_out() {
        use crate::{GamePlace, GameScreen, Layout, StageManager};
        let staged = Layout {
            game_place: GamePlace::Window,
            stage_manager: StageManager::On,
            ..Layout::default()
        };
        let mut s = Session::new(staged, registry());
        assert_eq!(s.context().game_place_played(), GamePlace::Tab);
        s.execute(super::POP_OUT_GAME, json!({})).unwrap();
        assert_eq!(s.context().game_place, GamePlace::Popped);
        s.execute(super::POP_IN_GAME, json!({})).unwrap();
        // Back where the layout had it: the host's window, still played in the tab.
        assert_eq!(
            (s.context().game_place, s.context().game_place_played()),
            (GamePlace::Window, GamePlace::Tab)
        );
        s.execute(super::TOGGLE_GAME_FULL_SCREEN, json!({}))
            .unwrap();
        assert_eq!(s.context().game_home, GamePlace::Window);
        assert_eq!(
            s.context().as_written().stage_manager,
            StageManager::Off,
            "read from the system, not the file"
        );
        let written = toml::to_string(&s.context().as_written()).unwrap();
        let back: Layout = toml::from_str(&written).unwrap();
        assert_eq!(back.game_home, GamePlace::Window, "kept with the layout");
        assert_eq!(
            (s.context().game_place, s.context().game_screen),
            (GamePlace::Popped, GameScreen::Full)
        );
        let off = Layout {
            stage_manager: StageManager::Off,
            game_place: GamePlace::Window,
            ..Layout::default()
        };
        let mut s = Session::new(off, registry());
        s.execute(super::POP_OUT_GAME, json!({})).unwrap();
        assert_eq!(
            s.context().game_place,
            GamePlace::Window,
            "the host's own window"
        );
    }

    // No spec statement: ADR-0028, L-73: the game runs in this process in the tab and popped
    // out, in the preview host's process in its window
    #[test]
    fn the_tab_and_the_popped_window_are_this_process() {
        assert!(super::GamePlace::Tab.in_process());
        assert!(super::GamePlace::Popped.in_process());
        assert!(!super::GamePlace::Window.in_process());
    }
}
