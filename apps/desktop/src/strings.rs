// SPDX-License-Identifier: GPL-3.0-or-later

//! Every string the app shows (CONV-16): the UI code names a [`Text`], never a literal, so the
//! wording is reviewed in one place and can be translated later. A test fails on a string
//! literal in the UI modules.

use qs_commands::Precondition;
use qs_commands::params::FieldKind;
use qs_map_edit::textures::{WadFound, WadState};
use qs_map_edit::uv::FaceRef;
use qs_map_edit::{BrushIndex, EntityIndex, QuickFix};
use qs_map_edit::{HunkSide, MapHunk};
use qs_sim::Callback;
use qs_templates::Template;
use qs_units::{DVec3, Vec3};
use qs_workbench::map::logic::{FireEnd, Fired, FiredEvent, MapFired};
use qs_workbench::{GameMode, GameOptions, Severity};

/// One string the app shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Text {
    /// The app's name, in the title bar and the macOS app menu (ADR-0006).
    AppName,
    /// The toolbar's Play button.
    Play,
    /// The toolbar's Pause button.
    Pause,
    /// The toolbar's Step button.
    Step,
    /// The toolbar's Restart map button.
    RestartMap,
    /// The preview host's name in the toolbar.
    PreviewHost,
    /// Where the preview host's window is.
    PreviewDocked,
    /// Where the game's window is when its host cannot place it (Wayland).
    PreviewOwnWindow,
    /// What the Symbols panel's file switch does.
    SymbolsOfFileHelp,
    /// What the Symbols panel's project switch does.
    SymbolsOfProjectHelp,
    /// What a layer's setting icon does.
    MapLayerSettingHelp,
    /// The game runs in this window's Game tab.
    PreviewInTab,
    /// The toolbar while the game is popped out of the Game tab (L-73).
    PreviewPoppedOut,
    /// The toolbar while no game runs and the layout pops the next one out (L-73).
    PreviewPopsOut,
    /// The toolbar's button that pops the game out of the Game tab.
    PopOut,
    /// The toolbar's button that puts a popped-out game back in the Game tab.
    PopIn,
    /// What Pop Out and Pop In do.
    PopOutHint,
    /// The toolbar's button that shows the game full screen.
    FullScreen,
    /// What Full Screen does.
    FullScreenHint,
    /// The toolbar's play options, beside Play (L-86).
    PlayOptions,
    /// What the play options choose.
    PlayOptionsHint,
    /// How many players play on this computer.
    LocalPlayers,
    /// Where the other players play.
    LocalPlayersNote,
    /// How many bots play.
    Bots,
    /// No bots.
    BotsNone,
    /// What the bots play.
    BotsNote,
    /// How well the bots play.
    BotSkill,
    /// The bots play at the game's skill.
    BotSkillGame,
    /// The Game tab while the game is popped out.
    GamePoppedOut,
    /// The popped-out game's window title.
    PoppedGameTitle,
    /// The command search box's hint.
    SearchCommands,
    /// Why a thread could not be run again: it is gone.
    AgentNoThread,
    /// The agent panel's toggle that opens each file the agent works on (P4-31).
    AgentFollow,
    /// The agent panel's button that lists the threads kept.
    AgentHistory,
    /// The hint in the thread history's search box.
    AgentHistorySearch,
    /// The thread history's button back to the threads.
    AgentHistoryBack,
    /// The thread history with no thread kept.
    AgentNoHistory,
    /// Before a reopened thread's checkpoint number.
    AgentCheckpoint,
    /// The heading over a thread's compaction summaries.
    AgentSummaries,
    /// The button that edits an earlier message of a thread.
    AgentEdit,
    /// The button that runs a thread again from an edited message.
    AgentRunAgain,
    /// The button that queues a message for a running thread's next turn.
    AgentQueue,
    /// The hint in a running thread's message box.
    AgentQueueHint,
    /// The button that gives the running game's frame as context.
    AgentScreenshot,
    /// A thread's line for an image given as context.
    AgentImage,
    /// The editor's context menu over a selection: asks the agent what the code does (P4-14).
    ExplainMenu,
    /// What the agent is asked about selected code.
    ExplainAsk,
    /// The agent panel's button that adds Claude Code as an external agent (P4-14).
    AgentUseClaude,
    /// Claude Code's name among the external agents.
    AgentClaudeCode,
    /// Under Use Claude Code: what it needs.
    AgentClaudeNeeds,
    /// Between Use Claude Code and the provider form.
    AgentOrProvider,
    /// An external agent's thread: stops its turn.
    AgentStop,
    /// An external agent's thread before its session is ready.
    AgentStarting,
    /// An external agent's thread whose turn was stopped.
    AgentStopped,
    /// An external agent's thread asked to stop, before the agent has ended the turn.
    AgentStopping,
    /// An external agent's thread that ended at a limit.
    AgentHitLimit,
    /// An external agent's thread the agent declined to go on with.
    AgentRefused,
    /// An external agent's thread whose program ended.
    AgentExited,
    /// Before the protocol version an external agent speaks that this app does not.
    AgentVersion,
    /// Told to an external agent that asks to write a file outside the project.
    AgentOutside,
    /// Told to an external agent when a file's text could not be read.
    AgentUnread,
    /// The bottom panel's Git tab (P4-35).
    Git,
    /// The Git tab's label before the branch.
    Branch,
    /// The hint in the Git tab's new branch box.
    NewBranchName,
    /// The Git tab's button that creates a branch and checks it out.
    CreateBranch,
    /// The Git tab's button that reads the repository again.
    Refresh,
    /// The Git tab when the project is not in a git repository.
    NotARepository,
    /// The Git tab's heading over the changed files.
    Changes,
    /// The Git tab with nothing changed.
    NoChanges,
    /// The Git tab's commit heading and button.
    Commit,
    /// The hint in the Git tab's commit message box.
    CommitMessage,
    /// The Git tab's button that stages a whole file.
    Stage,
    /// The Git tab's button that unstages a whole file.
    Unstage,
    /// The Git tab's button that stages one hunk.
    StageHunk,
    /// The Git tab's button that unstages one hunk.
    UnstageHunk,
    /// The Git tab's button that resolves a conflict to our side.
    KeepOurs,
    /// The Git tab's button that resolves a conflict to their side.
    KeepTheirs,
    /// The Git tab's button that keeps both sides of a conflict.
    KeepBoth,
    /// The Git tab's heading over the open file's commits.
    History,
    /// The Git tab's button that shows the open file's blame.
    ShowBlame,
    /// The Git tab's button that hides the open file's blame.
    HideBlame,
    /// The go to symbol picker's name and its search box's hint.
    GoToSymbol,
    /// The tab switcher's name and its search box's hint.
    TabSwitcher,
    /// The outline panel's heading.
    Outline,
    /// The outline panel when the file has no symbols.
    NoOutline,
    /// The editor's second pane's accessible name.
    SecondPane,
    /// The editor's list of quick fixes at the caret (P4-34).
    QuickFixes,
    /// The editor's note when the caret has no quick fix.
    NoQuickFix,
    /// The bottom panel's Terminal tab, and the terminal output's name.
    Terminal,
    /// The Terminal tab's button that opens a shell.
    NewTerminal,
    /// The Terminal tab's button that closes the shown tab.
    CloseTerminal,
    /// The hint in a shell tab's input box.
    TerminalCommand,
    /// A terminal tab's status while its process runs.
    TerminalRunning,
    /// A terminal tab's status when a signal ended its process.
    TerminalKilled,
    /// The Terminal tab with no tab open.
    NoTerminals,
    /// A task's row in the command palette, before its name.
    RunTask,
    /// The Project panel's heading.
    Project,
    /// The Entities panel's heading.
    Entities,
    /// The Properties panel's heading.
    Properties,
    /// The agent panel's heading.
    Agent,
    /// The Problems tab.
    Problems,
    /// The Console tab.
    Console,
    /// The Debugger tab.
    Debugger,
    /// The editor tab in the centre.
    Editor,
    /// The game tab in the centre.
    Game,
    /// The Project panel with no project open.
    NoProject,
    /// Why a command that needs a project is disabled (UI-25).
    UnmetProject,
    /// Why a command that needs an open map is disabled (UI-25).
    UnmetMap,
    /// Why a command that needs the game running is disabled (UI-25).
    UnmetGame,
    /// Why a command that needs the game paused is disabled (UI-25).
    UnmetPausedGame,
    /// Why a command that needs the open project's game running, not an installed game's, is
    /// disabled (UI-25, L-247).
    UnmetProjectGame,
    /// Why Play and its options are disabled with no project open and no Quake found (UI-25):
    /// the Welcome page's first step comes first.
    PlayNeedsGameFiles,
    /// The Entities and Properties panels while the game is not running.
    NotPlaying,
    /// The agent panel before an agent is set up.
    NoAgent,
    /// The label over an inline edit's request (P4-10).
    InlineEditPrompt,
    /// The agent panel's button that opens the provider form.
    AgentSettings,
    /// The hint in the agent's task box.
    AgentTaskHint,
    /// The button that starts a thread on the task.
    AgentRun,
    /// The agent panel's profile picker (P4-30).
    AgentProfile,
    /// The Ask profile: reading tools only.
    AgentProfileAsk,
    /// The Write profile: reads and edits run, the rest asks.
    AgentProfileWrite,
    /// The Full profile: every tool, unasked.
    AgentProfileFull,
    /// Before the tool a call waiting for permission names.
    AgentAsks,
    /// Runs the call that asks.
    AgentAllowOnce,
    /// Runs it and every later call of the tool on what it names.
    AgentAlwaysAllow,
    /// Refuses the call that asks.
    AgentDeny,

    /// Starts an agent thread about an entity, its state attached (UI-9).
    AskAboutThis,
    /// The Anthropic provider in the agent's form.
    ProviderAnthropic,
    /// An OpenAI-compatible endpoint in the agent's form.
    ProviderOpenAi,
    /// A local Ollama in the agent's form.
    ProviderOllama,
    /// The model field's label.
    AgentModel,
    /// The API address field's label.
    AgentBaseUrl,
    /// The API key field's label.
    AgentKey,
    /// Under the key field: where the key goes.
    AgentKeyKept,
    /// A button that saves: the provider form's, and the game question's.
    Save,
    /// A thread waiting on its model.
    AgentWorking,
    /// A run that finished with its work checked.
    AgentDone,
    /// A run that ended with its work not passing.
    AgentNotDone,
    /// The button that restores a run's checkpoint.
    AgentRestore,
    /// The heading over the staged hunks.
    AgentChanges,
    /// Accept one hunk.
    AgentAccept,
    /// Reject one hunk.
    AgentReject,
    /// Accept every hunk.
    AgentAcceptAll,
    /// Reject every hunk.
    AgentRejectAll,
    /// The Problems tab with nothing to report.
    NoProblems,
    /// The Problems tab's filter field, its hint and name (L-175).
    FilterProblems,
    /// The Problems tab when its filter keeps none of the problems.
    NoProblemsMatch,
    /// The editor with no file open.
    NoFileOpen,
    /// The game view while the preview host is not running.
    GameStopped,
    /// The status bar while the preview host is stopped.
    PreviewStopped,
    /// The status bar while the game runs.
    PreviewRunning,
    /// The status bar while the game is paused.
    PreviewPaused,
    /// The status bar while the preview host does not answer.
    PreviewNotAnswering,
    /// The Play button while the game runs.
    Playing,
    /// The Play button's hint while the game runs.
    StopHint,
    /// The Play button while the game is paused.
    Resume,
    /// The Pause button while the game is paused.
    Paused,
    /// The toolbar after a reload failed.
    ReloadFailed,
    /// The first-run guide's heading (P3-21).
    GameGuide,
    /// The guide when the original registered game is found.
    GameFound,
    /// The guide when only the shareware episode is found.
    GameSharewareOnly,
    /// The guide when only the 2021 rerelease is found.
    GameRereleaseOnly,
    /// The guide when no game data is found.
    GameMissing,
    /// The guide when the game is found but not the add-on the project is built on.
    GameBaseMissing,
    /// Before the files the chosen folder lacks.
    GameLacks,
    /// How to get the files on a Mac.
    GameHowMac,
    /// How to get the files on Windows and Linux.
    GameHowDesktop,
    /// Which stores sell only the rerelease.
    GameStores,
    /// That the files are not copied.
    GameInPlace,
    /// The guide's folder picker button.
    ChooseGameFolder,
    /// The guide's folder picker's title.
    ChooseGameTitle,
    /// The folder picker's title when choosing the Hexen II install.
    ChooseHexen2Title,
    /// The guide's button that closes it.
    NotNow,
    /// File, Quake Files: the menu item that opens the guide.
    GameFilesMenu,
    /// File, Export Mod: the open project as a zip players install (P4-28).
    ExportModMenu,
    /// File, Revert File: the open file's unsaved changes thrown away (L-170).
    RevertFileMenu,
    /// Before the path of the zip an export wrote.
    ExportedTo,
    /// The notice before a reload that would reset values (P3-10), before their list.
    WouldReset,
    /// The notice's button that reloads all the same.
    ReloadAnyway,
    /// The Entities filter's hint.
    FilterEntities,
    /// An outliner row whose edict has no classname.
    NoClassname,
    /// After the outliner's count of edicts in use.
    Live,
    /// The Properties panel with nothing selected.
    NothingSelected,
    /// The Properties panel while the game runs.
    ReadOnlyWhilePlaying,
    /// The pill after a suggested edit in the code editor (P4-11, mockup 01).
    NextEditAccept,
    /// After the count of suggested edits left.
    NextEditLeft,
    /// Before the line number of a suggested edit that is out of sight.
    NextEditLine,
    /// The Properties panel's link to the selected entity's spawn function.
    OpenSpawnFunction,
    /// The toolbar after a selection or a field's edit failed.
    EditFailed,
    /// After the fields edited while paused.
    SentOnResume,
    /// The Debugger tab's call stack column.
    CallStack,
    /// The Debugger tab's variables and watches column.
    Watches,
    /// The Debugger tab's breakpoints column.
    Breakpoints,
    /// A breakpoint's checkbox, for a screen reader, before its file, line and function.
    BreakpointAt,
    /// The hint in the box that adds a watch.
    AddWatch,
    /// Steps into the next call.
    StepIn,
    /// Steps to the next statement of the function.
    StepOver,
    /// Steps out to the caller.
    StepOut,
    /// A call stack frame of the engine's, not QuakeC's.
    EngineFrame,
    /// The hint in the console's command box.
    ConsoleCommand,
    /// What an offered console command is.
    ConsoleOfferCommand,
    /// What an offered console setting is, before its default.
    ConsoleOfferSetting,
    /// What an offered level after map or changelevel is.
    ConsoleOfferLevel,
    /// The breakpoints column with none set.
    NoBreakpoints,
    /// The Debugger tab while the game runs.
    NotStopped,
    /// A watch with no value read yet.
    NotRead,
    /// The button that takes a watch away or closes a tab.
    Remove,
    /// The hint in the console's filter box.
    FilterConsole,
    /// The console's prompt before its command box.
    ConsolePrompt,
    /// After a tab's name when its file is unsaved.
    UnsavedMark,
    /// What that button does.
    CloseTabHint,
    /// Beside an unsaved file in the Project tree.
    ModifiedMark,
    /// The app's menu, Hide.
    HideApp,
    /// The app's menu, Quit.
    QuitApp,
    /// Edit, Cut.
    CutMenu,
    /// Edit, Copy.
    CopyMenu,
    /// Edit, Paste.
    PasteMenu,
    /// Edit, Select All.
    SelectAllMenu,
    /// The Go menu's title.
    GoMenu,
    /// The Window menu's title.
    WindowMenu,
    /// The Help menu's title.
    HelpMenu,
    /// View, Command Palette.
    PaletteMenu,
    /// File, Go to File.
    FileFinderMenu,
    /// The About window's title, and its item of the app's menu.
    AboutTitle,
    /// The About window's icon, to a screen reader.
    AboutIcon,
    /// The About window's copyright line.
    AboutCopyright,
    /// The About window's license line.
    AboutLicense,
    /// The About window's link to the app's site.
    AboutSite,
    /// The About window's link to the app's source.
    AboutSource,
    /// The About window's button that closes it, and the update window's when it has only
    /// said something.
    AboutClose,
    /// The update window's title (P4-19).
    UpdateTitle,
    /// The update window, while a check a person asked for has no answer yet.
    UpdateChecking,
    /// Why a check failed when it ended with no answer at all.
    UpdateNoAnswer,
    /// What the status bar's notice of a later release does.
    UpdateItemHint,
    /// The update window's button that copies the command.
    UpdateCopy,
    /// The update window's button that opens the release's page for its downloads.
    UpdateDownload,
    /// The update window's button that opens the release's page for its notes.
    UpdateReleaseNotes,
    /// The update window's button that stops the notice of this release.
    UpdateSkip,
    /// The update window's button that closes it, the notice staying.
    UpdateLater,
    /// The update window, for an install by Homebrew.
    UpdateViaHomebrew,
    /// The update window, for an install from the macOS package.
    UpdateViaMacPackage,
    /// The update window, for an install by the Windows installer.
    UpdateViaMsi,
    /// The update window, for a copy from the portable zip.
    UpdateViaZip,
    /// The update window, for an install from the deb.
    UpdateViaDeb,
    /// The update window, for an install from the rpm.
    UpdateViaRpm,
    /// The update window, for a copy run from the AppImage.
    UpdateViaAppImage,
    /// The update window, for an install from the Flatpak bundle.
    UpdateViaFlatpak,
    /// The update window, for a build no package installed.
    UpdateViaSource,
    /// Beside a file with edits waiting for review, in the Project tree and on its tab.
    ReviewMark,
    /// That mark, to a screen reader.
    ReviewMarkName,
    /// What the status bar's count of edits waiting for review does.
    ReviewWaitingHint,
    /// Between the steps of the breadcrumb.
    PathSeparator,
    /// The file finder's name for a screen reader.
    FileFinder,
    /// The hint in the file finder's field.
    SearchFiles,
    /// The file finder with no file matching.
    NoFileMatch,
    /// Its Open Folder item.
    OpenFolderMenu,
    /// The system dialog's title.
    OpenFolderTitle,
    /// The Project section's button with no project open.
    OpenFolderButton,
    /// File, New Project, and the button of the same name: opens the New Project dialog (L-28).
    NewProjectMenu,
    /// File, New Random Map, and the map tab's button with no map open (L-48).
    NewRandomMapMenu,
    /// Under that button: what it makes.
    NewRandomMapHow,
    /// Why New Random Map made none while the open map has edits not saved.
    RandomMapUnsaved,
    /// The New Project dialog's title.
    NewProjectHeading,
    /// The New Project dialog's question.
    NewProjectWhich,
    /// The original game, in the New Project dialog.
    GameOriginal,
    /// What a project for the original game starts from.
    GameOriginalFrom,
    /// The 2021 rerelease, in the New Project dialog.
    GameRerelease,
    /// What a project for the rerelease starts from.
    GameRereleaseFrom,
    /// QuakeWorld, in the New Project dialog.
    GameQuakeWorld,
    /// What a QuakeWorld project starts from.
    GameQuakeWorldFrom,
    /// Hexen II, in the New Project dialog.
    GameHexen2,
    /// What a Hexen II project starts from.
    GameHexen2From,
    /// Before the install a game plays from, in the New Project dialog.
    PlaysFrom,
    /// In place of the install a game plays from, when none is chosen or found.
    NoInstallFound,
    /// The button that changes the install a game plays from.
    ChangeInstall,
    /// The question asked when a project opens whose modules' games are guessed (L-182).
    GameQuestionHeading,
    /// Under it: why it is asked, and where the answer goes.
    GameQuestionWhy,
    /// In the same question, for a project with no quakec.toml, above its dialects (PRJ-1.8).
    DialectQuestion,
    /// The New Project dialog's second question, under the rerelease, when the game data has
    /// add-ons: which the mod is built on.
    NewProjectBuiltOn,
    /// A rerelease mod built on the game alone, in the New Project dialog.
    AddOnNone,
    /// Scourge of Armagon, the rerelease's `hipnotic`, in the New Project dialog.
    AddOnHipnotic,
    /// Dissolution of Eternity, the rerelease's `rogue`.
    AddOnRogue,
    /// Dimension of the Machine, the rerelease's `mg1`.
    AddOnMg1,
    /// Dawn of the Machine, the rerelease's `mg3`.
    AddOnMg3,
    /// Capture the Flag, the rerelease's `ctf`.
    AddOnCtf,
    /// Dimension of the Past, the `dopa` episode, in the Play Installed Game dialog.
    AddOnDopa,
    /// Quake 64, the rerelease's `q64`.
    AddOnQ64,
    /// Portal of Praevus, Hexen II's mission pack `portals`.
    AddOnPortals,
    /// File, Play Installed Game: the dialog that plays an install with no project (L-247).
    PlayInstalledMenu,
    /// The Play Installed Game dialog's heading.
    PlayInstalledHeading,
    /// Under it: what the dialog does, and what it leaves alone.
    PlayInstalledWhy,
    /// The button that plays an install's game with no game folder.
    PlayInstalledBase,
    /// Over an install's mission packs and add-ons.
    PlayInstalledAddOns,
    /// Over an install's other game folders.
    PlayInstalledMods,
    /// The dialog's field for the map to start on.
    PlayInstalledMap,
    /// The field's hint: what an empty field does.
    PlayInstalledMapHint,
    /// The dialog's picker of the engine to play a game as.
    PlayInstalledEngine,
    /// The picker's first choice: the engine that each game's program was made for (ENGT-6).
    PlayInstalledEngineMadeFor,
    /// What the dialog says when no install was found.
    PlayInstalledNone,
    /// What a project built on an add-on starts from and plays over.
    AddOnFrom,
    /// The New Project dialog's button that asks for the folder.
    NewProjectChoose,
    /// The system dialog's title when naming a new project's folder.
    NewProjectTitle,
    /// The heading over the recent projects.
    RecentProjects,
    /// The tooltip of the button that takes a project off the recent projects (L-143).
    ForgetRecentHelp,
    /// The toolbar's choice of the module Play builds and runs (L-152).
    PlayModule,
    /// Its tooltip.
    PlayModuleHint,
    /// The Welcome page's heading.
    WelcomeTitle,
    /// Under the Welcome page's heading.
    WelcomeTagline,
    /// The Welcome page's first step.
    WelcomeGame,
    /// The first step before the game was looked for.
    WelcomeGameWhy,
    /// The first step's button, which opens the guide to the game's files.
    WelcomeGameButton,
    /// The Welcome page's second step.
    WelcomeProject,
    /// Under the second step.
    WelcomeProjectHow,
    /// The Welcome page's third step.
    WelcomePlay,
    /// Under the third step.
    WelcomePlayHow,
    /// The Welcome page's link to the command palette.
    WelcomePalette,
    /// The Welcome page's link to the user guide.
    WelcomeGuide,
    /// The first step's number.
    WelcomeFirst,
    /// The second step's number.
    WelcomeSecond,
    /// The third step's number.
    WelcomeThird,
    /// Before the path of a folder that is not there.
    FolderGone,
    /// A control that has no action yet.
    NotYetAvailable,
    /// The View menu.
    ViewMenu,
    /// The command that shows or hides the left panel.
    ToggleLeftPanel,
    /// The command that shows or hides the right panel.
    ToggleRightPanel,
    /// The command that shows or hides the bottom panel.
    ToggleBottomPanel,
    /// On standard error, when the log cannot be opened.
    LoggingOff,
    /// The palette's hint for the arrow keys.
    PaletteMove,
    /// The palette's hint for Enter.
    PaletteRun,
    /// The parameter prompt's Run button.
    PaletteRunButton,
    /// The palette's hint for Escape.
    PaletteClose,
    /// The parameter prompt's Cancel button.
    PaletteCancel,
    /// The palette when no command matches.
    PaletteNoMatch,
    /// A required parameter's mark.
    PaletteRequired,
    /// A choice parameter with nothing picked.
    PaletteChoose,
    /// The command line: its area and its field (UI-23).
    CommandLine,
    /// The command line's prompt while no command is being entered.
    CommandLinePrompt,
    /// The command line's field while it is empty.
    CommandLineHint,
    /// The list of the commands the command line offers for what is typed.
    CommandLineOffers,
    /// A parameter the command line asks for that may be left empty.
    CommandLineOptional,
    /// The command line's field while it asks for what the map view can give.
    CommandLinePick,
    /// The list of the values the command line offers for the parameter it asks for (L-119).
    CommandLineValues,
    /// The kind of value a parameter takes (L-119): text.
    KindString,
    /// A number.
    KindNumber,
    /// A whole number.
    KindInteger,
    /// True or false.
    KindBoolean,
    /// One of a set.
    KindChoice,
    /// JSON.
    KindJson,
    /// The Escape key, in the palette's hints.
    KeyEscape,
    /// The up and down arrow keys, in the palette's hints.
    KeyArrows,
    /// The Enter key, in the palette's hints.
    KeyEnter,
    /// The Symbols section's heading.
    Symbols,
    /// The File menu, and the Symbols section's switch to the open file's symbols.
    File,
    /// The Symbols section's switch to every file's symbols.
    SymbolsAll,
    /// The Symbols section with nothing to list.
    NoSymbols,
    /// A function, in the Symbols section.
    SymbolFunction,
    /// A field, in the Symbols section.
    SymbolField,
    /// A constant, in the Symbols section.
    SymbolConstant,
    /// A global variable, in the Symbols section.
    SymbolGlobal,
    /// The references popup's heading.
    References,
    /// The rename popup's label.
    RenameTo,
    /// A rename the project refused.
    RenameFailed,
    /// Go to definition with no name, or one with no definition.
    NoDefinition,
    /// Find references with no name.
    NoReferences,
    /// Completion with nothing to offer.
    NoCompletions,
    /// The find bar's query field.
    Find,
    /// The find bar's replacement field and its button.
    Replace,
    /// The find bar's replace-all button.
    ReplaceAll,
    /// The find bar's next-match button.
    FindNext,
    /// The find bar's previous-match button.
    FindPrevious,
    /// The find bar's case switch.
    MatchCase,
    /// The centre's Search tab: the multibuffer of the project search (P4-33).
    ProjectSearch,
    /// The project search box's hint.
    SearchProject,
    /// The project search's Whole word toggle.
    WholeWord,
    /// The project search's regular expression toggle.
    UseRegex,
    /// The multibuffer with nothing to show.
    NoSearchMatch,
    /// An excerpt's button that opens its file at the caret.
    OpenExcerpt,
    /// The Problems tab's button that shows every problem as excerpts.
    OpenAsMultibuffer,
    /// The map view's tab in the centre.
    Map,
    /// The map view with no map shown.
    NoMap,
    /// The toolbar's name to a screen reader.
    Toolbar,
    /// The status bar's name to a screen reader.
    StatusBar,
    /// The left panel's name to a screen reader.
    LeftPanel,
    /// The right panel's name to a screen reader.
    RightPanel,
    /// The bottom panel's name to a screen reader.
    BottomPanel,
    /// The centre's name to a screen reader.
    Centre,
    /// The map view's name to a screen reader.
    MapView,
    /// The map editor's view, as a screen reader names it.
    MapEditorView,
    /// The texture browser's button and window that import a PNG as a texture (P6-16).
    MapImportTexture,
    /// The label of an imported texture's name.
    MapTextureName,
    /// Matching each pixel of an imported image to its nearest colour.
    MapDitherNone,
    /// Dithering an imported image into the palette.
    MapDitherDiffuse,
    /// The button that imports the texture previewed.
    MapImportSave,
    /// The button that checks the map for leaks and missing textures (P6-11).
    MapCheckLeaks,
    /// Compile the map fast and play it from the camera.
    MapPlayFromHere,
    /// The button that flies the camera along a leak's trail (P6-11).
    MapFlyLeak,
    /// The heading over the agent's map edits waiting for review (P6-21).
    MapReviewHeading,
    /// The button that runs the chosen compile profile on the map (P6-20).
    MapCompileProfile,
    /// The name of the list of compile profiles (P6-20).
    MapProfilePicker,
    /// The toggle that draws the last compile's portals in the map view (P6-20).
    MapShowPortals,
    /// The button that puts the map's newest backup in the editor (P6-20).
    MapRestoreBackup,
    /// What the leak check says of a map with no leak (P6-11).
    MapSealed,
    /// The heading of the map's engine limits in the Properties panel (L-79).
    MapBudgetHeading,
    /// The fold of the map's engine limits past the worst few (L-79).
    MapBudgetRest,
    /// What the playability check says of a map whose exit is reached (L-77).
    MapExitReached,
    /// What the playability check says of a map whose exit is not reached (L-77).
    MapExitNotReached,
    /// What the playability check says when the player was still looking for the exit (L-77).
    MapExitOutOfTime,
    /// What the playability check says of a map with no exit (L-77).
    MapNoExit,
    /// What the leak check says of a map with no entity in empty space (P6-11, QBSP-9.2).
    MapNoOccupant,
    /// The map view's layout of the 3D view alone.
    MapLayoutSingle,
    /// The map view's layout of the 3D view with a top view in its corner.
    MapLayoutInset,
    /// The map view beside a top view (P7-08).
    MapLayoutDouble,
    /// The map view beside top and front views (P7-08).
    MapLayoutTriple,
    /// The map view's layout of the 3D view and three 2D views.
    MapLayoutQuad,
    /// The top view, as a screen reader names it.
    MapViewTop,
    /// The front view, as a screen reader names it.
    MapViewFront,
    /// The side view, as a screen reader names it.
    MapViewSide,
    /// The key editor's line when no entity of the open map is selected.
    MapNoSelection,
    /// The notice when another program changed the open map while it had unsaved edits.
    MapChangedOnDisk,
    /// The notice's button that reads the map from disk, dropping the edits.
    MapReloadFromDisk,
    /// The notice's button that keeps the edits, to save over the file.
    MapKeepMine,
    /// The notice's button that lists how the file differs.
    MapCompare,
    /// The key editor's button that removes a key.
    MapRemoveKey,
    /// The mark beside a targeting key whose value no entity has as its targetname.
    MapNoSuchTarget,
    /// The mark beside a file key whose name no file has.
    MapNoSuchFile,
    /// What an offered file in the project's folder is.
    MapFileInProject,
    /// What an offered file of the game is.
    MapFileInGame,
    /// The key editor's hint in the new key's field.
    MapKey,
    /// The key editor's hint in the new value's field.
    MapValue,
    /// The list a field offers its known values in (UI-24).
    SuggestList,
    /// The label before the compile profile picker.
    MapCompileLabel,
    /// The label before the texture import's choice of how colours are matched.
    MapColours,
    /// What a point class is, beside its name where classes are offered.
    MapPointKind,
    /// What a brush class is, beside its name where classes are offered.
    MapBrushKind,
    /// The key editor's button that adds the key typed.
    MapAddKey,
    /// The entity browser's filter hint.
    MapFilterEntities,
    /// The texture browser's tab (P6-10).
    MapTextures,
    /// The texture browser's filter field.
    MapFilterTextures,
    /// A texture the map's faces name that no WAD or BSP holds.
    MapTextureMissing,
    /// Why no texture is shown in its colours: no palette in the project or the game.
    MapNoPalette,
    /// What dragging a class from the entity browser does.
    MapPlaceHint,
    /// Why a brush class in the entity browser cannot be dragged.
    MapBrushClass,
    /// Every light's preview drawn, not only the selected ones' (P7-09).
    MapLightsAll,
    /// Draw every link.
    MapLinksAll,
    /// The Select tool: pick, move and link entities.
    MapToolSelect,
    /// The Brush tool: draw a box brush.
    MapToolBrush,
    /// The Clip tool: cut a brush by a plane.
    MapToolClip,
    /// The Vertex tool: move a brush's corners.
    MapToolVertex,
    /// The Shape tool (P6-18).
    MapToolShape,
    /// What to do with the Shape tool.
    MapShapeHint,
    /// A shape: a cylinder.
    ShapeCylinder,
    /// A shape: a cone.
    ShapeCone,
    /// A shape: an arch.
    ShapeArch,
    /// A shape: a spheroid of bands and slices.
    ShapeUvSpheroid,
    /// A shape: a spheroid of an icosahedron's triangles.
    ShapeIcospheroid,
    /// A shape: a rock.
    ShapeRock,
    /// A shape: a curve on the grid at every size.
    ShapeCurve,
    /// A shape: straight stairs.
    ShapeStairs,
    /// A shape: spiral stairs.
    ShapeSpiralStairs,
    /// The sides of a shape.
    MapShapeSides,
    /// A round shape's corners on its circle.
    MapShapeCorners,
    /// A round shape's edges touching its circle.
    MapShapeEdges,
    /// A solid cylinder.
    MapShapeSolid,
    /// A hollow cylinder.
    MapShapeHollow,
    /// A hollow shape's wall thickness.
    MapShapeWall,
    /// Stairs climbing toward +x.
    MapClimbEast,
    /// Stairs climbing toward -x.
    MapClimbWest,
    /// Stairs climbing toward +y.
    MapClimbNorth,
    /// Stairs climbing toward -y.
    MapClimbSouth,
    /// How to draw a brush with the Brush tool.
    MapBrushHint,
    /// How to cut a brush with the Clip tool.
    MapClipHint,
    /// How to move a corner with the Vertex tool.
    MapVertexHint,
    /// The Move tool, which drags the selected brushes (P6-09).
    MapToolMove,
    /// The Measure tool, which measures between two points (P6-09).
    MapToolMeasure,
    /// What to do with the Move tool.
    MapMoveHint,
    /// What to do with the Measure tool.
    MapMeasureHint,
    /// The texture lock toggle: on, a moved brush's textures stay fixed in the world.
    MapTextureLock,
    /// The button that sets the selected brushes' shift, rotation and scale.
    MapAlignTexture,
    /// The label of a texture's shift.
    MapTextureShift,
    /// The label of a texture's rotation.
    MapTextureRotate,
    /// The label of a texture's scale.
    MapTextureScale,
    /// The map browser's tab listing the project's prefabs.
    MapPrefabs,
    /// What the prefab list says when the project has none.
    MapNoPrefabs,
    /// How a prefab is placed.
    MapPrefabHint,
    /// The field the name of a prefab of the selection is typed in.
    MapPrefabName,
    /// The button that saves the selected brushes as a prefab.
    MapSavePrefab,
    /// The map browser's tab listing the map's issues.
    MapIssues,
    /// The button that lists the map's issues.
    MapCheckIssues,
    /// What the issue list says before the map is checked.
    MapIssuesHint,
    /// What the issue list says of a map with none.
    MapNoIssues,
    /// The map browser's tab that fires entities and lists what the QuakeC did (L-76).
    MapLogic,
    /// The button and menu item that fire the selected entity (L-76).
    MapFire,
    /// What Fire does, on hover (L-76).
    MapFireHint,
    /// What the trace list says before an entity is fired (L-76).
    MapFireNone,
    /// The scrubber over a trace's steps (L-76).
    MapFireStep,
    /// What the scrubber does, on hover (L-76).
    MapFireStepHint,
    /// The button that lists the issues only running shows (L-76).
    MapCheckLogic,
    /// What Check logic does, on hover (L-76).
    MapCheckLogicHint,
    /// The map browser's tab that counts the map's monsters, ammo, health and armour on each
    /// skill (L-78).
    MapBalance,
    /// The button that counts them (L-78).
    MapCount,
    /// What Count does, on hover (L-78).
    MapCountHint,
    /// What the Balance tab says before the map is counted (L-78).
    MapBalanceNone,
    /// The Balance tab's choice of single player (L-78).
    MapSingle,
    /// What a skill's column heading does, on hover (L-78).
    MapBalanceShowHint,
    /// What a row's name does, on hover (L-78).
    MapBalanceRowHint,
    /// The row of the monsters' count (L-78).
    MapBalanceMonsters,
    /// The row of the monsters' health (L-78).
    MapBalanceMonsterHealth,
    /// The row of the health given (L-78).
    MapBalanceHealth,
    /// The row of the armour given (L-78).
    MapBalanceArmour,
    /// The row of the secrets (L-78).
    MapBalanceSecrets,
    /// The row of the damage the ammunition can do (L-78).
    MapBalanceDamage,
    /// The row of the damage over the monsters' health (L-78).
    MapBalanceRatio,
    /// The Balance tab's picker of what is counted (L-78).
    MapBalanceScope,
    /// The picker's choice of the whole map (L-78).
    MapBalanceWholeMap,
    /// The picker's choice of the entities selected (L-78).
    MapBalanceSelection,
    /// A layer with no name in the picker, before its place (L-78).
    MapBalanceLayer,
    /// What the logic issue list says before the map is checked (L-76).
    MapLogicHint,
    /// The map search's box, for text or a query (P7-08).
    MapSearchQuery,
    /// The map search box's syntax reference, on hover (P7-08).
    MapSearchSyntax,
    /// The heading of the selected faces' texture editing.
    MapFaces,
    /// How to select and edit faces' textures.
    MapFacesHint,
    /// Fit the texture to each selected face.
    MapUvFit,
    /// Justify the texture to each face's left edge.
    MapUvLeft,
    /// Justify the texture to each face's right edge.
    MapUvRight,
    /// Justify the texture to each face's top edge.
    MapUvTop,
    /// Justify the texture to each face's bottom edge.
    MapUvBottom,
    /// Centre the texture on each face.
    MapUvCentre,
    /// Flip the texture across.
    MapUvFlipS,
    /// Flip the texture down.
    MapUvFlipT,
    /// Reset each face's shift, rotation and scale.
    MapUvReset,
    /// Snap the texture's nearest edge to the nearest corner.
    MapUvSnap,
    /// Remember the first selected face's alignment.
    MapCopyAlignment,
    /// Carry the copied alignment onto the selected faces.
    MapPasteAlignment,
    /// Keep the part of a clipped brush right of the cut line.
    MapKeepRight,
    /// Keep the part of a clipped brush left of the cut line.
    MapKeepLeft,
    /// The heading over the selected brushes' buttons.
    MapBrushes,
    /// Subtract the selected brush from the others of its entity.
    MapSubtract,
    /// Merge the selected brushes into one.
    MapMerge,
    /// Delete the selected brushes.
    MapDeleteBrush,
    /// Replace the selected brushes with the solid all of them hold.
    MapIntersect,
    /// The factors the selected brushes scale by along x, y and z.
    MapScaleBy,
    /// Scale the selected brushes about their middle.
    MapScaleBrushes,
    /// The axis a shear moves points along.
    MapShearAlong,
    /// The axis a shear measures distance along.
    MapShearBy,
    /// Shear the selected brushes about their middle.
    MapShearBrushes,
    /// The Properties panel's field for how far the Shear tool shears, for a screen reader.
    MapShearFactor,
    /// The offset of the next step of a sweep's path.
    MapSweepStep,
    /// Add the step to the sweep's path.
    MapAddStep,
    /// Sweep the selected brush along the path.
    MapSweep,
    /// Clear the sweep's path.
    MapClearPath,
    /// Move the picked face along its normal.
    MapExtrude,
    /// The Properties panel's field for how far Extrude moves a face, for a screen reader.
    MapExtrudeDistance,
    /// Split the picked face by a new vertex out from its middle.
    MapSplitFace,
    /// Split the edge between the picked corners by a new vertex out from it.
    MapSplitEdge,
    /// How far out a split puts its new vertex.
    MapOut,
    /// Chamfer the edge between the picked corners.
    MapChamfer,
    /// How far along each face a chamfer starts.
    MapChamferDistance,
    /// The x axis.
    MapAxisX,
    /// The y axis.
    MapAxisY,
    /// The z axis.
    MapAxisZ,
    /// The map view's filter by skill and game.
    MapShow,
    /// Show every entity.
    MapShowEvery,
    /// Show what the game spawns on easy.
    MapSkillEasy,
    /// Show what the game spawns on normal.
    MapSkillNormal,
    /// Show what the game spawns on hard.
    MapSkillHard,
    /// Show what the game spawns on nightmare.
    MapSkillNightmare,
    /// Show what the game spawns in coop.
    MapCoop,
    /// Show what the game spawns in deathmatch.
    MapDeathmatch,
    /// The key editor's spawnflag checkboxes.
    MapSpawnflags,
    /// The key editor's eyedropper beside a targeting key.
    MapPick,
    /// What the eyedropper does.
    MapPickHint,
    /// The angle editor's up button, angle -1.
    MapAngleUp,
    /// The angle editor's down button, angle -2.
    MapAngleDown,
    /// The key editor's list of the values the map uses for a key.
    MapChoices,
    /// The map outline's filter hint (P5-16).
    MapFilterOutline,
    /// The map outline's row for what no layer names: TrenchBroom's default layer.
    MapDefaultLayer,
    /// The map editor's list of the map's layers (P5-14).
    MapLayers,
    /// A layer's checkbox that hides it in the editor.
    MapLayerHidden,
    /// A layer's checkbox that locks it against edits.
    MapLayerLocked,
    /// A layer's checkbox that leaves it out of exports.
    MapLayerOmit,
    /// Hide the selection in the editor (TrenchBroom's Hide Selection).
    MapHide,
    /// Hide everything but the selection (TrenchBroom's Isolate Selection).
    MapIsolate,
    /// Lock the selection against edits.
    MapLock,
    /// Show every entity hidden in the editor (TrenchBroom's Show All).
    MapShowAll,
    /// Unlock every entity locked in the editor.
    MapUnlockAll,
    /// The command palette's name to a screen reader.
    CommandPalette,
    /// A help popup's link to the section of the website's user guide.
    HelpReadMore,
    /// Help for the toolbar's play controls.
    HelpToolbar,
    /// Help for the Project section.
    HelpProject,
    /// Help for the Symbols section.
    HelpSymbols,
    /// Help for the running game's Entities section.
    HelpEntities,
    /// Help for the running game's Properties section.
    HelpProperties,
    /// Help for the map's outline in the left panel.
    HelpMapOutline,
    /// Help for the map editor's Properties section.
    HelpMapProperties,
    /// Help for the agent panel.
    HelpAgent,
    /// Help for the file outline.
    HelpOutline,
    /// Help for the Git tab.
    HelpGit,
    /// Help for the Problems tab.
    HelpProblems,
    /// Help for the Console tab.
    HelpConsole,
    /// Help for the Debugger tab.
    HelpDebugger,
    /// Help for the Terminal tab.
    HelpTerminal,
    /// Help for the code editor.
    HelpEditor,
    /// Help for the Search tab.
    HelpSearch,
    /// Help for the Game tab.
    HelpGame,
    /// Help for the map view and its tools.
    HelpMapView,
    /// Help for the map editor's Textures tab.
    HelpMapTextures,
    /// Help for the map editor's Entities tab.
    HelpMapEntities,
    /// Help for the map editor's Prefabs tab.
    HelpMapPrefabs,
    /// Help for the map editor's Issues tab.
    HelpMapIssues,
    /// The help of the map editor's Logic tab (L-76).
    HelpMapLogic,
    /// The help for the map browser's Balance tab (L-78).
    HelpMapBalance,
    /// Help for the window that finds the game's files.
    HelpGameGuide,
    /// Help for the texture import window.
    HelpTextureImport,
    /// The toolbar's Pause button's tooltip.
    PauseHint,
    /// The toolbar's Step button's tooltip.
    StepHint,
    /// The toolbar's Restart map button's tooltip.
    RestartHint,
    /// The status bar's error count, to a screen reader and in its tooltip.
    ErrorCount,
    /// The status bar's warning count, to a screen reader and in its tooltip.
    WarningCount,
    /// The map editor's Select tool's tooltip.
    MapSelectHint,
    /// The map view and its tools, as its help names them.
    MapViewTitle,
    /// The map editor's entity classes, as their help names them.
    MapEntitiesTitle,
    /// The map editor's Properties, as their help names them.
    MapPropertiesTitle,
    /// View, Zoom In: the interface one step larger (P7-12).
    ZoomInMenu,
    /// View, Zoom Out: the interface one step smaller (P7-12).
    ZoomOutMenu,
    /// View, Actual Size: the interface at 100 percent (P7-12).
    ActualSizeMenu,
    /// The map view's layout picker, to a screen reader.
    MapPanesPicker,
    /// The map editor's grid picker, before its size (P7-08).
    MapGrid,
    /// Before the 3D camera's position fields (P7-08).
    MapCamera,
    /// The map camera's settings, folded under its place (P7-08).
    MapCameraSettings,
    /// After an angle's number.
    DegreesSuffix,
    /// The angle the selection turns by, to a screen reader.
    MapTurnBy,
    /// Turns the selection by the angle.
    MapTurn,
    /// Flips the selection along x.
    MapFlipX,
    /// Selects every brush of the entities holding the selected brushes.
    MapSelectSiblings,
    /// Puts the selection in a new group.
    MapGroup,
    /// Takes a group's contents out of it.
    MapUngroup,
    /// Copies a group as one linked to it.
    MapLinkDuplicate,
    /// Unlinks a group.
    MapSeparate,
    /// Adds a layer.
    MapAddLayer,
    /// The texture browser's WAD picker's choice of every WAD (P7-08).
    MapEveryWad,
    /// The texture browser's WAD picker, to a screen reader.
    MapWadPicker,
    /// The view menu's submenu of brush classes for the selected world brushes.
    MapCreateBrushEntity,
    /// Gives a brush entity's brushes back to the world.
    MapMakeStructural,
    /// The view menu's submenu of point classes to place where it opened.
    MapCreatePointEntity,
    /// The view menu's submenu of layers to move the selection to.
    MapMoveToLayer,
    /// Flips the selection along y.
    MapFlipY,
    /// Flips the selection along z.
    MapFlipZ,
    /// Puts the 3D view's Shift+wheel zoom back.
    MapResetZoom,
    /// The 3D view's field of view slider.
    MapCameraFov,
    /// The look speed slider.
    MapCameraLookSpeed,
    /// The pan speed slider.
    MapCameraPanSpeed,
    /// The fly speed slider.
    MapCameraFlySpeed,
    /// Invert the vertical look.
    MapCameraInvertLook,
    /// Invert the wheel.
    MapCameraInvertWheel,
    /// The compass's x axis (P7-08).
    CompassX,
    /// The compass's y axis.
    CompassY,
    /// The compass's z axis.
    CompassZ,
    /// The camera's position fields, on hover.
    MapCameraHelp,
    /// The camera's x field, to a screen reader.
    MapCameraX,
    /// The camera's y field, to a screen reader.
    MapCameraY,
    /// The camera's z field, to a screen reader.
    MapCameraZ,
    /// The map editor's grid picker, to a screen reader and on hover.
    MapGridPicker,
    /// The map view's entity filter, to a screen reader.
    MapShowPicker,
    /// The Shape tool's kind picker, to a screen reader.
    MapShapeKind,
    /// The texture's horizontal shift field, to a screen reader.
    MapTextureShiftX,
    /// The texture's vertical shift field, to a screen reader.
    MapTextureShiftY,
    /// The texture's horizontal scale field, to a screen reader.
    MapTextureScaleX,
    /// The texture's vertical scale field, to a screen reader.
    MapTextureScaleY,
    /// The texture's rotation field, to a screen reader.
    MapTextureRotation,
    /// The map view's shading that draws brushes as their edges (P7-13).
    MapShadeLines,
    /// The map view's shading that draws brush faces textured (P7-13).
    MapShadeTextured,
    /// The map view's shading that draws the last compile's light (P7-13).
    MapShadeLit,
    /// Lines' tooltip.
    MapShadeLinesHint,
    /// Textured's tooltip.
    MapShadeTexturedHint,
    /// Lit's tooltip.
    MapShadeLitHint,
    /// Lit, with no compile of the map yet.
    MapLitNone,
    /// Lit, when the map was saved after its last compile.
    MapLitStale,
    /// The Hull tool (P7-08).
    MapToolHull,
    /// What the Hull tool does.
    MapHullHint,
    /// Before the layer picker for new objects (P7-08).
    MapCurrentLayer,
    /// The view menu's entry extracting the selection into new linked groups (P7-08).
    MapExtractLinked,
    /// What the links toggle of the map editor's toolbar does (P7-15).
    MapLinksHint,
    /// The Map panel with no map open in the centre (P7-15).
    MapOutlineIdle,
    /// A status-bar button's tooltip: what a click and a right-click do (P7-15).
    PanelButtonHint,
    /// The status-bar menu's entry moving a panel to the left dock (P7-15).
    MoveToLeftDock,
    /// The status-bar menu's entry moving a panel to the right dock (P7-15).
    MoveToRightDock,
    /// The status-bar menu's entry moving a panel to the bottom dock (P7-15).
    MoveToBottomDock,
}

