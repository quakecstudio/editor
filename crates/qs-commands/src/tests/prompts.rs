// SPDX-License-Identifier: GPL-3.0-or-later

//! What a parameter says while the line or the palette asks for it (L-119): its kind and
//! default, the values offered for it, and the refusal of a value outside a fixed set.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Doc, TestError};
use crate::line::{CommandLine, Entered};
use crate::params::{
    FieldKind, Offer, Offers, PATH_USE_KEY, ParamError, SourceValues, ValueSource, fields,
    read_parameters,
};
use crate::{Command, Outcome, RegisterError, Registry};

/// Which end of the text.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Side {
    /// The start.
    Left,
    /// The end.
    Right,
}

/// The parameters of `doc.pick`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PickParams {
    /// Which end.
    side: Side,
    /// A file to read it from; the document when absent.
    #[serde(default)]
    path: Option<String>,
    /// How many characters.
    #[serde(default = "three")]
    count: u32,
    /// A side to fall back to.
    #[serde(default)]
    fallback: Option<Side>,
}

const fn three() -> u32 {
    3
}

struct Pick;

impl Command<Doc> for Pick {
    const ID: &'static str = "doc.pick";
    const SUMMARY: &'static str = "Picks characters from one end.";
    const SOURCES: &'static [(&'static str, ValueSource)] = &[("path", ValueSource::ProjectFiles)];
    type Params = PickParams;
    type Output = String;
    type Error = TestError;

    fn run(&self, _: &mut Doc, params: PickParams) -> Result<Outcome<String, Doc>, TestError> {
        let PickParams {
            side,
            path,
            count,
            fallback,
        } = params;
        Ok(Outcome::unchanged(format!(
            "{side:?} {path:?} {count} {fallback:?}"
        )))
    }
}

/// A workspace of three files.
struct Files;

impl SourceValues for Files {
    fn values(&mut self, source: ValueSource) -> Vec<Offer> {
        match source {
            ValueSource::ProjectFiles => ["src/defs.qc", "progs.src", "src/world.qc"]
                .map(Offer::plain)
                .to_vec(),
            ValueSource::Maps
            | ValueSource::Entities
            | ValueSource::Classnames
            | ValueSource::Symbols
            | ValueSource::Textures => Vec::new(),
        }
    }
}

fn registry() -> Registry<Doc> {
    let mut registry = Registry::new();
    registry.register(Pick).unwrap();
    registry
}

// No spec statement: L-119: each field reads its kind, an optional one's `null` no kind of its
// own, its default value, and the source its command names, which the schema carries
#[test]
fn a_field_says_its_kind_default_and_source() {
    let registry = registry();
    let schema = registry.get("doc.pick").unwrap().params();
    assert_eq!(
        schema["properties"]["path"]["x-source"],
        json!("project_files")
    );
    let found = fields(schema);
    let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["side", "count", "fallback", "path"]);
    assert!(matches!(&found[0].kind, FieldKind::Choice(c) if c.len() == 2));
    assert_eq!(found[1].kind, FieldKind::Integer);
    assert_eq!(found[1].default, Some(json!(3)));
    let values = |offers: Vec<Offer>| offers.into_iter().map(|o| o.value).collect::<Vec<_>>();
    assert_eq!(
        values(found[2].kind.choices()),
        ["left", "right"],
        "an optional enum"
    );
    assert_eq!(
        found[0].kind.choices()[0].note.as_deref(),
        Some("The start.")
    );
    assert_eq!(
        found[3].kind,
        FieldKind::Text,
        "an optional string, not JSON"
    );
    assert_eq!(found[3].default, None, "a null default is none");
    assert_eq!(found[3].source, Some(ValueSource::ProjectFiles));
    assert_eq!(found[0].source, None);
    // Required, a default value, and "when absent" state it; the fallback's says nothing.
    let states: Vec<bool> = found.iter().map(|f| f.states_default()).collect();
    assert_eq!(states, [true, true, false, true]);
    // The words are found in any case and across a line break.
    let described = |text: &str| {
        let mut field = found[2].clone();
        field.description = Some(text.to_owned());
        field.states_default()
    };
    assert!(described("The limit; 100 Without\n    it."));
    assert!(described("Every entity with none."));
    assert!(described("When absent, the first is used."));
    assert!(!described("Brushes with none of their faces textured."));
    assert!(described("One is drawn when none is given."));
    assert!(!described("The limit."));
}

