// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::collections::BTreeSet;
use std::path::PathBuf;

use sha2::{Digest as _, Sha256};

use super::{
    ADD_ON_START_SCENARIO, COPYING, Fetch, FetchError, Folder, START_SCENARIO, TESTS_QC,
    TESTS_QC_RINT, Template, TemplateError, hex, with_tests,
};

/// A fresh directory for test `name`.
fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qs-templates-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    dir
}

/// A fetch answering every path with `text` for that path.
struct Fake;

impl Fetch for Fake {
    fn get(&self, _template: Template, path: &str) -> Result<Vec<u8>, FetchError> {
        Ok(match path {
            "progs.src" => b"../progs.dat\n\ndefs.qc\n".to_vec(),
            other => format!("// {other}\n").into_bytes(),
        })
    }
}

/// The table `Fake` matches.
fn table() -> Vec<(&'static str, String)> {
    ["progs.src", "defs.qc", "monsters/ogre.qc"]
        .into_iter()
        .map(|path| {
            (
                path,
                hex(&Sha256::digest(Fake.get(Template::Id1, path).unwrap())),
            )
        })
        .collect()
}

// spec PRJ-2.24: a new project's quakec.toml states its game, Quake's
// No spec statement: P4-17, a new project holds the template's files, progs.src with tests.qc
// last, quakec.toml with the template's dialect and target, a .gitignore excluding build/, the
// sample unit and scenario tests, the GPLv2 text and a notice naming the upstream and commit
#[test]
fn a_new_project_holds_the_starter_and_ours() {
    let root = dir("new").join("axes");
    let table = table();
    let pairs: Vec<(&str, &str)> = table.iter().map(|(p, h)| (*p, h.as_str())).collect();
    let created = Template::Rerelease.make(&pairs, &root, &Fake).unwrap();
    assert_eq!(created.name, "axes");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    assert_eq!(read("monsters/ogre.qc"), "// monsters/ogre.qc\n");
    assert_eq!(read("progs.src"), "../progs.dat\n\ndefs.qc\n\ntests.qc\n");
    let toml = read("quakec.toml");
    assert!(toml.contains("name = \"axes\"") && toml.contains("dialect = \"fteqcc\""));
    assert!(toml.contains("target = \"rerelease\"") && toml.contains("src = \"progs.src\""));
    assert!(toml.lines().any(|line| line == "game = \"quake\""));
    assert!(read(".gitignore").lines().any(|line| line == "build/"));
    assert!(read("tests.qc").contains("void() test_anglemod_wraps ="));
    assert!(read("tests/start.scenario").contains("expect field player health == 100"));
    assert_eq!(read("COPYING"), COPYING);
    let notice = read("NOTICE.md");
    assert!(
        notice.contains("id-Software/quake-rerelease-qc"),
        "{notice}"
    );
    assert!(notice.contains("634eefab09a77eb7b5f5ca7078ba3d8784a91142"));
    assert!(notice.contains("id Software's QuakeC for the Quake rerelease (base campaign)"));
    assert!(notice.contains("General Public License version 2"));
    assert_eq!(created.files.len(), 9, "{:?}", created.files);
}

/// A fetch answering `progs.src` in the form the preprocessor reads, as Dimension and Dawn of
/// the Machine write theirs, with no line end after its list.
struct Listed;

impl Fetch for Listed {
    fn get(&self, _template: Template, path: &str) -> Result<Vec<u8>, FetchError> {
        Ok(match path {
            "progs.src" => b"#output \"../progs.dat\"\n\n#includelist\ndefs.qc\n#endlist".to_vec(),
            other => format!("// {other}\n").into_bytes(),
        })
    }
}