impl Text {
    /// The New Project dialog's name for `starter` under its "Built on" question (L-102): the
    /// add-on it is built on, or for the game's own starters the game alone.
    pub(crate) const fn built_on(starter: Template) -> Self {
        match starter {
            Template::Id1 | Template::Rerelease | Template::QuakeWorld | Template::Hexen2 => {
                Self::AddOnNone
            }
            Template::Hipnotic => Self::AddOnHipnotic,
            Template::Rogue => Self::AddOnRogue,
            Template::Mg1 => Self::AddOnMg1,
            Template::Mg3 => Self::AddOnMg3,
            Template::Ctf => Self::AddOnCtf,
        }
    }

    /// The name of an install's game of `release`, in the Play Installed Game dialog (L-247).
    #[must_use]
    pub(crate) const fn release(release: qs_install::Release) -> Self {
        match release {
            qs_install::Release::Original => Self::GameOriginal,
            qs_install::Release::Rerelease => Self::GameRerelease,
            qs_install::Release::Hexen2 => Self::GameHexen2,
        }
    }

    /// The name of the published add-on or mission pack whose game folder is `folder`, in any
    /// case (FS-6.8, H2-9.1); `None` for a folder of no published add-on.
    #[must_use]
    pub(crate) fn add_on(folder: &str) -> Option<Self> {
        [
            ("hipnotic", Self::AddOnHipnotic),
            ("rogue", Self::AddOnRogue),
            ("dopa", Self::AddOnDopa),
            ("mg1", Self::AddOnMg1),
            ("mg3", Self::AddOnMg3),
            ("ctf", Self::AddOnCtf),
            ("q64", Self::AddOnQ64),
            ("portals", Self::AddOnPortals),
        ]
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(folder))
        .map(|(_, text)| text)
    }

    /// Every string, in the order above.
    pub const ALL: [Self; 687] = [
        Self::AppName,
        Self::Play,
        Self::Pause,
        Self::Step,
        Self::RestartMap,
        Self::PreviewHost,
        Self::PreviewDocked,
        Self::PreviewOwnWindow,
        Self::SymbolsOfFileHelp,
        Self::SymbolsOfProjectHelp,
        Self::MapLayerSettingHelp,
        Self::PreviewInTab,
        Self::PreviewPoppedOut,
        Self::PreviewPopsOut,
        Self::PopOut,
        Self::PopIn,
        Self::PopOutHint,
        Self::FullScreen,
        Self::FullScreenHint,
        Self::PlayOptions,
        Self::PlayOptionsHint,
        Self::LocalPlayers,
        Self::LocalPlayersNote,
        Self::Bots,
        Self::BotsNone,
        Self::BotsNote,
        Self::BotSkill,
        Self::BotSkillGame,
        Self::GamePoppedOut,
        Self::PoppedGameTitle,
        Self::SearchCommands,
        Self::Project,
        Self::Entities,
        Self::Properties,
        Self::Agent,
        Self::Problems,
        Self::Console,
        Self::Debugger,
        Self::Editor,
        Self::Game,
        Self::NoProject,
        Self::UnmetProject,
        Self::UnmetMap,
        Self::UnmetGame,
        Self::UnmetPausedGame,
        Self::UnmetProjectGame,
        Self::PlayNeedsGameFiles,
        Self::NotPlaying,
        Self::NoAgent,
        Self::InlineEditPrompt,
        Self::AgentSettings,
        Self::AgentTaskHint,
        Self::AgentRun,
        Self::AgentProfile,
        Self::AgentProfileAsk,
        Self::AgentProfileWrite,
        Self::AgentProfileFull,
        Self::AgentAsks,
        Self::AgentAllowOnce,
        Self::AgentAlwaysAllow,
        Self::AgentDeny,
        Self::AskAboutThis,
        Self::ProviderAnthropic,
        Self::ProviderOpenAi,
        Self::ProviderOllama,
        Self::AgentModel,
        Self::AgentBaseUrl,
        Self::AgentKey,
        Self::AgentKeyKept,
        Self::Save,
        Self::AgentWorking,
        Self::AgentDone,
        Self::AgentNotDone,
        Self::AgentRestore,
        Self::AgentChanges,
        Self::AgentAccept,
        Self::AgentReject,
        Self::AgentAcceptAll,
        Self::AgentRejectAll,
        Self::NoProblems,
        Self::FilterProblems,
        Self::NoProblemsMatch,
        Self::NoFileOpen,
        Self::GameStopped,
        Self::PreviewStopped,
        Self::PreviewRunning,
        Self::PreviewPaused,
        Self::PreviewNotAnswering,
        Self::Playing,
        Self::StopHint,
        Self::Resume,
        Self::Paused,
        Self::ReloadFailed,
        Self::GameGuide,
        Self::GameFound,
        Self::GameSharewareOnly,
        Self::GameRereleaseOnly,
        Self::GameMissing,
        Self::GameBaseMissing,
        Self::GameLacks,
        Self::GameHowMac,
        Self::GameHowDesktop,
        Self::GameStores,
        Self::GameInPlace,
        Self::ChooseGameFolder,
        Self::ChooseGameTitle,
        Self::ChooseHexen2Title,
        Self::NotNow,
        Self::GameFilesMenu,
        Self::ExportModMenu,
        Self::RevertFileMenu,
        Self::ExportedTo,
        Self::WouldReset,
        Self::ReloadAnyway,
        Self::FilterEntities,
        Self::NoClassname,
        Self::Live,
        Self::NothingSelected,
        Self::ReadOnlyWhilePlaying,
        Self::NextEditAccept,
        Self::NextEditLeft,
        Self::NextEditLine,
        Self::OpenSpawnFunction,
        Self::EditFailed,
        Self::SentOnResume,
        Self::CallStack,
        Self::Watches,
        Self::Breakpoints,
        Self::BreakpointAt,
        Self::AddWatch,
        Self::StepIn,
        Self::StepOver,
        Self::StepOut,
        Self::EngineFrame,
        Self::ConsoleCommand,
        Self::ConsoleOfferCommand,
        Self::ConsoleOfferSetting,
        Self::ConsoleOfferLevel,
        Self::NoBreakpoints,
        Self::NotStopped,
        Self::NotRead,
        Self::Remove,
        Self::FilterConsole,
        Self::ConsolePrompt,
        Self::UnsavedMark,
        Self::CloseTabHint,
        Self::ModifiedMark,
        Self::HideApp,
        Self::QuitApp,
        Self::CutMenu,
        Self::CopyMenu,
        Self::PasteMenu,
        Self::SelectAllMenu,
        Self::GoMenu,
        Self::WindowMenu,
        Self::HelpMenu,
        Self::PaletteMenu,
        Self::FileFinderMenu,
        Self::AboutTitle,
        Self::AboutIcon,
        Self::AboutCopyright,
        Self::AboutLicense,
        Self::AboutSite,
        Self::AboutSource,
        Self::AboutClose,
        Self::UpdateTitle,
        Self::UpdateChecking,
        Self::UpdateNoAnswer,
        Self::UpdateItemHint,
        Self::UpdateCopy,
        Self::UpdateDownload,
        Self::UpdateReleaseNotes,
        Self::UpdateSkip,
        Self::UpdateLater,
        Self::UpdateViaHomebrew,
        Self::UpdateViaMacPackage,
        Self::UpdateViaMsi,
        Self::UpdateViaZip,
        Self::UpdateViaDeb,
        Self::UpdateViaRpm,
        Self::UpdateViaAppImage,
        Self::UpdateViaFlatpak,
        Self::UpdateViaSource,
        Self::ReviewMark,
        Self::ReviewMarkName,
        Self::ReviewWaitingHint,
        Self::PathSeparator,
        Self::FileFinder,
        Self::SearchFiles,
        Self::NoFileMatch,
        Self::OpenFolderMenu,
        Self::OpenFolderTitle,
        Self::OpenFolderButton,
        Self::NewProjectMenu,
        Self::NewRandomMapMenu,
        Self::NewRandomMapHow,
        Self::RandomMapUnsaved,
        Self::NewProjectHeading,
        Self::NewProjectWhich,
        Self::GameOriginal,
        Self::GameOriginalFrom,
        Self::GameRerelease,
        Self::GameRereleaseFrom,
        Self::GameQuakeWorld,
        Self::GameQuakeWorldFrom,
        Self::GameHexen2,
        Self::GameHexen2From,
        Self::PlaysFrom,
        Self::NoInstallFound,
        Self::ChangeInstall,
        Self::GameQuestionHeading,
        Self::GameQuestionWhy,
        Self::DialectQuestion,
        Self::NewProjectBuiltOn,
        Self::AddOnNone,
        Self::AddOnHipnotic,
        Self::AddOnRogue,
        Self::AddOnMg1,
        Self::AddOnMg3,
        Self::AddOnCtf,
        Self::AddOnDopa,
        Self::AddOnQ64,
        Self::AddOnPortals,
        Self::PlayInstalledMenu,
        Self::PlayInstalledHeading,
        Self::PlayInstalledWhy,
        Self::PlayInstalledBase,
        Self::PlayInstalledAddOns,
        Self::PlayInstalledMods,
        Self::PlayInstalledMap,
        Self::PlayInstalledMapHint,
        Self::PlayInstalledEngine,
        Self::PlayInstalledEngineMadeFor,
        Self::PlayInstalledNone,
        Self::AddOnFrom,
        Self::NewProjectChoose,
        Self::NewProjectTitle,
        Self::RecentProjects,
        Self::ForgetRecentHelp,
        Self::PlayModule,
        Self::PlayModuleHint,
        Self::WelcomeTitle,
        Self::WelcomeTagline,
        Self::WelcomeGame,
        Self::WelcomeGameWhy,
        Self::WelcomeGameButton,
        Self::WelcomeProject,
        Self::WelcomeProjectHow,
        Self::WelcomePlay,
        Self::WelcomePlayHow,
        Self::WelcomePalette,
        Self::WelcomeGuide,
        Self::WelcomeFirst,
        Self::WelcomeSecond,
        Self::WelcomeThird,
        Self::FolderGone,
        Self::NotYetAvailable,
        Self::ViewMenu,
        Self::ToggleLeftPanel,
        Self::ToggleRightPanel,
        Self::ToggleBottomPanel,
        Self::LoggingOff,
        Self::PaletteMove,
        Self::PaletteRun,
        Self::PaletteRunButton,
        Self::PaletteClose,
        Self::PaletteCancel,
        Self::PaletteNoMatch,
        Self::AgentNoThread,
        Self::AgentFollow,
        Self::AgentHistory,
        Self::AgentHistorySearch,
        Self::AgentHistoryBack,
        Self::AgentNoHistory,
        Self::AgentCheckpoint,
        Self::AgentSummaries,
        Self::AgentEdit,
        Self::AgentRunAgain,
        Self::AgentQueue,
        Self::AgentQueueHint,
        Self::AgentScreenshot,
        Self::AgentImage,
        Self::ExplainMenu,
        Self::ExplainAsk,
        Self::AgentUseClaude,
        Self::AgentClaudeCode,
        Self::AgentClaudeNeeds,
        Self::AgentOrProvider,
        Self::AgentStop,
        Self::AgentStarting,
        Self::AgentStopped,
        Self::AgentStopping,
        Self::AgentHitLimit,
        Self::AgentRefused,
        Self::AgentExited,
        Self::AgentVersion,
        Self::AgentOutside,
        Self::AgentUnread,
        Self::Git,
        Self::Branch,
        Self::NewBranchName,
        Self::CreateBranch,
        Self::Refresh,
        Self::NotARepository,
        Self::Changes,
        Self::NoChanges,
        Self::Commit,
        Self::CommitMessage,
        Self::Stage,
        Self::Unstage,
        Self::StageHunk,
        Self::UnstageHunk,
        Self::KeepOurs,
        Self::KeepTheirs,
        Self::KeepBoth,
        Self::History,
        Self::ShowBlame,
        Self::HideBlame,
        Self::GoToSymbol,
        Self::TabSwitcher,
        Self::Outline,
        Self::NoOutline,
        Self::SecondPane,
        Self::QuickFixes,
        Self::NoQuickFix,
        Self::Terminal,
        Self::NewTerminal,
        Self::CloseTerminal,
        Self::TerminalCommand,
        Self::TerminalRunning,
        Self::TerminalKilled,
        Self::NoTerminals,
        Self::RunTask,
        Self::PaletteRequired,
        Self::PaletteChoose,
        Self::CommandLine,
        Self::CommandLinePrompt,
        Self::CommandLineHint,
        Self::CommandLineOffers,
        Self::CommandLineOptional,
        Self::CommandLinePick,
        Self::CommandLineValues,
        Self::KindString,
        Self::KindNumber,
        Self::KindInteger,
        Self::KindBoolean,
        Self::KindChoice,
        Self::KindJson,
        Self::KeyEscape,
        Self::KeyArrows,
        Self::KeyEnter,
        Self::Symbols,
        Self::File,
        Self::SymbolsAll,
        Self::NoSymbols,
        Self::SymbolFunction,
        Self::SymbolField,
        Self::SymbolConstant,
        Self::SymbolGlobal,
        Self::References,
        Self::RenameTo,
        Self::RenameFailed,
        Self::NoDefinition,
        Self::NoReferences,
        Self::NoCompletions,
        Self::Find,
        Self::Replace,
        Self::ReplaceAll,
        Self::FindNext,
        Self::FindPrevious,
        Self::MatchCase,
        Self::ProjectSearch,
        Self::SearchProject,
        Self::WholeWord,
        Self::UseRegex,
        Self::NoSearchMatch,
        Self::OpenExcerpt,
        Self::OpenAsMultibuffer,
        Self::Map,
        Self::NoMap,
        Self::Toolbar,
        Self::StatusBar,
        Self::LeftPanel,
        Self::RightPanel,
        Self::BottomPanel,
        Self::Centre,
        Self::MapView,
        Self::MapEditorView,
        Self::MapImportTexture,
        Self::MapTextureName,
        Self::MapDitherNone,
        Self::MapDitherDiffuse,
        Self::MapImportSave,
        Self::MapCheckLeaks,
        Self::MapPlayFromHere,
        Self::MapFlyLeak,
        Self::MapReviewHeading,
        Self::MapCompileProfile,
        Self::MapProfilePicker,
        Self::MapShowPortals,
        Self::MapRestoreBackup,
        Self::MapSealed,
        Self::MapBudgetHeading,
        Self::MapBudgetRest,
        Self::MapExitReached,
        Self::MapExitNotReached,
        Self::MapExitOutOfTime,
        Self::MapNoExit,
        Self::MapNoOccupant,
        Self::MapLayoutSingle,
        Self::MapLayoutInset,
        Self::MapLayoutDouble,
        Self::MapLayoutTriple,
        Self::MapLayoutQuad,
        Self::MapViewTop,
        Self::MapViewFront,
        Self::MapViewSide,
        Self::MapNoSelection,
        Self::MapChangedOnDisk,
        Self::MapReloadFromDisk,
        Self::MapKeepMine,
        Self::MapCompare,
        Self::MapRemoveKey,
        Self::MapNoSuchTarget,
        Self::MapNoSuchFile,
        Self::MapFileInProject,
        Self::MapFileInGame,
        Self::MapKey,
        Self::MapValue,
        Self::SuggestList,
        Self::MapCompileLabel,
        Self::MapColours,
        Self::MapPointKind,
        Self::MapBrushKind,
        Self::MapAddKey,
        Self::MapFilterEntities,
        Self::MapTextures,
        Self::MapFilterTextures,
        Self::MapTextureMissing,
        Self::MapNoPalette,
        Self::MapPlaceHint,
        Self::MapBrushClass,
        Self::MapLightsAll,
        Self::MapLinksAll,
        Self::MapLinksHint,
        Self::MapOutlineIdle,
        Self::PanelButtonHint,
        Self::MoveToLeftDock,
        Self::MoveToRightDock,
        Self::MoveToBottomDock,
        Self::MapToolSelect,
        Self::MapToolBrush,
        Self::MapToolClip,
        Self::MapToolVertex,
        Self::MapToolShape,
        Self::MapShapeHint,
        Self::ShapeCylinder,
        Self::ShapeCone,
        Self::ShapeArch,
        Self::ShapeUvSpheroid,
        Self::ShapeIcospheroid,
        Self::ShapeRock,
        Self::ShapeCurve,
        Self::ShapeStairs,
        Self::ShapeSpiralStairs,
        Self::MapShapeSides,
        Self::MapShapeCorners,
        Self::MapShapeEdges,
        Self::MapShapeSolid,
        Self::MapShapeHollow,
        Self::MapShapeWall,
        Self::MapClimbEast,
        Self::MapClimbWest,
        Self::MapClimbNorth,
        Self::MapClimbSouth,
        Self::MapBrushHint,
        Self::MapClipHint,
        Self::MapVertexHint,
        Self::MapToolMove,
        Self::MapToolMeasure,
        Self::MapMoveHint,
        Self::MapMeasureHint,
        Self::MapTextureLock,
        Self::MapAlignTexture,
        Self::MapTextureShift,
        Self::MapTextureRotate,
        Self::MapTextureScale,
        Self::MapPrefabs,
        Self::MapNoPrefabs,
        Self::MapPrefabHint,
        Self::MapPrefabName,
        Self::MapSavePrefab,
        Self::MapIssues,
        Self::MapCheckIssues,
        Self::MapIssuesHint,
        Self::MapNoIssues,
        Self::MapLogic,
        Self::MapFire,
        Self::MapFireHint,
        Self::MapFireNone,
        Self::MapFireStep,
        Self::MapFireStepHint,
        Self::MapCheckLogic,
        Self::MapCheckLogicHint,
        Self::MapBalance,
        Self::MapCount,
        Self::MapCountHint,
        Self::MapBalanceNone,
        Self::MapSingle,
        Self::MapBalanceShowHint,
        Self::MapBalanceRowHint,
        Self::MapBalanceMonsters,
        Self::MapBalanceMonsterHealth,
        Self::MapBalanceHealth,
        Self::MapBalanceArmour,
        Self::MapBalanceSecrets,
        Self::MapBalanceDamage,
        Self::MapBalanceRatio,
        Self::MapBalanceScope,
        Self::MapBalanceWholeMap,
        Self::MapBalanceSelection,
        Self::MapBalanceLayer,
        Self::MapLogicHint,
        Self::MapSearchQuery,
        Self::MapSearchSyntax,
        Self::MapFaces,
        Self::MapFacesHint,
        Self::MapUvFit,
        Self::MapUvLeft,
        Self::MapUvRight,
        Self::MapUvTop,
        Self::MapUvBottom,
        Self::MapUvCentre,
        Self::MapUvFlipS,
        Self::MapUvFlipT,
        Self::MapUvReset,
        Self::MapUvSnap,
        Self::MapCopyAlignment,
        Self::MapPasteAlignment,
        Self::MapKeepRight,
        Self::MapKeepLeft,
        Self::MapBrushes,
        Self::MapSubtract,
        Self::MapMerge,
        Self::MapDeleteBrush,
        Self::MapIntersect,
        Self::MapScaleBy,
        Self::MapScaleBrushes,
        Self::MapShearAlong,
        Self::MapShearBy,
        Self::MapShearBrushes,
        Self::MapShearFactor,
        Self::MapSweepStep,
        Self::MapAddStep,
        Self::MapSweep,
        Self::MapClearPath,
        Self::MapExtrude,
        Self::MapExtrudeDistance,
        Self::MapSplitFace,
        Self::MapSplitEdge,
        Self::MapOut,
        Self::MapChamfer,
        Self::MapChamferDistance,
        Self::MapAxisX,
        Self::MapAxisY,
        Self::MapAxisZ,
        Self::MapShow,
        Self::MapShowEvery,
        Self::MapSkillEasy,
        Self::MapSkillNormal,
        Self::MapSkillHard,
        Self::MapSkillNightmare,
        Self::MapCoop,
        Self::MapDeathmatch,
        Self::MapSpawnflags,
        Self::MapPick,
        Self::MapPickHint,
        Self::MapAngleUp,
        Self::MapAngleDown,
        Self::MapChoices,
        Self::MapFilterOutline,
        Self::MapDefaultLayer,
        Self::MapLayers,
        Self::MapLayerHidden,
        Self::MapLayerLocked,
        Self::MapLayerOmit,
        Self::MapHide,
        Self::MapIsolate,
        Self::MapLock,
        Self::MapShowAll,
        Self::MapUnlockAll,
        Self::CommandPalette,
        Self::HelpReadMore,
        Self::HelpToolbar,
        Self::HelpProject,
        Self::HelpSymbols,
        Self::HelpEntities,
        Self::HelpProperties,
        Self::HelpMapOutline,
        Self::HelpMapProperties,
        Self::HelpAgent,
        Self::HelpOutline,
        Self::HelpGit,
        Self::HelpProblems,
        Self::HelpConsole,
        Self::HelpDebugger,
        Self::HelpTerminal,
        Self::HelpEditor,
        Self::HelpSearch,
        Self::HelpGame,
        Self::HelpMapView,
        Self::HelpMapTextures,
        Self::HelpMapEntities,
        Self::HelpMapPrefabs,
        Self::HelpMapIssues,
        Self::HelpMapLogic,
        Self::HelpMapBalance,
        Self::HelpGameGuide,
        Self::HelpTextureImport,
        Self::PauseHint,
        Self::StepHint,
        Self::RestartHint,
        Self::ErrorCount,
        Self::WarningCount,
        Self::MapSelectHint,
        Self::MapViewTitle,
        Self::MapEntitiesTitle,
        Self::MapPropertiesTitle,
        Self::ZoomInMenu,
        Self::ZoomOutMenu,
        Self::ActualSizeMenu,
        Self::MapPanesPicker,
        Self::MapGrid,
        Self::MapCamera,
        Self::MapCameraSettings,
        Self::DegreesSuffix,
        Self::MapTurnBy,
        Self::MapTurn,
        Self::MapFlipX,
        Self::MapSelectSiblings,
        Self::MapGroup,
        Self::MapUngroup,
        Self::MapLinkDuplicate,
        Self::MapSeparate,
        Self::MapAddLayer,
        Self::MapExtractLinked,
        Self::MapCurrentLayer,
        Self::MapToolHull,
        Self::MapHullHint,
        Self::MapEveryWad,
        Self::MapWadPicker,
        Self::MapCreateBrushEntity,
        Self::MapMakeStructural,
        Self::MapCreatePointEntity,
        Self::MapMoveToLayer,
        Self::MapFlipY,
        Self::MapFlipZ,
        Self::MapResetZoom,
        Self::MapCameraFov,
        Self::MapCameraLookSpeed,
        Self::MapCameraPanSpeed,
        Self::MapCameraFlySpeed,
        Self::MapCameraInvertLook,
        Self::MapCameraInvertWheel,
        Self::CompassX,
        Self::CompassY,
        Self::CompassZ,
        Self::MapCameraHelp,
        Self::MapCameraX,
        Self::MapCameraY,
        Self::MapCameraZ,
        Self::MapGridPicker,
        Self::MapShowPicker,
        Self::MapShapeKind,
        Self::MapTextureShiftX,
        Self::MapTextureShiftY,
        Self::MapTextureScaleX,
        Self::MapTextureScaleY,
        Self::MapTextureRotation,
        Self::MapShadeLines,
        Self::MapShadeTextured,
        Self::MapShadeLit,
        Self::MapShadeLinesHint,
        Self::MapShadeTexturedHint,
        Self::MapShadeLitHint,
        Self::MapLitNone,
        Self::MapLitStale,
    ];

    /// The string as the start of a field's value, an axis's letter before its number:
    /// `X 128`.
    #[must_use]
    pub fn prefix(self) -> String {
        format!("{} ", self.get())
    }

    /// Why a command whose `precondition` is not met is disabled (UI-25).
    #[must_use]
    pub const fn unmet(precondition: Precondition) -> Self {
        match precondition {
            Precondition::Project => Self::UnmetProject,
            Precondition::Map => Self::UnmetMap,
            Precondition::Game => Self::UnmetGame,
            Precondition::PausedGame => Self::UnmetPausedGame,
            Precondition::ProjectGame => Self::UnmetProjectGame,
        }
    }

    /// The name of the kind of value a parameter of `kind` takes (L-119).
    #[must_use]
    pub const fn kind(kind: &FieldKind) -> Self {
        match kind {
            FieldKind::Text => Self::KindString,
            FieldKind::Number => Self::KindNumber,
            FieldKind::Integer => Self::KindInteger,
            FieldKind::Boolean => Self::KindBoolean,
            FieldKind::Choice(_) => Self::KindChoice,
            FieldKind::Json => Self::KindJson,
        }
    }

    /// The string, in English.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "the catalog: one arm per string, which the tests hold to Text::ALL"
    )]
    pub const fn get(self) -> &'static str {
        match self {
            Self::AppName => "QuakeC Studio",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Step => "Step",
            Self::RestartMap => "Restart map",
            Self::PreviewHost => "Preview host",
            Self::PreviewDocked => "docked right",
            Self::PreviewOwnWindow => "in its own window",
            Self::SymbolsOfFileHelp => "List the open file's symbols",
            Self::SymbolsOfProjectHelp => "List every symbol of the project",
            Self::MapLayerSettingHelp => "Click to switch it for this layer",
            Self::PreviewInTab => "in the Game tab",
            Self::PreviewPoppedOut => "popped out of the Game tab",
            Self::PreviewPopsOut => "pops out of the Game tab when played",
            Self::PopOut => "Pop Out",
            Self::PopIn => "Pop In",
            Self::PopOutHint => "Play the game in a window of its own, or back in the Game tab",
            Self::FullScreen => "Full Screen",
            Self::FullScreenHint => "Fill the screen with the game; again for a window",
            Self::PlayOptions => "Play options",
            Self::PlayOptionsHint => {
                "Single player, coop or deathmatch, with players on this computer and bots"
            }
            Self::LocalPlayers => "Players on this computer",
            Self::LocalPlayersNote => "Each player after the first plays in a window of its own.",
            Self::Bots => "Bots",
            Self::BotsNone => "None",
            Self::BotsNote => "Bots play any mod through its own QuakeC.",
            Self::BotSkill => "Bot skill",
            Self::BotSkillGame => "The game's skill",
            Self::GamePoppedOut => "The game is in its own window. Pop In brings it back here.",
            Self::PoppedGameTitle => "QuakeC Studio game",
            Self::SearchCommands => "Search commands",
            Self::Project => "Project",
            Self::Entities => "Entities",
            Self::Properties => "Properties",
            Self::Agent => "Agent",
            Self::Problems => "Problems",
            Self::Console => "Console",
            Self::Debugger => "Debugger",
            Self::Editor => "Editor",
            Self::Game => "Game",
            Self::NoProject => "No project open.",
            Self::UnmetProject => {
                "Needs an open project: open a folder or create a new project (project.open, project.new)."
            }
            Self::UnmetMap => "Needs an open map: open or create a map (map.open, map.new).",
            Self::UnmetGame => "Needs the game running: press Play (preview.play).",
            Self::UnmetPausedGame => "Needs the game paused: pause the game (preview.pause).",
            Self::UnmetProjectGame => {
                "Needs the open project's game running: open the game's project and press Play \
                 (preview.play)."
            }
            Self::PlayNeedsGameFiles => {
                "Needs Quake's files and a project: find Quake's files first, the Welcome page's \
                 first step, then open a folder or create a new project."
            }
            Self::NotPlaying => "Entities appear here while the game runs.",
            Self::NoAgent => "The agent is not set up yet.",
            Self::InlineEditPrompt => "Change the selection to\u{2026}",
            Self::AgentSettings => "Settings",
            Self::AgentTaskHint => "What should the agent do?",
            Self::AgentRun => "Start",
            Self::AgentProfile => "Profile",
            Self::AgentProfileAsk => "Ask",
            Self::AgentProfileWrite => "Write",
            Self::AgentProfileFull => "Full",
            Self::AgentAsks => "Allow the agent to run",
            Self::AgentAllowOnce => "Allow once",
            Self::AgentAlwaysAllow => "Always allow",
            Self::AgentDeny => "Deny",

            Self::AskAboutThis => "Ask about this",
            Self::ProviderAnthropic => "Anthropic",
            Self::ProviderOpenAi => "OpenAI-compatible",
            Self::ProviderOllama => "Ollama (local)",
            Self::AgentModel => "Model",
            Self::AgentBaseUrl => "Address (optional)",
            Self::AgentKey => "API key",
            Self::AgentKeyKept => "Kept in the system keychain, never in a file.",
            Self::Save => "Save",
            Self::AgentWorking => "Working\u{2026}",
            Self::AgentDone => "Done",
            Self::AgentNotDone => "Not done",
            Self::AgentRestore => "Restore checkpoint",
            Self::AgentChanges => "Proposed changes",
            Self::AgentAccept => "Accept",
            Self::AgentReject => "Reject",
            Self::AgentAcceptAll => "Accept all",
            Self::AgentRejectAll => "Reject all",
            Self::NoProblems => "No problems.",
            Self::FilterProblems => "Filter problems",
            Self::NoProblemsMatch => "No problems match the filter.",
            Self::NoFileOpen => "Open a file from the Project panel.",
            Self::GameStopped => "The preview host is not running.",
            Self::PreviewStopped => "Preview host stopped",
            Self::PreviewRunning => "Preview host running",
            Self::PreviewPaused => "Preview host paused",
            Self::PreviewNotAnswering => "Preview host not answering",
            Self::Playing => "Playing",
            Self::StopHint => "Stop the game",
            Self::Resume => "Resume",
            Self::Paused => "Paused",
            Self::ReloadFailed => "The reload failed; see the Console",
            Self::GameGuide => "Your Quake files",
            Self::GameFound => "Found Quake.",
            Self::GameSharewareOnly => {
                "Only the shareware episode is here. Play works on its maps; the rest of the game needs id1/pak1.pak."
            }
            Self::GameRereleaseOnly => {
                "Only the 2021 rerelease is here. A project for the original game needs the original's id1 folder."
            }
            Self::GameMissing => "No Quake files were found.",
            Self::GameBaseMissing => {
                "The game is here, but not the add-on the project is built on. Play needs its folder in the install."
            }
            Self::GameLacks => "Missing:",
            Self::GameHowMac => {
                "On a Mac: download GOG's Windows installer and extract it with innoextract, or download the game with steamcmd. Then choose the folder."
            }
            Self::GameHowDesktop => "Install Quake from Steam or GOG, then choose its folder.",
            Self::GameStores => "The Epic Games Store and Game Pass sell only the rerelease.",
            Self::GameInPlace => "The files are read where they are, never copied.",
            Self::ChooseGameFolder => "Choose folder",
            Self::ChooseGameTitle => "Choose your Quake folder",
            Self::ChooseHexen2Title => "Choose your Hexen II folder",
            Self::NotNow => "Not now",
            Self::GameFilesMenu => "Quake Files\u{2026}",
            Self::ExportModMenu => "Export Mod\u{2026}",
            Self::RevertFileMenu => "Revert File",
            Self::ExportedTo => "Exported for players to",
            Self::WouldReset => "Reloading would reset",
            Self::ReloadAnyway => "Reload anyway",
            Self::FilterEntities => "Filter by classname or number",
            Self::NoClassname => "(no classname)",
            Self::Live => "live",
            Self::NothingSelected => "Select an entity in the Entities list.",
            Self::ReadOnlyWhilePlaying => "Read only while playing. Pause to edit.",
            Self::NextEditAccept => "Tab to accept",
            Self::NextEditLeft => "left",
            Self::NextEditLine => "line",
            Self::OpenSpawnFunction => "Open its spawn function",
            Self::EditFailed => "The game did not take the change; see the log",
            Self::SentOnResume => "edited, sent to the game on Resume",
            Self::CallStack => "Call stack",
            Self::Watches => "Variables and watches",
            Self::Breakpoints => "Breakpoints",
            Self::BreakpointAt => "Breakpoint at",
            Self::AddWatch => "Add a watch, for example self.owner.health",
            Self::StepIn => "Step in",
            Self::StepOver => "Step over",
            Self::StepOut => "Step out",
            Self::EngineFrame => "engine",
            Self::ConsoleCommand => "Console command, for example impulse 9",
            Self::ConsoleOfferCommand => "command",
            Self::ConsoleOfferSetting => "setting",
            Self::ConsoleOfferLevel => "level",
            Self::NoBreakpoints => "Click a line number to set a breakpoint.",
            Self::NotStopped => {
                "The call stack and watches show when the game stops at a breakpoint or a step."
            }
            Self::NotRead => "not read",
            Self::Remove => "\u{d7}",
            Self::FilterConsole => "Filter the console",
            Self::ConsolePrompt => "]",
            Self::UnsavedMark => "\u{25cf}",
            Self::CloseTabHint => "Close the tab; its unsaved edits are kept",
            Self::ModifiedMark => "M",
            Self::HideApp => "Hide QuakeC Studio",
            Self::QuitApp => "Quit QuakeC Studio",
            Self::CutMenu => "Cut",
            Self::CopyMenu => "Copy",
            Self::PasteMenu => "Paste",
            Self::SelectAllMenu => "Select All",
            Self::GoMenu => "Go",
            Self::WindowMenu => "Window",
            Self::HelpMenu => "Help",
            Self::PaletteMenu => "Command Palette\u{2026}",
            Self::FileFinderMenu => "Go to File\u{2026}",
            Self::AboutTitle => "About QuakeC Studio",
            Self::AboutIcon => "The QuakeC Studio icon",
            Self::AboutCopyright => "Copyright (C) 2026 QuakeC Studio contributors",
            Self::AboutLicense => {
                "Free software under the GNU General Public License, version 3 or later, \
                 with no warranty"
            }
            Self::AboutSite => "Website",
            Self::AboutSource => "Source code",
            Self::AboutClose => "OK",
            Self::UpdateTitle => "Software Update",
            Self::UpdateChecking => "Checking for updates\u{2026}",
            Self::UpdateNoAnswer => "the check ended without an answer",
            Self::UpdateItemHint => "Show how to update",
            Self::UpdateCopy => "Copy Command",
            Self::UpdateDownload => "Download",
            Self::UpdateReleaseNotes => "Release Notes",
            Self::UpdateSkip => "Skip This Version",
            Self::UpdateLater => "Not Now",
            Self::UpdateViaHomebrew => "Installed with Homebrew. To update:",
            Self::UpdateViaMacPackage => {
                "Installed from the macOS package. Download the new one to update."
            }
            Self::UpdateViaMsi => {
                "Installed with the Windows installer. To update with winget, or download the new installer if winget does not have this release yet:"
            }
            Self::UpdateViaZip => "Running from the portable zip. Download the new one to update.",
            Self::UpdateViaDeb => "Installed from the .deb package. To update:",
            Self::UpdateViaRpm => "Installed from the .rpm package. To update:",
            Self::UpdateViaAppImage => "Running from the AppImage. Download the new one to update.",
            Self::UpdateViaFlatpak => {
                "Installed from the Flatpak bundle. Download the new one to update."
            }
            Self::UpdateViaSource => {
                "This build was not installed from a package. The release's page has the packages."
            }
            Self::ReviewMark => "R",
            Self::ReviewMarkName => "edits to review",
            Self::ReviewWaitingHint => "Open the first edit waiting for review",
            Self::PathSeparator => " / ",
            Self::FileFinder => "File finder",
            Self::SearchFiles => "Search files by name",
            Self::NoFileMatch => "No file matches.",
            Self::OpenFolderMenu => "Open Folder\u{2026}",
            Self::OpenFolderTitle => "Open a QuakeC project folder",
            Self::OpenFolderButton => "Open Folder",
            Self::NewProjectMenu => "New Project\u{2026}",
            Self::NewRandomMapMenu => "New Random Map",
            Self::RandomMapUnsaved => "Save the open map first: a new map takes its place.",
            Self::NewRandomMapHow => {
                "Makes a level of several rooms with monsters, weapons and an exit, in the project's maps folder."
            }
            Self::NewProjectHeading => "New project",
            Self::NewProjectWhich => "Which game is the mod for?",
            Self::GameOriginal => "Original Quake",
            Self::GameOriginalFrom => "Starts from id's QuakeC 1.01.",
            Self::GameRerelease => "Quake rerelease (2021)",
            Self::GameRereleaseFrom => "Starts from the rerelease's QuakeC.",
            Self::GameQuakeWorld => "QuakeWorld",
            Self::GameQuakeWorldFrom => "Starts empty, with a progs.src that writes qwprogs.dat.",
            Self::GameHexen2 => "Hexen II",
            Self::GameHexen2From => "Starts empty, with a progs.src that writes progs.dat.",
            Self::PlaysFrom => "Plays from",
            Self::NoInstallFound => "No install found",
            Self::ChangeInstall => "Change\u{2026}",
            Self::GameQuestionHeading => "Which game is this project for?",
            Self::GameQuestionWhy => {
                "QuakeC Studio picked these from the project's files. Check them below. Saving \
                 writes them to quakec.toml."
            }
            Self::DialectQuestion => "Dialect",
            Self::NewProjectBuiltOn => "Built on",
            Self::AddOnNone => "The game alone",
            Self::AddOnHipnotic => "Scourge of Armagon",
            Self::AddOnRogue => "Dissolution of Eternity",
            Self::AddOnMg1 => "Dimension of the Machine",
            Self::AddOnMg3 => "Dawn of the Machine",
            Self::AddOnCtf => "Capture the Flag",
            Self::AddOnDopa => "Dimension of the Past",
            Self::AddOnQ64 => "Quake 64",
            Self::AddOnPortals => "Portal of Praevus",
            Self::PlayInstalledMenu => "Play Installed Game\u{2026}",
            Self::PlayInstalledHeading => "Play an installed game",
            Self::PlayInstalledWhy => {
                "Starts a game installed on this machine, with no project. Nothing is built or \
                 copied, and nothing is written into the install but the game's own saves."
            }
            Self::PlayInstalledBase => "The game itself",
            Self::PlayInstalledAddOns => "Mission packs and add-ons",
            Self::PlayInstalledMods => "Mods",
            Self::PlayInstalledMap => "Start on map",
            Self::PlayInstalledMapHint => "The game's own first map when empty",
            Self::PlayInstalledEngine => "Play as engine",
            Self::PlayInstalledEngineMadeFor => "The one the game was made for",
            Self::PlayInstalledNone => {
                "No install of Quake or Hexen II was found. Set up Quake's files first, from \
                 the Welcome page or File, Quake Files."
            }
            Self::AddOnFrom => "An add-on's mod starts from its QuakeC and plays over it.",
            Self::NewProjectChoose => "Choose Folder\u{2026}",
            Self::NewProjectTitle => "Name the new project's folder",
            Self::RecentProjects => "Recent projects",
            Self::ForgetRecentHelp => "Remove from recent projects",
            Self::PlayModule => "Module",
            Self::PlayModuleHint => "The module Play builds and runs",
            Self::WelcomeTitle => "Welcome to QuakeC Studio",
            Self::WelcomeTagline => "Write QuakeC, press Play, and see it run in Quake.",
            Self::WelcomeGame => "Find Quake's files",
            Self::WelcomeGameWhy => "Play runs your mod in your own copy of Quake.",
            Self::WelcomeGameButton => "Set Up Quake Files\u{2026}",
            Self::WelcomeProject => "Start a project",
            Self::WelcomeProjectHow => {
                "A new project is a copy of the game's QuakeC, ready to change; or open a mod you have."
            }
            Self::WelcomePlay => "Press Play",
            Self::WelcomePlayHow => {
                "Play builds your mod and starts the game. While it runs, each save reloads your code in it."
            }
            Self::WelcomePalette => "Search every command",
            Self::WelcomeGuide => "Read the user guide",
            Self::WelcomeFirst => "1",
            Self::WelcomeSecond => "2",
            Self::WelcomeThird => "3",
            Self::FolderGone => "The folder is no longer there:",
            Self::NotYetAvailable => "Not available yet",
            Self::ViewMenu => "View",
            Self::ToggleLeftPanel => "Project and Entities",
            Self::ToggleRightPanel => "Properties and Agent",
            Self::ToggleBottomPanel => "Problems, Console and Debugger",
            Self::LoggingOff => "logging is off",
            Self::PaletteMove => "move",
            Self::PaletteRun => "run",
            Self::PaletteRunButton => "Run",
            Self::PaletteClose => "close",
            Self::PaletteCancel => "Cancel",
            Self::PaletteNoMatch => "No command matches.",
            Self::AgentNoThread => "That thread is gone.",
            Self::AgentFollow => "Follow the agent",
            Self::AgentHistory => "History",
            Self::AgentHistorySearch => "Search threads",
            Self::AgentHistoryBack => "Back",
            Self::AgentNoHistory => "No thread has ended in this project yet.",
            Self::AgentCheckpoint => "Checkpoint",
            Self::AgentSummaries => "Summaries of compacted turns",
            Self::AgentEdit => "Edit",
            Self::AgentRunAgain => "Run again from here",
            Self::AgentQueue => "Queue",
            Self::AgentQueueHint => "A message for its next turn",
            Self::AgentScreenshot => "Attach screenshot",
            Self::AgentImage => "An image, given as context",
            Self::ExplainMenu => "What Does This Code Do?",
            Self::ExplainAsk => {
                "What does this code do? Explain it in plain, simple language. Do not change anything."
            }
            Self::AgentUseClaude => "Use Claude Code",
            Self::AgentClaudeCode => "Claude Code",
            Self::AgentClaudeNeeds => "Needs Node 22 or later and the claude command, signed in.",
            Self::AgentOrProvider => "Or use a model provider:",
            Self::AgentStop => "Stop",
            Self::AgentStarting => "Starting the agent\u{2026}",
            Self::AgentStopped => "Stopped",
            Self::AgentStopping => "Stopping\u{2026} Stop again to end the agent.",
            Self::AgentHitLimit => "The agent reached its limit for one turn.",
            Self::AgentRefused => "The agent declined to go on.",
            Self::AgentExited => "The agent's program ended.",
            Self::AgentVersion => {
                "The agent speaks a version of the Agent Client Protocol this app does not:"
            }
            Self::AgentOutside => "The file is outside the project.",
            Self::AgentUnread => "The file's text could not be read.",
            Self::Git => "Git",
            Self::Branch => "Branch",
            Self::NewBranchName => "New branch name",
            Self::CreateBranch => "Create branch",
            Self::Refresh => "Refresh",
            Self::NotARepository => "The project is not in a git repository.",
            Self::Changes => "Changes",
            Self::NoChanges => "No changes since the last commit.",
            Self::Commit => "Commit",
            Self::CommitMessage => "Commit message",
            Self::Stage => "Stage",
            Self::Unstage => "Unstage",
            Self::StageHunk => "Stage hunk",
            Self::UnstageHunk => "Unstage hunk",
            Self::KeepOurs => "Keep ours",
            Self::KeepTheirs => "Keep theirs",
            Self::KeepBoth => "Keep both",
            Self::History => "History of the open file",
            Self::ShowBlame => "Show blame",
            Self::HideBlame => "Hide blame",
            Self::GoToSymbol => "Go to a symbol in the file",
            Self::TabSwitcher => "Switch to an open file",
            Self::Outline => "Outline",
            Self::NoOutline => "No symbols in this file.",
            Self::SecondPane => "Second editor pane",
            Self::QuickFixes => "Quick fixes",
            Self::NoQuickFix => "No quick fix here.",
            Self::Terminal => "Terminal",
            Self::NewTerminal => "New terminal",
            Self::CloseTerminal => "Close",
            Self::TerminalCommand => "Type a command for the shell",
            Self::TerminalRunning => "Running",
            Self::TerminalKilled => "Ended by a signal",
            Self::NoTerminals => {
                "No terminal is open. Run a task from the command palette, or open a new terminal."
            }
            Self::RunTask => "Run task",
            Self::PaletteRequired => "required",
            Self::PaletteChoose => "Choose…",
            Self::CommandLine => "Command line",
            Self::CommandLinePrompt => "Command:",
            Self::CommandLineHint => "Type / to list commands; Tab completes, Enter runs",
            Self::CommandLineOffers => "Commands",
            Self::CommandLineOptional => "Enter for none",
            Self::CommandLineValues => "Values",
            Self::KindString => "text",
            Self::KindNumber => "a number",
            Self::KindInteger => "a whole number",
            Self::KindBoolean => "yes or no",
            Self::KindChoice => "one of the values listed",
            Self::KindJson => "a JSON value",
            Self::CommandLinePick => "Type it, or click it in the map view",
            Self::KeyEscape => "esc",
            Self::KeyArrows => "\u{2191}\u{2193}",
            Self::KeyEnter => "enter",
            Self::Symbols => "Symbols",
            Self::File => "File",
            Self::SymbolsAll => "All",
            Self::NoSymbols => "No symbols.",
            Self::SymbolFunction => "function",
            Self::SymbolField => "field",
            Self::SymbolConstant => "constant",
            Self::SymbolGlobal => "global",
            Self::References => "References",
            Self::RenameTo => "Rename to",
            Self::RenameFailed => "This name cannot be renamed to that.",
            Self::NoDefinition => "No definition found.",
            Self::NoReferences => "No references found.",
            Self::NoCompletions => "No completions.",
            Self::Find => "Find",
            Self::Replace => "Replace",
            Self::ReplaceAll => "Replace all",
            Self::FindNext => "Next",
            Self::FindPrevious => "Previous",
            Self::MatchCase => "Match case",
            Self::ProjectSearch => "Search",
            Self::SearchProject => "Search the project",
            Self::WholeWord => "Whole word",
            Self::UseRegex => "Regular expression",
            Self::NoSearchMatch => "Nothing found.",
            Self::OpenExcerpt => "Open",
            Self::OpenAsMultibuffer => "Open as excerpts",
            Self::Map => "Map",
            Self::NoMap => "No map open.",
            Self::Toolbar => "Toolbar",
            Self::StatusBar => "Status bar",
            Self::LeftPanel => "Left panel: Project and Entities",
            Self::RightPanel => "Right panel: Properties and Agent",
            Self::BottomPanel => "Bottom panel: Problems, Console and Debugger",
            Self::Centre => "Centre: Editor, Game and Map",
            Self::MapView => "Map view: drag to turn, scroll to move",
            Self::MapImportTexture => "Import texture",
            Self::MapTextureName => "Name",
            Self::MapDitherNone => "Nearest colour",
            Self::MapDitherDiffuse => "Dither",
            Self::MapImportSave => "Import",
            Self::MapCheckLeaks => "Check for leaks",
            Self::MapPlayFromHere => "Play from here",
            Self::MapFlyLeak => "Fly along the leak",
            Self::MapReviewHeading => "Map changes to review",
            Self::MapCompileProfile => "Compile",
            Self::MapProfilePicker => "Compile profile",
            Self::MapShowPortals => "Show portals",
            Self::MapRestoreBackup => "Restore the newest backup",
            Self::MapSealed => "The map is sealed: no entity is in reach of the void.",
            Self::MapBudgetHeading => "Engine limits",
            Self::MapBudgetRest => "The other limits",
            Self::MapExitReached => "A player can reach the exit from the start.",
            Self::MapExitNotReached => {
                "No exit is reached from the start: the map cannot be finished."
            }
            Self::MapExitOutOfTime => {
                "A player was still looking for the exit after 30 minutes of play."
            }
            Self::MapNoExit => "The map has no exit (trigger_changelevel) to reach.",
            Self::MapNoOccupant => {
                "No entity stands in empty space, so the map cannot be checked for leaks."
            }
            Self::MapEditorView => {
                "Map editor: right-drag to look, middle-drag to pan, W A S D Q X to fly, click to select"
            }
            Self::MapLayoutSingle => "3D",
            Self::MapLayoutInset => "3D + top",
            Self::MapLayoutDouble => "2 views",
            Self::MapLayoutTriple => "3 views",
            Self::MapLayoutQuad => "4 views",
            Self::MapViewTop => "Top",
            Self::MapViewFront => "Front",
            Self::MapViewSide => "Side",
            Self::MapNoSelection => "Select an entity in the map to edit its keys.",
            Self::MapChangedOnDisk => {
                "Another program changed this map. Your unsaved edits are kept until you choose."
            }
            Self::MapReloadFromDisk => "Reload from disk",
            Self::MapKeepMine => "Keep mine",
            Self::MapCompare => "Compare",
            Self::MapRemoveKey => "Remove",
            Self::MapNoSuchTarget => "No entity has this targetname yet",
            Self::MapNoSuchFile => "No file of this name in the project or the game",
            Self::MapFileInProject => "in the project",
            Self::MapFileInGame => "in the game",
            Self::MapKey => "New key",
            Self::MapValue => "Its value",
            Self::SuggestList => "Suggestions",
            Self::MapCompileLabel => "Compile with",
            Self::MapColours => "Colours",
            Self::MapPointKind => "point entity",
            Self::MapBrushKind => "brush entity",
            Self::MapAddKey => "Add key",
            Self::MapFilterEntities => "Filter entities",
            Self::MapTextures => "Textures",
            Self::MapFilterTextures => "Filter textures",
            Self::MapTextureMissing => "No WAD the map names holds this texture",
            Self::MapNoPalette => "No game palette",
            Self::MapPlaceHint => "Drag into the map to place",
            Self::MapBrushClass => "A brush entity: made from brushes",
            Self::MapLightsAll => "Every light",
            Self::MapLinksAll => "Every link",
            Self::MapLinksHint => "draws every entity's links; off, only the selection's",
            Self::PanelButtonHint => {
                "shows it; click again to hide its dock; right-click to move it to another dock"
            }
            Self::MoveToLeftDock => "Move to the left dock",
            Self::MoveToRightDock => "Move to the right dock",
            Self::MoveToBottomDock => "Move to the bottom dock",
            Self::MapOutlineIdle => {
                "Open a map in the Map tab to see its layers, groups and entities."
            }
            Self::MapToolSelect => "Select",
            Self::MapToolBrush => "Brush",
            Self::MapToolClip => "Clip",
            Self::MapToolVertex => "Vertex",
            Self::MapToolShape => "Shape",
            Self::MapShapeHint => "Drag a box to fill it with the shape",
            Self::MapToolHull => "Hull",
            Self::MapHullHint => {
                "Click points on the map; Return makes the convex brush around them"
            }
            Self::ShapeCylinder => "Cylinder",
            Self::ShapeCone => "Cone",
            Self::ShapeArch => "Arch",
            Self::ShapeUvSpheroid => "UV sphere",
            Self::ShapeIcospheroid => "Icosphere",
            Self::ShapeRock => "Rock",
            Self::ShapeCurve => "Scalable curve",
            Self::ShapeStairs => "Stairs",
            Self::ShapeSpiralStairs => "Spiral stairs",
            Self::MapShapeSides => "Sides",
            Self::MapShapeCorners => "Corners on circle",
            Self::MapShapeEdges => "Edges on circle",
            Self::MapShapeSolid => "Solid",
            Self::MapShapeHollow => "Hollow",
            Self::MapShapeWall => "Wall",
            Self::MapClimbEast => "East",
            Self::MapClimbWest => "West",
            Self::MapClimbNorth => "North",
            Self::MapClimbSouth => "South",
            Self::MapBrushHint => "Drag on the ground to draw a box",
            Self::MapClipHint => "Select a brush, then drag the cut line",
            Self::MapVertexHint => {
                "Select a brush, then drag a corner; Ctrl+click (Cmd on macOS) corners to move several, or pick two for an edge"
            }
            Self::MapToolMove => "Move",
            Self::MapToolMeasure => "Measure",
            Self::MapMoveHint => "Select brushes, then drag to move them",
            Self::MapMeasureHint => "Drag from one point to another",
            Self::MapTextureLock => "Texture lock",
            Self::MapAlignTexture => "Align",
            Self::MapTextureShift => "Shift",
            Self::MapTextureRotate => "Rotate",
            Self::MapTextureScale => "Scale",
            Self::MapPrefabs => "Prefabs",
            Self::MapNoPrefabs => "No prefabs in the project's prefabs folder",
            Self::MapPrefabHint => "Drag a prefab into the view to copy it in",
            Self::MapPrefabName => "Prefab name",
            Self::MapSavePrefab => "Save as prefab",
            Self::MapIssues => "Issues",
            Self::MapCheckIssues => "Check map",
            Self::MapIssuesHint => "Check the map to list its issues",
            Self::MapNoIssues => "The map has no issues",
            Self::MapLogic => "Logic",
            Self::MapFire => "Fire",
            Self::MapFireHint => {
                "Runs the selected entity's use, or its touch, with your mod's QuakeC and lists what happened. Changes nothing in the map or a running game."
            }
            Self::MapFireNone => "Select an entity and choose Fire to see what its targets do",
            Self::MapFireStep => "events shown",
            Self::MapFireStepHint => {
                "Steps through the trace: the map view lights the links fired so far"
            }
            Self::MapCheckLogic => "Check logic",
            Self::MapCheckLogicHint => {
                "Fires every entity that has targets and lists the chains that cannot work"
            }
            Self::MapBalance => "Balance",
            Self::MapCount => "Count",
            Self::MapCountHint => {
                "Spawns the map with your mod's QuakeC on every skill and counts its monsters, \
                 ammo, health, armour and secrets"
            }
            Self::MapBalanceNone => {
                "Count to see the map's monsters, ammo, health and armour on each skill"
            }
            Self::MapSingle => "Single player",
            Self::MapBalanceShowHint => "Shows the map as the game spawns it on this skill",
            Self::MapBalanceRowHint => "Selects these entities",
            Self::MapBalanceMonsters => "Monsters",
            Self::MapBalanceMonsterHealth => "Monster health",
            Self::MapBalanceHealth => "Health",
            Self::MapBalanceArmour => "Armour",
            Self::MapBalanceSecrets => "Secrets",
            Self::MapBalanceDamage => "Ammo damage",
            Self::MapBalanceRatio => "Damage per monster health",
            Self::MapBalanceScope => "Counted over",
            Self::MapBalanceWholeMap => "Whole map",
            Self::MapBalanceSelection => "Selection",
            Self::MapBalanceLayer => "Layer",
            Self::MapLogicHint => "Check logic to list what only running the map shows",
            Self::MapSearchQuery => "Search: text or a query",
            Self::MapSearchSyntax => {
                "Text finds names, classnames, keys, values, textures and layer and group names. \
                 A query, as TrenchBroom's: fields type, name, classname, properties, entity, \
                 materials, material, normal, tags, bounds, center, layerName, groupName, \
                 visible, locked; == != < <= > >= && || ! + - * /; is, like (* ? %), contains, \
                 in, distanceTo, intersects, vec(x, y, z), bbox(min, max). For example: \
                 classname is \"light\" && properties.light > 300, material like \"sky*\"."
            }
            Self::MapFaces => "Faces",
            Self::MapFacesHint => {
                "Alt-click faces to edit their textures. Drag the view to shift, Shift-drag to rotate, Cmd-drag (Ctrl-drag off macOS) to scale"
            }
            Self::MapUvFit => "Fit",
            Self::MapUvLeft => "Justify left",
            Self::MapUvRight => "Justify right",
            Self::MapUvTop => "Justify top",
            Self::MapUvBottom => "Justify bottom",
            Self::MapUvCentre => "Centre",
            Self::MapUvFlipS => "Flip S",
            Self::MapUvFlipT => "Flip T",
            Self::MapUvReset => "Reset",
            Self::MapUvSnap => "Snap to corner",
            Self::MapCopyAlignment => "Copy alignment",
            Self::MapPasteAlignment => "Paste alignment",
            Self::MapKeepRight => "Keep right",
            Self::MapKeepLeft => "Keep left",
            Self::MapBrushes => "Brushes",
            Self::MapSubtract => "Subtract",
            Self::MapMerge => "Merge",
            Self::MapDeleteBrush => "Delete brush",
            Self::MapIntersect => "Intersect",
            Self::MapScaleBy => "Scale by",
            Self::MapScaleBrushes => "Scale brushes",
            Self::MapShearAlong => "Shear along",
            Self::MapShearBy => "by",
            Self::MapShearBrushes => "Shear brushes",
            Self::MapShearFactor => "Shear factor",
            Self::MapSweepStep => "Sweep step",
            Self::MapAddStep => "Add step",
            Self::MapSweep => "Sweep",
            Self::MapClearPath => "Clear path",
            Self::MapExtrude => "Extrude",
            Self::MapExtrudeDistance => "Extrude distance",
            Self::MapSplitFace => "Split face",
            Self::MapSplitEdge => "Split edge",
            Self::MapOut => "Out",
            Self::MapChamfer => "Chamfer",
            Self::MapChamferDistance => "Distance",
            Self::MapAxisX => "x",
            Self::MapAxisY => "y",
            Self::MapAxisZ => "z",
            Self::MapShow => "Show",
            Self::MapShowEvery => "Every entity",
            Self::MapSkillEasy => "Easy",
            Self::MapSkillNormal => "Normal",
            Self::MapSkillHard => "Hard",
            Self::MapSkillNightmare => "Nightmare",
            Self::MapCoop => "Coop",
            Self::MapDeathmatch => "Deathmatch",
            Self::MapSpawnflags => "Spawn flags",
            Self::MapPick => "Pick",
            Self::MapPickHint => {
                "Click the entity in the map to fire; or Alt-drag from the selection onto it"
            }
            Self::MapAngleUp => "Up",
            Self::MapAngleDown => "Down",
            Self::MapChoices => "Values in the map",
            Self::MapFilterOutline => "Filter the map",
            Self::MapDefaultLayer => "Default layer",
            Self::MapLayers => "Layers",
            Self::MapLayerHidden => "Hidden",
            Self::MapLayerLocked => "Locked",
            Self::MapLayerOmit => "Not exported",
            Self::MapHide => "Hide",
            Self::MapIsolate => "Isolate",
            Self::MapLock => "Lock",
            Self::MapShowAll => "Show all",
            Self::MapUnlockAll => "Unlock all",
            Self::CommandPalette => "Command palette",
            Self::HelpReadMore => "Read more in the user guide",
            Self::HelpToolbar => {
                "Play builds your mod and starts the game; while it runs, each save reloads the new code in it. Pause, Step and Restart map act on the running game."
            }
            Self::HelpProject => {
                "The files your project compiles, in the order the compiler reads them. Click one to open it."
            }
            Self::HelpSymbols => {
                "The open file's functions, globals and fields; All lists every file's. Click one to go to it."
            }
            Self::HelpEntities => {
                "Every entity in the running game, grouped by classname. Click one to see its fields in Properties."
            }
            Self::HelpProperties => {
                "The selected entity's fields. Pause the game to edit them; the new values reach the game when you resume."
            }
            Self::HelpMapOutline => {
                "The open map's layers and entities. Click one to select it in the view."
            }
            Self::HelpMapProperties => {
                "The compile controls, then the selection's keys: edit a value in place, add a key its QuakeC class reads, or pick an entity to target in the view."
            }
            Self::HelpAgent => {
                "Ask the built-in agent to do a task in your project, then review each change before you keep it. It sends nothing anywhere until you set up a provider."
            }
            Self::HelpOutline => "The open file's definitions, in order. Click one to go to it.",
            Self::HelpGit => {
                "What changed since the last commit: stage a file or one hunk of it, write a message and commit. Switch or create branches, and see who last changed each line."
            }
            Self::HelpProblems => {
                "Every error and warning in the project, checked as you type. Click one to go to its place."
            }
            Self::HelpConsole => {
                "What the running game prints. Type a console command, such as impulse 9, in the box to send it to the game."
            }
            Self::HelpDebugger => {
                "Click a line number in the editor to set a breakpoint. When the game stops there, the call stack and your watches show here, and you can step through the code."
            }
            Self::HelpTerminal => {
                "Shells and tasks run in your project's folder, each in a tab of its own with its output."
            }
            Self::HelpEditor => {
                "Your QuakeC, each name coloured by what it is. F12 goes to a definition, Shift+F12 lists its references and F2 renames it everywhere."
            }
            Self::HelpSearch => {
                "Search the whole project. Each result is shown in its file with a line around it, and can be edited in place or replaced in every file at once."
            }
            Self::HelpGame => {
                "The running game. Play starts it and each save reloads your code in it; pause it and click an entity to select it."
            }
            Self::HelpMapView => {
                "Select picks entities and brushes. Brush, Shape, Clip, Vertex and Move make and change brushes, and Measure reads a distance. Drag the view to turn, and fly with W, A, S, D, Q and X."
            }
            Self::HelpMapTextures => {
                "Click a texture to choose it, then Apply paints the selected brushes with it. Drop a PNG on the window to import it into the project's WAD."
            }
            Self::HelpMapEntities => {
                "The entity classes your mod's QuakeC defines. Drag one into the view to place it."
            }
            Self::HelpMapPrefabs => {
                "Brushes and entities kept to use again. Drag one into the view to copy it in; Save as prefab in Properties keeps the selection."
            }
            Self::HelpMapBalance => {
                "Count spawns the map with your mod's QuakeC on each skill and lists, a column a skill, its monsters by class with the health your code gives them, the weapons, the ammo with the damage id's weapons do with it, the health, armour and secrets, and the damage over the monsters' health. A row's name selects its entities; a skill's heading shows the map as that skill spawns it. Counted over chooses the whole map, the entities selected when you pressed Count, or one layer or group."
            }
            Self::HelpMapLogic => {
                "Fire runs the selected entity's use, or its touch, in the simulation with your mod's QuakeC and lists what happened in order: a click on a step selects its entity. Check logic fires every entity that has targets and lists the chains that cannot work."
            }
            Self::HelpMapIssues => {
                "Check map lists the map's problems against your mod's QuakeC: a key no field of its class reads, or a texture no WAD holds."
            }
            Self::HelpGameGuide => {
                "QuakeC Studio reads your own copy of Quake where it is installed and never copies it. Choose the folder that holds id1."
            }
            Self::HelpTextureImport => {
                "The picture's colours are matched to Quake's palette, by nearest colour or dithered, and the texture is written into your project's own WAD."
            }
            Self::PauseHint => "Pause the game between frames",
            Self::StepHint => "Run one server frame of the paused game",
            Self::RestartHint => "Start the running map again",
            Self::ErrorCount => "Errors",
            Self::WarningCount => "Warnings",
            Self::MapSelectHint => {
                "Click an entity or brush to select it; drag to move entities and Alt-drag to link them"
            }
            Self::MapViewTitle => "Map view",
            Self::MapEntitiesTitle => "Entity classes",
            Self::MapPropertiesTitle => "Map properties",
            Self::ZoomInMenu => "Zoom In",
            Self::ZoomOutMenu => "Zoom Out",
            Self::ActualSizeMenu => "Actual Size",
            Self::MapPanesPicker => "Map view layout",
            Self::MapGrid => "Grid",
            Self::MapCamera => "Camera",
            Self::MapCameraSettings => "Camera settings",
            Self::DegreesSuffix => "°",
            Self::MapTurnBy => "Degrees to turn the selection by",
            Self::MapTurn => "Turn",
            Self::MapFlipX => "Flip x",
            Self::MapSelectSiblings => "Select siblings",
            Self::MapGroup => "Group",
            Self::MapUngroup => "Ungroup",
            Self::MapLinkDuplicate => "Linked duplicate",
            Self::MapSeparate => "Separate",
            Self::MapAddLayer => "Add layer",
            Self::MapExtractLinked => "Extract into linked groups",
            Self::MapCurrentLayer => "New objects in",
            Self::MapEveryWad => "Every WAD",
            Self::MapWadPicker => "WAD shown",
            Self::MapCreateBrushEntity => "Create brush entity",
            Self::MapMakeStructural => "Make structural",
            Self::MapCreatePointEntity => "Create point entity",
            Self::MapMoveToLayer => "Move to layer",
            Self::MapFlipY => "Flip y",
            Self::MapFlipZ => "Flip z",
            Self::MapResetZoom => "Reset zoom",
            Self::MapCameraFov => "Field of view",
            Self::MapCameraLookSpeed => "Look speed",
            Self::MapCameraPanSpeed => "Pan speed",
            Self::MapCameraFlySpeed => "Fly speed",
            Self::MapCameraInvertLook => "Invert the vertical look",
            Self::MapCameraInvertWheel => "Invert the wheel",
            Self::CompassX => "X",
            Self::CompassY => "Y",
            Self::CompassZ => "Z",
            Self::MapCameraHelp => "Where the 3D camera stands: type or drag a value to move it",
            Self::MapCameraX => "Camera x",
            Self::MapCameraY => "Camera y",
            Self::MapCameraZ => "Camera z",
            Self::MapGridPicker => {
                "The grid drawing and moving snap to, in units: + and - halve or double it, 1 \
                 to 9 set 1 to 256"
            }
            Self::MapShowPicker => "Show entities",
            Self::MapShapeKind => "Shape kind",
            Self::MapTextureShiftX => "Texture shift X",
            Self::MapTextureShiftY => "Texture shift Y",
            Self::MapTextureScaleX => "Texture scale X",
            Self::MapTextureScaleY => "Texture scale Y",
            Self::MapTextureRotation => "Texture rotation",
            Self::MapShadeLines => "Lines",
            Self::MapShadeTextured => "Textured",
            Self::MapShadeLit => "Lit",
            Self::MapShadeLinesHint => "Brushes as their edges",
            Self::MapShadeTexturedHint => {
                "Brush faces with their textures, shaded by the way they face"
            }
            Self::MapShadeLitHint => {
                "The last compile's light and coloured light on the map's textures"
            }
            Self::MapLitNone => "Compile the map to see it lit.",
            Self::MapLitStale => "Lit shows the last compile; the map has changed since.",
        }
    }
}

