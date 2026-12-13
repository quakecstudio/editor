// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::path::{Path, PathBuf};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use qs_workbench::games::{GameName, GameSource, ModuleGameChoice, StateGamesParams, StatedGame};
use qs_workbench::tools::{DialectName, KindName, ModuleInfo, ProjectInfo};

use super::GameQuestion;
use crate::strings::Text;
use crate::theme::{Mode, Theme};

/// A module of `name` that plays `game`, which comes `from` there.
fn module(name: &str, game: GameName, from: GameSource) -> ModuleInfo {
    ModuleInfo {
        name: name.to_owned(),
        kind: KindName::Ssqc,
        dialect: DialectName::Vanilla,
        read_as: None,
        engine: "vanilla".to_owned(),
        engine_name: "Vanilla".to_owned(),
        output: PathBuf::from("progs.dat"),
        game,
        game_from: from,
    }
}

fn project(modules: Vec<ModuleInfo>) -> ProjectInfo {
    ProjectInfo {
        root: PathBuf::from("mod"),
        modules,
        guessed_dialect: None,
    }
}

fn choice(module: &str, game: StatedGame) -> ModuleGameChoice {
    ModuleGameChoice {
        module: module.to_owned(),
        game,
    }
}

/// The question shown for `info`, with what Save returned last.
fn shown(info: &ProjectInfo) -> Harness<'static, (GameQuestion, Option<StateGamesParams>)> {
    let theme = Theme::load(Mode::Dark).unwrap();
    let mut question = GameQuestion::Hidden;
    question.open(info);
    let mut harness = theme.harness().build_ui_state(
        move |ui, (question, saved): &mut (GameQuestion, Option<StateGamesParams>)| {
            if let Some(chosen) = question.show(ui.ctx(), &theme) {
                *saved = Some(chosen);
            }
        },
        (question, None),
    );
    harness.run();
    harness
}

// No spec statement: L-182, only the modules whose game is guessed are asked about, each with
// its guess chosen (the rerelease's is Quake's); with none guessed nothing is asked
#[test]
fn only_guessed_games_are_asked_with_the_guess_chosen() {
    let mut question = GameQuestion::Hidden;
    question.open(&project(vec![
        module("nq", GameName::QuakeRerelease, GameSource::Built),
        module("qw", GameName::QuakeWorld, GameSource::Files),
        module("h2", GameName::Hexen2, GameSource::Written),
        module("cs", GameName::QuakeWorld, GameSource::Server),
    ]));
    assert_eq!(
        question,
        GameQuestion::Shown {
            root: PathBuf::from("mod"),
            modules: vec![
                choice("nq", StatedGame::Quake),
                choice("qw", StatedGame::QuakeWorld),
                choice("cs", StatedGame::QuakeWorld),
            ],
            dialect: None,
        }
    );
    question.open(&project(vec![module(
        "h2",
        GameName::Hexen2,
        GameSource::Written,
    )]));
    assert_eq!(question, GameQuestion::Hidden);
}

// No spec statement: L-182, the question names each module with the three games, and Save
// returns the game clicked for each
#[test]
fn save_returns_the_games_chosen() {
    let mut harness = shown(&project(vec![
        module("lan", GameName::Quake, GameSource::Built),
        module("net", GameName::QuakeWorld, GameSource::Files),
    ]));
    harness.get_by_label(Text::GameQuestionHeading.get());
    harness.get_by_label("lan");
    harness.get_by_label("net");
    harness.get_all_by_label("Hexen II").next().unwrap().click();
    harness.run();
    harness.get_by_label(Text::GameQuestionSave.get()).click();
    harness.run();
    let (question, saved) = harness.state();
    assert_eq!(*question, GameQuestion::Hidden);
    assert_eq!(
        saved.clone().unwrap(),
        StateGamesParams {
            games: vec![
                choice("lan", StatedGame::Hexen2),
                choice("net", StatedGame::QuakeWorld)
            ],
            dialect: None,
        }
    );
    assert!(
        harness
            .query_by_label(Text::DialectQuestion.get())
            .is_none()
    );
}

// spec PRJ-1.8: a project whose dialect is guessed is asked it with its games, the guess chosen,
// and Save returns the dialect clicked
#[test]
fn a_guessed_dialect_is_asked_with_the_games() {
    let mut info = project(vec![module("progs", GameName::Quake, GameSource::Built)]);
    info.guessed_dialect = Some(DialectName::Fteqcc);
    let mut harness = shown(&info);
    harness.get_by_label(Text::DialectQuestion.get());
    harness.get_by_label(Text::GameQuestionSave.get()).click();
    harness.run();
    let (_, saved) = harness.state();
    assert_eq!(saved.clone().unwrap().dialect, Some(DialectName::Fteqcc));

    let mut harness = shown(&info);
    harness.get_by_label(DialectName::Vanilla.label()).click();
    harness.run();
    harness.get_by_label(Text::GameQuestionSave.get()).click();
    harness.run();
    let (_, saved) = harness.state();
    assert_eq!(saved.clone().unwrap().dialect, Some(DialectName::Vanilla));
}

// No spec statement: L-182, Not Now hides the question and writes nothing
#[test]
fn not_now_writes_nothing() {
    let mut harness = shown(&project(vec![module(
        "lan",
        GameName::Quake,
        GameSource::Built,
    )]));
    harness.get_by_label(Text::NotNow.get()).click();
    harness.run();
    let (question, saved) = harness.state();
    assert_eq!(*question, GameQuestion::Hidden);
    assert_eq!(*saved, None);
    assert!(
        harness
            .query_by_label(Text::GameQuestionHeading.get())
            .is_none()
    );
}

// No spec statement: L-182, the question is about the project it was asked for: another project
// opened while it shows hides it, so its answer is not written into that project
#[test]
fn another_project_opened_hides_the_question() {
    let asked = || {
        let mut question = GameQuestion::Hidden;
        question.open(&project(vec![module(
            "ssqc",
            GameName::Quake,
            GameSource::Built,
        )]));
        question
    };
    let mut question = asked();
    question.follow(Some(Path::new("mod")));
    assert_ne!(question, GameQuestion::Hidden, "the same project");
    question.follow(Some(Path::new("other")));
    assert_eq!(question, GameQuestion::Hidden);
    let mut question = asked();
    question.follow(None);
    assert_eq!(question, GameQuestion::Hidden, "no project open");
}