// spec PRJ-2.13: a starter built on an add-on names the add-on's directory as its base, and
// the two built on the game alone name none
// No spec statement: L-95, each add-on's starter comes from its own directory of the
// rerelease's QuakeC at the pinned commit; its sample scenario asks only that the player is
// alive on the add-on's start map; Capture the Flag's sample test calls rint, having no
// anglemod; Dawn of the Machine's progs.src gets `#pragma autoproto` before its list, and
// its notice says so
#[test]
fn a_starter_built_on_an_add_on_says_so() {
    let expected = [
        (Template::Id1, None, "qcc/v101qc"),
        (Template::Rerelease, None, "quakec"),
        (Template::Hipnotic, Some("hipnotic"), "quakec_hipnotic"),
        (Template::Rogue, Some("rogue"), "quakec_rogue"),
        (Template::Mg1, Some("mg1"), "quakec_mg1"),
        (Template::Mg3, Some("mg3"), "quakec_mg3"),
        (Template::Ctf, Some("ctf"), "quakec_ctf"),
    ];
    assert_eq!(
        expected.map(|(template, ..)| template),
        Template::ALL.get(..expected.len()).unwrap()
    );
    for (template, base, directory) in expected {
        assert_eq!(template.base(), base, "{template:?}");
        assert_eq!(template.upstream().unwrap().directory, directory);
        if base.is_some() {
            assert_eq!(
                template.upstream().unwrap().repository,
                "id-Software/quake-rerelease-qc"
            );
            assert_eq!(
                template.upstream().unwrap().commit,
                "634eefab09a77eb7b5f5ca7078ba3d8784a91142"
            );
        }
        let root = dir(&format!("addon-{directory}")).join("m");
        let hash = |path: &str| hex(&Sha256::digest(Listed.get(template, path).unwrap()));
        let (progs, defs) = (hash("progs.src"), hash("defs.qc"));
        let table = [("progs.src", progs.as_str()), ("defs.qc", defs.as_str())];
        template.make(&table, &root, &Listed).unwrap();
        let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
        let toml = read("quakec.toml");
        match base {
            Some(base) => {
                assert!(toml.contains(&format!("name = \"m\"\nbase = \"{base}\"\ndialect")));
                assert_eq!(read("tests/start.scenario"), ADD_ON_START_SCENARIO);
            }
            None => {
                assert!(!toml.contains("base"), "{toml}");
                assert_eq!(read("tests/start.scenario"), START_SCENARIO);
            }
        }
        let rint = template == Template::Ctf;
        assert_eq!(
            read("tests.qc"),
            if rint { TESTS_QC_RINT } else { TESTS_QC }
        );
        let autoproto = template == Template::Mg3;
        assert_eq!(
            read("progs.src"),
            if autoproto {
                "#output \"../progs.dat\"\n\n#pragma autoproto\n\n\
                 #includelist\ndefs.qc\ntests.qc\n\n#endlist"
            } else {
                "#output \"../progs.dat\"\n\n#includelist\ndefs.qc\ntests.qc\n\n#endlist"
            }
        );
        assert_eq!(read("NOTICE.md").contains("`-Fautoproto`"), autoproto);
    }
    assert!(ADD_ON_START_SCENARIO.contains("expect field player health > 0"));
    assert!(TESTS_QC_RINT.contains("void() test_rint_rounds ="));
}

// spec PRJ-2.13: a starter built on an add-on is not made in a folder of the add-on's name,
// in any letter case, since the folder names the mod; nothing is written, and the starters
// built on the game alone take any name
#[test]
fn a_starter_is_not_made_in_a_folder_named_after_its_add_on() {
    for name in ["mg3", "MG3"] {
        let root = dir("named-after").join(name);
        let error = Template::Mg3.create(&root, &Fake).unwrap_err();
        assert!(matches!(&error, TemplateError::BadName(dir) if *dir == root));
        assert!(error.to_string().contains("add-on the starter is built on"));
        assert!(!root.exists(), "nothing was written");
    }
    let other = dir("named-after").join("hipnotic");
    let table = table();
    let pairs: Vec<(&str, &str)> = table.iter().map(|(p, h)| (*p, h.as_str())).collect();
    assert!(
        Template::Mg3.make(&pairs, &other, &Fake).is_ok(),
        "another add-on's name"
    );
    let plain = dir("named-after-plain").join("mg3");
    assert!(Template::Rerelease.make(&pairs, &plain, &Fake).is_ok());
}

// No spec statement: L-95, tests.qc is listed last: before the last #endlist of a list the
// preprocessor reads, else on a line of its own, whether or not the file ends with a line end
#[test]
fn tests_qc_is_listed_last() {
    assert_eq!(with_tests(b"p.dat\na.qc"), b"p.dat\na.qc\n\ntests.qc\n");
    assert_eq!(with_tests(b"p.dat\na.qc\n"), b"p.dat\na.qc\n\ntests.qc\n");
    assert_eq!(
        with_tests(b"#includelist\na.qc\n#endlist\n"),
        b"#includelist\na.qc\ntests.qc\n\n#endlist\n"
    );
    assert_eq!(
        with_tests(b"#includelist\na.qc\n#endlist\n#includelist\nb.qc#endlist"),
        b"#includelist\na.qc\n#endlist\n#includelist\nb.qc\ntests.qc\n\n#endlist"
    );
}