/// The palette's count of the commands it lists, out of all of them.
#[must_use]
pub fn command_count(shown: usize, total: usize) -> String {
    format!("{shown} of {total} commands")
}

/// The command line's note that the command `id` ran.
#[must_use]
pub fn command_ran(id: &str) -> String {
    format!("Ran {id}")
}

/// The command line's note that no command is named `name`.
#[must_use]
pub fn command_unknown(name: &str) -> String {
    format!("No command is named {name}")
}

/// What the command line says of the parameter it asks for (L-119): the kind of value it
/// takes, its description, and the default an empty line takes when its schema gives one.
#[must_use]
pub fn parameter_help(kind: &str, description: Option<&str>, default: Option<&str>) -> String {
    let mut help = format!("Takes {kind}.");
    if let Some(description) = description.map(str::trim) {
        help.push(' ');
        help.push_str(description);
        if !description.ends_with('.') {
            help.push('.');
        }
    }
    if let Some(default) = default {
        help.push_str(" Empty for ");
        help.push_str(default);
        help.push('.');
    }
    help
}

/// The last row of the command line's list of offers: how many `more` commands match than
/// it shows (L-44).
#[must_use]
pub fn more_commands(more: usize) -> String {
    format!("and {more} more")
}

/// The command line's list of the commands what is typed may name: `names`, and how many
/// `more` there are.
#[must_use]
pub fn command_choices(names: &[&str], more: usize) -> String {
    let listed = names.join("  ");
    if more == 0 {
        listed
    } else {
        format!("{listed}  and {more} more")
    }
}

