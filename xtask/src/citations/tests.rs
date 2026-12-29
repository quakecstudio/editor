// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a wrong fixture must fail loudly"
)]

use std::collections::BTreeSet;
use std::process::Command;

use super::{Pin, Source, check, fetch, pins, read_folder};
use crate::citations::prose::Prose;
use crate::exec::{Fake, Reply};
use crate::test_dirs;

const COMMIT: &str = "bf4ac424ce754894ac8f1dae6a3981954bc9852d";
const EDICT_C: &str = "\
/*
=================
ED_NewString
=================
*/
char *ED_NewString (char *string)
{
	Con_Printf (\"%s\", string);
	return string;
}

void ED_Free (edict_t *ed)
{
	SV_UnlinkEdict (ed);		// unlink from world bsp
	ed->free = true;
	ed->v.model = 0; /* no model */ ed->freetime = sv.time;
}
";

fn pin() -> Pin {
    Pin {
        repo: "id-Software/Quake".to_owned(),
        commit: COMMIT.to_owned(),
    }
}

fn source(path: &str, text: &str) -> Source {
    Source {
        pin: Some(pin()),
        path: path.to_owned(),
        text: text.to_owned(),
    }
}

/// The problems of `text`, the file `path`, against a small `pr_edict.c` and its header.
fn problems(path: &str, text: &str) -> Vec<String> {
    let sources = [
        source("WinQuake/pr_edict.c", EDICT_C),
        source(
            "WinQuake/progs.h",
            "#define\tNEXT_EDICT(e) (e)\nvoid ED_Print (edict_t *ed);\n",
        ),
        source(
            "WinQuake/world.c",
            "void SV_UnlinkEdict (edict_t *ent)\n{\n}\n",
        ),
    ];
    let prose = Prose::of(path, || Ok(text.to_owned())).unwrap().unwrap();
    check(&[prose], &sources, &BTreeSet::from([pin()])).problems
}

fn in_doc(text: &str) -> Vec<String> {
    problems("docs/a.md", text)
}

#[test]
fn a_true_header_passes_and_each_false_part_of_one_fails() {
    let header = |commit: &str, rest: &str| {
        problems(
            "a.rs",
            &format!("// Ported from id-Software/Quake@{commit}: WinQuake/{rest}\n"),
        )
    };
    assert!(header(COMMIT, "pr_edict.c, ED_NewString, ED_Free").is_empty());
    assert_eq!(
        header(COMMIT, "pr_edict.c, ED_NewString, ED_Init"),
        ["a.rs:1: C1: WinQuake/pr_edict.c does not define ED_Init"]
    );
    assert_eq!(
        header(COMMIT, "pr_edict.c, SV_UnlinkEdict"),
        ["a.rs:1: C1: WinQuake/pr_edict.c does not define SV_UnlinkEdict"],
        "it only calls it"
    );
    assert_eq!(
        header(COMMIT, "edict.c, ED_Free"),
        ["a.rs:1: C1: id-Software/Quake has no WinQuake/edict.c"]
    );
    let other = "0".repeat(COMMIT.len());
    assert!(header(&other, "pr_edict.c, ED_Free")[0].contains("does not pin"));
}

#[test]
fn a_name_after_a_file_is_defined_in_it() {
    assert!(in_doc("`WinQuake/pr_edict.c`, `ED_NewString` and\n`ED_Free`.").is_empty());
    assert!(in_doc("`progs.h`, `NEXT_EDICT`, `ED_Print`").is_empty());
    assert_eq!(
        in_doc("A line.\n\n`pr_edict.c`,\n`SV_UnlinkEdict`"),
        ["docs/a.md:4: C2: `pr_edict.c` does not define `SV_UnlinkEdict`"]
    );
    assert_eq!(
        in_doc("`edict.c`, `ED_Free`"),
        ["docs/a.md:1: C2: no pinned source has a file `edict.c`"]
    );
    assert!(in_doc("`pr_edict.c` reads what `SV_UnlinkEdict` does").is_empty());
}

#[test]
fn a_name_in_a_file_need_only_be_mentioned() {
    assert!(in_doc("`SV_UnlinkEdict` in `pr_edict.c`").is_empty());
    assert!(in_doc("`pr_edict.c` (`SV_UnlinkEdict`, `our_name`)").is_empty());
    assert!(in_doc("`progs.h` and `SV_UnlinkEdict` of `world.c`").is_empty());
    assert_eq!(
        in_doc("`ED_Free` in `world.c`"),
        ["docs/a.md:1: C2: `world.c` has no `ED_Free`"]
    );
}

#[test]
fn a_name_no_source_has_fails_wherever_it_is() {
    assert_eq!(
        problems(
            "a.rs",
            "fn f() {} // `ED_Init`\n    /// As `ED_Init()` does.\n"
        ),
        ["a.rs:2: C3: `ED_Init` is in no pinned source"],
        "a comment after code is not read"
    );
    assert_eq!(
        problems("p.yaml", "summary: as `ED_Init`\n"),
        ["p.yaml:1: C3: `ED_Init` is in no pinned source"]
    );
    assert!(in_doc("`ED_*` and `ED_New*`").is_empty());
    assert_eq!(
        in_doc("`ED_Old*`"),
        ["docs/a.md:1: C3: `ED_Old*` is in no pinned source"]
    );
    assert!(in_doc("```text\n`ED_Init`\n```\n`IN_ALL_CAPITALS`").is_empty());
    assert!(
        in_doc("`QCC_PR_LexOctal`").is_empty(),
        "documented as absent"
    );
}

#[test]
fn a_name_only_our_own_c_has_is_no_upstream_s() {
    let ours = Source {
        pin: None,
        path: "oracles/vm/builtins.c".to_owned(),
        text: "void PF_ours (void)\n{\n\ted->ours = true;\n}\n".to_owned(),
    };
    let text = "`PF_ours`, and `ed->ours = true;`".to_owned();
    let prose = Prose::of("a.md", || Ok(text)).unwrap().unwrap();
    assert_eq!(
        check(&[prose], &[ours], &BTreeSet::new()).problems,
        ["a.md:1: C3: `PF_ours` is in no pinned source"]
    );
}

#[test]
fn a_backtick_with_no_pair_fails_and_hides_nothing_after_its_block() {
    assert_eq!(
        in_doc("- one ` here\n- `ED_Init`\n"),
        [
            "docs/a.md:1: C5: a backtick has no pair",
            "docs/a.md:2: C3: `ED_Init` is in no pinned source"
        ]
    );
    assert_eq!(
        in_doc("`a\n+ b`").len(),
        2,
        "a formula wrapped into an item of a list"
    );
    assert!(in_doc("`` ` ``, \\`NAME' and `a\n|| b ||\nc`").is_empty());
    assert_eq!(
        in_doc("`` ` `` and `ED_Init`"),
        ["docs/a.md:1: C3: `ED_Init` is in no pinned source"]
    );
}

#[test]
fn a_quotation_is_the_source_word_for_word() {
    for quote in [
        "`ed->free = true;`",
        "`SV_UnlinkEdict (ed); ed->free=true;`",
        "`ed->v.model = 0; ed->freetime = sv.time;`",
        "`{ ... ed->free = true; ... ed->freetime = sv.time; }`",
    ] {
        assert!(in_doc(quote).is_empty(), "{quote}");
    }
    assert_eq!(
        in_doc("`ed->free = 1;`"),
        ["docs/a.md:1: C4: no pinned source has `ed->free = 1`"]
    );
    assert!(!in_doc("`ed->freed = true;`").is_empty());
    assert!(in_doc("`ps->a[i] = 2` in QuakeC, `a -> b`").is_empty());
}

#[test]
fn the_tables_pin_the_sources() {
    let row = |repo: &str| format!("| [`{repo}`](url), `dir/` | `{COMMIT}` | x |\n");
    let doc = |read: &str| {
        format!(
            "## Upstreams\n| Upstream | Commit |\n| --- | --- |\n{}{}\n## Other\n{}\n\
             ## Sources read, never ported\n{read}",
            row("id-Software/Quake"),
            row("zed-industries/zed"),
            row("not/this"),
        )
    };
    let found = pins(&doc(&row("a/b"))).unwrap();
    let repos: Vec<&str> = found.iter().map(|pin| pin.repo.as_str()).collect();
    assert_eq!(repos, ["a/b", "id-Software/Quake"]);
    assert!(pins(&doc("")).is_err(), "a table that is gone");
}

#[test]
fn a_source_is_fetched_once_and_a_failed_fetch_leaves_none() {
    let cache = test_dirs::fresh("citations/fetch");
    let pins = BTreeSet::from([pin()]);
    let folder = cache.join("id-Software/Quake").join(COMMIT);

    let broken = Fake::new(|command: &Command| {
        let fetches = command.get_args().any(|arg| arg == "fetch");
        Reply {
            stderr: "no network".to_owned(),
            ..Reply::exit(i32::from(fetches))
        }
    });
    let error = fetch(&pins, &cache, &broken).unwrap_err();
    assert!(error.contains("no network"), "{error}");
    assert!(!folder.exists());

    let git = Fake::new(|command: &Command| {
        // A pre-push hook has GIT_DIR set, which would send these to the repository pushed.
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "GIT_DIR" && value.is_none())
        );
        let into = command.get_args().nth(1).unwrap();
        let file = std::path::Path::new(into).join("WinQuake/pr_edict.c");
        Reply {
            files: vec![(file, EDICT_C.as_bytes().to_vec())],
            ..Reply::exit(0)
        }
    });
    let folders = fetch(&pins, &cache, &git).unwrap();
    let ran = git.seen.lock().unwrap().len();
    fetch(&pins, &cache, &git).unwrap();
    assert_eq!(git.seen.lock().unwrap().len(), ran, "it is there already");

    let mut sources = Vec::new();
    read_folder(folders[0].0, &folders[0].1, &folders[0].1, &mut sources).unwrap();
    assert_eq!(sources[0].path, "WinQuake/pr_edict.c");
}
