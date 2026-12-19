// SPDX-License-Identifier: GPL-3.0-or-later

//! Preconditions (UI-25): what a command declares, what the session answers and refuses.

use serde_json::json;

use crate::{
    Command, CommandError, NoParams, Outcome, Precondition, Preconditions, Registry, Session,
};

/// A context that meets the preconditions it is given and counts the runs of its commands.
#[derive(Debug, Default)]
struct Place {
    met: Vec<Precondition>,
    runs: usize,
}

impl Preconditions for Place {
    fn is_met(&self, precondition: Precondition) -> bool {
        self.met.contains(&precondition)
    }
}

#[derive(Debug)]
struct Never;

impl core::fmt::Display for Never {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("never")
    }
}

impl core::error::Error for Never {}

/// Counts a run; needs a project.
struct InProject;

impl Command<Place> for InProject {
    const ID: &'static str = "place.in_project";
    const SUMMARY: &'static str = "Counts a run in a project.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = NoParams;
    type Output = usize;
    type Error = Never;

    fn run(&self, place: &mut Place, _: NoParams) -> Result<Outcome<usize, Place>, Never> {
        place.runs += 1;
        Ok(Outcome::unchanged(place.runs))
    }
}

/// Counts a run; needs a project and an open map.
struct OnMap;

impl Command<Place> for OnMap {
    const ID: &'static str = "place.on_map";
    const SUMMARY: &'static str = "Counts a run on a map.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project, Precondition::Map];
    type Params = NoParams;
    type Output = usize;
    type Error = Never;

    fn run(&self, place: &mut Place, _: NoParams) -> Result<Outcome<usize, Place>, Never> {
        place.runs += 1;
        Ok(Outcome::unchanged(place.runs))
    }
}

/// Counts a run; runs anywhere.
struct Anywhere;

impl Command<Place> for Anywhere {
    const ID: &'static str = "place.anywhere";
    const SUMMARY: &'static str = "Counts a run anywhere.";
    type Params = NoParams;
    type Output = usize;
    type Error = Never;

    fn run(&self, place: &mut Place, _: NoParams) -> Result<Outcome<usize, Place>, Never> {
        place.runs += 1;
        Ok(Outcome::unchanged(place.runs))
    }
}

/// A session over a place meeting `met`, with the three commands.
fn session(met: &[Precondition]) -> Session<Place> {
    let mut registry = Registry::new();
    registry.register(InProject).unwrap();
    registry.register(OnMap).unwrap();
    registry.register(Anywhere).unwrap();
    Session::new(
        Place {
            met: met.to_vec(),
            runs: 0,
        },
        registry,
    )
}

/// The first precondition of `id` that `session` does not meet.
fn unmet(session: &Session<Place>, id: &str) -> Option<Precondition> {
    let Some(info) = session.registry().get(id) else {
        panic!("{id} is registered");
    };
    session.unmet_precondition(info)
}

const ALL: [Precondition; 5] = [
    Precondition::Project,
    Precondition::Map,
    Precondition::Game,
    Precondition::PausedGame,
    Precondition::ProjectGame,
];

// No spec statement: L-114, UI-25: a command whose precondition is not met is refused with it,
// before its arguments are read, and does not run
#[test]
fn an_unmet_precondition_refuses_the_command_before_its_arguments() {
    let mut session = session(&[]);
    for params in [json!({}), json!([]), json!({ "unknown": 1 })] {
        let error = session.execute(InProject::ID, params).unwrap_err();
        assert!(
            matches!(
                &error,
                CommandError::PreconditionUnmet {
                    command,
                    precondition: Precondition::Project,
                } if command.as_str() == InProject::ID
            ),
            "{error:?}"
        );
    }
    assert_eq!(session.context().runs, 0);
    assert_eq!(unmet(&session, InProject::ID), Some(Precondition::Project));
}

// No spec statement: L-114, UI-25: a command runs once its preconditions are met, and one with
// none runs anywhere
#[test]
fn a_met_precondition_lets_the_command_run() {
    let mut session = session(&[Precondition::Project]);
    assert_eq!(unmet(&session, InProject::ID), None);
    assert_eq!(session.execute(InProject::ID, json!({})).unwrap(), json!(1));
    let mut none = self::session(&[]);
    assert_eq!(unmet(&none, Anywhere::ID), None);
    assert_eq!(none.execute(Anywhere::ID, json!({})).unwrap(), json!(1));
}