/// What the agent is asked about `selection`, the lines `first` to `last` of `file` (P4-14):
/// the question, where the code is, and the code itself.
#[must_use]
pub fn explain_task(file: &str, (first, last): (usize, usize), selection: &str) -> String {
    let ask = Text::ExplainAsk.get();
    let lines = if first == last {
        format!("line {first}")
    } else {
        format!("lines {first} to {last}")
    };
    format!(
        "{ask}\n\n{file}, {lines}:\n\n```\n{}\n```",
        selection.trim_end()
    )
}

/// A thread's estimated token use (P4-31).
#[must_use]
pub fn tokens_used(tokens: usize) -> String {
    format!("About {tokens} tokens")
}

/// How many messages wait for a running thread's next turn (P4-31).
#[must_use]
pub fn queued_count(count: usize) -> String {
    format!("{count} queued for the next turn")
}

/// A merge conflict's link in the Git tab: where its markers start, a line from 1.
#[must_use]
pub fn conflict_at(line: usize) -> String {
    format!("Conflict at line {line}")
}

/// A terminal tab's status once its process exited with `code`.
#[must_use]
pub fn exit_status(code: i32) -> String {
    format!("Exited with {code}")
}

/// The title of the menu item that runs the command `id` (P7-17), in the case Apple's menus
/// use; none for a command no menu has.
#[must_use]
pub fn menu_title(id: &str) -> Option<&'static str> {
    Some(match id {
        "help.about" => "About QuakeC Studio",
        "settings.open" => "Settings\u{2026}",
        "checkpoint.create" => "Save a Checkpoint",
        "edit.undo" => "Undo",
        "edit.redo" => "Redo",
        "edit.repeat" => "Repeat",
        "view.project_search" => "Find in Project\u{2026}",
        "editor.fold" => "Fold",
        "editor.unfold" => "Unfold",
        "editor.fold_all" => "Fold All",
        "editor.unfold_all" => "Unfold All",
        "editor.toggle_soft_wrap" => "Soft Wrap",
        "view.toggle_outline" => "Outline",
        "view.split_right" => "Split Right",
        "view.split_down" => "Split Down",
        "view.close_split" => "Close Split",
        "view.toggle_embedded_game" => "Game in a Tab",
        "view.pop_out_game" => "Pop Out Game",
        "view.pop_in_game" => "Pop In Game",
        "view.toggle_game_full_screen" => "Game Full Screen",
        "view.focus_editor" => "Editor",
        "view.focus_left_panel" => "Left Panel",
        "view.focus_right_panel" => "Right Panel",
        "view.focus_bottom_panel" => "Bottom Panel",
        "view.focus_command_line" => "Command Line",
        "editor.go_to_line" => "Go to Line\u{2026}",
        "editor.go_to_symbol" => "Go to Symbol\u{2026}",
        "view.tab_switcher" => "Switch Tab\u{2026}",
        "preview.play" => "Play",
        "preview.pause" => "Pause",
        "preview.resume" => "Resume",
        "preview.step" => "Step",
        "preview.stop" => "Stop",
        "preview.restart" => "Restart Map",
        "preview.reload" => "Reload Program",
        "project.build" => "Build",
        "project.check" => "Check",
        "project.compile" => "Compile to progs.dat",
        "project.test" => "Run Tests",
        "terminal.new" => "New Terminal",
        "map.save" => "Save Map",
        "map.backup" => "Back Up Map",
        "map.run_profile" => "Run Compile Profile",
        "map.choose_profile" => "Use the Full Profile",
        "map.find_leaks" => "Find Leaks",
        "map.copy" => "Copy Selection",
        "map.select" => "Deselect All",
        "map.show_all" => "Show All",
        "map.unlock_all" => "Unlock All",
        "map.stage" => "Begin Review",
        "map.unstage" => "End Review",
        "map.accept_hunks" => "Accept All Changes",
        "map.reject_hunks" => "Reject All Changes",
        "view.map_top" => "Top",
        "view.map_bottom" => "Bottom",
        "view.map_front" => "Front",
        "view.map_back" => "Back",
        "view.map_left" => "Left",
        "view.map_right" => "Right",
        "view.map_isometric" => "Isometric",
        "view.map_orbit_left" => "Orbit Left",
        "view.map_orbit_right" => "Orbit Right",
        "view.map_orbit_up" => "Orbit Up",
        "view.map_orbit_down" => "Orbit Down",
        "view.map_pan_left" => "Pan Left",
        "view.map_pan_right" => "Pan Right",
        "view.map_pan_up" => "Pan Up",
        "view.map_pan_down" => "Pan Down",
        "view.map_zoom_in" => "Zoom In on the Map",
        "view.map_zoom_out" => "Zoom Out of the Map",
        "view.map_view_1" => "Saved View 1",
        "view.map_view_2" => "Saved View 2",
        "view.map_view_3" => "Saved View 3",
        "view.map_view_4" => "Saved View 4",
        "view.map_save_view_1" => "Save View 1",
        "view.map_save_view_2" => "Save View 2",
        "view.map_save_view_3" => "Save View 3",
        "view.map_save_view_4" => "Save View 4",
        "help.user_guide" => "QuakeC Studio Guide",
        "help.report_issue" => "Report an Issue\u{2026}",
        "help.check_for_updates" => "Check for Updates\u{2026}",
        _ => return None,
    })
}

