// SPDX-License-Identifier: GPL-3.0-or-later

//! id 1.01's QuakeC compiled again after an edit, as the editor compiles it after a save.

use std::fs;
use std::path::PathBuf;

use qc_codegen::compile_module;
use qc_sema::{Db, FileId, ModuleInput};

/// The variable naming id 1.01's QuakeC directory, which `cargo xtask bench` sets from the
/// asset cache.
pub(crate) const ID1_DIR: &str = "QS_BENCH_ID1";
/// The function the edit changes, and its first local, in `weapons.qc`.
pub(crate) const EDITED_FILE: &str = "weapons.qc";
pub(crate) const EDITED_LINE: &str = "void() W_FireAxe =\n{\n\tlocal\tvector\tsource;";
pub(crate) const EDITED_TO: &str = "void() W_FireAxe =\n{\n\tlocal\tvector\tsource, bench_edit;";

/// id 1.01 open in one database and compiled once.
pub(crate) struct Id1 {
    db: Db,
    input: ModuleInput,
    edited: FileId,
    /// `weapons.qc` with the edit, and without.
    texts: [String; 2],
    edits: usize,
}

/// The name of a file in a diagnostic, of which there are none.
fn name(id: FileId) -> String {
    format!("{}.qc", id.index())
}

impl Id1 {
    /// Opens id 1.01 through its `progs.src` and compiles it.
    pub(crate) fn open() -> Self {
        let dir = PathBuf::from(std::env::var_os(ID1_DIR).unwrap_or_else(|| {
            panic!("{ID1_DIR} is not set: run the benchmarks through cargo xtask bench")
        }));
        let project = qc_project::open(&dir).expect("id 1.01's progs.src opens");
        let module = project.modules.first().expect("id 1.01 has one module");
        let mut db = Db::new();
        let mut edited = None;
        for (index, file) in module.graph.files.iter().enumerate() {
            let text = fs::read(&file.path).expect("an id 1.01 file reads");
            if file
                .path
                .file_name()
                .is_some_and(|name| name == EDITED_FILE)
            {
                edited = Some((
                    FileId::new(index),
                    String::from_utf8_lossy(&text).into_owned(),
                ));
            }
            db.set_file(FileId::new(index), file.path.clone(), text);
        }
        let (edited, original) = edited.expect("id 1.01 has weapons.qc");
        assert!(
            original.contains(EDITED_LINE),
            "W_FireAxe starts as expected"
        );
        let texts = [original.replacen(EDITED_LINE, EDITED_TO, 1), original];
        let input = ModuleInput::from_module(module);
        compile_module(&mut db, &input, name).expect("id 1.01 compiles");
        Self {
            db,
            input,
            edited,
            texts,
            edits: 0,
        }
    }

    /// Changes `W_FireAxe`, adding a local or removing it again in turn, and compiles the module
    /// through the same database, which reads only the edited file again; the progs's bytes, as
    /// they would be written to disk.
    pub(crate) fn edit_and_compile(&mut self) -> Vec<u8> {
        let [with, without] = &self.texts;
        let text = if self.edits.is_multiple_of(2) {
            with
        } else {
            without
        };
        self.edits = self.edits.wrapping_add(1);
        self.db.set_file_text(self.edited, text.as_bytes().to_vec());
        let compiled =
            compile_module(&mut self.db, &self.input, name).expect("the edited id 1.01 compiles");
        qc_progs::write(&compiled.progs).expect("the progs writes")
    }
}