// No spec statement: L-119: the values offered are a fixed set's choices or what the workspace
// holds of the source, those starting with what is typed first, narrowed as it is typed
#[test]
fn the_values_offered_narrow_as_they_are_typed() {
    let registry = registry();
    let found = fields(registry.get("doc.pick").unwrap().params());
    let narrowed = |offers: &Offers, typed: &str| -> Vec<String> {
        offers
            .narrowed(typed)
            .into_iter()
            .map(|o| o.value.clone())
            .collect()
    };
    let sides = found[0].offers(&mut Files);
    assert_eq!(narrowed(&sides, ""), ["left", "right"]);
    assert_eq!(narrowed(&sides, "R"), ["right"], "ignoring case");
    let files = found[3].offers(&mut Files);
    assert_eq!(
        narrowed(&files, ""),
        ["src/defs.qc", "progs.src", "src/world.qc"]
    );
    assert_eq!(
        narrowed(&files, "pro"),
        ["progs.src"],
        "only those that hold it"
    );
    assert_eq!(
        narrowed(&files, "s"),
        ["src/defs.qc", "src/world.qc", "progs.src"],
        "those that start with it first"
    );
    assert!(
        found[3].offers(&mut ()).0.is_empty(),
        "nothing to draw from"
    );
    assert!(
        found[1].offers(&mut Files).0.is_empty(),
        "a number is no set"
    );
    // An offer shown under a shorter label is found by either, and still gives its value.
    let shown = Offers(vec![
        Offer::shown_as("/p/src/world.qc", "src/world.qc"),
        Offer::plain("world"),
    ]);
    assert_eq!(shown.0.first().map(Offer::label), Some("src/world.qc"));
    assert_eq!(narrowed(&shown, "src/"), ["/p/src/world.qc"]);
    assert_eq!(narrowed(&shown, "/p/"), ["/p/src/world.qc"]);
    assert_eq!(
        narrowed(&shown, "w"),
        ["world", "/p/src/world.qc"],
        "a start of the label or the value first"
    );
    // A note is searched only when no label or value holds what is typed.
    let entities = Offers(vec![
        Offer::noted("0", Some("worldspawn".to_owned())),
        Offer::noted("1", Some("light".to_owned())),
        Offer::noted("12", Some("light_torch".to_owned())),
    ]);
    assert_eq!(narrowed(&entities, "light"), ["1", "12"]);
    assert_eq!(
        narrowed(&entities, "1"),
        ["1", "12"],
        "the numbers, not the notes"
    );
    assert!(narrowed(&entities, "door").is_empty());
    // A value typed as its label is the value the command is given.
    assert_eq!(shown.resolved("src/world.qc"), "/p/src/world.qc");
    assert_eq!(shown.resolved(" src/world.qc "), "/p/src/world.qc");
    assert_eq!(
        shown.resolved("src/new.qc"),
        "src/new.qc",
        "anything else as typed"
    );
    let mut line = CommandLine::new();
    assert!(
        line.completions(&registry, "doc.pi")
            .contains(&"doc.pick".to_owned())
    );
    assert!(matches!(line.enter(&registry, "doc.pick"), Entered::Ask(_)));
    assert_eq!(line.completions(&registry, "l"), ["left"]);
}

// No spec statement: L-119: a value outside a fixed set is refused with the values it may take,
// the command not run and the parameter asked for again; a unique start of a choice is taken
#[test]
fn a_value_outside_a_fixed_set_is_refused_with_the_values() {
    let registry = registry();
    let mut line = CommandLine::new();
    assert!(matches!(line.enter(&registry, "doc.pick"), Entered::Ask(_)));
    let refusal = ParamError::NotOneOf {
        name: "side".to_owned(),
        values: vec!["left".to_owned(), "right".to_owned()],
    };
    assert_eq!(
        line.enter(&registry, "middle"),
        Entered::Refused(refusal.clone())
    );
    assert_eq!(refusal.to_string(), "`side` takes one of: left, right");
    assert_eq!(line.prompt().unwrap().field.name, "side", "asked for again");
    assert!(matches!(line.enter(&registry, "le"), Entered::Ask(p) if p.field.name == "count"));
    assert!(matches!(line.enter(&registry, ""), Entered::Ask(_)));
    assert!(matches!(line.enter(&registry, "ri"), Entered::Ask(_)));
    assert_eq!(
        line.enter(&registry, "maps/new.map"),
        Entered::Run {
            id: "doc.pick".to_owned(),
            params: json!({"side": "left", "fallback": "right", "path": "maps/new.map"}),
        },
        "a path no source offers is taken as typed"
    );
}

