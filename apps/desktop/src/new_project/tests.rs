// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use qs_templates::Template;
use qs_workbench::game_files::{Games, Starters};

use qs_workbench::Installs;

use super::{NewProject, NewProjectAction};
use crate::strings::Text;
use crate::theme::{Mode, Theme};

/// The room the window is drawn in, in points.
const ROOM: eframe::egui::Vec2 = eframe::egui::Vec2::new(800.0, 600.0);

/// The dialog's body drawn with `chosen` marked and no add-on offered, with the last click's
/// action kept.
fn drawn(chosen: Template) -> Harness<'static, (Template, Option<NewProjectAction>)> {
    drawn_with(chosen, Vec::new())
}

/// The dialog's body drawn with `chosen` marked and `add_ons` offered, with the last click's
/// action kept.
fn drawn_with(
    chosen: Template,
    add_ons: Vec<Template>,
) -> Harness<'static, (Template, Option<NewProjectAction>)> {
    drawn_over(chosen, add_ons, Installs::default())
}

/// The dialog's body drawn with `chosen` marked, `add_ons` offered and `installs` each title's
/// install, with the last click's action kept.
fn drawn_over(
    chosen: Template,
    add_ons: Vec<Template>,
    installs: Installs,
) -> Harness<'static, (Template, Option<NewProjectAction>)> {
    let theme = Theme::load(Mode::Dark).unwrap();
    let mut harness = theme.harness().build_ui_state(
        move |ui, (chosen, action): &mut (Template, Option<NewProjectAction>)| {
            if let Some(clicked) = theme.body(ui, chosen, &add_ons, &installs) {
                *action = Some(clicked);
            }
        },
        (chosen, None),
    );
    harness.run();
    harness
}

/// Every add-on starter, in `Template::ALL`'s order.
fn add_ons() -> Vec<Template> {
    Template::ALL
        .into_iter()
        .filter(|template| template.base().is_some())
        .collect()
}

/// Clicks the node labelled by each of `labels` in turn.
fn click<S>(harness: &mut Harness<'_, S>, labels: &[Text]) {
    for label in labels {
        harness.get_by_label(label.get()).click();
        harness.run();
    }
}

// No spec statement: L-28, the dialog names both games in plain words and says what each
// project starts from; no text names a template's folder
#[test]
fn both_games_are_named() {
    let harness = drawn(Template::Id1);
    for text in [
        Text::NewProjectWhich,
        Text::GameOriginal,
        Text::GameOriginalFrom,
        Text::GameRerelease,
        Text::GameRereleaseFrom,
    ] {
        assert!(
            harness.query_by_label(text.get()).is_some(),
            "{}",
            text.get()
        );
    }
    for text in Text::ALL {
        assert!(!text.get().contains("id1 Project"), "{}", text.get());
    }
}

// No spec statement: L-28, Choose Folder asks for a project of the game marked, which a click
// on the other game changes
#[test]
fn choose_folder_makes_the_game_marked() {
    let mut harness = drawn(Template::Id1);
    click(&mut harness, &[Text::NewProjectChoose]);
    assert_eq!(
        harness.state().1,
        Some(NewProjectAction::Make(Template::Id1))
    );

    let mut harness = drawn(Template::Id1);
    click(&mut harness, &[Text::GameRerelease, Text::NewProjectChoose]);
    assert_eq!(
        harness.state().1,
        Some(NewProjectAction::Make(Template::Rerelease))
    );

    let mut harness = drawn(Template::Rerelease);
    click(&mut harness, &[Text::GameOriginal, Text::NewProjectChoose]);
    assert_eq!(
        harness.state().1,
        Some(NewProjectAction::Make(Template::Id1))
    );
}

// No spec statement: L-28, Cancel makes nothing
#[test]
fn cancel_closes() {
    let mut harness = drawn(Template::Rerelease);
    click(&mut harness, &[Text::PaletteCancel]);
    assert_eq!(harness.state().1, Some(NewProjectAction::Close));
}

