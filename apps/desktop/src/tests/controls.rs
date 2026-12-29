// SPDX-License-Identifier: GPL-3.0-or-later

//! Every control's name for a screen reader, and its help.

use std::collections::BTreeSet;
use std::fs;

use eframe::egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use qs_layout::DockPanel;
use serde_json::json;

use super::{
    LINKED_MAP, accessible, has_help, keep_copy, keep_with_selected, map_value, show_panel,
};
use crate::App;
use crate::features::panel_topic;
use crate::help::Topic;
use crate::icons::{ICON_BUTTON, ROW};
use crate::strings::{Text, help_for, icon_hint, panel_button};

// QA-9: every area of the window has a role and a name a screen reader can say, and every
// control has a name: the icon-only buttons are named for what they do.
#[test]
fn every_area_and_control_has_a_name() {
    let mut harness = accessible();
    harness.state_mut().as_mut().unwrap().shell.open_palette();
    harness.run();
    for (role, text) in [
        (Role::Toolbar, Text::Toolbar),
        (Role::Status, Text::StatusBar),
        (Role::Pane, Text::LeftPanel),
        (Role::Pane, Text::RightPanel),
        (Role::Pane, Text::BottomPanel),
        (Role::Pane, Text::Centre),
        (Role::Dialog, Text::CommandPalette),
        (Role::TextInput, Text::SearchCommands),
        // P7-15: each dock shows one panel; the others are a status-bar button away.
        (Role::Heading, Text::Project),
        (Role::Heading, Text::Properties),
        (Role::Heading, Text::Console),
        (Role::Button, Text::ToggleLeftPanel),
        (Role::Button, Text::ToggleRightPanel),
        (Role::Button, Text::ToggleBottomPanel),
        (Role::Button, Text::SearchCommands),
        (Role::Button, Text::Editor),
        (Role::Button, Text::Game),
        (Role::Button, Text::Map),
    ] {
        harness.get_by_role_and_label(role, text.get());
    }
    // P7-15: every panel's status-bar button, named for its panel.
    for panel in DockPanel::ALL {
        let (title, _) = panel_topic(panel);
        harness.get_by_role_and_label(Role::Button, &panel_button(title.get()));
    }
    // The palette lists the play loop's commands too, so the toolbar's are the buttons whose
    // names end with the control's text.
    for text in [Text::Play, Text::Pause, Text::Step, Text::RestartMap] {
        let found = harness.query_all_by_label_contains(text.get()).any(|node| {
            node.accesskit_node().role() == Role::Button
                && node
                    .accesskit_node()
                    .label()
                    .is_some_and(|label| label.ends_with(text.get()))
        });
        assert!(found, "{text:?}");
    }
    // The panel toggles say whether their panel is shown.
    let toggle = harness.get_by_role_and_label(Role::Button, Text::ToggleLeftPanel.get());
    assert_eq!(toggle.accesskit_node().toggled(), Some(Toggled::True));
    // The palette's rows are buttons named by their ids and summaries.
    harness.get_by_role_and_label(
        Role::Button,
        "view.toggle_panel: Shows or hides a panel: Project and Entities on the left, \
         Properties and the agent on the right, or Problems, Console and the debugger at the \
         bottom.",
    );
    // No control is nameless.
    let nameless: Vec<_> = harness
        .root()
        .children_recursive()
        .filter(|node| {
            matches!(
                node.accesskit_node().role(),
                Role::Button | Role::TextInput | Role::CheckBox
            )
        })
        .filter(|node| {
            node.accesskit_node()
                .label()
                .is_none_or(|label| label.trim().is_empty())
        })
        .collect();
    assert!(nameless.is_empty(), "{nameless:#?}");
}

/// The buttons `harness` shows whose name has no word in it, such as an icon's character alone.
fn wordless_buttons(harness: &Harness<'static, Option<App>>) -> Vec<String> {
    harness
        .root()
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| !label.chars().any(char::is_alphabetic))
        .collect()
}