// No spec statement: L-119: a source named for a parameter the command does not take is a
// registration error
#[test]
fn a_source_for_no_parameter_cannot_be_registered() {
    struct Stray;
    impl Command<Doc> for Stray {
        const ID: &'static str = "doc.stray";
        const SUMMARY: &'static str = "Names a source for nothing.";
        const SOURCES: &'static [(&'static str, ValueSource)] = &[("nothing", ValueSource::Maps)];
        type Params = PickParams;
        type Output = Value;
        type Error = TestError;

        fn run(&self, _: &mut Doc, _: PickParams) -> Result<Outcome<Value, Doc>, TestError> {
            Ok(Outcome::unchanged(Value::Null))
        }
    }
    let mut registry = Registry::<Doc>::new();
    let error = registry.register(Stray).unwrap_err();
    assert!(matches!(
        error,
        RegisterError::UnknownSourceParam {
            param: "nothing",
            ..
        }
    ));
    assert_eq!(
        error.to_string(),
        "command doc.stray names a source for \"nothing\", which it does not take"
    );
    assert!(registry.get("doc.stray").is_none());
}

/// The parameters of a command that reads files at two depths.
#[derive(Deserialize, JsonSchema)]
struct CopyParams {
    /// The file to read.
    #[expect(dead_code, reason = "test code: only the schema is read")]
    png_path: String,
    /// The file to write.
    #[expect(dead_code, reason = "test code: only the schema is read")]
    path: String,
    /// More files to read, each in an object of its own.
    #[expect(dead_code, reason = "test code: only the schema is read")]
    more: Vec<MoreParams>,
}

/// One more file of [`CopyParams`].
#[derive(Deserialize, JsonSchema)]
struct MoreParams {
    /// The file to read.
    #[expect(dead_code, reason = "test code: only the schema is read")]
    png_path: String,
}

// No spec statement: L-224: each parameter a command only reads is marked in its schema at
// every depth, and read back from the schema; a parameter not named is not; a name the
// command does not take is a registration error
#[test]
fn a_read_parameter_is_marked_in_the_schema() {
    struct Copy;
    impl Command<Doc> for Copy {
        const ID: &'static str = "doc.copy";
        const SUMMARY: &'static str = "Reads pictures and writes one.";
        const READS: &'static [&'static str] = &["png_path"];
        type Params = CopyParams;
        type Output = Value;
        type Error = TestError;

        fn run(&self, _: &mut Doc, _: CopyParams) -> Result<Outcome<Value, Doc>, TestError> {
            Ok(Outcome::unchanged(Value::Null))
        }
    }
    struct Stray;
    impl Command<Doc> for Stray {
        const ID: &'static str = "doc.stray";
        const SUMMARY: &'static str = "Reads nothing it takes.";
        const READS: &'static [&'static str] = &["nothing"];
        type Params = CopyParams;
        type Output = Value;
        type Error = TestError;

        fn run(&self, _: &mut Doc, _: CopyParams) -> Result<Outcome<Value, Doc>, TestError> {
            Ok(Outcome::unchanged(Value::Null))
        }
    }
    let mut registry = Registry::<Doc>::new();
    registry.register(Copy).unwrap();
    let params = registry.get("doc.copy").unwrap().params();
    assert_eq!(read_parameters(params), ["png_path"]);
    let marked = params.to_string().matches(PATH_USE_KEY).count();
    assert_eq!(marked, 2, "both png_path properties: {params}");
    let error = registry.register(Stray).unwrap_err();
    assert_eq!(
        error.to_string(),
        "command doc.stray says it reads the path \"nothing\", which it does not take"
    );
    assert!(registry.get("doc.stray").is_none());
}