/// What the texture browser says of a texture that comes from a level of the game (P6-43).
#[must_use]
pub fn texture_of_level(map: &str) -> String {
    format!("From the game's level {map}")
}

/// The About window's line for the app's version (P7-17).
#[must_use]
pub fn version_line(version: &str) -> String {
    format!("Version {version}")
}

/// The status bar's notice of a later release (P4-19).
#[must_use]
pub fn update_item(version: &str) -> String {
    format!("Update available: {version}")
}

/// The update window's line for a later release, `latest`, over the one running, `current`.
#[must_use]
pub fn update_available(latest: &str, current: &str) -> String {
    format!("QuakeC Studio {latest} is available (you have {current}).")
}

/// The update window's line when the release running, `current`, is the latest.
#[must_use]
pub fn up_to_date(current: &str) -> String {
    format!("QuakeC Studio {current} is the latest release.")
}

/// The update window's line when a check a person asked for failed, and why.
#[must_use]
pub fn update_failed(why: &str) -> String {
    format!("Could not check for updates: {why}")
}

/// The status bar's count of the edits waiting for review, and of the files they are in
/// (P7-18).
#[must_use]
pub fn review_waiting(edits: usize, files: usize) -> String {
    let edits_word = if edits == 1 { "edit" } else { "edits" };
    let files_word = if files == 1 { "file" } else { "files" };
    format!("{edits} {edits_word} to review in {files} {files_word}")
}