// No spec statement: L-114, UI-25: of several preconditions, the first not met is the reason
#[test]
fn the_first_unmet_precondition_is_the_reason() {
    assert_eq!(unmet(&session(&[]), OnMap::ID), Some(Precondition::Project));
    assert_eq!(
        unmet(&session(&[Precondition::Project]), OnMap::ID),
        Some(Precondition::Map)
    );
    assert_eq!(
        unmet(&session(&[Precondition::Map]), OnMap::ID),
        Some(Precondition::Project)
    );
    assert_eq!(
        unmet(
            &session(&[Precondition::Map, Precondition::Project]),
            OnMap::ID
        ),
        None
    );
}

// No spec statement: L-114, UI-25: the unit context meets no precondition
#[test]
fn the_unit_context_meets_nothing() {
    for precondition in ALL {
        assert!(!().is_met(precondition), "{precondition:?}");
    }
}

// No spec statement: L-114, UI-25: a tool's description is the summary, then the sentence of
// each precondition in order
#[test]
fn a_tool_description_says_the_preconditions() {
    assert_eq!(Precondition::describe("Saves.", &[]), "Saves.");
    assert_eq!(
        Precondition::describe("Saves.", &[Precondition::Project, Precondition::Map]),
        "Saves. Needs an open project: open a folder or create a new project (project.open, project.new). \
         Needs an open map: open or create a map (map.open, map.new)."
    );
}

// No spec statement: L-114, UI-25: the refusal says what is needed and how to get it, for
// every precondition
#[test]
fn the_refusal_names_the_need_and_how_to_meet_it() {
    let said: Vec<(String, &str, &str)> = ALL
        .into_iter()
        .map(|precondition| {
            let error = CommandError::PreconditionUnmet {
                command: crate::CommandId::new("place.x").unwrap(),
                precondition,
            };
            (error.to_string(), precondition.what(), precondition.how())
        })
        .collect();
    assert_eq!(
        said,
        [
            (
                "place.x needs an open project: open a folder or create a new project (project.open, project.new)".to_owned(),
                "an open project",
                "open a folder or create a new project (project.open, project.new)",
            ),
            (
                "place.x needs an open map: open or create a map (map.open, map.new)".to_owned(),
                "an open map",
                "open or create a map (map.open, map.new)",
            ),
            (
                "place.x needs the game running: press Play (preview.play)".to_owned(),
                "the game running",
                "press Play (preview.play)",
            ),
            (
                "place.x needs the game paused: pause the game (preview.pause)".to_owned(),
                "the game paused",
                "pause the game (preview.pause)",
            ),
            (
                "place.x needs the open project's game running: open the game's project and \
                 press Play (preview.play)"
                    .to_owned(),
                "the open project's game running",
                "open the game's project and press Play (preview.play)",
            ),
        ]
    );
    let error = CommandError::PreconditionUnmet {
        command: crate::CommandId::new("place.x").unwrap(),
        precondition: Precondition::Map,
    };
    assert!(core::error::Error::source(&error).is_none());
}

// No spec statement: L-114, UI-25: commands.list and the reference say each command's
// preconditions, in its order; a command with none says none
#[test]
fn the_list_and_the_reference_say_the_preconditions() {
    let mut session = session(&[]);
    let listed = session.execute(crate::LIST_COMMANDS, json!({})).unwrap();
    let of = |id: &str| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|info| info["id"] == id)
            .unwrap()["preconditions"]
            .clone()
    };
    assert_eq!(of(OnMap::ID), json!(["project", "map"]));
    assert_eq!(of(Anywhere::ID), json!([]));
    assert_eq!(of(crate::UNDO), json!([]));
    let markdown = session.registry().markdown();
    assert!(markdown.contains(
        "\n## `place.on_map`\n\nCounts a run on a map.\n\n\
         Needs an open project: open a folder or create a new project (project.open, project.new).\n\n\
         Needs an open map: open or create a map (map.open, map.new).\n\nParameters:\n"
    ));
    assert!(markdown.contains("\n## `place.anywhere`\n\nCounts a run anywhere.\n\nParameters:\n"));
}