// QA-16: every panel heading, the toolbar, the centre's and the bottom panel's tabs, and the
// map editor's tab row have a help button for what they show; no button is named by an icon
// alone; the icon-only and play controls have tooltips.
#[test]
fn every_panel_tab_and_tool_has_help() {
    let dir = keep_copy("help");
    let mut harness = accessible();
    for topic in [
        Topic::Toolbar,
        Topic::Project,
        Topic::Properties,
        Topic::Console,
        Topic::Editor,
    ] {
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    // P7-15: each panel has its help when its dock shows it.
    for (panel, topic) in [
        (DockPanel::Symbols, Topic::Symbols),
        (DockPanel::Entities, Topic::Entities),
        (DockPanel::Agent, Topic::Agent),
    ] {
        show_panel(&mut harness, panel);
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    show_panel(&mut harness, DockPanel::Project);
    show_panel(&mut harness, DockPanel::Properties);
    assert_eq!(wordless_buttons(&harness), Vec::<String>::new());
    for (panel, topic) in [
        (DockPanel::Problems, Topic::Problems),
        (DockPanel::Debugger, Topic::Debugger),
        (DockPanel::Terminal, Topic::Terminal),
        (DockPanel::Git, Topic::Git),
    ] {
        show_panel(&mut harness, panel);
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    harness
        .get_by_role_and_label(Role::Button, Text::Game.get())
        .click();
    harness.run();
    assert!(has_help(&harness, Topic::Game), "Game");
    // A tooltip says what an icon-only control and each play control does: the tooltip is a
    // second node with the control's name.
    harness
        .get_by_role_and_label(Role::Button, Text::ToggleLeftPanel.get())
        .hover();
    harness.run();
    let tip = Text::ToggleLeftPanel.get();
    assert!(harness.query_all_by_value(tip).count() + harness.query_all_by_label(tip).count() > 1);
    let step = harness
        .query_all_by_label_contains(Text::Step.get())
        .find(|node| node.accesskit_node().role() == Role::Button)
        .unwrap();
    step.hover();
    harness.run();
    assert!(
        harness.query_by_value(Text::StepHint.get()).is_some()
            || harness.query_by_label(Text::StepHint.get()).is_some()
    );

    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    harness.run();
    // Search waits for a project (L-116).
    harness
        .get_by_role_and_label(Role::Button, Text::ProjectSearch.get())
        .click();
    harness.run();
    assert!(has_help(&harness, Topic::Search), "Search");
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    harness.run();
    show_panel(&mut harness, DockPanel::Map);
    for topic in [
        Topic::MapOutline,
        Topic::MapProperties,
        Topic::MapView,
        Topic::MapTextures,
    ] {
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    for (tab, topic) in [
        (Text::MapPrefabs, Topic::MapPrefabs),
        (Text::MapIssues, Topic::MapIssues),
        (Text::MapLogic, Topic::MapLogic),
        (Text::Entities, Topic::MapEntities),
    ] {
        harness
            .get_by_role_and_label(Role::Button, tab.get())
            .click();
        harness.run();
        assert!(has_help(&harness, topic), "{topic:?}");
    }
    assert_eq!(wordless_buttons(&harness), Vec::<String>::new());
    // No two help buttons share a name, so a screen reader tells them apart.
    let helps: Vec<String> = harness
        .query_all_by_label_contains(&help_for(""))
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    let unique: BTreeSet<&String> = helps.iter().collect();
    assert_eq!(unique.len(), helps.len(), "{helps:?}");
    // Each map tool's tooltip says what it does.
    harness
        .get_by_role_and_label(Role::Button, Text::MapToolBrush.get())
        .hover();
    harness.run();
    let hint = icon_hint(Text::MapToolBrush.get(), Text::MapBrushHint.get());
    assert!(
        harness.query_by_value(&hint).is_some() || harness.query_all_by_label(&hint).count() > 0
    );
}

/// The controls `harness` shows with no name a screen reader can say: their roles and values.
fn nameless_controls(harness: &Harness<'static, Option<App>>) -> Vec<String> {
    harness
        .root()
        .children_recursive()
        .filter(|node| {
            matches!(
                node.accesskit_node().role(),
                Role::Button
                    | Role::TextInput
                    | Role::MultilineTextInput
                    | Role::CheckBox
                    | Role::RadioButton
                    | Role::ComboBox
                    | Role::SpinButton
                    | Role::Slider
                    | Role::Link
                    | Role::Tab
            )
        })
        .filter(|node| {
            node.accesskit_node()
                .label()
                .is_none_or(|label| label.trim().is_empty())
        })
        .map(|node| {
            format!(
                "{:?} {:?}",
                node.accesskit_node().role(),
                node.accesskit_node().value()
            )
        })
        .collect()
}

// QA-9: every control of the map editor, its tools' settings and each bottom tab has a name a
// screen reader can say
#[test]
fn every_map_editor_control_has_a_name() {
    let dir = keep_copy("names");
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell
        .execute("map.open", json!({ "path": dir.join("maps/keep.map") }))
        .unwrap();
    shell.execute("map.select", json!({ "entity": 2 })).unwrap();
    harness.run();
    let mut found = Vec::new();
    found.extend(nameless_controls(&harness));
    for tool in [
        Text::MapToolBrush,
        Text::MapToolClip,
        Text::MapToolVertex,
        Text::MapToolMove,
        Text::MapToolMeasure,
        Text::MapToolShape,
    ] {
        harness
            .get_by_role_and_label(Role::Button, tool.get())
            .click();
        harness.run();
        found.extend(
            nameless_controls(&harness)
                .into_iter()
                .map(|c| format!("{tool:?}: {c}")),
        );
    }
    for tab in [
        Text::Entities,
        Text::MapPrefabs,
        Text::MapIssues,
        Text::MapLogic,
    ] {
        harness
            .get_by_role_and_label(Role::Button, tab.get())
            .click();
        harness.run();
        found.extend(
            nameless_controls(&harness)
                .into_iter()
                .map(|c| format!("{tab:?}: {c}")),
        );
    }
    for tab in [Text::Console, Text::Debugger, Text::Terminal, Text::Git] {
        harness
            .get_by_role_and_label(Role::Button, &panel_button(tab.get()))
            .click();
        harness.run();
        found.extend(
            nameless_controls(&harness)
                .into_iter()
                .map(|c| format!("{tab:?}: {c}")),
        );
    }
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{found:#?}");
}

// No spec statement: P7-16 (#981), UI-14: no side panel shows a text button. With a project and
// a map open and an entity selected, every button in the Project, Symbols, Entities, Map and
// Properties panels is an icon with its name, a row of a list, or the panel's `?` help
#[test]
fn no_side_panel_shows_a_text_button() {
    let dir = std::env::temp_dir().join(format!("qs-desktop-icons-{}", std::process::id()));
    let _gone = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    fs::write(
        dir.join("world.qc"),
        "float health;\n.float ammo;\nvoid() worldspawn = {};\n",
    )
    .unwrap();
    // The linked map, with an angle and a target on its last entity, so the fields' own
    // controls are shown too.
    let path = dir.join("linked.map");
    let map = LINKED_MAP.replace(
        "\"origin\" \"0 0 64\"",
        "\"origin\" \"0 0 64\"\n\"angle\" \"90\"\n\"target\" \"gate\"",
    );
    assert_ne!(map, LINKED_MAP);
    fs::write(&path, map).unwrap();
    let mut harness = accessible();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell
        .execute("project.open", json!({ "path": dir }))
        .unwrap();
    shell.execute("map.open", json!({ "path": path })).unwrap();
    harness.run();
    let shell = &mut harness.state_mut().as_mut().unwrap().shell;
    shell.execute("map.select", json!({ "entity": 6 })).unwrap();
    harness.run();
    for (panel, pane) in [
        (DockPanel::Project, Text::LeftPanel),
        (DockPanel::Symbols, Text::LeftPanel),
        (DockPanel::Entities, Text::LeftPanel),
        (DockPanel::Map, Text::LeftPanel),
        (DockPanel::Properties, Text::RightPanel),
    ] {
        show_panel(&mut harness, panel);
        harness.run();
        let pane = harness.get_by_role_and_label(Role::Pane, pane.get());
        let buttons: Vec<_> = pane
            .children_recursive()
            .filter(|node| node.accesskit_node().role() == Role::Button)
            .collect();
        assert!(!buttons.is_empty(), "{panel:?} shows no control");
        let text: Vec<String> = buttons
            .iter()
            .filter(|node| !matches!(node.accesskit_node().class_name(), Some(ICON_BUTTON | ROW)))
            .map(|node| node.accesskit_node().label().unwrap_or_default())
            .collect();
        assert!(text.is_empty(), "{panel:?} has text buttons: {text:?}");
    }
    // The selected entity's angle shows its controls as icons; a target's Pick, which needs
    // the project's code to fire entities by the key, is in the map editor's snapshot.
    for name in [Text::MapAngleUp, Text::MapAngleDown] {
        harness.get_by_role_and_label(Role::Button, name.get());
    }
}

// No spec statement: UI-24: the Properties panel says what each control is: the class is picked
// from the project's classes, each said to be a point or a brush entity; the engine's skill
// flags are ticked rather than typed as numbers; the compile profile and the camera's fields
// are labelled; Fire says what it will do on hover
#[test]
fn the_properties_panel_says_what_each_control_is() {
    let mut harness = keep_with_selected("labels", 3);
    harness.get_by_label(Text::MapCompileLabel.get());
    // Fire says what it does, and that it changes nothing, before it is pressed.
    harness
        .get_by_role_and_label(Role::Button, Text::MapFire.get())
        .hover();
    harness.run();
    harness.get_by_label(Text::MapFireHint.get());
    for (letter, value) in [(Text::CompassX, "-320"), (Text::CompassY, "0")] {
        let shown = format!("{}{value}", letter.prefix());
        assert!(
            harness.query_all_by_value(&shown).next().is_some(),
            "{shown}"
        );
    }
    harness.get_by_label("Not in easy").click();
    harness.run();
    harness.run();
    assert_eq!(map_value(&harness, 3, "spawnflags").as_deref(), Some("256"));
    harness
        .get_by_role_and_label(Role::TextInput, "classname")
        .click();
    harness.run();
    harness.get_by_label("func_door, brush entity");
    harness.get_by_label("monster_ogre, point entity").click();
    harness.run();
    harness.run();
    assert_eq!(
        map_value(&harness, 3, "classname").as_deref(),
        Some("monster_ogre")
    );
}