/// The file finder's count of the files it lists, out of all of them.
#[must_use]
pub fn file_count(shown: usize, total: usize) -> String {
    format!("{shown} of {total} files")
}

/// The Problems tab's toggle of the problems of `severity`, with how many there are (L-175).
#[must_use]
pub fn severity_toggle(severity: Severity, count: usize) -> String {
    let noun = match (severity, count) {
        (Severity::Error, 1) => "error",
        (Severity::Error, _) => "errors",
        (Severity::Warning, 1) => "warning",
        (Severity::Warning, _) => "warnings",
    };
    format!("Show {count} {noun}")
}

/// A file's heading in the Problems tab: its path and how many problems it has (L-175).
#[must_use]
pub fn problem_file(path: &str, count: usize) -> String {
    match count {
        1 => format!("{path}  1 problem"),
        n => format!("{path}  {n} problems"),
    }
}

/// The find bar's count of the matches.
#[must_use]
pub fn match_count(count: usize) -> String {
    match count {
        1 => "1 match".to_owned(),
        n => format!("{n} matches"),
    }
}

/// Whether a search's places are all it found, or the first of more (P4-33).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Truncation {
    /// Every place found.
    #[default]
    All,
    /// The first places only: the search found more.
    Cut,
}

/// The multibuffer's count of the places it shows and their files, as `truncation` says the
/// search found them (P4-33).
#[must_use]
pub fn search_count(places: usize, files: usize, truncation: Truncation) -> String {
    let places = match places {
        1 => "1 result".to_owned(),
        n => format!("{n} results"),
    };
    let files = match files {
        1 => "1 file".to_owned(),
        n => format!("{n} files"),
    };
    if truncation == Truncation::Cut {
        format!("{places} in {files}, the first only")
    } else {
        format!("{places} in {files}")
    }
}

