// SPDX-License-Identifier: GPL-3.0-or-later

//! The commands of the workbench's two registration functions (P6-40): the command line calls
//! `register`, and the MCP server and the window call `register_preview` as well. Moving a
//! command between crates must not move it between the two, which `docs/commands.md` cannot
//! show: it is written from a registry that has both. What a surface adds of its own (the
//! templates, the layout) is not pinned here. Nor may a command lose the precondition it is
//! refused by (L-114, UI-25): `command_surfaces/need_project.txt` lists the commands that need
//! a project. Every parameter of the app's commands says what it is, and every optional one
//! the default an empty value takes (L-119).

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qc_project::MemoryLoader;
use qs_commands::params;
use qs_commands::{CommandError, Precondition, Preconditions, Registry, Session};
use qs_layout::{HasLayout, Layout};
use qs_workbench::{
    Config, HasPreview, HasWorkbench, Preview, PreviewConfig, Workbench, register, register_preview,
};
use serde_json::json;
use std::fmt::Write as _;
use std::path::PathBuf;

/// A workbench, a preview and a layout: what the MCP server and the window run commands on.
struct Context {
    workbench: Workbench<MemoryLoader>,
    preview: Preview,
    layout: Layout,
}

impl HasLayout for Context {
    fn layout_mut(&mut self) -> &mut Layout {
        &mut self.layout
    }
}

impl qs_map_edit::HasMap for Context {
    type Project = Workbench<MemoryLoader>;
    type Live = Preview;

    fn map_store(&mut self) -> &mut qs_map_edit::MapStore {
        self.workbench.maps_mut()
    }

    fn map_project(&mut self) -> &mut Workbench<MemoryLoader> {
        &mut self.workbench
    }

    fn live_map(&mut self) -> Option<&mut Preview> {
        Some(&mut self.preview)
    }
}

impl Preconditions for Context {
    fn is_met(&self, precondition: Precondition) -> bool {
        self.workbench.is_met(precondition) || self.preview.is_met(precondition)
    }
}

impl HasWorkbench for Context {
    type Loader = MemoryLoader;

    fn workbench(&mut self) -> &mut Workbench<MemoryLoader> {
        &mut self.workbench
    }
}

impl HasPreview for Context {
    fn workbench_and_preview(&mut self) -> (&mut Workbench<MemoryLoader>, &mut Preview) {
        (&mut self.workbench, &mut self.preview)
    }
}

/// The ids of `registry`'s commands, one to a line, in id order.
fn ids<C: 'static>(registry: &Registry<C>) -> String {
    registry.commands().fold(String::new(), |mut joined, info| {
        _ = writeln!(joined, "{}", info.id().as_str());
        joined
    })
}

// No spec statement: P6-40: register offers the same commands as before, to the command line
// among others
#[test]
fn register_offers_the_workbench_commands() {
    let mut registry = Registry::<Workbench<MemoryLoader>>::new();
    register(&mut registry).unwrap();
    assert_eq!(
        ids(&registry),
        include_str!("command_surfaces/workbench.txt")
    );
}

// No spec statement: P6-40: register and register_preview together offer the same commands as
// before, to MCP and the window
#[test]
fn register_preview_adds_the_preview_commands() {
    let mut registry = Registry::<Context>::new();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    assert_eq!(
        ids(&registry),
        include_str!("command_surfaces/with_preview.txt")
    );
}

/// A context with no project, map or game, and the commands of MCP and the window.
fn empty_session() -> Session<Context> {
    let mut registry = Registry::<Context>::new();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    let context = Context {
        workbench: Workbench::new(MemoryLoader::default(), Config::default()),
        preview: Preview::new(PreviewConfig {
            host: None,
            app: PathBuf::from("/nowhere/app"),
            game: None,
            hexen2_game: None,
            extra: Vec::new(),
        }),
        layout: Layout::default(),
    };
    Session::new(context, registry)
}

/// The commands the app registers: the layout's, the workbench's, the preview's and the
/// templates' (`apps/desktop/src/shell.rs`, `Shell::new`).
fn app_registry() -> Registry<Context> {
    let mut registry = Registry::<Context>::new();
    qs_layout::register(&mut registry).unwrap();
    register(&mut registry).unwrap();
    register_preview(&mut registry).unwrap();
    qs_templates::register(
        &mut registry,
        std::sync::Arc::new(qs_templates::GitHub::new()),
    )
    .unwrap();
    registry
}

// No spec statement: L-119, UI-24: every parameter of every command the app registers has a
// description, and every optional one states the default an empty value takes, in its schema
// or its description
#[test]
fn every_parameter_says_what_it_takes() {
    let registry = app_registry();
    let mut wanting = String::new();
    for info in registry.commands() {
        for field in params::fields(info.params()) {
            let id = info.id().as_str();
            let described = field
                .description
                .as_deref()
                .is_some_and(|text| !text.trim().is_empty());
            if !described {
                _ = writeln!(wanting, "{id} {}: no description", field.name);
            }
            if !field.required && !field.states_default() {
                _ = writeln!(wanting, "{id} {}: no default stated", field.name);
            }
        }
    }
    assert!(wanting.is_empty(), "{wanting}");
}

// No spec statement: L-114, UI-25: every command that answered "no project is open" says it
// needs a project, and the session refuses it with that precondition before it reads the
// arguments
#[test]
fn the_commands_that_need_a_project_say_so() {
    let mut session = empty_session();
    let needing: Vec<String> = session
        .registry()
        .commands()
        .filter(|info| info.preconditions().contains(&Precondition::Project))
        .map(|info| info.id().as_str().to_owned())
        .collect();
    let mut listed = needing.join("\n");
    listed.push('\n');
    assert_eq!(listed, include_str!("command_surfaces/need_project.txt"));
    for id in &needing {
        let refused = session.execute(id, json!({}));
        assert!(
            matches!(
                refused,
                Err(CommandError::PreconditionUnmet {
                    precondition: Precondition::Project,
                    ..
                })
            ),
            "{id}: {refused:?}"
        );
    }
}

// No spec statement: L-114, UI-25: with no project, map or game, every command with a
// precondition is refused with its first, and the reason names what it needs and how to get
// it
#[test]
fn every_precondition_is_checked_before_the_command_runs() {
    let mut session = empty_session();
    let declared: Vec<(String, Precondition)> = session
        .registry()
        .commands()
        .filter_map(|info| {
            let first = info.preconditions().first()?;
            Some((info.id().as_str().to_owned(), *first))
        })
        .collect();
    for precondition in [
        Precondition::Project,
        Precondition::Map,
        Precondition::Game,
        Precondition::PausedGame,
        Precondition::ProjectGame,
    ] {
        assert!(
            declared.iter().any(|(_, first)| *first == precondition),
            "no command needs {precondition:?}"
        );
    }
    for (id, first) in declared {
        let error = session.execute(&id, json!([])).unwrap_err();
        let message = error.to_string();
        assert!(
            matches!(
                error,
                CommandError::PreconditionUnmet { precondition, .. } if precondition == first
            ),
            "{id}: {message}"
        );
        assert_eq!(
            message,
            format!("{id} needs {}: {}", first.what(), first.how())
        );
    }
}