// No spec statement: L-28, the rerelease is chosen to begin with only when the rerelease is
// all the game data holds; the original otherwise, and when there is none
#[test]
fn the_games_found_decide_the_one_marked() {
    for (games, template) in [
        (Games::Rerelease, Template::Rerelease),
        (Games::Original, Template::Id1),
        (Games::Both, Template::Id1),
        (Games::None, Template::Id1),
    ] {
        assert_eq!(NewProject::preselected(games), template, "{games:?}");
        let mut dialog = NewProject::default();
        dialog.open(
            Starters {
                games,
                add_ons: Vec::new(),
            },
            Installs::default(),
        );
        assert_eq!(
            dialog,
            NewProject::Shown {
                chosen: template,
                add_ons: Vec::new(),
                installs: Installs::default(),
            }
        );
    }
}

// No spec statement: L-28, the dialog hides on Choose Folder, which returns the game marked,
// and on Escape, which returns nothing and which no one else then reads; hidden, it draws
// nothing
#[test]
fn the_window_hides_when_answered() {
    let theme = Theme::load(Mode::Dark).unwrap();
    // Room for the window: a harness sized to its panel's contents, which are none, has none.
    let mut harness = theme.harness().with_size(ROOM).build_ui_state(
        move |ui, (dialog, made): &mut (NewProject, Option<NewProjectAction>)| {
            if let Some(action) = dialog.show(ui.ctx(), &theme) {
                *made = Some(action);
            }
        },
        (NewProject::Hidden, None),
    );
    harness.run();
    harness.state_mut().0.open(
        Starters {
            games: Games::Rerelease,
            add_ons: Vec::new(),
        },
        Installs::default(),
    );
    // Twice: the dialog takes its place a frame after it is first drawn.
    harness.run();
    harness.run();
    click(&mut harness, &[Text::NewProjectChoose]);
    assert_eq!(
        *harness.state(),
        (
            NewProject::Hidden,
            Some(NewProjectAction::Make(Template::Rerelease))
        )
    );
    assert!(
        harness
            .query_by_label(Text::NewProjectWhich.get())
            .is_none()
    );

    harness.state_mut().0.open(
        Starters {
            games: Games::None,
            add_ons: Vec::new(),
        },
        Installs::default(),
    );
    harness.state_mut().1 = None;
    harness.run();
    harness.key_press(eframe::egui::Key::Escape);
    harness.run();
    assert_eq!(*harness.state(), (NewProject::Hidden, None));
}

// No spec statement: L-102, each add-on's starter can be chosen under the rerelease, from
// either game marked first, and Choose Folder makes that one; the game alone makes the
// rerelease's own
#[test]
fn each_add_ons_starter_is_the_one_made() {
    let all = add_ons();
    assert_eq!(all.len(), 5);
    for template in all {
        let name = Text::built_on(template);
        for first in [Template::Id1, Template::Rerelease] {
            let mut harness = drawn_with(first, add_ons());
            click(
                &mut harness,
                &[Text::GameRerelease, name, Text::NewProjectChoose],
            );
            assert_eq!(
                harness.state().1,
                Some(NewProjectAction::Make(template)),
                "{}",
                name.get()
            );
        }
    }
    let mut harness = drawn_with(Template::Mg1, add_ons());
    click(&mut harness, &[Text::AddOnNone, Text::NewProjectChoose]);
    assert_eq!(
        harness.state().1,
        Some(NewProjectAction::Make(Template::Rerelease))
    );
}

// No spec statement: L-102, the rerelease clicked again keeps the add-on chosen, and the
// original clicked makes id's starter and hides the add-ons
#[test]
fn the_original_hides_the_add_ons() {
    let mut harness = drawn_with(Template::Mg3, add_ons());
    click(&mut harness, &[Text::GameRerelease]);
    assert_eq!(harness.state().0, Template::Mg3);
    click(&mut harness, &[Text::GameOriginal]);
    assert_eq!(harness.state().0, Template::Id1);
    for text in [Text::NewProjectBuiltOn, Text::AddOnNone, Text::AddOnMg3] {
        assert!(
            harness.query_by_label(text.get()).is_none(),
            "{}",
            text.get()
        );
    }
    click(&mut harness, &[Text::NewProjectChoose]);
    assert_eq!(
        harness.state().1,
        Some(NewProjectAction::Make(Template::Id1))
    );
}

