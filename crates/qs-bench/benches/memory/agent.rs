// SPDX-License-Identifier: GPL-3.0-or-later

//! One agent's run, turn after turn, with its replies written here in place of a model's.

use std::fs;
use std::path::PathBuf;

use qs_agent::{Reply, Run, RunConfig, ToolCall};
use qs_commands::{Precondition, Preconditions, Registry, Session};
use qs_map_edit::{HasMap, MapStore};
use qs_workbench::{
    Config, FsLoader, HasPreview, HasWorkbench, Preview, PreviewConfig, Workbench, register,
    register_preview,
};
use serde_json::{Value, json};

use crate::KEPT_BYTES;
use crate::heap::{Held, Rounds, soaked};

/// What the agent's session works on, as the app's does: the workbench and the preview.
struct Context {
    workbench: Workbench<FsLoader>,
    preview: Preview,
}

impl Preconditions for Context {
    fn is_met(&self, precondition: Precondition) -> bool {
        self.workbench.is_met(precondition) || self.preview.is_met(precondition)
    }
}

impl HasMap for Context {
    type Project = Workbench<FsLoader>;
    type Live = Preview;

    fn map_store(&mut self) -> &mut MapStore {
        self.workbench.maps_mut()
    }

    fn map_project(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }

    fn live_map(&mut self) -> Option<&mut Preview> {
        Some(&mut self.preview)
    }
}

impl HasWorkbench for Context {
    type Loader = FsLoader;

    fn workbench(&mut self) -> &mut Workbench<FsLoader> {
        &mut self.workbench
    }
}

impl HasPreview for Context {
    fn workbench_and_preview(&mut self) -> (&mut Workbench<FsLoader>, &mut Preview) {
        (&mut self.workbench, &mut self.preview)
    }
}

/// The file the agent edits, its text before and after.
const FILE: &str = "speed.qc";
const TEXTS: [&str; 2] = [
    "float() speed = { return 320; };\n",
    "float() speed = { return 400; };\n",
];

/// A project of one function, on disk, open in a session of its own.
fn project() -> (PathBuf, Session<Context>) {
    let root = std::env::temp_dir().join(format!("qs-bench-agent-{}", std::process::id()));
    fs::create_dir_all(&root).expect("the project's folder is made");
    fs::write(root.join("progs.src"), format!("progs.dat\n{FILE}\n")).expect("progs.src writes");
    fs::write(root.join(FILE), TEXTS[0]).expect("the source writes");
    let mut registry = Registry::new();
    register(&mut registry).expect("the workbench's commands register");
    register_preview(&mut registry).expect("the preview's commands register");
    let context = Context {
        workbench: Workbench::new(FsLoader, Config::default()),
        preview: Preview::new(PreviewConfig {
            host: None,
            app: PathBuf::new(),
            game: None,
            hexen2_game: None,
            extra: Vec::new(),
        }),
    };
    let mut session = Session::new(context, registry);
    execute(&mut session, "project.open", json!({ "path": root }));
    (root, session)
}

fn execute(session: &mut Session<Context>, id: &str, params: Value) -> Value {
    session
        .execute(id, params)
        .unwrap_or_else(|error| panic!("{id}: {error}"))
}

/// A run whose model edits the file and compiles on each turn. The edit is accepted and a
/// checkpoint is taken after each, as a person at the window does.
pub(crate) fn soak(rounds: u32, freed: Rounds) -> Held {
    let (root, mut session) = project();
    let config = RunConfig {
        turns: usize::MAX,
        ..RunConfig::new(&root)
    };
    let mut run = Run::start(&mut session, "change the speed", config).expect("the run starts");
    let mut texts = TEXTS.iter().rev().cycle();
    let mut kept = Vec::new();
    let held = soaked(rounds, || {
        // More than a turn's own share of the row's budget.
        freed.keep(&mut kept, || vec![1_u8; KEPT_BYTES * 4]);
        let asked = run.request().expect("the model is asked");
        drop(asked);
        let text = texts.next().expect("a cycle never ends");
        let files = json!([{ "path": root.join(FILE), "text": text }]);
        let call = |name: &str, arguments| ToolCall {
            id: name.to_owned(),
            name: name.to_owned(),
            arguments,
        };
        let reply = Reply::Calls {
            text: String::new(),
            calls: vec![
                call("edit.stage_change", json!({ "files": files })),
                call("project.compile", json!({})),
            ],
        };
        run.answer(&mut session, Ok(reply)).expect("the calls run");
        let staged = execute(&mut session, "edit.staged", json!({}));
        let hunks: Vec<&Value> = staged
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|hunk| hunk.get("id"))
            .collect();
        assert!(!hunks.is_empty(), "the edit is staged: {staged}");
        execute(&mut session, "edit.accept", json!({ "hunks": hunks }));
        execute(
            &mut session,
            "checkpoint.create",
            json!({ "label": "turn" }),
        );
    });
    drop((run, session));
    fs::remove_dir_all(&root).expect("the project is removed");
    held
}