// No spec statement: L-95, a local copy given for one starter is that starter's alone
#[test]
fn a_local_copy_is_of_one_starter() {
    let folder = dir("copy");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("defs.qc"), "x").unwrap();
    let copy = Folder::of(Template::Mg3, folder.clone());
    assert_eq!(copy.get(Template::Mg3, "defs.qc").unwrap(), b"x");
    assert!(matches!(
        copy.get(Template::Mg1, "defs.qc"),
        Err(FetchError::NoCopy(Template::Mg1))
    ));
    assert!(matches!(
        copy.get(Template::Mg3, "none.qc"),
        Err(FetchError::Read { .. })
    ));
    let both = Folder::new(Some(folder), None);
    assert_eq!(both.get(Template::Id1, "defs.qc").unwrap(), b"x");
    assert!(matches!(
        both.get(Template::Rerelease, "defs.qc"),
        Err(FetchError::NoCopy(Template::Rerelease))
    ));
}

// No spec statement: P4-17, LIC-5, a file whose SHA-256 is not the pinned one, a failed fetch, a
// directory that is not empty or cannot name a mod make no project, and nothing is written
// before every file is checked
#[test]
fn a_project_is_made_only_from_the_pinned_files() {
    let root = dir("pinned").join("m");
    let wrong = [("progs.src", "00")];
    let error = Template::Id1.make(&wrong, &root, &Fake).unwrap_err();
    assert!(matches!(&error, TemplateError::Checksum { path, .. } if path == "progs.src"));
    assert!(error.to_string().contains("is not the pinned file"));
    assert!(!root.exists(), "nothing was written");
    let missing = Folder::new(None, None);
    assert!(matches!(
        Template::Id1.create(&root, &missing),
        Err(TemplateError::Fetch(_))
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("x"), "").unwrap();
    assert!(matches!(
        Template::Id1.create(&root, &Fake),
        Err(TemplateError::NotEmpty(_))
    ));
    assert!(matches!(
        Template::Id1.create(std::path::Path::new("/"), &Fake),
        Err(TemplateError::BadName(_))
    ));
}

// No spec statement: P4-17, each template lists progs.src first and every file once with a
// SHA-256, and the GPLv2 text is the bytes both upstreams carry
#[test]
fn the_tables_and_the_license_are_whole() {
    for template in Template::ALL
        .into_iter()
        .filter(|template| template.upstream().is_some())
    {
        let files = template.files();
        assert_eq!(files.first().map(|(path, _)| *path), Some("progs.src"));
        let paths: BTreeSet<&str> = files.iter().map(|(path, _)| *path).collect();
        assert_eq!(paths.len(), files.len(), "{template:?}");
        assert!(files.iter().all(|(_, sha)| sha.len() == 64));
        assert!(paths.contains("defs.qc"));
        // Capture the Flag has no monsters, so no ai.qc.
        assert_eq!(paths.contains("ai.qc"), template != Template::Ctf);
    }
    assert_eq!(Template::ALL.len(), 9);
    assert_eq!(
        hex(&Sha256::digest(COPYING.as_bytes())),
        "32b1062f7da84967e7019d01ab805935caa7ab7321a7ced0e30ebe75e5df1670"
    );
}

// spec PRJ-2.24: an empty QuakeWorld or Hexen II project names its game, writes the file its
// game's server loads first, and holds no one else's code, so it has no notice and no sample
#[test]
fn an_empty_project_names_its_game() {
    for (template, game, output) in [
        (Template::QuakeWorld, "quakeworld", "qwprogs.dat"),
        (Template::Hexen2, "hexen2", "progs.dat"),
    ] {
        assert!(template.upstream().is_none());
        assert!(template.files().is_empty());
        let root = dir(&format!("empty-{game}")).join("m");
        let created = template.create(&root, &Fake).unwrap();
        assert_eq!(created.files, ["progs.src", "quakec.toml", ".gitignore"]);
        let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
        assert_eq!(read("progs.src"), format!("{output}\n"));
        let toml = read("quakec.toml");
        assert!(
            toml.lines()
                .any(|line| line == format!("game = \"{game}\"")),
            "{toml}"
        );
        assert!(!toml.contains("target"), "{toml}");
        // spec PRJ-3.19: the Hexen II project is built in Hexen II's format, whose CRC its
        // engine loads; QuakeWorld's is id's own.
        let hexen2 = game == "hexen2";
        assert_eq!(toml.contains("dialect = \"fteqcc\""), hexen2, "{toml}");
        assert_eq!(toml.contains("options = [\"-Thexen2\"]"), hexen2, "{toml}");
    }
    assert_eq!(
        Template::ALL.get(7..).unwrap(),
        [Template::QuakeWorld, Template::Hexen2]
    );
}