/// The entity browser's count of the classes it lists, out of all of them (P5-13).
#[must_use]
pub fn class_count(shown: usize, total: usize) -> String {
    format!("{shown} of {total} entities")
}

/// A WAD the map names, as the texture browser's summary gives it: its name, and that it was
/// not found, or is no WAD, when so.
#[must_use]
pub fn wad_label(wad: &WadFound) -> String {
    match wad.state {
        WadState::Read { .. } => wad.name.clone(),
        WadState::Missing => format!("{} not found", wad.name),
        WadState::Unreadable => format!("{} is no WAD", wad.name),
    }
}

/// The texture browser's summary: the WADs the map names, and how many textures are shown of
/// how many, as the mockup's "ember.wad, 46 textures".
#[must_use]
pub fn texture_count(wads: &[String], shown: usize, total: usize) -> String {
    let count = if shown == total {
        format!("{total} textures")
    } else {
        format!("{shown} of {total} textures")
    };
    if wads.is_empty() {
        format!("no WAD, {count}")
    } else {
        format!("{}, {count}", wads.join(", "))
    }
}

/// A point or offset in map units, its coordinates as the `.map` file writes them.
fn units(point: DVec3) -> String {
    let [x, y, z] = point.get();
    format!("{x} {y} {z}")
}