// No spec statement: L-102, the dialog offers the add-on starters the game data has and no
// other, each under its own name; with none, it asks no second question
#[test]
fn an_add_on_the_install_lacks_is_not_offered() {
    let mut dialog = NewProject::default();
    dialog.open(
        Starters {
            games: Games::Rerelease,
            add_ons: vec![Template::Hipnotic],
        },
        Installs::default(),
    );
    assert_eq!(
        dialog,
        NewProject::Shown {
            chosen: Template::Rerelease,
            add_ons: vec![Template::Hipnotic],
            installs: Installs::default(),
        }
    );
    let harness = drawn_with(Template::Rerelease, vec![Template::Hipnotic]);
    assert!(harness.query_by_label(Text::AddOnHipnotic.get()).is_some());
    for name in [
        Text::AddOnRogue,
        Text::AddOnMg1,
        Text::AddOnMg3,
        Text::AddOnCtf,
    ] {
        assert!(
            harness.query_by_label(name.get()).is_none(),
            "{}",
            name.get()
        );
    }
    let harness = drawn(Template::Rerelease);
    for text in [Text::NewProjectBuiltOn, Text::AddOnNone, Text::AddOnFrom] {
        assert!(
            harness.query_by_label(text.get()).is_none(),
            "{}",
            text.get()
        );
    }
}

// No spec statement: L-102, each starter has a name of its own under "Built on", the game's
// two the game alone
#[test]
fn each_starter_is_named_once() {
    let mut names: Vec<&str> = add_ons()
        .into_iter()
        .map(|template| Text::built_on(template).get())
        .collect();
    names.push(Text::AddOnNone.get());
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count, "{names:?}");
    assert_eq!(Text::built_on(Template::Rerelease), Text::AddOnNone);
    assert_eq!(Text::built_on(Template::Id1), Text::AddOnNone);
}

// No spec statement: L-182, the dialog offers QuakeWorld and Hexen II beside Quake's two games,
// and Choose Folder makes the one marked
#[test]
fn every_game_can_be_made() {
    for (name, template) in [
        (Text::GameOriginal, Template::Id1),
        (Text::GameRerelease, Template::Rerelease),
        (Text::GameQuakeWorld, Template::QuakeWorld),
        (Text::GameHexen2, Template::Hexen2),
    ] {
        let mut harness = drawn(Template::Id1);
        click(&mut harness, &[name, Text::NewProjectChoose]);
        assert_eq!(
            harness.state().1,
            Some(NewProjectAction::Make(template)),
            "{}",
            name.get()
        );
    }
}

// spec PRJ-3.14: each game says the install it plays from, Quake's for Quake's three and
// Hexen II's for Hexen II, and with none a button that chooses that title's install
#[test]
fn each_game_says_where_it_plays_from() {
    let quake = std::path::PathBuf::from("/games/quake");
    let installs = Installs {
        quake: Some(quake.clone()),
        hexen2: None,
    };
    let mut harness = drawn_over(Template::Id1, Vec::new(), installs);
    let plays_from = format!("{} {}", Text::PlaysFrom.get(), quake.display());
    assert_eq!(harness.get_all_by_label(&plays_from).count(), 3);
    assert_eq!(
        harness.get_all_by_label(Text::NoInstallFound.get()).count(),
        1
    );
    harness.get_by_label(Text::PaletteChoose.get()).click();
    harness.run();
    assert_eq!(
        harness.state().1,
        Some(NewProjectAction::ChooseInstall(qs_install::Title::Hexen2))
    );
}

// No spec statement: L-182, only the game chosen is marked among the four
#[test]
fn only_the_game_chosen_is_marked() {
    use eframe::egui::accesskit::Toggled;
    let harness = drawn(Template::Rerelease);
    let marked = |text: Text| harness.get_by_label(text.get()).accesskit_node().toggled();
    assert_eq!(marked(Text::GameRerelease), Some(Toggled::True));
    assert_eq!(marked(Text::GameOriginal), Some(Toggled::False));
}

// spec PRJ-3.14: an install chosen while the dialog shows is the one it names from then on;
// a hidden dialog stays hidden
#[test]
fn a_chosen_install_is_shown() {
    let chosen = Installs {
        quake: None,
        hexen2: Some(std::path::PathBuf::from("/games/hexen2")),
    };
    let mut dialog = NewProject::Hidden;
    dialog.set_installs(chosen.clone());
    assert_eq!(dialog, NewProject::Hidden);
    let starters = Starters {
        games: Games::Original,
        add_ons: Vec::new(),
    };
    dialog.open(starters, Installs::default());
    dialog.set_installs(chosen.clone());
    assert!(
        matches!(&dialog, NewProject::Shown { installs, .. } if *installs == chosen),
        "{dialog:?}"
    );
}