/// What the Move tool shows: the move so far and where the pointer is (P6-09).
#[must_use]
pub fn move_readout(by: DVec3, at: DVec3) -> String {
    format!("Move {}, pointer at {}", units(by), units(at))
}

/// What the Measure tool shows: the distance between two points and along each axis (P6-09).
#[must_use]
pub fn measure_readout(distance: f64, along: DVec3) -> String {
    format!("Distance {distance:.2} ({})", units(along))
}

/// The size of the selected brushes' bounds (P6-09).
#[must_use]
pub fn selection_size(size: DVec3) -> String {
    let [x, y, z] = size.get();
    format!("Size {x} x {y} x {z}")
}

/// How many prefabs the project has (P6-23).
#[must_use]
pub fn prefab_count(prefabs: usize) -> String {
    let noun = if prefabs == 1 { "prefab" } else { "prefabs" };
    format!("{prefabs} {noun}")
}

/// The name of `mode`, as the play options show it (L-86).
#[must_use]
pub const fn game_mode(mode: GameMode) -> Text {
    match mode {
        GameMode::Single => Text::MapSingle,
        GameMode::Coop => Text::MapCoop,
        GameMode::Deathmatch => Text::MapDeathmatch,
    }
}

/// "3 bots", "1 bot" or "no bots" (L-86).
fn bot_count(bots: u8) -> String {
    match bots {
        0 => "no bots".to_owned(),
        1 => "1 bot".to_owned(),
        n => format!("{n} bots"),
    }
}

/// "player" or "players", for `players` of them.
const fn player_noun(players: u8) -> &'static str {
    if players == 1 { "player" } else { "players" }
}

/// "2 players, 3 bots": the players on this computer and the bots (L-86).
fn players_and_bots(players: u8, bots: u8) -> String {
    format!("{players} {}, {}", player_noun(players), bot_count(bots))
}

/// The play options' button (L-86): "Single player", or for coop and deathmatch the game, the
/// players on this computer and the bots, as "Coop \u{b7} 1 player, 2 bots".
#[must_use]
pub fn play_summary(options: GameOptions) -> String {
    let name = game_mode(options.mode).get();
    if options.mode.is_multiplayer() {
        format!(
            "{name} \u{b7} {}",
            players_and_bots(options.players, options.bots)
        )
    } else {
        name.to_owned()
    }
}

/// What Play starts with the play options chosen (L-86).
#[must_use]
pub fn play_plan(options: GameOptions) -> String {
    let game = match options.mode {
        GameMode::Single => return "Play starts a single player game.".to_owned(),
        GameMode::Coop => "a coop game",
        GameMode::Deathmatch => "a deathmatch",
    };
    format!(
        "Play starts {game} with {} {} on this computer and {}.",
        options.players,
        player_noun(options.players),
        bot_count(options.bots)
    )
}

/// How many issues the map has and how many of them have a quick fix (P6-19).
#[must_use]
pub fn issue_count(issues: usize, fixable: usize) -> String {
    let noun = if issues == 1 { "issue" } else { "issues" };
    format!("{issues} {noun}, {fixable} with a fix")
}

/// How many logic issues the map has (L-76).
#[must_use]
pub fn logic_issue_count(issues: usize) -> String {
    match issues {
        0 => "No logic issues".to_owned(),
        1 => "1 logic issue".to_owned(),
        count => format!("{count} logic issues"),
    }
}

/// Why the Balance tab counts no pickups: the program put no player in the map (L-78,
/// BALANCE-3.4).
#[must_use]
pub fn balance_unentered(error: &str) -> String {
    format!("No player could enter the map, so pickups are not counted: {error}")
}

/// An entity a trace names: its place in the map, or its edict for one the game spawned (L-76).
fn fired_name(entity: Fired, classname: Option<&str>) -> String {
    let place = entity.entity.map_or_else(
        || format!("edict {}", entity.edict.get()),
        |place| entity_place(place.get()),
    );
    match classname {
        Some(classname) if !classname.is_empty() => format!("{place} ({classname})"),
        _ => place,
    }
}

/// One event of a trace as the Logic tab lists it, and the entity of the map a click on it
/// selects (L-76).
#[must_use]
pub fn fired_line(event: &FiredEvent) -> (String, Option<EntityIndex>) {
    match event {
        FiredEvent::Ran {
            time,
            callback,
            entity,
            classname,
            function,
        } => {
            let callback = match callback {
                Callback::Use => "use",
                Callback::Touch => "touch",
                Callback::Think => "think",
                Callback::Blocked => "blocked",
            };
            (
                format!(
                    "{time:.2}  {callback}  {}  {function}",
                    fired_name(*entity, Some(classname))
                ),
                entity.entity,
            )
        }
        FiredEvent::Looked {
            time,
            by,
            name,
            found,
            ..
        } => {
            let found_text = found.map_or_else(
                || "nothing more".to_owned(),
                |found| fired_name(found, None),
            );
            (
                format!(
                    "{time:.2}  {} looks for {name:?}: {found_text}",
                    fired_name(*by, None)
                ),
                found.and_then(|found| found.entity).or(by.entity),
            )
        }
        FiredEvent::Unanswered {
            time,
            entity,
            classname,
            ..
        } => (
            format!(
                "{time:.2}  {} has no use function: nothing happens",
                fired_name(*entity, Some(classname))
            ),
            entity.entity,
        ),
        FiredEvent::Removed {
            time,
            entity,
            classname,
            by,
        } => {
            let removed = fired_name(*entity, Some(classname));
            let text = match by.filter(|by| by.edict != entity.edict) {
                Some(by) => format!(
                    "{time:.2}  {removed} is removed by {}",
                    fired_name(by, None)
                ),
                None => format!("{time:.2}  {removed} is removed"),
            };
            (text, entity.entity)
        }
        FiredEvent::Spawned {
            time,
            edict,
            classname,
        } => (
            format!("{time:.2}  edict {} is spawned ({classname})", edict.get()),
            None,
        ),
        FiredEvent::Print { time, text } => (format!("{time:.2}  prints {text:?}"), None),
        FiredEvent::Sound {
            time,
            entity,
            sample,
        } => (
            format!("{time:.2}  {} plays {sample}", fired_name(*entity, None)),
            entity.entity,
        ),
        FiredEvent::Changed {
            time,
            entity,
            fields,
        } => {
            let fields: Vec<String> = fields
                .iter()
                .map(|field| format!("{} = {}", field.name, field.value))
                .collect();
            (
                format!(
                    "{time:.2}  {}: {}",
                    fired_name(*entity, None),
                    fields.join(", ")
                ),
                entity.entity,
            )
        }
    }
}

/// What a trace came to: the entity fired, the function it was fired by, and why the trace
/// ended (L-76).
#[must_use]
pub fn fire_summary(entity: EntityIndex, trace: &MapFired) -> String {
    let by = match trace.fired_by {
        Callback::Use => "use",
        Callback::Touch => "touch",
        Callback::Think => "think",
        Callback::Blocked => "blocked",
    };
    let end = match &trace.end {
        FireEnd::Quiet => format!("settled after {:.1} s", trace.seconds.get()),
        FireEnd::Length => format!("still running after {:.1} s", trace.seconds.get()),
        FireEnd::Host { command } => format!("the game asks for {command:?}"),
        FireEnd::Error { message } => format!("the game stops: {message}"),
    };
    format!("{} fired by its {by}: {end}", entity_place(entity.get()))
}

/// One issue as the issue browser lists it: its line, when it has one, and what is wrong
/// (P6-19).
#[must_use]
pub fn issue_line(line: u32, message: &str) -> String {
    if line == 0 {
        message.to_owned()
    } else {
        format!("line {line}: {message}")
    }
}

/// The name of a panel's status-bar button: its title and "panel", as Zed's "Project Panel"
/// (P7-15).
#[must_use]
pub fn panel_button(title: &str) -> String {
    format!("{title} panel")
}

/// An icon button's tooltip: its name, then what it does (P7-15).
#[must_use]
pub fn icon_hint(name: &str, detail: &str) -> String {
    format!("{name}: {detail}")
}

/// How many entities, brushes and faces a map search matched (P6-19, P7-08).
#[must_use]
pub fn map_found_count(entities: usize, brushes: usize, faces: usize) -> String {
    format!("{entities} entities, {brushes} brushes, {faces} faces")
}

/// A face named by its entity's, brush's and own place (P7-08).
#[must_use]
pub fn face_place(face: FaceRef) -> String {
    format!(
        "entity {}, brush {}, face {}",
        face.entity.get(),
        face.brush.get(),
        face.face.get()
    )
}

/// An entity named by its place in the map, the world first (P6-19).
#[must_use]
pub fn entity_place(place: usize) -> String {
    format!("entity {place}")
}

/// A brush named by its entity's place and its own among the entity's brushes (P6-19).
#[must_use]
pub fn brush_place(entity: EntityIndex, brush: BrushIndex) -> String {
    format!("entity {}, brush {}", entity.get(), brush.get())
}

/// What a quick fix's button says (P6-19).
#[must_use]
pub fn fix_label(fix: &QuickFix) -> String {
    match fix {
        QuickFix::RemoveBrush { .. } => "Remove brush".to_owned(),
        QuickFix::RenameKey { to, .. } => format!("Rename to {to}"),
        QuickFix::SetClassname { classname, .. } => format!("Make {classname}"),
        QuickFix::AddPlayerStart { .. } => "Add player start".to_owned(),
        QuickFix::AddCoopStart { .. } => "Add coop start".to_owned(),
        QuickFix::MoveTo { origin, .. } => {
            let [x, y, z] = origin.get();
            format!("Move to ({x} {y} {z})")
        }
        QuickFix::SetKey { key, value, .. } => format!("Set {key} to {value}"),
    }
}

/// The button that puts the texture chosen in the browser on the selected brushes (P6-09).
#[must_use]
pub fn apply_texture(name: &str) -> String {
    format!("Apply {name}")
}

/// One map edit waiting for review, as the map view lists it (P6-21): the entities it is in,
/// "was" before one it only removed from, then what it adds, changes or removes.
pub fn map_hunk(hunk: &MapHunk) -> String {
    let entities: Vec<String> = hunk
        .entities
        .iter()
        .map(|entity| {
            let was = match entity.side {
                HunkSide::Now => "",
                HunkSide::Before => "was ",
            };
            format!("{was}{} {}", entity.entity.get(), entity.classname)
        })
        .collect();
    let mut said = Vec::new();
    if hunk.keys > 0 {
        said.push(format!("{} with keys changed", hunk.keys));
    }
    if hunk.brushes_added > 0 {
        said.push(format!("{} brushes added", hunk.brushes_added));
    }
    if hunk.brushes_removed > 0 {
        said.push(format!("{} brushes removed", hunk.brushes_removed));
    }
    format!("{}: {}", entities.join(", "), said.join(", "))
}

/// What the map view says when compile profile `profile` has done every task, in `seconds`
/// (P6-20).
pub fn profile_done(profile: &str, seconds: f64) -> String {
    format!("{profile}: done in {seconds:.1} s")
}

/// What the map view says when compile profile `profile` stopped at `task` after `seconds`,
/// and why (P6-20).
pub fn profile_failed(profile: &str, task: &str, seconds: f64, why: &str) -> String {
    format!("{profile}: stopped at {task} after {seconds:.1} s: {why}")
}

/// What the leak check says of a map that leaks: where the entity the outside reached stands
/// (P6-11, QBSP-9.8).
#[must_use]
pub fn leak_found(at: Vec3) -> String {
    let [x, y, z] = at.get();
    format!("The map leaks: the void reaches the entity at {x} {y} {z}.")
}

/// What the playability check says of a map that it could not play, and why (L-77, ADR-0036).
#[must_use]
pub fn not_played(why: &str) -> String {
    format!("Not checked that the map can be finished: {why}")
}

/// How many places of the map a player can come to and not leave (L-77).
#[must_use]
pub fn trap_count(traps: usize) -> String {
    match traps {
        1 => "1 place a player cannot leave, marked in the view".to_owned(),
        count => format!("{count} places a player cannot leave, marked in the view"),
    }
}

/// In how many places of the map the game stops with an error (MAP-36).
#[must_use]
pub fn stop_count(stops: usize) -> String {
    match stops {
        1 => "1 place where the game stops with an error, marked in the view".to_owned(),
        count => format!("{count} places where the game stops with an error, marked in the view"),
    }
}

/// One meter of the map's engine limits (L-79): what the map uses of a limit and the limit,
/// such as `601 of 8192 edicts`.
#[must_use]
pub fn budget_meter(used: usize, most: usize, limit: &str) -> String {
    format!("{used} of {most} {limit}")
}

/// A limit of the map's that the engine sets none for (L-79).
#[must_use]
pub fn budget_unbounded(used: usize, limit: &str, engine: &str) -> String {
    format!("{used} {limit}: no limit in {engine}")
}

/// A limit the map's use of, or the engine's bound on, is not known (L-79).
#[must_use]
pub fn budget_unknown(limit: &str, why: &str) -> String {
    format!("{limit}: {why}")
}

/// Why an engine's limit is not shown: it has no source (ENGT-5.7).
#[must_use]
pub fn limit_unknown(engine: &str) -> String {
    format!("{engine}'s limit is not known")
}

/// How many keys, weapons, items and secrets a player never reaches (L-77).
#[must_use]
pub fn unreached_count(unreached: usize) -> String {
    match unreached {
        1 => "1 key, weapon, item or secret is never reached".to_owned(),
        count => format!("{count} keys, weapons, items or secrets are never reached"),
    }
}

/// The WAD the map's world names, which was not found (P6-11).
#[must_use]
pub fn missing_wad(name: &str) -> String {
    format!("The WAD {name} was not found, so no texture could be read.")
}

/// The textures the map's WADs lack (P6-11, MAP-6.8).
#[must_use]
pub fn missing_textures(names: &[String]) -> String {
    format!("Textures its WADs lack: {}", names.join(", "))
}

/// How many entities besides the one shown a key edit also sets (P5-13).
#[must_use]
pub fn also_selected(count: usize) -> String {
    match count {
        1 => "1 more selected: key edits set it too".to_owned(),
        n => format!("{n} more selected: key edits set them too"),
    }
}

/// A texture's menu entry replacing the current texture with it (P7-08).
#[must_use]
pub fn replace_with(current: &str, with: &str) -> String {
    format!("Replace {current} with {with}")
}

/// The view menu's entry selecting every entity of `classname` (P7-08).
#[must_use]
pub fn select_all_of(classname: &str) -> String {
    format!("Select all {classname}")
}

/// A new group's name, the map's `n`th (P7-08).
#[must_use]
pub fn group_name(n: usize) -> String {
    format!("Group {n}")
}

/// A new layer's name, the map's `n`th (P7-08).
#[must_use]
pub fn layer_name(n: usize) -> String {
    format!("Layer {n}")
}

/// How many entities a layer holds (P5-14).
#[must_use]
pub fn layer_count(count: usize) -> String {
    match count {
        1 => "1 entity".to_owned(),
        n => format!("{n} entities"),
    }
}

/// How many brushes an entity has, in the map outline (P5-16).
#[must_use]
pub fn brush_count(count: usize) -> String {
    match count {
        1 => "1 brush".to_owned(),
        n => format!("{n} brushes"),
    }
}

/// The name of the map view's layout `panes` in its menu.
pub(crate) const fn panes_text(panes: qs_layout::MapPanes) -> Text {
    match panes {
        qs_layout::MapPanes::Single => Text::MapLayoutSingle,
        qs_layout::MapPanes::Inset => Text::MapLayoutInset,
        qs_layout::MapPanes::Double => Text::MapLayoutDouble,
        qs_layout::MapPanes::Triple => Text::MapLayoutTriple,
        qs_layout::MapPanes::Quad => Text::MapLayoutQuad,
    }
}

/// A help button's tooltip and its name to a screen reader: the help for `title` (P7-11).
#[must_use]
pub fn help_for(title: &str) -> String {
    format!("Help: {title}")
}

/// What an offer of a field names, shown muted after its value (UI-24); nothing when it names
/// nothing known.
#[must_use]
pub fn offer_detail(detail: &str) -> String {
    if detail.is_empty() {
        String::new()
    } else {
        format!("   {detail}")
    }
}

/// What an offered key is: its type, the class's default when it has one, and what the
/// class's comment says of it.
#[must_use]
pub fn key_detail(ty: &str, default: Option<&str>, comment: Option<&str>) -> String {
    let default = default.map_or_default(|default| format!(", {default} by default"));
    let comment = comment.map_or_default(|comment| format!(": {comment}"));
    format!("{ty}{default}{comment}")
}

/// An offer as a screen reader names it: its value, then what it names, when that is known.
#[must_use]
pub fn offer_name(name: &str, detail: &str) -> String {
    if detail.is_empty() {
        name.to_owned()
    } else {
        format!("{name}, {detail}")
    }
}
